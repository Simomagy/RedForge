//! Editing the instances of a ymap's prop and grass batches
//! ([`rf_world::EntityId::instance`]): as the C#'s `EntityBatch`
//! (`SetInstanceTransform`, `DeleteInstances`, `CreateInstances`), with the
//! batch's population grid rebuilt as `RDR2EntityBatch.RebuildPopulationGrid`
//! does before saving. A prop batch's box also grows to its instances (the
//! C# keeps the old one). A new prop batch is as the game's of its archetype
//! ([`game_batch`]), and its `lodDist` follows its box.

use std::collections::HashMap;
use std::sync::OnceLock;

use glam::{Mat4, Quat, Vec3};
use rf_formats::formats::databag::{DataBag, Value};
use rf_formats::formats::meta::Meta;
use rf_game::Archetype;
use rf_world::batch::{
    batch_bounds, batch_list, batch_list_mut, instance_list, instance_list_mut, instance_transform,
    set_instance_transform,
};

use crate::placement::Placement;

const BATCH_AABB: u32 = 0x6ECE_BA6E;
const MIN: u32 = 0xFE30_E6F3;
const MAX: u32 = 0x6060_68C4;
const POPULATION_GRID_DATA: u32 = 0xAB13_0376;
const BITSET: u32 = 0x9928_256B;
const CELL_SIZE: u32 = 0x0C70_D409;
const GRID_SIZE_X: u32 = 0x6BC7_D2C4;
const GRID_SIZE_Y: u32 = 0x1E6D_3810;
const ROW_SPAN: u32 = 0xE88B_A592;
const NORMAL_X: u32 = 0xBB0B_13F0;
const NORMAL_Y: u32 = 0x1051_BE7C;
const INSTANCED_DATA: &str = "instancedData";
const PROP_INSTANCE_LIST: &str = "PropInstanceList";
const INSTANCE_LIST: &str = "InstanceList";

/// An instance: (grass, the batch's place in its list, the instance's in the batch).
pub type InstanceRef = (bool, u32, u32);

pub fn batch(root: &DataBag, grass: bool, batch: u32) -> Option<&DataBag> {
    batch_list(root, grass)?.get(batch as usize)?.as_ref()
}

/// An instance's `InstanceList` item, and its batch.
pub fn instance(root: &DataBag, (grass, b, i): InstanceRef) -> Option<(&DataBag, &DataBag)> {
    let batch = batch(root, grass, b)?;
    Some((batch, instance_list(batch)?.get(i as usize)?.as_ref()?))
}

/// Where an instance is: a prop's transform as it is; grass's position, turn
/// about Z and scale.
pub fn placement(root: &DataBag, r: InstanceRef) -> Option<Placement> {
    let (batch, item) = instance(root, r)?;
    let m = Mat4::from_cols_array(&instance_transform(batch, r.0, item));
    if r.0 {
        let yaw = m.x_axis.y.atan2(m.x_axis.x);
        return Some(Placement {
            position: m.w_axis.truncate(),
            orientation: Quat::from_rotation_z(yaw),
            scale: Vec3::splat(m.z_axis.z),
        });
    }
    let (scale, orientation, position) = m.to_scale_rotation_translation();
    Some(Placement { position, orientation, scale })
}

/// The archetype's box and bounding sphere's radius, for fitting a batch.
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
    pub radius: f32,
}

impl Bounds {
    pub fn of(a: &Archetype) -> Self {
        Bounds { min: a.bb_min.into(), max: a.bb_max.into(), radius: a.bs_radius }
    }
}

/// Moves instances, then refits their batches.
pub fn set(root: &mut DataBag, edits: &[(InstanceRef, Placement)], bounds: &dyn Fn(&DataBag) -> Option<Bounds>) {
    let mut touched = Vec::new();
    for &((grass, b, i), p) in edits {
        let Some(batch) = batch_list_mut(root, grass).and_then(|l| l.get_mut(b as usize)).and_then(Option::as_mut)
        else {
            continue;
        };
        let snapshot = batch.clone();
        if let Some(Some(item)) = instance_list_mut(batch).and_then(|l| l.get_mut(i as usize)) {
            set_instance_transform(&snapshot, grass, item, &p.matrix().to_cols_array());
        }
        if !touched.contains(&(grass, b)) {
            touched.push((grass, b));
        }
    }
    refit(root, &touched, bounds);
}

/// Removes instances; batches left empty go too. The ids of the batches
/// after them change.
pub fn remove(root: &mut DataBag, ids: &[InstanceRef], bounds: &dyn Fn(&DataBag) -> Option<Bounds>) {
    let mut batches: Vec<(bool, u32)> = ids.iter().map(|&(g, b, _)| (g, b)).collect();
    batches.sort_unstable();
    batches.dedup();
    let mut emptied = Vec::new();
    for &(grass, b) in &batches {
        let Some(batch) = batch_list_mut(root, grass).and_then(|l| l.get_mut(b as usize)).and_then(Option::as_mut)
        else {
            continue;
        };
        let Some(list) = instance_list_mut(batch) else { continue };
        let mut gone: Vec<usize> =
            ids.iter().filter(|r| (r.0, r.1) == (grass, b)).map(|r| r.2 as usize).filter(|&i| i < list.len()).collect();
        gone.sort_unstable();
        gone.dedup();
        for i in gone.into_iter().rev() {
            list.remove(i);
        }
        if list.is_empty() {
            emptied.push((grass, b));
        }
    }
    let kept: Vec<(bool, u32)> = batches.iter().copied().filter(|k| !emptied.contains(k)).collect();
    refit(root, &kept, bounds);
    for (grass, b) in emptied.into_iter().rev() {
        if let Some(l) = batch_list_mut(root, grass)
            && (b as usize) < l.len()
        {
            l.remove(b as usize);
        }
    }
}

/// Copies instances into their batches, where they are; gives the copies.
pub fn duplicate(
    root: &mut DataBag,
    ids: &[InstanceRef],
    bounds: &dyn Fn(&DataBag) -> Option<Bounds>,
) -> Vec<InstanceRef> {
    let mut out = Vec::new();
    let mut touched = Vec::new();
    for &(grass, b, i) in ids {
        let Some(batch) = batch_list_mut(root, grass).and_then(|l| l.get_mut(b as usize)).and_then(Option::as_mut)
        else {
            continue;
        };
        let Some(list) = instance_list_mut(batch) else { continue };
        let Some(Some(item)) = list.get(i as usize).cloned() else { continue };
        list.push(Some(item));
        out.push((grass, b, list.len() as u32 - 1));
        if !touched.contains(&(grass, b)) {
            touched.push((grass, b));
        }
    }
    refit(root, &touched, bounds);
    out
}

/// What the game's own batches of an archetype all have, whichever ymap
/// they're in: a line of `data/rdr2/propbatches.txt`, which lists every
/// archetype of the game's `<cell>__trees_<n>` ymaps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameBatch {
    pub flags: u32,
    /// How far its instances show (`InstanceLodDist`): not the archetype's
    /// own `lodDist`, which is much shorter for most (an apple tree's is
    /// 240 m, its batches' 600 m).
    pub instance_lod_dist: f32,
    /// The least and greatest scale (`ScaleRange`).
    pub scale: [f32; 2],
    pub pre_bake_collision: bool,
}

static GAME_BATCHES: &str = include_str!("../../../data/rdr2/propbatches.txt");

/// The game's batches of an archetype, if it has any.
pub fn game_batch(archetype: u32) -> Option<&'static GameBatch> {
    static TABLE: OnceLock<HashMap<u32, GameBatch>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            let line = |l: &str| {
                let mut w = l.split_whitespace();
                let name = rf_formats::hash::joaat(w.next()?);
                let flags = u32::from_str_radix(w.next()?, 16).ok()?;
                let mut number = || w.next()?.parse::<f32>().ok();
                let (instance_lod_dist, scale) = (number()?, [number()?, number()?]);
                let pre_bake_collision = w.next() != Some("nobake");
                Some((name, GameBatch { flags, instance_lod_dist, scale, pre_bake_collision }))
            };
            GAME_BATCHES.lines().filter_map(line).collect()
        })
        .get(&archetype)
}

/// A prop batch's `lodDist` set from its box, as the game's are: its
/// instances' distance from the edge of the batch, so from its centre that
/// and the box's radius.
fn fit_lod_dist(batch: &mut DataBag) {
    let aabb = batch_bounds(batch);
    let radius = (Vec3::from(aabb.max) - Vec3::from(aabb.min)).length() * 0.5;
    batch.set_f32("lodDist", (batch.f32("InstanceLodDist") + radius).ceil());
}

/// Gives the map's prop batches the flags, instance distance and scale range
/// the game's batches of their archetypes have, where they differ: those
/// painted before the brush knew them (which showed their low LODs from near
/// and went at the archetype's own `lodDist`). The game's are left as they
/// are. Whether any changed.
pub fn as_the_games(root: &mut DataBag) -> bool {
    let mut changed = false;
    for batch in batch_list_mut(root, false).into_iter().flatten().flatten() {
        let Some(game) = game_batch(batch.hash("archetypeName")) else { continue };
        let range = batch.vec4("ScaleRange");
        if batch.u32("flags") == game.flags
            && batch.f32("InstanceLodDist") == game.instance_lod_dist
            && [range[0], range[1]] == game.scale
        {
            continue;
        }
        batch.set_u32("flags", game.flags);
        batch.set_f32("InstanceLodDist", game.instance_lod_dist);
        batch.set_vec4("ScaleRange", [game.scale[0], game.scale[1], game.scale[0], game.scale[0]]);
        fit_lod_dist(batch);
        changed = true;
    }
    changed
}

/// A new, empty prop batch of an archetype, as the game's of it are
/// ([`game_batch`]): what a `rage__fwPropInstanceListDef` of its tree ymaps
/// has besides its instances. An archetype the game has no batch of (an
/// add-on's) shows as far as its own `lodDist`. Its box starts at `at`, and
/// grows to the instances.
fn new_prop_batch(archetype: u32, lod_dist: f32, at: Vec3) -> Option<DataBag> {
    let game = game_batch(archetype).copied().unwrap_or(GameBatch {
        flags: 1_572_864,
        instance_lod_dist: lod_dist,
        scale: [0.75, 1.25],
        pre_bake_collision: true,
    });
    let mut batch = Meta::create("rage__fwPropInstanceListDef")?;
    batch.set_hash("archetypeName", archetype);
    batch.set_u32("flags", game.flags);
    batch.set_f32("lodDist", game.instance_lod_dist);
    batch.set_enum_value("lodLevel", -1);
    batch.set_enum_value("priorityLevel", -1);
    batch.set_f32("InstanceLodDist", game.instance_lod_dist);
    batch.set_vec4("ScaleRange", [game.scale[0], game.scale[1], game.scale[0], game.scale[0]]);
    batch.set_bool("EnableEntityPromotion", true);
    batch.set_bool("PreBakeCollision", game.pre_bake_collision);
    let schema = rf_formats::formats::meta::rsc_schema();
    let mut aabb = schema.create(batch.class.field(BATCH_AABB)?.type_name)?;
    aabb.set_vec4(MIN, at.extend(0.0).to_array());
    aabb.set_vec4(MAX, at.extend(0.0).to_array());
    batch.set_bag(BATCH_AABB, Some(aabb));
    let grid = schema.create(batch.class.field(POPULATION_GRID_DATA)?.type_name)?;
    batch.set_bag(POPULATION_GRID_DATA, Some(grid));
    batch.set_object(INSTANCE_LIST, Some(Value::Bags(Vec::new())));
    Some(batch)
}

/// Adds an instance of an archetype to the ymap's prop batch of it (made if
/// there's none): how the game has the archetypes that are prop batches, its
/// trees and bushes, which it doesn't make from a `CEntityDef`.
pub fn add(
    root: &mut DataBag,
    archetype: u32,
    lod_dist: f32,
    placement: &Placement,
    bounds: &dyn Fn(&DataBag) -> Option<Bounds>,
) -> Option<InstanceRef> {
    if batch_list(root, false).is_none() {
        if root.bag(INSTANCED_DATA).is_none() {
            root.set_bag(INSTANCED_DATA, Meta::create("rage__fwInstancedMapData"));
        }
        root.bag_mut(INSTANCED_DATA)?.set_object(PROP_INSTANCE_LIST, Some(Value::Bags(Vec::new())));
    }
    let list = batch_list_mut(root, false)?;
    let found = list.iter().position(|b| b.as_ref().is_some_and(|b| b.hash("archetypeName") == archetype));
    let b = match found {
        Some(b) => b,
        None => {
            list.push(Some(new_prop_batch(archetype, lod_dist, placement.position)?));
            list.len() - 1
        }
    };
    let batch = list[b].as_mut()?;
    let mut item = Meta::create("rage__fwPropInstanceListDef__InstanceData")?;
    set_instance_transform(&batch.clone(), false, &mut item, &placement.matrix().to_cols_array());
    item.set_u32("Tint", u32::MAX);
    if instance_list(batch).is_none() {
        batch.set_object(INSTANCE_LIST, Some(Value::Bags(Vec::new())));
    }
    let items = instance_list_mut(batch)?;
    items.push(Some(item));
    let i = items.len() - 1;
    refit(root, &[(false, b as u32)], bounds);
    Some((false, b as u32, i as u32))
}

/// A grass instance to add: where, the ground's normal there, its scale and
/// its turn about Z.
#[derive(Clone, Copy, Debug)]
pub struct GrassPoint {
    pub position: Vec3,
    pub normal: Vec3,
    pub scale: f32,
    pub yaw: f32,
}

/// The `NormalX`/`NormalY` byte of a normal's part.
fn normal_byte(v: f32) -> u8 {
    ((v.clamp(-1.0, 1.0) + 1.0) * 0.5 * 255.0).round() as u8
}

/// Adds grass instances of an archetype to the map's grass batch of it,
/// made like `template` (a batch of the game's of that archetype) if there's
/// none. A grass instance's position is stored in its batch's box, 16 bits
/// an axis: a box the new ones don't fit in grows, and the instances already
/// there are stored again in it. The population grid is rebuilt. Gives the
/// batch's place in the list.
pub fn add_grass(
    root: &mut DataBag,
    archetype: u32,
    template: &DataBag,
    points: &[GrassPoint],
    bounds: &dyn Fn(&DataBag) -> Option<Bounds>,
) -> Option<u32> {
    const GRASS_INSTANCE_LIST: &str = "GrassInstanceList";
    if points.is_empty() {
        return None;
    }
    if batch_list(root, true).is_none() {
        if root.bag(INSTANCED_DATA).is_none() {
            root.set_bag(INSTANCED_DATA, Meta::create("rage__fwInstancedMapData"));
        }
        root.bag_mut(INSTANCED_DATA)?.set_object(GRASS_INSTANCE_LIST, Some(Value::Bags(Vec::new())));
    }
    let list = batch_list_mut(root, true)?;
    let b = match list.iter().position(|x| x.as_ref().is_some_and(|x| x.hash("archetypeName") == archetype)) {
        Some(b) => b,
        None => {
            let mut batch = template.clone();
            batch.set_hash("archetypeName", archetype);
            // Its box starts at the first point, and grows below.
            let at = points[0].position.extend(0.0).to_array();
            if let Some(aabb) = batch.bag_mut(BATCH_AABB) {
                aabb.set_vec4(MIN, at);
                aabb.set_vec4(MAX, at);
            }
            let item = instance_list(template).into_iter().flatten().flatten().next().cloned();
            batch.set_object(INSTANCE_LIST, Some(Value::Bags(Vec::new())));
            list.push(Some(batch));
            let b = list.len() - 1;
            if let Some(item) = item {
                return add_items(root, b, Some(item), points, bounds);
            }
            b
        }
    };
    add_items(root, b, None, points, bounds)
}

fn add_items(
    root: &mut DataBag,
    b: usize,
    item: Option<DataBag>,
    points: &[GrassPoint],
    bounds: &dyn Fn(&DataBag) -> Option<Bounds>,
) -> Option<u32> {
    let batch = batch_list_mut(root, true)?.get_mut(b)?.as_mut()?;
    let template = item
        .or_else(|| instance_list(batch).into_iter().flatten().flatten().next().cloned())
        .or_else(|| Meta::create("rage__fwGrassInstanceListDef__InstanceData"))?;
    // Where the ones there are, before the box changes.
    let old: Vec<Mat4> = instance_list(batch)
        .into_iter()
        .flatten()
        .flatten()
        .map(|i| Mat4::from_cols_array(&instance_transform(batch, true, i)))
        .collect();
    let aabb = batch_bounds(batch);
    let (mut lo, mut hi) = (Vec3::from(aabb.min), Vec3::from(aabb.max));
    if old.is_empty() {
        (lo, hi) = (points[0].position, points[0].position);
    }
    for p in points {
        (lo, hi) = (lo.min(p.position), hi.max(p.position));
    }
    let grows = lo != Vec3::from(aabb.min) || hi != Vec3::from(aabb.max);
    if grows {
        // A little room, so the next strokes nearby don't move them all again.
        let room = Vec3::new(2.0, 2.0, 1.0);
        let (lo, hi) = (lo - room, hi + room);
        if let Some(a) = batch.bag_mut(BATCH_AABB) {
            a.set_vec4(MIN, lo.extend(0.0).to_array());
            a.set_vec4(MAX, hi.extend(0.0).to_array());
        }
        let snapshot = batch.clone();
        for (item, m) in instance_list_mut(batch)?.iter_mut().flatten().zip(&old) {
            set_instance_transform(&snapshot, true, item, &m.to_cols_array());
        }
    }
    let snapshot = batch.clone();
    let items = instance_list_mut(batch)?;
    for p in points {
        let mut item = template.clone();
        let m =
            Mat4::from_scale_rotation_translation(Vec3::splat(p.scale), glam::Quat::from_rotation_z(p.yaw), p.position);
        set_instance_transform(&snapshot, true, &mut item, &m.to_cols_array());
        item.set_u8(NORMAL_X, normal_byte(p.normal.x));
        item.set_u8(NORMAL_Y, normal_byte(p.normal.y));
        items.push(Some(item));
    }
    refit(root, &[(true, b as u32)], bounds);
    Some(b as u32)
}

/// A prop batch's box grown to its instances, and every batch's population
/// grid rebuilt.
fn refit(root: &mut DataBag, batches: &[(bool, u32)], bounds: &dyn Fn(&DataBag) -> Option<Bounds>) {
    for &(grass, b) in batches {
        let Some(batch) = batch_list_mut(root, grass).and_then(|l| l.get_mut(b as usize)).and_then(Option::as_mut)
        else {
            continue;
        };
        let Some(arch) = bounds(batch) else { continue };
        let transforms: Vec<Mat4> = instance_list(batch)
            .into_iter()
            .flatten()
            .flatten()
            .map(|i| Mat4::from_cols_array(&instance_transform(batch, grass, i)))
            .collect();
        if !grass {
            let old = batch_bounds(batch);
            let (mut lo, mut hi) = (Vec3::from(old.min), Vec3::from(old.max));
            for m in &transforms {
                for c in 0..8 {
                    let p = Vec3::select(glam::BVec3::new(c & 1 != 0, c & 2 != 0, c & 4 != 0), arch.max, arch.min);
                    let w = m.transform_point3(p);
                    lo = lo.min(w);
                    hi = hi.max(w);
                }
            }
            if let Some(aabb) = batch.bag_mut(BATCH_AABB) {
                aabb.set_vec4(MIN, lo.extend(0.0).to_array());
                aabb.set_vec4(MAX, hi.extend(0.0).to_array());
            }
            fit_lod_dist(batch);
        }
        rebuild_population_grid(batch, &transforms, arch.radius);
    }
}

/// `RebuildPopulationGrid`: a grid over the batch's box (64 cells along its
/// longer side, or 32 when the bits don't fit), each cell set where an
/// instance's bounding sphere covers it.
fn rebuild_population_grid(batch: &mut DataBag, transforms: &[Mat4], radius: f32) {
    let aabb = batch_bounds(batch);
    let (min, max) = (Vec3::from(aabb.min), Vec3::from(aabb.max));
    let size = max - min;
    let (min_dim, max_dim) = (size.x.min(size.y), size.x.max(size.y));
    let longer_x = size.x >= size.y;
    let mut grid_max = 64;
    let (mut cell, mut gx, mut gy, mut row_span);
    loop {
        cell = max_dim / grid_max as f32;
        let grid_min = (min_dim / cell).ceil() as i32;
        (gx, gy) = if longer_x { (grid_max, grid_min) } else { (grid_min, grid_max) };
        row_span = if gx <= 16 {
            16
        } else if gx <= 32 {
            32
        } else {
            64
        };
        if row_span * gy <= 512 && row_span < 32 {
            row_span *= 2;
        }
        if row_span * gy <= 1024 || grid_max <= 32 {
            break;
        }
        grid_max /= 2;
    }
    let (gx, gy) = (gx.max(1), gy.max(1));
    let mut bitmap = vec![false; (gx * gy) as usize];
    for m in transforms {
        let p = m.transform_point3(Vec3::ZERO);
        let r = radius * m.transform_vector3(Vec3::ONE).length();
        let pxy = (p - min).truncate();
        let lo = (p - Vec3::splat(r) - min) / cell;
        let hi = (p + Vec3::splat(r) - min) / cell;
        let cx = |v: f32| (v as i32).clamp(0, gx - 1);
        let cy = |v: f32| (v as i32).clamp(0, gy - 1);
        for x in cx(lo.x)..=cx(hi.x) {
            for y in cy(lo.y)..=cy(hi.y) {
                if (glam::Vec2::new(x as f32, y as f32) * cell - pxy).length() <= r {
                    bitmap[(y * gx + x) as usize] = true;
                }
            }
        }
    }
    let mut bits = [0u64; 16];
    let rows_per = 64 / row_span;
    for y in 0..gy {
        let word = (y / rows_per) as usize;
        let offset = (y % rows_per) * row_span;
        for x in 0..gx {
            if bitmap[(y * gx + x) as usize] && word < 16 {
                bits[word] |= 1u64 << (offset + x);
            }
        }
    }
    if let Some(grid) = batch.bag_mut(POPULATION_GRID_DATA) {
        grid.set_embedded_array(BITSET, &bits);
        grid.set_f32(CELL_SIZE, cell);
        grid.set_i8(GRID_SIZE_X, gx as i8);
        grid.set_i8(GRID_SIZE_Y, gy as i8);
        grid.set_i8(ROW_SPAN, row_span as i8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placed_tree_is_an_instance_of_its_batch() {
        let tree = rf_formats::hash::joaat("p_tree_apple_01");
        let bounds = |_: &DataBag| Some(Bounds { min: Vec3::splat(-1.0), max: Vec3::splat(1.0), radius: 1.7 });
        let at = |x: f32| Placement { position: Vec3::new(x, 20.0, 3.0), ..Default::default() };
        let mut map = Meta::create("CMapData").unwrap();
        // The first makes the batch, the second joins it; another archetype gets its own.
        assert_eq!(add(&mut map, tree, 240.0, &at(10.0), &bounds), Some((false, 0, 0)));
        assert_eq!(add(&mut map, tree, 240.0, &at(30.0), &bounds), Some((false, 0, 1)));
        assert_eq!(add(&mut map, tree + 1, 160.0, &at(0.0), &bounds), Some((false, 1, 0)));
        let b = batch(&map, false, 0).unwrap();
        // As the game's apple trees: shown to 600 m, not the archetype's 240.
        assert_eq!(game_batch(tree).map(|g| (g.flags, g.instance_lod_dist, g.scale)), Some((0, 600.0, [0.75, 1.25])));
        assert_eq!((b.hash("archetypeName"), b.u32("flags"), b.f32("InstanceLodDist")), (tree, 0, 600.0));
        assert_eq!(b.vec4("ScaleRange"), [0.75, 1.25, 0.75, 0.75]);
        // An archetype the game has no batch of keeps its own distance.
        let other = batch(&map, false, 1).unwrap();
        assert_eq!((other.u32("flags"), other.f32("InstanceLodDist")), (1_572_864, 160.0));
        assert_eq!(placement(&map, (false, 0, 1)).unwrap().position, Vec3::new(30.0, 20.0, 3.0));
        // Its box holds both trees, with their own boxes.
        let aabb = batch_bounds(b);
        assert_eq!((aabb.min, aabb.max), ([9.0, 19.0, 2.0], [31.0, 21.0, 4.0]));
        // The batch is streamed from its instances' distance past its edge.
        assert_eq!(b.f32("lodDist"), 612.0);
    }

    #[test]
    fn batches_painted_before_become_the_games() {
        let tree = rf_formats::hash::joaat("p_tree_apple_01");
        let bounds = |_: &DataBag| Some(Bounds { min: Vec3::splat(-1.0), max: Vec3::splat(1.0), radius: 1.7 });
        let at = |x: f32| Placement { position: Vec3::new(x, 20.0, 3.0), ..Default::default() };
        let mut map = Meta::create("CMapData").unwrap();
        add(&mut map, tree, 240.0, &at(10.0), &bounds);
        add(&mut map, tree, 240.0, &at(30.0), &bounds);
        // As they are: nothing to change.
        assert!(!as_the_games(&mut map));
        // As the brush made them before.
        let old = batch_list_mut(&mut map, false).unwrap()[0].as_mut().unwrap();
        old.set_u32("flags", 1_572_864);
        old.set_f32("lodDist", 240.0);
        old.set_f32("InstanceLodDist", 240.0);
        assert!(as_the_games(&mut map));
        let b = batch(&map, false, 0).unwrap();
        assert_eq!((b.u32("flags"), b.f32("InstanceLodDist"), b.f32("lodDist")), (0, 600.0, 612.0));
        assert!(!as_the_games(&mut map));
    }
}
