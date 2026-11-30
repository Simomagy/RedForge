//! RedForge's releases on GitHub: which are newer than this one, their
//! files, and the signed list of the files' checksums every release has
//! (`SHA256SUMS`, signed into `SHA256SUMS.sig` by `packaging/release.sh`).

use std::collections::HashMap;

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const REPO: &str = "Simomagy/RedForge";
/// The public halves of the keys releases are signed with (ed25519, hex).
/// A new key goes in next to the old one, in a release the old one signs.
pub const PUBLIC_KEYS: &[&str] = &["a6e2499179c7f629bae561962b4478f1f4faeed790536b8bbf2099021400b23e"];
pub const SUMS: &str = "SHA256SUMS";
pub const SUMS_SIG: &str = "SHA256SUMS.sig";

/// A release as GitHub's API lists it.
#[derive(Clone, Debug, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    /// `2026-11-30T09:01:04Z`.
    #[serde(default)]
    pub published_at: Option<String>,
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

impl Release {
    pub fn version(&self) -> Option<Version> {
        Version::parse(self.tag_name.trim().trim_start_matches('v')).ok()
    }
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }
    /// The day it came out (`2026-11-30`).
    pub fn date(&self) -> Option<&str> {
        self.published_at.as_deref().and_then(|d| d.get(..10))
    }
    /// It can be installed from here: its checksums are there, signed.
    pub fn signed(&self) -> bool {
        self.asset(SUMS).is_some() && self.asset(SUMS_SIG).is_some()
    }
}

/// The releases newer than `current`, newest first (drafts and pre-releases
/// left out).
pub fn newer(releases: Vec<Release>, current: &Version) -> Vec<(Version, Release)> {
    let mut out: Vec<(Version, Release)> = releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| Some((r.version()?, r)))
        .filter(|(v, _)| v > current && v.pre.is_empty())
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

/// The file a kind of install updates from, in a version's release.
pub fn asset_name(kind: AssetKind, version: &Version) -> String {
    match kind {
        AssetKind::Msi => format!("RedForge-{version}-x64.msi"),
        AssetKind::AppImage => format!("RedForge-{version}-x86_64.AppImage"),
        AssetKind::Deb => format!("redforge_{version}-1_amd64.deb"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    Msi,
    AppImage,
    Deb,
}

#[cfg(test)]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// `sha256sum`'s lines: each file's name and checksum.
pub fn parse_sums(text: &str) -> HashMap<String, [u8; 32]> {
    text.lines()
        .filter_map(|line| {
            let (hash, name) = line.trim().split_once(char::is_whitespace)?;
            let name = name.trim_start().trim_start_matches('*');
            let hash: [u8; 32] = unhex(hash)?.try_into().ok()?;
            Some((name.to_owned(), hash))
        })
        .collect()
}

/// Whether `data` was signed (`sig`, hex) by one of [`PUBLIC_KEYS`].
pub fn verify(data: &[u8], sig: &str, keys: &[&str]) -> Result<(), String> {
    let sig: [u8; 64] = unhex(sig).and_then(|b| b.try_into().ok()).ok_or("The signature can't be read.")?;
    let sig = Signature::from_bytes(&sig);
    let signed = keys.iter().any(|k| {
        let Some(k) = unhex(k).and_then(|b| <[u8; 32]>::try_from(b).ok()) else { return false };
        VerifyingKey::from_bytes(&k).is_ok_and(|k| k.verify(data, &sig).is_ok())
    });
    if signed { Ok(()) } else { Err("The release's checksums aren't signed by RedForge's key.".into()) }
}

/// A file's checksum as it's written.
#[derive(Default)]
pub struct Hasher(Sha256);

impl Hasher {
    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }
    pub fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            body: None,
            draft: false,
            prerelease: false,
            published_at: Some("2026-11-30T09:01:04Z".into()),
            html_url: String::new(),
            assets: Vec::new(),
        }
    }

    #[test]
    fn newer_releases_newest_first() {
        let mut pre = release("v2.11.0");
        pre.prerelease = true;
        let list = vec![release("v2.9.2"), release("v2.10.1"), release("v2.10.0"), pre, release("junk")];
        let n = newer(list, &Version::new(2, 9, 2));
        let tags: Vec<&str> = n.iter().map(|(_, r)| r.tag_name.as_str()).collect();
        assert_eq!(tags, ["v2.10.1", "v2.10.0"]);
        assert_eq!(n[0].1.date(), Some("2026-11-30"));
        assert_eq!(asset_name(AssetKind::Deb, &n[0].0), "redforge_2.10.1-1_amd64.deb");
    }

    #[test]
    fn signed_checksums() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let public = hex(key.verifying_key().as_bytes());
        let sums = "0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9  RedForge-2.10.0-x64.msi\n\
                    ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff *redforge_2.10.0-1_amd64.deb\n";
        let sig = hex(&key.sign(sums.as_bytes()).to_bytes());
        assert!(verify(sums.as_bytes(), &sig, &[&public]).is_ok());
        assert!(verify(b"something else", &sig, &[&public]).is_err());
        assert!(verify(sums.as_bytes(), &sig, PUBLIC_KEYS).is_err());
        let map = parse_sums(sums);
        assert_eq!(map["RedForge-2.10.0-x64.msi"][0], 0x0a);
        assert_eq!(map["redforge_2.10.0-1_amd64.deb"], [0xff; 32]);
        let mut h = Hasher::default();
        h.update(b"abc");
        assert_eq!(hex(&h.finish()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
