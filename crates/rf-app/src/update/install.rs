//! How this RedForge was installed, and so how it updates:
//!
//! - **Windows (the MSI)**: the new MSI is downloaded, and once RedForge has
//!   closed `msiexec` installs it over the old one (Windows asks for
//!   permission, as the MSI installs for every user), then starts it again.
//! - **AppImage**: the new AppImage takes the old one's place (the same path,
//!   so that shortcuts to it keep working).
//! - **.deb**: apt installs it, the password asked by pkexec.
//! - **AUR / pacman**: the package manager's, so the command to run is shown.
//! - Anything else (a Flatpak, a build from source, the tarball unpacked by
//!   hand): the release's page.
//!
//! Every file is checked against the release's `SHA256SUMS`, whose
//! signature is checked first.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use semver::Version;

use super::release::{self, AssetKind, Release};

#[derive(Clone, Debug, PartialEq)]
pub enum Method {
    Msi,
    /// The AppImage file to replace.
    AppImage(PathBuf),
    Deb,
    /// pacman's package and the command that updates it.
    Pacman {
        package: String,
        command: String,
    },
    /// Only from the release's page, and why.
    Page(String),
}

impl Method {
    /// The release's file it installs from; none when RedForge can't update
    /// itself.
    pub fn asset(&self) -> Option<AssetKind> {
        match self {
            Method::Msi => Some(AssetKind::Msi),
            Method::AppImage(_) => Some(AssetKind::AppImage),
            Method::Deb => Some(AssetKind::Deb),
            _ => None,
        }
    }
}

/// `REDFORGE_UPDATE_METHOD` (`msi`, `appimage:<file>`, `deb`, `page`)
/// pretends, for tests.
pub fn detect() -> Method {
    if let Ok(m) = std::env::var("REDFORGE_UPDATE_METHOD") {
        return match m.split_once(':') {
            Some(("appimage", f)) => Method::AppImage(f.into()),
            _ if m == "msi" => Method::Msi,
            _ if m == "deb" => Method::Deb,
            _ if m == "pacman" => {
                Method::Pacman { package: "redforge-bin".into(), command: "yay -S redforge-bin".into() }
            }
            _ => Method::Page("(a test)".into()),
        };
    }
    let exe = std::env::current_exe().ok();
    let from_source = exe.as_ref().is_some_and(|e| {
        // cargo's target/debug, target/release or target/<triple>/release.
        let parts: Vec<_> = e.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        parts
            .iter()
            .position(|p| p == "target")
            .is_some_and(|t| parts[t..].iter().any(|p| p == "debug" || p == "release"))
    });
    if from_source {
        return Method::Page("This RedForge was built from its source code: pull and build the new version.".into());
    }
    if cfg!(windows) {
        return windows_method(exe.as_deref());
    }
    if std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists() {
        return Method::Page("A Flatpak updates through Flatpak (or your software centre).".into());
    }
    if let Some(a) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|a| a.is_file()) {
        return Method::AppImage(a);
    }
    let Some(exe) = exe.filter(|e| e.starts_with("/usr") || e.starts_with("/opt")) else {
        return Method::Page("This RedForge isn't one of its packages, so it can't update itself.".into());
    };
    if let Some(package) = owner(&["pacman", "-Qqo"], &exe) {
        let package = package.lines().next().unwrap_or_default().trim().to_owned();
        if !package.starts_with("redforge-") {
            return Method::Page(format!("The {package} package was built by hand: build the new version."));
        }
        let helper = ["paru", "yay"].into_iter().find(|h| on_path(h));
        let command = match helper {
            Some(h) => format!("{h} -S {package}"),
            None => format!("git clone https://aur.archlinux.org/{package}.git && cd {package} && makepkg -si"),
        };
        return Method::Pacman { package, command };
    }
    if owner(&["dpkg", "-S"], &exe).is_some() {
        return Method::Deb;
    }
    Method::Page("RedForge was put in a system folder by hand, so it can't update itself.".into())
}

fn windows_method(exe: Option<&Path>) -> Method {
    let installed = exe.is_some_and(|e| {
        ["ProgramW6432", "ProgramFiles"].iter().filter_map(std::env::var_os).any(|pf| {
            let pf = PathBuf::from(pf).join("RedForge");
            e.to_string_lossy().to_lowercase().starts_with(&pf.to_string_lossy().to_lowercase())
        })
    });
    if installed {
        Method::Msi
    } else {
        Method::Page("This RedForge isn't the installed one (in Program Files), so it can't update itself.".into())
    }
}

/// The package a file belongs to, by asking the package manager.
fn owner(cmd: &[&str], file: &Path) -> Option<String> {
    let out = Command::new(cmd[0]).args(&cmd[1..]).arg(file).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(concat!("RedForge/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .into()
}

fn net_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(403 | 429) => "GitHub isn't answering for now (too many requests): try later.".into(),
        ureq::Error::StatusCode(code) => format!("GitHub answered {code}."),
        e => format!("Can't reach GitHub ({e})."),
    }
}

/// `REDFORGE_UPDATE_URL`: another list of releases (a test server's, or a
/// `file:` path).
fn releases_url() -> String {
    std::env::var("REDFORGE_UPDATE_URL")
        .unwrap_or_else(|_| format!("https://api.github.com/repos/{}/releases?per_page=30", release::REPO))
}

/// The releases GitHub lists, newest first.
pub fn fetch_releases() -> Result<Vec<Release>, String> {
    let url = releases_url();
    let text = match url.strip_prefix("file:") {
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?,
        None => agent()
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .call()
            .map_err(net_error)?
            .body_mut()
            .with_config()
            .limit(16 << 20)
            .read_to_string()
            .map_err(net_error)?,
    };
    serde_json::from_str(&text).map_err(|e| format!("GitHub's list of releases can't be read ({e})."))
}

fn get_small(url: &str) -> Result<Vec<u8>, String> {
    agent().get(url).call().map_err(net_error)?.body_mut().with_config().limit(1 << 20).read_to_vec().map_err(net_error)
}

/// What a finished download leaves to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Ready {
    /// The MSI to install once RedForge has closed.
    Msi(PathBuf),
    /// Installed: RedForge only needs starting again (this file).
    Installed(PathBuf),
    /// The .deb opened in the software centre (pkexec isn't there).
    Opened(PathBuf),
}

/// Where downloads wait (the MSI until RedForge closes).
fn folder() -> PathBuf {
    std::env::temp_dir().join("redforge-update")
}

/// Downloads a version's file for `method`, checks it and installs what can
/// be while RedForge runs. `progress` is told the bytes so far and of all.
pub fn download(
    release: &Release,
    version: &Version,
    method: &Method,
    cancel: &AtomicBool,
    progress: impl Fn(u64, u64),
) -> Result<Ready, String> {
    let kind = method.asset().ok_or("RedForge can't update itself here.")?;
    let name = release::asset_name(kind, version);
    let missing = |what: &str| format!("The release has no {what}: download it from its page.");
    let asset = release.asset(&name).ok_or_else(|| missing(&name))?;
    let sums_asset = release.asset(release::SUMS).ok_or_else(|| missing("list of checksums"))?;
    let sig_asset = release.asset(release::SUMS_SIG).ok_or_else(|| missing("signature"))?;
    let sums = get_small(&sums_asset.browser_download_url)?;
    let sig = get_small(&sig_asset.browser_download_url)?;
    release::verify(&sums, &String::from_utf8_lossy(&sig), release::PUBLIC_KEYS)?;
    let expected = *release::parse_sums(&String::from_utf8_lossy(&sums))
        .get(&name)
        .ok_or_else(|| format!("{name} isn't in the release's checksums."))?;

    // An AppImage is written next to the one it replaces (a rename then
    // swaps them); the rest in the temporary folder.
    let (dir, target) = match method {
        Method::AppImage(path) => (path.parent().map(Path::to_path_buf).unwrap_or_default(), path.clone()),
        _ => (folder(), folder().join(&name)),
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !matches!(method, Method::AppImage(_)) {
        // What earlier updates left.
        for old in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let part = dir.join(format!(".{name}.part"));
    let fetched = fetch_to(&asset.browser_download_url, asset.size, &part, cancel, &progress);
    let hash = match fetched {
        Ok(h) => h,
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
    };
    if hash != expected {
        let _ = std::fs::remove_file(&part);
        return Err(format!("The download doesn't match its checksum ({name}): try again."));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&part, &target).map_err(|e| format!("{}: {e}", target.display()))?;
    match method {
        Method::AppImage(path) => Ok(Ready::Installed(path.clone())),
        Method::Msi => Ok(Ready::Msi(target)),
        Method::Deb => install_deb(&target),
        _ => unreachable!(),
    }
}

/// Writes a download to `path`, its checksum worked out on the way.
fn fetch_to(
    url: &str,
    size: u64,
    path: &Path,
    cancel: &AtomicBool,
    progress: &impl Fn(u64, u64),
) -> Result<[u8; 32], String> {
    let mut response = agent().get(url).call().map_err(net_error)?;
    let total = response.body().content_length().unwrap_or(size);
    let mut reader = response.body_mut().with_config().limit(2 << 30).reader();
    let mut file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = release::Hasher::default();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled.".into());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("The download stopped ({e})."))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", path.display()))?;
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(done, total);
    }
    file.sync_all().map_err(|e| e.to_string())?;
    Ok(hasher.finish())
}

/// apt installs the .deb (pkexec asks for the password); without pkexec the
/// software centre opens it.
fn install_deb(deb: &Path) -> Result<Ready, String> {
    let exe = std::env::current_exe().unwrap_or_else(|_| "/usr/bin/redforge".into());
    if !on_path("pkexec") {
        return open_deb(deb);
    }
    let status = Command::new("pkexec")
        .args(["apt-get", "install", "-y", "--allow-downgrades"])
        .arg(deb)
        .status()
        .map_err(|e| format!("pkexec: {e}"))?;
    match status.code() {
        Some(0) => Ok(Ready::Installed(exe)),
        // pkexec: dismissed or not allowed.
        Some(126 | 127) => Err("The installation needs your password: it was cancelled.".into()),
        _ => Err(format!("apt couldn't install {} ({status}).", deb.display())),
    }
}

fn open_deb(deb: &Path) -> Result<Ready, String> {
    Command::new("xdg-open").arg(deb).spawn().map_err(|e| format!("xdg-open: {e}"))?;
    Ok(Ready::Opened(deb.to_path_buf()))
}

/// When RedForge closes: the MSI installed, and RedForge started again if
/// `relaunch` (once this process is gone, so that the new one starts
/// clean).
pub fn at_exit(ready: &Ready, relaunch: bool) {
    let pid = std::process::id();
    let result = match ready {
        Ready::Msi(msi) => run_msi(msi, relaunch, pid),
        Ready::Installed(exe) if relaunch => start_after(exe, pid),
        _ => Ok(()),
    };
    if let Err(e) = result {
        log::error!("the update: {e}");
    }
}

#[cfg(windows)]
fn run_msi(msi: &Path, relaunch: bool, pid: u32) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let quote = |p: &Path| p.display().to_string().replace('\'', "''");
    let exe = std::env::current_exe()?;
    // Windows Installer asks for permission itself (the MSI is per machine);
    // 1641 and 3010 are success that wants a reboot.
    let mut script = format!(
        "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
         $p = Start-Process msiexec.exe -ArgumentList '/i','\"{}\"','/passive','/norestart' -Wait -PassThru",
        quote(msi)
    );
    if relaunch {
        script += &format!("; if ($p.ExitCode -in 0,1641,3010) {{ Start-Process -FilePath '{}' }}", quote(&exe));
    }
    // As -EncodedCommand (UTF-16, base64): no quoting of the command line.
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-EncodedCommand", &base64(&utf16)])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
}

/// Standard base64, padded.
#[cfg(any(windows, test))]
fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(not(windows))]
fn run_msi(_: &Path, _: bool, _: u32) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn start_after(exe: &Path, pid: u32) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    Command::new("sh")
        .args(["-c", "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec \"$2\"", "sh"])
        .arg(pid.to_string())
        .arg(exe)
        // Not the old AppImage's (its mount goes with it).
        .env_remove("APPDIR")
        .env_remove("APPIMAGE")
        .env_remove("ARGV0")
        .env_remove("OWD")
        // Its own group: a terminal's Ctrl+C doesn't reach it.
        .process_group(0)
        .spawn()
        .map(drop)
}

#[cfg(windows)]
fn start_after(exe: &Path, _: u32) -> std::io::Result<()> {
    Command::new(exe).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_from_source_updates_from_the_page() {
        // The test binary is under target/debug.
        if std::env::var_os("REDFORGE_UPDATE_METHOD").is_none() {
            assert!(matches!(detect(), Method::Page(_)));
        }
        assert_eq!(Method::Msi.asset(), Some(AssetKind::Msi));
        assert_eq!(Method::Page(String::new()).asset(), None);
    }

    #[test]
    fn base64_as_powershell_reads_it() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        // `dir` in UTF-16, as -EncodedCommand takes it.
        let utf16: Vec<u8> = "dir".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(base64(&utf16), "ZABpAHIA");
    }
}
