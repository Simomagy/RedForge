//! The grass brush: erasing and painting the instances of grass batches
//! (`GrassInstanceList`) in a circle on the ground.
//!
//! - **Erasing** takes the grass under the brush out of every batch of the
//!   ymaps around (the game's `<cell>__grass_<n>` ones join the project): all
//!   of it at full strength, some at less, less towards the edge.
//! - **Painting** fills the circle up to a density with the types chosen, in
//!   the target ymap's batch of each type (made like one of the game's if
//!   there's none): on the ground the static collision has there, leaning
//!   with it, at a random scale in the batch's range and a random turn. Only
//!   on the ground's own materials unless told otherwise: not on boardwalks,
//!   floors or roofs.
//!
//! A stroke's dabs are one undo step ([`Editor::end_stroke`]). Painted and
//! erased grass shows in RedM (tested, #41).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use glam::{Vec2, Vec3};
use rf_formats::formats::databag::DataBag;
use rf_formats::rpf8::Rpf8FileSystem;
use rf_game::GameData;
use rf_game::materials::Materials;
use rf_world::batch::{batch_list, instance_list, instance_transform};

use crate::batches::{self, GrassPoint};
use crate::navgen::collision::{self, Triangle};
use crate::{DocKey, Editor, Root};

/// What the brush does, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct GrassBrush {
    /// Metres.
    pub radius: f32,
    /// 0 to 1: how much of the grass under it a dab takes away, or how near
    /// the density it fills.
    pub strength: f32,
    /// 0 to 1: the part of the radius, from the edge, that fades out.
    pub falloff: f32,
    /// Instances a square metre, painting.
    pub density: f32,
    /// What's painted: one of them at random for each instance.
    pub types: Vec<u32>,
    /// Only on ground of the terrain's materials (grass, dirt, mud...).
    pub terrain_only: bool,
}

impl Default for GrassBrush {
    fn default() -> Self {
        Self { radius: 4.0, strength: 0.7, falloff: 0.4, density: 3.0, types: Vec::new(), terrain_only: true }
    }
}

impl GrassBrush {
    /// How strongly a dab works at a distance from its centre: 1 inside,
    /// fading to 0 at the edge over the falloff.
    pub fn weight(&self, distance: f32) -> f32 {
        let r = self.radius.max(0.01);
        let inner = r * (1.0 - self.falloff.clamp(0.0, 1.0));
        if distance >= r {
            0.0
        } else if distance <= inner {
            1.0
        } else {
            1.0 - (distance - inner) / (r - inner).max(1e-4)
        }
    }
}

/// The materials grass grows on: the terrain's.
fn is_ground(material: &str) -> bool {
    const GROUND: [&str; 14] = [
        "GRASS", "DIRT", "MUD", "SAND", "GRAVEL", "SOIL", "CLAY", "SNOW", "LEAVES", "MOSS", "MARSH", "PEAT", "FOREST",
        "TWIGS",
    ];
    let m = material.to_uppercase();
    GROUND.iter().any(|g| m.contains(g))
}

/// A square of the world's static collision: its upward faces, by cell.
pub(crate) struct GroundTile {
    triangles: Vec<Triangle>,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

/// The collision is read in squares this wide.
const TILE: f32 = 64.0;
/// And looked up in cells this wide.
const CELL: f32 = 2.0;

fn cell_of(p: Vec2) -> (i32, i32) {
    ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)
}

impl GroundTile {
    fn load(editor: &Editor, tile: (i32, i32)) -> Self {
        let lo = Vec2::new(tile.0 as f32, tile.1 as f32) * TILE;
        let area = (lo.extend(-2000.0), (lo + Vec2::splat(TILE)).extend(4000.0));
        let mut triangles = Vec::new();
        for p in collision::files_in(&editor.data, area, &[]) {
            // The trees' collision isn't the ground.
            if editor.fs.name(p.file).to_lowercase().contains("static_instance") {
                continue;
            }
            collision::read_triangles(&editor.fs, p, area, &mut triangles);
        }
        triangles.retain(|t| t.normal().z > 0.3);
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (k, t) in triangles.iter().enumerate() {
            let lo = t.v.iter().fold(Vec2::MAX, |a, v| a.min(v.truncate()));
            let hi = t.v.iter().fold(Vec2::MIN, |a, v| a.max(v.truncate()));
            let (a, b) = (cell_of(lo), cell_of(hi));
            for x in a.0..=b.0 {
                for y in a.1..=b.1 {
                    cells.entry((x, y)).or_default().push(k as u32);
                }
            }
        }
        GroundTile { triangles, cells }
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

/// A small random sequence (xorshift), in 0..1.
pub(crate) struct Random(u64);

impl Random {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    pub(crate) fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// The ground at a point: its height, its normal, and whether it's of the
/// terrain's materials.
#[derive(Clone, Copy, Debug)]
pub struct Ground {
    pub position: Vec3,
    pub normal: Vec3,
    pub terrain: bool,
}

/// The game's terrain, from its static collision.
pub struct Terrain {
    fs: Arc<Rpf8FileSystem>,
    data: Arc<GameData>,
    materials: OnceLock<Materials>,
    cache: Mutex<collision::Cache>,
}

impl Terrain {
    /// Its triangles in a box (those of its materials): what hides the sky from
    /// a cave.
    pub fn triangles(&self, min: Vec3, max: Vec3) -> Vec<[Vec3; 3]> {
        let area = (min, max);
        let mut triangles = Vec::new();
        let materials = self.materials.get_or_init(|| Materials::load(&self.fs));
        let mut cache = self.cache.lock().unwrap();
        for p in collision::files_in(&self.data, area, &[]) {
            if !self.fs.name(p.file).to_lowercase().contains("static_instance") {
                cache.file(&self.fs, p, area, &mut triangles);
            }
        }
        let mut ground: HashMap<u16, bool> = HashMap::new();
        triangles.retain(|t| {
            let id = t.material.data1.hash();
            let inside = t.v.iter().fold(Vec3::MAX, |a, v| a.min(*v)).cmple(max).all()
                && t.v.iter().fold(Vec3::MIN, |a, v| a.max(*v)).cmpge(min).all();
            inside && *ground.entry(id).or_insert_with(|| is_ground(&materials.name(id)))
        });
        triangles.into_iter().map(|t| t.v).collect()
    }
}

impl Editor {
    /// The terrain, to be looked up elsewhere: on another thread too.
    pub fn terrain(&self) -> Terrain {
        Terrain { fs: self.fs.clone(), data: self.data.clone(), materials: OnceLock::new(), cache: Default::default() }
    }

    /// The ground at `p` (x, y): the upward face of the static collision
    /// nearest to `near` in height (so under a roof the ground, not the roof).
    pub fn ground_at(&mut self, p: Vec2, near: f32) -> Option<Ground> {
        let tile = ((p.x / TILE).floor() as i32, (p.y / TILE).floor() as i32);
        if !self.ground.contains_key(&tile) {
            let t = Arc::new(GroundTile::load(self, tile));
            self.ground.insert(tile, t);
        }
        let t = self.ground[&tile].clone();
        let mut best: Option<(f32, &Triangle)> = None;
        for &k in t.cells.get(&cell_of(p))? {
            let tri = &t.triangles[k as usize];
            if let Some(z) = height_at(tri, p)
                && best.is_none_or(|(b, _)| (z - near).abs() < (b - near).abs())
            {
                best = Some((z, tri));
            }
        }
        let (z, tri) = best?;
        let materials = self.materials.get_or_init(|| rf_game::materials::Materials::load(&self.fs));
        let terrain = is_ground(&materials.name(tri.material.data1.hash()));
        Some(Ground { position: p.extend(z), normal: tri.normal(), terrain })
    }

    /// The grass batches' archetypes: what the grass brush can paint (the
    /// archetypes of type `MAP_ENTITY_TYPE_GRASS_BATCH`), by name.
    pub fn grass_archetypes(&self) -> &[(u32, String)] {
        &self.batch_archetypes()[0]
    }

    /// The prop batches' archetypes: the trees, bushes and rocks the brush
    /// can paint (`MAP_ENTITY_TYPE_PROP_BATCH`), by name.
    pub fn prop_archetypes(&self) -> &[(u32, String)] {
        &self.batch_archetypes()[1]
    }

    /// The archetypes of grass batches and of prop batches, read once from
    /// the game's `rdr_*` ytyps (where they all are; the rest aren't read).
    fn batch_archetypes(&self) -> &[Vec<(u32, String)>; 2] {
        self.batch_types.get_or_init(|| {
            let schema = rf_formats::formats::meta::rsc_schema();
            let mut ytyps: Vec<rf_formats::rpf8::FileRef> = self.data.archetypes.values().map(|a| a.ytyp).collect();
            ytyps.sort_unstable_by_key(|f| (f.archive, f.entry));
            ytyps.dedup();
            let mut out: [Vec<(u32, String)>; 2] = Default::default();
            for f in ytyps {
                if !self.fs.name(f).to_lowercase().starts_with("rdr_") {
                    continue;
                }
                let Some(doc) = rf_game::load_doc(&self.fs, &self.hashes, f) else { continue };
                for a in doc.bag.bags(0x018A_3B1B).into_iter().flatten().flatten() {
                    let k = match a.enum_string(0x07D1_64A8u32, Some(schema), &self.hashes).as_deref() {
                        Some("MAP_ENTITY_TYPE_GRASS_BATCH") => 0,
                        Some("MAP_ENTITY_TYPE_PROP_BATCH") => 1,
                        _ => continue,
                    };
                    let h = a.hash("name");
                    out[k].push((h, self.hashes.name(h)));
                }
            }
            for list in &mut out {
                list.sort_by(|a, b| a.1.cmp(&b.1));
                list.dedup_by_key(|a| a.0);
            }
            out
        })
    }

    /// The grass batches around a point, by ymap: the world's in range, each
    /// ymap with its batches' places in its grass list.
    fn grass_near(&self, centre: Vec2, radius: f32) -> Vec<u32> {
        let mut maps: Vec<u32> = self
            .world
            .visible_batches()
            .iter()
            .filter(|v| v.batch.grass)
            .filter(|v| {
                let (lo, hi) = (v.batch.bounds.min, v.batch.bounds.max);
                centre.x + radius >= lo[0]
                    && centre.x - radius <= hi[0]
                    && centre.y + radius >= lo[1]
                    && centre.y - radius <= hi[1]
            })
            .map(|v| v.key.0)
            .collect();
        maps.sort_unstable();
        maps.dedup();
        maps
    }

    /// Puts a ymap's data in place as part of the stroke going on: its data
    /// before the stroke is kept for the step it makes.
    pub(crate) fn stroke_apply(&mut self, name: u32, root: DataBag) {
        let key = DocKey::Map(name);
        let before = self.doc_root(key);
        self.stroke.entry(key).or_insert(before);
        self.apply(key, Some(Root::Bag(Arc::new(root))));
        self.adopt(key);
    }

    /// Ends the stroke going on: its dabs become one step. Nothing without
    /// one.
    pub fn end_stroke(&mut self, label: &str) {
        let docs: Vec<_> = std::mem::take(&mut self.stroke)
            .into_iter()
            .map(|(key, before)| {
                let after = self.doc_root(key);
                (key, before, after)
            })
            .collect();
        if docs.is_empty() {
            return;
        }
        let selection = self.selection.clone();
        self.push(crate::Step { label: label.to_owned(), docs, selection: [selection.clone(), selection] });
    }

    /// Whether a stroke is going on.
    pub fn in_stroke(&self) -> bool {
        !self.stroke.is_empty()
    }

    /// Erases grass in the brush's circle around `centre`: a dab of a stroke.
    /// How many instances went.
    pub fn erase_grass(&mut self, centre: Vec3, brush: &GrassBrush, seed: u64) -> Result<usize, String> {
        let c = centre.truncate();
        let mut rng = Random::new(seed);
        let mut total = 0;
        for name in self.grass_near(c, brush.radius) {
            self.open(name)?;
            let root = self.maps[&name].root.clone();
            let mut ids = Vec::new();
            for (b, batch) in batch_list(&root, true).into_iter().flatten().enumerate() {
                let Some(batch) = batch else { continue };
                for (i, item) in instance_list(batch).into_iter().flatten().enumerate() {
                    let Some(item) = item else { continue };
                    let m = instance_transform(batch, true, item);
                    let d = Vec2::new(m[12], m[13]).distance(c);
                    let w = brush.weight(d) * brush.strength.clamp(0.0, 1.0);
                    if w > 0.0 && rng.next() < w {
                        ids.push((true, b as u32, i as u32));
                    }
                }
            }
            if ids.is_empty() {
                continue;
            }
            total += ids.len();
            let mut root = (*root).clone();
            let bounds = self.batch_bounds();
            batches::remove(&mut root, &ids, &bounds);
            drop(bounds);
            self.stroke_apply(name, root);
        }
        Ok(total)
    }

    /// A batch of the game's of a grass archetype, to make one like it: from
    /// the ymaps in range.
    fn grass_template(&self, archetype: u32) -> Option<DataBag> {
        for v in self.world.visible_batches().iter().filter(|v| v.batch.grass && v.batch.archetype == archetype) {
            let root = match self.maps.get(&v.key.0) {
                Some(m) => m.root.clone(),
                None => {
                    let file = self.world.map_file(v.key.0)?;
                    let meta = rf_formats::formats::meta::Meta::read(&self.fs.extract_loose(file).ok()?).ok()?;
                    Arc::new(meta.root?)
                }
            };
            if let Some(b) = batch_list(&root, true)?.iter().flatten().find(|b| b.hash("archetypeName") == archetype) {
                return Some(b.clone());
            }
        }
        None
    }

    /// A batch of a grass archetype made from nothing: the game's usual
    /// fields, for a type none of the ymaps around has.
    fn new_grass_batch(&self, archetype: u32) -> Option<DataBag> {
        // These fields are hashed case-sensitively.
        const SCALE_RANGE: u32 = 0xA066_4EE6;
        const ORIENT_TO_TERRAIN: u32 = 0xC72A_DEFA;
        const INSTANCE_LOD_DIST: u32 = 0xC015_6D12;
        const BATCH_AABB: u32 = 0x6ECE_BA6E;
        const POPULATION_GRID_DATA: u32 = 0xAB13_0376;
        let mut b = rf_formats::formats::meta::Meta::create("rage__fwGrassInstanceListDef")?;
        b.set_hash("archetypeName", archetype);
        // The most usual of the game's grass batches' flags and distances.
        b.set_u32("flags", 356_515_840);
        b.set_f32("lodDist", 150.0);
        b.set_vec3(SCALE_RANGE, [0.5, 1.5, 0.0]);
        b.set_f32(ORIENT_TO_TERRAIN, 1.0);
        b.set_f32(INSTANCE_LOD_DIST, 150.0);
        let schema = rf_formats::formats::meta::rsc_schema();
        let aabb = schema.create(b.class.field(BATCH_AABB)?.type_name)?;
        b.set_bag(BATCH_AABB, Some(aabb));
        let grid = schema.create(b.class.field(POPULATION_GRID_DATA)?.type_name)?;
        b.set_bag(POPULATION_GRID_DATA, Some(grid));
        Some(b)
    }

    /// Paints grass in the brush's circle around `centre`, into the target
    /// ymap: a dab of a stroke. How many instances were added.
    pub fn paint_grass(&mut self, centre: Vec3, brush: &GrassBrush, seed: u64) -> Result<usize, String> {
        if brush.types.is_empty() {
            return Err("choose what grass to paint".into());
        }
        let target = self.target_map()?;
        let c = centre.truncate();
        let mut rng = Random::new(seed);
        // What's there already of those types: the dab fills up to the density.
        let mut there = 0usize;
        let mut maps = self.grass_near(c, brush.radius);
        if !maps.contains(&target) {
            maps.push(target);
        }
        for name in &maps {
            let root = match self.maps.get(name) {
                Some(m) => m.root.clone(),
                None => continue,
            };
            for batch in batch_list(&root, true).into_iter().flatten().flatten() {
                if !brush.types.contains(&batch.hash("archetypeName")) {
                    continue;
                }
                for item in instance_list(batch).into_iter().flatten().flatten() {
                    let m = instance_transform(batch, true, item);
                    there += (Vec2::new(m[12], m[13]).distance(c) < brush.radius) as usize;
                }
            }
        }
        // Where the density puts instances, on the ground the brush paints
        // (a boardwalk across the circle has none): as many as that, less
        // what's there, are added.
        let area = std::f32::consts::PI * brush.radius * brush.radius;
        let tries = ((brush.density.max(0.0) * area).ceil() as usize).min(5000);
        let mut spots = Vec::new();
        for _ in 0..tries {
            let (a, r) = (rng.next() * std::f32::consts::TAU, brush.radius * rng.next().sqrt());
            let p = c + Vec2::from_angle(a) * r;
            if rng.next() > brush.weight(r) {
                continue;
            }
            let Some(g) = self.ground_at(p, centre.z) else { continue };
            if brush.terrain_only && !g.terrain {
                continue;
            }
            spots.push(g);
        }
        let wanted = (spots.len() as f32 - there as f32).max(0.0) * brush.strength.clamp(0.0, 1.0);
        let mut points: HashMap<u32, Vec<GrassPoint>> = HashMap::new();
        let mut made = 0;
        for g in spots.into_iter().take(wanted.round() as usize) {
            let archetype = brush.types[((rng.next() * brush.types.len() as f32) as usize).min(brush.types.len() - 1)];
            points.entry(archetype).or_default().push(GrassPoint {
                position: g.position,
                normal: g.normal,
                scale: rng.next(),
                yaw: rng.next() * std::f32::consts::TAU,
            });
            made += 1;
        }
        if made == 0 {
            return Ok(0);
        }
        self.open(target)?;
        let mut root = (*self.maps[&target].root).clone();
        for (archetype, mut list) in points {
            let template = match batch_list(&root, true)
                .into_iter()
                .flatten()
                .flatten()
                .find(|b| b.hash("archetypeName") == archetype)
            {
                Some(b) => b.clone(),
                None => self
                    .grass_template(archetype)
                    .or_else(|| self.new_grass_batch(archetype))
                    .ok_or("no grass batch class in the schema")?,
            };
            // The random scale, in the batch's range.
            let range = template.vec3(0xA066_4EE6u32); // ScaleRange
            for p in &mut list {
                p.scale = range[0] + (range[1] - range[0]) * p.scale;
            }
            let bounds = self.batch_bounds();
            batches::add_grass(&mut root, archetype, &template, &list, &bounds);
        }
        self.stroke_apply(target, root);
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brush_weights_and_ground() {
        let b = GrassBrush { radius: 10.0, falloff: 0.5, ..Default::default() };
        assert_eq!(b.weight(2.0), 1.0);
        assert_eq!(b.weight(5.0), 1.0);
        assert!((b.weight(7.5) - 0.5).abs() < 1e-5);
        assert_eq!(b.weight(10.0), 0.0);
        assert!(is_ground("GRASS_SHORT") && is_ground("MUD_SOFT") && is_ground("DIRT_TRACK"));
        assert!(!is_ground("WOOD_OLD_CREAKY") && !is_ground("ROOF_TILE") && !is_ground("BRICK"));
    }
}
