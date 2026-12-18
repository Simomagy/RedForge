//! Writes `data/rdr2/doors.txt`: how the game's doors of each door archetype
//! swing, as [`rf_editor::doors`] gives them to a map's doors.
//!
//! It reads every entity of a door archetype in the game's ymaps and
//! interiors (and their entity sets) that has a `CExtensionDefDoor`, and keeps
//! for each archetype the settings most of those that open have (some are a
//! wall's, held shut: [`GameDoor::opens`]), or most of all of them when none
//! opens, leaving out whether it starts locked (a map's doors start
//! unlocked). When as many have two, the one that opens 90° both ways, then
//! the first by text.
//!
//! ```sh
//! REDFORGE_GAME_DIR=... cargo run --release -p rf-editor --example door_table
//! ```

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;

use rayon::prelude::*;
use rf_editor::doors::{self, GameDoor};
use rf_formats::formats::databag::DataBag;
use rf_formats::hash::HashIndex;
use rf_formats::rpf8::{Rpf8FileSystem, Rpf8Keys};
use rf_game::{GameData, load_doc};

/// The entities of a ymap, or of a ytyp's interiors.
fn entities(root: &DataBag) -> Vec<&DataBag> {
    let mut all: Vec<&DataBag> = root.bags("entities").unwrap_or_default().iter().flatten().collect();
    for a in root.bags("archetypes").unwrap_or_default().iter().flatten() {
        all.extend(a.bags("entities").unwrap_or_default().iter().flatten());
        for set in a.bags("entitySets").unwrap_or_default().iter().flatten() {
            all.extend(set.bags("entities").unwrap_or_default().iter().flatten());
        }
    }
    all
}

fn main() -> Result<(), String> {
    let game = std::env::var("REDFORGE_GAME_DIR").map_err(|_| "set REDFORGE_GAME_DIR")?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let strings = HashIndex::new();
    strings.load_file(&root.join("data/rdr2/strings.txt")).map_err(|e| e.to_string())?;
    let keys = Rpf8Keys::from_game_folder(Path::new(&game)).map_err(|e| e.to_string())?;
    let fs = Rpf8FileSystem::open(Path::new(&game), keys, &strings).map_err(|e| e.to_string())?;
    let data = GameData::load(&fs, &strings);
    let is_door = |a: u32| data.archetypes.get(&a).is_some_and(|a| doors::is_door_attribute(a.special_attribute));

    let mut files: Vec<_> = data.stream_entries("ymap").map(|(_, f)| f).collect();
    files.extend(data.stream_entries("ytyp").map(|(_, f)| f));
    // Archetype → each setting's line → the settings, and how many doors have them.
    type Settings = HashMap<String, (GameDoor, usize)>;
    let seen: Mutex<HashMap<u32, Settings>> = Mutex::new(HashMap::new());
    files.par_iter().for_each(|&f| {
        let Some(doc) = load_doc(&fs, &strings, f) else { return };
        for e in entities(&doc.bag) {
            let archetype = e.hash("archetypeName");
            if !is_door(archetype) {
                continue;
            }
            let extensions = e.bags("extensions").unwrap_or_default().iter().flatten();
            for x in extensions.filter(|x| x.class_name() == doors::DOOR_CLASS) {
                let door = GameDoor::of(x);
                let mut seen = seen.lock().unwrap();
                seen.entry(archetype).or_default().entry(door.to_line()).or_insert((door, 0)).1 += 1;
            }
        }
    });

    let right = [doors::RIGHT_ANGLE; 2];
    let mut lines = BTreeMap::new();
    for (archetype, settings) in seen.into_inner().unwrap() {
        let mut settings: Vec<(String, (GameDoor, usize))> = settings.into_iter().collect();
        if settings.iter().any(|(_, (d, _))| d.opens()) {
            settings.retain(|(_, (d, _))| d.opens());
        }
        settings.sort_by(|(a, (da, na)), (b, (db, nb))| {
            nb.cmp(na).then_with(|| (db.limit_angles == right).cmp(&(da.limit_angles == right))).then_with(|| a.cmp(b))
        });
        let name = strings.get(archetype).unwrap_or_else(|| format!("0x{archetype:08X}"));
        lines.insert(name, settings.swap_remove(0).0);
    }
    let mut text = String::from(doors::TABLE_HEADER);
    for (name, line) in &lines {
        text.push_str(&format!("{name} {line}\n"));
    }
    let out = root.join("data/rdr2/doors.txt");
    std::fs::write(&out, text).map_err(|e| e.to_string())?;
    println!("{} door archetypes written to {}", lines.len(), out.display());
    Ok(())
}
