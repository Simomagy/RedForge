//! Moving the vertices of navmeshes (ynv).
//!
//! The vertices, and so the polygons around them, go where they're put; the
//! lists keep their layout, so polygon and vertex indices stay valid across
//! edits and undo. What depends on the vertices is made again:
//!
//! - the polygons' boxes, centroids, normals, and the flags their shape says
//!   (`Small`, `SteepSlope`);
//! - the free space around the corners, where walls moved;
//! - the special links' ends on the polygons moved, which stay on them, the
//!   next cells' links into this one too;
//! - the quadtree, and the box the vertices are quantised in when one goes
//!   over or under it (every vertex and link end is quantised again).
//!
//! **What stays put**: the vertices on the cell's sides and those of its
//! border polygons, which the game matches with the next cell's when it
//! joins the two ([`crate::navgen::stitch`]).
//!
//! **How far**: the game's polygons are convex seen from above (99.9% to
//! within 1 cm, all to within 10), and its paths count on it. A move stops
//! where a polygon would fold over, turn concave or leave the cell
//! ([`Reach`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{Vec2, Vec3};
use rf_formats::formats::ynv::{Navmesh, NavmeshAabb, NavmeshPolygon, NavmeshVertex, poly_flags};
use rf_formats::hash::joaat;

use crate::navgen::stitch::{SPACE_STEP, centroid};
use crate::navgen::{cell_of, collision};
use crate::navmesh::{across, own_area};
use crate::{DocKey, Editor, PolyRef, Root};

/// How near a cell's side a vertex counts as on it (the game's are within
/// 3 mm, quantised).
const SIDE: f32 = 0.01;
/// How far in of its neighbours' line a corner may be, in metres.
const CONCAVE: f32 = 0.05;
/// The shortest an edge may get, and the smallest a polygon.
const SHORTEST: f32 = 0.05;
const SMALLEST: f32 = 0.01;
/// The box grows this much more than a vertex needs, so that the next moves
/// don't quantise everything again.
const ROOM: f32 = 1.0;
/// Polygons smaller than this are `Small`, as every one of the game's.
pub(crate) const SMALL_AREA: f32 = 2.0;
/// Polygons become `SteepSlope` past this, and stop being it under that: in
/// between it's the game's choice (95% of its steep ones are over 42°, most
/// of those over 45° are steep).
pub(crate) const STEEP: f32 = 45.0;
const NOT_STEEP: f32 = 42.0;
/// The free space around a corner saturates at this many steps.
const MOST_SPACE: i32 = 31;
/// How far up or down the ground is looked for under a vertex.
const GROUND_REACH: f32 = 5.0;

/// A vertex of a navmesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VertexRef {
    /// The navmesh's name hash.
    pub navmesh: u32,
    pub index: u32,
}

/// What a move did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moved {
    pub vertices: usize,
    /// The vertices that stay put: on the cell's sides.
    pub fixed: usize,
    /// It stopped where a polygon would have folded or left the cell.
    pub stopped: bool,
    /// Special links' ends that went with their polygons, the next cells'
    /// too.
    pub links: usize,
}

/// A vertex's place in the world.
pub(crate) fn position(nm: &Navmesh, index: u32) -> Option<Vec3> {
    let v = nm.vertices.as_ref()?.get(index as usize)?;
    Some(Vec3::from(v.to_vec3(nm.aabb_min, nm.extents3())))
}

/// The vertices of a polygon, in order.
fn vertices_of<'a>(nm: &'a Navmesh, p: &NavmeshPolygon) -> impl Iterator<Item = u16> + 'a {
    let corners = p.index_id as usize..(p.index_id + p.index_count()) as usize;
    corners.filter_map(|k| nm.indices.as_ref()?.get(k).copied())
}

/// Whether a polygon is one of the border's, which join the next cell.
fn at_border(p: &NavmeshPolygon) -> bool {
    p.flags() & poly_flags::ZERO_AREA_STITCH_POLY_DLC != 0
}

/// The vertices that stay put, by index (see the module's notes).
pub fn fixed_vertices(nm: &Navmesh) -> Vec<bool> {
    let count = nm.vertices.as_ref().map_or(0, |v| v.item_count as usize);
    let mut out: Vec<bool> = nm.vertices.iter().flat_map(|v| v.iter()).map(|v| on_side(nm, v)).collect();
    out.resize(count, false);
    for p in nm.polygons.iter().flat_map(|p| p.iter()).filter(|p| at_border(p)) {
        for v in vertices_of(nm, p) {
            if let Some(f) = out.get_mut(v as usize) {
                *f = true;
            }
        }
    }
    out
}

fn on_side(nm: &Navmesh, v: &NavmeshVertex) -> bool {
    let p = v.to_vec3(nm.aabb_min, nm.extents3());
    (0..2).any(|a| (p[a] - nm.aabb_min[a]).abs() < SIDE || (p[a] - nm.aabb_max[a]).abs() < SIDE)
}

/// A polygon's area and its normal (up, for the polygons walked on). From the
/// first corner: far from the origin, sums of coordinates are imprecise.
pub(crate) fn shape(c: &[Vec3]) -> (f32, Vec3) {
    let Some(&o) = c.first() else { return (0.0, Vec3::Z) };
    let mut n = Vec3::ZERO;
    for i in 0..c.len() {
        n += (c[i] - o).cross(c[(i + 1) % c.len()] - o);
    }
    (n.length() * 0.5, n.normalize_or(Vec3::Z))
}

/// A slope from the horizontal, in degrees.
pub(crate) fn degrees(normal: Vec3) -> f32 {
    normal.z.abs().clamp(0.0, 1.0).acos().to_degrees()
}

/// A polygon's normal as `u30a` has it: the nearest of 256 directions on a
/// spiral over the upper half of a sphere, each a golden angle on from the
/// last and a 255th lower. Of the game's polygons 66% have the one nearest
/// their normal, 20% the second (their corners moved a little after).
pub(crate) fn normal_code(n: Vec3) -> u8 {
    (0..=255u8).map(|k| (k, n.dot(code_normal(k)))).max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |(k, _)| k)
}

fn code_normal(k: u8) -> Vec3 {
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    let z = 1.0 - k as f32 / 255.0;
    let r = (1.0 - z * z).max(0.0).sqrt();
    let (sin, cos) = (k as f32 * golden).sin_cos();
    Vec3::new(r * cos, r * sin, z)
}

/// How far (seen from above) a convex polygon's corner goes in of the line
/// between its neighbours, at worst: 0 for a convex one.
fn concavity(c: &[Vec2]) -> f32 {
    let n = c.len();
    let mut worst = 0f32;
    for i in 0..n {
        let (a, b, d) = (c[(i + n - 1) % n], c[i], c[(i + 1) % n]);
        if (b - a).perp_dot(d - b) < 0.0 {
            let line = d - a;
            worst = worst.max(line.perp_dot(b - a) / line.length().max(1e-6));
        }
    }
    worst
}

fn area(c: &[Vec2]) -> f32 {
    let n = c.len();
    (0..n).map(|i| (c[i] - c[0]).perp_dot(c[(i + 1) % n] - c[0])).sum::<f32>() * 0.5
}

/// A polygon some vertices are corners of.
struct Around {
    /// Each corner: where it is, and which of the vertices moved it is.
    corners: Vec<(Vec2, Option<usize>)>,
    /// The most concave, the shortest edge and the smallest it may get: what
    /// it is already, when that's worse than the limits.
    concave: f32,
    shortest: f32,
    smallest: f32,
}

/// How far some vertices can go before a polygon around them folds over,
/// turns concave or leaves its cell.
pub struct Reach {
    around: Vec<Around>,
    /// The cells the vertices are in: each one's corners.
    cells: Vec<(Vec2, Vec2)>,
}

impl Reach {
    fn new(editor: &Editor, vertices: &[VertexRef]) -> Self {
        let mut around = Vec::new();
        let mut places: HashMap<u32, HashMap<u16, usize>> = HashMap::new();
        for (i, v) in vertices.iter().enumerate() {
            places.entry(v.navmesh).or_default().insert(v.index as u16, i);
        }
        for (navmesh, moved) in &places {
            let Some(nm) = editor.navmesh(*navmesh).map(|d| &d.root) else { continue };
            for p in nm.polygons.iter().flat_map(|p| p.iter()) {
                if p.index_count() < 3 || at_border(p) || !vertices_of(nm, p).any(|v| moved.contains_key(&v)) {
                    continue;
                }
                let corners: Vec<(Vec2, Option<usize>)> = vertices_of(nm, p)
                    .filter_map(|v| Some((position(nm, v as u32)?.truncate(), moved.get(&v).copied())))
                    .collect();
                let now: Vec<Vec2> = corners.iter().map(|c| c.0).collect();
                let size = area(&now);
                // Upright ones (a step's front) have no shape from above.
                if size < SMALLEST * 0.1 {
                    continue;
                }
                around.push(Around {
                    concave: concavity(&now).max(CONCAVE),
                    shortest: shortest(&now).min(SHORTEST),
                    smallest: (size * 0.5).min(SMALLEST),
                    corners,
                });
            }
        }
        let cells = vertices
            .iter()
            .map(|v| {
                editor.navmesh(v.navmesh).map_or((Vec2::MIN, Vec2::MAX), |d| {
                    let (lo, hi) = (d.root.aabb_min, d.root.aabb_max);
                    (Vec2::new(lo[0], lo[1]) + SIDE * 2.0, Vec2::new(hi[0], hi[1]) - SIDE * 2.0)
                })
            })
            .collect();
        Self { around, cells }
    }

    fn holds(&self, at: &[Vec2]) -> bool {
        at.iter().zip(&self.cells).all(|(p, (lo, hi))| p.cmpge(*lo).all() && p.cmple(*hi).all())
            && self.around.iter().all(|a| {
                let c: Vec<Vec2> = a.corners.iter().map(|(p, m)| m.map_or(*p, |m| at[m])).collect();
                area(&c) >= a.smallest && shortest(&c) >= a.shortest && concavity(&c) <= a.concave
            })
    }

    /// How much of the way from `from` to `to` (in the order the vertices
    /// were given) they can go: 1 for all of it.
    pub fn part(&self, from: &[Vec3], to: &[Vec3]) -> f32 {
        let at = |t: f32| -> Vec<Vec2> { from.iter().zip(to).map(|(a, b)| a.lerp(*b, t).truncate()).collect() };
        // Straight up or down, nothing folds.
        if from.iter().zip(to).all(|(a, b)| a.truncate() == b.truncate()) || self.holds(&at(1.0)) {
            return 1.0;
        }
        let (mut good, mut bad) = (0.0, 1.0);
        for _ in 0..14 {
            let t = (good + bad) * 0.5;
            if self.holds(&at(t)) { good = t } else { bad = t }
        }
        good
    }
}

fn shortest(c: &[Vec2]) -> f32 {
    (0..c.len()).map(|i| c[i].distance(c[(i + 1) % c.len()])).fold(f32::MAX, f32::min)
}

/// `nm` with some vertices elsewhere and nothing else made again, but the box
/// when they go over or under it (and the rest quantised in it): for showing
/// a drag.
fn placed(nm: &Navmesh, moves: &[(u32, Vec3)]) -> Navmesh {
    // The quadtree isn't shown.
    let mut out = Navmesh { quad_tree: None, ..shallow(nm) };
    place(&mut out, moves);
    out
}

/// A clone without its quadtree, which is made again or not used.
fn shallow(nm: &Navmesh) -> Navmesh {
    Navmesh {
        block_map: nm.block_map.clone(),
        vertices: nm.vertices.clone(),
        indices: nm.indices.clone(),
        edges: nm.edges.clone(),
        polygons: nm.polygons.clone(),
        quad_tree: None,
        special_links: nm.special_links.clone(),
        special_links_inds: nm.special_links_inds.clone(),
        ..*nm
    }
}

/// Puts the vertices where they go, in a box that holds them.
fn place(nm: &mut Navmesh, moves: &[(u32, Vec3)]) {
    let (min, size) = (nm.aabb_min, nm.extents3());
    let (lo, hi) = moves.iter().fold((f32::MAX, f32::MIN), |(l, h), (_, p)| (l.min(p.z), h.max(p.z)));
    let grown = lo < min[2] || hi > nm.aabb_max[2];
    if grown {
        if lo < min[2] {
            nm.aabb_min[2] = lo - ROOM;
        }
        if hi > nm.aabb_max[2] {
            nm.aabb_max[2] = hi + ROOM;
        }
        nm.extents[2] = nm.aabb_max[2] - nm.aabb_min[2];
    }
    let (new_min, new_size) = (nm.aabb_min, nm.extents3());
    let Some(vertices) = nm.vertices.as_mut() else { return };
    if grown {
        // X and Y stay as they are: the box's are the cell's.
        for v in vertices.list_parts.iter_mut().flatten().flat_map(|p| p.items.iter_mut().flatten()) {
            v.z = NavmeshVertex::new(v.to_vec3(min, size), new_min, new_size).z;
        }
    }
    for (i, p) in moves {
        if let Some(v) = vertices.get_mut(*i as usize) {
            *v = NavmeshVertex::new(p.to_array(), new_min, new_size);
        }
    }
}

/// A navmesh moved, and what the special links into it need to follow.
struct Change {
    nm: Navmesh,
    /// Its box before.
    min: [f32; 3],
    size: [f32; 3],
    /// The polygons moved: their corners before and after.
    polygons: HashMap<u32, (Vec<Vec3>, Vec<Vec3>)>,
}

impl Change {
    /// A link's end in this navmesh as it is now, and whether its polygon
    /// took it along; `None` when nothing about it changed.
    fn end(&self, polygon: u16, at: NavmeshVertex) -> Option<(NavmeshVertex, bool)> {
        let new_box = (self.nm.aabb_min, self.nm.extents3());
        let world = Vec3::from(at.to_vec3(self.min, self.size));
        let moved = self.polygons.get(&(polygon as u32)).map(|(before, after)| carried(world, before, after));
        let to = moved.unwrap_or(world);
        let mut now = NavmeshVertex::new(to.to_array(), new_box.0, new_box.1);
        if to.truncate() == world.truncate() {
            // Not rounded again.
            (now.x, now.y) = (at.x, at.y);
        }
        (now != at).then_some((now, moved.is_some_and(|p| p.distance(world) > 0.002)))
    }
}

/// Where a point of a polygon goes with it: up or down with the surface, and
/// along only when it would be out of the polygon.
fn carried(p: Vec3, before: &[Vec3], after: &[Vec3]) -> Vec3 {
    let Some((t, [u, v])) = in_fan(before, p.truncate()) else { return p };
    let at = |c: &[Vec3]| c[0] + (c[t] - c[0]) * u + (c[t + 1] - c[0]) * v;
    let over = p.z - at(before).z;
    let holds = |c: &[Vec3]| {
        (0..c.len()).all(|i| {
            let (a, b) = (c[i].truncate(), c[(i + 1) % c.len()].truncate());
            (b - a).perp_dot(p.truncate() - a) >= 0.0
        })
    };
    // A point beside its polygon from the start only follows its height.
    if holds(after) || !holds(before) {
        let now = in_fan(after, p.truncate())
            .map(|(t, [u, v])| after[0].z + (after[t].z - after[0].z) * u + (after[t + 1].z - after[0].z) * v);
        return now.map_or(p, |z| p.truncate().extend(z + over));
    }
    at(after) + Vec3::Z * over
}

/// The triangle of a polygon's fan (its second corner) a point is in, or
/// nearest, seen from above, and where in it.
fn in_fan(c: &[Vec3], p: Vec2) -> Option<(usize, [f32; 2])> {
    let mut best: Option<(f32, usize, [f32; 2])> = None;
    for t in 1..c.len().saturating_sub(1) {
        let (a, b, d) = (c[0].truncate(), c[t].truncate(), c[t + 1].truncate());
        let (e, f, g) = (b - a, d - a, p - a);
        let det = e.perp_dot(f);
        if det.abs() < 1e-6 {
            continue;
        }
        let (u, v) = (g.perp_dot(f) / det, e.perp_dot(g) / det);
        // How far out of the triangle it is, and the nearest place in it.
        let out = (-u).max(-v).max(u + v - 1.0).max(0.0);
        let (cu, cv) = (u.max(0.0), v.max(0.0));
        let sum = (cu + cv).max(1.0);
        if best.is_none_or(|(o, ..)| out < o) {
            best = Some((out, t, [cu / sum, cv / sum]));
        }
    }
    best.map(|(_, t, at)| (t, at))
}

/// Moves vertices, and makes again what depends on them, but the special
/// links' ends ([`carry_links`]).
fn moved(nm: &Navmesh, moves: &[(u32, Vec3)]) -> Option<Change> {
    let (polygons, indices) = (nm.polygons()?, nm.indices()?);
    let old = nm.vertex_positions()?;
    let mut out = shallow(nm);
    place(&mut out, moves);
    let new = out.vertex_positions()?;
    let set: HashSet<u16> = moves.iter().map(|(i, _)| *i as u16).collect();
    let touched: Vec<u32> = (0..polygons.len() as u32)
        .filter(|&i| {
            let p = &polygons[i as usize];
            let corners = p.index_id as usize..(p.index_id + p.index_count()) as usize;
            indices.get(corners).is_some_and(|c| c.iter().any(|v| set.contains(v)))
        })
        .collect();
    let mut changed = HashMap::new();
    let list = out.polygons.as_mut()?;
    for i in touched {
        let p = list.get_mut(i as usize)?;
        let corners = |v: &[[f32; 3]]| -> Vec<Vec3> {
            (0..p.index_count() as usize).map(|k| Vec3::from(p.vertex(k, v, &indices))).collect()
        };
        let (before, after) = (corners(&old), corners(&new));
        reshape(p, &before, &after);
        changed.insert(i, (before, after));
    }
    space_around(&mut out, &polygons, &indices, &old, &new, &set);
    let polygons = out.polygons()?;
    out.rebuild_quad_tree(&polygons, &new, &indices);
    out.update_total_bytes();
    Some(Change { nm: out, min: nm.aabb_min, size: nm.extents3(), polygons: changed })
}

/// What a polygon's attributes say of its shape.
fn reshape(p: &mut NavmeshPolygon, before: &[Vec3], after: &[Vec3]) {
    let (lo, hi) = after.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), c| (l.min(*c), h.max(*c)));
    p.cell_aabb = NavmeshAabb::new(lo.to_array(), hi.to_array());
    (p.centroid_x, p.centroid_y) = centroid(p, after);
    if after.len() < 3 {
        return;
    }
    let ((_, was), (size, now)) = (shape(before), shape(after));
    // Only when it turned, and another is clearly nearer: the game's isn't
    // always the nearest.
    let best = normal_code(now);
    let off = |k: u8| now.angle_between(code_normal(k)).to_degrees();
    if was.angle_between(now).to_degrees() > 1.0 && off(p.u30a()) - off(best) > 1.5 {
        p.set_u30a(best);
    }
    let mut flags = p.flags();
    if size < SMALL_AREA {
        flags |= poly_flags::SMALL;
    } else {
        flags &= !poly_flags::SMALL;
    }
    let (was, now) = (degrees(was), degrees(now));
    if now > STEEP && was <= STEEP && flags & poly_flags::STAIRS == 0 {
        flags |= poly_flags::STEEP_SLOPE;
    } else if now < NOT_STEEP && was >= NOT_STEEP {
        flags &= !poly_flags::STEEP_SLOPE;
    }
    p.set_flags(flags);
}

/// The free space around corners (how far the nearest edge with nothing
/// across is), where the move changed it: each by as much as the distance
/// did, so that the rest keeps the game's.
fn space_around(
    nm: &mut Navmesh,
    polygons: &[NavmeshPolygon],
    indices: &[u16],
    old: &[[f32; 3]],
    new: &[[f32; 3]],
    moved: &HashSet<u16>,
) {
    let Some(edges) = nm.edges() else { return };
    let own = own_area(nm);
    let far = MOST_SPACE as f32 * SPACE_STEP + 1.0;
    let mut lo = Vec3::MAX;
    let mut hi = Vec3::MIN;
    for &v in moved {
        for p in [old[v as usize], new[v as usize]] {
            (lo, hi) = (lo.min(Vec3::from(p)), hi.max(Vec3::from(p)));
        }
    }
    let near = |p: [f32; 3], by: f32| p[0] > lo.x - by && p[0] < hi.x + by && p[1] > lo.y - by && p[1] < hi.y + by;
    // The open edges and the corners around.
    let mut open: Vec<(u16, u16)> = Vec::new();
    let mut around: Vec<(usize, u16)> = Vec::new();
    let mut walls_moved = false;
    for p in polygons.iter().filter(|p| p.index_count() >= 3 && !at_border(p)) {
        let (start, n) = (p.index_id as usize, p.index_count() as usize);
        let Some(c) = indices.get(start..start + n) else { continue };
        for k in 0..n {
            let (a, b) = (c[k], c[(k + 1) % n]);
            let pa = old[a as usize];
            if near(pa, far) {
                around.push((start + k, a));
            }
            if edges.get(start + k).is_some_and(|e| across(e, own).is_none())
                && (near(pa, 2.0 * far) || near(old[b as usize], 2.0 * far))
            {
                open.push((a, b));
                walls_moved |= moved.contains(&a) || moved.contains(&b);
            }
        }
    }
    let distance = |p: [f32; 3], v: &[[f32; 3]]| -> i32 {
        let p = Vec3::from(p);
        let mut best = f32::MAX;
        for &(a, b) in &open {
            let (a, b) = (Vec3::from(v[a as usize]), Vec3::from(v[b as usize]));
            // Another floor's walls don't count.
            if p.z < a.z.min(b.z) - 2.5 || p.z > a.z.max(b.z) + 2.5 {
                continue;
            }
            let (ab, ap) = ((b - a).truncate(), (p - a).truncate());
            let t = (ap.dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
            best = best.min((ap - ab * t).length());
        }
        ((best / SPACE_STEP).round().min(MOST_SPACE as f32)) as i32
    };
    let mut by: HashMap<u16, i32> = HashMap::new();
    let list = nm.edges.as_mut().expect("edges");
    for (corner, v) in around {
        if !walls_moved && !moved.contains(&v) {
            continue;
        }
        let change = *by.entry(v).or_insert_with(|| distance(new[v as usize], new) - distance(old[v as usize], old));
        if change != 0
            && let Some(e) = list.get_mut(corner)
        {
            e.set_space_around_vertex((e.space_around_vertex() as i32 + change).clamp(0, MOST_SPACE) as u32);
        }
    }
}

/// Takes the ends of `nm`'s special links in the changed navmesh (its own, or
/// a next cell) along. Returns how many went with their polygons, or `None`
/// when no link changed.
fn carry_links(nm: &mut Navmesh, area: u32, change: &Change) -> Option<usize> {
    let mut carried = None;
    for l in nm.special_links.iter_mut().flatten() {
        for (id, polygon, at) in
            [(l.area_id1, l.poly_id1, &mut l.position1), (l.area_id2, l.poly_id2, &mut l.position2)]
        {
            if id as u32 == area
                && let Some((now, with)) = change.end(polygon, *at)
            {
                *at = now;
                *carried.get_or_insert(0) += with as usize;
            }
        }
    }
    carried
}

impl Editor {
    /// A vertex of an open navmesh, as it is now.
    pub fn navmesh_vertex(&self, r: VertexRef) -> Option<Vec3> {
        position(&self.navmesh(r.navmesh)?.root, r.index)
    }

    /// How many vertices an open navmesh has.
    pub fn navmesh_vertex_count(&self, name: u32) -> usize {
        self.navmesh(name).and_then(|d| d.root.vertices.as_ref()).map_or(0, |v| v.item_count as usize)
    }

    /// The vertices of some polygons, each once.
    pub fn navmesh_vertices_of(&self, polys: &[PolyRef]) -> Vec<VertexRef> {
        let mut out: Vec<VertexRef> = polys
            .iter()
            .filter_map(|r| Some((r.navmesh, &self.navmesh(r.navmesh)?.root, r.index)))
            .filter_map(|(n, nm, i)| Some((n, nm, nm.polygons.as_ref()?.get(i as usize)?)))
            .flat_map(|(navmesh, nm, p)| vertices_of(nm, p).map(move |v| VertexRef { navmesh, index: v as u32 }))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The polygons with every corner among some vertices.
    pub fn navmesh_polygons_of(&self, vertices: &[VertexRef]) -> Vec<PolyRef> {
        let set: HashSet<VertexRef> = vertices.iter().copied().collect();
        let mut navmeshes: Vec<u32> = vertices.iter().map(|v| v.navmesh).collect();
        navmeshes.sort_unstable();
        navmeshes.dedup();
        let mut out = Vec::new();
        for navmesh in navmeshes {
            let Some(nm) = self.navmesh(navmesh).map(|d| &d.root) else { continue };
            for (i, p) in nm.polygons.iter().flat_map(|p| p.iter()).enumerate() {
                if p.index_count() >= 3
                    && !at_border(p)
                    && vertices_of(nm, p).all(|v| set.contains(&VertexRef { navmesh, index: v as u32 }))
                {
                    out.push(PolyRef { navmesh, index: i as u32 });
                }
            }
        }
        out
    }

    /// The ones that can be moved of some vertices, and where they are.
    pub fn movable_vertices(&self, vertices: &[VertexRef]) -> Vec<(VertexRef, Vec3)> {
        let mut fixed: HashMap<u32, Vec<bool>> = HashMap::new();
        vertices
            .iter()
            .filter_map(|v| {
                let nm = &self.navmesh(v.navmesh)?.root;
                let fixed = fixed.entry(v.navmesh).or_insert_with(|| fixed_vertices(nm));
                (!fixed.get(v.index as usize)?).then_some((*v, position(nm, v.index)?))
            })
            .collect()
    }

    /// How far some vertices can be moved (in their order).
    pub fn vertices_reach(&self, vertices: &[VertexRef]) -> Reach {
        Reach::new(self, vertices)
    }

    /// The navmeshes with some vertices elsewhere, to show while they're
    /// dragged: the documents stay as they are.
    pub fn preview_vertices(&self, moves: &[(VertexRef, Vec3)]) -> Vec<(u32, Arc<Navmesh>)> {
        by_navmesh(moves)
            .into_iter()
            .filter_map(|(name, list)| Some((name, Arc::new(placed(&self.navmesh(name)?.root, &list)))))
            .collect()
    }

    /// Puts vertices elsewhere (see the module's notes): one step. Those
    /// that can't be moved stay, and the rest go as far as they can.
    pub fn move_vertices(&mut self, label: &str, moves: &[(VertexRef, Vec3)]) -> Result<Moved, String> {
        for (v, _) in moves {
            self.open_navmesh(v.navmesh)?;
        }
        let vertices: Vec<VertexRef> = moves.iter().map(|(v, _)| *v).collect();
        let free = self.movable_vertices(&vertices);
        let mut report = Moved { fixed: vertices.len() - free.len(), ..Default::default() };
        let wanted: HashMap<VertexRef, Vec3> = moves.iter().copied().collect();
        let (vertices, from): (Vec<VertexRef>, Vec<Vec3>) = free.into_iter().unzip();
        let to: Vec<Vec3> = vertices.iter().map(|v| wanted[v]).collect();
        let part = self.vertices_reach(&vertices).part(&from, &to);
        report.stopped = part < 1.0;
        let goes: Vec<(VertexRef, Vec3)> = vertices
            .iter()
            .zip(from.iter().zip(&to))
            .map(|(v, (a, b))| (*v, a.lerp(*b, part)))
            .zip(&from)
            .filter(|((_, to), from)| to.distance(**from) > 1e-4)
            .map(|(m, _)| m)
            .collect();
        if goes.is_empty() {
            return Ok(report);
        }
        report.vertices = goes.len();

        let mut current: Vec<(u32, Navmesh)> = Vec::new();
        let mut changes = Vec::new();
        for (name, list) in by_navmesh(&goes) {
            let root = self.navmesh(name).ok_or("no such navmesh")?.root.clone();
            let mut change = moved(&root, &list).ok_or("the navmesh has no polygons")?;
            current.push((name, std::mem::take(&mut change.nm)));
            changes.push((name, root.area_id, change));
        }
        // The special links' ends on what moved: the navmesh's own, and the
        // cells' around.
        for (name, area, mut change) in changes {
            let at = current.iter().position(|(n, _)| *n == name).expect("moved");
            change.nm = Navmesh {
                aabb_min: current[at].1.aabb_min,
                aabb_max: current[at].1.aabb_max,
                extents: current[at].1.extents,
                ..Default::default()
            };
            report.links += carry_links(&mut current[at].1, area, &change).unwrap_or(0);
            for other in self.cells_around(&current[at].1) {
                match current.iter().position(|(n, _)| *n == other) {
                    Some(i) => report.links += carry_links(&mut current[i].1, area, &change).unwrap_or(0),
                    None => {
                        if self.open_navmesh(other).is_err() {
                            continue;
                        }
                        let root = &self.navmeshes[&other].root;
                        let into = |l: &rf_formats::formats::ynv::NavmeshSpecialLink| {
                            l.area_id1 as u32 == area || l.area_id2 as u32 == area
                        };
                        if !root.special_links.iter().flatten().any(into) {
                            continue;
                        }
                        let mut nm = (**root).clone();
                        if let Some(n) = carry_links(&mut nm, area, &change) {
                            report.links += n;
                            current.push((other, nm));
                        }
                    }
                }
            }
        }
        let roots =
            current.into_iter().map(|(n, nm)| (DocKey::Navmesh(n), Root::Navmesh(Arc::new(nm)))).collect::<Vec<_>>();
        self.commit_roots(label, roots);
        Ok(report)
    }

    /// The navmeshes of the cells around one, those there are.
    pub(crate) fn cells_around(&self, nm: &Navmesh) -> Vec<u32> {
        let middle = Vec2::new(nm.aabb_min[0] + nm.aabb_max[0], nm.aabb_min[1] + nm.aabb_max[1]) * 0.5;
        let ((x, y), _) = cell_of(middle);
        (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
            .filter(|d| *d != (0, 0))
            .map(|(dx, dy)| joaat(&format!("navmesh[{}][{}]", (x + dx) * 3, (y + dy) * 3)))
            .filter(|n| self.navmeshes.contains_key(n) || self.data.stream_entry("ynv", *n).is_some())
            .collect()
    }

    /// Points put on the collision under or over them, the nearest within
    /// 5 m: the ground, the buildings, the interiors and the models of the
    /// big objects around; a small one's (a crate) only where there's nothing
    /// else, as the game's navmeshes go through them. `None` where there's
    /// none.
    pub fn on_collision(&self, points: &[Vec3]) -> Vec<Option<Vec3>> {
        let (lo, hi) = points.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        if points.is_empty() {
            return Vec::new();
        }
        let room = Vec3::new(0.5, 0.5, GROUND_REACH + 0.5);
        let area: collision::WorldBox = (lo - room, hi + room);
        let (ground, things) = self.ground_and_things(area);
        let [ground, things] =
            [&ground, &things].map(|t| crate::navgen::Ground::new(t, area.0.truncate(), area.1.truncate(), 0.5));
        let at = |p: &Vec3| ground.at(*p, GROUND_REACH).or_else(|| things.at(*p, GROUND_REACH)).map(|(z, _)| z);
        points.iter().map(|p| at(p).map(|z| p.truncate().extend(z))).collect()
    }

    /// Puts vertices on the collision under (or over) them: one step. The
    /// ones with none within 5 m stay, and are counted.
    pub fn drop_vertices(&mut self, vertices: &[VertexRef]) -> Result<(Moved, usize), String> {
        for v in vertices {
            self.open_navmesh(v.navmesh)?;
        }
        let free = self.movable_vertices(vertices);
        let points: Vec<Vec3> = free.iter().map(|(_, p)| *p).collect();
        let found = self.on_collision(&points);
        let without = found.iter().filter(|f| f.is_none()).count();
        let moves: Vec<(VertexRef, Vec3)> = free.iter().zip(found).filter_map(|((v, _), to)| Some((*v, to?))).collect();
        let mut done = self.move_vertices("Navmesh onto the ground", &moves)?;
        done.fixed = vertices.len() - free.len();
        Ok((done, without))
    }
}

/// The moves by navmesh.
fn by_navmesh(moves: &[(VertexRef, Vec3)]) -> Vec<(u32, Vec<(u32, Vec3)>)> {
    let mut map: HashMap<u32, Vec<(u32, Vec3)>> = HashMap::new();
    for (v, p) in moves {
        map.entry(v.navmesh).or_default().push((v.index, *p));
    }
    let mut out: Vec<_> = map.into_iter().collect();
    out.sort_by_key(|(n, _)| *n);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f32, s: f32) -> Vec<Vec3> {
        vec![Vec3::new(x, 0.0, 0.0), Vec3::new(x + s, 0.0, 0.0), Vec3::new(x + s, s, 0.0), Vec3::new(x, s, 0.0)]
    }

    #[test]
    fn normals_on_the_spiral() {
        assert_eq!(normal_code(Vec3::Z), 0);
        // The medians of the game's polygons with these codes.
        let at = |az: f32, z: f32| {
            let r = (1.0 - z * z).sqrt();
            let (s, c) = az.to_radians().sin_cos();
            Vec3::new(r * c, r * s, z)
        };
        assert_eq!(normal_code(at(270.4, 0.859)), 36);
        assert_eq!(normal_code(at(180.3, 0.718)), 72);
        assert_eq!(normal_code(at(90.8, 0.576)), 108);
    }

    #[test]
    fn shapes() {
        let (a, n) = shape(&square(-5600.0, 3.0));
        assert!((a - 9.0).abs() < 0.01 && n.z > 0.999);
        let steep: Vec<Vec3> = square(0.0, 3.0).into_iter().map(|p| p + Vec3::Z * p.x).collect();
        assert!((degrees(shape(&steep).1) - 45.0).abs() < 0.01);
        let flat: Vec<Vec2> = square(0.0, 4.0).iter().map(|p| p.truncate()).collect();
        assert_eq!(concavity(&flat), 0.0);
        // The third corner pulled 1 m over the diagonal.
        let mut dented = flat.clone();
        dented[2] = Vec2::splat(2.0 - 0.5f32.sqrt());
        assert!((concavity(&dented) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_links_end_stays_on_its_polygon() {
        let before = square(0.0, 4.0);
        // Up: the end goes up with it, and keeps its height over it.
        let up: Vec<Vec3> = before.iter().map(|p| *p + Vec3::Z).collect();
        assert!((carried(Vec3::new(1.0, 2.0, 0.1), &before, &up) - Vec3::new(1.0, 2.0, 1.1)).length() < 1e-4);
        // A side in: an end still inside stays, one left outside comes along.
        let mut narrow = before.clone();
        (narrow[1].x, narrow[2].x) = (2.0, 2.0);
        assert_eq!(carried(Vec3::new(1.0, 2.0, 0.0), &before, &narrow), Vec3::new(1.0, 2.0, 0.0));
        assert!((carried(Vec3::new(3.0, 1.0, 0.0), &before, &narrow) - Vec3::new(1.5, 1.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn a_move_stops_before_a_polygon_folds() {
        let corners = square(0.0, 4.0).into_iter().enumerate();
        let corners: Vec<(Vec2, Option<usize>)> = corners.map(|(i, p)| (p.truncate(), (i == 2).then_some(0))).collect();
        let around = Around { corners, concave: CONCAVE, shortest: SHORTEST, smallest: SMALLEST };
        let reach = Reach { around: vec![around], cells: vec![(Vec2::splat(-10.0), Vec2::splat(10.0))] };
        let from = [Vec3::new(4.0, 4.0, 0.0)];
        assert_eq!(reach.part(&from, &[Vec3::new(5.0, 6.0, 3.0)]), 1.0);
        // Over the diagonal: up to it and 5 cm more.
        let t = reach.part(&from, &[Vec3::ZERO]);
        let at = from[0].lerp(Vec3::ZERO, t).truncate();
        assert!((Vec2::splat(2.0).distance(at) - CONCAVE).abs() < 0.01, "{at}");
        // Out of the cell.
        let t = reach.part(&from, &[Vec3::new(16.0, 4.0, 0.0)]);
        assert!((t - 0.5).abs() < 0.01);
        // Straight up is free.
        assert_eq!(reach.part(&from, &[Vec3::new(4.0, 4.0, 90.0)]), 1.0);
    }
}
