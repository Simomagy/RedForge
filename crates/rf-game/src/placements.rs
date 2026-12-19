//! Where the game places each archetype: in interiors (the entities of the
//! ytyps' `CMloArchetypeDef`s and their entity sets) and in maps (the
//! entities of every ymap). The Assets panel sorts by it ("most used") and
//! tells what goes indoors from what goes outdoors with it.

use std::collections::HashMap;
use std::sync::Mutex;

use rayon::prelude::*;
use rf_formats::formats::databag::DataBag;
use rf_formats::hash::HashIndex;
use rf_formats::rpf8::{FileRef, Rpf8FileSystem};

use crate::{Archetype, GameData, load_doc};

/// `"archetypes"` of a `CMapTypes`.
const ARCHETYPES: u32 = 0x018A_3B1B;
/// `"entities"` of a `CMapData`, a `CMloArchetypeDef` and a `CMloEntitySet`.
const ENTITIES: u32 = 0xCCAB_9307;
/// `"entitySets"` of a `CMloArchetypeDef`.
const ENTITY_SETS: u32 = 0x45BC_B930;
/// `"archetypeName"` of a `CEntityDef`.
const ARCHETYPE_NAME: u32 = 0xA023_A02C;

/// How many times, and in how many places, the game places an archetype.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placements {
    /// Entities of interiors (their entity sets' too).
    pub inside: u32,
    /// The interiors that have it.
    pub interiors: u32,
    /// Entities of ymaps.
    pub outside: u32,
    /// The ymaps that have it.
    pub maps: u32,
}

impl Placements {
    pub fn total(&self) -> u32 {
        self.inside + self.outside
    }

    fn add(&mut self, other: &Placements) {
        self.inside += other.inside;
        self.interiors += other.interiors;
        self.outside += other.outside;
        self.maps += other.maps;
    }
}

/// Counts the placements of every archetype in the data's ytyps and ymaps,
/// on rayon's threads (about two seconds for the whole game).
pub fn count(fs: &Rpf8FileSystem, hashes: &HashIndex, data: &GameData) -> HashMap<u32, Placements> {
    let all: Mutex<HashMap<u32, Placements>> = Mutex::default();
    let merge = |local: HashMap<u32, Placements>| {
        let mut all = all.lock().unwrap();
        for (k, v) in local {
            all.entry(k).or_default().add(&v);
        }
    };
    data.ytyp_files.par_iter().for_each(|&f| merge(in_interiors(fs, hashes, f)));
    let ymaps: Vec<FileRef> = data.stream_entries("ymap").map(|(_, f)| f).collect();
    ymaps.par_iter().for_each(|&f| merge(in_map(fs, hashes, f)));
    all.into_inner().unwrap()
}

/// What the interiors of a ytyp place.
fn in_interiors(fs: &Rpf8FileSystem, hashes: &HashIndex, ytyp: FileRef) -> HashMap<u32, Placements> {
    let mut out: HashMap<u32, Placements> = HashMap::new();
    let Some(doc) = load_doc(fs, hashes, ytyp) else { return out };
    for mlo in doc.bag.bags(ARCHETYPES).into_iter().flatten().flatten() {
        if mlo.class_name() != Archetype::MLO_CLASS {
            continue;
        }
        let sets = mlo.bags(ENTITY_SETS).into_iter().flatten().flatten();
        let mut seen = std::collections::HashSet::new();
        for list in std::iter::once(mlo).chain(sets) {
            for name in entity_archetypes(list) {
                let p = out.entry(name).or_default();
                p.inside += 1;
                if seen.insert(name) {
                    p.interiors += 1;
                }
            }
        }
    }
    out
}

/// What a ymap places.
fn in_map(fs: &Rpf8FileSystem, hashes: &HashIndex, ymap: FileRef) -> HashMap<u32, Placements> {
    let mut out: HashMap<u32, Placements> = HashMap::new();
    let Some(doc) = load_doc(fs, hashes, ymap) else { return out };
    for name in entity_archetypes(&doc.bag) {
        let p = out.entry(name).or_default();
        if p.outside == 0 {
            p.maps = 1;
        }
        p.outside += 1;
    }
    out
}

fn entity_archetypes(bag: &DataBag) -> impl Iterator<Item = u32> + '_ {
    bag.bags(ENTITIES).into_iter().flatten().flatten().map(|e| e.hash(ARCHETYPE_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up() {
        let mut a = Placements { inside: 3, interiors: 1, outside: 2, maps: 2 };
        a.add(&Placements { inside: 1, interiors: 1, outside: 0, maps: 0 });
        assert_eq!(a, Placements { inside: 4, interiors: 2, outside: 2, maps: 2 });
        assert_eq!(a.total(), 6);
    }
}
