//! Bakes kept between exports. An export draws its interiors' reflection
//! probes and bakes their ambient mask volumes each time (they go into the
//! resource, and the project's files stay as they are), minutes for a big
//! interior. So what a bake gives is kept in a folder, under the hash of all
//! it was made from and of RedForge's version (a new version may bake
//! otherwise), and taken from there while those are the same. What hasn't
//! been used for [`KEPT_FOR`] goes.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use glam::Vec3;
use sha2::{Digest, Sha256};

/// How long a bake not used again is kept.
const KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 3600);

/// The kept bakes' extension.
const EXTENSION: &str = "bake";

/// The hash of what a bake is made from. Its parts go through a buffer:
/// a model's triangles are millions of numbers.
pub struct Key {
    hash: Sha256,
    buffer: Vec<u8>,
}

impl Key {
    /// For a kind of bake (each its own, so that two kinds never meet).
    pub fn new(kind: &str) -> Self {
        let mut key = Self { hash: Sha256::new(), buffer: Vec::with_capacity(1 << 16) };
        key.bytes(env!("CARGO_PKG_VERSION").as_bytes()).bytes(kind.as_bytes());
        key
    }

    fn put(&mut self, data: &[u8]) {
        if self.buffer.len() + data.len() > self.buffer.capacity() {
            self.hash.update(&self.buffer);
            self.buffer.clear();
        }
        if data.len() > self.buffer.capacity() {
            self.hash.update(data);
        } else {
            self.buffer.extend_from_slice(data);
        }
    }

    /// Bytes, with their length (so that two parts can't be taken for others).
    pub fn bytes(&mut self, data: &[u8]) -> &mut Self {
        self.put(&(data.len() as u64).to_le_bytes());
        self.put(data);
        self
    }

    pub fn u32(&mut self, n: u32) -> &mut Self {
        self.put(&n.to_le_bytes());
        self
    }

    pub fn floats(&mut self, values: impl IntoIterator<Item = f32>) -> &mut Self {
        for v in values {
            self.put(&v.to_bits().to_le_bytes());
        }
        self
    }

    pub fn points<'a>(&mut self, points: impl IntoIterator<Item = &'a Vec3>) -> &mut Self {
        self.floats(points.into_iter().flat_map(|p| p.to_array()))
    }

    /// Triangles, with how many there are.
    pub fn triangles(&mut self, triangles: &[[Vec3; 3]]) -> &mut Self {
        self.u32(triangles.len() as u32).points(triangles.iter().flatten())
    }

    pub fn finish(mut self) -> [u8; 32] {
        self.hash.update(&self.buffer);
        self.hash.finalize().into()
    }
}

/// The name of the file a bake is kept in.
fn file(key: &[u8; 32]) -> String {
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex}.{EXTENSION}")
}

/// A bake kept in `folder` (none: nothing is kept) under `key` ([`Key::finish`]).
pub fn take(folder: Option<&Path>, key: &[u8; 32]) -> Option<Vec<u8>> {
    let path = folder?.join(file(key));
    let data = std::fs::read(&path).ok()?;
    // Used now: kept another while.
    let _ = std::fs::File::options().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
    Some(data)
}

/// Keeps a bake in `folder` under `key`. Written beside first, then renamed,
/// so that one stopped halfway is never taken for whole.
pub fn keep(folder: Option<&Path>, key: &[u8; 32], data: &[u8]) {
    let Some(folder) = folder else { return };
    let path = folder.join(file(key));
    let beside = path.with_extension(format!("{}.{EXTENSION}", std::process::id()));
    let written = std::fs::create_dir_all(folder)
        .and_then(|_| std::fs::write(&beside, data))
        .and_then(|_| std::fs::rename(&beside, &path));
    if let Err(e) = written {
        log::warn!("keeping a bake in {}: {e}", folder.display());
        let _ = std::fs::remove_file(&beside);
    }
}

/// Takes away the bakes not used for [`KEPT_FOR`], and what a bake stopped
/// as it was being written left.
pub fn tidy(folder: Option<&Path>) {
    let Some(entries) = folder.and_then(|f| std::fs::read_dir(f).ok()) else { return };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path: PathBuf = entry.path();
        if path.extension().is_none_or(|e| e != EXTENSION) {
            continue;
        }
        let used = entry.metadata().and_then(|m| m.modified()).ok();
        let old = used.is_none_or(|t| now.duration_since(t).unwrap_or_default() > KEPT_FOR);
        let partial = path.file_stem().is_some_and(|s| s.to_string_lossy().contains('.'));
        let left =
            partial && used.is_some_and(|t| now.duration_since(t).unwrap_or_default() > Duration::from_secs(3600));
        if old || left {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Named files (a probe's texture dictionaries), as one.
pub fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (name, data) in files {
        for part in [name.as_bytes(), data] {
            out.extend_from_slice(&(part.len() as u64).to_le_bytes());
            out.extend_from_slice(part);
        }
    }
    out
}

/// What [`pack`] made; `None` if it isn't whole.
pub fn unpack(mut data: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    fn part<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
        let (length, rest) = data.split_first_chunk::<8>()?;
        let length = usize::try_from(u64::from_le_bytes(*length)).ok()?;
        let (part, rest) = (rest.len() >= length).then(|| rest.split_at(length))?;
        *data = rest;
        Some(part)
    }
    let (count, rest) = data.split_first_chunk::<4>()?;
    data = rest;
    let files = (0..u32::from_le_bytes(*count))
        .map(|_| Some((String::from_utf8(part(&mut data)?.to_vec()).ok()?, part(&mut data)?.to_vec())))
        .collect::<Option<Vec<_>>>()?;
    data.is_empty().then_some(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u32) -> [u8; 32] {
        let mut key = Key::new("test");
        key.u32(n);
        key.finish()
    }

    #[test]
    fn a_bake_is_kept_and_taken_again() {
        let dir = tempfile::tempdir().unwrap();
        let folder = Some(dir.path());
        let files = vec![("a_ul.ytd".to_owned(), vec![1, 2, 3]), ("a.ytd".to_owned(), Vec::new())];
        assert_eq!(unpack(&pack(&files)), Some(files.clone()));
        assert_eq!(unpack(&pack(&files)[..9]), None);

        assert_eq!(take(folder, &key(1)), None);
        keep(folder, &key(1), &pack(&files));
        assert_eq!(take(folder, &key(1)).and_then(|d| unpack(&d)), Some(files));
        // Made of something else, it's another bake.
        assert_eq!(take(folder, &key(2)), None);
        // Nowhere to keep them: nothing kept.
        keep(None, &key(3), b"x");
        assert_eq!(take(None, &key(3)), None);

        // One not used for long goes; one used now stays.
        let old = dir.path().join(file(&key(1)));
        let long_ago = SystemTime::now() - KEPT_FOR - Duration::from_secs(60);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(long_ago).unwrap();
        keep(folder, &key(4), b"y");
        tidy(folder);
        assert!(!old.exists());
        assert_eq!(take(folder, &key(4)).as_deref(), Some(&b"y"[..]));
    }

    #[test]
    fn parts_are_told_apart() {
        let of = |parts: &[&[u8]]| {
            let mut key = Key::new("test");
            for p in parts {
                key.bytes(p);
            }
            key.finish()
        };
        assert_ne!(of(&[b"ab", b"c"]), of(&[b"a", b"bc"]));
        // Through the buffer or not, the same.
        let big = vec![7u8; 200_000];
        let mut one = Key::new("test");
        one.bytes(&big);
        let mut other = Key::new("test");
        other.put(&(big.len() as u64).to_le_bytes());
        for chunk in big.chunks(1000) {
            other.put(chunk);
        }
        assert_eq!(one.finish(), other.finish());
    }
}
