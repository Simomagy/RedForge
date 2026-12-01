//! The brush for trees, bushes, plants and rocks: painting and erasing the
//! instances of prop batches (`PropInstanceList`) in a circle on the ground,
//! as [`crate::grass`] does grass.
//!
//! - **Painting** puts instances of the types chosen (each as often as its
//!   weight says) no nearer each other, or what's there, than the spacing:
//!   on the ground, upright or leaning with it, at a random size and turn,
//!   in the target ymap's batch of each type (made if there's none), as
//!   Place puts one.
//! - **Erasing** takes the instances under the brush (all of them, or only
//!   the chosen types') out of the ymaps around; the game's
//!   `<cell>__trees_<n>` ones join the project.
//!
//! Exported, their collision follows them ([`crate::prebake`]). A stroke's
//! dabs are one undo step, as the grass brush's.

use glam::{Quat, Vec2, Vec3};
use rf_world::batch::{batch_list, instance_list, instance_transform};

use crate::Editor;
use crate::batches;
use crate::grass::{GrassBrush, Random};
use crate::placement::Placement;

/// What the brush paints or erases, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct PropBrush {
    /// Metres.
    pub radius: f32,
    /// 0 to 1: how many of the places found a dab fills, or of the
    /// instances under it it takes away.
    pub strength: f32,
    /// 0 to 1: the part of the radius, from the edge, that fades out.
    pub falloff: f32,
    /// Metres: no two instances nearer, nor nearer what's there.
    pub spacing: f32,
    /// What's painted, each with how often (any weight, relative).
    pub types: Vec<(u32, f32)>,
    /// A random size in this range.
    pub scale: [f32; 2],
    /// Leaning with the ground, rather than upright.
    pub lean: bool,
    /// Only on ground of the terrain's materials (grass, dirt, mud...).
    pub terrain_only: bool,
    /// Erasing only the chosen types.
    pub erase_chosen: bool,
}

impl Default for PropBrush {
    fn default() -> Self {
        Self {
            radius: 10.0,
            strength: 0.7,
            falloff: 0.3,
            spacing: 6.0,
            types: Vec::new(),
            scale: [0.8, 1.2],
            lean: false,
            terrain_only: true,
            erase_chosen: false,
        }
    }
}

impl PropBrush {
    /// The weight of a dab at a distance from its centre, as the grass
    /// brush's.
    pub fn weight(&self, distance: f32) -> f32 {
        GrassBrush { radius: self.radius, falloff: self.falloff, ..Default::default() }.weight(distance)
    }

    /// One of the types, picked by their weights with `r` in 0..1.
    fn pick(&self, r: f32) -> Option<u32> {
        let total: f32 = self.types.iter().map(|(_, w)| w.max(0.0)).sum();
        if total <= 0.0 {
            return self.types.first().map(|t| t.0);
        }
        let mut at = r * total;
        for (t, w) in &self.types {
            at -= w.max(0.0);
            if at <= 0.0 {
                return Some(*t);
            }
        }
        self.types.last().map(|t| t.0)
    }
}

/// An instance of a prop batch around: its ymap, its place, and where.
struct Near {
    map: u32,
    id: batches::InstanceRef,
    archetype: u32,
    at: Vec3,
}

impl Editor {
    /// The prop instances within `reach` of a point, of the ymaps in range.
    fn props_near(&self, centre: Vec2, reach: f32) -> Vec<Near> {
        let mut maps: Vec<u32> = self
            .world
            .visible_batches()
            .iter()
            .filter(|v| !v.batch.grass)
            .filter(|v| {
                let (lo, hi) = (v.batch.bounds.min, v.batch.bounds.max);
                centre.x + reach >= lo[0]
                    && centre.x - reach <= hi[0]
                    && centre.y + reach >= lo[1]
                    && centre.y - reach <= hi[1]
            })
            .map(|v| v.key.0)
            .collect();
        if let Some(t) = self.target {
            maps.push(t);
        }
        maps.sort_unstable();
        maps.dedup();
        let mut out = Vec::new();
        for map in maps {
            let root = match self.maps.get(&map) {
                Some(m) if m.exists => m.root.clone(),
                Some(_) => continue,
                None => {
                    let Some(file) = self.world.map_file(map) else { continue };
                    let Some(root) = self
                        .fs
                        .extract_loose(file)
                        .ok()
                        .and_then(|b| rf_formats::formats::meta::Meta::read(&b).ok())
                        .and_then(|m| m.root)
                    else {
                        continue;
                    };
                    std::sync::Arc::new(root)
                }
            };
            for (b, batch) in batch_list(&root, false).into_iter().flatten().enumerate() {
                let Some(batch) = batch else { continue };
                let archetype = batch.hash("archetypeName");
                for (i, item) in instance_list(batch).into_iter().flatten().enumerate() {
                    let Some(item) = item else { continue };
                    let m = instance_transform(batch, false, item);
                    let at = Vec3::new(m[12], m[13], m[14]);
                    if at.truncate().distance(centre) <= reach {
                        out.push(Near { map, id: (false, b as u32, i as u32), archetype, at });
                    }
                }
            }
        }
        out
    }

    /// Erases trees, bushes and rocks in the brush's circle around
    /// `centre`: a dab of a stroke. How many instances went.
    pub fn erase_props(&mut self, centre: Vec3, brush: &PropBrush, seed: u64) -> Result<usize, String> {
        let c = centre.truncate();
        let mut rng = Random::new(seed);
        let mut by_map: std::collections::HashMap<u32, Vec<batches::InstanceRef>> = Default::default();
        for n in self.props_near(c, brush.radius) {
            if brush.erase_chosen && !brush.types.iter().any(|(t, _)| *t == n.archetype) {
                continue;
            }
            let w = brush.weight(n.at.truncate().distance(c)) * brush.strength.clamp(0.0, 1.0);
            if w > 0.0 && rng.next() < w {
                by_map.entry(n.map).or_default().push(n.id);
            }
        }
        let mut total = 0;
        for (map, ids) in by_map {
            self.open(map)?;
            let mut root = (*self.maps[&map].root).clone();
            total += ids.len();
            let bounds = self.batch_bounds();
            batches::remove(&mut root, &ids, &bounds);
            drop(bounds);
            self.stroke_apply(map, root);
        }
        Ok(total)
    }

    /// Paints trees, bushes and rocks in the brush's circle around `centre`,
    /// into the target ymap: a dab of a stroke. How many were added.
    pub fn paint_props(&mut self, centre: Vec3, brush: &PropBrush, seed: u64) -> Result<usize, String> {
        if brush.types.is_empty() {
            return Err("choose what to paint".into());
        }
        let target = self.target_map()?;
        let c = centre.truncate();
        let mut rng = Random::new(seed);
        let spacing = brush.spacing.max(0.2);
        // What's there, and what this dab puts: none nearer than the spacing.
        let mut taken: Vec<Vec2> = self.props_near(c, brush.radius + spacing).iter().map(|n| n.at.truncate()).collect();
        let area = std::f32::consts::PI * brush.radius * brush.radius;
        let tries = ((area / (spacing * spacing) * 3.0).ceil() as usize).clamp(4, 2000);
        let mut placed: Vec<(u32, Placement)> = Vec::new();
        for _ in 0..tries {
            let (a, r) = (rng.next() * std::f32::consts::TAU, brush.radius * rng.next().sqrt());
            let p = c + Vec2::from_angle(a) * r;
            if rng.next() > brush.weight(r) || taken.iter().any(|t| t.distance(p) < spacing) {
                continue;
            }
            // Held back, it's still a place taken: a weaker dab is sparser.
            taken.push(p);
            if rng.next() > brush.strength.clamp(0.0, 1.0) {
                continue;
            }
            let Some(g) = self.ground_at(p, centre.z) else { continue };
            if brush.terrain_only && !g.terrain {
                continue;
            }
            let Some(archetype) = brush.pick(rng.next()) else { continue };
            let s = brush.scale[0] + (brush.scale[1] - brush.scale[0]) * rng.next();
            let turn = Quat::from_rotation_z(rng.next() * std::f32::consts::TAU);
            let up = if brush.lean {
                Quat::from_rotation_arc(Vec3::Z, g.normal.normalize_or(Vec3::Z))
            } else {
                Quat::IDENTITY
            };
            placed.push((
                archetype,
                Placement { position: g.position, orientation: up * turn, scale: Vec3::splat(s.max(0.05)) },
            ));
        }
        if placed.is_empty() {
            return Ok(0);
        }
        self.open(target)?;
        let mut root = (*self.maps[&target].root).clone();
        let mut made = 0;
        for (archetype, p) in &placed {
            let Some(lod_dist) = self.data.archetypes.get(archetype).map(|a| a.lod_dist) else {
                return Err(format!("{} isn't an archetype of the game's", self.hashes.name(*archetype)));
            };
            let bounds = self.batch_bounds();
            if batches::add(&mut root, *archetype, lod_dist, p, &bounds).is_some() {
                made += 1;
            }
        }
        self.stroke_apply(target, root);
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_by_weight() {
        let b = PropBrush { types: vec![(1, 3.0), (2, 1.0)], ..Default::default() };
        assert_eq!(b.pick(0.0), Some(1));
        assert_eq!(b.pick(0.74), Some(1));
        assert_eq!(b.pick(0.76), Some(2));
        assert_eq!(b.pick(1.0), Some(2));
        let none = PropBrush { types: vec![(5, 0.0)], ..Default::default() };
        assert_eq!(none.pick(0.5), Some(5));
        assert_eq!(PropBrush::default().pick(0.5), None);
    }
}
