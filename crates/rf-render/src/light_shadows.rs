//! Shadows of the map's lights (street lamps, interior lamps...): a cube of
//! depth maps around each of the few nearest lights that cast them in the
//! game, kept between frames. A light's maps are drawn again only when what
//! it lights changes (its casters, given as a key), or when its slot went to
//! another light.

use std::sync::Mutex;

use glam::camera::rh::{proj::directx, view};
use glam::{Mat4, Vec3};

use crate::targets::DEPTH_FORMAT;

/// How many lights have shadows at once.
pub const MAX_SHADOWED_LIGHTS: usize = 8;
/// Each face of a light's cube is this many texels square.
pub const LIGHT_SHADOW_SIZE: u32 = 512;
/// Where a light's maps start, in metres from it.
const NEAR: f32 = 0.05;

/// The cube's faces, by the axis they look along (+X, -X, +Y, -Y, +Z, -Z),
/// with their up directions. The lights shader picks a face the same way.
const FACES: [(Vec3, Vec3); 6] = [
    (Vec3::X, Vec3::Z),
    (Vec3::NEG_X, Vec3::Z),
    (Vec3::Y, Vec3::Z),
    (Vec3::NEG_Y, Vec3::Z),
    (Vec3::Z, Vec3::Y),
    (Vec3::NEG_Z, Vec3::Y),
];

/// A light that wants its shadows this frame.
#[derive(Clone, Copy, Debug)]
pub struct ShadowRequest {
    /// How far its maps reach.
    pub range: f32,
    /// What it lights: a new key draws its maps again.
    pub key: u64,
}

/// A request's slot, and whether its maps must be drawn this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub slot: usize,
    pub draw: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    key: Option<u64>,
    /// The frame it was last used in.
    used: u64,
}

/// Which slot holds which light's maps.
#[derive(Debug, Default)]
struct Slots {
    slots: [Slot; MAX_SHADOWED_LIGHTS],
    frame: u64,
}

impl Slots {
    /// Gives each request (at most [`MAX_SHADOWED_LIGHTS`]) a slot: the one
    /// that has its key if any, else a free one or the one unused longest.
    fn assign(&mut self, requests: &[ShadowRequest]) -> Vec<Assignment> {
        self.frame += 1;
        let frame = self.frame;
        let mut out: Vec<Option<Assignment>> = vec![None; requests.len().min(MAX_SHADOWED_LIGHTS)];
        for (i, r) in requests.iter().take(MAX_SHADOWED_LIGHTS).enumerate() {
            if let Some(slot) = self.slots.iter().position(|s| s.key == Some(r.key) && s.used != frame) {
                self.slots[slot].used = frame;
                out[i] = Some(Assignment { slot, draw: false });
            }
        }
        for (i, r) in requests.iter().take(MAX_SHADOWED_LIGHTS).enumerate() {
            if out[i].is_some() {
                continue;
            }
            let free = (0..MAX_SHADOWED_LIGHTS).filter(|&s| self.slots[s].used != frame);
            let Some(slot) = free.min_by_key(|&s| (self.slots[s].key.is_some(), self.slots[s].used)) else { break };
            self.slots[slot] = Slot { key: Some(r.key), used: frame };
            out[i] = Some(Assignment { slot, draw: true });
        }
        out.into_iter().map(|a| a.expect("a slot for every request")).collect()
    }
}

/// A face's projection, from a light's position (world minus the light) to
/// its map's clip space (depth 0 at [`NEAR`], 1 at the range).
pub fn face_view_proj(face: usize, range: f32) -> Mat4 {
    let (forward, up) = FACES[face];
    let proj = directx::perspective(std::f32::consts::FRAC_PI_2, 1.0, NEAR, range.max(NEAR * 2.0));
    proj * view::look_to_mat4(Vec3::ZERO, forward, up)
}

/// The maps of the shadowed lights, and which light has which.
pub(crate) struct LightShadows {
    /// All the faces, `slot * 6 + face`, for sampling.
    pub array: wgpu::TextureView,
    /// Each face alone, to draw into.
    pub faces: Vec<wgpu::TextureView>,
    /// Each slot's six face projections ([`face_view_proj`]), for sampling.
    pub matrices: wgpu::Buffer,
    pub sampler: wgpu::Sampler,
    slots: Mutex<Slots>,
}

impl LightShadows {
    pub fn new(device: &wgpu::Device) -> Self {
        let layers = (MAX_SHADOWED_LIGHTS * 6) as u32;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("light shadows"),
            size: wgpu::Extent3d { width: LIGHT_SHADOW_SIZE, height: LIGHT_SHADOW_SIZE, depth_or_array_layers: layers },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let array = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let faces = (0..layers)
            .map(|i| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: i,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let matrices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light shadow matrices"),
            size: (MAX_SHADOWED_LIGHTS * 6 * size_of::<Mat4>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("light shadows"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        Self { array, faces, matrices, sampler, slots: Mutex::default() }
    }

    /// This frame's slots for the requests; the matrices of slots drawn again
    /// are written.
    pub fn assign(&self, queue: &wgpu::Queue, requests: &[ShadowRequest]) -> Vec<Assignment> {
        let assigned = self.slots.lock().unwrap().assign(requests);
        for (r, a) in requests.iter().zip(&assigned).filter(|(_, a)| a.draw) {
            let m: [Mat4; 6] = std::array::from_fn(|f| face_view_proj(f, r.range));
            let at = (a.slot * 6 * size_of::<Mat4>()) as u64;
            queue.write_buffer(&self.matrices, at, bytemuck::cast_slice(&m));
        }
        assigned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(key: u64) -> ShadowRequest {
        ShadowRequest { range: 10.0, key }
    }

    #[test]
    fn lights_keep_their_maps_until_they_change() {
        let mut s = Slots::default();
        let first = s.assign(&[request(1), request(2)]);
        assert!(first.iter().all(|a| a.draw));
        assert_ne!(first[0].slot, first[1].slot);
        // The same lights, in another order: nothing drawn.
        let again = s.assign(&[request(2), request(1)]);
        assert_eq!(
            again,
            vec![Assignment { slot: first[1].slot, draw: false }, Assignment { slot: first[0].slot, draw: false }]
        );
        // Light 2's casters changed: its maps are drawn again, light 1's kept.
        let changed = s.assign(&[request(1), request(3)]);
        assert!(!changed[0].draw && changed[1].draw);
    }

    #[test]
    fn the_longest_unused_slot_goes_first() {
        let mut s = Slots::default();
        let all: Vec<_> = (0..MAX_SHADOWED_LIGHTS as u64).map(request).collect();
        s.assign(&all);
        // Every slot but key 0's used again; a new light takes key 0's.
        let fresh = s.assign(&all[1..]);
        assert!(fresh.iter().all(|a| !a.draw));
        let new = s.assign(&[request(100)]);
        assert_eq!(new[0], Assignment { slot: 0, draw: true });
    }

    #[test]
    fn each_face_sees_its_own_axis() {
        for (f, (axis, _)) in FACES.iter().enumerate() {
            let m = face_view_proj(f, 10.0);
            let c = m * (*axis * 5.0).extend(1.0);
            let ndc = c.truncate() / c.w;
            assert!(ndc.x.abs() < 1e-4 && ndc.y.abs() < 1e-4, "face {f}: {ndc}");
            assert!(ndc.z > 0.0 && ndc.z < 1.0);
        }
    }
}
