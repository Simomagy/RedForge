//! Editing in the map: picking what's under the mouse, the selection's boxes,
//! the gizmo, and placing new entities.
//!
//! The controls follow the C# RedForge: right click selects (Ctrl adds or
//! removes; a left click selects too), left drag looks around or drags the
//! gizmo, Shift at the start of a gizmo drag drags copies. Q moves, E
//! rotates, T scales, P places, B paints or erases, V goes back to
//! plain selecting, `.` switches between world and object axes. The editing keys (undo, copy, delete...)
//! work wherever the focus is ([`Tools::edit_keys`]).

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Key, Pos2, Rect, Stroke};
use glam::{Mat4, Quat, Vec2, Vec3};
use rf_editor::navverts::{Moved, Reach};
use rf_editor::{AmvRef, Editor, EntityId, OccluderId, OccluderKind, Placement, PolyRef, VertexRef, occlusion};
use rf_formats::formats::ynv;
use rf_render::{CameraView, PickRequest};

use super::helpers::navmesh::{group, polygon_key, vertex_key};
use super::helpers::{HelperKey, HelperPart, Mode};
use transform_gizmo_egui::math::Transform;
use transform_gizmo_egui::{Gizmo, GizmoConfig, GizmoInteraction, GizmoMode, GizmoOrientation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Move,
    Rotate,
    Scale,
    /// Clicks place [`Tools::place_archetype`].
    Place,
    /// Dragging paints grass ([`Tools::grass`]), or trees and plants
    /// ([`Tools::props`]), or erases them.
    Brush,
    /// Clicks draw on the navmesh ([`Tools::draw`]), in "Navmesh" mode.
    Draw,
    /// The navmesh of the selected polygons' box made again from the
    /// collisions (the tool options bar's button); clicks select, as Select.
    Make,
}

/// The snapping steps the C# offers.
pub const MOVE_SNAPS: [f32; 8] = [0.0, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0];
pub const ANGLE_SNAPS: [f32; 6] = [0.0, 1.0, 5.0, 15.0, 45.0, 90.0];

pub struct Tools {
    pub tool: Tool,
    /// Gizmo axes along the selection's own instead of the world's.
    pub local: bool,
    /// Metres; 0 for none.
    pub snap_move: f32,
    /// Degrees; 0 for none.
    pub snap_angle: f32,
    pub place_archetype: Option<u32>,
    /// Turn of placed entities, radians.
    pub place_yaw: f32,
    gizmo: Gizmo,
    drag: Option<Drag>,
    /// Whether the left button went down on the gizmo: that drag isn't the camera's.
    gizmo_press: bool,
    /// Whether the gizmo has a selection to show this frame.
    gizmo_shown: bool,
    pub hover: Option<EntityId>,
    /// The selection mode, as the C#'s: every mode but "Entity" hovers and
    /// selects its helpers.
    pub mode: Mode,
    pub hover_helper: Option<HelperKey>,
    pub helper_selection: Vec<HelperKey>,
    /// "Colour by flag" in "Navmesh" mode: the polygons with these flags
    /// stand out.
    pub navmesh_highlight: Option<u64>,
    /// What's drawn over the navmeshes (`helpers::navmesh::overlay` bits).
    pub navmesh_overlays: u8,
    /// Where a box selection of navmesh polygons started (Ctrl+drag).
    pub navmesh_box: Option<egui::Pos2>,
    /// "Navmesh" mode hovers and selects vertices rather than polygons.
    pub navmesh_vertices: bool,
    /// Moved vertices stay on the collision under them.
    pub navmesh_ground: bool,
    /// The navmeshes whose vertices are dragged, as they'd be now.
    pub navmesh_moving: Vec<(u32, Arc<ynv::Navmesh>)>,
    /// What's drawn on the navmesh.
    pub draw: super::navdraw::Draw,
    /// The vertex whose position is being dragged in Properties, and where
    /// to.
    pub navmesh_number: Option<(VertexRef, Vec3)>,
    /// What navmesh is made from collisions for.
    pub navgen: rf_editor::navgen::Settings,
    /// Navmesh made from collisions, shown in place of the navmeshes it
    /// changes until it's applied or dropped.
    pub navmesh_preview: Option<rf_editor::navgen::MadeNavmesh>,
    /// The selected helpers as last drawn, for Properties.
    pub selected_parts: Vec<HelperPart>,
    /// Helpers shown elsewhere while they're dragged: each one's change from
    /// where it is in its file.
    pub helper_preview: Vec<(HelperKey, Mat4)>,
    /// Asks the map view to look at the selection (Hierarchy's double click).
    pub focus: bool,
    /// Asks the world map to drop the selection to the ground (End).
    pub drop: bool,
    /// Asks the app to send the selection to Blender (Ctrl+B).
    pub blender: bool,
    /// Whether a Blender with the add-on is listening, for the toolbar.
    pub blender_connected: bool,
    /// Asks the app to export the selection's models (Edit > Export selection…).
    pub export_selection: bool,
    /// Where the mouse points at the scene, from the last pick.
    pub hover_point: Option<Vec3>,
    /// The entity last clicked in the map, and where on it from its
    /// position: the Move gizmo goes there when the position is out of view
    /// (a big model seen from close by).
    pub grab: Option<(EntityId, Vec3)>,
    pending: Option<Pending>,
    /// Where the mouse was and how the camera looked for the last pick, and
    /// when: a still mouse over a still map isn't picked again (for a while).
    picked: Option<(Pos2, Mat4, Instant)>,
    toast: Option<Toast>,
    /// This session's messages, oldest first (the status bar's bell), and
    /// how many came since the list was last looked at.
    pub history: Vec<Toast>,
    pub unread: usize,
    /// Set to have the app show Assets (the place tool's "Change").
    pub open_assets: bool,
    /// Set to have the app show Assets searching for this (the Inspector's
    /// archetype).
    pub find_in_assets: Option<String>,
    /// What copying put on the clipboard: pasting it pastes the copied
    /// objects (Ctrl+V comes as the clipboard's text).
    copied: Option<String>,
    /// The gizmo drag was cancelled (Esc, or its copies couldn't be made):
    /// the gizmo waits for the button to go up.
    blocked: bool,
    /// The last drag's move and turn, for Ctrl+Shift+D to copy again.
    last_move: Option<(Vec3, Quat)>,
    /// Where the gizmo thinks the mouse is: slower than it while Alt is held.
    cursor: Option<(Pos2, Pos2)>,
    /// How far the drag went, shown by the mouse.
    readout: Option<(String, Pos2)>,
    /// The grass brush's settings.
    pub grass: rf_editor::grass::GrassBrush,
    /// The tree and plant brush's settings.
    pub props: rf_editor::props::PropBrush,
    /// The brush paints trees and plants rather than grass.
    pub brush_props: bool,
    /// Erasing rather than painting (Shift does the other).
    pub brush_erase: bool,
    /// The types' search, in the brush's options.
    pub grass_search: String,
    pub props_search: String,
    /// Where and when the last dab of the stroke was.
    grass_dab: Option<(Vec3, Instant)>,
    /// The stroke going on: its step's label; whether a dab failed (no
    /// more until the button's let go).
    grass_stroke: Option<(&'static str, bool)>,
    grass_seed: u64,
}

/// A message for a few seconds, over the bottom of the window.
#[derive(Clone)]
pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

impl Toast {
    /// How long it shows: errors longer.
    pub fn lasts(&self) -> Duration {
        Duration::from_secs(if self.error { 7 } else { 4 })
    }
}

/// What the gizmo, the arrows and Delete work on: an entity, in "Occlusion"
/// mode an occluder of a ymap, in "Ambient Mask Volume" mode a zone's item,
/// in "Navmesh" mode a vertex (which only moves).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Entity(EntityId),
    Occluder(OccluderId),
    Amv(AmvRef),
    Vertex(VertexRef),
}

/// The zone item a helper of "Ambient Mask Volume" mode is.
pub fn amv_of(key: &HelperKey) -> Option<AmvRef> {
    (key.mode == Mode::AmbientMaskVolume).then_some(AmvRef { zone: key.source, index: key.index })
}

/// A zone item's helper.
pub fn amv_key(r: AmvRef) -> HelperKey {
    HelperKey { mode: Mode::AmbientMaskVolume, source: r.zone, group: 0, index: r.index }
}

/// The occluder a helper of "Occlusion" mode is.
pub fn occluder_of(key: &HelperKey) -> Option<OccluderId> {
    let kind = match (key.mode, key.group) {
        (Mode::Occlusion, 0) => OccluderKind::Box,
        (Mode::Occlusion, 1) => OccluderKind::Model,
        _ => return None,
    };
    Some(OccluderId { map: key.source, kind, index: key.index })
}

/// An occluder's helper in "Occlusion" mode.
pub fn occluder_key(id: OccluderId) -> HelperKey {
    let group = match id.kind {
        OccluderKind::Box => 0,
        OccluderKind::Model => 1,
    };
    HelperKey { mode: Mode::Occlusion, source: id.map, group, index: id.index }
}

/// A gizmo drag: what's dragged, where it started and is now.
struct Drag {
    start: Vec<(Item, Placement)>,
    now: Vec<(Item, Placement)>,
    /// Where the mouse has it: navmesh vertices may not get there.
    wanted: Vec<(Item, Placement)>,
    /// How far navmesh vertices can go.
    reach: Option<Reach>,
    /// Copies are dragged (Shift at the start): their duplicate is a step
    /// already, which the move joins.
    copy: bool,
    /// The gizmo's offset from the first entity's position, when it's at
    /// the clicked point rather than at the selection's ([`Tools::grab`]).
    grab: Option<Vec3>,
}

/// A hover pick on its way back from the GPU, with what was drawn then.
struct Pending {
    request: PickRequest,
    drawn: Arc<super::batches::Picks>,
    view: CameraView,
    ndc: Vec2,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            // REDFORGE_TOOL=<name> starts with that tool (for testing): Move,
            // Place, Brush, Make, Split, CutOut, Add...
            tool: match std::env::var("REDFORGE_TOOL").as_deref() {
                Ok("Move") => Tool::Move,
                Ok("Rotate") => Tool::Rotate,
                Ok("Scale") => Tool::Scale,
                Ok("Place") => Tool::Place,
                Ok("Brush") => Tool::Brush,
                Ok("Make") => Tool::Make,
                Ok("Split" | "CutOut" | "Add") => Tool::Draw,
                _ => Tool::Select,
            },
            local: false,
            snap_move: 0.0,
            snap_angle: 0.0,
            place_archetype: None,
            place_yaw: 0.0,
            gizmo: Gizmo::default(),
            drag: None,
            gizmo_press: false,
            gizmo_shown: false,
            hover: None,
            // REDFORGE_MODE=<name> starts in that selection mode (for testing).
            mode: std::env::var("REDFORGE_MODE")
                .ok()
                .and_then(|m| Mode::ALL.into_iter().find(|x| x.name() == m))
                .unwrap_or_default(),
            hover_helper: None,
            helper_selection: Vec::new(),
            navmesh_highlight: None,
            // REDFORGE_NAVMESH_OVERLAYS=<bits> starts with those shown (for testing).
            navmesh_overlays: std::env::var("REDFORGE_NAVMESH_OVERLAYS").ok().and_then(|v| v.parse().ok()).unwrap_or(0),
            navmesh_box: None,
            // REDFORGE_NAVMESH_VERTICES starts selecting vertices (for testing).
            navmesh_vertices: std::env::var_os("REDFORGE_NAVMESH_VERTICES").is_some(),
            navmesh_ground: false,
            navmesh_moving: Vec::new(),
            navmesh_number: None,
            draw: super::navdraw::Draw {
                kind: match std::env::var("REDFORGE_TOOL").as_deref() {
                    Ok("CutOut") => super::navdraw::Kind::CutOut,
                    Ok("Add") => super::navdraw::Kind::Add,
                    _ => super::navdraw::Kind::Split,
                },
                ..Default::default()
            },
            navgen: Default::default(),
            navmesh_preview: None,
            selected_parts: Vec::new(),
            helper_preview: Vec::new(),
            focus: false,
            drop: false,
            hover_point: None,
            grab: None,
            blender: false,
            blender_connected: false,
            export_selection: false,
            pending: None,
            picked: None,
            toast: None,
            history: Vec::new(),
            unread: 0,
            copied: None,
            blocked: false,
            last_move: None,
            cursor: None,
            readout: None,
            grass: Default::default(),
            props: Default::default(),
            brush_props: false,
            brush_erase: false,
            grass_search: String::new(),
            props_search: String::new(),
            grass_dab: None,
            grass_stroke: None,
            grass_seed: 1,
            open_assets: false,
            find_in_assets: None,
        }
    }
}

impl Tools {
    /// Switches the selection mode: its helpers' hover and selection go.
    pub fn set_mode(&mut self, mode: Mode) {
        if mode != self.mode {
            self.mode = mode;
            self.hover_helper = None;
            self.helper_selection.clear();
            self.selected_parts.clear();
            self.helper_preview.clear();
            self.navmesh_moving.clear();
            if !super::chrome::offers(mode, self.tool) {
                self.tool = Tool::Select;
            }
        }
    }

    /// A tool the layer hasn't (its rail's): Place and the brush, chosen from
    /// Assets or with P and B, bring Objects; the others go back to Select.
    pub fn keep_tool(&mut self) {
        if super::chrome::offers(self.mode, self.tool) {
            return;
        }
        if matches!(self.tool, Tool::Place | Tool::Brush) {
            self.set_mode(Mode::Entity);
        } else {
            self.tool = Tool::Select;
        }
    }

    /// Selects navmesh vertices rather than polygons, or polygons again: the
    /// selection becomes its vertices, or the polygons all of whose corners
    /// are selected.
    pub fn select_vertices(&mut self, editor: &Editor, vertices: bool) {
        if vertices == self.navmesh_vertices {
            return;
        }
        let selected = self.selected_vertices(editor);
        self.navmesh_vertices = vertices;
        self.hover_helper = None;
        self.helper_selection = if vertices {
            selected.into_iter().map(|v| vertex_key(v.navmesh, v.index)).collect()
        } else {
            editor.navmesh_polygons_of(&selected).into_iter().map(|p| polygon_key(p.navmesh, p.index)).collect()
        };
    }

    /// The selected navmesh vertices: the selected polygons' too ("Navmesh"
    /// mode).
    pub fn selected_vertices(&self, editor: &Editor) -> Vec<VertexRef> {
        if self.mode != Mode::Navmesh {
            return Vec::new();
        }
        let of = |g: u32| self.helper_selection.iter().filter(move |k| k.group == g);
        let polys: Vec<PolyRef> = of(group::POLYGON).map(|k| PolyRef { navmesh: k.source, index: k.index }).collect();
        let mut out = editor.navmesh_vertices_of(&polys);
        out.extend(of(group::VERTEX).map(|k| VertexRef { navmesh: k.source, index: k.index }));
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Moves navmesh vertices (one step), and says so when they couldn't go
    /// all the way.
    pub fn move_vertices(&mut self, editor: &mut Editor, label: &str, moves: &[(VertexRef, Vec3)]) {
        self.navmesh_moving.clear();
        match editor.move_vertices(label, moves) {
            Ok(Moved { stopped: true, .. }) => self.say(STOPPED),
            Ok(_) => {}
            Err(e) => self.fail(e),
        }
    }

    /// Puts the selected navmesh vertices on the collision under them (End).
    pub fn drop_vertices(&mut self, editor: &mut Editor) {
        self.finish_drag(editor);
        let vertices = self.selected_vertices(editor);
        if vertices.is_empty() {
            self.say("Select navmesh polygons or vertices to put on the ground first");
            return;
        }
        match editor.drop_vertices(&vertices) {
            Ok((m, without)) => {
                let mut text = match m.vertices {
                    0 => "On the ground already".to_owned(),
                    n => format!("Put {} on the ground", vertices_text(n)),
                };
                if without > 0 {
                    text += &format!("; {} with none within 5 m", vertices_text(without));
                }
                if m.fixed > 0 {
                    text += &format!("; {} on the cell's sides left", vertices_text(m.fixed));
                }
                self.say(text);
            }
            Err(e) => self.fail(e),
        }
    }

    /// The selected occluders ("Occlusion" mode).
    pub fn selected_occluders(&self) -> Vec<OccluderId> {
        if self.mode != Mode::Occlusion {
            return Vec::new();
        }
        self.helper_selection.iter().filter_map(occluder_of).collect()
    }

    /// The selected zone items ("Ambient Mask Volume" mode).
    pub fn selected_amv(&self) -> Vec<AmvRef> {
        if self.mode != Mode::AmbientMaskVolume {
            return Vec::new();
        }
        self.helper_selection.iter().filter_map(amv_of).collect()
    }

    /// What the gizmo and the arrows move, and where each is: the selected
    /// occluders in "Occlusion" mode, the zone items in "Ambient Mask Volume"
    /// mode, the vertices that can be moved in "Navmesh" mode, else the
    /// selected entities.
    fn items(&self, editor: &mut Editor) -> Vec<(Item, Placement)> {
        if self.mode == Mode::Navmesh {
            // Made from collisions and shown, not there yet.
            if self.navmesh_preview.is_some() {
                return Vec::new();
            }
            let at = |p| Placement { position: p, orientation: Quat::IDENTITY, scale: Vec3::ONE };
            let vertices = editor.movable_vertices(&self.selected_vertices(editor));
            return vertices.into_iter().map(|(v, p)| (Item::Vertex(v), at(p))).collect();
        }
        let volumes = self.selected_amv();
        if !volumes.is_empty() {
            return volumes
                .into_iter()
                .filter_map(|r| {
                    editor.open_amv_zone(r.zone).ok()?;
                    Some((Item::Amv(r), editor.amv_placement(r)?))
                })
                .collect();
        }
        let occluders = self.selected_occluders();
        if !occluders.is_empty() {
            return occluders
                .into_iter()
                .filter_map(|id| {
                    let open = editor.open_map(id.map);
                    Some((Item::Occluder(id), editor.occluder_placement(id).filter(|_| open)?))
                })
                .collect();
        }
        editor
            .selection()
            .iter()
            .filter(|id| editor.is_editable(**id))
            .filter_map(|id| Some((Item::Entity(*id), editor.placement(*id)?)))
            .collect()
    }

    /// Shows what's dragged where it is now, without a step.
    fn preview(&mut self, editor: &mut Editor, start: &[(Item, Placement)], now: &[(Item, Placement)]) {
        let mut entities = Vec::new();
        let mut vertices = Vec::new();
        self.helper_preview.clear();
        for ((item, to), (_, from)) in now.iter().zip(start) {
            match item {
                Item::Entity(id) => entities.push((*id, *to)),
                Item::Occluder(id) => self.helper_preview.push((occluder_key(*id), occlusion::change(from, to))),
                Item::Amv(r) => self.helper_preview.push((amv_key(*r), occlusion::change(from, to))),
                Item::Vertex(v) => vertices.push((*v, to.position)),
            }
        }
        self.navmesh_moving = editor.preview_vertices(&vertices);
        editor.preview(&entities);
    }

    /// Puts what was moved where it is now: one step.
    fn commit(&mut self, editor: &mut Editor, label: &str, start: &[(Item, Placement)], now: &[(Item, Placement)]) {
        let mut entities = Vec::new();
        let mut occluders = Vec::new();
        let mut volumes = Vec::new();
        let mut vertices = Vec::new();
        for ((item, to), (_, from)) in now.iter().zip(start) {
            match item {
                Item::Entity(id) => entities.push((*id, *to)),
                Item::Occluder(id) => occluders.push((*id, *from, *to)),
                Item::Amv(r) => volumes.push((*r, *to)),
                Item::Vertex(v) => vertices.push((*v, to.position)),
            }
        }
        if !vertices.is_empty() {
            self.move_vertices(editor, &format!("{label} navmesh"), &vertices);
        }
        if !volumes.is_empty() {
            let label = format!("{label} volume{}", if volumes.len() == 1 { "" } else { "s" });
            match editor.set_amv_placements(&label, &volumes) {
                // Said each time: what it lights is what was there.
                Ok(true) => self.say(format!("{label}: a volume's textures were baked for the building it was on")),
                Ok(false) => {}
                Err(e) => self.fail(e),
            }
        }
        self.helper_preview.clear();
        if !entities.is_empty() {
            editor.set_placements(label, &entities);
        }
        if !occluders.is_empty() {
            let label = format!("{label} occluder{}", if occluders.len() == 1 { "" } else { "s" });
            editor.set_occluders(&label, &occluders);
        }
    }

    /// How many occluders each selected one's list has, and polygons each
    /// selected polygon's navmesh: undo and redo may change them, and the
    /// selection's indices then mean others.
    fn occluder_counts(&self, editor: &Editor) -> Vec<usize> {
        let mut counts: Vec<usize> =
            self.selected_occluders().iter().map(|id| editor.occluder_count(id.map, id.kind)).collect();
        counts.extend(self.selected_amv().iter().map(|r| editor.amv_zone(r.zone).map_or(0, |z| z.len())));
        if self.mode == Mode::Navmesh {
            let count = |k: &HelperKey| (editor.navmesh_polygon_count(k.source), editor.navmesh_vertex_count(k.source));
            counts.extend(self.helper_selection.iter().map(count).flat_map(|(p, v)| [p, v]));
        }
        counts
    }

    /// Drops the occluder selection when undo or redo changed what it's of.
    fn after_history(&mut self, editor: &Editor, before: Vec<usize>) {
        self.helper_preview.clear();
        self.navmesh_moving.clear();
        if before != self.occluder_counts(editor) {
            self.helper_selection.clear();
            self.selected_parts.clear();
        }
    }
}

fn rows(m: Mat4) -> mint::RowMatrix4<f64> {
    let r = |i: usize| {
        let v = m.row(i).as_dvec4();
        mint::Vector4 { x: v.x, y: v.y, z: v.z, w: v.w }
    };
    mint::RowMatrix4 { x: r(0), y: r(1), z: r(2), w: r(3) }
}

fn to_transform(p: &Placement) -> Transform {
    let v = |v: Vec3| mint::Vector3 { x: v.x as f64, y: v.y as f64, z: v.z as f64 };
    let q = p.orientation;
    let rotation = mint::Quaternion { v: mint::Vector3 { x: q.x as f64, y: q.y as f64, z: q.z as f64 }, s: q.w as f64 };
    Transform::from_scale_rotation_translation(v(p.scale), rotation, v(p.position))
}

fn from_transform(t: &Transform) -> Placement {
    let v = |v: mint::Vector3<f64>| Vec3::new(v.x as f32, v.y as f32, v.z as f32);
    let q = t.rotation;
    Placement {
        position: v(t.translation),
        orientation: Quat::from_xyzw(q.v.x as f32, q.v.y as f32, q.v.z as f32, q.s as f32).normalize(),
        scale: v(t.scale),
    }
}

/// Where a point of the view is on screen.
pub fn to_screen(rect: Rect, ndc: Vec2) -> Pos2 {
    Pos2::new(rect.min.x + (ndc.x + 1.0) * 0.5 * rect.width(), rect.min.y + (1.0 - ndc.y) * 0.5 * rect.height())
}

/// A screen point as normalised device coordinates of the view.
pub fn to_ndc(rect: Rect, p: Pos2) -> Vec2 {
    Vec2::new((p.x - rect.min.x) / rect.width() * 2.0 - 1.0, 1.0 - (p.y - rect.min.y) / rect.height() * 2.0)
}

impl Tools {
    /// Shows a message for a few seconds.
    pub fn say(&mut self, text: impl Into<String>) {
        self.tell(Toast { text: text.into(), error: false, at: Instant::now() });
    }

    /// Shows what went wrong, a little longer, in red.
    pub fn fail(&mut self, text: impl Into<String>) {
        self.tell(Toast { text: text.into(), error: true, at: Instant::now() });
    }

    /// The message shown, and kept in the history (the last 200).
    fn tell(&mut self, toast: Toast) {
        if self.history.len() >= 200 {
            self.history.remove(0);
        }
        self.history.push(toast.clone());
        self.unread += 1;
        self.toast = Some(toast);
    }

    /// The message showing now.
    pub fn toast(&self) -> Option<&Toast> {
        self.toast.as_ref().filter(|t| t.at.elapsed() < t.lasts())
    }

    /// The brush while the button's down on the map: a dab where the mouse
    /// points, when it has moved on a third of the brush or a quarter of a
    /// second went by, each a part of the stroke; the stroke's step when the
    /// button's let go. Shift does the other of painting and erasing.
    pub fn brush_input(&mut self, editor: &mut Editor, held: bool, shift: bool) {
        if !held {
            if let Some((label, _)) = self.grass_stroke.take() {
                editor.end_stroke(label);
            }
            self.grass_dab = None;
            return;
        }
        let Some(p) = self.hover_point else { return };
        let erase = self.brush_erase != shift;
        if self.grass_stroke.is_some_and(|(_, failed)| failed) {
            return;
        }
        let radius = if self.brush_props { self.props.radius } else { self.grass.radius };
        let spacing = (radius * 0.33).max(0.2);
        if let Some((last, at)) = self.grass_dab
            && last.distance(p) < spacing
            && at.elapsed() < Duration::from_millis(250)
        {
            return;
        }
        self.grass_seed =
            self.grass_seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let (label, done) = match (self.brush_props, erase) {
            (false, true) => ("Erase grass", editor.erase_grass(p, &self.grass, self.grass_seed)),
            (false, false) => ("Paint grass", editor.paint_grass(p, &self.grass, self.grass_seed)),
            (true, true) => ("Erase trees and plants", editor.erase_props(p, &self.props, self.grass_seed)),
            (true, false) => ("Paint trees and plants", editor.paint_props(p, &self.props, self.grass_seed)),
        };
        let failed = match done {
            Ok(n) => {
                log::debug!("brush: {label}, {n} at {p}");
                false
            }
            Err(e) => {
                self.fail(e);
                true
            }
        };
        self.grass_dab = Some((p, Instant::now()));
        self.grass_stroke = Some((label, failed));
    }

    pub fn undo(&mut self, editor: &mut Editor) {
        self.finish_drag(editor);
        let before = self.occluder_counts(editor);
        match editor.undo() {
            Some(l) => self.say(format!("Undid {l}")),
            None => self.say("Nothing to undo"),
        }
        self.after_history(editor, before);
    }

    pub fn redo(&mut self, editor: &mut Editor) {
        let before = self.occluder_counts(editor);
        match editor.redo() {
            Some(l) => self.say(format!("Redid {l}")),
            None => self.say("Nothing to redo"),
        }
        self.after_history(editor, before);
    }

    /// Copies the selection, with a line about it on the clipboard (which
    /// [`Tools::paste`] knows again).
    pub fn copy(&mut self, ctx: &egui::Context, editor: &mut Editor) {
        let n = editor.selection().len();
        if n == 0 {
            self.say("Nothing selected to copy");
            return;
        }
        editor.copy();
        let names: Vec<String> = editor
            .selection()
            .iter()
            .take(3)
            .filter_map(|id| editor.world.entity(*id))
            .map(|e| editor.hashes().name(e.archetype))
            .collect();
        let more = if n > names.len() { ", …" } else { "" };
        let text = format!("RedForge: {} ({}{more})", count(n, "object"), names.join(", "));
        ctx.copy_text(text.clone());
        self.copied = Some(text);
        self.say(format!("Copied {}", count(n, "object")));
    }

    pub fn paste(&mut self, editor: &mut Editor) {
        let into = match editor.place_destination() {
            Some((name, true)) => format!(" into the interior {name}"),
            Some((name, false)) => format!(" into {name}.ymap"),
            None => String::new(),
        };
        match editor.paste() {
            Ok(()) => self.say(format!("Pasted {}{into}", count(editor.selection().len(), "object"))),
            Err(e) => self.fail(e),
        }
    }

    /// Moves the selection into an interior (`instance`, its placement).
    pub fn move_into_interior(&mut self, editor: &mut Editor, instance: EntityId) {
        let ids = editor.selection().to_vec();
        match editor.move_into_interior(&ids, instance) {
            Ok(0) => self.say("Already in that interior"),
            Ok(n) => self.say(format!("Moved {} into the interior", count(n, "object"))),
            Err(e) => self.fail(e),
        }
    }

    /// Ctrl+Shift+D: a copy of the selection, moved and turned as the last
    /// drag (the next fence of a row).
    pub fn duplicate_again(&mut self, editor: &mut Editor) {
        let Some((offset, turn)) = self.last_move else {
            self.say("Move or copy something first: Ctrl+Shift+D copies the selection that far again");
            return;
        };
        if let Err(e) = editor.duplicate_selected() {
            self.fail(e);
            return;
        }
        let moved: Vec<(EntityId, Placement)> = editor
            .selection()
            .iter()
            .filter_map(|id| {
                let mut p = editor.placement(*id)?;
                p.position += offset;
                p.orientation = (turn * p.orientation).normalize();
                Some((*id, p))
            })
            .collect();
        editor.set_placements("Move", &moved);
        editor.merge_last_steps("Copy again");
        self.say(format!("Copied {} again", count(moved.len(), "object")));
    }

    pub fn duplicate(&mut self, editor: &mut Editor) {
        let volumes = self.selected_amv();
        if !volumes.is_empty() {
            self.finish_drag(editor);
            match editor.duplicate_amv_items(&volumes) {
                Ok(copies) => {
                    self.say(format!(
                        "Duplicated {}, each with a new uuid (its textures are copied when the zone is saved)",
                        count(copies.len(), "volume")
                    ));
                    self.helper_selection = copies.into_iter().map(amv_key).collect();
                }
                Err(e) => self.fail(e),
            }
            return;
        }
        match editor.duplicate_selected() {
            Ok(()) => self.say(format!("Duplicated {}", count(editor.selection().len(), "object"))),
            Err(e) => self.fail(e),
        }
    }

    pub fn delete(&mut self, editor: &mut Editor) {
        let volumes = self.selected_amv();
        if !volumes.is_empty() {
            self.finish_drag(editor);
            match editor.delete_amv_items(&volumes) {
                Ok(n) => self.say(format!("Deleted {}", count(n, "volume"))),
                Err(e) => self.fail(e),
            }
            self.helper_selection.clear();
            self.selected_parts.clear();
            self.helper_preview.clear();
            return;
        }
        if self.mode == Mode::Navmesh {
            let polys = crate::navmesh_props::selected(self);
            if polys.is_empty() {
                if !self.helper_selection.is_empty() {
                    self.say("Select polygons to delete them (N)");
                }
                return;
            }
            self.finish_drag(editor);
            match editor.delete_polygons(&polys) {
                Ok(cut) => {
                    self.forget_polygons();
                    self.say(format!("Deleted {}", count(cut.removed, "polygon")));
                }
                Err(e) => self.fail(e),
            }
            return;
        }
        let occluders = self.selected_occluders();
        if !occluders.is_empty() {
            self.finish_drag(editor);
            match editor.delete_occluders(&occluders) {
                Ok(n) => self.say(format!("Deleted {}", count(n, "occluder"))),
                Err(e) => self.fail(e),
            }
            self.helper_selection.clear();
            self.selected_parts.clear();
            self.helper_preview.clear();
            return;
        }
        let n = editor.selection().len();
        if n == 0 {
            return;
        }
        match editor.delete_selected() {
            Ok(()) => self.say(format!("Deleted {}", count(n, "object"))),
            Err(e) => self.fail(e),
        }
    }

    /// The editing keys, wherever the focus is (the app calls this when no
    /// text field has it): undo, redo, cut, copy, paste, duplicate, delete,
    /// Home (or Alt+F) to look at the selection, End to drop it to the
    /// ground.
    pub fn edit_keys(&mut self, ctx: &egui::Context, editor: &mut Editor) {
        let (cmd, shift, alt) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift, i.modifiers.alt));
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
        // egui-winit turns Ctrl+C, X and V into these (V only when the
        // clipboard has text); text selected in a label copies itself.
        let (copy, cut, paste) = ctx.input(|i| {
            let mut found = (false, false, None);
            for e in &i.events {
                match e {
                    Event::Copy => found.0 = true,
                    Event::Cut => found.1 = true,
                    Event::Paste(text) => found.2 = Some(text.clone()),
                    _ => {}
                }
            }
            found
        });
        let label_text =
            ctx.with_plugin(|s: &mut egui::text_selection::LabelSelectionState| s.has_selection()).unwrap_or(false);
        if cmd && pressed(Key::Z) && !shift {
            self.undo(editor);
        } else if cmd && (pressed(Key::Y) || (pressed(Key::Z) && shift)) {
            self.redo(editor);
        } else if (copy || cut) && !label_text {
            self.copy(ctx, editor);
            if cut {
                self.delete(editor);
            }
        } else if let Some(text) = paste {
            if self.copied.as_deref() == Some(text.as_str()) {
                self.paste(editor);
            }
        } else if cmd && pressed(Key::D) {
            if shift {
                self.duplicate_again(editor);
            } else {
                self.duplicate(editor);
            }
        }
        if pressed(Key::Delete) {
            self.delete(editor);
        }
        if pressed(Key::Home) || (alt && pressed(Key::F)) {
            self.focus = true;
        }
        if pressed(Key::End) {
            self.drop = true;
        }
        if cmd && pressed(Key::B) {
            self.blender = true;
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Whether the mouse's drag is the gizmo's.
    pub fn has_gizmo(&self) -> bool {
        self.drag.is_some() || (self.gizmo_shown && self.gizmo_press)
    }

    /// Whether a hover pick waits on the GPU (a frame more brings it).
    pub fn picking(&self) -> bool {
        self.pending.is_some()
    }

    /// The gizmo for the selection: moves the entities while it's dragged
    /// (one undo step per drag); [`Tools::paint_gizmo`] draws it. Returns
    /// whether it has the mouse.
    #[allow(clippy::too_many_arguments)]
    pub fn gizmo(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        editor: &mut Editor,
        view: &CameraView,
        fov_y: f32,
        rect: Rect,
    ) -> bool {
        self.gizmo_shown = false;
        let mut modes = match self.tool {
            Tool::Move => GizmoMode::all_translate(),
            Tool::Rotate => GizmoMode::all_rotate(),
            Tool::Scale => GizmoMode::all_scale(),
            Tool::Select | Tool::Place | Tool::Brush | Tool::Draw | Tool::Make => {
                self.finish_drag(editor);
                return false;
            }
        };
        let mut current = match &self.drag {
            Some(d) => d.wanted.clone(),
            None => self.items(editor),
        };
        if current.is_empty() {
            return false;
        }
        // Vertices have no size, and one alone nothing to turn.
        let points = matches!(current[0].0, Item::Vertex(_));
        if points && (self.tool == Tool::Scale || (self.tool == Tool::Rotate && current.len() == 1)) {
            return false;
        }
        // A box occluder only turns about Z, and so does a zone's item (the
        // game reads its heading alone).
        let is_box =
            |i: &Item| matches!(i, Item::Occluder(o) if o.kind == OccluderKind::Box) || matches!(i, Item::Amv(_));
        if self.tool == Tool::Rotate && current.iter().all(|(i, _)| is_box(i)) {
            modes = GizmoMode::RotateZ.into();
        }
        self.gizmo_shown = true;
        // The gizmo works in OpenGL's clip space: give it its own projection.
        // Its mouse ray starts at the near plane, so a gizmo nearer than that
        // can't be picked: keep it a centimetre away.
        let aspect = rect.width() / rect.height().max(1.0);
        let projection = glam::camera::rh::proj::opengl::perspective(fov_y, aspect, 0.01, 20_000.0);
        let snapping = match self.tool {
            Tool::Move => self.snap_move > 0.0,
            Tool::Rotate => self.snap_angle > 0.0,
            _ => false,
        };
        self.gizmo.update_config(GizmoConfig {
            view_matrix: rows(view.view),
            projection_matrix: rows(projection),
            viewport: rect,
            modes,
            orientation: if self.local { GizmoOrientation::Local } else { GizmoOrientation::Global },
            snapping,
            snap_distance: self.snap_move.max(0.001),
            snap_angle: self.snap_angle.max(0.1).to_radians(),
            pixels_per_point: ui.ctx().pixels_per_point(),
            ..*self.gizmo.config()
        });
        let pointer = ui.input(|i| i.pointer.clone());
        if self.blocked {
            if pointer.button_down(egui::PointerButton::Primary) {
                return true;
            }
            self.blocked = false;
        }
        let real = pointer.hover_pos().unwrap_or_default();
        // Alt during a drag: the gizmo follows the mouse a tenth as fast.
        let cursor = match self.cursor {
            Some((last, at)) if self.drag.is_some() => {
                let slow = if ui.input(|i| i.modifiers.alt) { 0.1 } else { 1.0 };
                at + (real - last) * slow
            }
            _ => real,
        };
        self.cursor = Some((real, cursor));
        let pressed = pointer.button_pressed(egui::PointerButton::Primary);
        if pressed {
            self.gizmo_press = response.hovered() && self.gizmo.pick_preview((cursor.x, cursor.y));
        }
        // Moving, with the selection's position out of view: the gizmo goes
        // where its entity was clicked, and the drag moves them all as much.
        let grab = match &self.drag {
            Some(d) => d.grab,
            None if self.tool == Tool::Move => {
                let pivot = current.iter().map(|(_, p)| p.position).sum::<Vec3>() / current.len() as f32;
                let in_view = |p: Vec3| view.project(p).is_some_and(|n| n.abs().max_element() < 0.95);
                self.grab
                    .filter(|_| !in_view(pivot))
                    .and_then(|(id, offset)| {
                        let p = current.iter().find(|(i, _)| *i == Item::Entity(id))?.1;
                        Some(p.position + offset)
                    })
                    .filter(|&at| in_view(at))
                    .map(|at| at - current[0].1.position)
            }
            None => None,
        };
        let targets: Vec<Transform> = match grab {
            Some(offset) => {
                let at = Placement { position: current[0].1.position + offset, ..current[0].1 };
                vec![to_transform(&at)]
            }
            None => current.iter().map(|(_, p)| to_transform(p)).collect(),
        };
        let interaction = GizmoInteraction {
            cursor_pos: (cursor.x, cursor.y),
            hovered: response.hovered() || self.drag.is_some(),
            drag_started: pressed && self.gizmo_press,
            dragging: pointer.button_down(egui::PointerButton::Primary) && self.gizmo_press,
        };
        match self.gizmo.update(interaction, &targets) {
            Some((_, moved)) => {
                if self.drag.is_none() {
                    // Shift at the start drags copies, as in the C#; if they
                    // can't be made, nothing moves.
                    let entities = current.iter().all(|(i, _)| matches!(i, Item::Entity(_)));
                    let copy = entities && ui.input(|i| i.modifiers.shift);
                    if copy {
                        match editor.duplicate_selected() {
                            Ok(()) => {
                                let copies = editor.selection().to_vec();
                                for (c, id) in current.iter_mut().zip(copies) {
                                    c.0 = Item::Entity(id);
                                }
                            }
                            Err(e) => {
                                self.fail(e);
                                self.blocked = true;
                                return true;
                            }
                        }
                    }
                    let vertices: Vec<VertexRef> = current.iter().filter_map(|(i, _)| vertex_of(i)).collect();
                    let reach = (!vertices.is_empty()).then(|| editor.vertices_reach(&vertices));
                    let start = current.clone();
                    self.drag = Some(Drag { start, now: current.clone(), wanted: current, reach, copy, grab });
                }
                let d = self.drag.as_mut().unwrap();
                let last = std::mem::take(&mut d.now);
                d.now = match d.grab {
                    Some(offset) => {
                        let from = d.start[0].1.position + offset;
                        let by = moved.first().map_or(from, |t| from_transform(t).position) - from;
                        d.start.iter().map(|(id, p)| (*id, Placement { position: p.position + by, ..*p })).collect()
                    }
                    None => d
                        .start
                        .iter()
                        .zip(moved)
                        .map(|((item, start), t)| {
                            let p = from_transform(&t);
                            match item {
                                Item::Entity(_) => (*item, p.lock_scale_xy(start)),
                                // A box's turn is about Z, whatever the gizmo gave.
                                Item::Occluder(o) if o.kind == OccluderKind::Box => {
                                    let orientation = Quat::from_rotation_z(occlusion::yaw(&p));
                                    (*item, Placement { orientation, ..p })
                                }
                                Item::Amv(_) => {
                                    let orientation = Quat::from_rotation_z(occlusion::yaw(&p));
                                    (*item, Placement { orientation, ..p })
                                }
                                Item::Occluder(_) => (*item, p),
                                Item::Vertex(_) => (*item, Placement { position: p.position, ..*start }),
                            }
                        })
                        .collect(),
                };
                // The move snap puts the first entity on the world's grid,
                // along the axes it moves on, and the others with it.
                if self.tool == Tool::Move && self.snap_move > 0.0 && !self.local {
                    let (start, now) = (d.start[0].1.position, d.now[0].1.position);
                    let step = self.snap_move;
                    let snap = |a: f32, b: f32| if (a - b).abs() > 1e-4 { (a / step).round() * step - a } else { 0.0 };
                    let fix = Vec3::new(snap(now.x, start.x), snap(now.y, start.y), snap(now.z, start.z));
                    for (_, p) in &mut d.now {
                        p.position += fix;
                    }
                }
                d.wanted = d.now.clone();
                // Vertices stop where a polygon would fold, and may follow
                // the ground.
                let mut stopped = false;
                if let Some(reach) = &d.reach {
                    stopped = hold(reach, &d.start, &mut d.now) < 1.0;
                    if self.navmesh_ground {
                        follow_ground(editor, &last, &mut d.now);
                    }
                }
                let (start, now) = (d.start.clone(), d.now.clone());
                self.preview(editor, &start, &now);
                self.readout = match points && self.tool == Tool::Rotate {
                    // Vertices don't turn themselves.
                    true => None,
                    false => readout(self.tool, &start[0].1, &now[0].1),
                }
                .map(|t| (if stopped { format!("{t}\n{STOPPED}") } else { t }, real));
            }
            None => {
                self.finish_drag(editor);
                self.readout = None;
            }
        }
        self.gizmo_press || self.gizmo.is_focused() || self.drag.is_some()
    }

    /// The drag let go: one step (a copy dragged and its move, one too).
    fn finish_drag(&mut self, editor: &mut Editor) {
        let Some(d) = self.drag.take() else { return };
        if d.now == d.start {
            // Copies that didn't move would sit on the originals.
            if d.copy {
                editor.undo();
            }
            self.navmesh_moving.clear();
            return;
        }
        let label = match self.tool {
            Tool::Rotate => "Rotate",
            Tool::Scale => "Scale",
            _ => "Move",
        };
        let (start, now) = (d.start[0].1, d.now[0].1);
        self.last_move = Some((now.position - start.position, now.orientation * start.orientation.inverse()));
        self.commit(editor, label, &d.start, &d.now);
        if d.copy {
            editor.merge_last_steps(&format!("Copy and {}", label.to_lowercase()));
        }
    }

    /// The arrows (and Page Up / Down) move the selection a step of the move
    /// snap, or 10 cm (Shift: ten times as far).
    fn nudge(&mut self, ui: &egui::Ui, editor: &mut Editor, forward: Vec3, shift: bool) {
        if self.tool == Tool::Place || self.drag.is_some() {
            return;
        }
        let axis = |v: Vec2| {
            if v.x.abs() >= v.y.abs() { Vec3::X * v.x.signum() } else { Vec3::Y * v.y.signum() }
        };
        let ahead = axis(Vec2::new(forward.x, forward.y));
        let right = Vec3::new(ahead.y, -ahead.x, 0.0);
        let step = if self.snap_move > 0.0 { self.snap_move } else { 0.1 } * if shift { 10.0 } else { 1.0 };
        let mut by = Vec3::ZERO;
        ui.input(|i| {
            for (key, dir) in [
                (Key::ArrowUp, ahead),
                (Key::ArrowDown, -ahead),
                (Key::ArrowRight, right),
                (Key::ArrowLeft, -right),
                (Key::PageUp, Vec3::Z),
                (Key::PageDown, -Vec3::Z),
            ] {
                if i.key_pressed(key) {
                    by += dir * step;
                }
            }
        });
        if by == Vec3::ZERO {
            return;
        }
        let start = self.items(editor);
        let mut moved: Vec<(Item, Placement)> =
            start.iter().map(|(item, p)| (*item, Placement { position: p.position + by, ..*p })).collect();
        if self.navmesh_ground && by.z == 0.0 && start.first().is_some_and(|(i, _)| vertex_of(i).is_some()) {
            follow_ground(editor, &start, &mut moved);
        }
        if !moved.is_empty() {
            self.commit(editor, "Nudge", &start, &moved);
        }
    }

    /// Esc during a drag: everything goes back, copies too.
    fn cancel_drag(&mut self, editor: &mut Editor) -> bool {
        let Some(d) = self.drag.take() else { return false };
        self.preview(editor, &d.start, &d.start);
        self.helper_preview.clear();
        self.navmesh_moving.clear();
        if d.copy {
            editor.undo();
        }
        self.blocked = true;
        self.say("Cancelled");
        true
    }

    /// Draws the gizmo (over the map image).
    pub fn paint_gizmo(&self, ui: &egui::Ui, rect: Rect) {
        if !self.gizmo_shown {
            return;
        }
        let draw = self.gizmo.draw();
        let mesh = egui::Mesh {
            indices: draw.indices,
            vertices: draw
                .vertices
                .into_iter()
                .zip(draw.colors)
                .map(|(pos, [r, g, b, a])| egui::epaint::Vertex {
                    pos: pos.into(),
                    uv: Pos2::ZERO,
                    color: egui::Rgba::from_rgba_premultiplied(r, g, b, a).into(),
                })
                .collect(),
            ..Default::default()
        };
        let painter = ui.painter().with_clip_rect(rect);
        painter.add(mesh);
        // How far the drag went, by the mouse.
        if let Some((text, at)) = &self.readout {
            let font = egui::FontId::monospace(13.0);
            let galley = painter.layout_no_wrap(text.clone(), font, egui::Color32::WHITE);
            let mut at = *at + egui::vec2(18.0, -10.0 - galley.size().y);
            at.x = at.x.min(rect.right() - galley.size().x - 8.0);
            let back = Rect::from_min_size(at, galley.size()).expand(4.0);
            painter.rect_filled(back, 3.0, egui::Color32::from_black_alpha(170));
            painter.galley(at, galley, egui::Color32::WHITE);
        }
    }

    /// Takes the last hover pick if the GPU has it, and asks for one at the
    /// mouse.
    pub fn hover_pick(
        &mut self,
        gpu: &crate::viewers::Gpu,
        targets: &rf_render::RenderTargets,
        drawn: &Arc<super::batches::Picks>,
        view: &CameraView,
        mouse: Option<(Pos2, Rect)>,
    ) {
        if let Some(p) = &self.pending
            && let Some(pick) = p.request.try_get(&gpu.ctx)
        {
            let entities = self.mode == Mode::Entity;
            self.hover = p.drawn.get(pick.id).filter(|_| entities);
            self.hover_helper = p.drawn.helper(pick.id).filter(|_| !entities);
            self.hover_point = (pick.depth > 0.0).then(|| p.view.unproject(p.ndc, pick.depth));
            self.pending = None;
        }
        let Some((pos, rect)) = mouse else {
            self.hover = None;
            self.hover_helper = None;
            self.hover_point = None;
            return;
        };
        if self.pending.is_some() {
            return;
        }
        let still = self
            .picked
            .is_some_and(|(at, v, t)| at == pos && v == view.view && t.elapsed() < Duration::from_millis(500));
        if still {
            return;
        }
        self.picked = Some((pos, view.view, Instant::now()));
        let ppp = rect.width().max(1.0) / targets.width as f32;
        let (x, y) = (((pos.x - rect.min.x) / ppp) as u32, ((pos.y - rect.min.y) / ppp) as u32);
        if let Some(request) = gpu.renderer.request_pick(&gpu.ctx, targets, x, y) {
            self.pending = Some(Pending { request, drawn: drawn.clone(), view: *view, ndc: to_ndc(rect, pos) });
        }
    }

    /// Where a new entity of the place archetype would go, at a point of the
    /// scene: standing on it, turned with the camera.
    pub fn place_at(&self, editor: &Editor, point: Vec3, camera_yaw: f32) -> Option<Placement> {
        let a = editor.data().archetypes.get(&self.place_archetype?)?;
        Some(Placement {
            position: point + Vec3::Z * -a.bb_min[2],
            orientation: Quat::from_rotation_z(camera_yaw + self.place_yaw),
            scale: Vec3::ONE,
        })
    }

    /// How far from the camera the place archetype goes when the mouse is on
    /// nothing: three times its size, as the C#'s `RayNoHitDist`.
    pub fn place_distance(&self, editor: &Editor) -> f32 {
        let a = self.place_archetype.and_then(|a| editor.data().archetypes.get(&a));
        a.map_or(20.0, |a| (Vec3::from(a.bb_max) - Vec3::from(a.bb_min)).length() * 3.0).max(2.0)
    }

    /// The keys of the tools, when the map has the keyboard (the editing
    /// keys are [`Tools::edit_keys`]). `forward` is the camera's: the arrows
    /// move the selection along the world's axis nearest it, and its right.
    pub fn keys(&mut self, ui: &egui::Ui, editor: &mut Editor, forward: Vec3) {
        let (cmd, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        let pressed = |k: Key| ui.input(|i| i.key_pressed(k));
        if cmd {
            return;
        }
        self.nudge(ui, editor, forward, shift);
        if self.tool == Tool::Place {
            // Q and E turn what's placed: a step of the angle snap a press,
            // or 45° a second while held (Shift: 180°).
            let turn = |k: Key| (pressed(k), ui.input(|i| i.key_down(k)));
            let ((q, q_down), (e, e_down)) = (turn(Key::Q), turn(Key::E));
            if self.snap_angle > 0.0 {
                let step = self.snap_angle.to_radians();
                self.place_yaw += step * (q as i32 - e as i32) as f32;
            } else {
                let dt = ui.input(|i| i.stable_dt).min(0.1);
                let speed = if shift { 180f32 } else { 45.0 }.to_radians() * dt;
                self.place_yaw += speed * (q_down as i32 - e_down as i32) as f32;
            }
        } else if pressed(Key::Q) {
            self.tool = if self.tool == Tool::Move { Tool::Select } else { Tool::Move };
        } else if pressed(Key::E) {
            self.tool = if self.tool == Tool::Rotate { Tool::Select } else { Tool::Rotate };
        } else if pressed(Key::T) {
            self.tool = if self.tool == Tool::Scale { Tool::Select } else { Tool::Scale };
        }
        if pressed(Key::P) {
            match self.place_archetype {
                Some(_) => self.tool = if self.tool == Tool::Place { Tool::Select } else { Tool::Place },
                None => {
                    self.say("Choose what to place in Assets first");
                    self.open_assets = true;
                }
            }
        }
        if pressed(Key::B) {
            self.tool = if self.tool == Tool::Brush { Tool::Select } else { Tool::Brush };
        }
        // The brush's size: [ smaller, ] bigger.
        if self.tool == Tool::Brush {
            let r = if self.brush_props { &mut self.props.radius } else { &mut self.grass.radius };
            if pressed(Key::OpenBracket) {
                *r = (*r / 1.25).max(0.25);
            }
            if pressed(Key::CloseBracket) {
                *r = (*r * 1.25).min(80.0);
            }
        }
        if pressed(Key::V) {
            self.tool = Tool::Select;
        }
        if pressed(Key::N) && self.mode == Mode::Navmesh && self.drag.is_none() {
            self.select_vertices(editor, !self.navmesh_vertices);
            self.say(if self.navmesh_vertices { "Selecting vertices" } else { "Selecting polygons" });
        }
        if self.tool == Tool::Draw {
            if pressed(Key::Enter) && self.draw.points.len() >= 3 {
                self.draw_finish(editor);
            }
            if pressed(Key::Backspace) {
                self.draw_back();
            }
        }
        if pressed(Key::Period) {
            self.local = !self.local;
        }
        // 1 to 0: the layers.
        if let Some(mode) = super::chrome::layer_key(ui) {
            self.set_mode(mode);
        }
        // A key for a tool the layer hasn't (Q in Lights) does nothing.
        self.keep_tool();
        if pressed(Key::Escape) && !self.cancel_drag(editor) {
            if matches!(self.tool, Tool::Place | Tool::Brush | Tool::Draw | Tool::Make) {
                self.tool = Tool::Select;
            } else {
                editor.select(Vec::new());
                self.helper_selection.clear();
                self.selected_parts.clear();
                self.helper_preview.clear();
            }
        }
    }
}

/// What's said of navmesh vertices that couldn't go all the way.
const STOPPED: &str = "As far as the polygons around stay convex";

fn vertex_of(item: &Item) -> Option<VertexRef> {
    match item {
        Item::Vertex(v) => Some(*v),
        _ => None,
    }
}

fn vertices_text(n: usize) -> String {
    format!("{n} {}", if n == 1 { "vertex" } else { "vertices" })
}

/// Holds navmesh vertices back where their polygons would fold; how much of
/// the way they go.
fn hold(reach: &Reach, start: &[(Item, Placement)], now: &mut [(Item, Placement)]) -> f32 {
    let at = |l: &[(Item, Placement)]| l.iter().map(|(_, p)| p.position).collect::<Vec<Vec3>>();
    let part = reach.part(&at(start), &at(now));
    if part < 1.0 {
        for ((_, to), (_, from)) in now.iter_mut().zip(start) {
            to.position = from.position.lerp(to.position, part);
        }
    }
    part
}

/// Puts navmesh vertices on the collision nearest the height they had last.
fn follow_ground(editor: &Editor, last: &[(Item, Placement)], now: &mut [(Item, Placement)]) {
    let points: Vec<Vec3> =
        now.iter().zip(last).map(|((_, p), (_, l))| p.position.truncate().extend(l.position.z)).collect();
    for ((_, p), found) in now.iter_mut().zip(editor.on_collision(&points)) {
        if let Some(g) = found {
            p.position = g;
        }
    }
}

/// How far a drag went: the move, the turn or the scale.
fn readout(tool: Tool, start: &Placement, now: &Placement) -> Option<String> {
    match tool {
        Tool::Move => {
            let d = now.position - start.position;
            Some(format!("{:.2} m  ({:+.2}, {:+.2}, {:+.2})", d.length(), d.x, d.y, d.z))
        }
        Tool::Rotate => {
            let turn = now.orientation * start.orientation.inverse();
            Some(format!("{:.1}°", turn.angle_between(Quat::IDENTITY).to_degrees()))
        }
        Tool::Scale => {
            let s = now.scale / start.scale.max(Vec3::splat(1e-6));
            Some(format!("× {:.2}, {:.2}", s.x, s.z))
        }
        Tool::Select | Tool::Place | Tool::Brush | Tool::Draw | Tool::Make => None,
    }
}

/// "1 object", "3 objects".
pub fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Draws an entity's box (its archetype's, through its transform).
pub fn draw_box(
    painter: &egui::Painter,
    view: &CameraView,
    rect: Rect,
    transform: Mat4,
    min: Vec3,
    max: Vec3,
    stroke: Stroke,
) {
    let corner = |i: usize| {
        let p = Vec3::new(
            if i & 1 != 0 { max.x } else { min.x },
            if i & 2 != 0 { max.y } else { min.y },
            if i & 4 != 0 { max.z } else { min.z },
        );
        view.project(transform.transform_point3(p)).map(|ndc| to_screen(rect, ndc))
    };
    let corners: Vec<Option<Pos2>> = (0..8).map(corner).collect();
    for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
        if let (Some(a), Some(b)) = (corners[a], corners[b]) {
            painter.line_segment([a, b], stroke);
        }
    }
}

/// An entity's box to draw: its archetype's, or a small one without.
pub fn entity_box(editor: &Editor, id: EntityId) -> Option<(Mat4, Vec3, Vec3)> {
    let e = editor.world.entity(id)?;
    let (min, max) = match editor.data().archetypes.get(&e.archetype) {
        Some(a) => (Vec3::from(a.bb_min), Vec3::from(a.bb_max)),
        None => (Vec3::splat(-0.5), Vec3::splat(0.5)),
    };
    Some((Mat4::from_cols_array(&e.transform), min, max))
}
