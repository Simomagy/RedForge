//! The C#'s selection modes ("Entity", "Light", "Physics"...): every mode but
//! "Entity" shows helpers over the map (collisions, navmeshes, occluders,
//! interiors' rooms...), and what's hovered and selected is one of them.
//!
//! A mode's helpers are [`HelperPart`]s: a mesh, where it goes and its
//! colour, and what Properties shows of it. Each mode's source makes them for
//! what's streamed around the camera ([`Helpers::collect`]).

mod amv;
mod entities;
mod fields;
mod maps;
pub mod navmesh;
pub(crate) mod physics;
mod scenario;
pub mod shapes;

use std::sync::Arc;

use glam::{Mat4, Vec3};
use rf_render::{GpuModel, HelperMesh};

use crate::game::Game;
use crate::viewers::Gpu;
pub use entities::light_entity;
pub use shapes::Shapes;

/// `RDR2Map.GetSelectionModes`, in its order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    #[default]
    Entity,
    Light,
    Physics,
    Navmesh,
    Skeleton,
    Occlusion,
    InteriorInstance,
    TimeCycleModifier,
    AmbientMaskVolume,
    Scenario,
}

impl Mode {
    pub const ALL: [Mode; 10] = [
        Mode::Entity,
        Mode::Light,
        Mode::Physics,
        Mode::Navmesh,
        Mode::Skeleton,
        Mode::Occlusion,
        Mode::InteriorInstance,
        Mode::TimeCycleModifier,
        Mode::AmbientMaskVolume,
        Mode::Scenario,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Entity => "Entity",
            Mode::Light => "Light",
            Mode::Physics => "Physics",
            Mode::Navmesh => "Navmesh",
            Mode::Skeleton => "Skeleton",
            Mode::Occlusion => "Occlusion",
            Mode::InteriorInstance => "Interior Instance",
            Mode::TimeCycleModifier => "Time Cycle Modifier",
            Mode::AmbientMaskVolume => "Ambient Mask Volume",
            Mode::Scenario => "Scenario",
        }
    }

    /// Whether it needs the entities in view and their models
    /// ([`Collect::entities`]).
    pub fn wants_models(self) -> bool {
        matches!(self, Mode::Light | Mode::Skeleton)
    }

    /// What the mode shows, for its menu.
    pub fn tip(self) -> &'static str {
        match self {
            Mode::Entity => "Select the map's entities",
            Mode::Light => "Select the entities' lights",
            Mode::Physics => "The collisions: the world's and the entities'",
            Mode::Navmesh => {
                "The navigation meshes: select polygons to edit their flags, or Block them so that no path goes in or \
                 out; move them, or their vertices (N), with the gizmo"
            }
            Mode::Skeleton => "The skeletons of the entities that have one",
            Mode::Occlusion => {
                "The ymaps' box occluders and occlude models: move, rotate and scale them with the gizmo, Delete removes them"
            }
            Mode::InteriorInstance => "The interiors' rooms, portals and time cycle modifiers",
            Mode::TimeCycleModifier => "The ymaps' time cycle modifier boxes",
            Mode::AmbientMaskVolume => {
                "The ambient mask volumes, which darken the ambient light inside buildings: switch them off and edit \
                 them in the Inspector, move them with the gizmo, Delete removes them"
            }
            Mode::Scenario => "The scenario points",
        }
    }
}

/// Which helper a part is, the same from frame to frame: for hovering and
/// selecting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HelperKey {
    pub mode: Mode,
    /// What it's from: a ymap's name hash, a file's...
    pub source: u32,
    /// The kind of part in its source (each source numbers its own).
    pub group: u32,
    pub index: u32,
}

impl HelperKey {
    /// Whether the part is outlined whatever the hover and the selection are,
    /// as hovered (0) or selected (1): what's drawn over a navmesh to show
    /// its hovered and selected polygons.
    pub fn outline(&self) -> Option<usize> {
        match (self.mode, self.group) {
            (Mode::Navmesh, navmesh::group::HOVERED) => Some(0),
            (Mode::Navmesh, navmesh::group::SELECTED) => Some(1),
            _ => None,
        }
    }
}

/// What Properties shows of a part.
#[derive(Clone, Debug, Default)]
pub struct PartInfo {
    /// The C#'s `PartTypeName`: "Box Occluder", "Room"...
    pub type_name: String,
    pub name: String,
    /// What it's in: a ymap, an interior...
    pub owner: String,
    pub fields: Vec<(String, String)>,
}

impl PartInfo {
    /// The C#'s hover label of a part: its owner, then its name.
    pub fn label(&self) -> String {
        match (self.owner.is_empty(), self.name.is_empty()) {
            (false, false) => format!("{} : {}", self.owner, self.name),
            (false, true) => format!("{} : {}", self.owner, self.type_name),
            (true, false) => self.name.clone(),
            (true, true) => self.type_name.clone(),
        }
    }
}

/// One helper: a mesh drawn with a transform and a colour (which multiplies
/// the mesh's own).
#[derive(Clone)]
pub struct HelperPart {
    pub key: HelperKey,
    pub mesh: Arc<HelperMesh>,
    pub transform: Mat4,
    /// Straight RGBA.
    pub colour: [u8; 4],
    /// A sphere around it in world space, for culling.
    pub centre: Vec3,
    pub radius: f32,
    pub info: Arc<PartInfo>,
}

/// An entity in view with its model loaded, for the modes that show what
/// the entities have (lights, skeletons).
pub struct VisibleModel {
    pub id: rf_world::EntityId,
    pub archetype: u32,
    pub transform: Mat4,
    pub model: Arc<GpuModel>,
}

/// What a mode's source has to make its parts from.
pub struct Collect<'a> {
    pub gpu: &'a Gpu,
    pub game: &'a Arc<Game>,
    pub world: &'a rf_world::World,
    /// The documents open: navmeshes are drawn from them.
    pub editor: &'a rf_editor::Editor,
    /// Navmesh made but not applied: drawn in place of the navmeshes it
    /// changes.
    pub navmesh_preview: Option<&'a rf_editor::navgen::MadeNavmesh>,
    /// The navmeshes whose vertices are dragged, as they'd be now.
    pub navmesh_moving: &'a [(u32, Arc<rf_formats::formats::ynv::Navmesh>)],
    /// The selected and hovered helpers, for the modes that draw them.
    pub selected: &'a [HelperKey],
    pub hover: Option<HelperKey>,
    /// "Colour by flag" of the navmeshes: polygons with these flags stand out.
    pub highlight: Option<u64>,
    /// What's drawn over the navmeshes ([`navmesh::overlay`] bits).
    pub overlays: u8,
    /// The camera, which the streamed modes load around.
    pub eye: Vec3,
    /// With [`Mode::wants_models`]: the entities in view.
    pub entities: &'a [VisibleModel],
}

/// The modes' sources, and the parts of the last [`Helpers::collect`].
#[derive(Default)]
pub struct Helpers {
    pub shapes: Shapes,
    maps: maps::MapParts,
    entities: entities::EntityParts,
    physics: physics::Physics,
    navmesh: navmesh::Navmesh,
    scenario: scenario::Scenario,
    amv: amv::AmbientMasks,
    pub parts: Vec<HelperPart>,
}

impl Helpers {
    /// The parts `mode` shows now (none for "Entity").
    pub fn collect(&mut self, mode: Mode, c: &Collect) -> &[HelperPart] {
        self.parts.clear();
        match mode {
            Mode::Occlusion | Mode::InteriorInstance | Mode::TimeCycleModifier => {
                self.maps.collect(mode, c, &mut self.shapes, &mut self.parts)
            }
            Mode::Physics => self.physics.collect(c, &mut self.shapes, &mut self.parts),
            Mode::Navmesh => self.navmesh.collect(c, &mut self.shapes, &mut self.parts),
            Mode::Scenario => self.scenario.collect(c, &mut self.shapes, &mut self.parts),
            Mode::AmbientMaskVolume => self.amv.collect(c, &mut self.shapes, &mut self.parts),
            Mode::Light | Mode::Skeleton => self.entities.collect(mode, c, &mut self.shapes, &mut self.parts),
            Mode::Entity => {}
        }
        &self.parts
    }

    /// The navmesh polygon under a point of a navmesh's surface (`key` is any
    /// of its parts).
    pub fn navmesh_polygon(&self, key: HelperKey, point: Vec3) -> Option<HelperKey> {
        (key.mode == Mode::Navmesh).then(|| self.navmesh.polygon_at(key.source, point))?
    }

    /// The navmesh polygons whose middle the camera sees in a box of the view
    /// (normalised device coordinates).
    pub fn navmesh_polygons_in(
        &self,
        view: &rf_render::CameraView,
        min: glam::Vec2,
        max: glam::Vec2,
    ) -> Vec<HelperKey> {
        self.navmesh.polygons_in(view, min, max)
    }

    /// The navmesh vertex nearest a point of the view (normalised device
    /// coordinates), within `reach` of it and not behind what the mouse
    /// points at (`depth` from the eye).
    pub fn navmesh_vertex(
        &self,
        view: &rf_render::CameraView,
        at: glam::Vec2,
        reach: glam::Vec2,
        depth: Option<f32>,
    ) -> Option<HelperKey> {
        self.navmesh.vertex_at(view, at, reach, depth)
    }

    /// The place on a navmesh edge nearest a point of the view, within `reach`
    /// of it and near `point`.
    pub fn navmesh_edge(
        &self,
        view: &rf_render::CameraView,
        at: glam::Vec2,
        reach: glam::Vec2,
        point: Vec3,
    ) -> Option<Vec3> {
        self.navmesh.edge_at(view, at, reach, point)
    }

    /// The navmesh vertices the camera sees in a box of the view.
    pub fn navmesh_vertices_in(
        &self,
        view: &rf_render::CameraView,
        min: glam::Vec2,
        max: glam::Vec2,
    ) -> Vec<HelperKey> {
        self.navmesh.vertices_in(view, min, max)
    }

    /// Where a navmesh vertex is drawn, and whether it's one that stays.
    pub fn navmesh_vertex_place(&self, key: HelperKey) -> Option<(Vec3, bool)> {
        (key.mode == Mode::Navmesh && key.group == navmesh::group::VERTEX).then(|| self.navmesh.vertex(key))?
    }

    /// The navmesh vertices around a point, each with whether it stays.
    pub fn navmesh_vertices_near(&self, point: Vec3, reach: f32) -> Vec<(Vec3, bool)> {
        self.navmesh.vertices_near(point, reach)
    }

    /// What Properties and the hover label show of a helper: its part's, or a
    /// navmesh polygon's or vertex's.
    pub fn info(&self, key: HelperKey) -> Option<Arc<PartInfo>> {
        if key.mode == Mode::Navmesh && key.group == navmesh::group::POLYGON {
            return self.navmesh.polygon_info(key).map(Arc::new);
        }
        if key.mode == Mode::Navmesh && key.group == navmesh::group::VERTEX {
            return self.navmesh.vertex_info(key).map(Arc::new);
        }
        self.parts.iter().find(|p| p.key == key).map(|p| p.info.clone())
    }

    /// The parts of the last collect with these keys.
    pub fn parts_of<'a>(&'a self, keys: &'a [HelperKey]) -> impl Iterator<Item = &'a HelperPart> + 'a {
        self.parts.iter().filter(|p| keys.contains(&p.key))
    }
}

/// A colour as the C#'s `ColourF` (0-1), in bytes.
pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> [u8; 4] {
    [r, g, b, a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}
