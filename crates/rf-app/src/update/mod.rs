//! Updates. RedForge asks GitHub for newer releases a few seconds after it
//! starts (and every six hours while it runs). A new version opens a window
//! with what changed in every version since this one; **Update** downloads
//! it, checks it against the release's signed checksums, installs it and
//! starts it again (or, where RedForge can't update itself, says how). A
//! badge in the menu bar stays for a version put off. After an update,
//! What's new shows once what changed since the version run before.
//!
//! Settings: `Update.Check` (`false`: no check at start), `Update.Skip` (a
//! version not to tell about), `Update.LastRun` (the version run last).
//! Tests: `REDFORGE_UPDATE_URL` (another list of releases, or `file:<json>`)
//! checks even in screenshot runs, `REDFORGE_UPDATE_METHOD` pretends an
//! install kind, `REDFORGE_TEST_WHATS_NEW=<version>` shows What's new as if
//! that version had run last.

pub mod changelog;
pub mod install;
pub mod release;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText};
use semver::Version;

use crate::settings::Settings;
use crate::theme::{self, icon};
use changelog::Entry;
use install::{Method, Ready};
use release::Release;

pub const CHECK: &str = "Update.Check";
pub const SKIP: &str = "Update.Skip";
pub const LAST_RUN: &str = "Update.LastRun";

const FIRST_CHECK: Duration = Duration::from_secs(4);
const EVERY: Duration = Duration::from_secs(6 * 3600);
const CHANGELOG_PAGE: &str = "https://github.com/Simomagy/RedForge/blob/master/CHANGELOG.md";

/// The changelog this RedForge was built with.
const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

enum Msg {
    Checked { result: Result<Vec<Release>, String>, method: Method, manual: bool },
    Progress(u64, u64),
    Done(Result<Ready, String>),
}

/// A newer version.
struct Found {
    version: Version,
    release: Release,
    /// Every newer version's notes, newest first.
    notes: Vec<Entry>,
    method: Method,
}

enum State {
    Idle,
    Checking,
    /// The check asked for found nothing newer.
    UpToDate,
    /// What [`Updater::found`] has, to install or not.
    Found,
    Downloading {
        done: u64,
        total: u64,
    },
    Ready(Ready),
    Failed(String),
}

pub struct Updater {
    current: Version,
    state: State,
    found: Option<Found>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    cancel: Arc<AtomicBool>,
    enabled: bool,
    next_check: Option<Instant>,
    skip: Option<String>,
    /// The update window.
    open: bool,
    /// The version the window opened by itself for.
    shown: Option<Version>,
    /// What's new: its title and versions.
    whats_new: Option<(String, Vec<Entry>)>,
    /// Restart was clicked (when): the update finishes as RedForge closes.
    restart: Option<Instant>,
    relaunch: bool,
}

impl Updater {
    /// `known_user`: RedForge ran here before (What's new is for them).
    pub fn new(settings: &mut Settings, known_user: bool) -> Self {
        let current = Version::parse(env!("CARGO_PKG_VERSION")).expect("the crate's version");
        let testing = std::env::var_os("REDFORGE_SCREENSHOT").is_some();
        let test_url = std::env::var_os("REDFORGE_UPDATE_URL").is_some();
        let last = match std::env::var("REDFORGE_TEST_WHATS_NEW") {
            Ok(v) => Version::parse(&v).ok(),
            Err(_) if testing => Some(current.clone()),
            Err(_) => settings.get(LAST_RUN).and_then(|v| Version::parse(v).ok()),
        };
        let entries = changelog::parse(CHANGELOG);
        let whats_new = match &last {
            Some(l) if *l < current => {
                Some(changelog::between(&entries, l, &current).into_iter().cloned().collect::<Vec<_>>())
            }
            // The first version with updates, for those who had one without.
            None if known_user => Some(entries.iter().filter(|e| e.version == current.to_string()).cloned().collect()),
            _ => None,
        }
        .filter(|v| !v.is_empty())
        .map(|v| (format!("What's new in RedForge {current}"), v));
        if !testing {
            settings.set(LAST_RUN, current.to_string());
        }
        let enabled = settings.get(CHECK) != Some("false");
        let (tx, rx) = channel();
        Self {
            next_check: ((enabled && !testing) || test_url).then(|| Instant::now() + FIRST_CHECK),
            current,
            state: State::Idle,
            found: None,
            tx,
            rx,
            cancel: Arc::default(),
            enabled,
            skip: settings.get(SKIP).map(str::to_owned),
            open: false,
            shown: None,
            whats_new,
            restart: None,
            relaunch: false,
        }
    }

    fn busy(&self) -> bool {
        matches!(self.state, State::Checking | State::Downloading { .. } | State::Ready(_))
    }

    fn check(&mut self, ctx: &egui::Context, manual: bool) {
        self.next_check = self.enabled.then(|| Instant::now() + EVERY);
        if self.busy() {
            return;
        }
        self.state = State::Checking;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = install::fetch_releases();
            let _ = tx.send(Msg::Checked { result, method: install::detect(), manual });
            ctx.request_repaint();
        });
    }

    /// Each frame: the checks that are due, and what the threads say.
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(at) = self.next_check {
            let now = Instant::now();
            if now >= at {
                self.check(ctx, false);
            } else {
                ctx.request_repaint_after(at - now);
            }
        }
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Checked { result, method, manual } => self.checked(result, method, manual),
                Msg::Progress(done, total) => self.state = State::Downloading { done, total },
                Msg::Done(Ok(ready)) => self.state = State::Ready(ready),
                Msg::Done(Err(_)) if self.cancel.load(Ordering::Relaxed) => self.state = State::Found,
                Msg::Done(Err(e)) => {
                    log::warn!("the update: {e}");
                    self.state = State::Failed(e);
                }
            }
        }
    }

    fn checked(&mut self, result: Result<Vec<Release>, String>, method: Method, manual: bool) {
        let releases = match result {
            Ok(r) => r,
            Err(e) => {
                log::info!("checking for updates: {e}");
                self.state = if manual { State::Failed(e) } else { State::Idle };
                return;
            }
        };
        let newer = release::newer(releases, &self.current);
        let Some((version, latest)) = newer.first().cloned() else {
            log::info!("RedForge {} is the newest", self.current);
            self.found = None;
            self.state = if manual { State::UpToDate } else { State::Idle };
            return;
        };
        log::info!("RedForge {version} is out ({method:?})");
        let notes = newer
            .iter()
            .map(|(v, r)| changelog::parse_notes(r.body.as_deref().unwrap_or_default(), &v.to_string(), r.date()))
            .collect();
        self.found = Some(Found { version: version.clone(), release: latest, notes, method });
        self.state = State::Found;
        let skipped = self.skip.as_deref() == Some(version.to_string().as_str());
        if manual || (!skipped && self.shown.as_ref() != Some(&version)) {
            self.open = true;
            self.shown = Some(version);
        }
    }

    fn download(&mut self, ctx: &egui::Context) {
        let Some(f) = &self.found else { return };
        let (release, version, method) = (f.release.clone(), f.version.clone(), f.method.clone());
        let total = release::asset_name(method.asset().unwrap_or(release::AssetKind::Msi), &version);
        let total = release.asset(&total).map_or(0, |a| a.size);
        self.state = State::Downloading { done: 0, total };
        self.cancel.store(false, Ordering::Relaxed);
        let (tx, cancel, ctx) = (self.tx.clone(), self.cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let progress = |done, total| {
                let _ = tx.send(Msg::Progress(done, total));
                ctx.request_repaint();
            };
            let result = install::download(&release, &version, &method, &cancel, progress);
            let _ = tx.send(Msg::Done(result));
            ctx.request_repaint();
        });
    }

    /// A version found that wasn't skipped.
    fn news(&self) -> Option<&Found> {
        self.found.as_ref().filter(|f| self.skip.as_deref() != Some(f.version.to_string().as_str()))
    }

    /// The menu bar's badge (at its right end): a version to update to, the
    /// download going, or the restart it waits for.
    pub fn badge(&mut self, ui: &mut egui::Ui) {
        let text = match (&self.state, self.news()) {
            (State::Downloading { done, total }, _) => {
                format!("{}  Downloading {}%", icon::DOWNLOAD_SIMPLE, percent(*done, *total))
            }
            (State::Ready(Ready::Opened(_)), _) => return,
            (State::Ready(_), _) => format!("{}  Restart to update", icon::ARROW_CLOCKWISE),
            (_, Some(f)) => format!("{}  Update to {}", icon::ARROW_CIRCLE_UP, f.version),
            _ => return,
        };
        let b = egui::Button::new(RichText::new(text).font(theme::strong(theme::SIZE - 1.0)).color(theme::ON_ACCENT))
            .fill(theme::ACCENT)
            .corner_radius(theme::R_CONTROL);
        if ui.add(b).on_hover_text("What's new, and the update").clicked() {
            self.open = true;
        }
    }

    /// Help > Check for updates…: the update window, checking now.
    pub fn check_now(&mut self, ctx: &egui::Context) {
        self.open = true;
        self.check(ctx, true);
    }

    /// Help > What's new: the last versions' changes.
    pub fn show_whats_new(&mut self) {
        let recent = changelog::parse(CHANGELOG).into_iter().take(6).collect();
        self.whats_new = Some(("What's new in RedForge".into(), recent));
    }

    /// Whether it checks at start (Preferences › Updates).
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// The version the user chose to skip, if any.
    pub fn skipped(&self) -> Option<&str> {
        self.skip.as_deref()
    }

    /// Offers the skipped version again.
    pub fn forget_skipped(&mut self, settings: &mut Settings) {
        self.skip = None;
        settings.set(SKIP, "");
    }

    pub fn set_enabled(&mut self, on: bool, settings: &mut Settings) {
        self.enabled = on;
        settings.set(CHECK, if on { "true" } else { "false" });
        if on && self.next_check.is_none() {
            self.next_check = Some(Instant::now() + EVERY);
        } else if !on {
            self.next_check = None;
        }
    }

    /// The update window and What's new; true when RedForge should close to
    /// finish the update.
    pub fn windows(&mut self, ctx: &egui::Context, settings: &mut Settings, ready: bool) -> bool {
        let mut close = false;
        if self.open {
            close = self.update_window(ctx, settings);
        }
        if ready && !self.open {
            self.whats_new_window(ctx);
        }
        close
    }

    /// Called each frame after a restart was asked: a quit that was
    /// cancelled (the unsaved changes' question) doesn't start RedForge
    /// again when it closes later.
    pub fn still_running(&mut self, asking: bool) {
        if asking {
            self.restart = self.restart.map(|_| Instant::now());
        } else if self.restart.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) {
            self.restart = None;
            self.relaunch = false;
        }
    }

    /// RedForge closing: the update's last step (the MSI installed, the new
    /// version started).
    pub fn on_exit(&self) {
        if let State::Ready(ready) = &self.state {
            install::at_exit(ready, self.relaunch);
        }
    }

    fn update_window(&mut self, ctx: &egui::Context, settings: &mut Settings) -> bool {
        let mut close = false;
        let mut open = true;
        let current = self.current.clone();
        let height = (ctx.content_rect().height() * 0.5).max(180.0);
        egui::Window::new("RedForge update")
            .id(egui::Id::new("update-window"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(theme::card(18))
            .show(ctx, |ui| {
                ui.set_width(580.0);
                let (glyph, title, sub) = match (&self.state, &self.found) {
                    (State::Checking, _) => {
                        (icon::CIRCLE_NOTCH, "Looking for a new version…".to_owned(), format!("You have {current}"))
                    }
                    (State::UpToDate, _) => (
                        icon::SEAL_CHECK,
                        "RedForge is up to date".to_owned(),
                        format!("{current} is the newest version"),
                    ),
                    (_, Some(f)) => {
                        let n = f.notes.len();
                        let more = if n > 1 { format!(" · {n} versions newer") } else { String::new() };
                        let date = f.release.date().map(|d| format!(" · out {d}")).unwrap_or_default();
                        (
                            icon::ARROW_CIRCLE_UP,
                            format!("RedForge {} is out", f.version),
                            format!("You have {current}{more}{date}"),
                        )
                    }
                    (State::Failed(_), None) => {
                        (icon::WARNING_CIRCLE, "Can't check for updates".to_owned(), format!("You have {current}"))
                    }
                    _ => (icon::ARROW_CIRCLE_UP, "Updates".to_owned(), format!("You have {current}")),
                };
                header(ui, glyph, &title, &sub, &mut open);
                ui.add_space(10.0);
                if let Some(f) = &self.found {
                    egui::Frame::new().fill(theme::BG).corner_radius(theme::RADIUS).inner_margin(12).show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(height).auto_shrink([false, true]).show(ui, |ui| {
                            changelog::show(ui, &f.notes.iter().collect::<Vec<_>>(), None);
                        });
                    });
                    ui.add_space(12.0);
                }
                close = self.actions(ui, settings, &mut open);
                ui.add_space(8.0);
                let mut on = self.enabled;
                if ui
                    .checkbox(&mut on, RichText::new("Check for updates when RedForge starts").color(theme::WEAK))
                    .changed()
                {
                    self.set_enabled(on, settings);
                }
            });
        if !open {
            self.open = false;
        }
        close
    }

    /// The window's state line and buttons.
    fn actions(&mut self, ui: &mut egui::Ui, settings: &mut Settings, open: &mut bool) -> bool {
        let ctx = ui.ctx().clone();
        let page = self.found.as_ref().map(|f| f.release.html_url.clone());
        let open_page = |ui: &mut egui::Ui| {
            if let Some(p) = &page
                && ui.add(theme::primary(&format!("{}  Open the download page", icon::ARROW_SQUARE_OUT))).clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(p));
            }
        };
        let mut close = false;
        match &self.state {
            State::Checking => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Asking GitHub…").color(theme::WEAK));
                });
                return false;
            }
            State::UpToDate => {
                buttons(ui, |ui| {
                    if ui.add(theme::primary("OK")).clicked() {
                        *open = false;
                    }
                });
                return false;
            }
            State::Downloading { done, total } => {
                let mb = |b: u64| b as f64 / 1_048_576.0;
                let frac = if *total > 0 { *done as f32 / *total as f32 } else { 0.0 };
                ui.add(
                    egui::ProgressBar::new(frac)
                        .text(format!("Downloading… {:.1} of {:.1} MB", mb(*done), mb(*total)))
                        .fill(theme::ACCENT),
                );
                ui.add_space(6.0);
                buttons(ui, |ui| {
                    if ui.add(theme::secondary("Cancel")).clicked() {
                        self.cancel.store(true, Ordering::Relaxed);
                    }
                    if ui.add(theme::secondary("Hide")).clicked() {
                        *open = false;
                    }
                });
                return false;
            }
            State::Ready(ready) => {
                let (note, restart) = match ready {
                    Ready::Msi(_) => (
                        "Downloaded and checked. RedForge closes, Windows asks to install the update, and the new \
                         version starts. (If you close RedForge later instead, it installs then.)",
                        true,
                    ),
                    Ready::Installed(_) => ("Installed. Restart RedForge to use the new version.", true),
                    Ready::Opened(_) => (
                        "The package opened in your software centre: install it there, then start RedForge again.",
                        false,
                    ),
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(icon::SHIELD_CHECK).color(Color32::from_rgb(0x6C, 0xC6, 0x7A)));
                    ui.label(note);
                });
                ui.add_space(8.0);
                buttons(ui, |ui| {
                    if restart && ui.add(theme::primary(&format!("{}  Restart now", icon::ARROW_CLOCKWISE))).clicked() {
                        self.restart = Some(Instant::now());
                        self.relaunch = true;
                        close = true;
                    }
                    if ui.add(theme::secondary("Later")).clicked() {
                        *open = false;
                    }
                });
                return close;
            }
            State::Failed(e) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(icon::WARNING_CIRCLE).color(ui.visuals().error_fg_color));
                    ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
                });
                ui.add_space(8.0);
                if self.found.is_none() {
                    buttons(ui, |ui| {
                        if ui.add(theme::primary("Try again")).clicked() {
                            self.check(&ctx, true);
                        }
                        if ui.add(theme::secondary("Close")).clicked() {
                            *open = false;
                        }
                    });
                    return false;
                }
            }
            State::Idle | State::Found => {}
        }
        let Some(f) = &self.found else { return false };
        let version = f.version.to_string();
        let retry = matches!(self.state, State::Failed(_));
        enum Do {
            Download,
            Copy(String),
            Page,
        }
        let what = match &f.method {
            _ if f.method.asset().is_some() && f.release.signed() => Do::Download,
            Method::Pacman { command, .. } => Do::Copy(command.clone()),
            _ => Do::Page,
        };
        // Why it isn't one click, when it isn't.
        let why = match &f.method {
            Method::Pacman { package, .. } => Some(format!("RedForge came from the AUR ({package}): update it there.")),
            Method::Page(why) => Some(why.clone()),
            _ if !f.release.signed() => Some("This release can't be installed from here: get it from its page.".into()),
            Method::Msi => Some("Windows will ask for permission to install it.".into()),
            _ => None,
        };
        if let Some(why) = why {
            ui.label(RichText::new(why).color(theme::WEAK));
            ui.add_space(6.0);
        }
        if let Do::Copy(cmd) = &what {
            egui::Frame::new().fill(theme::FIELD).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 6)).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(cmd).monospace().color(Color32::from_rgb(0xF2, 0xC2, 0x9A)));
                },
            );
            ui.add_space(8.0);
        }
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("Skip this version").color(theme::WEAK)).frame(false)).clicked() {
                settings.set(SKIP, version.as_str());
                self.skip = Some(version.clone());
                *open = false;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                match &what {
                    Do::Download => {
                        let label = if retry { "Try again" } else { "Update and restart" };
                        if ui.add(theme::primary(&format!("{}  {label}", icon::DOWNLOAD_SIMPLE))).clicked() {
                            self.download(&ctx);
                        }
                    }
                    Do::Copy(cmd) => {
                        if ui.add(theme::primary(&format!("{}  Copy the command", icon::COPY))).clicked() {
                            ctx.copy_text(cmd.clone());
                        }
                    }
                    Do::Page => open_page(ui),
                }
                if ui.add(theme::secondary("Later")).clicked() {
                    *open = false;
                }
            });
        });
        false
    }

    fn whats_new_window(&mut self, ctx: &egui::Context) {
        let Some((title, entries)) = &self.whats_new else { return };
        let mut open = true;
        let mut done = false;
        let current = self.current.to_string();
        let height = (ctx.content_rect().height() * 0.55).max(180.0);
        egui::Window::new("What's new")
            .id(egui::Id::new("whats-new-window"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(theme::card(18))
            .show(ctx, |ui| {
                ui.set_width(580.0);
                let sub = if entries.len() > 1 {
                    format!("What changed in the last {} versions", entries.len())
                } else {
                    "What changed in this version".into()
                };
                header(ui, icon::SPARKLE, title, &sub, &mut open);
                ui.add_space(10.0);
                egui::Frame::new().fill(theme::BG).corner_radius(theme::RADIUS).inner_margin(12).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(height).auto_shrink([false, true]).show(ui, |ui| {
                        changelog::show(ui, &entries.iter().collect::<Vec<_>>(), Some(&current));
                    });
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.hyperlink_to(RichText::new("Every version's changes").color(theme::WEAK), CHANGELOG_PAGE);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(theme::primary("Got it")).clicked() {
                            done = true;
                        }
                    });
                });
            });
        if done || !open {
            self.whats_new = None;
        }
    }
}

/// A row of buttons from the right (only as tall as they are).
fn buttons(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add));
}

fn percent(done: u64, total: u64) -> u64 {
    (done * 100).checked_div(total).unwrap_or(0).min(100)
}

/// A dialog's top: a big icon, a title and a line under it, and a close
/// button.
fn header(ui: &mut egui::Ui, glyph: &str, title: &str, sub: &str, open: &mut bool) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(glyph).size(34.0).color(theme::ACCENT));
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(title).font(theme::heading(theme::SIZE + 8.0)).color(Color32::WHITE));
            ui.label(RichText::new(sub).color(theme::WEAK));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            if ui
                .add(egui::Button::new(RichText::new(icon::X).size(16.0)).frame(false))
                .on_hover_text("Close")
                .clicked()
            {
                *open = false;
            }
        });
    });
}
