//! A RedM resource made from a project's files, as the C# RedForge's
//! `RedMResource` makes it: `<resources folder>/<name>/fxmanifest.lua` and a
//! `stream` folder with the game files. An existing manifest is kept: only the
//! info lines given (author, description, version) and what a map needs
//! (`this_is_a_map`, a `DLC_ITYP_REQUEST` per ytyp) are put in it. The doors
//! of its ymaps and ytyps go with what the game's doors have, and a door hash
//! each ([`doors`]), whatever made the files.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rf_formats::formats::meta::fix_sollumz_ytyp;
use rf_formats::hash::HashIndex;
use rf_formats::rpf8::Rpf8FileSystem;
use rf_game::GameData;
use rf_game::timecycle::{self, Modifier};

use crate::Editor;
use crate::amv;
use crate::anim::AnimSource;
use crate::doors;
use crate::fog;
use crate::grass::Terrain;
use crate::pausemap::Drawing;
use crate::prebake::{self, MapEdits};
use crate::progress::Progress;
use crate::project::{is_animation, is_game_file};

/// RedM won't start a resource without it.
pub(crate) const WARNING: &str = "rdr3_warning 'I acknowledge that this is a prerelease build of RedM, and I am aware my resources *will* become incompatible once RedM ships.'";

/// The manifest's info lines.
pub const INFO_KEYS: [&str; 3] = ["author", "description", "version"];

/// A resource name for server.cfg: lowercase letters, digits, `-` and `_`.
pub fn safe_name(name: &str) -> String {
    let mapped: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let mut out = String::new();
    for c in mapped.chars() {
        if !(c == '_' && out.ends_with('_')) {
            out.push(c);
        }
    }
    let out = out.trim_matches('_').to_owned();
    if out.is_empty() { "my_map".into() } else { out }
}

/// A Lua string in single quotes.
fn lua_string(s: &str) -> String {
    let s = s.replace('\\', "\\\\").replace('\'', "\\'").replace('\r', "").replace('\n', " ");
    format!("'{s}'")
}

/// The info line `key 'value'` (or `"value"`) in a manifest's text: the
/// range of the line (without its line break) and the value.
fn find_info(text: &str, key: &str) -> Option<(std::ops::Range<usize>, String)> {
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.trim_end_matches(['\r', '\n']).len();
        let body = &text[start..end];
        let rest = body.trim_start_matches([' ', '\t']);
        if let Some(after) = rest.strip_prefix(key)
            && after.starts_with([' ', '\t'])
        {
            let after = after.trim_start_matches([' ', '\t']).trim_end_matches([' ', '\t']);
            let quote = after.chars().next().filter(|q| *q == '\'' || *q == '"');
            if let Some(q) = quote
                && after.len() >= 2
                && after.ends_with(q)
            {
                let value = &after[1..after.len() - 1];
                let value = value.replace("\\'", "'").replace("\\\"", "\"").replace("\\\\", "\\");
                return Some((start..end, value));
            }
        }
        start += line.len();
    }
    None
}

/// Author, description and version from an existing resource's manifest.
pub fn read_info(resource: &Path) -> BTreeMap<String, String> {
    let Ok(text) = std::fs::read_to_string(resource.join("fxmanifest.lua")) else { return BTreeMap::new() };
    INFO_KEYS.iter().filter_map(|k| Some((k.to_string(), find_info(&text, k)?.1))).collect()
}

/// Copies the game files into `resource/stream` and writes the manifest, or
/// updates an existing one with only what's needed. Returns the files left
/// out (not game files).
/// What an export did.
#[derive(Debug, Default)]
pub struct Exported {
    /// The files that aren't game files, left out.
    pub skipped: Vec<String>,
    /// The game files written to `stream`: the project's, and the ycd baked
    /// from each of its animations (named after its dictionary).
    pub written: Vec<String>,
    /// Files an export before wrote (`before`) that aren't in the project
    /// any more: taken out of `stream`, so they don't load in game.
    pub removed: Vec<String>,
    /// How many of the project's interiors got an ambient mask volume, baked
    /// into an `amv_zone_<n>.ymt` and `.ytd` (among `written`).
    pub volumes: usize,
    /// How many rooms of the project's interiors got a reflection probe: each
    /// drawn into four texture dictionaries (among `written`), and put in its
    /// room in the ytyp that went out.
    pub probes: usize,
    /// How many rooms got a time cycle without the fog outdoors ([`fog`]).
    pub rooms: usize,
    /// How many of the probes and volumes were as an export before, and not
    /// baked again.
    pub reused: usize,
    /// How many doors got what the game's doors have, so that the door system
    /// knows them: a door hash, and how they swing ([`doors::complete`]).
    pub doors: usize,
    /// What to tell of the interiors: those left without a volume or a probe,
    /// and what else their lighting lacks.
    pub notes: Vec<String>,
}

/// A resource to write.
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// Its folder.
    pub resource: PathBuf,
    /// The project's files.
    pub files: Vec<PathBuf>,
    /// The manifest's info lines ([`INFO_KEYS`]).
    pub info: BTreeMap<String, String>,
    /// What the last export wrote in `stream`.
    pub before: Vec<String>,
    /// The number of the zone its interiors' volumes go in.
    pub zone: u32,
    /// Whether the fog outdoors is kept out of its interiors ([`fog`]).
    pub no_fog: bool,
    /// Where the interiors' bakes are kept between exports
    /// ([`crate::bake_cache`]); none, they're all baked again.
    pub kept: Option<PathBuf>,
}

/// `is_door` tells a door archetype ([`doors::is_door`]); `ground` gives the
/// terrain around the interiors, for their light; `generated` are files made
/// for the export (the pause map's tiles): name, bytes. `time_cycles` are the
/// game's modifiers, for [`Request::no_fog`].
///
/// What takes long comes first, and can be stopped: nothing is written until
/// it's all made.
pub fn export(
    Request { resource, files, info, before, zone, no_fog, kept }: &Request,
    hashes: &HashIndex,
    is_door: &dyn Fn(u32) -> bool,
    ground: &amv::GroundOf,
    generated: &[(String, Vec<u8>)],
    time_cycles: &HashMap<u32, Modifier>,
    progress: &Progress,
) -> Result<Exported, String> {
    let io = |e: std::io::Error, p: &Path| format!("{}: {e}", p.display());
    let stream = resource.join("stream");
    let mut done = Exported::default();
    // The files for `stream`: those that don't go as they are, with their bytes.
    let mut out: Vec<(String, Option<Vec<u8>>, &PathBuf)> = Vec::new();
    for f in files {
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if f.extension().is_some_and(|e| e.eq_ignore_ascii_case("ytyp")) {
            // One converted from Blender's XML elsewhere has its interiors'
            // portals as no interior of the game has them.
            let data = std::fs::read(f).map_err(|e| io(e, f))?;
            out.push((name, Some(fix_sollumz_ytyp(data)), f));
        } else if is_game_file(f) {
            out.push((name, None, f));
        } else if is_animation(f) {
            // An animation being made goes as the dictionary the game plays.
            let text = std::fs::read_to_string(f).map_err(|e| io(e, f))?;
            let anim = AnimSource::from_json(&text).map_err(|e| format!("{name}: {e}"))?;
            let ycd = anim.bake().map_err(|e| format!("{name}: {e}"))?;
            out.push((format!("{}.ycd", anim.dictionary), Some(ycd), f));
        } else {
            done.skipped.push(name);
        }
    }
    // An interior with no ambient mask volume is lit as if outdoors, its metals
    // black by day: one is baked for each into zone `zone`, unless the project
    // has a zone of its own (a game zone edited doesn't count). And one with no
    // reflection probe has nothing of its own for them to reflect.
    let mut baked = amv::bake_project(files, *zone, hashes, ground, kept.as_deref(), progress);
    progress.go_on()?;
    // An interior with no reflection probe gets one a room: their textures, and
    // its ytyp goes out with them in its rooms (the project's file stays as it is).
    for (path, with_probe) in baked.ytyps.drain(..) {
        if let Some((_, data, _)) = out.iter_mut().find(|(_, _, from)| **from == path) {
            *data = Some(with_probe);
        }
    }
    let rooms = match no_fog {
        true => {
            let is_ytyp = |name: &str| name.to_lowercase().ends_with(".ytyp");
            let ytyps = out.iter_mut().filter(|(name, ..)| is_ytyp(name)).filter_map(|(_, data, _)| data.as_mut());
            let name = resource.file_name().unwrap_or_default().to_string_lossy();
            fog::keep_out(ytyps, &name, time_cycles)
        }
        false => fog::Rooms::default(),
    };
    // The doors, each with a door hash no other door of the resource has.
    let mut taken = HashSet::new();
    for (name, data, from) in out.iter_mut() {
        let lower = name.to_lowercase();
        let Some(stem) = lower.strip_suffix(".ymap").or_else(|| lower.strip_suffix(".ytyp")) else { continue };
        let read;
        let bytes = match data {
            Some(d) => &*d,
            None => {
                read = std::fs::read(&**from).map_err(|e| io(e, from))?;
                &read
            }
        };
        if let Some((with_doors, n)) = doors::complete_file(bytes, stem, is_door, &mut taken) {
            *data = Some(with_doors);
            done.doors += n;
        }
    }

    progress.step("Writing the files", 1.0, 1.0);
    std::fs::create_dir_all(&stream).map_err(|e| io(e, &stream))?;
    for (name, data, from) in out {
        let to = stream.join(&name);
        match data {
            Some(data) => std::fs::write(&to, data).map_err(|e| io(e, &to))?,
            None => std::fs::copy(from, &to).map(|_| ()).map_err(|e| io(e, from))?,
        }
        done.written.push(name);
    }
    if let Some(zone) = &baked.zone {
        for (ext, data) in [("ymt", &zone.ymt), ("ytd", &zone.ytd)] {
            let name = format!("{}.{ext}", amv::zone_name(zone.number));
            let to = stream.join(&name);
            std::fs::write(&to, data).map_err(|e| io(e, &to))?;
            done.written.push(name);
        }
    }
    for (name, data) in &baked.textures {
        let to = stream.join(name);
        std::fs::write(&to, data).map_err(|e| io(e, &to))?;
        done.written.push(name.clone());
    }
    for (name, data) in generated {
        let to = stream.join(name);
        std::fs::write(&to, data).map_err(|e| io(e, &to))?;
        done.written.push(name.clone());
    }
    done.volumes = baked.volumes;
    done.probes = baked.probes;
    done.reused = baked.reused;
    done.notes = baked.notes;
    done.rooms = rooms.rooms;
    done.notes.extend(rooms.notes.iter().cloned());
    // Only what RedForge wrote goes; other files in stream stay.
    for name in before {
        let gone = !done.written.iter().any(|w| w.eq_ignore_ascii_case(name));
        let file = stream.join(name);
        if gone && file.is_file() && std::fs::remove_file(&file).is_ok() {
            done.removed.push(name.clone());
        }
    }

    let manifest = resource.join("fxmanifest.lua");
    let existing = std::fs::read_to_string(&manifest).ok();
    let mut text =
        existing.clone().unwrap_or_else(|| format!("fx_version 'cerulean'\r\ngame 'rdr3'\r\n{WARNING}\r\n\r\n"));
    if !text.ends_with('\n') {
        text.push_str("\r\n");
    }
    // The ytyps taken out of stream don't stay requested.
    for name in done.removed.iter().filter(|n| n.to_lowercase().ends_with(".ytyp")) {
        let quoted = format!("'stream/{name}'");
        text = text.split_inclusive('\n').filter(|line| !line.contains(&quoted)).collect();
    }
    // The rooms' time cycles: in a file of the resource, which the manifest
    // loads before the ytyps. None any more: the one written before goes.
    let file = resource.join(fog::FILE);
    let quoted = format!("'{}'", fog::FILE);
    let ours = std::fs::read_to_string(&file).is_ok_and(|t| fog::is_ours(&t));
    if rooms.modifiers.is_empty() {
        if ours {
            std::fs::remove_file(&file).map_err(|e| io(e, &file))?;
            text = text.split_inclusive('\n').filter(|line| !line.contains(&quoted)).collect();
        }
    } else {
        std::fs::write(&file, rooms.xml()).map_err(|e| io(e, &file))?;
        if !text.contains(&quoted) {
            let lines = format!("files {{ {quoted} }}\r\ndata_file 'TIMECYCLEMOD_FILE' {quoted}\r\n");
            let at = text.find("data_file 'DLC_ITYP_REQUEST'").unwrap_or(text.len());
            text.insert_str(at, &lines);
        }
    }
    let mut added = String::new();
    if !text.contains("rdr3_warning") {
        added.push_str(&format!("{WARNING}\r\n"));
    }
    for key in INFO_KEYS {
        let Some(value) = info.get(key).map(|v| v.trim()).filter(|v| !v.is_empty()) else { continue };
        let line = format!("{key} {}", lua_string(value));
        match find_info(&text, key) {
            Some((range, _)) => text.replace_range(range, &line),
            None => added.push_str(&format!("{line}\r\n")),
        }
    }
    if !added.is_empty() {
        added.push_str("\r\n");
    }
    // Custom archetypes only load with this_is_a_map and a DLC_ITYP_REQUEST per ytyp.
    if !text.contains("this_is_a_map") {
        added.push_str("this_is_a_map 'yes'\r\n");
    }
    let mut ytyps: Vec<String> = std::fs::read_dir(&stream)
        .map_err(|e| io(e, &stream))?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_lowercase().ends_with(".ytyp"))
        .map(|n| format!("stream/{n}"))
        .collect();
    ytyps.sort();
    let missing: Vec<&String> = ytyps.iter().filter(|y| !text.contains(y.as_str())).collect();
    if !missing.is_empty() {
        added.push_str("\r\nfiles {\r\n");
        for y in &missing {
            added.push_str(&format!("    '{y}',\r\n"));
        }
        added.push_str("}\r\n");
        for y in &missing {
            added.push_str(&format!("data_file 'DLC_ITYP_REQUEST' '{y}'\r\n"));
        }
    }
    if !added.is_empty() && !text.ends_with("\n\n") && !text.ends_with("\r\n\r\n") {
        text.push_str("\r\n");
    }
    text.push_str(&added);
    if existing.as_deref() != Some(text.as_str()) {
        std::fs::write(&manifest, &text).map_err(|e| io(e, &manifest))?;
    }
    Ok(done)
}

/// An export with all it needs of the editor, to be done on another thread.
pub struct Job {
    request: Request,
    fs: Arc<Rpf8FileSystem>,
    hashes: Arc<HashIndex>,
    data: Arc<GameData>,
    terrain: Terrain,
    /// What's drawn on the pause map, whose tiles go too.
    drawing: Option<Drawing>,
    /// What changed in the prop batches, whose collision goes too.
    batches: Vec<MapEdits>,
}

/// What a [`Job`] did.
#[derive(Default)]
pub struct Done {
    pub exported: Exported,
    /// How many pause map tiles were drawn, and those where what's drawn
    /// doesn't show.
    pub tiles: usize,
    pub lost_tiles: Vec<String>,
    /// The collision of the trees and rocks deleted and placed.
    pub props: prebake::Collision,
}

impl Editor {
    /// The export of the project's files as saved.
    pub fn export_job(&self, request: Request) -> Job {
        Job {
            request,
            fs: self.fs.clone(),
            hashes: self.hashes.clone(),
            data: self.data.clone(),
            terrain: self.terrain(),
            drawing: self.pause_map_drawing(),
            batches: self.batch_edits(),
        }
    }
}

impl Job {
    /// Does it, leaving a couple of cores to the app.
    pub fn run(self, progress: &Progress) -> Result<Done, String> {
        let cores = std::thread::available_parallelism().map_or(4, usize::from);
        match rayon::ThreadPoolBuilder::new().num_threads(cores.saturating_sub(2).max(1)).build() {
            Ok(pool) => pool.install(|| self.work(progress)),
            Err(_) => self.work(progress),
        }
    }

    fn work(&self, progress: &Progress) -> Result<Done, String> {
        let mut done = Done::default();
        let mut generated = Vec::new();
        if let Some(drawing) = &self.drawing {
            progress.step("The pause map's tiles", 0.0, 0.0);
            let (tiles, lost) = drawing.tiles().map_err(|e| format!("The pause map's tiles: {e}"))?;
            (done.tiles, done.lost_tiles) = (tiles.len(), lost);
            generated.extend(tiles);
            progress.go_on()?;
        }
        if !self.batches.is_empty() {
            progress.step("The collision of trees and rocks", 0.0, 0.0);
            done.props = prebake::collision(&self.fs, &self.hashes, &self.data, &self.batches)
                .map_err(|e| format!("The collision of trees and rocks: {e}"))?;
            generated.extend(done.props.files.iter().cloned());
            progress.go_on()?;
        }
        let ground = |min, max| self.terrain.triangles(min, max);
        let time_cycles = if self.request.no_fog { timecycle::modifiers(&self.fs) } else { HashMap::new() };
        let is_door = |a| doors::is_door(&self.data, a);
        done.exported = export(&self.request, &self.hashes, &is_door, &ground, &generated, &time_cycles, progress)?;
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With nothing around it and nothing made for it.
    fn export(
        resource: &Path,
        files: &[PathBuf],
        info: &BTreeMap<String, String>,
        before: &[String],
        zone: u32,
    ) -> Result<Exported, String> {
        let request = Request {
            resource: resource.to_owned(),
            files: files.to_vec(),
            info: info.clone(),
            before: before.to_vec(),
            zone,
            no_fog: false,
            kept: None,
        };
        super::export(
            &request,
            &HashIndex::new(),
            &|_| false,
            &|_, _| Vec::new(),
            &[],
            &HashMap::new(),
            &Progress::default(),
        )
    }

    #[test]
    fn names() {
        assert_eq!(safe_name(" My Map: Valentine!! "), "my_map_valentine");
        assert_eq!(safe_name("***"), "my_map");
        assert_eq!(safe_name("ok-name_2"), "ok-name_2");
    }

    #[test]
    fn an_interior_gets_an_ambient_mask_volume() {
        use rf_formats::formats::databag::Value;
        use rf_formats::formats::meta::Meta;
        use rf_formats::formats::{self, XmlContext};
        use rf_formats::hash::joaat;

        let dir = tempfile::tempdir().unwrap();
        let hashes = HashIndex::new();
        // A model, the interior with it in its one room, and the ymap placing the interior.
        let model = include_str!("../../rf-formats/tests/data/ydr/features.ydr.xml");
        let cx = XmlContext { hashes: &hashes, folder: None };
        let shell = formats::from_xml("shell.ydr.xml", model, &cx).unwrap();
        let mut entity = Meta::create("CEntityDef").unwrap();
        entity.set_hash("archetypeName", joaat("shell"));
        entity.set_vec4("rotation", [0.0, 0.0, 0.0, 1.0]);
        entity.set_f32("scaleXY", 1.0);
        entity.set_f32("scaleZ", 1.0);
        let mut room = Meta::create("CMloRoomDef").unwrap();
        room.set_vec3("bbMin", [-2.0; 3]);
        room.set_vec3("bbMax", [2.0; 3]);
        let mut mlo = Meta::create("CMloArchetypeDef").unwrap();
        mlo.set_hash("name", joaat("house"));
        mlo.set_object("entities", Some(Value::Bags(vec![Some(entity)])));
        mlo.set_object("rooms", Some(Value::Bags(vec![Some(room)])));
        let mut ytyp = Meta::create("CMapTypes").unwrap();
        ytyp.set_object("archetypes", Some(Value::Bags(vec![Some(mlo)])));
        let mut instance = Meta::create("CMloInstanceDef").unwrap();
        instance.set_hash("archetypeName", joaat("house"));
        instance.set_vec3("position", [100.0, 200.0, 30.0]);
        instance.set_vec4("rotation", [0.0, 0.0, 0.0, 1.0]);
        let mut map = Meta::create("CMapData").unwrap();
        map.set_object("entities", Some(Value::Bags(vec![Some(instance)])));
        let files: Vec<PathBuf> = ["shell.ydr", "house.ytyp", "town.ymap"].iter().map(|f| dir.path().join(f)).collect();
        std::fs::write(&files[0], shell).unwrap();
        std::fs::write(&files[1], Meta::new(Some(ytyp)).save().unwrap()).unwrap();
        std::fs::write(&files[2], Meta::new(Some(map)).save().unwrap()).unwrap();

        let res = dir.path().join("res/town");
        // Asked to stop, nothing is written.
        let stopped = Progress::default();
        stopped.stop();
        let request = Request { resource: res.clone(), files: files.clone(), zone: 184, ..Default::default() };
        let e = super::export(&request, &hashes, &|_| false, &|_, _| Vec::new(), &[], &HashMap::new(), &stopped)
            .unwrap_err();
        assert!(e == crate::progress::STOPPED && !res.exists());

        let done = export(&res, &files, &BTreeMap::new(), &[], 184).unwrap();
        assert_eq!((done.volumes, done.probes), (1, 1), "{:?}", done.notes);
        let zone = amv::zone_name(184);
        let probe = crate::probe::texture_name(amv::uuid_for(joaat("house"), 0), joaat("house"));
        let baked = [
            format!("{zone}.ymt"),
            format!("{zone}.ytd"),
            format!("{probe}_ul.ytd"),
            format!("{probe}_hi.ytd"),
            format!("{probe}.ytd"),
            format!("{probe}_lo.ytd"),
        ];
        assert_eq!(done.written[3..], baked);
        assert!(baked.iter().all(|f| res.join("stream").join(f).exists()));
        // The ytyp that went out has the probe in its room; the project's own hasn't.
        let rooms_with_probe = |file: &Path| {
            let ytyp = Meta::read(&std::fs::read(file).unwrap()).unwrap().root.unwrap();
            crate::interior::archetypes(&ytyp).iter().flatten().filter(|m| crate::probe::has_probe(m)).count()
        };
        assert_eq!((rooms_with_probe(&res.join("stream/house.ytyp")), rooms_with_probe(&files[1])), (1, 0));
        // The entity has none of the usual flags: said, not fixed. (Its only room is
        // the whole of it, which needs no time cycle; and it has its probe now.)
        assert_eq!(done.notes.len(), 1, "{:?}", done.notes);
        assert!(done.notes[0].contains("1 of 1 entities"), "{:?}", done.notes);

        // Without the fog: the room has a time cycle of the resource's own, loaded
        // before the ytyp; the probe is still there, and the project's file as it was.
        let project_ytyp = std::fs::read(&files[1]).unwrap();
        let request = Request {
            resource: res.clone(),
            files: files.clone(),
            before: done.written.clone(),
            zone: 184,
            no_fog: true,
            ..Default::default()
        };
        let no_fog = |request: &Request| {
            super::export(request, &hashes, &|_| false, &|_, _| Vec::new(), &[], &HashMap::new(), &Progress::default())
                .unwrap()
        };
        let manifest = || std::fs::read_to_string(res.join("fxmanifest.lua")).unwrap();
        let time_cycle = || {
            let ytyp = Meta::read(&std::fs::read(res.join("stream/house.ytyp")).unwrap()).unwrap().root.unwrap();
            let mlo = crate::interior::archetypes(&ytyp)[0].as_ref().unwrap();
            mlo.bags("rooms").unwrap().last().unwrap().as_ref().unwrap().hash("timecycleName")
        };
        let before = manifest();
        // The house's only room is its outdoors: nothing to keep the fog out of.
        assert_eq!(no_fog(&request).rooms, 0);
        assert!(!res.join(fog::FILE).exists() && manifest() == before);
        let mut ytyp = Meta::read(&project_ytyp).unwrap();
        let mlo = crate::interior::archetypes_mut(ytyp.root.as_mut().unwrap()).unwrap()[0].as_mut().unwrap();
        let rooms = mlo.bags_mut("rooms").unwrap();
        rooms.push(rooms[0].clone());
        std::fs::write(&files[1], ytyp.save().unwrap()).unwrap();
        for _ in 0..2 {
            assert_eq!(no_fog(&request).rooms, 1);
            assert_eq!((time_cycle(), rooms_with_probe(&res.join("stream/house.ytyp"))), (joaat("town_no_fog"), 1));
            let text = manifest();
            assert_eq!(text.matches(fog::FILE).count(), 2, "{text}");
            assert!(text.find("TIMECYCLEMOD_FILE").unwrap() < text.find("DLC_ITYP_REQUEST").unwrap(), "{text}");
            assert!(std::fs::read_to_string(res.join(fog::FILE)).unwrap().contains("town_no_fog"));
        }
        // Not wanted any more: all as before.
        assert_eq!(no_fog(&Request { no_fog: false, ..request }).rooms, 0);
        assert!(!res.join(fog::FILE).exists() && manifest() == before && time_cycle() == 0);
        std::fs::write(&files[1], project_ytyp).unwrap();

        // A game zone edited is about the game's buildings: the volume is baked all the same.
        let game_zone = dir.path().join("amv_zone_13.ymt");
        std::fs::write(&game_zone, b"x").unwrap();
        let with_game: Vec<PathBuf> = files.iter().cloned().chain([game_zone]).collect();
        let kept = export(&res, &with_game, &BTreeMap::new(), &done.written, 184).unwrap();
        assert_eq!(kept.volumes, done.volumes);
        assert!(done.volumes > 0);

        // With a zone of its own in the project no volume is baked, and the one baked before goes.
        let own = dir.path().join("amv_zone_200.ymt");
        std::fs::write(&own, b"x").unwrap();
        let all: Vec<PathBuf> = files.iter().cloned().chain([own]).collect();
        let again = export(&res, &all, &BTreeMap::new(), &done.written, 184).unwrap();
        assert_eq!((again.volumes, again.probes), (0, 1));
        assert_eq!(again.removed, [format!("{zone}.ymt"), format!("{zone}.ytd")]);

        // Kept between exports: the second takes the volume and the probe as the
        // first baked them; moved, the interior is baked again.
        let kept = Some(dir.path().join("kept"));
        let request = Request { resource: res.clone(), files: files.clone(), zone: 184, kept, ..Default::default() };
        let run = || {
            super::export(&request, &hashes, &|_| false, &|_, _| Vec::new(), &[], &HashMap::new(), &Progress::default())
        };
        let baked_files =
            || baked.iter().map(|f| std::fs::read(res.join("stream").join(f)).unwrap()).collect::<Vec<_>>();
        let first = run().unwrap();
        assert_eq!((first.volumes, first.probes, first.reused), (1, 1, 0));
        assert_eq!(std::fs::read_dir(dir.path().join("kept")).unwrap().count(), 2);
        let made = baked_files();
        let second = run().unwrap();
        assert_eq!((second.volumes, second.probes, second.reused), (1, 1, 2));
        assert!(baked_files() == made);
        let mut map = Meta::read(&std::fs::read(&files[2]).unwrap()).unwrap();
        let entities = map.root.as_mut().unwrap().bags_mut("entities").unwrap();
        entities[0].as_mut().unwrap().set_vec3("position", [100.0, 210.0, 30.0]);
        std::fs::write(&files[2], map.save().unwrap()).unwrap();
        assert_eq!(run().unwrap().reused, 0);
    }

    #[test]
    fn exports_and_keeps_an_existing_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        let files: Vec<PathBuf> = ["a.ymap", "b.ytyp", "notes.txt"].iter().map(|f| src.join(f)).collect();
        for f in &files {
            std::fs::write(f, b"x").unwrap();
        }
        let res = dir.path().join("res/my_map");
        let mut info =
            BTreeMap::from([("author".to_string(), "Prysma".to_string()), ("version".into(), "1.0.0".into())]);
        let done = export(&res, &files, &info, &[], amv::FIRST_FREE_ZONE).unwrap();
        assert_eq!(done.skipped, ["notes.txt"]);
        assert_eq!(done.written, ["a.ymap", "b.ytyp"]);
        assert!(res.join("stream/a.ymap").exists() && res.join("stream/b.ytyp").exists());
        let text = std::fs::read_to_string(res.join("fxmanifest.lua")).unwrap();
        assert!(text.starts_with("fx_version 'cerulean'\r\ngame 'rdr3'\r\nrdr3_warning"));
        assert!(text.contains("author 'Prysma'\r\n") && text.contains("this_is_a_map 'yes'"));
        assert!(text.contains("data_file 'DLC_ITYP_REQUEST' 'stream/b.ytyp'"));
        assert_eq!(read_info(&res)["version"], "1.0.0");

        // A hand edit stays; a changed version replaces the line; nothing is added twice.
        std::fs::write(res.join("fxmanifest.lua"), text.clone() + "-- mine\r\n").unwrap();
        info.insert("version".into(), "1.1.0".into());
        std::fs::write(res.join("stream/mine.ydr"), b"x").unwrap();
        let done = export(&res, &files[..1], &info, &["a.ymap".into(), "b.ytyp".into()], amv::FIRST_FREE_ZONE).unwrap();
        // b.ytyp left the project: it goes, with its DLC_ITYP_REQUEST; a file of the user's stays.
        assert_eq!(done.removed, ["b.ytyp"]);
        assert!(!res.join("stream/b.ytyp").exists() && res.join("stream/mine.ydr").exists());
        let without = std::fs::read_to_string(res.join("fxmanifest.lua")).unwrap();
        assert!(!without.contains("b.ytyp") && without.contains("-- mine"));
        export(&res, &files, &info, &done.written, amv::FIRST_FREE_ZONE).unwrap();
        let again = std::fs::read_to_string(res.join("fxmanifest.lua")).unwrap();
        assert!(again.contains("-- mine") && again.contains("version '1.1.0'") && !again.contains("1.0.0"));
        assert_eq!(again.matches("DLC_ITYP_REQUEST").count(), 1);
        assert_eq!(again.matches("this_is_a_map").count(), 1);
    }

    #[test]
    fn doors_go_with_a_door_hash_each() {
        use rf_formats::formats::databag::{DataBag, Value};
        use rf_formats::formats::meta::Meta;
        use rf_formats::hash::joaat;

        let door = joaat("p_door41x");
        let entity = |archetype: u32, x: f32| {
            let mut e = Meta::create("CEntityDef").unwrap();
            e.set_hash("archetypeName", archetype);
            e.set_vec3("position", [x, 0.0, 0.0]);
            Some(e)
        };
        // A ymap with two doors and a chair, the second door copied outside
        // RedForge into an interior with the hash the first gets.
        let dir = tempfile::tempdir().unwrap();
        let mut map = Meta::create("CMapData").unwrap();
        map.set_object("entities", Some(Value::Bags(vec![entity(door, 1.0), entity(door, 2.0), entity(7, 3.0)])));
        let copied = {
            let mut e = entity(door, 1.0).unwrap();
            let id = doors::script_entity_id(door, doors::new_hash("town", door, [1.0, 0.0, 0.0], 0), None);
            e.set_object("extensions", Some(Value::Bags(vec![id])));
            e
        };
        let mut mlo = Meta::create("CMloArchetypeDef").unwrap();
        mlo.set_hash("name", joaat("house"));
        mlo.set_object("entities", Some(Value::Bags(vec![Some(copied)])));
        let mut ytyp = Meta::create("CMapTypes").unwrap();
        ytyp.set_object("archetypes", Some(Value::Bags(vec![Some(mlo)])));
        let files: Vec<PathBuf> = ["town.ymap", "house.ytyp"].iter().map(|f| dir.path().join(f)).collect();
        std::fs::write(&files[0], Meta::new(Some(map)).save().unwrap()).unwrap();
        std::fs::write(&files[1], Meta::new(Some(ytyp)).save().unwrap()).unwrap();
        let project: Vec<Vec<u8>> = files.iter().map(|f| std::fs::read(f).unwrap()).collect();

        let res = dir.path().join("res");
        let request = Request { resource: res.clone(), files: files.clone(), zone: 184, ..Default::default() };
        let is_door = |a| a == door;
        let done = super::export(
            &request,
            &HashIndex::new(),
            &is_door,
            &|_, _| Vec::new(),
            &[],
            &HashMap::new(),
            &Progress::default(),
        )
        .unwrap();
        assert_eq!(done.doors, 3);
        let read =
            |name: &str| Meta::read(&std::fs::read(res.join("stream").join(name)).unwrap()).unwrap().root.unwrap();
        let map = read("town.ymap");
        let in_map: Vec<&DataBag> = map.bags("entities").unwrap().iter().flatten().collect();
        let ytyp = read("house.ytyp");
        let mlo = crate::interior::archetypes(&ytyp)[0].as_ref().unwrap();
        let in_house = mlo.bags("entities").unwrap()[0].as_ref().unwrap();
        let hashes = [doors::door_hash(in_map[0]), doors::door_hash(in_map[1]), doors::door_hash(in_house)];
        assert_eq!(hashes[0], doors::new_hash("town", door, [1.0, 0.0, 0.0], 0));
        assert_eq!(hashes[1], doors::new_hash("town", door, [2.0, 0.0, 0.0], 0));
        // The copy's hash was the first door's: it gets its own.
        assert_eq!(hashes[2], doors::new_hash(&format!("house_{:08x}", joaat("house")), door, [1.0, 0.0, 0.0], 0));
        assert_eq!(doors::door_hash(in_map[2]), 0, "a chair");
        // The project's files stay as they are.
        assert!(files.iter().zip(&project).all(|(f, p)| std::fs::read(f).unwrap() == *p));
        // Exported again, the same hashes.
        let again = super::export(
            &request,
            &HashIndex::new(),
            &is_door,
            &|_, _| Vec::new(),
            &[],
            &HashMap::new(),
            &Progress::default(),
        )
        .unwrap();
        assert_eq!(again.doors, 3);
        assert_eq!(doors::door_hash(read("town.ymap").bags("entities").unwrap()[1].as_ref().unwrap()), hashes[1]);
    }

    #[test]
    fn animations_go_as_the_dictionary_the_game_plays() {
        use crate::anim::BoneKeys;
        let dir = tempfile::tempdir().unwrap();
        let mut anim =
            AnimSource { dictionary: "my@wave".into(), clip: "wave".into(), frames: 31, ..Default::default() };
        let mut arm = BoneKeys::new(40269, "SKEL_R_UpperArm", glam::Quat::IDENTITY, glam::Vec3::ZERO);
        arm.key_rotation(0.0, glam::Quat::IDENTITY);
        anim.bones.push(arm);
        let file = dir.path().join("wave.rfanim.json");
        std::fs::write(&file, anim.to_json()).unwrap();
        let res = dir.path().join("res");
        let done = export(&res, std::slice::from_ref(&file), &BTreeMap::new(), &[], amv::FIRST_FREE_ZONE).unwrap();
        assert_eq!(done.written, ["my@wave.ycd"]);
        assert!(done.skipped.is_empty());
        assert_eq!(std::fs::read(res.join("stream/my@wave.ycd")).unwrap(), anim.bake().unwrap());

        // Its dictionary renamed: the one written before goes.
        anim.dictionary = "my@hello".into();
        std::fs::write(&file, anim.to_json()).unwrap();
        let again =
            export(&res, std::slice::from_ref(&file), &BTreeMap::new(), &done.written, amv::FIRST_FREE_ZONE).unwrap();
        assert_eq!((again.written, again.removed), (vec!["my@hello.ycd".to_string()], vec!["my@wave.ycd".to_string()]));

        // One that can't be baked stops the export, saying which.
        anim.bones.clear();
        std::fs::write(&file, anim.to_json()).unwrap();
        let e = export(&res, &[file], &BTreeMap::new(), &[], amv::FIRST_FREE_ZONE).unwrap_err();
        assert!(e.starts_with("wave.rfanim.json: "), "{e}");
    }
}
