//! The in-game tests of milestone 2.10 (`REDFORGE_GAME_DIR` must be the game):
//!
//! - `survey`: Valentine's ground, trees and grass, as text maps, for picking
//!   the test's spots;
//! - `veg <resource folder>` (issue #41): the game's grass and tree batches
//!   edited with RedForge's own code (what the app's Place, Delete and save
//!   do), as a RedM resource with `/veg` commands;
//! - `amv <resource folder>` (issue #29): three of the game's ambient mask
//!   volume zones with their items switched off or deleted, as a RedM
//!   resource with `/amv` commands;
//! - `cut`, `rate`, `batches` (issue #42): the felled trees cut out of the
//!   cell's prebaked collision, how much of each prop archetype's collision
//!   the game prebakes, and the prop batches' fields. `veg` cuts and bakes
//!   the collision as the export does.
//!
//! `cargo run --release -p rf-editor --example redm_tests -- survey`

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{Quat, Vec2, Vec3};
use rf_editor::batches;
use rf_editor::navgen::collision::{self, Triangle, WorldBox};
use rf_editor::placement::Placement;
use rf_formats::formats::databag::{DataBag, Value};
use rf_formats::formats::meta::Meta;
use rf_formats::formats::pso::PsoFile;
use rf_formats::hash::{HashIndex, joaat};
use rf_formats::rpf8::{Rpf8FileSystem, Rpf8Keys};
use rf_game::GameData;
use rf_world::batch::{batch_list, batch_list_mut, instance_list, instance_list_mut, instance_transform};

const ARCHETYPE_NAME: u32 = 0xA023_A02C;
const BATCH_AABB: u32 = 0x6ECE_BA6E;
const MIN: u32 = 0xFE30_E6F3;
const MAX: u32 = 0x6060_68C4;
const INSTANCE_LIST: u32 = 0x1C08_0BB9;
const NORMAL_X: u32 = 0xBB0B_13F0;
const NORMAL_Y: u32 = 0x1051_BE7C;

/// Valentine's main street, roughly.
const VALENTINE: Vec2 = Vec2::new(-290.0, 790.0);

struct Game {
    fs: Rpf8FileSystem,
    data: Arc<GameData>,
    strings: HashIndex,
}

fn game() -> Game {
    let dir = PathBuf::from(std::env::var_os("REDFORGE_GAME_DIR").expect("REDFORGE_GAME_DIR"));
    let strings = HashIndex::new();
    strings.load_file(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rdr2/strings.txt")).unwrap();
    let fs = Rpf8FileSystem::open(&dir, Rpf8Keys::from_game_folder(&dir).unwrap(), &strings).unwrap();
    let data = Arc::new(GameData::load(&fs, &strings));
    Game { fs, data, strings }
}

/// A ymap of the game's: its file, and its data as read.
struct MapFile {
    name: String,
    meta: Meta,
}

impl MapFile {
    fn root(&self) -> &DataBag {
        self.meta.root.as_ref().unwrap()
    }
    fn root_mut(&mut self) -> &mut DataBag {
        self.meta.root.as_mut().unwrap()
    }
}

/// The terrain's tree and grass ymaps (`terrain/instance_placement`) whose
/// entities' box takes in `p`.
fn cell_maps(g: &Game, p: Vec2) -> Vec<MapFile> {
    let mut out = Vec::new();
    for (hash, file) in g.data.stream_entries("ymap") {
        let path = g.fs.path(file);
        if !path.contains("instance_placement") || !(path.contains("__trees_") || path.contains("__grass_")) {
            continue;
        }
        // The streaming box is centred on the cell: skip the far ones unread.
        let Some(c) = g.data.map_data_cache.get(&hash) else { continue };
        let centre = (Vec2::new(c.streaming_min[0], c.streaming_min[1])
            + Vec2::new(c.streaming_max[0], c.streaming_max[1]))
            / 2.0;
        if (centre - p).abs().max_element() > 600.0 {
            continue;
        }
        let meta = Meta::read(&g.fs.extract_loose(file).unwrap()).unwrap();
        let root = meta.root.as_ref().unwrap();
        let (lo, hi) = (root.vec3("entitiesExtentsMin"), root.vec3("entitiesExtentsMax"));
        if p.x >= lo[0] && p.x <= hi[0] && p.y >= lo[1] && p.y <= hi[1] {
            let name = path.rsplit('/').next().unwrap().trim_end_matches(".ymap").to_owned();
            out.push(MapFile { name, meta });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// An instance of a batch, placed.
struct Placed {
    archetype: u32,
    grass: bool,
    batch: u32,
    index: u32,
    at: Vec3,
}

fn instances(root: &DataBag) -> Vec<Placed> {
    let mut out = Vec::new();
    for grass in [false, true] {
        for (b, batch) in batch_list(root, grass).into_iter().flatten().enumerate() {
            let Some(batch) = batch else { continue };
            for (i, item) in instance_list(batch).into_iter().flatten().enumerate() {
                let Some(item) = item else { continue };
                let m = instance_transform(batch, grass, item);
                out.push(Placed {
                    archetype: batch.hash(ARCHETYPE_NAME),
                    grass,
                    batch: b as u32,
                    index: i as u32,
                    at: Vec3::new(m[12], m[13], m[14]),
                });
            }
        }
    }
    out
}

/// The ground: the static collision's upward faces (without the trees'
/// prebaked collision), in 4 m buckets.
struct Ground {
    triangles: Vec<Triangle>,
    buckets: HashMap<(i32, i32), Vec<u32>>,
}

const BUCKET: f32 = 4.0;

impl Ground {
    fn load(g: &Game, area: WorldBox) -> Self {
        let mut triangles = Vec::new();
        for p in collision::files_in(&g.data, area, &[]) {
            if g.fs.path(p.file).contains("static_instance") {
                continue;
            }
            collision::read_triangles(&g.fs, p, area, &mut triangles);
        }
        triangles.retain(|t| t.normal().z > 0.3);
        let mut buckets: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (k, t) in triangles.iter().enumerate() {
            let lo = t.v.iter().fold(Vec2::MAX, |a, v| a.min(v.truncate()));
            let hi = t.v.iter().fold(Vec2::MIN, |a, v| a.max(v.truncate()));
            for x in (lo.x / BUCKET).floor() as i32..=(hi.x / BUCKET).floor() as i32 {
                for y in (lo.y / BUCKET).floor() as i32..=(hi.y / BUCKET).floor() as i32 {
                    buckets.entry((x, y)).or_default().push(k as u32);
                }
            }
        }
        Ground { triangles, buckets }
    }

    /// The highest upward face at `p` below `below`, and its triangle.
    fn hit(&self, p: Vec2, below: f32) -> Option<(f32, &Triangle)> {
        let key = ((p.x / BUCKET).floor() as i32, (p.y / BUCKET).floor() as i32);
        let mut best: Option<(f32, &Triangle)> = None;
        for &k in self.buckets.get(&key)? {
            let t = &self.triangles[k as usize];
            if let Some(z) = height_at(t, p)
                && z < below
                && best.is_none_or(|(b, _)| z > b)
            {
                best = Some((z, t));
            }
        }
        best
    }
}

fn height_at(t: &Triangle, p: Vec2) -> Option<f32> {
    let [a, b, c] = t.v;
    let d = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
    if d.abs() < 1e-9 {
        return None;
    }
    let l1 = ((b.y - c.y) * (p.x - c.x) + (c.x - b.x) * (p.y - c.y)) / d;
    let l2 = ((c.y - a.y) * (p.x - c.x) + (a.x - c.x) * (p.y - c.y)) / d;
    let l3 = 1.0 - l1 - l2;
    (l1 >= -1e-4 && l2 >= -1e-4 && l3 >= -1e-4).then_some(l1 * a.z + l2 * b.z + l3 * c.z)
}

fn material_char(name: &str) -> char {
    let n = name.to_lowercase();
    let has = |s: &[&str]| s.iter().any(|w| n.contains(w));
    if has(&["water"]) {
        '~'
    } else if has(&["mud"]) {
        'm'
    } else if has(&["grass", "leaves", "moss"]) {
        'g'
    } else if has(&["dirt", "soil", "sand", "gravel", "clay"]) {
        'd'
    } else if has(&["wood", "plank"]) {
        'w'
    } else if has(&["stone", "rock", "brick", "concrete", "tile", "cobble"]) {
        's'
    } else if has(&["metal", "tin", "iron"]) {
        'i'
    } else {
        '.'
    }
}

fn survey(g: &Game) {
    let half = 160.0;
    let maps = cell_maps(g, VALENTINE);
    for m in &maps {
        let list = instances(m.root());
        let near = list.iter().filter(|p| (p.at.truncate() - VALENTINE).abs().max_element() < half).count();
        let mut kinds: HashMap<u32, usize> = HashMap::new();
        for p in &list {
            *kinds.entry(p.archetype).or_default() += 1;
        }
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
        let top: Vec<String> = kinds.iter().take(8).map(|(a, n)| format!("{} {n}", g.strings.name(*a))).collect();
        println!("{}: {} instances, {near} near Valentine; {}", m.name, list.len(), top.join(", "));
    }
    let area =
        (VALENTINE.extend(0.0) - Vec3::new(half, half, 0.0), VALENTINE.extend(400.0) + Vec3::new(half, half, 0.0));
    let ground = Ground::load(g, area);
    let materials = rf_game::materials::Materials::load(&g.fs);
    let mut counts: HashMap<char, HashMap<String, usize>> = HashMap::new();
    let cells = (2.0 * half / BUCKET) as i32;
    let at =
        |x: i32, y: i32| VALENTINE + Vec2::new(-half + (x as f32 + 0.5) * BUCKET, half - (y as f32 + 0.5) * BUCKET);
    let mut trees: HashMap<(i32, i32), char> = HashMap::new();
    let mut grass: HashMap<(i32, i32), usize> = HashMap::new();
    for m in &maps {
        for p in instances(m.root()) {
            let rel = p.at.truncate() - (VALENTINE + Vec2::new(-half, half));
            let key = ((rel.x / BUCKET).floor() as i32, (-rel.y / BUCKET).floor() as i32);
            if p.grass {
                *grass.entry(key).or_default() += 1;
            } else {
                let n = g.strings.name(p.archetype);
                trees.insert(key, if n.contains("tree") { 'T' } else { 'b' });
            }
        }
    }
    println!("\nground (m mud, d dirt, g grass, w wood, s stone, i metal, ~ water), trees T, bushes b; 4 m a char");
    println!(
        "x from {} to {}, y from {} (top) to {}",
        VALENTINE.x - half,
        VALENTINE.x + half,
        VALENTINE.y + half,
        VALENTINE.y - half
    );
    for y in 0..cells {
        let mut line = String::new();
        for x in 0..cells {
            if let Some(c) = trees.get(&(x, y)) {
                line.push(*c);
                continue;
            }
            let c = match ground.hit(at(x, y), 1000.0) {
                Some((_, t)) => {
                    let name = materials.name(t.material.data1.hash());
                    let c = material_char(&name);
                    *counts.entry(c).or_default().entry(name).or_default() += 1;
                    c
                }
                None => ' ',
            };
            line.push(c);
        }
        let y_label = VALENTINE.y + half - (y as f32 + 0.5) * BUCKET;
        println!("{y_label:6.0} {line}");
    }
    println!("\ngrass instances per 4 m (. 1-5, : 6-20, # more)");
    for y in 0..cells {
        let line: String = (0..cells)
            .map(|x| match grass.get(&(x, y)).copied().unwrap_or(0) {
                0 => ' ',
                1..=5 => '.',
                6..=20 => ':',
                _ => '#',
            })
            .collect();
        let y_label = VALENTINE.y + half - (y as f32 + 0.5) * BUCKET;
        println!("{y_label:6.0} {line}");
    }
    for (c, names) in counts {
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort_by_key(|n| std::cmp::Reverse(n.1));
        let top: Vec<String> = names.iter().take(6).map(|(n, k)| format!("{n} {k}")).collect();
        println!("{c}: {}", top.join(", "));
    }

    // The trees, their sizes, and the groups of big ones.
    let all: Vec<(String, Placed)> =
        maps.iter().flat_map(|m| instances(m.root()).into_iter().map(|p| (m.name.clone(), p))).collect();
    let mut kinds: HashMap<u32, usize> = HashMap::new();
    for (_, p) in all.iter().filter(|(_, p)| !p.grass) {
        *kinds.entry(p.archetype).or_default() += 1;
    }
    println!("\nprop batch archetypes in the cell (radius, height):");
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
    for (a, n) in &kinds {
        let name = g.strings.name(*a);
        if let Some(arch) = g.data.archetypes.get(a)
            && name.contains("tree")
        {
            println!("  {name}: {n}, radius {:.1}, height {:.1}", arch.bs_radius, arch.bb_max[2] - arch.bb_min[2]);
        }
    }
    let big = |p: &Placed| {
        g.strings.name(p.archetype).contains("tree")
            && g.data.archetypes.get(&p.archetype).is_some_and(|a| a.bb_max[2] - a.bb_min[2] > 12.0)
    };
    let trees: Vec<&(String, Placed)> =
        all.iter().filter(|(_, p)| !p.grass && big(p) && (p.at.truncate() - VALENTINE).length() < 260.0).collect();
    println!("\nbig trees within 260 m: {}; groups of 3+ within 12 m, nearest the street first:", trees.len());
    let mut groups: Vec<(f32, Vec2, usize)> = Vec::new();
    for (_, t) in &trees {
        let n = trees.iter().filter(|(_, o)| (o.at.truncate() - t.at.truncate()).length() < 12.0).count();
        if n >= 3 {
            groups.push(((t.at.truncate() - VALENTINE).length(), t.at.truncate(), n));
        }
    }
    groups.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (d, p, n) in groups.iter().take(12) {
        println!("  {n} around {:.1} {:.1}, {d:.0} m away", p.x, p.y);
    }
    // Grassy spots with no props near: where to erase grass.
    println!("\ngrass to erase, most within 6 m with no prop within 8 m, near the street:");
    let mut spots: Vec<(usize, Vec2)> = Vec::new();
    for x in -40..=40 {
        for y in -40..=40 {
            let p = VALENTINE + Vec2::new(x as f32 * 4.0, y as f32 * 4.0);
            let near = |r: f32, grass: bool| {
                all.iter().filter(|(_, o)| o.grass == grass && (o.at.truncate() - p).length() < r).count()
            };
            if near(8.0, false) == 0 {
                spots.push((near(6.0, true), p));
            }
        }
    }
    spots.sort_by_key(|s| std::cmp::Reverse(s.0));
    for (n, p) in spots.iter().take(10) {
        println!("  {n} at {:.0} {:.0}, {:.0} m from the street", p.x, p.y, (*p - VALENTINE).length());
    }
}

/// A place the resource takes the player to, and what to look at there.
struct Spot {
    name: &'static str,
    at: Vec3,
    heading: f32,
    /// Held in the air (a view from far).
    hold: bool,
    check: String,
}

/// A post marking a spot: where, its colour, and what it marks.
type Post = (Vec3, [u8; 3], &'static str);

const CLIENT: &str = r#"-- @DESCRIPTION@
-- Made by redforge-rs/crates/rf-editor/examples/redm_tests.rs.
--
-- /@CMD@             lists the spots
-- /@CMD@ <spot>      goes there (noon, clock paused) and says what to check
-- /@CMD@posts        shows or hides the posts marking what changed
-- /@CMD@where        says how far and which way the nearest post is

local SPOTS = {
@SPOTS@}

local POSTS = {
@POSTS@}

local function say(text)
    print('[@NAME@] ' .. text)
    TriggerEvent('chat:addMessage', { args = { '@CMD@', text } })
end

-- What is moved: the horse when riding, or the ped.
local function body()
    local ped = PlayerPedId()
    if IsPedOnMount(ped) then
        return GetMount(ped)
    end
    return ped
end

local function go(s)
    local e = body()
    -- Held still until the ground is there, so the ped doesn't fall through.
    FreezeEntityPosition(e, true)
    SetEntityCoordsNoOffset(e, s.x, s.y, s.z, false, false, false)
    SetEntityHeading(e, s.h)
    RequestCollisionAtCoord(s.x, s.y, s.z)
    local start = GetGameTimer()
    while not HasCollisionLoadedAroundEntity(e) and GetGameTimer() - start < 5000 do
        Wait(50)
    end
    if not s.hold then
        FreezeEntityPosition(e, false)
    end
    -- NETWORK_CLOCK_TIME_OVERRIDE(hour, minute, second, transition ms, pause the clock)
    Citizen.InvokeNative(0x669E223E64B1903C, 12, 0, 0, 0, true)
end

RegisterCommand('@CMD@', function(_, args)
    for _, s in ipairs(SPOTS) do
        if s.name == args[1] then
            CreateThread(function()
                go(s)
                say(s.name .. ': ' .. s.check)
            end)
            return
        end
    end
    local names = {}
    for _, s in ipairs(SPOTS) do
        names[#names + 1] = s.name
    end
    say('/@CMD@ ' .. table.concat(names, ' | '))
end, false)

local posts = true

RegisterCommand('@CMD@where', function()
    local me = GetEntityCoords(PlayerPedId())
    local best, far = nil, math.huge
    for _, p in ipairs(POSTS) do
        local d = #(me - vector3(p[1], p[2], p[3]))
        if d < far then
            best, far = p, d
        end
    end
    if not best then
        say('no posts')
        return
    end
    local ways = { 'north', 'north-east', 'east', 'south-east', 'south', 'south-west', 'west', 'north-west' }
    local angle = math.deg(math.atan(best[1] - me.x, best[2] - me.y)) % 360
    say(('nearest post: %s, %.0f m %s'):format(best[7], far, ways[math.floor((angle + 22.5) / 45) % 8 + 1]))
end, false)

RegisterCommand('@CMD@posts', function()
    posts = not posts
    say(posts and 'posts shown' or 'posts hidden')
end, false)

CreateThread(function()
    while true do
        if posts and #POSTS > 0 then
            local me = GetEntityCoords(PlayerPedId())
            for _, p in ipairs(POSTS) do
                if #(me - vector3(p[1], p[2], p[3])) < 500.0 then
                    -- DRAW_MARKER: a cylinder (0x94FDAE17) 0.6 m wide and 15 m tall
                    Citizen.InvokeNative(0x2A32FAA57B937173, 0x94FDAE17, p[1], p[2], p[3], 0.0, 0.0, 0.0, 0.0, 0.0,
                        0.0, 0.6, 0.6, 15.0, p[4], p[5], p[6], 200, false, false, 2, false, nil, nil, false)
                end
            end
            Wait(0)
        else
            Wait(500)
        end
    end
end)
"#;

const MANIFEST: &str = "fx_version 'cerulean'
game 'rdr3'
rdr3_warning 'I acknowledge that this is a prerelease build of RedM, and I am aware my resources *will* become incompatible once RedM ships.'

description @DESCRIPTION_LUA@
this_is_a_map 'yes'
client_script 'client.lua'
";

fn lua_string(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// Writes `fxmanifest.lua` and `client.lua` of a test resource (its files
/// are in `stream/` already).
fn write_resource(dir: &Path, cmd: &str, description: &str, spots: &[Spot], posts: &[Post]) {
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    let mut spot_lines = String::new();
    for s in spots {
        writeln!(
            spot_lines,
            "    {{ name = '{}', x = {:.2}, y = {:.2}, z = {:.2}, h = {:.1}, hold = {}, check = {} }},",
            s.name,
            s.at.x,
            s.at.y,
            s.at.z,
            s.heading,
            s.hold,
            lua_string(&s.check)
        )
        .unwrap();
    }
    let mut post_lines = String::new();
    for (p, c, what) in posts {
        writeln!(
            post_lines,
            "    {{ {:.2}, {:.2}, {:.2}, {}, {}, {}, {} }},",
            p.x,
            p.y,
            p.z,
            c[0],
            c[1],
            c[2],
            lua_string(what)
        )
        .unwrap();
    }
    let fill = |t: &str| {
        t.replace("@DESCRIPTION_LUA@", &lua_string(description))
            .replace("@DESCRIPTION@", description)
            .replace("@CMD@", cmd)
            .replace("@NAME@", &name)
            .replace("@SPOTS@", &spot_lines)
            .replace("@POSTS@", &post_lines)
    };
    std::fs::write(dir.join("fxmanifest.lua"), fill(MANIFEST)).unwrap();
    std::fs::write(dir.join("client.lua"), fill(CLIENT)).unwrap();
}

/// A small deterministic random sequence (xorshift), in 0..1.
struct Random(u32);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

const ERASE_AT: Vec2 = Vec2::new(-414.0, 746.0);
const ERASE_RADIUS: f32 = 7.0;
const FELL_AT: Vec2 = Vec2::new(-253.0, 867.0);
const FELL_RADIUS: f32 = 9.0;
const STREET_Y: f32 = 790.0;
const GRASS_RADIUS: f32 = 3.5;
const TREE: &str = "p_tree_engoak_01";
const GRASS: &str = "rdr_grass_med_aa";

fn is_big_tree(g: &Game, archetype: u32) -> bool {
    g.strings.name(archetype).contains("tree")
        && g.data.archetypes.get(&archetype).is_some_and(|a| a.bb_max[2] - a.bb_min[2] > 12.0)
}

/// The ground at `p`, and its normal.
fn on_ground(ground: &Ground, p: Vec2) -> (Vec3, Vec3) {
    let (z, t) = ground.hit(p, 1000.0).unwrap_or_else(|| panic!("no ground at {p}"));
    (p.extend(z), t.normal())
}

/// A new grass batch like `template`, its box around `points` (on the ground,
/// with their normals), with one instance each: added to the map's grass
/// list, placed with [`batches::set`] (which rebuilds its population grid).
fn add_grass(
    root: &mut DataBag,
    template: &DataBag,
    points: &[(Vec3, Vec3)],
    rng: &mut Random,
    bounds: &dyn Fn(&DataBag) -> Option<batches::Bounds>,
) -> u32 {
    let mut batch = template.clone();
    let lo = points.iter().fold(Vec3::MAX, |a, p| a.min(p.0)) - Vec3::splat(0.5);
    let hi = points.iter().fold(Vec3::MIN, |a, p| a.max(p.0)) + Vec3::splat(0.5);
    let aabb = batch.bag_mut(BATCH_AABB).unwrap();
    aabb.set_vec4(MIN, lo.extend(0.0).to_array());
    aabb.set_vec4(MAX, hi.extend(0.0).to_array());
    let item = instance_list(template).unwrap().iter().flatten().next().unwrap().clone();
    batch.set_object(INSTANCE_LIST, Some(Value::Bags(vec![Some(item); points.len()])));
    if batch_list(root, true).is_none() {
        if root.bag("instancedData").is_none() {
            root.set_bag("instancedData", Meta::create("rage__fwInstancedMapData"));
        }
        root.bag_mut("instancedData").unwrap().set_object("GrassInstanceList", Some(Value::Bags(Vec::new())));
    }
    let list = batch_list_mut(root, true).unwrap();
    list.push(Some(batch));
    let b = list.len() as u32 - 1;
    let range = template.vec3(0xA066_4EE6u32); // ScaleRange
    let edits: Vec<(batches::InstanceRef, Placement)> = points
        .iter()
        .enumerate()
        .map(|(i, (p, _))| {
            let scale = range[0] + (range[1] - range[0]) * (0.3 + 0.5 * rng.next());
            let placement = Placement {
                position: *p,
                orientation: Quat::from_rotation_z(rng.next() * std::f32::consts::TAU),
                scale: Vec3::splat(scale),
            };
            ((true, b, i as u32), placement)
        })
        .collect();
    batches::set(root, &edits, bounds);
    let batch = batch_list_mut(root, true).unwrap()[b as usize].as_mut().unwrap();
    for (item, (_, n)) in instance_list_mut(batch).unwrap().iter_mut().zip(points) {
        let item = item.as_mut().unwrap();
        let byte = |v: f32| ((v.clamp(-1.0, 1.0) + 1.0) / 2.0 * 255.0).round() as u8;
        item.set_u8(NORMAL_X, byte(n.x));
        item.set_u8(NORMAL_Y, byte(n.y));
    }
    b
}

/// Points on the ground in a disc, about 3 a square metre.
fn grass_points(ground: &Ground, centre: Vec2, radius: f32, rng: &mut Random) -> Vec<(Vec3, Vec3)> {
    let step = 0.58;
    let n = (radius / step) as i32;
    let mut out = Vec::new();
    for x in -n..=n {
        for y in -n..=n {
            let p = centre + Vec2::new(x as f32 + rng.next() - 0.5, y as f32 + rng.next() - 0.5) * step;
            if (p - centre).length() <= radius {
                out.push(on_ground(ground, p));
            }
        }
    }
    out
}

fn tree_at(ground: &Ground, p: Vec2, rng: &mut Random) -> Placement {
    Placement {
        position: on_ground(ground, p).0,
        orientation: Quat::from_rotation_z(rng.next() * std::f32::consts::TAU),
        scale: Vec3::ONE,
    }
}

fn save_map(g: &Game, mut meta: Meta, name: &str, stream: &Path) {
    let root = meta.root.as_mut().unwrap();
    rf_editor::save::update_map(root, &g.data.archetypes);
    std::fs::write(stream.join(format!("{name}.ymap")), meta.save().unwrap()).unwrap();
}

/// Issue #41.
fn veg(g: &Game, out: &Path) {
    let stream = out.join("stream");
    std::fs::create_dir_all(&stream).unwrap();
    for e in std::fs::read_dir(&stream).unwrap() {
        std::fs::remove_file(e.unwrap().path()).unwrap();
    }
    let mut maps = cell_maps(g, VALENTINE);
    // As the game has them, for the collision (#42).
    let originals: Vec<Vec<rf_editor::prebake::Instance>> =
        maps.iter().map(|m| rf_editor::prebake::instances(m.root())).collect();
    let area = (Vec3::new(-470.0, 550.0, -100.0), Vec3::new(-180.0, 920.0, 600.0));
    let ground = Ground::load(g, area);
    let bounds = |batch: &DataBag| g.data.archetypes.get(&batch.hash(ARCHETYPE_NAME)).map(batches::Bounds::of);
    let mut rng = Random(0x2_41);
    let mut touched = vec![false; maps.len()];
    let mut posts: Vec<Post> = Vec::new();
    let mut spots: Vec<Spot> = Vec::new();

    // Grass erased: every grass instance in the disc, from every ymap.
    let mut erased = 0;
    for (k, m) in maps.iter_mut().enumerate() {
        let ids: Vec<batches::InstanceRef> = instances(m.root())
            .iter()
            .filter(|p| p.grass && (p.at.truncate() - ERASE_AT).length() < ERASE_RADIUS)
            .map(|p| (true, p.batch, p.index))
            .collect();
        if !ids.is_empty() {
            erased += ids.len();
            batches::remove(m.root_mut(), &ids, &bounds);
            touched[k] = true;
        }
    }
    for k in 0..8 {
        let a = k as f32 / 8.0 * std::f32::consts::TAU;
        let p = ERASE_AT + Vec2::from_angle(a) * ERASE_RADIUS;
        posts.push((on_ground(&ground, p).0, [255, 220, 0], "yellow, the erased grass's edge"));
    }
    let view = on_ground(&ground, ERASE_AT - Vec2::new(0.0, ERASE_RADIUS + 6.0)).0;
    spots.push(Spot {
        name: "grass",
        at: view + Vec3::Z,
        heading: 0.0,
        hold: false,
        check: format!(
            "the {erased} grass instances inside the yellow posts ({ERASE_RADIUS} m round) were erased from the game's \
             l_09 grass ymaps. Is that disc bare, with the grass around it as before?"
        ),
    });

    // Big trees felled.
    let mut felled = Vec::new();
    for (k, m) in maps.iter_mut().enumerate() {
        let hits: Vec<Placed> = instances(m.root())
            .into_iter()
            .filter(|p| !p.grass && is_big_tree(g, p.archetype) && (p.at.truncate() - FELL_AT).length() < FELL_RADIUS)
            .collect();
        if !hits.is_empty() {
            let ids: Vec<batches::InstanceRef> = hits.iter().map(|p| (false, p.batch, p.index)).collect();
            for p in &hits {
                felled.push((m.name.clone(), g.strings.name(p.archetype), p.at));
                posts.push((p.at, [255, 255, 255], "white, a deleted tree"));
            }
            batches::remove(m.root_mut(), &ids, &bounds);
            touched[k] = true;
        }
    }
    let view = on_ground(&ground, FELL_AT - Vec2::new(0.0, FELL_RADIUS + 8.0)).0;
    spots.push(Spot {
        name: "felled",
        at: view + Vec3::Z,
        heading: 0.0,
        hold: false,
        check: format!(
            "{} big trees were deleted where the white posts are, and their prebaked collision cut out of the \
             game's (#42). Walk, ride and shoot through each post: no invisible wall any more?",
            felled.len()
        ),
    });

    // Grass and trees added along the main street, west to east.
    let grass_template = maps
        .iter()
        .filter(|m| m.name.contains("__grass_"))
        .find_map(|m| {
            batch_list(m.root(), true)?.iter().flatten().find(|b| b.hash(ARCHETYPE_NAME) == joaat(GRASS)).cloned()
        })
        .expect("a grass batch to copy");
    let tree = joaat(TREE);
    let lod_dist = g.data.archetypes[&tree].lod_dist;

    // In the game's own ymaps: a new grass batch in the first grass ymap, and
    // trees in the trees ymap that has a batch of them already.
    let grass_map = maps.iter().position(|m| m.name.contains("__grass_")).unwrap();
    let points = grass_points(&ground, Vec2::new(-345.0, STREET_Y), GRASS_RADIUS, &mut rng);
    add_grass(maps[grass_map].root_mut(), &grass_template, &points, &mut rng, &bounds);
    touched[grass_map] = true;
    posts.push((points[0].0, [0, 200, 0], "green, grass added to the game's ymap"));
    let tree_map = maps
        .iter()
        .position(|m| {
            batch_list(m.root(), false).is_some_and(|l| l.iter().flatten().any(|b| b.hash(ARCHETYPE_NAME) == tree))
        })
        .expect("a trees ymap with the tree");
    for x in [-305.0, -297.0] {
        let p = tree_at(&ground, Vec2::new(x, STREET_Y), &mut rng);
        batches::add(maps[tree_map].root_mut(), tree, lod_dist, &p, &bounds).unwrap();
        posts.push((p.position, [255, 140, 0], "orange, a tree added to the game's ymap"));
    }
    touched[tree_map] = true;

    // In a ymap of the project's own: grass, and trees as Place makes them
    // (PreBakeCollision, as the game's).
    let new_map = |name: &str| {
        let mut root = Meta::create("CMapData").unwrap();
        root.set_hash("name", joaat(name));
        root
    };
    let mut own = new_map("rf_vegtest");
    let points_own = grass_points(&ground, Vec2::new(-330.0, STREET_Y), GRASS_RADIUS, &mut rng);
    add_grass(&mut own, &grass_template, &points_own, &mut rng, &bounds);
    posts.push((points_own[0].0, [0, 220, 255], "cyan, grass in rf_vegtest"));
    for x in [-285.0, -277.0] {
        let p = tree_at(&ground, Vec2::new(x, STREET_Y), &mut rng);
        batches::add(&mut own, tree, lod_dist, &p, &bounds).unwrap();
        posts.push((p.position, [255, 0, 255], "magenta, a tree in rf_vegtest"));
    }
    // And in another, the same trees without PreBakeCollision.
    let mut nobake = new_map("rf_vegtest_nobake");
    for x in [-265.0, -257.0] {
        let p = tree_at(&ground, Vec2::new(x, STREET_Y), &mut rng);
        batches::add(&mut nobake, tree, lod_dist, &p, &bounds).unwrap();
        posts.push((p.position, [255, 0, 0], "red, a tree in rf_vegtest_nobake"));
    }
    for b in batch_list_mut(&mut nobake, false).unwrap().iter_mut().flatten() {
        b.set_bool("PreBakeCollision", false);
    }
    // A bush and a scree rock, which the game doesn't prebake (#42): placed
    // with no collision baked, to see whether they get any of their own.
    for (name, x, y, colour, what) in [
        ("rdr_bush_ficus_aa_sim", -316.0, 786.5, [160, 0, 255], "purple, a bush (no collision baked)"),
        ("hea_rock_scree_01", -316.0, 793.5, [150, 90, 30], "brown, a scree rock (no collision baked)"),
    ] {
        let a = joaat(name);
        let p = tree_at(&ground, Vec2::new(x, y), &mut rng);
        batches::add(&mut own, a, g.data.archetypes[&a].lod_dist, &p, &bounds).unwrap();
        posts.push((p.position, colour, what));
    }

    let street = on_ground(&ground, Vec2::new(-352.0, STREET_Y - 2.0)).0;
    spots.push(Spot {
        name: "street",
        at: street + Vec3::Z,
        heading: -90.0,
        hold: false,
        check: format!(
            "walk east along the street. Green post: {} {GRASS} added to the game's {}. Cyan: {} in a new ymap \
             (rf_vegtest). Orange: two {TREE} added to the game's {} batch. Magenta: two in rf_vegtest. Red: two in \
             rf_vegtest_nobake. Every oak's collision is baked now (#42): do they all block you (walk, ride, shoot)? \
             Purple: a bush, brown: a scree rock, placed with no collision baked: do they have any of their own?",
            points.len(),
            maps[grass_map].name,
            points_own.len(),
            maps[tree_map].name
        ),
    });
    let far = on_ground(&ground, Vec2::new(-300.0, 570.0)).0;
    spots.push(Spot {
        name: "far",
        at: far + Vec3::new(0.0, 0.0, 45.0),
        heading: 0.0,
        hold: true,
        check: "held in the air 220 m south of the street, looking north: do the new trees (orange, magenta, red \
                posts) show from here? /veg street to come down."
            .into(),
    });

    // The collision (#42): the felled trees cut out of the game's, the placed
    // ones baked, as the export makes them.
    let mut edits = Vec::new();
    for (m, before) in maps.iter().zip(&originals) {
        let (deleted, added) = rf_editor::prebake::diff(before, &rf_editor::prebake::instances(m.root()));
        edits.push(rf_editor::prebake::MapEdits { map: m.name.clone(), deleted, added });
    }
    for (name, root) in [("rf_vegtest", &own), ("rf_vegtest_nobake", &nobake)] {
        let added = rf_editor::prebake::instances(root);
        edits.push(rf_editor::prebake::MapEdits { map: name.into(), deleted: Vec::new(), added });
    }
    let collision = rf_editor::prebake::collision(&g.fs, &g.strings, &g.data, &edits).unwrap();
    for (name, bytes) in &collision.files {
        std::fs::write(stream.join(name), bytes).unwrap();
    }
    println!(
        "collision: {:?}, {} polygons cut, {} baked, {} left",
        collision.files.iter().map(|f| &f.0).collect::<Vec<_>>(),
        collision.cut,
        collision.baked,
        collision.left
    );

    let mut written = Vec::new();
    for (m, t) in maps.into_iter().zip(touched) {
        if t {
            written.push(m.name.clone());
            save_map(g, m.meta, &m.name, &stream);
        }
    }
    save_map(g, Meta::new(Some(own)), "rf_vegtest", &stream);
    save_map(g, Meta::new(Some(nobake)), "rf_vegtest_nobake", &stream);
    write_resource(
        out,
        "veg",
        "RedForge issue #41: the game's grass and tree batches edited, and new ones in ymaps of their own",
        &spots,
        &posts,
    );

    // What the files hold, read back.
    println!("erased {erased} grass instances; felled {}:", felled.len());
    for (m, a, p) in &felled {
        println!("  {a} at {:.1} {:.1} {:.1} ({m})", p.x, p.y, p.z);
    }
    for e in std::fs::read_dir(&stream).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|x| x != "ymap") {
            continue;
        }
        let meta = Meta::read(&std::fs::read(&path).unwrap()).unwrap();
        let root = meta.root.as_ref().unwrap();
        let list = instances(root);
        let left_erased =
            list.iter().filter(|p| p.grass && (p.at.truncate() - ERASE_AT).length() < ERASE_RADIUS).count();
        let left_felled = list
            .iter()
            .filter(|p| !p.grass && is_big_tree(g, p.archetype) && (p.at.truncate() - FELL_AT).length() < FELL_RADIUS)
            .count();
        let on_street: Vec<String> = list
            .iter()
            .filter(|p| (p.at.y - STREET_Y).abs() < GRASS_RADIUS + 0.5 && p.at.x > -350.0 && p.at.x < -250.0)
            .fold(HashMap::<u32, usize>::new(), |mut m, p| {
                *m.entry(p.archetype).or_default() += 1;
                m
            })
            .into_iter()
            .map(|(a, n)| format!("{} {n}", g.strings.name(a)))
            .collect();
        let unknown = [false, true]
            .iter()
            .flat_map(|&grass| batch_list(root, grass).into_iter().flatten().flatten())
            .filter(|b| !g.data.archetypes.contains_key(&b.hash(ARCHETYPE_NAME)))
            .count();
        assert_eq!(unknown, 0, "batches whose archetype isn't known: their grid wasn't rebuilt");
        let prebake: Vec<bool> =
            batch_list(root, false).into_iter().flatten().flatten().map(|b| b.bool("PreBakeCollision")).collect();
        println!(
            "{}: {} instances, flags {} content {}; left in the erased disc {left_erased}, felled {left_felled}; on \
             the street {on_street:?}; prop batches' PreBakeCollision {}",
            path.file_name().unwrap().to_string_lossy(),
            list.len(),
            root.u32("flags"),
            root.u32("contentFlags"),
            if prebake.iter().all(|b| *b) {
                "all"
            } else if prebake.iter().any(|b| *b) {
                "some"
            } else {
                "none"
            }
        );
    }
    println!("written: {written:?}, rf_vegtest, rf_vegtest_nobake");
}

/// A spot in a zone's building: its name, the item it's in, what to check.
type ZoneSpot = (&'static str, usize, &'static str);

#[derive(Clone, Copy)]
enum ZoneEdit {
    SwitchOff,
    DeleteInterior,
}

/// Issue #29.
fn amv(g: &Game, out: &Path) {
    let stream = out.join("stream");
    std::fs::create_dir_all(&stream).unwrap();
    let schema = &rf_formats::formats::pso::pso_schema().schema;
    let mut spots = Vec::new();
    // (zone, edit, spots: name, item, what to check)
    let zones: [(u32, ZoneEdit, &[ZoneSpot]); 3] = [
        (
            13,
            ZoneEdit::SwitchOff,
            &[(
                "saloon",
                19,
                "Valentine saloon: every volume of its zone (13) switched off. Brighter, flatter inside than the store next door (/amv store)?",
            )],
        ),
        (
            12,
            ZoneEdit::DeleteInterior,
            &[(
                "bank",
                11,
                "Valentine bank: the interior volumes of its zone (12) deleted. Brighter, flatter inside than the hotel (/amv hotel)?",
            )],
        ),
        (
            94,
            ZoneEdit::SwitchOff,
            &[
                (
                    "tumbleweed",
                    15,
                    "Tumbleweed saloon: zone 94 as update_4 numbers it, switched off. Brighter, flatter inside? Then RedM uses update_4's zones.",
                ),
                ("tumbleweedstore", 6, "Tumbleweed general store, same zone 94: brighter too?"),
            ],
        ),
    ];
    for (zone, edit, zone_spots) in zones {
        let name = format!("amv_zone_{zone}");
        let f = g.data.stream_entry("ymt", joaat(&name)).unwrap();
        assert!(g.fs.path(f).contains("update_4"), "{} isn't update_4's", g.fs.path(f));
        let file = PsoFile::read(&g.fs.extract(f).unwrap(), &g.strings).unwrap();
        let (root, file_schema) = file.root().unwrap().unwrap();
        // Bound to the built-in schema, as the XML route does.
        let xml = root.to_xml(&g.strings, Some(&file_schema));
        let mut root = DataBag::from_xml(&xml, Some(schema), &g.strings).unwrap().unwrap();
        let items = root.bags_mut("amvList").unwrap();
        // The spots, from the items as they are.
        for (spot, item, check) in zone_spots {
            let it = items[*item].as_ref().unwrap();
            let (p, s) = (Vec3::from(it.vec3("position")), Vec3::from(it.vec3("scale")));
            spots.push(Spot {
                name: spot,
                at: p - Vec3::new(0.0, 0.0, s.z - 1.2),
                heading: 0.0,
                hold: false,
                check: check.to_string(),
            });
        }
        let before = items.len();
        match edit {
            ZoneEdit::SwitchOff => items.iter_mut().flatten().for_each(|i| i.set_bool("enabled", false)),
            ZoneEdit::DeleteInterior => items.retain(|i| !i.as_ref().is_some_and(|i| i.bool("interior"))),
        }
        let after = items.len();
        std::fs::write(stream.join(format!("{name}.ymt")), PsoFile::from_root(&root).unwrap().write()).unwrap();
        let ytd = g.data.stream_entry("ytd", joaat(&name)).unwrap();
        std::fs::write(stream.join(format!("{name}.ytd")), g.fs.extract_loose(ytd).unwrap()).unwrap();
        // Read back.
        let back = PsoFile::read(&std::fs::read(stream.join(format!("{name}.ymt"))).unwrap(), &g.strings).unwrap();
        let (back, _) = back.root().unwrap().unwrap();
        let list = back.bags("amvList").unwrap();
        let enabled = list.iter().flatten().filter(|i| i.bool("enabled")).count();
        println!(
            "{name} ({}): {before} items, now {after} ({} read back, {enabled} enabled)",
            g.fs.path(f),
            list.len()
        );
    }
    // The controls: zones left as they are.
    for (spot, zone, item, check) in [
        ("store", 11, 10, "Valentine general store, its zone (11) untouched: how a room with its volumes looks."),
        ("hotel", 10, 20, "Valentine hotel, its zone (10) untouched."),
    ] {
        let f = g.data.stream_entry("ymt", joaat(&format!("amv_zone_{zone}"))).unwrap();
        let (root, _) = PsoFile::read(&g.fs.extract(f).unwrap(), &g.strings).unwrap().root().unwrap().unwrap();
        let it = root.bags("amvList").unwrap()[item].as_ref().unwrap().clone();
        let (p, s) = (Vec3::from(it.vec3("position")), Vec3::from(it.vec3("scale")));
        spots.push(Spot {
            name: spot,
            at: p - Vec3::new(0.0, 0.0, s.z - 1.2),
            heading: 0.0,
            hold: false,
            check: check.into(),
        });
    }
    write_resource(out, "amv", "RedForge issue #29: three of the game's ambient mask volume zones edited", &spots, &[]);
    for s in &spots {
        println!("/amv {}: {:.1} {:.1} {:.1}", s.name, s.at.x, s.at.y, s.at.z);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let g = game();
    match (args.first().map(String::as_str), args.get(1)) {
        (Some("survey"), _) => survey(&g),
        (Some("veg"), Some(dir)) => veg(&g, Path::new(dir)),
        (Some("amv"), Some(dir)) => amv(&g, Path::new(dir)),
        (Some("cut"), _) => cut_check(&g),
        (Some("rate"), _) => match_rate(&g),
        (Some("batches"), _) => batch_fields(&g),
        (Some("holders"), _) => {
            holders(&g, ERASE_AT, ERASE_RADIUS);
            holders(&g, FELL_AT, FELL_RADIUS);
        }
        _ => eprintln!("redm_tests survey | veg <resource folder> | amv <resource folder>"),
    }
}

/// Every ymap of the game with batch instances near a point: what holds the
/// grass and trees there.
fn holders(g: &Game, p: Vec2, radius: f32) {
    let mut found = Vec::new();
    for (hash, file) in g.data.stream_entries("ymap") {
        let Some(c) = g.data.map_data_cache.get(&hash) else { continue };
        if c.content_flags & 1024 == 0 {
            continue;
        }
        let (lo, hi) =
            (Vec2::new(c.streaming_min[0], c.streaming_min[1]), Vec2::new(c.streaming_max[0], c.streaming_max[1]));
        if p.x < lo.x || p.x > hi.x || p.y < lo.y || p.y > hi.y {
            continue;
        }
        let Ok(data) = g.fs.extract_loose(file) else { continue };
        let Ok(meta) = Meta::read(&data) else { continue };
        let Some(root) = meta.root.as_ref() else { continue };
        let near: Vec<Placed> =
            instances(root).into_iter().filter(|i| (i.at.truncate() - p).length() < radius).collect();
        if near.is_empty() {
            continue;
        }
        let mut kinds: HashMap<u32, usize> = HashMap::new();
        for i in &near {
            *kinds.entry(i.archetype).or_default() += 1;
        }
        let mut kinds: Vec<String> = kinds.into_iter().map(|(a, n)| format!("{} {n}", g.strings.name(a))).collect();
        kinds.sort();
        found.push(format!(
            "  {} (parent {}, flags {}): {} within {radius} m: {}",
            g.fs.path(file),
            g.strings.name(c.parent_name_hash),
            c.content_flags,
            near.len(),
            kinds.join(", ")
        ));
    }
    found.sort();
    println!("{} ymaps with instances within {radius} m of {p}:\n{}", found.len(), found.join("\n"));
}

/// Issue #42: the felled trees' pieces cut out of the cell's prebaked
/// collision, counted.
fn cut_check(g: &Game) {
    use rf_editor::navgen::collision::model_bounds;
    use rf_editor::prebake;
    use rf_formats::formats::ybn;
    let maps = cell_maps(g, VALENTINE);
    let mut cache = HashMap::new();
    let mut all = Vec::new();
    for m in &maps {
        for (b, batch) in batch_list(m.root(), false).into_iter().flatten().enumerate() {
            let Some(batch) = batch else { continue };
            for item in instance_list(batch).into_iter().flatten().flatten() {
                let t = glam::Mat4::from_cols_array(&instance_transform(batch, false, item));
                let at = t.w_axis.truncate();
                let a = batch.hash(ARCHETYPE_NAME);
                if is_big_tree(g, a) && (at.truncate() - FELL_AT).length() < FELL_RADIUS {
                    let bounds = model_bounds(&g.fs, &g.strings, &g.data, a, &mut cache).unwrap();
                    let p = prebake::pieces(&bounds, t);
                    println!("{} at {at:.1} (batch {b}): {} pieces", g.strings.name(a), p.len());
                    all.extend(p);
                }
            }
        }
    }
    // The pieces found nowhere, and the nearest static polygon of their kind.
    let mut statics = Vec::new();
    for (_, file) in g.data.stream_entries("ybn") {
        let name = g.fs.path(file).rsplit('/').next().unwrap().to_owned();
        if name.contains("l_09__static_instance") {
            let b = ybn::read(&g.fs.extract_loose(file).unwrap()).unwrap();
            statics.extend(prebake::pieces(&b, glam::Mat4::IDENTITY));
        }
    }
    for p in all.iter().filter(|p| !statics.iter().any(|s| s.shape.is(&p.shape))) {
        let near = statics
            .iter()
            .filter(|s| std::mem::discriminant(&s.shape) == std::mem::discriminant(&p.shape))
            .map(|s| {
                (s, s.shape.points().iter().zip(p.shape.points()).map(|(a, b)| a.distance(*b)).fold(0f32, f32::max))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        println!(
            "  unmatched {:?} flags {:#x} r {:.3}; nearest off by {:.3} m, r {:.3}, {:?}",
            p.shape.points(),
            p.flags.type_flags,
            p.shape.radius(),
            near.map_or(-1.0, |n| n.1),
            near.map_or(-1.0, |n| n.0.shape.radius()),
            near.map(|n| n.0.shape.points().to_vec())
        );
    }
    let mut cut = 0;
    for (_, file) in g.data.stream_entries("ybn") {
        let name = g.fs.path(file).rsplit('/').next().unwrap().to_owned();
        if !name.contains("l_09__static_instance") {
            continue;
        }
        let mut b = ybn::read(&g.fs.extract_loose(file).unwrap()).unwrap();
        let n = prebake::cut(&mut b, &all);
        if n > 0 {
            let back = ybn::read(&ybn::write(&b).unwrap()).unwrap();
            let left = prebake::pieces(&back, glam::Mat4::IDENTITY).len();
            println!("{name}: {n} polygons cut, {left} left, written and read back");
            cut += n;
        }
    }
    println!("{} pieces, {cut} cut", all.len());
}

/// Issue #42: how many of each prop archetype's pieces the cell's prebaked
/// collision has, for every prop instance in the cell.
fn match_rate(g: &Game) {
    use rf_editor::navgen::collision::model_bounds;
    use rf_editor::prebake::{self, Piece};
    use rf_formats::formats::ybn;
    let cell = |p: Vec3| (p / 2.0).floor().as_ivec3().to_array();
    let mut statics: HashMap<[i32; 3], Vec<Piece>> = HashMap::new();
    let (mut lo, mut hi) = (Vec2::MAX, Vec2::MIN);
    for (_, file) in g.data.stream_entries("ybn") {
        let name = g.fs.path(file).rsplit('/').next().unwrap().to_owned();
        if name.contains("l_09__static_instance") {
            let b = ybn::read(&g.fs.extract_loose(file).unwrap()).unwrap();
            (lo, hi) = (lo.min(Vec2::new(b.box_min[0], b.box_min[1])), hi.max(Vec2::new(b.box_max[0], b.box_max[1])));
            for p in prebake::pieces(&b, glam::Mat4::IDENTITY) {
                statics.entry(cell(p.shape.points()[0])).or_default().push(p);
            }
        }
    }
    let mut cache = HashMap::new();
    let mut rates: HashMap<u32, (usize, usize, usize, usize)> = HashMap::new();
    let mut by_batch: std::collections::BTreeMap<String, (usize, usize, usize)> = Default::default();
    for m in cell_maps(g, VALENTINE).iter().filter(|m| m.name.contains("__trees_")) {
        for batch in batch_list(m.root(), false).into_iter().flatten().flatten() {
            let a = batch.hash(ARCHETYPE_NAME);
            let Some(bounds) = model_bounds(&g.fs, &g.strings, &g.data, a, &mut cache) else {
                rates.entry(a).or_default().3 += 1;
                continue;
            };
            for item in instance_list(batch).into_iter().flatten().flatten() {
                let t = glam::Mat4::from_cols_array(&instance_transform(batch, false, item));
                let at = t.w_axis.truncate();
                // Only the cell's own (its collision files cover it).
                if at.x < lo.x + 5.0 || at.y < lo.y + 5.0 || at.x > hi.x - 5.0 || at.y > hi.y - 5.0 {
                    continue;
                }
                let r = rates.entry(a).or_default();
                r.2 += 1;
                let (mut n, mut f) = (0, 0);
                for p in prebake::pieces(&bounds, t) {
                    n += 1;
                    let found =
                        statics.get(&cell(p.shape.points()[0])).is_some_and(|l| l.iter().any(|s| s.shape.is(&p.shape)));
                    f += found as usize;
                }
                r.0 += n;
                r.1 += f;
                if std::env::var("RATE_OF").is_ok_and(|w| w == g.strings.name(a)) {
                    println!(
                        "  instance at {at:.1} scale {:.2}/{:.2}: {f} of {n}",
                        t.x_axis.length(),
                        t.z_axis.length()
                    );
                }
                if std::env::var("RATE_BY_BATCH").is_ok() {
                    let key = format!("{} flags {:#x} in {}", g.strings.name(a), batch.u32("flags"), m.name);
                    let e = by_batch.entry(key).or_insert((0usize, 0usize, 0usize));
                    e.0 += 1;
                    e.1 += (f == n) as usize;
                    e.2 += (f == 0) as usize;
                }
            }
        }
    }
    let mut rates: Vec<_> = rates.into_iter().collect();
    rates.sort_by_key(|(_, r)| std::cmp::Reverse(r.0));
    let (mut all, mut found) = (0, 0);
    for (a, (n, f, inst, none)) in &rates {
        all += n;
        found += f;
        if *n > 0 || *none > 0 {
            println!(
                "{}: {inst} instances, {f} of {n} pieces found, {none} batches without collision",
                g.strings.name(*a)
            );
        }
    }
    println!("{} archetypes: {found} of {all} pieces found", rates.len());
    for (k, (n, full, none)) in &by_batch {
        println!("batch {k}: {n} instances, {full} prebaked, {none} not");
    }
}

/// The prop batches' fields by archetype, for telling the prebaked ones.
fn batch_fields(g: &Game) {
    let mut seen: std::collections::BTreeMap<String, String> = Default::default();
    for m in cell_maps(g, VALENTINE).iter().filter(|m| m.name.contains("__trees_")) {
        for batch in batch_list(m.root(), false).into_iter().flatten().flatten() {
            let name = g.strings.name(batch.hash(ARCHETYPE_NAME));
            let arch = g.data.archetypes.get(&batch.hash(ARCHETYPE_NAME));
            let line = format!(
                "prebake {} promotion {} flags {:#x} lodDist {} | archetype flags {:#x}",
                batch.bool("PreBakeCollision"),
                batch.bool("EnableEntityPromotion"),
                batch.u32("flags"),
                batch.f32("lodDist"),
                arch.map_or(0, |a| a.flags)
            );
            seen.entry(name).or_insert(line);
        }
    }
    for (n, l) in seen {
        println!("{n}: {l}");
    }
}
