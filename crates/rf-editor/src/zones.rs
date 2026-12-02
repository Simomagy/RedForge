//! The numbers of the ambient mask volume zones maps bring (`amv_zone_<n>`).
//!
//! The game loads `amv_zone_0`, `amv_zone_1`... up to the first one missing.
//! Its own end at 182, so a map's has to be 183, the next map's 184, and a map
//! that's stopped or not on the server takes with it every one after it: their
//! interiors are then lit as if outdoors, by day. (Seen in RedM: with 183 and
//! 186 to 190 missing, 191's files were never asked for; with all of 183 to 250
//! there, all were.)
//!
//! The way around is a resource of its own with an empty zone for each number
//! ([`write_filler`]): the maps' replace its, and the numbers have no gaps
//! whatever maps there are. Which of two files of the same name is used isn't
//! about the order in `server.cfg`: RedM keeps the streamed files sorted by
//! path, so it's the one of the resource whose name comes last. Hence its name.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glam::Vec3;
use rf_formats::formats::ytd::Texture;

use crate::amv::{self, Baked, FIRST_FREE_ZONE, LAST_GAME_ZONE, Volume};

/// The resource with the empty zones: its name comes before the maps', so that
/// theirs are used (named `redforge_amv_zones`, it took the place of those of
/// the maps from A to Q).
pub const FILLER: &str = "000_redforge_amv_zones";
/// The last number it has.
pub const FILLED_TO: u32 = 250;

/// An empty zone's two files (ymt, ytd). The game has no zone without items:
/// this one has a switched off volume, far under the map.
fn empty_zone(number: u32) -> Result<(Vec<u8>, Vec<u8>), String> {
    let volume = Volume { centre: Vec3::new(0.0, 0.0, -1000.0), half: Vec3::splat(0.5), heading: 0.0, cells: [1; 3] };
    let uuid = amv::uuid_for(number, 0);
    let mut item = amv::zone_item(&volume, uuid).ok_or("no schema for an ambient mask volume")?;
    item.set_bool("enabled", false);
    let ymt = amv::zone_file(number, vec![item]).map_err(|e| e.to_string())?;
    let dark = Baked { cells: [1; 3], values: vec![[0.0; 6]] };
    let textures: Vec<Texture> = dark.textures(uuid).into();
    Ok((ymt, amv::zone_textures(textures)))
}

/// Writes the resource with the empty zones in a folder of resources, or where
/// the server has it already: there can't be two. Returns its folder.
pub fn write_filler(resources: &Path) -> Result<PathBuf, String> {
    let filler = zones_in(resources).filler.unwrap_or_else(|| resources.join(FILLER));
    let stream = filler.join("stream");
    let io = |e: std::io::Error, p: &Path| format!("{}: {e}", p.display());
    std::fs::create_dir_all(&stream).map_err(|e| io(e, &stream))?;
    for number in FIRST_FREE_ZONE..=FILLED_TO {
        let (ymt, ytd) = empty_zone(number)?;
        for (ext, data) in [("ymt", ymt), ("ytd", ytd)] {
            let to = stream.join(format!("{}.{ext}", amv::zone_name(number)));
            std::fs::write(&to, data).map_err(|e| io(e, &to))?;
        }
    }
    let manifest = filler.join("fxmanifest.lua");
    let text = format!(
        "fx_version 'cerulean'\r\ngame 'rdr3'\r\n{}\r\n\r\n\
         -- Made by RedForge. The game loads the ambient zones (amv_zone_<n>) only up to\r\n\
         -- the first number missing, and an interior whose zone isn't loaded is lit as\r\n\
         -- if outdoors. This has an empty one for every number from {FIRST_FREE_ZONE} to {FILLED_TO}.\r\n\
         -- Keep its name: of two files named the same, the game gets the one of the\r\n\
         -- resource whose name comes last in the alphabet, so the maps' replace these.\r\n\
         description 'Empty ambient zones, so that no number is missing'\r\n\
         this_is_a_map 'yes'\r\n",
        crate::redm::WARNING
    );
    std::fs::write(&manifest, text).map_err(|e| io(e, &manifest))?;
    Ok(filler)
}

/// The zones after the game's in the resources of a folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zones {
    /// By number, the resources that have it.
    pub by_number: BTreeMap<u32, Vec<String>>,
    /// Where [`FILLER`] is, if it's there.
    pub filler: Option<PathBuf>,
}

fn is_category(folder: &Path) -> bool {
    folder.file_name().is_some_and(|n| n.to_string_lossy().starts_with('[') && n.to_string_lossy().ends_with(']'))
}

/// Looks for zones in all of a server's resources, from the folder that has
/// them or one of its `[categories]`.
pub fn zones_in(resources: &Path) -> Zones {
    let mut found = Zones::default();
    let mut root = resources;
    while is_category(root)
        && let Some(parent) = root.parent()
    {
        root = parent;
    }
    let mut folders = vec![(root.to_owned(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        for e in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            if !path.is_dir() {
                continue;
            }
            if is_category(&path) {
                if depth < 6 {
                    folders.push((path, depth + 1));
                }
            } else if name == FILLER {
                found.filler = Some(path);
            } else {
                // A resource's zones are in its stream folder, or one in it.
                for number in numbers_in(&path.join("stream"), 3) {
                    let list = found.by_number.entry(number).or_default();
                    if !list.contains(&name) {
                        list.push(name.clone());
                    }
                }
            }
        }
    }
    for list in found.by_number.values_mut() {
        list.sort();
    }
    found
}

fn numbers_in(stream: &Path, depth: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(stream).into_iter().flatten().flatten() {
        let path = e.path();
        if path.is_dir() {
            if depth > 0 {
                out.extend(numbers_in(&path, depth - 1));
            }
        } else {
            out.extend(own_number(&path));
        }
    }
    out
}

/// The number of a zone file that isn't one of the game's.
pub fn own_number(file: &Path) -> Option<u32> {
    crate::amvzone::zone_number(file).filter(|n| *n > LAST_GAME_ZONE)
}

impl Zones {
    /// The first number no resource has.
    pub fn free(&self) -> u32 {
        (FIRST_FREE_ZONE..).find(|n| !self.by_number.contains_key(n)).unwrap_or(FIRST_FREE_ZONE)
    }

    /// The number for a resource: the one it has, or the first no one has.
    pub fn number_for(&self, resource: &str) -> u32 {
        let own = self.by_number.iter().find(|(_, who)| who.iter().any(|w| w == resource));
        own.map_or_else(|| self.free(), |(n, _)| *n)
    }

    /// What to tell of a resource's zone, next to the others'.
    pub fn notes(&self, resource: &str, number: u32) -> Vec<String> {
        let mut notes = Vec::new();
        let others: Vec<&str> =
            self.by_number.get(&number).into_iter().flatten().map(String::as_str).filter(|r| *r != resource).collect();
        if !others.is_empty() {
            notes.push(format!(
                "ambient zone {number} is {}'s too: only that of the resource last in the alphabet is used, give this \
                 one another (Ambient zone), {} is free",
                others.join(", "),
                self.free()
            ));
        }
        let filled = if self.filler.is_some() { FILLED_TO } else { LAST_GAME_ZONE };
        let missing: Vec<u32> = (filled + 1..number).filter(|n| !self.by_number.contains_key(n)).collect();
        if !missing.is_empty() {
            notes.push(format!(
                "ambient zone {number} is loaded only if the server has every number before it, and no resource there \
                 has {}: by day its interiors are lit as outdoors. Give it a lower number, or use Fill the gaps \
                 under Ambient zone",
                ranges(&missing)
            ));
        }
        notes
    }
}

/// `183, 186 to 190`.
fn ranges(numbers: &[u32]) -> String {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &n in numbers {
        match out.last_mut() {
            Some(r) if r.1 + 1 == n => r.1 = n,
            _ => out.push((n, n)),
        }
    }
    let text = out.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a} to {b}") });
    text.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_and_the_filler() {
        let dir = tempfile::tempdir().unwrap();
        let put = |resource: &str, number: u32| {
            let stream = dir.path().join(resource).join("stream");
            std::fs::create_dir_all(&stream).unwrap();
            std::fs::write(stream.join(format!("amv_zone_{number}.ymt")), b"").unwrap();
        };
        put("[maps]/saloon", 184);
        put("[maps]/mine", 185);
        put("church", 191);
        // A game zone edited is no one's number.
        put("[maps]/mine", 13);
        let z = zones_in(dir.path());
        assert_eq!(z.by_number.keys().copied().collect::<Vec<_>>(), [184, 185, 191]);
        assert_eq!((&z.filler, z.free()), (&None, 183));
        assert_eq!((z.number_for("church"), z.number_for("barn")), (191, 183));
        // The same from one of the categories.
        assert_eq!(zones_in(&dir.path().join("[maps]")), z);
        let notes = z.notes("church", 191);
        assert!(notes.len() == 1 && notes[0].contains("183, 186 to 190"), "{notes:?}");
        assert!(z.notes("school", 183).is_empty());
        assert!(z.notes("barn", 184)[0].contains("saloon"));

        let filler = write_filler(&dir.path().join("[maps]")).unwrap();
        // Again from elsewhere: it stays where it is.
        assert_eq!(write_filler(dir.path()).unwrap(), filler);
        let z = zones_in(dir.path());
        assert!(z.filler.as_ref() == Some(&filler) && z.by_number.len() == 3 && z.notes("church", 191).is_empty());
        assert!(z.notes("church", 252)[0].contains("has 251:"));
        // Each is a zone as the game's: an item, and its textures.
        let stream = filler.join("stream");
        let hashes = rf_formats::hash::HashIndex::new();
        let ymt = std::fs::read(stream.join("amv_zone_200.ymt")).unwrap();
        let root = crate::amvzone::read_zone(&ymt, &hashes).unwrap();
        let items = crate::amvzone::items(&root);
        assert_eq!(items.len(), 1);
        assert!(!items[0].as_ref().unwrap().bool("enabled"));
        let ytd = std::fs::read(stream.join("amv_zone_200.ytd")).unwrap();
        let ytd =
            rf_formats::rsc8::read_resource(&ytd, |r, _| rf_formats::formats::ytd::TextureDictionary::read(r, &hashes))
                .unwrap();
        assert_eq!(ytd.textures.unwrap().len(), 2);
    }
}
