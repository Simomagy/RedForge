//! Cutting, splitting, deleting and adding the polygons of navmeshes (ynv).
//!
//! Every polygon is convex and has the same two corners on an edge as the one
//! across it, so a cut gives its corners to the polygons around too: not by
//! where they are, as the game has polygons less than a millimetre wide, but
//! by the old edge each edge is a part of ([`Side`],
//! [`stitch::replace_polygons`]). Old polygons keep their indices where they
//! can; the links of the cells around that lead to one that went are put on
//! the polygon under their end, or taken out ([`Editor::relink`]).
//!
//! - **Delete** takes polygons away: what was across them has nothing there.
//! - **Split** cuts the polygons a line crosses in two, along it.
//! - **Cut out** takes the navmesh inside an outline away: one drawn, or that
//!   of an object's collision where a ped would bump into it, and a ped's
//!   radius more. An outline that isn't convex is cut out part by part.
//! - **Add** puts a polygon in: its corners go on the vertices and edges they
//!   are near, the vertices along its sides become its corners, and what was
//!   under it is cut out. One that isn't convex is put in as convex parts.
//!
//! Outlines may cross the cells' sides: each navmesh gets its part.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{DVec2, DVec3, Mat4, Vec2, Vec3};
use rf_formats::formats::ynv::{Navmesh, NavmeshPolygon, NavmeshVertex, poly_flags};
use rf_formats::hash::joaat;

use crate::navgen::stitch::{self, DRAWN_HEIGHT, Made, Marks, Side};
use crate::navgen::{Changed, INHERITED, cell_of, collision};
use crate::navverts::{SMALL_AREA, STEEP, degrees, normal_code, position, shape};
use crate::{DocKey, Editor, EntityId, PolyRef, Root};

/// How near an edge's end a line has to cross it to go through the end; and
/// where it has to go as it is, by the grid of 2.3 mm the vertices are on.
const SNAP: f64 = 0.05;
const GRID: f64 = 0.004;
/// How far over an outline's side a polygon may go and be left alone.
const GRAZED: f64 = 0.02;
/// How near a drawn corner an edge has to be crossed to be so there.
const CORNER: f64 = 0.025;
/// The smallest that's cut or split, and the smallest piece left (some of the
/// game's are, between two that are walked on).
const LEAST: f64 = 0.002;
const TINIEST: f64 = 2e-6;
/// Most corners a polygon gets.
const MOST_CORNERS: usize = 10;
/// How far from convex a polygon may be.
const CONCAVE: f64 = 0.05;
/// How far a ped steps up or down.
const STEP: f64 = 0.75;
/// How near a drawn polygon's sides the navmesh's outer vertices become its
/// corners.
const ALONG: f32 = 0.2;
/// A ped's radius, and how high it bumps into things.
const RADIUS: f64 = 0.3;
const PED_HEIGHT: f32 = 2.0;
/// How far from its polygon a link's end may go: once deleted, it was there.
const DELETED_REACH: f32 = 0.3;

/// What cutting or adding did.
#[derive(Clone, Debug, Default)]
pub struct Cut {
    /// The navmeshes changed, the next cells' whose links moved left out.
    pub navmeshes: Vec<String>,
    /// Old polygons gone or cut, and what there is instead.
    pub removed: usize,
    pub pieces: usize,
    pub added: usize,
    /// Special links put on another polygon, and those that went.
    pub links_moved: usize,
    pub links_dropped: usize,
    /// The pieces, and the polygons added.
    pub made: Vec<PolyRef>,
    pub drawn: Vec<PolyRef>,
}

/// A convex outline (counter-clockwise from above), and where it cuts.
struct Outline {
    corners: Vec<DVec2>,
    heights: Heights,
    /// The corners of the polygon that goes there: what's left around is cut
    /// to the grid, to join it.
    filled: Vec<DVec3>,
}

enum Heights {
    Between(f64, f64),
    /// Within [`DRAWN_HEIGHT`] of a surface: the outline's corners.
    Near(Vec<DVec3>),
}

impl Outline {
    fn drawn(c: &[DVec3]) -> Self {
        Self {
            corners: c.iter().map(|p| p.truncate()).collect(),
            heights: Heights::Near(c.to_vec()),
            filled: Vec::new(),
        }
    }

    fn reaches(&self, p: DVec3) -> bool {
        match &self.heights {
            Heights::Between(lo, hi) => p.z >= *lo && p.z <= *hi,
            Heights::Near(c) => (height(c, p.truncate()) - p.z).abs() <= DRAWN_HEIGHT as f64,
        }
    }

    fn bounds(&self) -> (Vec2, Vec2) {
        bounds(&self.corners)
    }
}

fn bounds(c: &[DVec2]) -> (Vec2, Vec2) {
    c.iter().fold((Vec2::MAX, Vec2::MIN), |(l, h), p| (l.min(p.as_vec2()), h.max(p.as_vec2())))
}

fn area(c: &[DVec3]) -> f64 {
    let n = c.len();
    if n < 3 {
        return 0.0;
    }
    let o = c[0].truncate();
    (0..n).map(|i| (c[i].truncate() - o).perp_dot(c[(i + 1) % n].truncate() - o)).sum::<f64>() * 0.5
}

/// Whether a piece is too small or thin (2 cm across) to be one.
fn sliver(c: &[DVec3]) -> bool {
    let n = c.len();
    let round: f64 = (0..n).map(|i| c[i].truncate().distance(c[(i + 1) % n].truncate())).sum();
    area(c) < LEAST.max(0.01 * round)
}

/// A polygon's height at a point: of the triangle of its fan it's in, or
/// nearest.
fn height(c: &[DVec3], p: DVec2) -> f64 {
    let mut best = (f64::MAX, c.first().map_or(0.0, |c| c.z));
    for t in 1..c.len().saturating_sub(1) {
        let (a, b, d) = (c[0], c[t], c[t + 1]);
        let (e, f, g) = ((b - a).truncate(), (d - a).truncate(), p - a.truncate());
        let det = e.perp_dot(f);
        if det.abs() < 1e-9 {
            continue;
        }
        let (u, v) = (g.perp_dot(f) / det, e.perp_dot(g) / det);
        let out = (-u).max(-v).max(u + v - 1.0).max(0.0);
        if out < best.0 {
            best = (out, a.z + (b.z - a.z) * u + (d.z - a.z) * v);
        }
    }
    best.1
}

/// A convex polygon being cut: its corners, and what the edge from each is.
#[derive(Clone, Debug, Default)]
struct Shape {
    c: Vec<DVec3>,
    side: Vec<Side>,
}

impl Shape {
    fn push(&mut self, c: DVec3, side: Side) {
        // On the grid two corners may be the same.
        if self.c.last() == Some(&c) {
            *self.side.last_mut().expect("a side") = side;
        } else {
            self.c.push(c);
            self.side.push(side);
        }
    }

    fn closed(mut self) -> Self {
        while self.c.len() > 1 && self.c.first() == self.c.last() {
            self.c.pop();
            self.side.pop();
        }
        self
    }
}

/// Both sides of a polygon along a line, and the corners that made.
struct Halves {
    left: Shape,
    right: Shape,
    made: Vec<(Side, DVec3)>,
}

/// Cuts a navmesh's polygons.
struct Cutter<'a> {
    nm: &'a Navmesh,
    /// The corners made on each edge.
    marks: HashMap<Side, Marks>,
    /// How many cuts there were, which number them.
    cuts: u32,
    /// The corners there are and were made, by where they are from above.
    corners: HashMap<[u64; 2], Vec<DVec3>>,
}

impl<'a> Cutter<'a> {
    fn new(nm: &'a Navmesh) -> Self {
        let mut corners: HashMap<[u64; 2], Vec<DVec3>> = HashMap::new();
        for p in nm.vertex_positions().unwrap_or_default() {
            let p = Vec3::from(p).as_dvec3();
            corners.entry(Self::from_above(p)).or_default().push(p);
        }
        Self { nm, marks: HashMap::new(), cuts: 0, corners }
    }

    fn from_above(p: DVec3) -> [u64; 2] {
        [p.x.to_bits(), p.y.to_bits()]
    }

    /// A point as the navmesh can have it.
    fn on_grid(&self, p: DVec3) -> DVec3 {
        let (min, size) = (self.nm.aabb_min, self.nm.extents3());
        let v = p.as_vec3();
        let g = NavmeshVertex::new(v.to_array(), min, size).to_vec3(min, size);
        // Over or under its box, the box grows.
        let z = if v.z >= min[2] && v.z <= self.nm.aabb_max[2] { g[2] } else { v.z };
        Vec3::new(g[0], g[1], z).as_dvec3()
    }

    /// An old edge's ends.
    fn ends(&self, a: u32, b: u32) -> Option<(Vec3, Vec3)> {
        Some((position(self.nm, a)?, position(self.nm, b)?))
    }

    /// Both sides of a convex polygon along the line from `a` to `b`: left and
    /// right of it. Within `snap` of an edge's end the line goes through the
    /// end, and through the `known` points it's at; `meets` says where it meets
    /// another cut, when that's known.
    fn cut(
        &self,
        s: &Shape,
        a: DVec2,
        b: DVec2,
        snap: f64,
        known: &[DVec3],
        meets: &dyn Fn(Side) -> Option<DVec3>,
    ) -> Halves {
        let n = s.c.len();
        let dir = (b - a).normalize_or_zero();
        let from = |p: DVec3| dir.perp_dot(p.truncate() - a);
        let mut d: Vec<f64> = s.c.iter().map(|p| if from(*p).abs() < GRID { 0.0 } else { from(*p) }).collect();
        // Where an edge is crossed: along the whole of the old one or the cut,
        // so that it's the same for both polygons it's between.
        let crossing = |i: usize, j: usize| {
            if let Some(x) = meets(s.side[i]) {
                return x;
            }
            let whole = match s.side[i] {
                Side::Old(a, b) => self.ends(a, b),
                side => self.marks.get(&side).map(|m| (m.a, m.b)),
            };
            let (p, q) = whole.map_or((s.c[i], s.c[j]), |(a, b)| (a.as_dvec3(), b.as_dvec3()));
            let x = self.on_grid(p.lerp(q, from(p) / (from(p) - from(q))));
            // Not two a hair over one another: where polygons are thinner than
            // the grid, both their sides are crossed at one.
            let level = |c: &&DVec3| (c.z - x.z).abs() < 0.05;
            let x = self.corners.get(&Self::from_above(x)).and_then(|l| l.iter().find(level)).copied().unwrap_or(x);
            // One there's already, on this edge or drawn.
            let near =
                |k: &DVec3, far: f64, high: f64| k.truncate().distance(x.truncate()) < far && (k.z - x.z).abs() <= high;
            let nearest = |a: &DVec3, b: &DVec3| a.distance(x).total_cmp(&b.distance(x));
            let on = self.marks.get(&s.side[i]).into_iter().flat_map(|m| &m.points).map(|p| p.as_dvec3());
            let drawn = known.iter().copied().filter(|k| near(k, CORNER, DRAWN_HEIGHT as f64)).min_by(nearest);
            drawn.or_else(|| on.filter(|k| near(k, GRID, 0.05)).min_by(nearest)).unwrap_or(x)
        };
        let mut crossed: Vec<Option<DVec3>> = vec![None; n];
        let mut through = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            if d[i] * d[j] < 0.0 {
                let x = crossing(i, j);
                let (di, dj) = (x.distance(s.c[i]), x.distance(s.c[j]));
                if di.min(dj) < snap {
                    through.push(if di < dj { i } else { j });
                } else {
                    crossed[i] = Some(x);
                }
            }
        }
        for i in through {
            d[i] = 0.0;
        }
        let line = Side::Cut(self.cuts);
        let (mut left, mut right, mut made) = (Shape::default(), Shape::default(), Vec::new());
        for i in 0..n {
            let j = (i + 1) % n;
            if d[i] >= 0.0 {
                left.push(s.c[i], if d[i] == 0.0 && d[j] < 0.0 { line } else { s.side[i] });
            }
            if d[i] <= 0.0 {
                right.push(s.c[i], if d[i] == 0.0 && d[j] > 0.0 { line } else { s.side[i] });
            }
            if let Some(x) = crossed[i].filter(|_| d[i] * d[j] < 0.0) {
                made.push((s.side[i], x));
                let leaves = d[i] > 0.0;
                left.push(x, if leaves { line } else { s.side[i] });
                right.push(x, if leaves { s.side[i] } else { line });
            }
        }
        Halves { left: left.closed(), right: right.closed(), made }
    }

    /// Keeps what a cut made.
    fn keep(&mut self, h: &Halves) {
        for (side, p) in &h.made {
            let ends = match side {
                Side::Old(a, b) => self.ends(*a, *b),
                _ => None,
            };
            let marks = match (self.marks.get_mut(side), ends) {
                (Some(m), _) => m,
                (None, Some((a, b))) => self.marks.entry(*side).or_insert(Marks { a, b, points: Vec::new() }),
                (None, None) => continue,
            };
            marks.points.push(p.as_vec3());
            let there = self.corners.entry(Self::from_above(*p)).or_default();
            if !there.contains(p) {
                there.push(*p);
            }
        }
        let line = Side::Cut(self.cuts);
        let n = h.left.c.len();
        if let Some(k) = h.left.side.iter().position(|s| *s == line) {
            let (a, b) = (h.left.c[k].as_vec3(), h.left.c[(k + 1) % n].as_vec3());
            self.marks.insert(line, Marks { a, b, points: Vec::new() });
        }
        self.cuts += 1;
    }

    /// The part of a convex polygon inside an outline.
    fn inside(&self, s: &Shape, o: &[DVec2]) -> Shape {
        let n = o.len();
        (0..n).fold(s.clone(), |s, i| {
            if s.c.len() < 3 { s } else { self.cut(&s, o[i], o[(i + 1) % n], 0.0, &[], &|_| None).left }
        })
    }

    /// The convex pieces of a convex polygon outside an outline, or `None` when
    /// the outline leaves it alone.
    fn outside(&mut self, s: &Shape, o: &Outline) -> Option<Vec<Shape>> {
        let common = self.inside(s, &o.corners).c;
        // Only grazed, or on the outline's side: it stays.
        let n = o.corners.len();
        let grazed = || {
            (0..n).any(|i| {
                let (a, b) = (o.corners[i], o.corners[(i + 1) % n]);
                let dir = (b - a).normalize_or_zero();
                common.iter().all(|p| dir.perp_dot(p.truncate() - a).abs() < GRAZED)
            })
        };
        if area(&common) < TINIEST || (sliver(&common) && grazed()) {
            return None;
        }
        let middle = common.iter().sum::<DVec3>() / common.len() as f64;
        if !o.reaches(middle) {
            return None;
        }
        let snap = if o.filled.is_empty() { SNAP } else { GRID };
        // The side with the most outside first: fewer and bigger pieces.
        let mut sides: Vec<usize> = (0..n).collect();
        let mut rest = s.clone();
        let mut pieces = Vec::new();
        // Each cut's side. Two sides next to one another meet at the corner
        // between them, however near a straight line they are.
        let mut made: Vec<(u32, usize)> = Vec::new();
        while !sides.is_empty() && rest.c.len() >= 3 {
            let parts = sides.iter().map(|&i| {
                let meets = |side: Side| {
                    let Side::Cut(id) = side else { return None };
                    let other = made.iter().find(|(c, _)| *c == id)?.1;
                    let corner = if other == (i + 1) % n { other } else { i };
                    let next = other == (i + 1) % n || i == (other + 1) % n;
                    o.filled.get(corner).copied().filter(|_| next && n > 2)
                };
                self.cut(&rest, o.corners[i], o.corners[(i + 1) % n], snap, &o.filled, &meets)
            });
            let (k, most, half) = parts
                .enumerate()
                .map(|(k, h)| (k, area(&h.right.c), h))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .expect("sides");
            if most < TINIEST {
                break;
            }
            made.push((self.cuts, sides[k]));
            self.keep(&half);
            pieces.push(half.right);
            rest = half.left;
            sides.remove(k);
        }
        Some(pieces)
    }
}

/// How far a corner goes in of the line between its neighbours, at worst.
fn concavity(c: &[DVec3]) -> f64 {
    let n = c.len();
    let at = |i: usize| c[i % n].truncate();
    (0..n)
        .filter(|&i| (at(i + 1) - at(i)).perp_dot(at(i + 2) - at(i + 1)) < 0.0)
        .map(|i| {
            let line = at(i + 2) - at(i);
            line.perp_dot(at(i + 1) - at(i)).abs() / line.length().max(1e-9)
        })
        .fold(0.0, f64::max)
}

/// Whether two of an outline's sides cross.
fn crosses_itself(c: &[DVec3]) -> bool {
    let n = c.len();
    let at = |i: usize| c[i % n].truncate();
    let side = |a: DVec2, b: DVec2, p: DVec2| (b - a).perp_dot(p - a);
    (0..n).any(|i| {
        (i + 2..n).filter(|j| !(i == 0 && *j == n - 1)).any(|j| {
            let (a, b, p, q) = (at(i), at(i + 1), at(j), at(j + 1));
            side(a, b, p) * side(a, b, q) < 0.0 && side(p, q, a) * side(p, q, b) < 0.0
        })
    })
}

/// An outline (counter-clockwise, not crossing itself) in convex parts of at
/// most [`MOST_CORNERS`] corners: cut into triangles, then joined while
/// they're convex.
fn convex_parts(c: &[DVec3]) -> Vec<Vec<DVec3>> {
    if c.len() <= MOST_CORNERS && concavity(c) <= CONCAVE {
        return vec![c.to_vec()];
    }
    let mut left: Vec<usize> = (0..c.len()).collect();
    let mut parts: Vec<Vec<usize>> = Vec::new();
    while left.len() > 3 {
        let n = left.len();
        let at = |i: usize| c[left[i % n]].truncate();
        // The ear with the widest angles: no needles.
        let ear = (0..n)
            .filter_map(|i| {
                let (a, b, d) = (at(i + n - 1), at(i), at(i + 1));
                let twice = (b - a).perp_dot(d - b);
                let empty = twice > 1e-9
                    && (0..n).map(at).filter(|p| *p != a && *p != b && *p != d).all(|p| {
                        (b - a).perp_dot(p - a) < 0.0 || (d - b).perp_dot(p - b) < 0.0 || (a - d).perp_dot(p - d) < 0.0
                    });
                let longest = a.distance(b).max(b.distance(d)).max(d.distance(a));
                empty.then_some((twice / (longest * longest), i))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let i = ear.map_or(0, |(_, i)| i);
        parts.push(vec![left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
        left.remove(i);
    }
    parts.push(left);
    parts.retain(|p| area(&p.iter().map(|&i| c[i]).collect::<Vec<_>>()) > 1e-6);
    // Joined along a common side, while the two are convex together.
    'joining: loop {
        for i in 0..parts.len() {
            for j in i + 1..parts.len() {
                if let Some(both) = joined(&parts[i], &parts[j])
                    && both.len() <= MOST_CORNERS
                    && concavity(&both.iter().map(|&k| c[k]).collect::<Vec<_>>()) <= 0.001
                {
                    parts[i] = both;
                    parts.remove(j);
                    continue 'joining;
                }
            }
        }
        break;
    }
    parts.into_iter().map(|p| p.into_iter().map(|i| c[i]).collect()).collect()
}

/// Two polygons with a common side as one.
fn joined(a: &[usize], b: &[usize]) -> Option<Vec<usize>> {
    let (n, m) = (a.len(), b.len());
    for i in 0..n {
        for j in 0..m {
            if a[i] == b[(j + 1) % m] && a[(i + 1) % n] == b[j] {
                let mut out: Vec<usize> = (1..=n).map(|k| a[(i + k) % n]).collect();
                out.extend((2..m).map(|k| b[(j + k) % m]));
                return Some(out);
            }
        }
    }
    None
}

/// The convex hull of some points, counter-clockwise.
fn hull(mut p: Vec<DVec2>) -> Vec<DVec2> {
    p.sort_by(|a, b| (a.x, a.y).partial_cmp(&(b.x, b.y)).unwrap());
    p.dedup_by(|a, b| a.distance_squared(*b) < 1e-8);
    if p.len() < 3 {
        return p;
    }
    let half = |points: &mut dyn Iterator<Item = DVec2>| {
        let mut out: Vec<DVec2> = Vec::new();
        for q in points {
            while out.len() >= 2 && (out[out.len() - 1] - out[out.len() - 2]).perp_dot(q - out[out.len() - 1]) <= 1e-9 {
                out.pop();
            }
            out.push(q);
        }
        out.pop();
        out
    };
    let mut out = half(&mut p.iter().copied());
    out.extend(half(&mut p.iter().rev().copied()));
    out
}

/// An outline around a convex one with fewer sides: those whose neighbours,
/// longer, add the least go, down to 4, while there are over 8 or it stays
/// within 2%.
fn simpler(mut c: Vec<DVec2>) -> Vec<DVec2> {
    let flat = |c: &[DVec2]| area(&c.iter().map(|p| p.extend(0.0)).collect::<Vec<_>>());
    let whole = flat(&c);
    while c.len() > 4 {
        let n = c.len();
        let best = (0..n)
            .filter_map(|i| {
                // Side i to i+1: the ones before and after meet at x.
                let (a, b, d, e) = (c[(i + n - 1) % n], c[i], c[(i + 1) % n], c[(i + 2) % n]);
                let (u, v) = (b - a, d - e);
                let det = u.perp_dot(v);
                let t = (d - b).perp_dot(v) / det;
                let x = b + u * t;
                (det.abs() > 1e-9 && t > 0.0 && (x - d).dot(v) > 0.0)
                    .then(|| ((x - b).perp_dot(d - b).abs() * 0.5, i, x))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((more, i, x)) = best else { break };
        if n <= 8 && flat(&c) + more > whole * 1.02 {
            break;
        }
        c[i] = x;
        c.remove((i + 1) % n);
    }
    c
}

/// Whether a polygon is one of the border's, which have no ground.
fn at_border(p: &NavmeshPolygon) -> bool {
    p.index_count() < 3 || p.flags() & poly_flags::ZERO_AREA_STITCH_POLY_DLC != 0
}

/// The navmesh's polygons that reach a box seen from above, but its border's.
fn polygons_in(nm: &Navmesh, (lo, hi): (Vec2, Vec2)) -> Vec<(u32, Shape)> {
    let list = nm.polygons.iter().flat_map(|p| p.iter()).enumerate();
    list.filter(|(_, p)| !at_border(p))
        .filter(|(_, p)| {
            let (min, max) = (p.cell_aabb.min(), p.cell_aabb.max());
            min[0] <= hi.x && max[0] >= lo.x && min[1] <= hi.y && max[1] >= lo.y
        })
        .filter_map(|(i, p)| Some((i as u32, shape_of(nm, p)?)))
        .collect()
}

fn shape_of(nm: &Navmesh, p: &NavmeshPolygon) -> Option<Shape> {
    let all = p.index_id as usize..(p.index_id + p.index_count()) as usize;
    let v: Vec<u32> = all.map(|k| Some(*nm.indices.as_ref()?.get(k)? as u32)).collect::<Option<_>>()?;
    let n = v.len();
    Some(Shape {
        c: v.iter().map(|v| Some(position(nm, *v)?.as_dvec3())).collect::<Option<_>>()?,
        side: (0..n).map(|k| Side::old(v[k], v[(k + 1) % n])).collect(),
    })
}

/// What to do to a navmesh: the polygons that go, what's put in, and the
/// corners made on edges.
#[derive(Default)]
struct Plan {
    gone: HashSet<u32>,
    made: Vec<Made>,
    marks: HashMap<Side, Marks>,
}

impl Plan {
    /// Cuts the outlines out of a navmesh.
    fn cut_out(nm: &Navmesh, outlines: &[Outline]) -> Self {
        let mut plan = Self::default();
        let mut cutter = Cutter::new(nm);
        let all =
            outlines.iter().map(|o| o.bounds()).fold((Vec2::MAX, Vec2::MIN), |(l, h), (a, b)| (l.min(a), h.max(b)));
        for (i, s) in polygons_in(nm, all) {
            let mut pieces = vec![s];
            let mut touched = false;
            for o in outlines {
                let mut left = Vec::new();
                for p in pieces {
                    match cutter.outside(&p, o) {
                        Some(out) => {
                            touched = true;
                            left.extend(out);
                        }
                        None => left.push(p),
                    }
                }
                pieces = left;
            }
            if touched {
                plan.replace(nm, i, pieces);
            }
        }
        plan.marks = cutter.marks;
        plan
    }

    /// A polygon's pieces in its place.
    fn replace(&mut self, nm: &Navmesh, i: u32, pieces: Vec<Shape>) {
        let Some(&attributes) = nm.polygons.as_ref().and_then(|p| p.get(i as usize)) else { return };
        self.gone.insert(i);
        self.made.extend(pieces.into_iter().filter(|s| s.c.len() >= 3).map(|s| Made {
            corners: s.c.iter().map(|c| c.as_vec3()).collect(),
            sides: s.side,
            attributes,
            drawn: false,
        }));
    }

    /// The edges with nothing across there'll be in a box, the way round what's
    /// drawn beside them goes: to be joined, it has to have them.
    fn free_edges(&self, nm: &Navmesh, around: (Vec2, Vec2)) -> Vec<Free> {
        let mut list: Vec<Free> = Vec::new();
        let mut add = |c: &[Vec3], side: &[Side]| {
            for k in 0..c.len() {
                let (a, b) = (c[k], c[(k + 1) % c.len()]);
                let mut on = vec![a];
                on.extend(self.marks.get(&side[k]).map_or_else(Vec::new, |m| m.between(a, b)));
                on.push(b);
                list.extend(on.windows(2).map(|w| Free { from: w[0], to: w[1], side: side[k] }));
            }
        };
        for (i, s) in polygons_in(nm, around) {
            if !self.gone.contains(&i) {
                add(&s.c.iter().map(|c| c.as_vec3()).collect::<Vec<_>>(), &s.side);
            }
        }
        for m in &self.made {
            add(&m.corners, &m.sides);
        }
        free(list)
    }

    /// A drawn polygon's corners on the free edges it goes along are its
    /// neighbours' too.
    fn share(&mut self, nm: &Navmesh, corners: &[Vec3], free: &[Free]) {
        let n = corners.len();
        for k in 0..n {
            let (p, q) = (corners[k], corners[(k + 1) % n]);
            if free.iter().any(|f| f.from == p && f.to == q) {
                continue;
            }
            let way = (q - p).truncate().normalize_or_zero();
            for f in free {
                let ab = (f.to - f.from).truncate();
                let len = ab.length();
                // Where along it a point is, if it's on its line.
                let at = |x: Vec3| {
                    let ax = (x - f.from).truncate();
                    let t = ax.dot(ab) / len;
                    let z = f.from.z + (f.to.z - f.from.z) * t / len;
                    let on = ab.perp_dot(ax).abs() / len < 2.0 * GRID as f32 && (z - x.z).abs() <= DRAWN_HEIGHT;
                    on.then_some(t)
                };
                let (Some(t0), Some(t1)) = (at(p), at(q)) else { continue };
                if way.dot(ab) < 0.99 * len || t0.max(0.0) >= t1.min(len) {
                    continue;
                }
                if let Side::Old(a, b) = f.side
                    && let (Some(a), Some(b)) = (position(nm, a), position(nm, b))
                {
                    self.marks.entry(f.side).or_insert(Marks { a, b, points: Vec::new() });
                }
                let Some(m) = self.marks.get_mut(&f.side) else { continue };
                let inside =
                    [(t0, p), (t1, q)].into_iter().filter(|(t, x)| *t > 0.0 && *t < len && *x != f.from && *x != f.to);
                m.points.extend(inside.map(|(_, x)| x));
            }
        }
    }
}

/// An edge with nothing across, the way round what's put beside it goes; and
/// what it is for the polygon it's of.
#[derive(Clone, Copy, Debug)]
struct Free {
    from: Vec3,
    to: Vec3,
    side: Side,
}

/// The edges of some polygons that aren't also one's on the other side.
fn free(mut edges: Vec<Free>) -> Vec<Free> {
    let bits = |p: Vec3| p.to_array().map(f32::to_bits);
    let all: HashSet<([u32; 3], [u32; 3])> = edges.iter().map(|f| (bits(f.from), bits(f.to))).collect();
    edges.retain(|f| !all.contains(&(bits(f.to), bits(f.from))));
    edges.into_iter().map(|f| Free { from: f.to, to: f.from, ..f }).collect()
}

/// A polygon with the corners of the `free` edges along its sides, within
/// `most` of them; not along those `inner` ones it has with another. From
/// corner to corner it goes along as much of them as it can: the polygons
/// there may be thinner than the grid their corners are on, so it's by which
/// edge goes on from which, not by where they are.
fn along_free(c: &[Vec3], free: &[Free], most: f32, inner: &dyn Fn(Vec3, Vec3) -> bool) -> Vec<Vec3> {
    let n = c.len();
    let mut out: Vec<Vec3> = Vec::new();
    for k in 0..n {
        let (a, b) = (c[k], c[(k + 1) % n]);
        let ab = (b - a).truncate();
        let len = ab.length();
        let on = |p: Vec3| {
            let t = (p - a).truncate().dot(ab) / len;
            let z = a.z + (b.z - a.z) * t / len;
            let off = ab.perp_dot((p - a).truncate()).abs() / len;
            off < most && t > -(SNAP as f32) && t < len + SNAP as f32 && (p.z - z).abs() <= DRAWN_HEIGHT
        };
        if inner(a, b) {
            out.push(a);
            continue;
        }
        let edges: Vec<(Vec3, Vec3)> = free.iter().filter(|f| on(f.from) && on(f.to)).map(|f| (f.from, f.to)).collect();
        let mut at: Vec<Vec3> = vec![a, b];
        for p in edges.iter().flat_map(|(p, q)| [*p, *q]) {
            if !at.contains(&p) && !c.contains(&p) {
                at.push(p);
            }
        }
        // The shortest way, where a free edge is as good as nothing.
        let cost = |i: usize, j: usize| {
            let d = at[i].truncate().distance(at[j].truncate()) + 1e-5;
            if edges.contains(&(at[i], at[j])) { d * 0.001 } else { d }
        };
        let mut best = vec![(f32::MAX, usize::MAX); at.len()];
        let mut done = vec![false; at.len()];
        best[0].0 = 0.0;
        while let Some(i) = (0..at.len()).filter(|&i| !done[i]).min_by(|&i, &j| best[i].0.total_cmp(&best[j].0)) {
            if i == 1 {
                break;
            }
            done[i] = true;
            for j in (0..at.len()).filter(|&j| !done[j]) {
                let new = best[i].0 + cost(i, j);
                if new < best[j].0 {
                    best[j] = (new, i);
                }
            }
        }
        let mut way = Vec::new();
        let mut i = best[1].1;
        while i != 0 && i != usize::MAX {
            way.push(at[i]);
            i = best[i].1;
        }
        out.push(a);
        out.extend(way.into_iter().rev());
    }
    out
}

/// The cells a box seen from above reaches: their navmeshes' names and file
/// names.
fn cells_in((lo, hi): (Vec2, Vec2)) -> Vec<(u32, String)> {
    let (((x0, y0), _), ((x1, y1), _)) = (cell_of(lo), cell_of(hi));
    let names = (x0..=x1).flat_map(|x| (y0..=y1).map(move |y| format!("navmesh[{}][{}]", x * 3, y * 3)));
    names.map(|n| (joaat(&n), n)).collect()
}

/// What an object's collision stands on and takes up.
struct Footprint {
    outline: Vec<DVec2>,
    low: f64,
    high: f64,
}

impl Editor {
    /// Changes the navmeshes of some cells, each as `plan` says for it, and
    /// the links of the cells around: one step.
    fn replan(
        &mut self,
        label: &str,
        cells: &[(u32, String)],
        link_reach: f32,
        mut plan: impl FnMut(&Navmesh, u32) -> Plan,
    ) -> Result<Cut, String> {
        let mut report = Cut::default();
        let mut current: Vec<(u32, Navmesh)> = Vec::new();
        let mut changed: Vec<Changed> = Vec::new();
        for (name, file_name) in cells {
            if !self.navmeshes.contains_key(name) && self.data.stream_entry("ynv", *name).is_none() {
                continue;
            }
            let old = self.open_navmesh(*name).map_err(|e| format!("{file_name}: {e}"))?.root.clone();
            let plan = plan(&old, *name);
            if plan.gone.is_empty() && plan.made.is_empty() {
                continue;
            }
            let (mut nm, s) = stitch::replace_polygons(&old, &plan.gone, plan.made, &plan.marks, link_reach)
                .map_err(|e| format!("{file_name}: {e}"))?;
            nm.build_id = old.build_id;
            report.navmeshes.push(file_name.clone());
            report.removed += s.removed;
            report.pieces += s.pieces;
            report.added += s.added;
            report.links_moved += s.links_moved;
            report.links_dropped += s.links_dropped;
            let of = |list: Vec<u32>| list.into_iter().map(|index| PolyRef { navmesh: *name, index });
            report.made.extend(of(s.made));
            report.drawn.extend(of(s.drawn));
            current.push((*name, nm));
            changed.push(Changed { name: *name, old, kept: s.kept });
        }
        if changed.is_empty() {
            return Ok(report);
        }
        let (moved, lost) = self.relink(&changed, &mut current, link_reach);
        report.links_moved += moved;
        report.links_dropped += lost;
        let roots = current.into_iter().map(|(n, nm)| (DocKey::Navmesh(n), Root::Navmesh(Arc::new(nm)))).collect();
        self.commit_roots(label, roots);
        Ok(report)
    }

    /// Takes polygons away: one step. The border's stay.
    pub fn delete_polygons(&mut self, polys: &[PolyRef]) -> Result<Cut, String> {
        let mut by: HashMap<u32, HashSet<u32>> = HashMap::new();
        for p in polys {
            by.entry(p.navmesh).or_default().insert(p.index);
        }
        let mut cells = Vec::new();
        for name in by.keys() {
            cells.push((*name, self.open_navmesh(*name)?.file_name.clone()));
        }
        cells.sort();
        let label = if polys.len() == 1 { "Delete polygon" } else { "Delete polygons" };
        let done = self.replan(label, &cells, DELETED_REACH, |nm, name| {
            let border = |i: &u32| nm.polygons.as_ref().and_then(|p| p.get(*i as usize)).is_none_or(at_border);
            Plan { gone: by[&name].iter().copied().filter(|i| !border(i)).collect(), ..Default::default() }
        })?;
        if done.navmeshes.is_empty() {
            return Err("The border's polygons can't be deleted: the next cell joins this one there".into());
        }
        Ok(done)
    }

    /// Cuts the polygons the line from `a` to `b` crosses (only those of
    /// `only`, if any) in two along it, on the level it starts on: one step.
    pub fn split_polygons(&mut self, a: Vec3, b: Vec3, only: &[PolyRef]) -> Result<Cut, String> {
        let (da, db) = (a.as_dvec3(), b.as_dvec3());
        let line = (db - da).truncate();
        if line.length() < 0.05 {
            return Err("Draw a longer line".into());
        }
        let bounds = bounds(&[da.truncate(), db.truncate()]);
        let cells = cells_in(bounds);
        // Each polygon crossed, of any cell: how far along it's met and left,
        // and its height there.
        let mut met: Vec<(f64, f64, f64, f64, u32, u32)> = Vec::new();
        for (name, _) in &cells {
            let Ok(doc) = self.open_navmesh(*name) else { continue };
            let nm = doc.root.clone();
            for (i, Shape { c, .. }) in polygons_in(&nm, bounds) {
                let n = c.len();
                let (mut t0, mut t1) = (0.0f64, 1.0f64);
                for k in 0..n {
                    let (p, q) = (c[k].truncate(), c[(k + 1) % n].truncate());
                    let e = q - p;
                    let (d, s) = (e.perp_dot(da.truncate() - p), e.perp_dot(line));
                    if s.abs() < 1e-12 {
                        if d < 0.0 {
                            t1 = -1.0;
                        }
                    } else if s > 0.0 {
                        t0 = t0.max(-d / s);
                    } else {
                        t1 = t1.min(-d / s);
                    }
                }
                if (t1 - t0) * line.length() > 0.02 {
                    let z = |t: f64| height(&c, da.truncate() + line * t);
                    met.push((t0, t1, z(t0), z(t1), *name, i));
                }
            }
        }
        met.sort_by(|x, y| x.0.total_cmp(&y.0));
        // From the start on, each one near the last one's height: the steepest
        // slope and a step up or down from it.
        let mut last = (0.0, da.z);
        let mut crossed: HashSet<(u32, u32)> = HashSet::new();
        for (t0, t1, z0, z1, name, i) in met {
            let room = STEP + (t0 - last.0).max(0.0) * line.length() * 1.5;
            if (z0 - last.1).abs() <= room {
                last = (t1, z1);
                crossed.insert((name, i));
            }
        }
        let only: HashSet<PolyRef> = only.iter().copied().collect();
        crossed
            .retain(|(navmesh, index)| only.is_empty() || only.contains(&PolyRef { navmesh: *navmesh, index: *index }));
        let done = self.replan("Split navmesh", &cells, stitch::NEAR, |nm, name| {
            let mut plan = Plan::default();
            let mut cutter = Cutter::new(nm);
            let mut here: Vec<u32> = crossed.iter().filter(|(n, _)| *n == name).map(|(_, i)| *i).collect();
            here.sort_unstable();
            for i in here {
                let Some(s) = nm.polygons.as_ref().and_then(|p| shape_of(nm, p.get(i as usize)?)) else { continue };
                let h = cutter.cut(&s, da.truncate(), db.truncate(), SNAP, &[], &|_| None);
                if !sliver(&h.left.c) && !sliver(&h.right.c) {
                    cutter.keep(&h);
                    plan.replace(nm, i, vec![h.left, h.right]);
                }
            }
            plan.marks = cutter.marks;
            plan
        })?;
        if done.navmeshes.is_empty() {
            return Err("The line crosses no polygon it could split".into());
        }
        Ok(done)
    }

    /// Takes the navmesh inside a drawn outline away, as far up and down as a
    /// metre: one step.
    pub fn cut_navmesh(&mut self, outline: &[Vec3]) -> Result<Cut, String> {
        let outlines: Vec<Outline> = drawn(outline)?.iter().map(|p| Outline::drawn(p)).collect();
        let cells = cells_in(bounds(&outlines.iter().flat_map(|o| o.corners.clone()).collect::<Vec<_>>()));
        let done = self.replan("Cut out navmesh", &cells, stitch::NEAR, |nm, _| Plan::cut_out(nm, &outlines))?;
        if done.navmeshes.is_empty() {
            return Err("There's no navmesh inside the outline".into());
        }
        Ok(done)
    }

    /// Takes the navmesh under objects away: where a ped would bump into
    /// their collision (or their box, for one without), and a ped's radius
    /// around: one step.
    pub fn cut_navmesh_under(&mut self, ids: &[EntityId]) -> Result<Cut, String> {
        let mut outlines = Vec::new();
        for id in ids {
            if let Some(f) = self.footprint(*id) {
                outlines.push(Outline {
                    corners: f.outline,
                    heights: Heights::Between(f.low, f.high),
                    filled: Vec::new(),
                });
            }
        }
        if outlines.is_empty() {
            return Err("There's no navmesh under it".into());
        }
        let cells = cells_in(bounds(&outlines.iter().flat_map(|o| o.corners.clone()).collect::<Vec<_>>()));
        let done = self.replan("Cut navmesh under it", &cells, stitch::NEAR, |nm, _| Plan::cut_out(nm, &outlines))?;
        if done.navmeshes.is_empty() {
            return Err("There's no navmesh under it".into());
        }
        Ok(done)
    }

    /// The outline an object takes up of the navmesh it stands on.
    fn footprint(&mut self, id: EntityId) -> Option<Footprint> {
        let e = self.world.entity(id)?;
        let (archetype, place) = (e.archetype, Mat4::from_cols_array(&e.transform));
        let everywhere = (Vec3::splat(f32::MIN), Vec3::splat(f32::MAX));
        let mut triangles = Vec::new();
        let data = self.data.clone();
        if let Some(b) = self.collision.lock().unwrap().model(&self.fs, &self.hashes, &data, archetype) {
            collision::triangles(&b, place, everywhere, &mut triangles);
        }
        let mut faces: Vec<Vec<Vec3>> = triangles.iter().map(|t| t.v.to_vec()).collect();
        if faces.is_empty() {
            let a = data.archetypes.get(&archetype)?;
            let (lo, hi) = (Vec3::from(a.bb_min), Vec3::from(a.bb_max));
            let corner = |i: usize| {
                let pick = |k: usize, a: f32, b: f32| if i >> k & 1 == 1 { b } else { a };
                place.transform_point3(Vec3::new(pick(0, lo.x, hi.x), pick(1, lo.y, hi.y), pick(2, lo.z, hi.z)))
            };
            // Its upright sides.
            faces = [[0, 1, 5, 4], [1, 3, 7, 5], [3, 2, 6, 7], [2, 0, 4, 6]].map(|f| f.map(corner).to_vec()).to_vec();
        }
        let all: Vec<Vec3> = faces.iter().flatten().copied().collect();
        let (low, high) = all.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.z), h.max(p.z)));
        let whole = hull(all.iter().map(|p| p.truncate().as_dvec2()).collect());
        if whole.len() < 3 {
            return None;
        }
        // The level it stands on: the lowest navmesh under it.
        let heights = Heights::Between(low as f64 - 0.5, high as f64 + 0.5);
        let around = Outline { corners: whole.clone(), heights, filled: Vec::new() };
        let mut ground: Option<f64> = None;
        for (name, _) in cells_in(around.bounds()) {
            let Ok(doc) = self.open_navmesh(name) else { continue };
            let cutter = Cutter::new(&doc.root);
            for (_, s) in polygons_in(&doc.root, around.bounds()) {
                let common = cutter.inside(&s, &around.corners).c;
                if common.len() < 3 {
                    continue;
                }
                let middle = common.iter().sum::<DVec3>() / common.len() as f64;
                if around.reaches(middle) {
                    ground = Some(ground.map_or(middle.z, |g| g.min(middle.z)));
                }
            }
        }
        let ground = ground?;
        // What a ped standing there bumps into.
        let (from, to) = (ground as f32 - 0.5, ground as f32 + PED_HEIGHT);
        let bumped: Vec<DVec2> = faces
            .iter()
            .flat_map(|f| stitch::clip_height(&stitch::clip_height(f, from, false), to, true))
            .map(|p| p.truncate().as_dvec2())
            .collect();
        let base = if bumped.len() >= 3 { bumped } else { whole };
        let round = (0..8).map(|k| DVec2::from_angle(k as f64 * std::f64::consts::FRAC_PI_4) * RADIUS);
        let wide: Vec<DVec2> = base.iter().flat_map(|p| round.clone().map(move |r| *p + r)).collect();
        let outline = simpler(hull(wide));
        Some(Footprint { outline, low: ground - 1.0, high: to as f64 })
    }

    /// Puts a polygon in, drawn corner by corner: one step. Near the
    /// navmesh's vertices and edges its corners go on them, and it's joined to
    /// what it meets there.
    pub fn add_polygon(&mut self, outline: &[Vec3]) -> Result<Cut, String> {
        let first = drawn_order(outline)?;
        let box_of =
            |c: &[Vec3]| c.iter().fold((Vec2::MAX, Vec2::MIN), |(l, h), p| (l.min(p.truncate()), h.max(p.truncate())));
        let (lo, hi) = box_of(&first);
        // What it meets around.
        let mut around: Vec<Near> = Vec::new();
        let cells = cells_in((lo, hi));
        let mut any = false;
        for (name, _) in &cells {
            let Ok(doc) = self.open_navmesh(*name) else { continue };
            any = true;
            let nm = &doc.root;
            for (i, Shape { c, side }) in polygons_in(nm, (lo - 4.0, hi + 4.0)) {
                let Some(p) = nm.polygons.as_ref().and_then(|p| p.get(i as usize)) else { continue };
                let corners = c.iter().map(|c| c.as_vec3()).collect();
                around.push(Near { navmesh: *name, corners, side, attributes: *p });
            }
        }
        if !any {
            return Err("There's no navmesh in this cell of the map to add it to".into());
        }
        let parts = drawn(&along_vertices(&snapped(&first, &around), &around))?;
        let done = self.replan("Add navmesh polygon", &cells, stitch::NEAR, |nm, name| {
            let cutter = Cutter::new(nm);
            let region = stitch::Region {
                min: Vec2::new(nm.aabb_min[0], nm.aabb_min[1]),
                max: Vec2::new(nm.aabb_max[0], nm.aabb_max[1]),
                z_min: f32::MIN,
                z_max: f32::MAX,
            };
            // The cell's part of each.
            let parts: Vec<Vec<DVec3>> = parts
                .iter()
                .map(|p| stitch::inside_part(&p.iter().map(|c| c.as_vec3()).collect::<Vec<_>>(), &region))
                .map(|p| {
                    // Where it crosses the cell's side, on this cell's vertex
                    // rather than the next one's.
                    let own = |p: DVec3| {
                        let near = around.iter().filter(|n| n.navmesh == name).flat_map(|n| &n.corners);
                        let near = near.filter(|q| q.as_dvec3().distance(p) < 2.0 * GRID);
                        near.min_by(|a, b| a.as_dvec3().distance(p).total_cmp(&b.as_dvec3().distance(p))).copied()
                    };
                    let on =
                        |c: &Vec3| own(c.as_dvec3()).map_or_else(|| cutter.on_grid(c.as_dvec3()), |q| q.as_dvec3());
                    let mut c: Vec<DVec3> = p.iter().map(on).collect();
                    c.dedup();
                    while c.len() > 1 && c.first() == c.last() {
                        c.pop();
                    }
                    c
                })
                .filter(|p| p.len() >= 3 && !sliver(p))
                .collect();
            let outlines: Vec<Outline> =
                parts.iter().map(|p| Outline { filled: p.clone(), ..Outline::drawn(p) }).collect();
            let mut plan = Plan::cut_out(nm, &outlines);
            let free = plan.free_edges(nm, (lo - 1.0, hi + 1.0));
            let parts: Vec<Vec<Vec3>> = parts.iter().map(|p| p.iter().map(|c| c.as_vec3()).collect()).collect();
            let inner =
                |a: Vec3, b: Vec3| parts.iter().any(|p| (0..p.len()).any(|k| p[k] == b && p[(k + 1) % p.len()] == a));
            for p in &parts {
                let corners = along_free(p, &free, 2.0 * GRID as f32, &inner);
                plan.share(nm, &corners, &free);
                let attributes = drawn_attributes(&corners, &around);
                plan.made.push(Made { sides: vec![Side::Drawn; corners.len()], corners, attributes, drawn: true });
            }
            plan
        })?;
        if done.added == 0 {
            return Err("It's too small for a polygon".into());
        }
        Ok(done)
    }
}

/// An outline counter-clockwise, without corners at the same place.
fn drawn_order(outline: &[Vec3]) -> Result<Vec<Vec3>, String> {
    let mut c: Vec<Vec3> = outline.to_vec();
    c.dedup_by(|a, b| a.truncate().distance(b.truncate()) < 0.02);
    while c.len() > 1 && c[0].truncate().distance(c[c.len() - 1].truncate()) < 0.02 {
        c.pop();
    }
    if c.len() < 3 {
        return Err("Draw three corners at least".into());
    }
    let d: Vec<DVec3> = c.iter().map(|p| p.as_dvec3()).collect();
    if crosses_itself(&d) {
        return Err("The outline crosses itself".into());
    }
    if area(&d) < 0.0 {
        c.reverse();
    }
    Ok(c)
}

/// An outline as convex parts.
fn drawn(outline: &[Vec3]) -> Result<Vec<Vec<DVec3>>, String> {
    let c: Vec<DVec3> = drawn_order(outline)?.iter().map(|p| p.as_dvec3()).collect();
    if sliver(&c) {
        return Err("The outline is too small".into());
    }
    Ok(convex_parts(&c))
}

/// A polygon around a drawn one.
struct Near {
    navmesh: u32,
    corners: Vec<Vec3>,
    side: Vec<Side>,
    attributes: NavmeshPolygon,
}

impl Near {
    fn edges(&self) -> impl Iterator<Item = Free> {
        let n = self.corners.len();
        (0..n).map(move |i| Free { from: self.corners[i], to: self.corners[(i + 1) % n], side: self.side[i] })
    }
}

/// The corners put on the vertices and edges they are near, and the ones on
/// the navmesh at its height.
fn snapped(c: &[Vec3], around: &[Near]) -> Vec<Vec3> {
    let near = SNAP as f32;
    c.iter()
        .map(|p| {
            let level = |q: &Vec3| (q.z - p.z).abs() < DRAWN_HEIGHT;
            let off = |q: &Vec3| q.truncate().distance(p.truncate());
            let vertex = around.iter().flat_map(|n| &n.corners).filter(|q| level(q) && off(q) < near);
            if let Some(v) = vertex.min_by(|a, b| off(a).total_cmp(&off(b))) {
                return *v;
            }
            let on = around.iter().flat_map(|n| n.edges()).map(|f| {
                let ab = (f.to - f.from).truncate();
                let t = (p.truncate() - f.from.truncate()).dot(ab) / ab.length_squared().max(1e-9);
                f.from.lerp(f.to, t.clamp(0.0, 1.0))
            });
            if let Some(q) = on.filter(|q| level(q) && off(q) < near).min_by(|a, b| off(a).total_cmp(&off(b))) {
                return q;
            }
            let under = around.iter().filter(|n| stitch::distance_to(&n.corners, p.truncate()) == 0.0).map(|n| {
                let c: Vec<DVec3> = n.corners.iter().map(|c| c.as_dvec3()).collect();
                p.truncate().extend(height(&c, p.truncate().as_dvec2()) as f32)
            });
            under.filter(level).min_by(|a, b| a.distance(*p).total_cmp(&b.distance(*p))).unwrap_or(*p)
        })
        .collect()
}

/// The corners, with those of the navmesh's outer edges along the sides; and
/// without those that only get in their way: a hair from the next one, or from
/// the line between the two beside.
fn along_vertices(c: &[Vec3], around: &[Near]) -> Vec<Vec3> {
    let mut with = along_free(c, &free(around.iter().flat_map(|n| n.edges()).collect()), ALONG, &|_, _| false);
    // Only when it still goes around once.
    if crosses_itself(&with.iter().map(|p| p.as_dvec3()).collect::<Vec<_>>()) {
        with = c.to_vec();
    }
    let vertex = |p: &Vec3| around.iter().any(|n| n.corners.contains(p));
    let mut i = 0;
    while i < with.len() && with.len() > 3 {
        let n = with.len();
        let (a, p, b) = (with[(i + n - 1) % n].truncate(), with[i].truncate(), with[(i + 1) % n].truncate());
        let off = (b - a).perp_dot(p - a).abs() / (b - a).length().max(1e-6);
        let close = a.distance(p).min(p.distance(b)) < SNAP as f32;
        if !vertex(&with[i]) && (close || off < 2.0 * GRID as f32) {
            with.remove(i);
        } else {
            i += 1;
        }
    }
    with
}

/// A drawn polygon's attributes: those that say what's there from the one
/// that was under its middle, or the nearest; the rest from its shape.
fn drawn_attributes(corners: &[Vec3], around: &[Near]) -> NavmeshPolygon {
    let middle = corners.iter().sum::<Vec3>() / corners.len() as f32;
    let far = |c: &[Vec3]| {
        let z = height(&c.iter().map(|p| p.as_dvec3()).collect::<Vec<_>>(), middle.truncate().as_dvec2()) as f32;
        stitch::distance_to(c, middle.truncate()) + (z - middle.z).abs()
    };
    let like =
        around.iter().map(|n| (far(&n.corners), &n.attributes)).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, p)| p);
    let (size, normal) = shape(corners);
    let mut p = NavmeshPolygon::default();
    let mut flags = 0;
    if let Some(l) = like {
        flags = l.flags() & (INHERITED | poly_flags::INTERIOR);
        p.set_audio_properties(l.audio_properties());
        p.set_water_depth(l.water_depth());
    }
    if size < SMALL_AREA {
        flags |= poly_flags::SMALL;
    }
    if flags & poly_flags::STAIRS == 0 && degrees(normal) > STEEP {
        flags |= poly_flags::STEEP_SLOPE;
    }
    p.set_flags(flags);
    p.set_u30a(normal_code(normal));
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Vec<DVec3> {
        vec![DVec3::new(x, y, 0.0), DVec3::new(x + w, y, 0.0), DVec3::new(x + w, y + h, 0.0), DVec3::new(x, y + h, 0.0)]
    }

    fn all(p: &[Vec<DVec3>]) -> f64 {
        p.iter().map(|p| area(p)).sum()
    }

    /// A navmesh cell from (0, 0), 150 m wide.
    fn cell() -> Navmesh {
        Navmesh { aabb_max: [150.0, 150.0, 50.0], extents: [150.0, 150.0, 50.0, 0.0], ..Default::default() }
    }

    fn shape_at(c: Vec<DVec3>) -> Shape {
        let side = (0..c.len() as u32).map(|k| Side::old(k, (k + 1) % c.len() as u32)).collect();
        Shape { c, side }
    }

    #[test]
    fn lines_cut_and_snap() {
        let nm = cell();
        let cutter = Cutter::new(&nm);
        let square = shape_at(rect(10.0, 10.0, 4.0, 4.0));
        let cut = |x0: f64, y0: f64, x1: f64, y1: f64| {
            cutter.cut(&square, DVec2::new(x0, y0), DVec2::new(x1, y1), SNAP, &[], &|_| None)
        };
        let h = cut(11.0, 0.0, 11.0, 20.0);
        assert!((area(&h.left.c) - 4.0).abs() < 0.01 && (area(&h.right.c) - 12.0).abs() < 0.01);
        // Its two new corners are on the old edges they crossed, and the new
        // edge is the same for both.
        assert_eq!(h.made.iter().map(|m| m.0).collect::<Vec<_>>(), [Side::old(0, 1), Side::old(2, 3)]);
        let line = |s: &Shape| s.side.iter().filter(|s| **s == Side::Cut(0)).count();
        assert_eq!((line(&h.left), line(&h.right), h.left.c.len(), h.right.c.len()), (1, 1, 4, 4));
        // 3 cm from a side: along it, so nothing's cut off.
        let h = cut(10.03, 0.0, 10.03, 20.0);
        assert_eq!((area(&h.left.c), area(&h.right.c), h.made.len()), (0.0, 16.0, 0));
        // Corner to corner.
        let h = cut(9.0, 9.0, 15.0, 15.02);
        assert_eq!((h.left.c.len(), h.right.c.len(), h.made.len()), (3, 3, 0));
    }

    #[test]
    fn outlines_cut_out() {
        let nm = cell();
        let square = shape_at(rect(10.0, 10.0, 4.0, 4.0));
        let outside = |c: Vec<DVec3>| Cutter::new(&nm).outside(&square, &Outline::drawn(&c));
        let left = |c: Vec<DVec3>| outside(c).unwrap().iter().map(|s| area(&s.c)).sum::<f64>();
        // In the middle: four pieces around.
        let p = outside(rect(11.0, 11.0, 2.0, 2.0)).unwrap();
        assert_eq!(p.len(), 4);
        assert!((left(rect(11.0, 11.0, 2.0, 2.0)) - 12.0).abs() < 0.02);
        assert!(p.iter().all(|p| concavity(&p.c) < 0.005 && area(&p.c) > 0.0));
        // Over a side, all of it, beside it, and a metre and a half over it.
        assert!((left(rect(13.0, 9.0, 4.0, 6.0)) - 12.0).abs() < 0.02);
        assert!(outside(rect(9.0, 9.0, 6.0, 6.0)).unwrap().is_empty());
        assert!(outside(rect(14.0, 10.0, 4.0, 4.0)).is_none());
        assert!(outside(rect(11.0, 11.0, 2.0, 2.0).into_iter().map(|p| p + DVec3::Z * 1.5).collect()).is_none());
    }

    #[test]
    fn concave_outlines_in_convex_parts() {
        // An L.
        let l: Vec<DVec3> = [(0.0, 0.0), (4.0, 0.0), (4.0, 1.0), (1.0, 1.0), (1.0, 4.0), (0.0, 4.0)]
            .map(|(x, y)| DVec3::new(x, y, 0.0))
            .to_vec();
        let p = convex_parts(&l);
        assert_eq!(p.len(), 2);
        assert!((all(&p) - 7.0).abs() < 1e-9 && p.iter().all(|p| concavity(p) < 1e-9));
        // A circle of 24 corners: no part with more than 10.
        let c: Vec<DVec3> =
            (0..24).map(|k| DVec2::from_angle(k as f64 * std::f64::consts::TAU / 24.0).extend(0.0)).collect();
        let p = convex_parts(&c);
        assert!(p.iter().all(|p| p.len() <= MOST_CORNERS) && (all(&p) - area(&c)).abs() < 1e-9);
        let bow = [(0.0, 0.0), (2.0, 2.0), (2.0, 0.0), (0.0, 2.0)].map(|(x, y)| Vec3::new(x, y, 0.0));
        assert!(drawn(&bow).is_err());
    }

    #[test]
    fn hulls_get_simpler() {
        let mut points: Vec<DVec2> = rect(0.0, 0.0, 4.0, 2.0).iter().map(|p| p.truncate()).collect();
        points.push(DVec2::ONE);
        let round = (0..8).map(|k| DVec2::from_angle(k as f64 * std::f64::consts::FRAC_PI_4) * 0.1);
        let wide: Vec<DVec2> = points.iter().flat_map(|p| round.clone().map(move |r| *p + r)).collect();
        assert_eq!(hull(points).len(), 4);
        let h = hull(wide);
        assert_eq!(h.len(), 12);
        // Its cut corners go: a rectangle again.
        let s = simpler(h);
        assert_eq!(s.len(), 4);
        assert!((area(&s.iter().map(|p| p.extend(0.0)).collect::<Vec<_>>()) - 4.2 * 2.2).abs() < 1e-6);
    }
}
