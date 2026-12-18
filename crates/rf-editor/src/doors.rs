//! Doors the game's door system knows.
//!
//! A door is an entity of a door archetype: special attribute 7 (hinged
//! doors and gates) or 8 (sliding ones), a drawable or a fragment. It swings
//! as a door whatever the entity says, but scripts only reach it through the
//! door system, by its **door hash**, and the game takes that from two
//! extensions on the entity (in a ymap, or in an interior's ytyp):
//!
//! - `CExtensionDefScriptEntityId`, whose `Id` is the door hash: the hash
//!   `ADD_DOOR_TO_SYSTEM_NEW`, `DOOR_SYSTEM_SET_DOOR_STATE` and
//!   `DOOR_SYSTEM_GET_ACTIVE` name the door by. The game's are hashes of
//!   names (`joaat("DOOR_NEW_PHOTO_L")`), and are the community's door hash
//!   lists: all 1675 doors of femga's `doorhashes.lua` found in the game's
//!   files have theirs there, at the same place.
//! - `CExtensionDefDoor`: how it swings (whether its angle is limited, and
//!   how far), whether it can break, its sounds (`audioHash`), and whether it
//!   starts locked.
//!
//! Of the game's 2,226 door entities 1,858 have both, 36 only the second and
//! 332 neither (gates, hinges, barn doors no script locks); none has a door
//! hash without the second. A door with neither swings, but isn't in the
//! door system: a doorlock script can't find it, and can only freeze it,
//! which each player's game does on its own.
//!
//! So saving and exporting give every door entity what it lacks
//! ([`complete`]): the second as the game's doors of its archetype have it
//! (`data/rdr2/doors.txt`, [`game_door`]), unlocked, and a door hash of its
//! own ([`new_hash`]). A door that has a hash keeps it, unless a door before
//! it has the same one (a copy).

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use rf_formats::formats::databag::{DataBag, Schema, Value};
use rf_formats::formats::meta::Meta;
use rf_formats::hash::joaat;
use rf_game::GameData;

/// `CExtensionDefDoor`'s class name hash.
pub const DOOR_CLASS: u32 = 0x752D_C011;
/// `CExtensionDefScriptEntityId`'s class name hash.
pub const SCRIPT_ENTITY_ID_CLASS: u32 = 0xDB12_012B;

const EXTENSIONS: &str = "extensions";
const ID: &str = "Id";
const ARCHETYPE_NAME: &str = "archetypeName";

// `CExtensionDefDoor`'s fields with no known name.
/// A flag set on a few doors (30 of the game's), with the two latch values.
const UNKNOWN_FLAG_A: u32 = 0x091A_42D0;
/// A flag set on 16 of the game's doors.
const UNKNOWN_FLAG_B: u32 = 0xA37C_AB71;
/// The two angles the door opens to, in radians (90° for most).
const LIMIT_A: u32 = 0xCFE3_7BDB;
const LIMIT_B: u32 = 0xA0CF_3C8D;
/// Two small values (0.05 to 0.18) on the doors with [`UNKNOWN_FLAG_A`].
const LATCH_A: u32 = 0x9C55_5ECF;
const LATCH_B: u32 = 0xBCA0_289E;

/// 90°, as the game's files have it (1.570796, not quite π/2).
pub const RIGHT_ANGLE: f32 = f32::from_bits(0x3FC9_0FD8);

/// Whether an archetype's special attribute is a door's: 7, hinged, or 8,
/// sliding.
pub fn is_door_attribute(special_attribute: u32) -> bool {
    matches!(special_attribute, 7 | 8)
}

/// Whether an archetype the game data knows (the game's, or a project's) is a
/// door's.
pub fn is_door(data: &GameData, archetype: u32) -> bool {
    data.archetypes.get(&archetype).is_some_and(|a| is_door_attribute(a.special_attribute))
}

/// What a door's `CExtensionDefDoor` holds, but its name, its offset and
/// whether it starts locked: a line of `data/rdr2/doors.txt`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameDoor {
    pub auto_opens: bool,
    pub enable_limit_angle: bool,
    pub unknown_flag_a: bool,
    pub can_break: bool,
    pub unknown_flag_b: bool,
    pub limit_angles: [f32; 2],
    pub latch: [f32; 2],
    pub door_target_ratio: f32,
    pub audio_hash: u32,
}

impl Default for GameDoor {
    /// What most of the game's doors have, but their sounds: a door of an
    /// archetype the game never gives a `CExtensionDefDoor` has none named.
    fn default() -> Self {
        GameDoor {
            auto_opens: false,
            enable_limit_angle: true,
            unknown_flag_a: false,
            can_break: false,
            unknown_flag_b: false,
            limit_angles: [RIGHT_ANGLE, RIGHT_ANGLE],
            latch: [0.0, 0.0],
            door_target_ratio: 0.0,
            audio_hash: 0,
        }
    }
}

/// The columns of `data/rdr2/doors.txt`, as its first lines say.
pub const TABLE_HEADER: &str = "\
# How the game's doors of each door archetype swing: what most of its door
# entities with a CExtensionDefDoor that open have (or, when none opens, of
# all of them), unlocked (crates/rf-editor/examples/door_table.rs).
# archetype, flags (autoOpens, enableLimitAngle, 0x091A42D0, canBreak, 0xA37CAB71),
# limit angles (0xCFE37BDB, 0xA0CF3C8D), 0x9C555ECF, 0xBCA0289E, doorTargetRatio, audioHash
";

/// The angle a door opens at least, one way, to count as one that opens:
/// some of the game's doors are a wall's, held shut 5° from closed.
pub const OPENS: f32 = std::f32::consts::FRAC_PI_4;

impl GameDoor {
    /// Whether it opens ([`OPENS`]).
    pub fn opens(&self) -> bool {
        !self.enable_limit_angle || self.limit_angles[0].max(self.limit_angles[1]) >= OPENS
    }

    /// What a `CExtensionDefDoor` holds.
    pub fn of(extension: &DataBag) -> GameDoor {
        GameDoor {
            auto_opens: extension.bool("autoOpens"),
            enable_limit_angle: extension.bool("enableLimitAngle"),
            unknown_flag_a: extension.bool(UNKNOWN_FLAG_A),
            can_break: extension.bool("canBreak"),
            unknown_flag_b: extension.bool(UNKNOWN_FLAG_B),
            limit_angles: [extension.f32(LIMIT_A), extension.f32(LIMIT_B)],
            latch: [extension.f32(LATCH_A), extension.f32(LATCH_B)],
            door_target_ratio: extension.f32("doorTargetRatio"),
            audio_hash: extension.hash("audioHash"),
        }
    }

    /// Its line in `data/rdr2/doors.txt`, without the archetype.
    pub fn to_line(&self) -> String {
        let flags =
            [self.auto_opens, self.enable_limit_angle, self.unknown_flag_a, self.can_break, self.unknown_flag_b];
        let flags: String = flags.iter().map(|&f| if f { '1' } else { '0' }).collect();
        let [a, b] = self.limit_angles;
        let [c, d] = self.latch;
        format!("{flags} {a} {b} {c} {d} {} {:08X}", self.door_target_ratio, self.audio_hash)
    }

    /// Reads a line of `data/rdr2/doors.txt`, without the archetype.
    fn from_words<'a>(mut w: impl Iterator<Item = &'a str>) -> Option<GameDoor> {
        let flags: Vec<bool> = w.next()?.chars().map(|c| c == '1').collect();
        let [auto_opens, enable_limit_angle, unknown_flag_a, can_break, unknown_flag_b] = flags[..] else {
            return None;
        };
        let mut number = || w.next()?.parse::<f32>().ok();
        let (limit_angles, latch, door_target_ratio) = ([number()?, number()?], [number()?, number()?], number()?);
        let audio_hash = u32::from_str_radix(w.next()?, 16).ok()?;
        Some(GameDoor {
            auto_opens,
            enable_limit_angle,
            unknown_flag_a,
            can_break,
            unknown_flag_b,
            limit_angles,
            latch,
            door_target_ratio,
            audio_hash,
        })
    }

    /// Writes it into a `CExtensionDefDoor`.
    fn write(&self, extension: &mut DataBag) {
        extension.set_bool("autoOpens", self.auto_opens);
        extension.set_bool("enableLimitAngle", self.enable_limit_angle);
        extension.set_bool(UNKNOWN_FLAG_A, self.unknown_flag_a);
        extension.set_bool("canBreak", self.can_break);
        extension.set_bool(UNKNOWN_FLAG_B, self.unknown_flag_b);
        extension.set_f32(LIMIT_A, self.limit_angles[0]);
        extension.set_f32(LIMIT_B, self.limit_angles[1]);
        extension.set_f32(LATCH_A, self.latch[0]);
        extension.set_f32(LATCH_B, self.latch[1]);
        extension.set_f32("doorTargetRatio", self.door_target_ratio);
        extension.set_hash("audioHash", self.audio_hash);
    }
}

static GAME_DOORS: &str = include_str!("../../../data/rdr2/doors.txt");

/// How the game's doors of an archetype swing, if it has any with a
/// `CExtensionDefDoor`.
pub fn game_door(archetype: u32) -> Option<&'static GameDoor> {
    static TABLE: OnceLock<HashMap<u32, GameDoor>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            let line = |l: &str| {
                let mut w = l.split_whitespace();
                let name = w.next()?;
                let name = match name.strip_prefix("0x") {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => joaat(name),
                };
                Some((name, GameDoor::from_words(w)?))
            };
            GAME_DOORS.lines().filter(|l| !l.starts_with('#')).filter_map(line).collect()
        })
        .get(&archetype)
}

/// A new instance of a class: of the file's own (`schema`) when it has the
/// class, so that the file lists it once, else of the game's.
fn create(schema: Option<&Schema>, class: &str) -> Option<DataBag> {
    schema.and_then(|s| s.create(class)).or_else(|| Meta::create(class))
}

/// A door's `CExtensionDefDoor`: as the game's doors of its archetype have
/// it ([`game_door`]), or as most doors have it, and unlocked. `schema` is
/// the file's it goes in.
pub fn door_extension(archetype: u32, schema: Option<&Schema>) -> Option<DataBag> {
    let mut e = create(schema, "CExtensionDefDoor")?;
    e.set_hash("name", archetype);
    game_door(archetype).copied().unwrap_or_default().write(&mut e);
    Some(e)
}

/// A door's `CExtensionDefScriptEntityId`, giving it a door hash.
pub fn script_entity_id(archetype: u32, hash: u32, schema: Option<&Schema>) -> Option<DataBag> {
    let mut e = create(schema, "CExtensionDefScriptEntityId")?;
    e.set_hash("name", archetype);
    e.set_hash(ID, hash);
    Some(e)
}

fn extensions(def: &DataBag) -> impl Iterator<Item = &DataBag> {
    def.bags(EXTENSIONS).unwrap_or_default().iter().flatten()
}

/// An entity's door hash: its `CExtensionDefScriptEntityId`'s `Id`, or 0.
pub fn door_hash(def: &DataBag) -> u32 {
    extensions(def).find(|e| e.class_name() == SCRIPT_ENTITY_ID_CLASS).map_or(0, |e| e.hash(ID))
}

/// Takes a copy's door hash away, so that saving gives it one of its own:
/// two doors with one hash are one door to the game's scripts. Whether it
/// had one.
pub fn forget_hash(def: &mut DataBag) -> bool {
    let Some(list) = def.bags(EXTENSIONS) else { return false };
    let mut kept = list.to_vec();
    kept.retain(|e| e.as_ref().is_none_or(|e| e.class_name() != SCRIPT_ENTITY_ID_CLASS));
    if kept.len() == list.len() {
        return false;
    }
    def.set_object(EXTENSIONS, (!kept.is_empty()).then_some(Value::Bags(kept)));
    true
}

/// A door hash of RedForge's: from where the door is (`scope`, the file and
/// interior it's in, its archetype and its position to the centimetre), so
/// that the same door gets the same one at every save and export. `n` makes
/// another, when one is taken.
pub fn new_hash(scope: &str, archetype: u32, position: [f32; 3], n: u32) -> u32 {
    let [x, y, z] = position;
    let mut text = format!("rf_door_{scope}_{archetype:08x}_{x:.2}_{y:.2}_{z:.2}");
    if n > 0 {
        text.push_str(&format!("_{n}"));
    }
    joaat(&text)
}

/// Calls `f` on the entity lists of a ymap (`entities`) or a ytyp (its
/// interiors' `entities`, and their entity sets'), with the scope their
/// doors' hashes are made in: the file's name, and the interior's.
fn for_each_list(root: &mut DataBag, file: &str, f: &mut dyn FnMut(&str, &mut Vec<Option<DataBag>>)) {
    if let Some(list) = root.bags_mut("entities") {
        f(file, list);
    }
    for a in root.bags_mut("archetypes").into_iter().flatten().flatten() {
        let scope = format!("{file}_{:08x}", a.hash("name"));
        if let Some(list) = a.bags_mut("entities") {
            f(&scope, list);
        }
        for set in a.bags_mut("entitySets").into_iter().flatten().flatten() {
            if let Some(list) = set.bags_mut("entities") {
                f(&scope, list);
            }
        }
    }
}

/// Gives the doors of a ymap or ytyp (`root`, named `file`, of the schema
/// `schema`) what the game's doors have and they lack: a `CExtensionDefDoor`,
/// and a door hash taken by no door before it, here or in `taken` (the
/// hashes of the files done before, which it adds to). `is_door` tells a door
/// archetype. Returns how many doors changed.
pub fn complete(
    root: &mut DataBag,
    schema: Option<&Schema>,
    file: &str,
    is_door: &dyn Fn(u32) -> bool,
    taken: &mut HashSet<u32>,
) -> usize {
    taken.insert(0);
    // The hashes the entities have: the first to have one keeps it.
    let mut fresh = Vec::new();
    for_each_list(root, file, &mut |_, list| {
        for def in list.iter().flatten() {
            let hash = door_hash(def);
            let had = hash != 0 && !taken.insert(hash);
            fresh.push(is_door(def.hash(ARCHETYPE_NAME)) && (hash == 0 || had));
        }
    });
    let mut changed = 0;
    let mut i = 0;
    for_each_list(root, file, &mut |scope, list| {
        for def in list.iter_mut().flatten() {
            let archetype = def.hash(ARCHETYPE_NAME);
            let needs_hash = fresh[i];
            i += 1;
            if !is_door(archetype) {
                continue;
            }
            let mut ext: Vec<Option<DataBag>> = def.bags(EXTENSIONS).map(<[_]>::to_vec).unwrap_or_default();
            let is = |e: &Option<DataBag>, class: u32| e.as_ref().is_some_and(|e| e.class_name() == class);
            let mut touched = false;
            if !ext.iter().any(|e| is(e, DOOR_CLASS))
                && let Some(door) = door_extension(archetype, schema)
            {
                // (before the door hash, as the game's doors have it)
                let at = ext.iter().position(|e| is(e, SCRIPT_ENTITY_ID_CLASS)).unwrap_or(ext.len());
                ext.insert(at, Some(door));
                touched = true;
            }
            if needs_hash {
                let position = def.vec3("position");
                let hash = (0..).map(|n| new_hash(scope, archetype, position, n)).find(|h| !taken.contains(h));
                let id = ext.iter_mut().flatten().find(|e| e.class_name() == SCRIPT_ENTITY_ID_CLASS);
                match (hash, id) {
                    (Some(hash), Some(id)) => {
                        id.set_hash(ID, hash);
                        taken.insert(hash);
                        touched = true;
                    }
                    (Some(hash), None) => {
                        if let Some(id) = script_entity_id(archetype, hash, schema) {
                            ext.push(Some(id));
                            taken.insert(hash);
                            touched = true;
                        }
                    }
                    (None, _) => {}
                }
            }
            if touched {
                def.set_object(EXTENSIONS, Some(Value::Bags(ext)));
                changed += 1;
            }
        }
    });
    changed
}

/// [`complete`] on a ymap or ytyp file (a resource, as saved): its bytes
/// again and how many doors changed, or `None` if none did (or it can't be
/// read).
pub fn complete_file(
    bytes: &[u8],
    file: &str,
    is_door: &dyn Fn(u32) -> bool,
    taken: &mut HashSet<u32>,
) -> Option<(Vec<u8>, usize)> {
    let mut meta = Meta::read(bytes).ok()?;
    let root = meta.root.as_mut()?;
    let changed = complete(root, Some(&meta.schema), file, is_door, taken);
    if changed == 0 {
        return None;
    }
    Some((meta.save().ok()?, changed))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOOR: u32 = 0x83FF_4B87; // p_door41x
    const CHAIR: u32 = 0x1234_5678;

    fn is_door(a: u32) -> bool {
        a == DOOR
    }

    fn entity(archetype: u32, position: [f32; 3]) -> Option<DataBag> {
        let mut e = Meta::create("CEntityDef").unwrap();
        e.set_hash(ARCHETYPE_NAME, archetype);
        e.set_vec3("position", position);
        Some(e)
    }

    fn map(entities: Vec<Option<DataBag>>) -> DataBag {
        let mut m = Meta::create("CMapData").unwrap();
        m.set_object("entities", Some(Value::Bags(entities)));
        m
    }

    fn classes(def: &DataBag) -> Vec<u32> {
        extensions(def).map(DataBag::class_name).collect()
    }

    #[test]
    fn the_class_hashes_are_the_schemas() {
        assert_eq!(Meta::create("CExtensionDefDoor").unwrap().class_name(), DOOR_CLASS);
        assert_eq!(Meta::create("CExtensionDefScriptEntityId").unwrap().class_name(), SCRIPT_ENTITY_ID_CLASS);
        assert_eq!(joaat("p_door41x"), DOOR);
    }

    #[test]
    fn the_table_has_the_games_doors() {
        // As every p_door41x of the game with one has it.
        let d = game_door(DOOR).unwrap();
        assert!(!d.auto_opens && d.enable_limit_angle && !d.can_break);
        assert_eq!(d.limit_angles, [RIGHT_ANGLE, RIGHT_ANGLE]);
        assert_eq!(d.audio_hash, 0x4131_C0C7);
        assert!(game_door(joaat("p_door_frghtslide01x")).is_some(), "a sliding door");
        assert!(game_door(CHAIR).is_none());
        // Every line reads.
        let lines = GAME_DOORS.lines().filter(|l| !l.starts_with('#')).count();
        assert!(lines > 300, "{lines}");
        for l in GAME_DOORS.lines().filter(|l| !l.starts_with('#')) {
            let mut w = l.split_whitespace();
            let name = w.next().unwrap();
            assert_eq!(GameDoor::from_words(w).map(|d| format!("{name} {}", d.to_line())).as_deref(), Some(l));
        }
    }

    #[test]
    fn doors_get_what_the_games_have() {
        let mut m = map(vec![entity(DOOR, [1.0, 2.0, 3.0]), entity(CHAIR, [0.0, 0.0, 0.0]), None]);
        let mut taken = HashSet::new();
        assert_eq!(complete(&mut m, None, "my_map", &is_door, &mut taken), 1);
        let list = m.bags("entities").unwrap();
        let door = list[0].as_ref().unwrap();
        assert_eq!(classes(door), [DOOR_CLASS, SCRIPT_ENTITY_ID_CLASS]);
        let hash = door_hash(door);
        assert_eq!(hash, new_hash("my_map", DOOR, [1.0, 2.0, 3.0], 0));
        assert!(taken.contains(&hash));
        let ext = extensions(door).next().unwrap();
        assert_eq!(GameDoor::of(ext), *game_door(DOOR).unwrap());
        assert_eq!(ext.hash("name"), DOOR);
        assert!(!ext.bool("startsLocked"));
        assert!(classes(list[1].as_ref().unwrap()).is_empty(), "not a door");

        // Done again, nothing changes: the same door gets the same hash.
        let before = m.clone();
        assert_eq!(complete(&mut m, None, "my_map", &is_door, &mut HashSet::new()), 0);
        assert_eq!(door_hash(m.bags("entities").unwrap()[0].as_ref().unwrap()), hash);
        assert_eq!(m.to_xml(&Default::default(), None), before.to_xml(&Default::default(), None));
    }

    #[test]
    fn a_door_keeps_its_hash_and_a_copy_gets_its_own() {
        let mut door = entity(DOOR, [5.0, 5.0, 0.0]).unwrap();
        let ext =
            vec![Some(door_extension(DOOR, None).unwrap()), Some(script_entity_id(DOOR, 0x4763_146B, None).unwrap())];
        door.set_object(EXTENSIONS, Some(Value::Bags(ext)));
        // A copy pasted at the same place, and one copied outside RedForge.
        let mut pasted = door.clone();
        assert!(forget_hash(&mut pasted));
        assert_eq!(classes(&pasted), [DOOR_CLASS]);
        let mut m = map(vec![Some(door.clone()), Some(pasted), Some(door)]);
        assert_eq!(complete(&mut m, None, "m", &is_door, &mut HashSet::new()), 2);
        let hashes: Vec<u32> = m.bags("entities").unwrap().iter().flatten().map(door_hash).collect();
        assert_eq!(hashes[0], 0x4763_146B);
        assert_eq!(hashes[1], new_hash("m", DOOR, [5.0, 5.0, 0.0], 0));
        assert_eq!(hashes[2], new_hash("m", DOOR, [5.0, 5.0, 0.0], 1), "the same place: the next one");
        // Their CExtensionDefDoor stayed one each.
        assert!(
            m.bags("entities").unwrap().iter().flatten().all(|d| classes(d) == [DOOR_CLASS, SCRIPT_ENTITY_ID_CLASS])
        );
    }

    #[test]
    fn a_hash_taken_in_a_file_before_isnt_given_again() {
        let mut taken = HashSet::new();
        let mut a = map(vec![entity(DOOR, [0.0, 0.0, 0.0])]);
        complete(&mut a, None, "a", &is_door, &mut taken);
        let first = door_hash(a.bags("entities").unwrap()[0].as_ref().unwrap());
        // The same door copied as it is into another file.
        let mut b = map(vec![Some(a.bags("entities").unwrap()[0].clone().unwrap())]);
        assert_eq!(complete(&mut b, None, "b", &is_door, &mut taken), 1);
        let second = door_hash(b.bags("entities").unwrap()[0].as_ref().unwrap());
        assert_ne!(first, second);
        assert_eq!(second, new_hash("b", DOOR, [0.0, 0.0, 0.0], 0));
    }

    #[test]
    fn an_interiors_doors_and_its_sets_get_them_too() {
        let mut mlo = Meta::create("CMloArchetypeDef").unwrap();
        mlo.set_hash("name", 0xABCD);
        mlo.set_object("entities", Some(Value::Bags(vec![entity(DOOR, [1.0, 0.0, 0.0])])));
        let mut set = Meta::create("CMloEntitySet").unwrap();
        set.set_object("entities", Some(Value::Bags(vec![entity(DOOR, [1.0, 0.0, 0.0])])));
        mlo.set_object("entitySets", Some(Value::Bags(vec![Some(set)])));
        let mut ytyp = Meta::create("CMapTypes").unwrap();
        ytyp.set_object("archetypes", Some(Value::Bags(vec![Some(mlo)])));
        assert_eq!(complete(&mut ytyp, None, "house", &is_door, &mut HashSet::new()), 2);
        let mlo = ytyp.bags("archetypes").unwrap()[0].as_ref().unwrap();
        let in_room = door_hash(mlo.bags("entities").unwrap()[0].as_ref().unwrap());
        let set = mlo.bags("entitySets").unwrap()[0].as_ref().unwrap();
        let in_set = door_hash(set.bags("entities").unwrap()[0].as_ref().unwrap());
        assert_eq!(in_room, new_hash("house_0000abcd", DOOR, [1.0, 0.0, 0.0], 0));
        assert_eq!(in_set, new_hash("house_0000abcd", DOOR, [1.0, 0.0, 0.0], 1));
    }

    #[test]
    fn a_file_with_the_classes_lists_them_once() {
        // Read from a file, a door that has them and one that hasn't.
        let mut with = entity(DOOR, [0.0; 3]).unwrap();
        let ext = vec![door_extension(DOOR, None), script_entity_id(DOOR, 1, None)];
        with.set_object(EXTENSIONS, Some(Value::Bags(ext)));
        let bytes = Meta::new(Some(map(vec![Some(with), entity(DOOR, [1.0, 0.0, 0.0])]))).save().unwrap();
        let (saved, changed) = complete_file(&bytes, "m", &is_door, &mut HashSet::new()).unwrap();
        assert_eq!(changed, 1);
        let read = Meta::read(&saved).unwrap();
        let count = |class| read.classes.iter().flatten().filter(|c| c.name == class).count();
        assert_eq!((count(DOOR_CLASS), count(SCRIPT_ENTITY_ID_CLASS)), (1, 1));
    }

    #[test]
    fn a_saved_file_reads_back_with_them() {
        let mut meta = Meta::new(Some(map(vec![entity(DOOR, [1.0, 2.0, 3.0])])));
        let bytes = meta.save().unwrap();
        let (saved, changed) = complete_file(&bytes, "m", &is_door, &mut HashSet::new()).unwrap();
        assert_eq!(changed, 1);
        let read = Meta::read(&saved).unwrap();
        let door = read.root.as_ref().unwrap().bags("entities").unwrap()[0].clone().unwrap();
        assert_eq!(classes(&door), [DOOR_CLASS, SCRIPT_ENTITY_ID_CLASS]);
        assert_eq!(door_hash(&door), new_hash("m", DOOR, [1.0, 2.0, 3.0], 0));
        assert_eq!(GameDoor::of(extensions(&door).next().unwrap()), *game_door(DOOR).unwrap());
        // Nothing to do: no new bytes.
        assert!(complete_file(&saved, "m", &is_door, &mut HashSet::new()).is_none());
        meta = Meta::new(Some(map(vec![entity(CHAIR, [0.0; 3])])));
        assert!(complete_file(&meta.save().unwrap(), "m", &is_door, &mut HashSet::new()).is_none());
    }
}
