//! The key RedForge's releases are signed with (ed25519), for
//! `packaging/release.sh`:
//!
//! - `keygen <secret file>` makes one, the file readable by its owner only,
//!   and prints the public half for `src/update/release.rs`;
//! - `sign <secret file> <file>` writes `<file>.sig` (the signature in hex);
//! - `verify <public key> <file>` checks `<file>.sig`.
//!
//! `cargo run -p rf-app --example release_key -- <command> ...`

use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) {
        return Err("odd hex length".into());
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|e| e.to_string())).collect()
}

fn secret(path: &Path) -> Result<SigningKey, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let seed: [u8; 32] = unhex(&text)?.try_into().map_err(|_| "the secret is 32 bytes".to_string())?;
    Ok(SigningKey::from_bytes(&seed))
}

fn sig_path(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".sig");
    PathBuf::from(name)
}

fn run(args: &[String]) -> Result<(), String> {
    match args {
        [cmd, out] if cmd == "keygen" => {
            let out = Path::new(out);
            if out.exists() {
                return Err(format!("{} is there already: not replacing a key", out.display()));
            }
            let mut seed = [0u8; 32];
            getrandom::fill(&mut seed).map_err(|e| e.to_string())?;
            let key = SigningKey::from_bytes(&seed);
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            std::fs::write(out, hex(&seed) + "\n").map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
            }
            println!("{}", hex(key.verifying_key().as_bytes()));
            Ok(())
        }
        [cmd, key, file] if cmd == "sign" => {
            let key = secret(Path::new(key))?;
            let data = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let sig = key.sign(&data);
            std::fs::write(sig_path(Path::new(file)), hex(&sig.to_bytes()) + "\n").map_err(|e| e.to_string())?;
            Ok(())
        }
        [cmd, public, file] if cmd == "verify" => {
            let public: [u8; 32] = unhex(public)?.try_into().map_err(|_| "a public key is 32 bytes".to_string())?;
            let public = VerifyingKey::from_bytes(&public).map_err(|e| e.to_string())?;
            let data = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let sig_text = std::fs::read_to_string(sig_path(Path::new(file))).map_err(|e| e.to_string())?;
            let sig: [u8; 64] = unhex(&sig_text)?.try_into().map_err(|_| "a signature is 64 bytes".to_string())?;
            public
                .verify(&data, &Signature::from_bytes(&sig))
                .map_err(|_| format!("{file}: the signature doesn't match"))
        }
        _ => Err("usage: release_key keygen <secret> | sign <secret> <file> | verify <public> <file>".into()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
