//! Ambient mask volumes for interiors that have none.
//!
//! The game darkens the sky's light and reflections inside a building with
//! "ambient mask volumes": boxes, listed in an `amv_zone_<n>.ymt`, each with
//! two 3D textures (in `amv_zone_<n>.ytd`, named `<uuid>_0` and `<uuid>_1`)
//! holding, for every cell of the box, how much of the sky is seen from there
//! in six directions. An interior without one is lit as if it stood in the
//! open, and its metals, which then reflect a sky that isn't drawn indoors,
//! come out black.
//!
//! This bakes one: rays from every cell against the interior's own geometry,
//! the fraction that get out above the horizon being what the cell sees of
//! the sky. What gets out of it may still meet the other interiors beside it
//! (a cellar's stairs lead into the church, not outdoors), or the ground over
//! a cave: the game's caves see nothing at all of the sky, and their time
//! cycles count on it, letting the exposure go up until what's left shows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use glam::{EulerRot, Mat4, Quat, Vec3};
use rayon::prelude::*;
use rf_formats::formats::XmlContext;
use rf_formats::formats::databag::{DataBag, Value};
use rf_formats::formats::dds::TextureFormat;
use rf_formats::formats::meta::Meta;
use rf_formats::formats::pso::{PsoFile, pso_schema};
use rf_formats::formats::ydr::{self, DrawableBase, semantic};
use rf_formats::formats::ytd::{
    ShaderResourceView, Texture, TextureBase, TextureDictionary, block_count, block_stride, dimension,
    from_engine_format, srv_dimension, tile_mode,
};
use rf_formats::hash::{HashIndex, joaat};
use rf_formats::rsc8::{BlockMap, Rsc8Writer};

use crate::bake_cache::{self, Key};
use crate::interior::{self, Lighting};
use crate::lod;
use crate::placement::{Placement, is_mlo_instance};
use crate::progress::Progress;

/// The zone file's root class, `AMV__CAMVolumeListSaveData`.
const ZONE_CLASS: u32 = 0x8A2D_8245;
/// The class of a zone's items (its name isn't known).
const ITEM_CLASS: u32 = 0x2395_C18C;
/// The highest zone number the game has of its own (`amv_zone_0` to `182`).
pub const LAST_GAME_ZONE: u32 = 182;

/// The six directions a cell's values are for, in the volume's own axes.
pub const DIRECTIONS: [Vec3; 6] = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z];

/// A volume: a box turned about the vertical, cut into cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    pub centre: Vec3,
    /// Half its size along its own axes.
    pub half: Vec3,
    /// Turned by this about Z, in radians, counter-clockwise seen from above.
    pub heading: f32,
    pub cells: [u32; 3],
}

impl Volume {
    /// The volume of an interior: its box (`min` to `max`, in the interior's
    /// space: its first room's, which is the whole interior's) placed as the
    /// interior is, with cells about `cell` metres wide.
    pub fn of_interior(position: Vec3, orientation: Quat, min: Vec3, max: Vec3, cell: f32) -> Self {
        let half = (max - min) * 0.5;
        let centre = position + orientation * ((min + max) * 0.5);
        let heading = orientation.to_euler(EulerRot::ZYX).0;
        let count = |size: f32| ((size * 2.0 / cell.max(0.05)).round() as u32).clamp(2, 48);
        Self { centre, half, heading, cells: [count(half.x), count(half.y), count(half.z)] }
    }

    /// The volume's space (the box being -half to half) to the world.
    pub fn to_world(&self) -> Mat4 {
        Mat4::from_rotation_translation(Quat::from_rotation_z(self.heading), self.centre)
    }

    /// The box around it in the world.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let to_world = self.to_world();
        (0..8).fold((Vec3::MAX, Vec3::MIN), |(lo, hi), k| {
            let side = |bit: u32| if k >> bit & 1 == 1 { 1.0 } else { -1.0 };
            let p = to_world.transform_point3(self.half * Vec3::new(side(0), side(1), side(2)));
            (lo.min(p), hi.max(p))
        })
    }

    /// A cell's centre, in the volume's space.
    fn cell_centre(&self, x: u32, y: u32, z: u32) -> Vec3 {
        let at = |i: u32, n: u32, half: f32| ((i as f32 + 0.5) / n as f32 * 2.0 - 1.0) * half;
        Vec3::new(
            at(x, self.cells[0], self.half.x),
            at(y, self.cells[1], self.half.y),
            at(z, self.cells[2], self.half.z),
        )
    }
}

/// Triangles to cast rays against, in a tree of boxes.
pub struct Mesh {
    triangles: Vec<[Vec3; 3]>,
    /// Where each triangle was in the list the mesh was made from.
    ids: Vec<u32>,
    nodes: Vec<Node>,
}

struct Node {
    min: Vec3,
    max: Vec3,
    /// A leaf's triangles are `start..start + count`; a branch (`count` 0)
    /// has its children at `start` and `start + 1`.
    start: u32,
    count: u32,
}

impl Mesh {
    pub fn new(triangles: Vec<[Vec3; 3]>) -> Self {
        let mut triangles: Vec<([Vec3; 3], u32)> = triangles
            .into_iter()
            .enumerate()
            .filter(|(_, t)| t.iter().all(|p| p.is_finite()))
            .map(|(i, t)| (t, i as u32))
            .collect();
        let mut nodes = Vec::new();
        if !triangles.is_empty() {
            nodes.push(Node { min: Vec3::ZERO, max: Vec3::ZERO, start: 0, count: triangles.len() as u32 });
            let mut pending = vec![0usize];
            while let Some(n) = pending.pop() {
                let (start, count) = (nodes[n].start as usize, nodes[n].count as usize);
                let slice = &mut triangles[start..start + count];
                let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
                let (mut cmin, mut cmax) = (Vec3::MAX, Vec3::MIN);
                for (t, _) in slice.iter() {
                    for p in t {
                        min = min.min(*p);
                        max = max.max(*p);
                    }
                    let c = (t[0] + t[1] + t[2]) / 3.0;
                    cmin = cmin.min(c);
                    cmax = cmax.max(c);
                }
                nodes[n].min = min;
                nodes[n].max = max;
                let size = cmax - cmin;
                let axis = if size.x >= size.y && size.x >= size.z {
                    0
                } else if size.y >= size.z {
                    1
                } else {
                    2
                };
                if count <= 4 || size[axis] <= 0.0 {
                    continue;
                }
                let mid = count / 2;
                let key = |t: &([Vec3; 3], u32)| t.0[0][axis] + t.0[1][axis] + t.0[2][axis];
                slice.select_nth_unstable_by(mid, |a, b| key(a).total_cmp(&key(b)));
                let child = nodes.len();
                nodes.push(Node { min, max, start: start as u32, count: mid as u32 });
                nodes.push(Node { min, max, start: (start + mid) as u32, count: (count - mid) as u32 });
                nodes[n].start = child as u32;
                nodes[n].count = 0;
                pending.push(child);
                pending.push(child + 1);
            }
        }
        let ids = triangles.iter().map(|t| t.1).collect();
        Self { triangles: triangles.into_iter().map(|t| t.0).collect(), ids, nodes }
    }

    /// The nearest thing hit from `origin` along `dir` within `reach`: how far,
    /// and which triangle (its place in the list the mesh was made from).
    pub fn nearest(&self, origin: Vec3, dir: Vec3, reach: f32) -> Option<(f32, u32)> {
        self.first(origin, dir, reach).map(|(d, i)| (d, self.ids[i]))
    }

    /// Whether the nearest thing hit within `reach` is seen from its front.
    fn faces(&self, origin: Vec3, dir: Vec3, reach: f32) -> Option<bool> {
        let (_, i) = self.first(origin, dir, reach)?;
        let t = &self.triangles[i];
        Some((t[1] - t[0]).cross(t[2] - t[0]).dot(dir) < 0.0)
    }

    /// The nearest triangle hit, by its place in the tree's order.
    fn first(&self, origin: Vec3, dir: Vec3, reach: f32) -> Option<(f32, usize)> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv = dir.recip();
        let mut best: Option<(f32, usize)> = None;
        let mut stack = [0u32; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = &self.nodes[stack[top] as usize];
            let limit = best.map_or(reach, |b| b.0);
            let (a, b) = ((node.min - origin) * inv, (node.max - origin) * inv);
            let (near, far) = (a.min(b).max_element().max(0.0), a.max(b).min_element().min(limit));
            if near > far {
                continue;
            }
            if node.count == 0 {
                if top + 2 <= stack.len() {
                    stack[top] = node.start;
                    stack[top + 1] = node.start + 1;
                    top += 2;
                }
                continue;
            }
            for i in node.start as usize..(node.start + node.count) as usize {
                if let Some(d) = hit(origin, dir, &self.triangles[i])
                    && d < best.map_or(reach, |b| b.0)
                {
                    best = Some((d, i));
                }
            }
        }
        best
    }

    pub fn len(&self) -> usize {
        self.triangles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// Whether anything is hit within `reach` of `origin` along `dir` (either
    /// side of a triangle counts).
    pub fn blocked(&self, origin: Vec3, dir: Vec3, reach: f32) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let inv = dir.recip();
        let mut stack = [0u32; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = &self.nodes[stack[top] as usize];
            let (a, b) = ((node.min - origin) * inv, (node.max - origin) * inv);
            let (near, far) = (a.min(b).max_element().max(0.0), a.max(b).min_element().min(reach));
            // Not `near > far`: a ray along a box's face has NaNs here, and is let through.
            if near > far {
                continue;
            }
            if node.count == 0 {
                if top + 2 <= stack.len() {
                    stack[top] = node.start;
                    stack[top + 1] = node.start + 1;
                    top += 2;
                }
                continue;
            }
            let tris = &self.triangles[node.start as usize..(node.start + node.count) as usize];
            if tris.iter().any(|t| hit(origin, dir, t).is_some_and(|d| d < reach)) {
                return true;
            }
        }
        false
    }
}

/// Where along the ray it meets the triangle, from either side.
fn hit(origin: Vec3, dir: Vec3, t: &[Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let s = origin - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let d = e2.dot(q) * inv;
    (d > 1e-4).then_some(d)
}

/// A drawable's triangles (its highest level of detail), through `to`, onto
/// `out`. Glass and decals are left out: light goes through them.
pub fn drawable_triangles(d: &DrawableBase, to: Mat4, out: &mut Vec<[Vec3; 3]>) {
    let Some(lod) = d.lods.iter().flatten().next() else { return };
    for g in lod.models().flat_map(|m| m.geometries()) {
        let shader = g.name.as_deref().unwrap_or_default();
        if shader.contains("glass") || shader.contains("decal") {
            continue;
        }
        let Some(indices) = g.indices() else { continue };
        let Some(element) = (0..g.layout.element_count()).find(|e| g.layout.semantic(*e) == semantic::POSITION) else {
            continue;
        };
        let positions: Vec<Vec3> = (0..g.vertex_count())
            .map(|v| g.vertex_value(v, element).map_or(Vec3::NAN, |p| to.transform_point3(Vec3::new(p[0], p[1], p[2]))))
            .collect();
        for t in indices.as_chunks::<3>().0 {
            let corner = |i: u16| positions.get(i as usize).copied().unwrap_or(Vec3::NAN);
            out.push([corner(t[0]), corner(t[1]), corner(t[2])]);
        }
    }
}

/// How a volume is baked.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Rays cast from a cell for each of its six directions.
    pub rays: u32,
    /// How far a ray goes before it counts as having reached the sky.
    pub reach: f32,
    /// How much of the light a cell gets comes back to it off the walls, from
    /// every side: what the game's own volumes have of it (their cells see a
    /// little of the sky even downwards).
    pub bounce: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { rays: 256, reach: 60.0, bounce: 0.5 }
    }
}

/// A baked volume: for every cell (X fastest, then Y, then Z), how much of
/// the sky it sees (0 to 1) towards each of [`DIRECTIONS`].
pub struct Baked {
    pub cells: [u32; 3],
    pub values: Vec<[f32; 6]>,
}

/// Bakes `volume` against `mesh` (in the world's space).
///
/// The box holds cells that aren't in the interior: above its roof, under its
/// floor, beyond its walls. They see the sky, and the game blends each cell
/// with its neighbours: left as they are they light the ceiling and the walls
/// in bands, a layer of cells each. So they take what the cells indoors next
/// to them have instead.
///
/// `ground` is what's around it outdoors that hides the sky, the terrain: it
/// makes nothing indoors, and a ray is followed much further against it.
///
/// Asked to stop, it ends soon with cells that mean nothing.
pub fn bake(volume: &Volume, mesh: &Mesh, ground: &Mesh, settings: &Settings, progress: &Progress) -> Baked {
    let [nx, ny, nz] = volume.cells;
    let to_world = volume.to_world();
    let rays = settings.rays.max(1);
    let done = AtomicUsize::new(0);
    let cells: Vec<(bool, [f32; 6])> = (0..nx * ny * nz)
        .into_par_iter()
        .map(|i| {
            if progress.stopped() {
                return (false, [0.0; 6]);
            }
            let (x, y, z) = (i % nx, i / nx % ny, i / (nx * ny));
            let origin = to_world.transform_point3(volume.cell_centre(x, y, z));
            // The same pattern of rays turned differently for each cell, so that
            // neighbouring cells don't share its bands.
            let turn = unit(i.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B);
            let seen = DIRECTIONS.map(|axis| {
                let axis = to_world.transform_vector3(axis);
                let (side, up) = axis.any_orthonormal_pair();
                let open = (0..rays)
                    .filter(|&k| {
                        // Cosine-weighted over the half of the sphere around `axis`.
                        let (u, v) = ((k as f32 + 0.5) / rays as f32, (radical_inverse(k) + turn).fract());
                        let (r, angle) = (u.sqrt(), v * std::f32::consts::TAU);
                        let dir = side * (r * angle.cos()) + up * (r * angle.sin()) + axis * (1.0 - u).sqrt();
                        // The sky is above the horizon: a ray that gets out downwards
                        // meets the ground, which isn't among the triangles.
                        dir.z > 0.0
                            && !mesh.blocked(origin, dir, settings.reach)
                            && !ground.blocked(origin, dir, GROUND_REACH)
                    })
                    .count();
                open as f32 / rays as f32
            });
            let indoors = indoors(mesh, origin, settings.reach);
            progress.of(done.fetch_add(1, Relaxed) + 1, (nx * ny * nz) as usize);
            (indoors, seen)
        })
        .collect();
    let mut values: Vec<[f32; 6]> = cells.iter().map(|c| c.1).collect();
    let indoors: Vec<bool> = cells.iter().map(|c| c.0).collect();
    spread_indoors(volume.cells, &mut values, indoors.clone());
    // The rays' noise, cell to cell.
    smooth(volume.cells, &mut values);
    if settings.bounce > 0.0 && !values.is_empty() {
        // What comes back off the walls is the same from every side: half of it
        // what the cells around have, spread wide, and half what the rooms around
        // have, which is what reaches under the roof and into the corners that
        // see no window; but not down a mine.
        let mut around: Vec<[f32; 6]> = values.iter().map(|v| [v.iter().sum::<f32>() / 6.0; 6]).collect();
        let cell = (volume.half * 2.0 / Vec3::new(nx as f32, ny as f32, nz as f32)).element_sum() / 3.0;
        let mut rooms = around.clone();
        through_rooms(volume.cells, &mut rooms, &indoors, (ROOMS / cell.max(0.1)).powi(2) as usize);
        spread_indoors(volume.cells, &mut rooms, indoors);
        for _ in 0..6 {
            smooth(volume.cells, &mut around);
        }
        for ((v, a), room) in values.iter_mut().zip(&around).zip(&rooms) {
            let back = settings.bounce * 0.5 * (a[0] + room[0]);
            *v = v.map(|seen| (seen + back).min(1.0));
        }
    }
    Baked { cells: volume.cells, values }
}

/// How far from a volume another interior's walls are in its light's way, and
/// how far around it the terrain is.
const BESIDE: f32 = 60.0;
const AROUND: Vec3 = Vec3::new(250.0, 250.0, 300.0);
/// How far the ground is looked for over a cell.
pub const GROUND_REACH: f32 = 400.0;

/// Whether a point is inside the building: with something over it and
/// something under it, and not behind the walls: between a cave's chambers, in
/// the rock, there's a chamber over and one under, but what's seen of them is
/// their back. (A little off the vertical too, so that a gap between two
/// boards doesn't count as the sky.)
pub(crate) fn indoors(mesh: &Mesh, at: Vec3, reach: f32) -> bool {
    let lean = [Vec3::ZERO, Vec3::new(0.08, 0.0, 0.0), Vec3::new(-0.04, 0.07, 0.0), Vec3::new(-0.04, -0.07, 0.0)];
    let covered = |way: Vec3| lean.iter().filter(|l| mesh.blocked(at, (way + **l).normalize(), reach)).count() >= 3;
    covered(Vec3::Z) && covered(Vec3::NEG_Z) && !behind(mesh, at, reach)
}

/// Whether most of what's seen from a point, all around, is seen from behind.
fn behind(mesh: &Mesh, at: Vec3, reach: f32) -> bool {
    const RAYS: u32 = 48;
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    let seen = (0..RAYS).filter_map(|k| {
        let z = 1.0 - (2 * k + 1) as f32 / RAYS as f32;
        let (sin, cos) = (k as f32 * golden).sin_cos();
        let r = (1.0 - z * z).sqrt();
        mesh.faces(at, Vec3::new(r * cos, r * sin, z), reach)
    });
    let (front, back) = seen.fold((0, 0), |(f, b), front| if front { (f + 1, b) } else { (f, b + 1) });
    back > front
}

/// The six cells next to cell `i`.
fn neighbours(cells: [u32; 3], i: usize) -> impl Iterator<Item = usize> {
    let [nx, ny, nz] = cells.map(|n| n as usize);
    let (x, y, z) = (i % nx, i / nx % ny, i / (nx * ny));
    let at = move |x: usize, y: usize, z: usize| x + nx * (y + ny * z);
    [
        (x > 0).then(|| at(x - 1, y, z)),
        (x + 1 < nx).then(|| at(x + 1, y, z)),
        (y > 0).then(|| at(x, y - 1, z)),
        (y + 1 < ny).then(|| at(x, y + 1, z)),
        (z > 0).then(|| at(x, y, z - 1)),
        (z + 1 < nz).then(|| at(x, y, z + 1)),
    ]
    .into_iter()
    .flatten()
}

/// Gives every cell that isn't indoors the mean of its neighbours that are,
/// then those next to them, and so on outwards. With no cell indoors (the
/// models don't close anything) they stay as they are.
fn spread_indoors(cells: [u32; 3], values: &mut [[f32; 6]], mut known: Vec<bool>) {
    if !known.contains(&true) {
        return;
    }
    while known.contains(&false) {
        let filled: Vec<(usize, [f32; 6])> = (0..values.len())
            .filter(|i| !known[*i])
            .filter_map(|i| {
                let (mut sum, mut n) = ([0.0f32; 6], 0.0f32);
                for j in neighbours(cells, i).filter(|j| known[*j]) {
                    sum = std::array::from_fn(|d| sum[d] + values[j][d]);
                    n += 1.0;
                }
                (n > 0.0).then(|| (i, sum.map(|s| s / n)))
            })
            .collect();
        if filled.is_empty() {
            break;
        }
        for (i, v) in filled {
            values[i] = v;
            known[i] = true;
        }
    }
}

/// How far light gets from room to room, off the walls, in metres.
const ROOMS: f32 = 8.0;

/// Spreads the cells indoors into one another, `steps` times: from each to
/// those next to it, so through the doors and not the walls.
fn through_rooms(cells: [u32; 3], values: &mut Vec<[f32; 6]>, indoors: &[bool], steps: usize) {
    for _ in 0..steps.min(400) {
        *values = (0..values.len())
            .into_par_iter()
            .map(|i| {
                let (mut sum, mut n) = (0.0, 0.0);
                for j in neighbours(cells, i).filter(|j| indoors[i] && indoors[*j]) {
                    sum += values[j][0];
                    n += 1.0;
                }
                if n > 0.0 { [0.25 * values[i][0] + 0.75 * sum / n; 6] } else { values[i] }
            })
            .collect();
    }
}

/// Each cell a half itself and a half its neighbours along X, then Y, then Z
/// (at an end, where there is one neighbour, it counts twice).
fn smooth(cells: [u32; 3], values: &mut [[f32; 6]]) {
    let [nx, ny, nz] = cells.map(|n| n as usize);
    for (step, n) in [(1, nx), (nx, ny), (nx * ny, nz)] {
        if n < 2 {
            continue;
        }
        let before = values.to_vec();
        for (i, v) in values.iter_mut().enumerate() {
            let along = i / step % n;
            let back = if along > 0 { i - step } else { i + step };
            let ahead = if along + 1 < n { i + step } else { i - step };
            *v = std::array::from_fn(|d| 0.5 * before[i][d] + 0.25 * (before[back][d] + before[ahead][d]));
        }
    }
}

/// The bits of `i` mirrored about the binary point: 1 is 0.5, 2 is 0.25...
fn radical_inverse(i: u32) -> f32 {
    i.reverse_bits() as f32 / 4_294_967_296.0
}

/// A number from 0 to 1 out of a hash.
fn unit(mut h: u32) -> f32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_216.0
}

/// Where each texture's red, green and blue come from: an index into
/// [`DIRECTIONS`]. As the game's own volumes have them (a bake of Tumbleweed's
/// saloon lines up with the game's this way and no other): +X, -X and +Y in
/// the first texture, -Y, up and down in the second.
const CHANNELS: [[usize; 3]; 2] = [[0, 1, 2], [3, 4, 5]];

impl Baked {
    /// As kept between exports ([`bake_cache`]): the cells, then the values.
    fn pack(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.values.len() * 24);
        for n in self.cells {
            out.extend_from_slice(&n.to_le_bytes());
        }
        for v in self.values.iter().flatten() {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    /// What [`Self::pack`] made; `None` if it isn't whole.
    fn unpack(data: &[u8]) -> Option<Self> {
        let (cells, rest) = data.split_first_chunk::<12>()?;
        let cells: [u32; 3] = std::array::from_fn(|i| u32::from_le_bytes(cells[4 * i..4 * i + 4].try_into().unwrap()));
        let count = cells.iter().try_fold(1usize, |n, c| n.checked_mul(*c as usize))?;
        if rest.len() != count.checked_mul(24)? {
            return None;
        }
        let floats: Vec<f32> = rest.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        Some(Self { cells, values: floats.as_chunks::<6>().0.to_vec() })
    }

    /// The volume's two textures, `<uuid>_0` and `<uuid>_1`, as the game
    /// stores them: 3D, a slice a layer of cells going up.
    pub fn textures(&self, uuid: u64) -> [Texture; 2] {
        let [nx, ny, nz] = self.cells;
        [0, 1].map(|t| {
            let mut data = Vec::with_capacity(self.values.len() * 4);
            for z in 0..nz {
                for y in 0..ny {
                    for x in 0..nx {
                        let cell = &self.values[(x + nx * (y + ny * z)) as usize];
                        let [r, g, b] = CHANNELS[t].map(|d| cell[d]);
                        data.extend_from_slice(&pack_r11g11b10(r, g, b).to_le_bytes());
                    }
                }
            }
            volume_texture(format!("{uuid}_{t}"), nx as u16, ny as u16, nz as u16, data)
        })
    }
}

/// A 3D `R11G11B10_FLOAT` texture as the game's volumes are.
fn volume_texture(name: String, width: u16, height: u16, depth: u16, data: Vec<u8>) -> Texture {
    const FLAGS: u32 = 0x1800_8002;
    let format = TextureFormat::R11G11B10F;
    let file_format = from_engine_format(format);
    let base = TextureBase {
        name: Some(name),
        format,
        width,
        height,
        depth,
        mip_levels: 1,
        dimension: dimension::TEXTURE_3D,
        tile_mode: tile_mode::STANDARD,
        flags: FLAGS,
        file_format,
        block_stride: block_stride(file_format),
        block_count: block_count(file_format, width, height, depth, 1, FLAGS),
        data: Some(data),
        ..Default::default()
    };
    let srv = ShaderResourceView { dimension: srv_dimension::TEXTURE_3D, ..Default::default() };
    Texture { base, srv, ..Default::default() }
}

/// Three floats in 32 bits: red and green with 11 bits (6 of mantissa, 5 of
/// exponent), blue with 10 (5 and 5), none with a sign.
pub fn pack_r11g11b10(r: f32, g: f32, b: f32) -> u32 {
    small_float(r, 6) | small_float(g, 6) << 11 | small_float(b, 5) << 22
}

/// `v` as a float with no sign, 5 bits of exponent and `bits` of mantissa.
fn small_float(v: f32, bits: u32) -> u32 {
    if v.is_nan() || v <= 0.0 {
        return 0;
    }
    let top = (1 << bits) - 1;
    // The largest one there is (the exponent of all ones being infinity).
    if v >= 65024.0 {
        return 30 << bits | top;
    }
    let raw = v.to_bits();
    let exponent = (raw >> 23) as i32 - 127 + 15;
    let mantissa = raw & 0x7F_FFFF;
    let shift = 23 - bits;
    if exponent <= 0 {
        // Too small for an exponent: counted in steps of 2^-14 / 2^bits.
        let steps = (v * (1u32 << (14 + bits)) as f32).round() as u32;
        return steps.min(1 << bits);
    }
    // Rounded to the nearest; a mantissa that overflows carries into the exponent.
    ((exponent as u32) << bits | mantissa >> shift) + (mantissa >> (shift - 1) & 1)
}

/// The item of a zone file for a baked volume of an interior.
pub fn zone_item(volume: &Volume, uuid: u64) -> Option<DataBag> {
    let mut item = pso_schema().schema.create(ITEM_CLASS)?;
    item.set_bool("enabled", true);
    item.set_vec3("position", volume.centre.into());
    // Only the first number is used: the heading, in degrees, clockwise.
    item.set_vec3("rotation", [-volume.heading.to_degrees(), 0.0, 0.0]);
    item.set_vec3("scale", volume.half.into());
    item.set_vec3("falloffScaleMin", [1.0; 3]);
    item.set_vec3("falloffScaleMax", [1.1; 3]);
    item.set_f32("falloffPower", 1.0);
    item.set_f32("distance", -1.0);
    item.set_i32("cellCountX", volume.cells[0] as i32);
    item.set_i32("cellCountY", volume.cells[1] as i32);
    item.set_i32("cellCountZ", volume.cells[2] as i32);
    for plane in ["clipPlane0", "clipPlane1", "clipPlane2", "clipPlane3"] {
        item.set_vec4(plane, [0.0, 0.0, 0.0, 1.0]);
    }
    for blend in ["clipPlaneBlend0", "clipPlaneBlend1", "clipPlaneBlend2", "clipPlaneBlend3"] {
        item.set_f32(blend, 1.0);
    }
    // BM_Lerp.
    item.set_enum_value("blendingMode", 1);
    item.set_bool("natural", true);
    item.set_bool("interior", true);
    item.set_u64("uuid", uuid);
    Some(item)
}

/// The name of zone `number`'s files, without the extension.
pub fn zone_name(number: u32) -> String {
    format!("amv_zone_{number}")
}

/// A zone file (`amv_zone_<number>.ymt`) with these items.
pub fn zone_file(number: u32, items: Vec<DataBag>) -> rf_formats::Result<Vec<u8>> {
    let mut root = pso_schema()
        .schema
        .create(ZONE_CLASS)
        .ok_or_else(|| rf_formats::Error::Format("no schema for an ambient mask volume zone".into()))?;
    root.set_object("amvList", Some(Value::Bags(items.into_iter().map(Some).collect())));
    root.set_hash("txdName", joaat(&zone_name(number)));
    Ok(PsoFile::from_root(&root)?.write())
}

/// A zone's texture dictionary (`amv_zone_<number>.ytd`).
pub fn zone_textures(textures: Vec<Texture>) -> Vec<u8> {
    let mut dictionary = TextureDictionary::build(textures);
    dictionary.block_map = Some(BlockMap::default());
    let mut w = Rsc8Writer::new();
    dictionary.write(&mut w);
    w.build(2)
}

/// The first zone number after the game's own, which is what a zone made here
/// gets unless told otherwise. The game only loads the numbers that follow its
/// own with none missing (it loads 183, not 212 with nothing in between): two
/// resources on a server take 183 and 184, not the same one.
pub const FIRST_FREE_ZONE: u32 = LAST_GAME_ZONE + 1;

/// The uuid of an interior's `index`th volume: its textures' name.
pub fn uuid_for(interior: u32, index: u32) -> u64 {
    (interior as u64) << 32 | (index as u64 + 1)
}

/// The model files (ydr) among `paths`, by the hash of their name: what an
/// archetype of the same name is drawn with.
pub fn model_files(paths: impl IntoIterator<Item = PathBuf>) -> HashMap<u32, PathBuf> {
    let mut files = HashMap::new();
    for path in paths {
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ydr"))
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            files.insert(joaat(&stem.to_ascii_lowercase()), path);
        }
    }
    files
}

/// Whether a model isn't what's seen of the interior: the stand-ins drawn only
/// into shadows or reflections (so flagged, or so named: the shadow ones have
/// no flag of their own), which are closed where the interior is open.
pub(crate) fn is_proxy(path: &Path, flags: u32) -> bool {
    const ONLY_IN_A_PASS: u32 = 0x2A00_0000;
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    flags & ONLY_IN_A_PASS != 0
        || ["shadowproxy", "shadow_proxy", "ref_proxy", "refproxy", "lightbox"].iter().any(|p| name.contains(p))
}

/// What gives the terrain's triangles around a box of the world.
pub type GroundOf<'a> = dyn Fn(Vec3, Vec3) -> Vec<[Vec3; 3]> + 'a;

/// Triangles in the world's space, and the models they are of with how many each gave.
pub type Occluders = (Vec<[Vec3; 3]>, Vec<(PathBuf, usize)>);

/// An interior of a ytyp and the entity of a ymap that places it.
#[derive(Clone, Copy)]
pub struct Placed<'a> {
    pub mlo: &'a DataBag,
    pub map: &'a DataBag,
    pub instance: &'a DataBag,
}

impl Placed<'_> {
    /// The hash of the interior's name.
    pub fn name(&self) -> u32 {
        self.mlo.hash("name")
    }

    /// The volume around the whole of it (its first room's box), with cells
    /// about `cell` metres wide.
    pub fn volume(&self, cell: f32) -> Option<Volume> {
        let whole = self.mlo.bags("rooms")?.iter().flatten().next()?;
        let (min, max) = (Vec3::from(whole.vec3("bbMin")), Vec3::from(whole.vec3("bbMax")));
        let placed = Placement::of_entity(self.instance);
        ((max - min).min_element() > 0.0)
            .then(|| Volume::of_interior(placed.position, placed.orientation, min, max, cell))
    }

    /// What blocks the light in and around it, in the world's space: the
    /// models in `files` of its own entities and of the entities its ymap has
    /// around it (the building it is in). With each model used, its triangles.
    pub fn occluders(&self, files: &HashMap<u32, PathBuf>, hashes: &HashIndex) -> Result<Occluders, String> {
        let placed = Placement::of_entity(self.instance);
        let to_world = Mat4::from_rotation_translation(placed.orientation, placed.position);
        let cx = XmlContext { hashes, folder: None };
        let (mut triangles, mut used) = (Vec::new(), Vec::new());
        let inside = lod::entities(self.mlo).iter().flatten().map(|d| (d, to_world));
        let around =
            lod::entities(self.map).iter().flatten().filter(|e| !is_mlo_instance(e)).map(|d| (d, Mat4::IDENTITY));
        for (def, parent) in inside.chain(around) {
            let Some(path) = files.get(&def.hash("archetypeName")) else { continue };
            if is_proxy(path, def.u32("flags")) {
                continue;
            }
            let read = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
            let data = std::fs::read(path).map_err(|e| read(&e))?;
            let drawable = ydr::read(&data, &cx).map_err(|e| read(&e))?;
            let before = triangles.len();
            drawable_triangles(&drawable.base, parent * Placement::of_entity(def).matrix(), &mut triangles);
            used.push((path.clone(), triangles.len() - before));
        }
        Ok((triangles, used))
    }
}

/// The interiors of `ytyps` that `maps` place, each with the first entity
/// that places it.
pub fn placed<'a>(ytyps: &'a [DataBag], maps: &'a [DataBag]) -> Vec<Placed<'a>> {
    let mlos =
        ytyps.iter().flat_map(|y| interior::archetypes(y).iter().flatten()).filter(|a| a.bags("rooms").is_some());
    mlos.filter_map(|mlo| {
        let places = |e: &&DataBag| is_mlo_instance(e) && e.hash("archetypeName") == mlo.hash("name");
        maps.iter().find_map(|map| {
            let instance = lod::entities(map).iter().flatten().find(places)?;
            Some(Placed { mlo, map, instance })
        })
    })
    .collect()
}

/// A zone's two files.
pub struct ZoneFiles {
    pub number: u32,
    /// `amv_zone_<number>.ymt`.
    pub ymt: Vec<u8>,
    /// `amv_zone_<number>.ytd`.
    pub ytd: Vec<u8>,
}

/// What was baked for a project.
#[derive(Default)]
pub struct ProjectBake {
    /// The zone with the volumes, if any was baked.
    pub zone: Option<ZoneFiles>,
    /// How many interiors have a volume in it.
    pub volumes: usize,
    /// How many rooms got a reflection probe.
    pub probes: usize,
    /// The ytyps probes were put in the rooms of: the project's file, and what
    /// goes out in its place.
    pub ytyps: Vec<(PathBuf, Vec<u8>)>,
    /// The probes' texture dictionaries, by file name.
    pub textures: Vec<(String, Vec<u8>)>,
    /// Interiors left without a volume or a probe, and why; what else an
    /// interior's lighting lacks.
    pub notes: Vec<String>,
    /// How many of the bakes (a room's probe, an interior's volume) were the
    /// same as an export's before, and taken from the bakes kept.
    pub reused: usize,
}

/// What [`Lighting`] found, in words.
pub fn lighting_notes(name: &str, l: &Lighting) -> Vec<String> {
    let mut notes = Vec::new();
    if !l.no_time_cycle.is_empty() {
        notes.push(format!("{name}: no time cycle (lit as outdoors) in {}", l.no_time_cycle.join(", ")));
    }
    if !l.no_probe.is_empty() {
        notes.push(format!("{name}: no reflection probe (nothing for metals to reflect) in {}", l.no_probe.join(", ")));
    }
    if l.unflagged > 0 {
        notes.push(format!(
            "{name}: {} of {} entities have neither of the flags the game's interior entities have ({})",
            l.unflagged,
            l.entities,
            interior::USUAL_ENTITY_FLAGS
        ));
    }
    notes
}

/// How wide an interior's cells are, in metres.
const CELL: f32 = 0.5;
/// How long a probe takes to draw, in a volume's cells.
const PROBE_WORK: f32 = 130_000.0;

/// What a bake has to do, to tell how far it is.
struct Work {
    whole: f32,
    done: f32,
}

impl Work {
    fn new(cells: f32, probes: usize) -> Self {
        Self { whole: (cells + probes as f32 * PROBE_WORK).max(1.0), done: 0.0 }
    }

    /// The next thing, and how much of it there is.
    fn step(&mut self, progress: &Progress, text: String, work: f32) {
        let from = self.done / self.whole;
        self.done += work;
        progress.step(text, from, self.done / self.whole);
    }
}

/// What a project's interiors need to be lit as the game's own are, for each
/// interior its ytyps have and its ymaps place, from its models:
///
/// - reflection probes, for an interior with none in any room: one a room,
///   their textures, and its ytyp with the probes in its rooms;
/// - a volume in zone `number`, unless the project has a zone of its own
///   among its files (it has seen to it): one numbered after the game's,
///   since a game zone edited (0 to [`LAST_GAME_ZONE`]) is about the game's
///   buildings.
///
/// `ground` gives the terrain's triangles around a box. What was baked before
/// from the same is taken from the bakes kept in `kept` ([`bake_cache`]), if
/// any. Asked to stop, it returns what it had so far.
pub fn bake_project(
    files: &[PathBuf],
    number: u32,
    hashes: &HashIndex,
    ground: &GroundOf,
    kept: Option<&Path>,
    progress: &Progress,
) -> ProjectBake {
    bake_cache::tidy(kept);
    let of_kind =
        |ext: &'static str| files.iter().filter(move |f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)));
    let read = |f: &PathBuf| Some((f.clone(), Meta::read(&std::fs::read(f).ok()?).ok()?.root?));
    let (paths, mut ytyps): (Vec<PathBuf>, Vec<DataBag>) = of_kind("ytyp").filter_map(read).unzip();
    let maps: Vec<DataBag> = of_kind("ymap").filter_map(read).map(|m| m.1).collect();
    let models = model_files(files.iter().cloned());
    let dictionaries: Vec<PathBuf> = of_kind("ytd").cloned().collect();
    let mut out = ProjectBake::default();

    // The probes first: what is said of an interior's lighting below is with them in.
    let mut probes: HashMap<u32, Vec<(usize, DataBag)>> = HashMap::new();
    let all = placed(&ytyps, &maps);
    let own_zone = files.iter().any(|f| crate::zones::own_number(f).is_some());
    // How long each thing takes, next to the others: of the probes, the pixels,
    // and of the volumes, the cells.
    let of_volumes: Vec<f32> = match own_zone {
        true => vec![0.0; all.len()],
        false => all.iter().map(|i| i.volume(CELL).map_or(0.0, |v| v.cells.iter().product::<u32>() as f32)).collect(),
    };
    let without = || all.iter().filter(|i| !crate::probe::has_probe(i.mlo));
    let mut work = Work::new(of_volumes.iter().sum(), without().map(|i| crate::probe::rooms(i.mlo).len()).sum());
    for interior in without() {
        let name = hashes.name(interior.name());
        if progress.stopped() {
            return out;
        }
        let mut room = |room: &str| work.step(progress, format!("Reflections of {name}: {room}"), PROBE_WORK);
        match crate::probe::bake_interior(interior, &models, &dictionaries, hashes, kept, progress, &mut room) {
            Ok(Some(baked)) => {
                probes.insert(interior.name(), baked.probes);
                out.textures.extend(baked.dictionaries);
                out.reused += baked.reused;
            }
            Ok(None) => out.notes.push(format!("{name}: no reflection probe, none of its models is in the project")),
            Err(e) => out.notes.push(format!("{name}: no reflection probe ({e})")),
        }
    }
    for (path, ytyp) in paths.iter().zip(ytyps.iter_mut()) {
        let mut changed = false;
        for mlo in interior::archetypes_mut(ytyp).into_iter().flatten().flatten() {
            if let Some(of_rooms) = probes.remove(&mlo.hash("name")) {
                let added = crate::probe::add_to_rooms(mlo, of_rooms);
                changed |= added > 0;
                out.probes += added;
            }
        }
        if changed {
            rf_formats::formats::meta::fix_sollumz_interiors(ytyp);
            match Meta::new(Some(ytyp.clone())).save() {
                Ok(data) => out.ytyps.push((path.clone(), data)),
                Err(e) => out.notes.push(format!("{}: {e}", path.display())),
            }
        }
    }

    let interiors = placed(&ytyps, &maps);
    let (mut items, mut textures) = (Vec::new(), Vec::new());
    // Each one's models: they're in the way of the light of the ones beside too.
    let shells: Vec<Result<Vec<[Vec3; 3]>, String>> = match own_zone {
        true => Vec::new(),
        false => interiors.iter().map(|i| i.occluders(&models, hashes).map(|(t, _)| t)).collect(),
    };
    for (index, interior) in interiors.iter().enumerate() {
        let name = hashes.name(interior.name());
        out.notes.extend(lighting_notes(&name, &interior::lighting(interior.mlo)));
        if own_zone {
            continue;
        }
        if progress.stopped() {
            return out;
        }
        work.step(progress, format!("Daylight in {name}"), of_volumes[index]);
        let Some(volume) = interior.volume(CELL) else {
            out.notes.push(format!("{name}: no ambient mask volume, its first room has no size"));
            continue;
        };
        let mut triangles = match &shells[index] {
            Ok(triangles) if !triangles.is_empty() => triangles.clone(),
            Ok(_) => {
                out.notes.push(format!("{name}: no ambient mask volume, none of its models is in the project"));
                continue;
            }
            Err(e) => {
                out.notes.push(format!("{name}: no ambient mask volume ({e})"));
                continue;
            }
        };
        let uuid = uuid_for(interior.name(), index as u32);
        let Some(item) = zone_item(&volume, uuid) else { continue };
        let (min, max) = volume.bounds();
        let near = |t: &&[Vec3; 3]| t.iter().any(|p| p.cmpge(min - BESIDE).all() && p.cmple(max + BESIDE).all());
        for other in (0..shells.len()).filter(|o| *o != index).filter_map(|o| shells[o].as_ref().ok()) {
            triangles.extend(other.iter().filter(near));
        }
        let ground = ground(min - AROUND, max + AROUND);
        let key = {
            let mut key = Key::new("volume");
            let Volume { centre, half, heading, cells } = volume;
            key.points([&centre, &half]).floats([heading]);
            cells.iter().fold(&mut key, |k, n| k.u32(*n)).triangles(&triangles).triangles(&ground);
            key.finish()
        };
        let baked = match bake_cache::take(kept, &key).and_then(|d| Baked::unpack(&d)) {
            Some(baked) => {
                out.reused += 1;
                baked
            }
            None => {
                let baked = bake(&volume, &Mesh::new(triangles), &Mesh::new(ground), &Settings::default(), progress);
                if progress.stopped() {
                    return out;
                }
                if kept.is_some() {
                    bake_cache::keep(kept, &key, &baked.pack());
                }
                baked
            }
        };
        items.push(item);
        textures.extend(baked.textures(uuid));
    }
    if !items.is_empty() {
        let volumes = items.len();
        match zone_file(number, items) {
            Ok(ymt) => {
                out.zone = Some(ZoneFiles { number, ymt, ytd: zone_textures(textures) });
                out.volumes = volumes;
            }
            Err(e) => out.notes.push(format!("no ambient mask volume ({e})")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box open at the top, 4 m wide and deep and 3 m high, from the ground.
    fn open_box() -> Mesh {
        let (a, b, h) = (-2.0, 2.0, 3.0);
        let quad = |p: [Vec3; 4]| [[p[0], p[1], p[2]], [p[0], p[2], p[3]]];
        let v = Vec3::new;
        let mut t = Vec::new();
        t.extend(quad([v(a, a, 0.0), v(b, a, 0.0), v(b, b, 0.0), v(a, b, 0.0)]));
        t.extend(quad([v(a, a, 0.0), v(b, a, 0.0), v(b, a, h), v(a, a, h)]));
        t.extend(quad([v(a, b, 0.0), v(b, b, 0.0), v(b, b, h), v(a, b, h)]));
        t.extend(quad([v(a, a, 0.0), v(a, b, 0.0), v(a, b, h), v(a, a, h)]));
        t.extend(quad([v(b, a, 0.0), v(b, b, 0.0), v(b, b, h), v(b, a, h)]));
        Mesh::new(t)
    }

    #[test]
    fn rays_stop_at_walls_and_leave_through_openings() {
        let mesh = open_box();
        let inside = Vec3::new(0.0, 0.0, 1.0);
        assert!(mesh.blocked(inside, Vec3::X, 60.0));
        assert!(mesh.blocked(inside, Vec3::NEG_Z, 60.0));
        assert!(!mesh.blocked(inside, Vec3::Z, 60.0));
        // Not as far as the wall.
        assert!(!mesh.blocked(inside, Vec3::X, 1.5));
    }

    #[test]
    fn a_cell_sees_the_sky_only_where_it_is_open() {
        let volume =
            Volume { centre: Vec3::new(0.0, 0.0, 1.5), half: Vec3::new(1.0, 1.0, 1.2), heading: 0.0, cells: [2, 2, 4] };
        // As the rays give it: no light off the walls.
        let baked = bake(
            &volume,
            &open_box(),
            &Mesh::new(Vec::new()),
            &Settings { bounce: 0.0, ..Default::default() },
            &Progress::default(),
        );
        assert_eq!(baked.values.len(), 16);
        for cell in &baked.values {
            // Down: the floor. Up: the opening, and the walls around it.
            assert_eq!(cell[5], 0.0);
            assert!(cell[4] > 0.3 && cell[4] < 1.0, "{cell:?}");
            // Sideways: what shows of the opening above the wall, less than upwards.
            assert!(cell[0] > 0.0 && cell[0] < cell[4], "{cell:?}");
        }
        // The upper cells see more of it than the lower ones, upwards and sideways.
        assert!(baked.values[12][4] > baked.values[0][4]);
        assert!(baked.values[12][0] > baked.values[0][0]);
        // Off the walls it comes from every side, downwards too.
        let lit = bake(&volume, &open_box(), &Mesh::new(Vec::new()), &Settings::default(), &Progress::default());
        assert!(lit.values[0][5] > 0.0 && lit.values[0][4] > baked.values[0][4]);
    }

    #[test]
    fn cells_outside_take_what_those_indoors_have() {
        // The box with a lid on: dark inside. The volume goes a metre over the lid and beyond the walls.
        let mut triangles = open_box().triangles;
        let v = Vec3::new;
        triangles.push([v(-2.0, -2.0, 3.0), v(2.0, -2.0, 3.0), v(2.0, 2.0, 3.0)]);
        triangles.push([v(-2.0, -2.0, 3.0), v(2.0, 2.0, 3.0), v(-2.0, 2.0, 3.0)]);
        let mesh = Mesh::new(triangles);
        let volume =
            Volume { centre: Vec3::new(0.0, 0.0, 2.0), half: Vec3::new(3.0, 3.0, 2.0), heading: 0.0, cells: [6, 6, 4] };
        // The cell over the lid sees the sky, and isn't indoors.
        let above = volume.to_world().transform_point3(volume.cell_centre(2, 2, 3));
        assert!(!mesh.blocked(above, Vec3::Z, 60.0) && !indoors(&mesh, above, 60.0));
        assert!(indoors(&mesh, Vec3::new(0.5, 0.5, 1.5), 60.0));
        let baked = bake(&volume, &mesh, &Mesh::new(Vec::new()), &Settings::default(), &Progress::default());
        assert!(baked.values.iter().flatten().all(|v| *v == 0.0));
    }

    /// A chamber: a box's six sides, seen from in it.
    fn chamber(lo: Vec3, hi: Vec3) -> Vec<[Vec3; 3]> {
        let p = |k: u32| Vec3::select(glam::BVec3::new(k & 1 > 0, k & 2 > 0, k & 4 > 0), hi, lo);
        let mut out = Vec::new();
        for [a, b, c, d] in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
            for t in [[p(a), p(b), p(c)], [p(a), p(c), p(d)]] {
                let inwards = (t[1] - t[0]).cross(t[2] - t[0]).dot((lo + hi) * 0.5 - t[0]) > 0.0;
                out.push(if inwards { t } else { [t[0], t[2], t[1]] });
            }
        }
        out
    }

    #[test]
    fn the_rock_between_chambers_is_not_indoors() {
        let v = Vec3::new;
        // One over the other, three metres of rock between them.
        let mut triangles = chamber(v(-3.0, -3.0, 0.0), v(3.0, 3.0, 3.0));
        triangles.extend(chamber(v(-3.0, -3.0, 6.0), v(3.0, 3.0, 9.0)));
        let mesh = Mesh::new(triangles);
        let reach = Settings::default().reach;
        assert!(indoors(&mesh, v(0.2, 0.1, 1.5), reach) && indoors(&mesh, v(0.2, 0.1, 7.5), reach));
        assert!(!indoors(&mesh, v(0.2, 0.1, 4.5), reach));
        // What's seen of the sky there, past the chambers' sides, doesn't get in them.
        let volume = Volume { centre: v(0.0, 0.0, 4.5), half: v(4.0, 4.0, 4.5), heading: 0.0, cells: [8, 8, 9] };
        let baked = bake(&volume, &mesh, &Mesh::new(Vec::new()), &Settings::default(), &Progress::default());
        assert!(baked.values.iter().flatten().all(|v| *v == 0.0));
    }

    #[test]
    fn the_ground_hides_the_sky_and_makes_nothing_indoors() {
        let v = Vec3::new;
        let volume = Volume { centre: v(0.0, 0.0, 1.5), half: v(1.0, 1.0, 1.2), heading: 0.0, cells: [2, 2, 4] };
        let open = bake(&volume, &open_box(), &Mesh::new(Vec::new()), &Settings::default(), &Progress::default());
        assert!(open.values.iter().all(|c| c[4] > 0.0));
        // A hill over it, further than the walls are looked for.
        let (s, h) = (4000.0, 80.0);
        let hill = Mesh::new(vec![[v(-s, -s, h), v(s, -s, h), v(0.0, s, h)]]);
        let under = bake(&volume, &open_box(), &hill, &Settings::default(), &Progress::default());
        let seen = |b: &Baked| b.values.iter().map(|c| c[4]).sum::<f32>();
        assert!(seen(&under) < 0.05 * seen(&open), "{} {}", seen(&under), seen(&open));
    }

    #[test]
    fn light_off_the_walls_stays_in_the_rooms_near() {
        // Eight rooms in a row, the first one lit, with a wall after the fifth.
        let cells = [8, 1, 1];
        let mut values = vec![[0.0; 6]; 8];
        values[0] = [1.0; 6];
        let indoors = [true, true, true, true, true, false, true, true];
        through_rooms(cells, &mut values, &indoors, 6);
        assert!(values[0][0] > values[2][0] && values[2][0] > values[4][0] && values[4][0] > 0.0, "{values:?}");
        assert!(values[6][0] == 0.0 && values[7][0] == 0.0);
    }

    #[test]
    fn the_volume_of_an_interior_follows_it() {
        let turned = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let v = Volume::of_interior(
            Vec3::new(10.0, 20.0, 5.0),
            turned,
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(4.0, 1.0, 3.0),
            0.5,
        );
        // The box's centre (2, 0, 1.5) a quarter turn on: (0, 2, 1.5).
        assert!(v.centre.abs_diff_eq(Vec3::new(10.0, 22.0, 6.5), 1e-4), "{:?}", v.centre);
        assert!((v.heading - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        assert_eq!(v.half, Vec3::new(2.0, 1.0, 1.5));
        assert_eq!(v.cells, [8, 4, 6]);
        let item = zone_item(&v, 7).unwrap();
        assert_eq!(item.vec3("rotation"), [-90.0, 0.0, 0.0]);
        assert_eq!(item.vec3("scale"), [2.0, 1.0, 1.5]);
        assert_eq!(item.u64("uuid"), 7);
    }

    /// The value three packed floats unpack to.
    fn unpack(v: u32, bits: u32) -> f32 {
        let (e, m) = ((v >> bits) & 31, v & ((1 << bits) - 1));
        let m = m as f32 / (1 << bits) as f32;
        if e == 0 { m * 2f32.powi(-14) } else { (1.0 + m) * 2f32.powi(e as i32 - 15) }
    }

    #[test]
    fn small_floats_pack_to_the_nearest() {
        for v in [0.0f32, 1.0, 0.5, 0.25, 0.75, 0.01, 0.3, 0.999, 1e-5, 2.0, 1000.0] {
            let packed = pack_r11g11b10(v, v, v);
            let (r, g, b) = (unpack(packed & 0x7FF, 6), unpack(packed >> 11 & 0x7FF, 6), unpack(packed >> 22, 5));
            assert!((r - v).abs() <= v / 64.0 + 1e-6, "{v}: red {r}");
            assert_eq!(r, g);
            assert!((b - v).abs() <= v / 32.0 + 1e-6, "{v}: blue {b}");
        }
        assert_eq!(pack_r11g11b10(1.0, 0.0, 1.0), 0x3C0 | 0x1E0 << 22);
        assert_eq!(pack_r11g11b10(-1.0, f32::NAN, 0.0), 0);
    }

    #[test]
    fn a_zone_reads_back() {
        let volume = Volume { centre: Vec3::new(1.0, 2.0, 3.0), half: Vec3::ONE, heading: 0.5, cells: [3, 4, 2] };
        let baked = Baked { cells: volume.cells, values: vec![[0.0, 0.1, 0.2, 0.3, 0.4, 0.5]; 24] };
        let file = zone_file(200, vec![zone_item(&volume, 42).unwrap()]).unwrap();
        let hashes = rf_formats::hash::HashIndex::new();
        let (root, _) = PsoFile::read(&file, &hashes).unwrap().root().unwrap().unwrap();
        assert_eq!(root.hash("txdName"), joaat("amv_zone_200"));
        let items = root.bags("amvList").unwrap();
        assert_eq!(items.len(), 1);
        let item = items[0].as_ref().unwrap();
        assert_eq!(item.u64("uuid"), 42);
        assert_eq!(item.i32("cellCountY"), 4);
        assert!(item.bool("interior") && !item.bool("exterior"));

        let [a, b] = baked.textures(42);
        assert_eq!(a.name(), Some("42_0"));
        assert_eq!((a.base.width, a.base.height, a.base.depth), (3, 4, 2));
        assert_eq!(a.base.data.as_ref().unwrap().len(), 24 * 4);
        assert_eq!(b.name(), Some("42_1"));
        let ytd = zone_textures(vec![a, b]);
        assert_eq!(&ytd[..4], b"RSC8");
    }
}
