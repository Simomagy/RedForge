//! The prebaked collision of the game's prop batches (its trees, bushes and
//! rocks). A batch instance has no collision of its own in game, whatever
//! its batch's `PreBakeCollision` (tested in RedM): its archetype's
//! collision is baked, placed, into the cell's static collision,
//! `<cell>__static_instance_<n>.ybn` for what peds, horses, vehicles and
//! foliage hit and `hi@<cell>__static_instance_<n>.ybn` for the detailed
//! mesh weapons hit (`CF_MAP_TYPE_WEAPON` alone). Those are composites of
//! BVH geometries, a child for each kind of collision (its type and include
//! flags), each polygon exactly the archetype's, placed by the instance
//! (checked on Valentine's birches, to a millimetre).
//!
//! So a deleted instance's collision stays there (an invisible wall), and a
//! placed one has none. [`pieces`] gives an instance's collision as the game
//! bakes it, [`cut`] takes it out of a static collision, [`bake`] makes a
//! static collision of placed instances like the game's.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat4, Vec3};
use rf_formats::formats::databag::DataBag;
use rf_formats::formats::ybn::{
    self, BoundMaterial, BoundPolygon, Bounds, BoundsShape, BoundsType, CompositeFlags, PolyCapsule, PolySphere,
    PolyTriangle, PolygonKind,
};
use rf_formats::hash::HashIndex;
use rf_formats::rpf8::Rpf8FileSystem;
use rf_game::GameData;
use rf_world::batch::{batch_list, instance_list, instance_transform};

/// `CF_MAP_TYPE_WEAPON`: alone, the detail only weapons hit, which goes in
/// the `hi@` file.
pub const WEAPON: u64 = 1 << 1;

/// The margin of the game's prebaked geometries.
const MARGIN: f32 = 0.005;

/// How close a polygon's points must be to a piece's to be it.
const SAME: f32 = 0.01;

/// A polygon of an instance's collision, in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub flags: CompositeFlags,
    pub material: BoundMaterial,
    pub shape: Shape,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Triangle([Vec3; 3]),
    Capsule([Vec3; 2], f32),
    Cylinder([Vec3; 2], f32),
    Sphere(Vec3, f32),
}

impl Shape {
    pub fn points(&self) -> &[Vec3] {
        match self {
            Shape::Triangle(p) => p,
            Shape::Capsule(p, _) | Shape::Cylinder(p, _) => p,
            Shape::Sphere(p, _) => std::slice::from_ref(p),
        }
    }

    pub fn radius(&self) -> f32 {
        match *self {
            Shape::Triangle(_) => 0.0,
            Shape::Capsule(_, r) | Shape::Cylinder(_, r) | Shape::Sphere(_, r) => r,
        }
    }

    fn same_kind(&self, o: &Shape) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(o)
    }

    /// Whether two shapes are one: the same kind and radius, the same points
    /// (a capsule's either way round, a triangle's in any turn).
    pub fn is(&self, o: &Shape) -> bool {
        if !self.same_kind(o) || (self.radius() - o.radius()).abs() > SAME {
            return false;
        }
        let (a, b) = (self.points(), o.points());
        let near = |x: Vec3, y: Vec3| x.distance(y) < SAME;
        let n = a.len();
        (0..n).any(|turn| (0..n).all(|i| near(a[i], b[(i + turn) % n])))
            || (n == 2 && near(a[0], b[1]) && near(a[1], b[0]))
    }

    /// Its box, grown by its radius.
    fn bounds(&self) -> (Vec3, Vec3) {
        let r = Vec3::splat(self.radius());
        let (lo, hi) = self.points().iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        (lo - r, hi + r)
    }
}

/// A child's (or root's) transform: the game keeps junk in the last row.
fn transform(b: &Bounds) -> Mat4 {
    let mut m = b.transform;
    (m[3], m[7], m[11], m[15]) = (0.0, 0.0, 0.0, 1.0);
    Mat4::from_cols_array(&m)
}

/// How much a transform scales lengths across (a capsule's radius).
fn scale_of(m: &Mat4) -> f32 {
    m.x_axis.truncate().length()
}

/// An archetype's collision placed by `place`, as the game prebakes it: every
/// polygon of its geometries, and its capsules and spheres on their own as
/// polygons. Each piece takes its composite child's flags.
pub fn pieces(bounds: &Bounds, place: Mat4) -> Vec<Piece> {
    let mut out = Vec::new();
    add(bounds, place, bounds.composite_flags1, &mut out);
    out
}

fn add(b: &Bounds, parent: Mat4, flags: CompositeFlags, out: &mut Vec<Piece>) {
    let m = parent * transform(b);
    let s = scale_of(&m);
    let flags = if b.composite_flags1 != CompositeFlags::default() { b.composite_flags1 } else { flags };
    let own = BoundMaterial { data1: b.material, data2: b.material2 };
    match &b.shape {
        BoundsShape::Composite(c) => {
            for child in c.children.iter().flatten().flatten() {
                add(child, m, flags, out);
            }
        }
        BoundsShape::Geometry(g) | BoundsShape::GeometryBvh(g, _) => {
            let vertices = g.vertices.as_deref().unwrap_or_default();
            let materials = g.materials.as_deref().unwrap_or_default();
            let centre = Vec3::from(g.center_geom);
            let v = |i: u16| vertices.get(i as usize).map(|p| m.transform_point3(Vec3::from(*p) + centre));
            for p in &g.polygons {
                let material =
                    usize::try_from(p.material_index).ok().and_then(|i| materials.get(i)).copied().unwrap_or(own);
                let shape = match p.kind {
                    PolygonKind::Triangle(t) => match [t.vert_index1, t.vert_index2, t.vert_index3].map(v) {
                        [Some(a), Some(b), Some(c)] => Shape::Triangle([a, b, c]),
                        _ => continue,
                    },
                    PolygonKind::Capsule(c) => match (v(c.vert_index1), v(c.vert_index2)) {
                        (Some(a), Some(b)) => Shape::Capsule([a, b], c.capsule_radius * s),
                        _ => continue,
                    },
                    PolygonKind::Cylinder(c) => match (v(c.vert_index1), v(c.vert_index2)) {
                        (Some(a), Some(b)) => Shape::Cylinder([a, b], c.capsule_radius * s),
                        _ => continue,
                    },
                    PolygonKind::Sphere(sp) => match v(sp.vert_index) {
                        Some(c) => Shape::Sphere(c, sp.sphere_radius * s),
                        None => continue,
                    },
                    // The game's trees have none.
                    PolygonKind::Box(_) | PolygonKind::Other(_) => continue,
                };
                out.push(Piece { flags, material, shape });
            }
        }
        // A capsule on its own lies along its Y axis, its radius its margin,
        // its ends inside its box by that (`half_height` is sometimes less:
        // the box is what the game bakes, checked on the birches).
        BoundsShape::Capsule(_) => {
            let (lo, hi) = (Vec3::from(b.box_min), Vec3::from(b.box_max));
            let centre = (lo + hi) * 0.5;
            let half = Vec3::new(0.0, ((hi.y - lo.y) * 0.5 - b.margin).max(0.0), 0.0);
            let shape =
                Shape::Capsule([m.transform_point3(centre - half), m.transform_point3(centre + half)], b.margin * s);
            out.push(Piece { flags, material: own, shape });
        }
        _ if b.bounds_type == BoundsType::Sphere => {
            let shape = Shape::Sphere(m.transform_point3(Vec3::from(b.box_center)), b.sphere_radius * s);
            out.push(Piece { flags, material: own, shape });
        }
        _ => log::debug!("a {:?} bound in a prop's collision isn't prebaked", b.bounds_type),
    }
}

/// The pieces by where their first point is, in 2 m cells, to find them by a
/// polygon's.
struct Index<'a> {
    cells: HashMap<[i32; 3], Vec<&'a Piece>>,
}

const CELL: f32 = 2.0;

fn cell(p: Vec3) -> [i32; 3] {
    (p / CELL).floor().as_ivec3().to_array()
}

impl<'a> Index<'a> {
    fn new(pieces: &'a [Piece]) -> Self {
        let mut cells: HashMap<[i32; 3], Vec<&Piece>> = HashMap::new();
        for p in pieces {
            for q in p.shape.points() {
                cells.entry(cell(*q)).or_default().push(p);
            }
        }
        Index { cells }
    }

    fn has(&self, s: &Shape) -> bool {
        self.cells.get(&cell(s.points()[0])).is_some_and(|l| l.iter().any(|p| p.shape.is(s)))
    }
}

/// A geometry's polygon in the world, as a shape.
fn polygon_shape(p: &BoundPolygon, v: &dyn Fn(u16) -> Option<Vec3>) -> Option<Shape> {
    Some(match p.kind {
        PolygonKind::Triangle(t) => Shape::Triangle([v(t.vert_index1)?, v(t.vert_index2)?, v(t.vert_index3)?]),
        PolygonKind::Capsule(c) => Shape::Capsule([v(c.vert_index1)?, v(c.vert_index2)?], c.capsule_radius),
        PolygonKind::Cylinder(c) => Shape::Cylinder([v(c.vert_index1)?, v(c.vert_index2)?], c.capsule_radius),
        PolygonKind::Sphere(s) => Shape::Sphere(v(s.vert_index)?, s.sphere_radius),
        PolygonKind::Box(_) | PolygonKind::Other(_) => return None,
    })
}

/// Takes `pieces` out of a static collision (a composite of geometries in the
/// world, as the game's prebaked ones are): every polygon that is one of them
/// goes, and children left empty. The boxes stay as they were (the vertices
/// are kept relative to them). How many polygons went.
pub fn cut(root: &mut Bounds, pieces: &[Piece]) -> usize {
    let index = Index::new(pieces);
    let mut removed = 0;
    let parent = transform(root);
    let BoundsShape::Composite(c) = &mut root.shape else { return 0 };
    let Some(children) = c.children.as_mut() else { return 0 };
    for child in children.iter_mut() {
        let Some(b) = child.as_mut() else { continue };
        let m = parent * transform(b);
        let (BoundsShape::Geometry(g) | BoundsShape::GeometryBvh(g, _)) = &mut b.shape else { continue };
        let vertices = g.vertices.clone().unwrap_or_default();
        let centre = Vec3::from(g.center_geom);
        let v = |i: u16| vertices.get(i as usize).map(|p| m.transform_point3(Vec3::from(*p) + centre));
        let before = g.polygons.len();
        g.polygons.retain(|p| !polygon_shape(p, &v).is_some_and(|s| index.has(&s)));
        removed += before - g.polygons.len();
    }
    children.retain(|b| match b.as_ref().map(|b| &b.shape) {
        Some(BoundsShape::Geometry(g) | BoundsShape::GeometryBvh(g, _)) => !g.polygons.is_empty(),
        _ => true,
    });
    removed
}

/// A geometry of pieces, in the world: its vertices and materials shared.
fn geometry(pieces: &[&Piece]) -> Bounds {
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    for p in pieces {
        let (a, b) = p.shape.bounds();
        (lo, hi) = (lo.min(a), hi.max(b));
    }
    let (lo, hi) = (lo - Vec3::splat(MARGIN), hi + Vec3::splat(MARGIN));
    let centre = (lo + hi) * 0.5;
    let mut b = Bounds::new(BoundsType::GeometryBvh);
    b.box_min = lo.into();
    b.box_max = hi.into();
    b.box_center = centre.into();
    b.sphere_center = centre.into();
    b.sphere_radius = (hi - lo).length() * 0.5;
    b.margin = MARGIN;
    b.mass = 1.0;
    b.inertia = [1.0; 3];
    b.composite_flags1 = pieces[0].flags;
    b.composite_flags2 = pieces[0].flags;
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut seen: HashMap<[u32; 3], u16> = HashMap::new();
    let mut vertex = |p: Vec3| -> u16 {
        let key = p.to_array().map(f32::to_bits);
        *seen.entry(key).or_insert_with(|| {
            vertices.push(p - centre);
            (vertices.len() - 1) as u16
        })
    };
    let mut materials: Vec<BoundMaterial> = Vec::new();
    let mut polygons = Vec::new();
    for p in pieces {
        let material_index = match materials.iter().position(|m| *m == p.material) {
            Some(i) => i,
            None => {
                materials.push(p.material);
                materials.len() - 1
            }
        } as i32;
        let kind = match p.shape {
            Shape::Triangle([a, b, c]) => PolygonKind::Triangle(PolyTriangle {
                vert_index1: vertex(a),
                vert_index2: vertex(b),
                vert_index3: vertex(c),
                ..Default::default()
            }),
            Shape::Capsule([a, b], r) => PolygonKind::Capsule(PolyCapsule {
                vert_index1: vertex(a),
                vert_index2: vertex(b),
                capsule_radius: r,
                ..Default::default()
            }),
            Shape::Cylinder([a, b], r) => PolygonKind::Cylinder(PolyCapsule {
                vert_index1: vertex(a),
                vert_index2: vertex(b),
                capsule_radius: r,
                ..Default::default()
            }),
            Shape::Sphere(c, r) => {
                PolygonKind::Sphere(PolySphere { vert_index: vertex(c), sphere_radius: r, ..Default::default() })
            }
        };
        polygons.push(BoundPolygon { kind, material_index });
    }
    if let BoundsShape::GeometryBvh(g, _) = &mut b.shape {
        g.center_geom = centre.into();
        g.vertices = Some(vertices.into_iter().map(Into::into).collect());
        g.materials = Some(materials);
        g.polygons = polygons;
    }
    b
}

/// A geometry holds at most this many vertices (they're indexed by `u16`);
/// more of one kind go in another child.
const MAX_VERTICES: usize = 60_000;

/// A static collision of `pieces`, as the game's prebaked ones are: a
/// composite of BVH geometries in the world, one for each kind of collision
/// (`None` without pieces).
pub fn bake(pieces: &[Piece]) -> Option<Bounds> {
    if pieces.is_empty() {
        return None;
    }
    let mut kinds: Vec<(CompositeFlags, Vec<&Piece>)> = Vec::new();
    for p in pieces {
        match kinds.iter_mut().find(|(f, list)| *f == p.flags && list.len() * 3 < MAX_VERTICES) {
            Some((_, list)) => list.push(p),
            None => kinds.push((p.flags, vec![p])),
        }
    }
    let children: Vec<Bounds> = kinds.iter().map(|(_, list)| geometry(list)).collect();
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    for c in &children {
        (lo, hi) = (lo.min(Vec3::from(c.box_min)), hi.max(Vec3::from(c.box_max)));
    }
    let centre = (lo + hi) * 0.5;
    let mut root = Bounds::new(BoundsType::Composite);
    root.box_min = lo.into();
    root.box_max = hi.into();
    root.box_center = centre.into();
    root.sphere_center = centre.into();
    root.sphere_radius = (hi - lo).length() * 0.5;
    root.margin = MARGIN;
    root.mass = children.len() as f32;
    root.inertia = [1.0; 3];
    if let BoundsShape::Composite(c) = &mut root.shape {
        c.children = Some(children.into_iter().map(Some).collect());
    }
    Some(root)
}

/// Pieces split as the game files them: what weapons alone hit (for the
/// `hi@` file), and the rest.
pub fn split(pieces: Vec<Piece>) -> (Vec<Piece>, Vec<Piece>) {
    pieces.into_iter().partition(|p| p.flags.type_flags != WEAPON)
}

/// A prop instance: its archetype and where it is.
pub type Instance = (u32, Mat4);

/// The archetype flags of what the game never prebakes: dynamic props
/// (`0x20000`: small trees, bushes), and props it bakes only sometimes
/// (`0xC00000`: scree rocks, baked when scaled up). Found on Valentine's cell
/// (l_09): without these, 99.9% of an archetype's pieces are in the static
/// collision; with `0x20000` none are.
const NOT_ALWAYS_BAKED: u32 = 0x20000 | 0xC0_0000;

/// Whether the game prebakes every instance of an archetype (by its flags):
/// a placed one has no collision otherwise.
pub fn always_prebaked(archetype_flags: u32) -> bool {
    archetype_flags & NOT_ALWAYS_BAKED == 0
}

/// Every instance of a ymap's prop batches.
pub fn instances(map: &DataBag) -> Vec<Instance> {
    let mut out = Vec::new();
    for batch in batch_list(map, false).into_iter().flatten().flatten() {
        let archetype = batch.hash("archetypeName");
        for item in instance_list(batch).into_iter().flatten().flatten() {
            out.push((archetype, Mat4::from_cols_array(&instance_transform(batch, false, item))));
        }
    }
    out
}

/// An instance as a key: its archetype and its transform to a millimetre.
fn key(i: &Instance) -> (u32, [i64; 12]) {
    let c = i.1.to_cols_array();
    let mut k = [0i64; 12];
    for (o, v) in k.iter_mut().zip(c[..3].iter().chain(&c[4..7]).chain(&c[8..11]).chain(&c[12..15])) {
        *o = (v * 1000.0).round() as i64;
    }
    (i.0, k)
}

/// What changed from `before` to `after`: the instances gone and the new ones
/// (a moved one is both).
pub fn diff(before: &[Instance], after: &[Instance]) -> (Vec<Instance>, Vec<Instance>) {
    let mut count: HashMap<(u32, [i64; 12]), i32> = HashMap::new();
    for i in before {
        *count.entry(key(i)).or_default() += 1;
    }
    let mut added = Vec::new();
    for i in after {
        match count.get_mut(&key(i)) {
            Some(n) if *n > 0 => *n -= 1,
            _ => added.push(*i),
        }
    }
    let mut left = count;
    let deleted = before
        .iter()
        .filter(|i| match left.get_mut(&key(i)) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        })
        .copied()
        .collect();
    (deleted, added)
}

/// A ymap's prop instances that changed from the game's.
pub struct MapEdits {
    /// The ymap's file name, without the extension.
    pub map: String,
    pub deleted: Vec<Instance>,
    pub added: Vec<Instance>,
}

/// The collision files edited prop batches need.
#[derive(Default)]
pub struct Collision {
    /// File name (with `.ybn`) and bytes: the game's static collisions with
    /// the deleted instances cut out, under their own names, and the placed
    /// ones' baked into `<ymap>_props_col` (`hi@` for the weapons' detail).
    pub files: Vec<(String, Vec<u8>)>,
    /// Polygons cut out of the game's.
    pub cut: usize,
    /// Placed instances baked.
    pub baked: usize,
    /// Placed instances left as they are: the game doesn't prebake their
    /// archetypes (it gives them collision of their own, or none).
    pub left: usize,
    /// Archetypes without collision, by name.
    pub without: Vec<String>,
}

/// The name a ymap's placed props' collision goes in.
pub fn baked_name(map: &str) -> String {
    format!("{map}_props_col")
}

fn piece_box(pieces: &[Piece]) -> (Vec3, Vec3) {
    pieces.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| {
        let (a, b) = p.shape.bounds();
        (lo.min(a), hi.max(b))
    })
}

fn overlaps(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> bool {
    a.0.cmple(b.1).all() && b.0.cmple(a.1).all()
}

/// The collision files for edited prop batches (see [`Collision`]): the
/// game's static collisions (`static_instance` files, `hi@` ones too) around
/// a deleted instance with its pieces cut out, and the placed instances of
/// archetypes the game always prebakes baked, by ymap.
pub fn collision(
    fs: &Rpf8FileSystem,
    hashes: &HashIndex,
    data: &GameData,
    edits: &[MapEdits],
) -> Result<Collision, String> {
    let mut out = Collision::default();
    let mut cache: HashMap<u32, Option<Arc<Bounds>>> = HashMap::new();
    let mut model = |a: u32| crate::navgen::collision::model_bounds(fs, hashes, data, a, &mut cache);

    // The deleted: cut out of the static collisions their boxes touch.
    let mut deleted: Vec<(Vec<Piece>, (Vec3, Vec3))> = Vec::new();
    for (a, m) in edits.iter().flat_map(|e| &e.deleted) {
        let Some(b) = model(*a) else { continue };
        let p = pieces(&b, *m);
        if !p.is_empty() {
            let bx = piece_box(&p);
            deleted.push((p, bx));
        }
    }
    if !deleted.is_empty() {
        for (hash, file) in data.stream_entries("ybn") {
            let name = fs.name(file).to_lowercase();
            if !name.contains("static_instance") {
                continue;
            }
            let Some(c) = data.bounds_cache.get(&hash) else { continue };
            let file_box = (Vec3::from(c.min), Vec3::from(c.max));
            let near: Vec<Piece> =
                deleted.iter().filter(|(_, bx)| overlaps(*bx, file_box)).flat_map(|(p, _)| p.iter().copied()).collect();
            if near.is_empty() {
                continue;
            }
            let bytes = fs.extract_loose(file).map_err(|e| format!("{name}: {e}"))?;
            let mut b = ybn::read(&bytes).map_err(|e| format!("{name}: {e}"))?;
            let n = cut(&mut b, &near);
            if n > 0 {
                out.cut += n;
                out.files.push((name.clone(), ybn::write(&b).map_err(|e| format!("{name}: {e}"))?));
            }
        }
    }

    // The placed: baked, by ymap.
    for e in edits {
        let mut all = Vec::new();
        for (a, m) in &e.added {
            let flags = data.archetypes.get(a).map_or(0, |x| x.flags);
            if !always_prebaked(flags) {
                out.left += 1;
                continue;
            }
            match model(*a) {
                Some(b) => {
                    all.extend(pieces(&b, *m));
                    out.baked += 1;
                }
                None => {
                    let n = hashes.name(*a);
                    if !out.without.contains(&n) {
                        out.without.push(n);
                    }
                }
            }
        }
        let (low, high) = split(all);
        let name = baked_name(&e.map);
        for (prefix, list) in [("", low), ("hi@", high)] {
            if let Some(b) = bake(&list) {
                let file = format!("{prefix}{name}.ybn");
                out.files.push((file.clone(), ybn::write(&b).map_err(|e| format!("{file}: {e}"))?));
            }
        }
    }
    Ok(out)
}

impl crate::Editor {
    /// The collision files the project's edited prop batches need (see
    /// [`collision`]), against the game's ymaps: what the export streams
    /// with them.
    pub fn batch_collision(&self) -> Result<Collision, String> {
        collision(&self.fs, &self.hashes, &self.data, &self.batch_edits())
    }

    /// What changed in the project's prop batches.
    pub fn batch_edits(&self) -> Vec<MapEdits> {
        let mut edits = Vec::new();
        for m in self.maps.values().filter(|m| m.in_project && m.exists) {
            let now = instances(&m.root);
            let game = match (&m.original, m.source) {
                (Some(o), _) => instances(o),
                (None, Some(f)) => {
                    let read =
                        self.fs.extract_loose(f).ok().and_then(|b| rf_formats::formats::meta::Meta::read(&b).ok());
                    read.and_then(|meta| meta.root).map(|r| instances(&r)).unwrap_or_default()
                }
                (None, None) => Vec::new(),
            };
            let (deleted, added) = diff(&game, &now);
            if !deleted.is_empty() || !added.is_empty() {
                edits.push(MapEdits { map: m.file_name.clone(), deleted, added });
            }
        }
        edits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rf_formats::formats::ybn;

    fn flags(t: u64) -> CompositeFlags {
        CompositeFlags { type_flags: t, include_flags: 0x123 }
    }

    fn capsule(at: Vec3) -> Piece {
        Piece {
            flags: flags(0x3c),
            material: BoundMaterial::default(),
            shape: Shape::Capsule([at, at + Vec3::Z * 3.0], 0.4),
        }
    }

    fn triangle(at: Vec3) -> Piece {
        Piece {
            flags: flags(WEAPON),
            material: BoundMaterial::default(),
            shape: Shape::Triangle([at, at + Vec3::X, at + Vec3::Z]),
        }
    }

    #[test]
    fn baked_collision_reads_back_and_is_cut() {
        let trees = [Vec3::new(-250.0, 860.0, 125.0), Vec3::new(-245.0, 862.0, 126.0)];
        let all: Vec<Piece> = trees.iter().flat_map(|t| [capsule(*t), triangle(*t)]).collect();
        let (low, high) = split(all.clone());
        assert_eq!((low.len(), high.len()), (2, 2));

        let baked = bake(&all).unwrap();
        let file = ybn::write(&baked).unwrap();
        let mut back = ybn::read(&file).unwrap();
        let found = pieces(&back, Mat4::IDENTITY);
        assert_eq!(found.len(), 4);
        for p in &all {
            assert!(found.iter().any(|f| f.shape.is(&p.shape) && f.flags.type_flags == p.flags.type_flags), "{p:?}");
        }

        // The first tree cut out: its two pieces go, the other's stay.
        assert_eq!(cut(&mut back, &[capsule(trees[0]), triangle(trees[0])]), 2);
        let left = pieces(&ybn::read(&ybn::write(&back).unwrap()).unwrap(), Mat4::IDENTITY);
        assert_eq!(left.len(), 2);
        assert!(left.iter().all(|p| p.shape.points()[0].distance(trees[1]) < 0.01));
        // Nothing of it left: no more goes.
        assert_eq!(cut(&mut back, &[capsule(trees[0])]), 0);
    }

    #[test]
    fn instances_moved_deleted_and_added() {
        let at = |x: f32| Mat4::from_translation(Vec3::new(x, 0.0, 0.0));
        let before = [(1, at(0.0)), (1, at(5.0)), (2, at(5.0)), (2, at(5.0))];
        // One of 1 moved, one of the two 2s gone, a 3 placed.
        let after = [(1, at(0.0)), (1, at(6.0)), (2, at(5.0)), (3, at(9.0))];
        let (deleted, added) = diff(&before, &after);
        let ids = |l: &[Instance]| l.iter().map(|(a, m)| (*a, m.w_axis.x as i32)).collect::<Vec<_>>();
        assert_eq!(ids(&deleted), [(1, 5), (2, 5)]);
        assert_eq!(ids(&added), [(1, 6), (3, 9)]);
        // A hair's move is none.
        assert!(diff(&before, &[(1, at(0.0002)), (1, at(5.0)), (2, at(5.0)), (2, at(5.0))]).0.is_empty());
        assert!(always_prebaked(0x2801_0000) && !always_prebaked(0x2803_0000) && !always_prebaked(0x30c0_0000));
    }

    #[test]
    fn shapes_match_either_way() {
        let a = Shape::Capsule([Vec3::ZERO, Vec3::Z], 0.5);
        assert!(a.is(&Shape::Capsule([Vec3::Z, Vec3::ZERO], 0.5)));
        assert!(!a.is(&Shape::Capsule([Vec3::Z, Vec3::ZERO], 0.6)));
        assert!(!a.is(&Shape::Cylinder([Vec3::ZERO, Vec3::Z], 0.5)));
        let t = Shape::Triangle([Vec3::ZERO, Vec3::X, Vec3::Y]);
        assert!(t.is(&Shape::Triangle([Vec3::X, Vec3::Y, Vec3::ZERO])));
        assert!(!t.is(&Shape::Triangle([Vec3::ZERO, Vec3::Y, Vec3::X * 2.0])));
    }
}
