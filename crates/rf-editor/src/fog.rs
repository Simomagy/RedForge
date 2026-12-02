//! Keeping the fog outdoors out of the interiors.
//!
//! The weather's fog and what the zone blows around (New Austin's dust) are
//! volumetric: no wall stops them, and no flag of an interior does. What the
//! game has for it is `fog_start` in the time cycle of a room, the metres from
//! the camera where the fog begins (its baths, dressing rooms, Tumbleweed's
//! stable). Tested in game, it's enough by itself, while making the fog thinner
//! isn't. So each room gets a time cycle of the resource's own, its usual one
//! with the fog starting where the interior ends, in an XML file that goes with
//! the resource. Through the windows it still shows further off; and since the
//! camera has the time cycle of the room it's in, from outside nothing changes.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;
use rf_formats::formats::databag::DataBag;
use rf_formats::formats::meta::Meta;
use rf_game::timecycle::{Modifier, write_modifiers};

use crate::interior;

/// The file of the rooms' time cycles, in the resource's folder.
pub const FILE: &str = "redforge_timecycle.xml";
/// It starts with this: one without isn't taken away.
const COMMENT: &str = "Written by RedForge on export: the rooms' time cycles, with the fog starting past the interior";

/// The fog starts where the interior ends, but within these metres.
const START: (f32, f32) = (30.0, 200.0);

const FIELDS: [&str; 2] = ["timecycleName", "secondaryTimecycleName"];

/// What [`keep_out`] did.
#[derive(Debug, Default)]
pub struct Rooms {
    /// The new time cycles.
    pub modifiers: Vec<Modifier>,
    /// How many rooms have one.
    pub rooms: usize,
    pub notes: Vec<String>,
}

impl Rooms {
    /// [`FILE`]'s text.
    pub fn xml(&self) -> String {
        write_modifiers(COMMENT, &self.modifiers)
    }
}

/// Whether a [`FILE`] is one RedForge wrote.
pub fn is_ours(text: &str) -> bool {
    text.contains(COMMENT)
}

/// The size of an interior, corner to corner of its rooms.
fn size(mlo: &DataBag) -> f32 {
    let rooms = mlo.bags("rooms").unwrap_or_default().iter().flatten().skip(1);
    let (min, max) = rooms.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(min, max), r| {
        (min.min(Vec3::from(r.vec3("bbMin"))), max.max(Vec3::from(r.vec3("bbMax"))))
    });
    if min.cmple(max).all() { min.distance(max) } else { 0.0 }
}

/// Gives the rooms of `ytyps` (files) time cycles of `resource`'s own, without
/// the fog outdoors; `game` has the game's, by their names' hash. A ytyp with
/// none stays as it is.
pub fn keep_out<'a>(
    ytyps: impl IntoIterator<Item = &'a mut Vec<u8>>,
    resource: &str,
    game: &HashMap<u32, Modifier>,
) -> Rooms {
    let mut out = Rooms::default();
    // By the time cycle they're made from (0: none), with how far the fog goes.
    let mut made: BTreeMap<u32, (Modifier, f32)> = BTreeMap::new();
    for file in ytyps {
        let Ok(mut meta) = Meta::read(file) else { continue };
        let Some(root) = meta.root.as_mut() else { continue };
        let mut changed = false;
        for mlo in interior::archetypes_mut(root).into_iter().flatten().flatten() {
            let size = size(mlo);
            // The first room is the outdoors.
            for room in mlo.bags_mut("rooms").into_iter().flatten().flatten().skip(1) {
                for (n, field) in FIELDS.iter().enumerate() {
                    let old = room.hash(*field);
                    if old == 0 && n > 0 {
                        continue;
                    }
                    let usual = match game.get(&old) {
                        Some(m) => {
                            Modifier { name: format!("{resource}_{}", m.name.trim()).to_lowercase(), ..m.clone() }
                        }
                        None if old == 0 => {
                            Modifier { name: format!("{resource}_no_fog").to_lowercase(), values: Vec::new() }
                        }
                        None => {
                            let room = room.string("name").unwrap_or_default();
                            out.notes.push(format!(
                                "the fog stays in the room {room}: its time cycle 0x{old:08X} isn't one of the game's"
                            ));
                            continue;
                        }
                    };
                    let (new, far) = made.entry(old).or_insert((usual, 0.0));
                    *far = far.max(size);
                    room.set_hash(*field, rf_formats::hash::joaat(&new.name));
                    changed = true;
                    out.rooms += usize::from(n == 0);
                }
            }
        }
        if changed {
            match meta.save() {
                Ok(data) => *file = data,
                Err(e) => out.notes.push(format!("the fog stays in an interior: {e}")),
            }
        }
    }
    out.modifiers = made
        .into_values()
        .map(|(mut m, far)| {
            m.set("fog_start", format!("{:.3} 5000.000", far.ceil().clamp(START.0, START.1)));
            m
        })
        .collect();
    out
}

#[cfg(test)]
mod tests {
    use rf_formats::formats::databag::Value;
    use rf_formats::hash::joaat;

    use super::*;

    fn room(name: &str, time_cycle: &str, side: f32) -> Option<DataBag> {
        let mut r = Meta::create("CMloRoomDef").unwrap();
        r.set_string("name", name);
        r.set_hash("timecycleName", if time_cycle.is_empty() { 0 } else { joaat(time_cycle) });
        r.set_vec3("bbMin", [0.0; 3]);
        r.set_vec3("bbMax", [side; 3]);
        Some(r)
    }

    #[test]
    fn rooms_get_time_cycles_of_their_own() {
        let mut mlo = Meta::create("CMloArchetypeDef").unwrap();
        let rooms = vec![
            room("limbo", "", 900.0),
            room("nave", "church_int", 40.0),
            room("crypt", "church_int", 5.0),
            room("attic", "", 5.0),
            room("odd", "someone_elses", 5.0),
        ];
        mlo.set_object("rooms", Some(Value::Bags(rooms)));
        let mut root = Meta::create("CMapTypes").unwrap();
        root.set_object("archetypes", Some(Value::Bags(vec![Some(mlo)])));
        let mut file = Meta::new(Some(root)).save().unwrap();
        let not_a_ytyp = b"x".to_vec();
        let mut other = not_a_ytyp.clone();
        let values = vec![("fog_start".to_owned(), "3.000 0.000".to_owned()), ("light".into(), "1.000 0.000".into())];
        let game = HashMap::from([(joaat("church_int"), Modifier { name: "Church_int".into(), values })]);

        let done = keep_out([&mut file, &mut other], "my_map", &game);
        assert_eq!((done.rooms, done.modifiers.len(), done.notes.len()), (3, 2, 1), "{:?}", done.notes);
        assert!(done.notes[0].contains("odd"));
        assert_eq!(other, not_a_ytyp);
        let root = Meta::read(&file).unwrap().root.unwrap();
        let mlo = interior::archetypes(&root)[0].as_ref().unwrap();
        let names: Vec<u32> = mlo.bags("rooms").unwrap().iter().flatten().map(|r| r.hash("timecycleName")).collect();
        let church = joaat("my_map_church_int");
        assert_eq!(names, [0, church, church, joaat("my_map_no_fog"), joaat("someone_elses")]);

        // Its usual values stay, and the fog starts where the interior ends.
        let church = done.modifiers.iter().find(|m| m.name == "my_map_church_int").unwrap();
        let get = |n: &str| church.values.iter().find(|(v, _)| v == n).map(|(_, v)| v.as_str());
        assert_eq!(get("light"), Some("1.000 0.000"));
        assert_eq!(get("fog_start"), Some("70.000 5000.000"));
        assert_eq!(church.values.len(), 2);
        assert!(is_ours(&done.xml()) && done.xml().contains("my_map_no_fog"));
    }
}
