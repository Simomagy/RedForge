//! The Inspector: what's selected, to see and edit. Every kind of selection
//! has the same shape (`ui::header`, an actions row, a banner when there's
//! something to know, a filter, then sections in a fixed order: Transform,
//! Object, Appearance, Flags, Advanced).
//!
//! An entity's fields edit every selected entity (as in the C#); a value
//! that differs across them shows "—". A value dragged with the mouse is one
//! undo step when let go.

use eframe::egui::{self, RichText};
use glam::{EulerRot, Quat, Vec3};
use rf_editor::{Editor, EntityId, OccluderId, OccluderKind, Placement, occlusion};
use rf_formats::formats::databag::{DataBag, SchemaField, ValueType};
use rf_formats::formats::meta::rsc_schema;
use rf_formats::hash::joaat;

use crate::map::helpers::HelperPart;
use crate::map::tools::{Tools, occluder_key};
use crate::theme::{self, AXIS_X, AXIS_Y, AXIS_Z, icon};
use crate::ui::{self, Prop};

/// `RDR2EntityFlags`, by bit (the C#'s names; the others are unused).
const ENTITY_FLAGS: [(u32, &str); 24] = [
    (0, "Allow full rotation"),
    (1, "Stream low priority"),
    (2, "Disable embedded collisions"),
    (3, "LOD in parent map"),
    (4, "LOD adopt me"),
    (5, "Static entity"),
    (6, "Interior LOD"),
    (15, "LOD use alt fade"),
    (16, "Underwater"),
    (17, "Doesn't touch water"),
    (18, "Doesn't spawn peds"),
    (19, "Cast static shadows"),
    (20, "Cast dynamic shadows"),
    (21, "Ignore time settings"),
    (22, "Don't render shadows"),
    (23, "Only render shadows"),
    (24, "Don't render reflections"),
    (25, "Only render reflections"),
    (26, "Don't render water reflections"),
    (27, "Only render water reflections"),
    (28, "Don't render mirror reflections"),
    (29, "Only render mirror reflections"),
    (30, "Unused 30"),
    (31, "Unused 31"),
];

/// The flags' groups, by bit.
const FLAG_GROUPS: [(&str, &[u32]); 5] = [
    ("Placement", &[0, 5, 2, 16, 17, 18]),
    ("Streaming and LOD", &[1, 3, 4, 6, 15]),
    ("Shadows", &[19, 20, 22, 23]),
    ("Reflections", &[24, 25, 26, 27, 28, 29]),
    ("Other", &[21, 30, 31]),
];

/// Fields shown elsewhere in the Inspector, or not editable here.
const SKIPPED: [&str; 7] = ["archetypeName", "position", "rotation", "scaleXY", "scaleZ", "extensions", "flags"];

/// The sections an entity's fields go in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Object,
    Appearance,
    Advanced,
}

/// An entity field's section, readable name and what it does. The fields
/// not listed go in Advanced, under the game's names.
const FIELDS: [(&str, &str, Section, &str); 11] = [
    ("lodDist", "LOD distance", Section::Object, "How far away it's drawn, in metres"),
    (
        "childLodDist",
        "Children's LOD distance",
        Section::Object,
        "How near its LOD children (the detailed ones) take its place, in metres",
    ),
    (
        "lodLevel",
        "LOD level",
        Section::Object,
        "Where it is in the LOD tree: HD is the detailed one, LOD and SLOD stand in for it from afar, Orphan HD \
         has no LOD parent",
    ),
    (
        "priorityLevel",
        "Priority",
        Section::Object,
        "Which graphics settings stream it: Required always, the optional ones on higher settings only",
    ),
    ("parentIndex", "LOD parent", Section::Object, "Its LOD parent's index in the parent ymap's entities; -1: none"),
    ("numChildren", "LOD children", Section::Object, "How many entities have it as their LOD parent"),
    ("tintValue", "Tint", Section::Appearance, "Which of its archetype's tint palettes it's drawn with"),
    ("blendAgeLayer", "Age", Section::Appearance, "How worn its shaders draw it"),
    ("blendAgeDirt", "Dirt", Section::Appearance, "How dirty its shaders draw it"),
    ("powerGridId", "Power grid", Section::Appearance, "The power grid its lights are on: scripts switch them together"),
    ("id", "Id", Section::Advanced, "Its own number: no two entities of the game share it"),
];

fn field_info(raw: &str) -> Option<(&'static str, Section, &'static str)> {
    FIELDS.iter().find(|f| f.0 == raw).map(|f| (f.1, f.2, f.3))
}

#[derive(Default)]
pub struct Properties {
    /// The placements being dragged: committed when let go.
    pending: Option<Vec<(EntityId, Placement)>>,
    /// An occluder's placement being dragged.
    pending_occluder: Option<(OccluderId, Placement)>,
    /// The selected ambient mask volumes' fields.
    amv: crate::amv_props::AmvProps,
    /// A field being dragged.
    pending_field: Option<(u32, f64)>,
    archetype_text: String,
    archetype_for: Option<(EntityId, usize)>,
    error: Option<String>,
    /// The entity whose fields are shown.
    shown: Option<EntityId>,
    /// A text field being typed in (entity, field, text): kept as typed
    /// until it's let go.
    text: Option<(EntityId, u32, String)>,
    /// A placement copied, to paste on another entity.
    copied: Option<Placement>,
    /// "Place more" was clicked: the Place tool with this archetype.
    place_more: Option<u32>,
    /// The archetype's "Show in Assets" was clicked.
    find_archetype: Option<String>,
    /// Asks for the navmesh under the selection to be cut away.
    cut_navmesh: bool,
    /// The filter: fields whose readable or game name has it.
    filter: String,
}

/// The selected helpers of a layer: the last one's header.
fn parts_header(ui: &mut egui::Ui, parts: &[HelperPart]) {
    let Some(p) = parts.last() else { return };
    let info = &p.info;
    let title = if info.name.is_empty() { info.type_name.clone() } else { info.name.clone() };
    let sub = match (parts.len(), info.owner.is_empty()) {
        (1, true) => info.type_name.clone(),
        (1, false) => format!("{} · {}", info.type_name, info.owner),
        (n, _) => format!("{n} selected; the last shown"),
    };
    ui::header(ui, crate::map::chrome::layer_glyph(p.key.mode), &title, &sub, false);
    ui.add_space(theme::SP_M);
}

/// The last selected helper's fields, read-only: in Advanced (closed at
/// first) when sections of its own came before, as Details otherwise.
fn parts_details(ui: &mut egui::Ui, parts: &[HelperPart], advanced: bool) {
    let Some(p) = parts.last() else { return };
    let (salt, title) = if advanced { ("part-advanced", "Advanced") } else { ("part-details", "Details") };
    ui::section(ui, salt, title, "", !advanced, false, |ui| {
        for (k, v) in &p.info.fields {
            ui::prop(ui, Prop::new(k, ""), |ui| ui::value(ui, v, false));
        }
    });
}

/// The hours the lights of an entity are on (the last of `ids`), to change
/// for all of them: each then has its own lights in place of its
/// archetype's, as the game's interiors do it.
fn light_hours_ui(ui: &mut egui::Ui, editor: &mut Editor, ids: &[EntityId]) -> bool {
    use rf_editor::light_hours::ALWAYS;
    let Some(&id) = ids.last().filter(|id| id.batch_instance().is_none()) else { return false };
    let Some(archetype) = editor.world.entity(id).map(|e| e.archetype) else { return false };
    let Some(of_archetype) = editor.data().archetypes.get(&archetype).and_then(|a| a.lights.clone()) else {
        return false;
    };
    let own = editor.world.entity_lights(id);
    let lights = match &own {
        Some(own) => rf_game::lights::entity_lights(&of_archetype, own),
        None => of_archetype.to_vec(),
    };
    let Some(hours) = lights.first().map(|l| l.time_flags & ALWAYS) else { return false };
    let differ = lights.iter().any(|l| l.time_flags & ALWAYS != hours);
    let whose = if own.is_some() { "its own" } else { "its archetype's" };
    let badge = format!("{} · {}", ui::hours_text(hours), whose);
    let mut set = None;
    ui::section(ui, "entity-lights", "Lights", &badge, true, false, |ui| {
        let mut mask = hours;
        if ui::hours(ui, &mut mask) {
            set = Some(Some(mask));
        }
        ui.horizontal(|ui| {
            let always = ui.add_enabled_ui(hours != ALWAYS || differ, |ui| ui::small(ui, "Always")).inner;
            if always.on_hover_text("On at every hour: for a crypt, a cave, a room with no window").clicked() {
                set = Some(Some(ALWAYS));
            }
            let back = ui.add_enabled_ui(own.is_some(), |ui| ui::small(ui, "As its archetype")).inner;
            if back.on_hover_text("Takes its own lights away: the hours of every object like it again").clicked() {
                set = Some(None);
            }
        });
        if differ {
            note(ui, "Its lights have different hours: the first's are shown, a change sets them all.");
        }
    });
    if let Some(hours) = set {
        editor.set_light_hours(ids, hours);
    }
    true
}

/// A dim line of text in the Inspector.
fn note(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(theme::SIZE - 1.0).color(theme::WEAK)).wrap());
}

/// A field's value as bits, to compare across the selection.
fn raw_value(d: &DataBag, f: &SchemaField) -> u64 {
    let key = f.name;
    match f.data_type {
        ValueType::Float => d.f32(key).to_bits() as u64,
        ValueType::UInt8 => d.u8(key) as u64,
        ValueType::UInt16 => d.u16(key) as u64,
        ValueType::UInt32 | ValueType::Flags32 => d.u32(key) as u64,
        ValueType::Int8 => d.i8(key) as u64,
        ValueType::Int16 => d.i16(key) as u64,
        ValueType::Int32 => d.i32(key) as u64,
        ValueType::UInt64 | ValueType::Int64 => d.u64(key),
        ValueType::Boolean => d.bool(key) as u64,
        ValueType::Hash => d.hash(key) as u64,
        ValueType::Enum8 | ValueType::Enum16 | ValueType::Enum32 => d.enum_value(key) as u64,
        _ => 0,
    }
}

/// Sets a field from [`raw_value`]'s bits (a reset to the game's value).
fn set_raw(d: &mut DataBag, f: &SchemaField, v: u64) {
    let key = f.name;
    match f.data_type {
        ValueType::Float => d.set_f32(key, f32::from_bits(v as u32)),
        ValueType::UInt8 => d.set_u8(key, v as u8),
        ValueType::UInt16 => d.set_u16(key, v as u16),
        ValueType::UInt32 | ValueType::Flags32 => d.set_u32(key, v as u32),
        ValueType::Int8 => d.set_i8(key, v as i8),
        ValueType::Int16 => d.set_i16(key, v as i16),
        ValueType::Int32 => d.set_i32(key, v as i32),
        ValueType::UInt64 | ValueType::Int64 => d.set_u64(key, v),
        ValueType::Boolean => d.set_bool(key, v != 0),
        ValueType::Hash => d.set_hash(key, v as u32),
        ValueType::Enum8 | ValueType::Enum16 | ValueType::Enum32 => d.set_enum_value(key, v as i64),
        _ => {}
    }
}

/// An enum value as a person reads it: `LODTYPES_DEPTH_ORPHANHD` is
/// "Orphan HD", `PRI_OPTIONAL_HIGH` "Optional high".
fn readable_enum(name: &str) -> String {
    let short = ["LODTYPES_DEPTH_", "PRI_"].iter().find_map(|p| name.strip_prefix(p)).unwrap_or(name);
    match short {
        "HD" | "LOD" => return short.to_owned(),
        "ORPHANHD" => return "Orphan HD".into(),
        s if s.starts_with("SLOD") => return format!("SLOD {}", &s[4..]).trim_end().to_owned(),
        _ => {}
    }
    let words = short.to_lowercase().replace('_', " ");
    let mut c = words.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

impl Properties {
    pub fn ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, tools: Option<&mut Tools>) {
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            let mut tools = tools;
            let mut entities = false;
            match tools.as_deref_mut() {
                Some(t) if t.navmesh_preview.is_some() => {
                    crate::navmesh_props::preview_ui(ui, editor, t, &mut self.error);
                }
                Some(t) if !crate::navmesh_props::selected(t).is_empty() => {
                    crate::navmesh_props::ui(ui, editor, t, &mut self.filter, &mut self.error);
                }
                Some(t) if !crate::navmesh_props::selected_vertices(t).is_empty() => {
                    crate::navmesh_props::vertices_ui(ui, editor, t, &mut self.error);
                }
                Some(t) if !t.selected_amv().is_empty() => {
                    self.amv.ui(ui, editor, t, &mut self.filter, &mut self.error);
                }
                Some(t) if !t.selected_parts.is_empty() => {
                    parts_header(ui, &t.selected_parts);
                    // An occluder's actions and box, a light's hours (its
                    // entity's), then the raw fields.
                    let occluder = self.occluder_ui(ui, editor, t);
                    let of_lights: Vec<EntityId> =
                        t.selected_parts.iter().filter_map(|p| crate::map::helpers::light_entity(&p.key)).collect();
                    let lights = light_hours_ui(ui, editor, &of_lights);
                    parts_details(ui, &t.selected_parts, occluder || lights);
                }
                Some(t) if t.mode == crate::map::helpers::Mode::Navmesh => {
                    crate::navmesh_props::nothing_ui(ui, t);
                }
                _ => entities = true,
            }
            if entities {
                self.entity_ui(ui, editor, tools.as_deref_mut());
            }
            if let Some(tools) = tools {
                if std::mem::take(&mut self.cut_navmesh) {
                    tools.cut_navmesh_under(editor);
                }
                if let Some(a) = self.place_more.take() {
                    tools.place_archetype = Some(a);
                    tools.tool = crate::map::tools::Tool::Place;
                }
                if let Some(name) = self.find_archetype.take() {
                    tools.find_in_assets = Some(name);
                }
                // What went wrong goes with the other messages (the toast,
                // and the status bar's bell).
                if let Some(e) = self.error.take() {
                    tools.fail(e);
                }
            }
            if let Some(e) = &self.error {
                ui.colored_label(theme::BAD, e);
            }
        });
    }

    /// The last selected occluder's placement, to edit: a box's centre, size
    /// and angle, a model's position (its vertices move with it).
    fn occluder_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) -> bool {
        let occluders = tools.selected_occluders();
        let Some(&id) = occluders.last() else { return false };
        if !editor.open_map(id.map) {
            return false;
        }
        let Some(saved) = editor.occluder_placement(id) else { return false };
        let mut p = match self.pending_occluder {
            Some((pid, p)) if pid == id => p,
            _ => saved,
        };
        let is_box = id.kind == OccluderKind::Box;
        let mut pos = p.position.to_array();
        let mut size = p.scale.to_array();
        let mut angle = [occlusion::yaw(&p).to_degrees()];
        let n = occluders.len();
        let mut deleted = false;
        ui.horizontal(|ui| {
            let delete = if n == 1 { "Delete".to_owned() } else { format!("Delete {n}") };
            if ui::action(ui, icon::TRASH, &delete, "Remove from the ymap (Delete)").clicked() {
                deleted = true;
            }
        });
        ui.add_space(theme::SP_S);
        if editor.map(id.map).is_some_and(|m| m.is_edited()) {
            ui::banner(
                ui,
                ui::Tone::Info,
                icon::INFO,
                "A changed ymap of the game goes in the project, and replaces the game's when exported.",
                None,
            );
        }
        let xyz = [("X", AXIS_X), ("Y", AXIS_Y), ("Z", AXIS_Z)];
        let mut edits = [ui::AxesEdit::default(); 3];
        ui::section(ui, "occluder-transform", "Transform", "", true, false, |ui| {
            let label = if is_box { "Centre" } else { "Position" };
            ui::prop(ui, Prop::new(label, "").tip("Move it with the gizmo too (Q)"), |ui| {
                edits[0] = ui::axes_edit(ui, &mut pos, &[false; 3], &xyz, 0.05, 3);
            });
            if is_box {
                ui::prop(ui, Prop::new("Size", ""), |ui| {
                    edits[1] = ui::axes_edit(ui, &mut size, &[false; 3], &xyz, 0.05, 3);
                });
                ui::prop(ui, Prop::new("Angle", "").tip("Its turn about Z, in degrees"), |ui| {
                    edits[2] = ui::axes_edit(ui, &mut angle, &[false], &[("Z", AXIS_Z)], 0.5, 1);
                });
            }
        });
        if deleted {
            self.pending_occluder = None;
            tools.delete(editor);
            return true;
        }
        if edits.iter().any(|e| e.changed.is_some()) {
            p = Placement {
                position: Vec3::from(pos),
                orientation: if is_box { Quat::from_rotation_z(angle[0].to_radians()) } else { p.orientation },
                scale: if is_box { Vec3::from(size).max(Vec3::splat(0.01)) } else { p.scale },
            };
            self.pending_occluder = Some((id, p));
            tools.helper_preview = vec![(occluder_key(id), occlusion::change(&saved, &p))];
        }
        if edits.iter().any(|e| e.released)
            && let Some((pid, p)) = self.pending_occluder.take()
        {
            tools.helper_preview.clear();
            editor.set_occluders("Edit occluder", &[(pid, saved, p)]);
        }
        true
    }

    /// The selected entities: the last one's header and fields, a change
    /// going to every one of them.
    fn entity_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, tools: Option<&mut Tools>) {
        let selection = editor.selection().to_vec();
        let Some(&id) = selection.last() else {
            ui::empty(
                ui,
                icon::CURSOR_CLICK,
                "Nothing selected",
                "Click (or right click) an object on the map; Ctrl+click adds more. The Outliner lists those of \
                 its ymap.",
            );
            return;
        };
        self.shown = Some(id);
        let n = selection.len();
        let hashes = editor.hashes();
        let def = editor.entity_def(id).cloned();
        let archetype_hash = def
            .as_ref()
            .map(|d| d.hash("archetypeName"))
            .or_else(|| editor.world.entity(id).map(|e| e.archetype))
            .unwrap_or_default();
        let archetype = hashes.name(archetype_hash);
        let map = editor.world.map_file_name(id.node).unwrap_or("?").to_owned();
        let doc = editor.map(id.node);
        let edited = doc.is_some_and(|m| m.is_edited());
        let copied_in = doc.is_some_and(|m| m.source.is_some() && m.in_project && m.is_edited());

        // The header: what, and where.
        let interior = (id.interior_entity != u32::MAX).then(|| {
            let mlo = editor.entity_def(EntityId { interior_entity: u32::MAX, ..id });
            mlo.map(|d| hashes.name(d.hash("archetypeName"))).unwrap_or_default()
        });
        let (glyph, title, sub) = match (n, id.batch_instance(), &interior) {
            (1, Some((grass, batch, i)), _) => {
                let (glyph, kind) = if grass { (icon::PLANT, "Grass") } else { (icon::TREE, "Instance") };
                (glyph, archetype.clone(), format!("{kind} {i} of batch {batch} · {map}.ymap"))
            }
            (1, None, Some(mlo)) => {
                (icon::CUBE, archetype.clone(), format!("In the interior {mlo} · entity {}", id.interior_entity))
            }
            (1, None, None) => (icon::CUBE, archetype.clone(), format!("{map}.ymap · entity {}", id.entity)),
            (n, _, _) => (icon::SELECTION, format!("{n} objects"), format!("{archetype} shown; a change goes to all")),
        };
        ui::header(ui, glyph, &title, &sub, edited);
        ui.add_space(theme::SP_M);

        // The actions.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(theme::SP_XS, theme::SP_XS);
            if let Some(t) = tools {
                if ui::action(ui, icon::CROSSHAIR, "Look at", "The camera onto the selection (Alt+F)").clicked() {
                    t.focus = true;
                }
                if id.batch_instance().is_none()
                    && ui::action(ui, icon::STAMP, "Place more", "The Place tool, with this archetype").clicked()
                {
                    self.place_more = Some(archetype_hash);
                }
                if ui::action(ui, icon::ARROW_LINE_DOWN, "", "Drop onto what's under it (End)").clicked() {
                    t.drop = true;
                }
                let blender = if t.blender_connected {
                    "Edit in Blender (Ctrl+B)"
                } else {
                    "Edit in Blender (Ctrl+B): open Blender with the RedForge for Blender add-on"
                };
                if ui::action(ui, icon::ARROW_SQUARE_OUT, "", blender).clicked() {
                    t.blender = true;
                }
            }
            if ui::action(ui, icon::SCISSORS, "", crate::map::navdraw::CUT_UNDER).clicked() {
                self.cut_navmesh = true;
            }
        });
        ui.add_space(theme::SP_S);

        // What to know.
        if copied_in {
            let text = format!(
                "{map}.ymap is the game's: the changes are in a copy in the project, which replaces it when exported."
            );
            ui::banner(ui, ui::Tone::Info, icon::INFO, &text, None);
        }
        if interior.is_some() {
            let text = "Changes go to the interior's ytyp: every place it's in.";
            ui::banner(ui, ui::Tone::Neutral, icon::HOUSE, text, None);
        }
        self.interior_flags_ui(ui, editor, id);

        // The filter.
        ui.add_space(theme::SP_XS);
        ui::search(ui, &mut self.filter, "Filter the fields");
        ui.add_space(theme::SP_S);
        let filter = self.filter.trim().to_owned();
        let filtering = !filter.is_empty();

        self.transform_ui(ui, editor, &selection, &filter);
        let Some(def) = def else { return };
        if id.batch_instance().is_some() {
            // An instance of a batch: its own few fields.
            ui::section(ui, "entity-advanced", "Advanced", "", false, filtering, |ui| {
                self.fields_ui(ui, editor, &selection, &def, &filter, None);
            });
            return;
        }
        ui::section(ui, "entity-object", "Object", "", true, filtering, |ui| {
            self.archetype_ui(ui, editor, &selection, &filter);
            self.room_ui(ui, editor, id, &filter);
            self.fields_ui(ui, editor, &selection, &def, &filter, Some(Section::Object));
        });
        ui::section(ui, "entity-appearance", "Appearance", "", true, filtering, |ui| {
            self.fields_ui(ui, editor, &selection, &def, &filter, Some(Section::Appearance));
        });
        let flags = def.u32("flags");
        ui::section(ui, "entity-flags", "Flags", &format!("0x{flags:08X}"), true, filtering, |ui| {
            flags_ui(ui, editor, &selection, flags, &filter);
        });
        light_hours_ui(ui, editor, &selection);
        ui::section(ui, "entity-advanced", "Advanced", "", false, filtering, |ui| {
            let raw = Prop::new("Flags (raw)", "flags").tip("The flags as a number");
            if raw.matches(&filter) {
                ui::prop(ui, raw, |ui| ui::value(ui, &format!("0x{flags:08X}"), true));
            }
            if Prop::new("Class", "").matches(&filter) {
                let class = editor.hashes().name(def.class_name());
                ui::prop(ui, Prop::new("Class", ""), |ui| ui::value(ui, &class, true));
            }
            self.fields_ui(ui, editor, &selection, &def, &filter, Some(Section::Advanced));
        });
    }

    /// Position, rotation and scale of the selection: a drag moves them all
    /// by as much, a number typed sets them all.
    fn transform_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, ids: &[EntityId], filter: &str) {
        let saved: Vec<(EntityId, Placement)> =
            ids.iter().filter_map(|i| editor.placement(*i).map(|p| (*i, p))).collect();
        let Some(&(_, last)) = saved.last() else { return };
        let current = match &self.pending {
            Some(list) if list.len() == saved.len() && list.iter().zip(&saved).all(|(a, b)| a.0 == b.0) => list.clone(),
            _ => saved.clone(),
        };
        let shown = current.last().map_or(last, |c| c.1);
        let euler = |p: &Placement| {
            let (z, y, x) = p.orientation.to_euler(EulerRot::ZYX);
            [x, y, z].map(f32::to_degrees)
        };
        let mut pos = shown.position.to_array();
        let mut rot = euler(&shown);
        let mut scale = [shown.scale.x, shown.scale.z];
        let (pos0, rot0, scale0) = (pos, rot, scale);
        let differs = |a: f32, b: f32, tolerance: f32| (a - b).abs() > tolerance;
        let mixed_pos = [0, 1, 2].map(|i| current.iter().any(|(_, p)| differs(p.position[i], pos[i], 1e-3)));
        let mixed_rot = [0, 1, 2].map(|i| current.iter().any(|(_, p)| differs(euler(p)[i], rot[i], 0.01)));
        let mixed_scale = [
            current.iter().any(|(_, p)| differs(p.scale.x, scale[0], 1e-4)),
            current.iter().any(|(_, p)| differs(p.scale.z, scale[1], 1e-4)),
        ];
        let xyz = [("X", AXIS_X), ("Y", AXIS_Y), ("Z", AXIS_Z)];
        let mut edits = [ui::AxesEdit::default(); 3];
        let mut set = None;
        let rows = [
            Prop::new("Position", "position").tip("Where it is, in metres"),
            Prop::new("Rotation", "rotation").tip("Its turn about X, Y and Z, in degrees"),
            Prop::new("Scale", "scaleXY, scaleZ").tip("Its size: across (XY) and up (Z)"),
        ];
        if !rows.iter().any(|r| r.matches(filter)) {
            return;
        }
        ui::section(ui, "entity-transform", "Transform", "", true, !filter.is_empty(), |ui| {
            if rows[0].matches(filter) {
                ui::prop(ui, rows[0], |ui| edits[0] = ui::axes_edit(ui, &mut pos, &mixed_pos, &xyz, 0.05, 3));
            }
            if rows[1].matches(filter) {
                ui::prop(ui, rows[1], |ui| edits[1] = ui::axes_edit(ui, &mut rot, &mixed_rot, &xyz, 0.5, 2));
            }
            if rows[2].matches(filter) {
                let letters = [("XY", theme::SOFT), ("Z", AXIS_Z)];
                ui::prop(ui, rows[2], |ui| edits[2] = ui::axes_edit(ui, &mut scale, &mixed_scale, &letters, 0.01, 3));
            }
            // Under the values, wrapping there (not back under the labels).
            ui.horizontal(|ui| {
                ui.add_space(ui::LABEL_W + 8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(theme::SP_XS, theme::SP_XS);
                    let tip = "Copy the placement (to paste on other objects), and the position as vector3(...)";
                    if ui::small(ui, "Copy").on_hover_text(tip).clicked() {
                        self.copied = Some(shown);
                        let v = shown.position;
                        ui.ctx().copy_text(format!("vector3({:.3}, {:.3}, {:.3})", v.x, v.y, v.z));
                    }
                    let paste = ui.add_enabled_ui(self.copied.is_some(), |ui| ui::small(ui, "Paste")).inner;
                    if paste.on_hover_text("The placement copied, onto the selection").clicked() {
                        set = self.copied.map(|c| ("Paste placement", Some(c), None, None));
                    }
                    if ui::small(ui, "Reset rotation").clicked() {
                        set = Some(("Reset rotation", None, Some(Quat::IDENTITY), None));
                    }
                    if ui::small(ui, "Reset scale").clicked() {
                        set = Some(("Reset scale", None, None, Some(Vec3::ONE)));
                    }
                });
            });
        });
        if let Some((label, all, orientation, scale)) = set {
            self.pending = None;
            let list: Vec<(EntityId, Placement)> = saved
                .iter()
                .map(|(id, p)| {
                    let mut q = all.unwrap_or(*p);
                    if let Some(o) = orientation {
                        q.orientation = o;
                    }
                    if let Some(s) = scale {
                        q.scale = s;
                    }
                    (*id, q)
                })
                .collect();
            editor.set_placements(label, &list);
            return;
        }
        let changed = edits.iter().enumerate().find_map(|(row, e)| e.changed.map(|axis| (row, axis, e.dragged)));
        if let Some((row, axis, dragged)) = changed {
            let list: Vec<(EntityId, Placement)> = current
                .iter()
                .map(|(id, p)| {
                    let mut q = *p;
                    match row {
                        0 => {
                            q.position[axis] = if dragged { p.position[axis] + pos[axis] - pos0[axis] } else { pos[axis] }
                        }
                        1 => {
                            let mut e = euler(p);
                            e[axis] = if dragged { e[axis] + rot[axis] - rot0[axis] } else { rot[axis] };
                            let [x, y, z] = e.map(f32::to_radians);
                            q.orientation = Quat::from_euler(EulerRot::ZYX, z, y, x);
                        }
                        _ => {
                            let now = if axis == 0 { p.scale.x } else { p.scale.z };
                            let v = if dragged { now + scale[axis] - scale0[axis] } else { scale[axis] };
                            if axis == 0 {
                                q.scale.x = v;
                                q.scale.y = v;
                            } else {
                                q.scale.z = v;
                            }
                        }
                    }
                    (*id, q)
                })
                .collect();
            editor.preview(&list);
            self.pending = Some(list);
        }
        if edits.iter().any(|e| e.released)
            && let Some(list) = self.pending.take()
        {
            editor.set_placements("Placement", &list);
        }
    }

    /// The archetype, by name: Enter sets it on the selection.
    fn archetype_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, ids: &[EntityId], filter: &str) {
        let prop = Prop::new("Archetype", "archetypeName").tip("What it is: a name of the game's or the project's");
        if !prop.matches(filter) {
            return;
        }
        let Some(&id) = ids.last() else { return };
        let names: Vec<u32> =
            ids.iter().filter_map(|i| editor.entity_def(*i)).map(|d| d.hash("archetypeName")).collect();
        let mixed = names.windows(2).any(|w| w[0] != w[1]);
        if self.archetype_for != Some((id, ids.len())) {
            self.archetype_for = Some((id, ids.len()));
            self.error = None;
            self.archetype_text = match (mixed, names.last()) {
                (false, Some(h)) => editor.hashes().name(*h),
                _ => String::new(),
            };
        }
        let mut entered = false;
        let mut find = false;
        ui::prop(ui, prop, |ui| {
            // The button first, from the right: the text takes what's left
            // (wider than the row, it would widen the panel frame by frame).
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::SP_XS;
                find = ui::icon_button(ui, icon::MAGNIFYING_GLASS, "Show it in Assets").clicked();
                let r = ui::text(ui, &mut self.archetype_text, if mixed { "—" } else { "" });
                entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
        });
        if find && !mixed {
            self.find_archetype = Some(editor.hashes().name(names.last().copied().unwrap_or_default()));
        }
        if entered && !self.archetype_text.trim().is_empty() {
            let h = parse_hash(&self.archetype_text);
            if editor.data().archetypes.contains_key(&h) {
                editor.modify("Archetype", |d| d.set_hash("archetypeName", h));
                self.error = None;
            } else {
                self.error = Some(format!("No archetype called {}", self.archetype_text));
            }
        }
    }

    /// The room an interior's entity is in, and a list to put it (and the
    /// rest of the selection that's in the same interior) in another.
    fn room_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, id: EntityId, filter: &str) {
        if id.interior_entity == u32::MAX {
            return;
        }
        let rooms = editor.interior_archetype(id).map(rf_editor::interior::room_names).unwrap_or_default();
        let prop = Prop::new("Room", "").tip(
            "The room it's drawn with: seen when the player is in it, or sees it through a portal. Moving it into \
             another room's box changes it too. limbo is the outside: the shell goes there.",
        );
        if rooms.is_empty() || !prop.matches(filter) {
            return;
        }
        let current = editor.entity_room(id);
        let mut chosen = None;
        ui::prop(ui, prop, |ui| {
            let shown = current.and_then(|r| rooms.get(r)).map_or("In a portal, or in no room", String::as_str);
            ui::combo(ui, "room", shown, |ui| {
                for (i, name) in rooms.iter().enumerate() {
                    if ui.selectable_label(current == Some(i), name).clicked() && current != Some(i) {
                        chosen = Some(i);
                    }
                }
            });
        });
        if let Some(room) = chosen {
            let same = |s: &&EntityId| s.node == id.node && s.entity == id.entity && s.interior_entity != u32::MAX;
            let ids: Vec<EntityId> = editor.selection().iter().filter(same).copied().collect();
            editor.set_room(&ids, room);
        }
    }

    /// For an interior of the project's (the selection is in it, or places
    /// it): how many of its objects lack the flags the game's interior
    /// objects have, and a button that gives them all.
    fn interior_flags_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, id: EntityId) {
        let Some((missing, total)) = editor.interior_flags(id) else { return };
        if missing == 0 {
            return;
        }
        let text = if missing == total {
            format!(
                "None of this interior's {total} objects has the interior flags (0x180000, which nearly all of the \
                 game's interior objects have)."
            )
        } else {
            format!("{missing} of this interior's {total} objects lack the interior flags (0x180000).")
        };
        let action =
            if missing == 1 { "Add the flags to it".to_owned() } else { format!("Add the flags to all {missing}") };
        if ui::banner(ui, ui::Tone::Warn, icon::WARNING, &text, Some(&action))
            && let Err(e) = editor.add_interior_flags(id)
        {
            self.error = Some(e);
        }
    }

    /// The fields of a section (`None`: all but those shown elsewhere), each
    /// as a row: its readable name and the game's, the value, a dot and a
    /// reset when it isn't the game's.
    fn fields_ui(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut Editor,
        ids: &[EntityId],
        def: &DataBag,
        filter: &str,
        section: Option<Section>,
    ) {
        let original = ids.last().and_then(|id| editor.original_entity_def(*id)).cloned();
        let mut go_to = None;
        for f in def.class.fields().to_vec() {
            let name = editor.hashes().name(f.name);
            if f.name == 0x100 || SKIPPED.contains(&name.as_str()) || ["InstMat", "Position"].contains(&name.as_str())
            {
                continue;
            }
            let (label, in_section, tip) = field_info(&name).unwrap_or((name.as_str(), Section::Advanced, ""));
            if section.is_some_and(|s| s != in_section) {
                continue;
            }
            let label = label.to_owned();
            let prop = Prop::new(&label, &name).tip(tip);
            if !prop.matches(filter) {
                continue;
            }
            let now = raw_value(def, &f);
            let game = original.as_ref().map(|o| raw_value(o, &f));
            let modified = ids.len() == 1 && game.is_some_and(|g| g != now);
            let mixed = ids.iter().filter_map(|i| editor.entity_def(*i)).any(|d| raw_value(d, &f) != now);
            // The LOD parent: a button that selects it.
            let parent = match ids {
                [one] if name == "parentIndex" => editor.world.lod_parent(*one),
                _ => None,
            };
            let row = ui::prop(ui, prop.modified(modified), |ui| match parent {
                Some(p) => {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = theme::SP_XS;
                        if ui::icon_button(ui, icon::TREE_STRUCTURE, "Select its LOD parent").clicked() {
                            go_to = Some(p);
                        }
                        self.value_ui(ui, editor, def, &f, &label, mixed);
                    });
                }
                None => self.value_ui(ui, editor, def, &f, &label, mixed),
            });
            if row.reset
                && let Some(g) = game
            {
                editor.modify(&label, |d| set_raw(d, &f, g));
            }
        }
        if let Some(p) = go_to {
            editor.select(vec![p]);
        }
    }

    /// A field's value, to edit; "—" when it differs across the selection.
    fn value_ui(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut Editor,
        def: &DataBag,
        f: &SchemaField,
        label: &str,
        mixed: bool,
    ) {
        let key = f.name;
        let label = label.to_owned();
        let shows_mixed = mixed && self.pending_field.is_none_or(|(k, _)| k != key);
        match f.data_type {
            ValueType::Float => {
                let mut x = self.pending_value(key).unwrap_or(def.f32(key) as f64);
                let r = ui::number_edit(ui, &mut x, shows_mixed, 0.1, 3, "");
                self.commit_number(editor, &r, key, x, &label, move |d, v| d.set_f32(key, v as f32));
            }
            ValueType::UInt8
            | ValueType::UInt16
            | ValueType::UInt32
            | ValueType::Int8
            | ValueType::Int16
            | ValueType::Int32 => {
                let t = f.data_type;
                let raw: i64 = match t {
                    ValueType::UInt8 => def.u8(key) as i64,
                    ValueType::UInt16 => def.u16(key) as i64,
                    ValueType::UInt32 => def.u32(key) as i64,
                    ValueType::Int8 => def.i8(key) as i64,
                    ValueType::Int16 => def.i16(key) as i64,
                    _ => def.i32(key) as i64,
                };
                let (lo, hi) = match t {
                    ValueType::UInt8 => (0, u8::MAX as i64),
                    ValueType::UInt16 => (0, u16::MAX as i64),
                    ValueType::UInt32 => (0, u32::MAX as i64),
                    ValueType::Int8 => (i8::MIN as i64, i8::MAX as i64),
                    ValueType::Int16 => (i16::MIN as i64, i16::MAX as i64),
                    _ => (i32::MIN as i64, i32::MAX as i64),
                };
                let mut x = self.pending_value(key).unwrap_or(raw as f64);
                let r = ui::number_edit(ui, &mut x, shows_mixed, 0.2, 0, "");
                let x = x.round().clamp(lo as f64, hi as f64);
                self.commit_number(editor, &r, key, x, &label, move |d, v| {
                    let v = v as i64;
                    match t {
                        ValueType::UInt8 => d.set_u8(key, v as u8),
                        ValueType::UInt16 => d.set_u16(key, v as u16),
                        ValueType::UInt32 => d.set_u32(key, v as u32),
                        ValueType::Int8 => d.set_i8(key, v as i8),
                        ValueType::Int16 => d.set_i16(key, v as i16),
                        _ => d.set_i32(key, v as i32),
                    }
                });
            }
            ValueType::UInt64 | ValueType::Int64 => {
                let shown = if mixed { String::new() } else { format!("0x{:016X}", def.u64(key)) };
                if let Some(text) = self.text_field(ui, key, shown, mixed) {
                    let t = text.trim().trim_start_matches("0x").trim_start_matches("0X");
                    if let Ok(v) = u64::from_str_radix(t, 16)
                        && (mixed || v != def.u64(key))
                    {
                        editor.modify(&label, |d| d.set_u64(key, v));
                    }
                }
            }
            ValueType::Boolean => {
                let mut b = def.bool(key);
                if ui.add(egui::Checkbox::without_text(&mut b).indeterminate(mixed)).changed() {
                    editor.modify(&label, |d| d.set_bool(key, b));
                }
            }
            ValueType::Hash => {
                let shown = if mixed { String::new() } else { editor.hashes().name(def.hash(key)) };
                if let Some(text) = self.text_field(ui, key, shown, mixed) {
                    let h = parse_hash(&text);
                    if mixed || h != def.hash(key) {
                        editor.modify(&label, |d| d.set_hash(key, h));
                    }
                }
            }
            ValueType::Enum8 | ValueType::Enum16 | ValueType::Enum32 => {
                let v = def.enum_value(key);
                let values = rsc_schema().enumeration(f.type_name).and_then(|e| e.values.clone()).unwrap_or_default();
                let game_name = |v: i64| {
                    values.iter().find(|e| e.value == v).map_or_else(|| v.to_string(), |e| editor.hashes().name(e.name))
                };
                let shown = if mixed { "—".to_owned() } else { readable_enum(&game_name(v)) };
                let mut chosen = None;
                ui::combo(ui, ("enum", key), &shown, |ui| {
                    for e in &values {
                        let raw = game_name(e.value);
                        let on = !mixed && e.value == v;
                        if ui.selectable_label(on, readable_enum(&raw)).on_hover_text(&raw).clicked() {
                            chosen = Some(e.value);
                        }
                    }
                });
                if let Some(c) = chosen.filter(|c| mixed || *c != v) {
                    editor.modify(&label, |d| d.set_enum_value(key, c));
                }
            }
            ValueType::Flags32 => {
                let shown = if mixed { String::new() } else { format!("0x{:08X}", def.u32(key)) };
                if let Some(text) = self.text_field(ui, key, shown, mixed) {
                    let t = text.trim().trim_start_matches("0x").trim_start_matches("0X");
                    if let Ok(v) = u32::from_str_radix(t, 16) {
                        editor.modify(&label, |d| d.set_u32(key, v));
                    }
                }
            }
            _ => {
                ui::value(ui, "(not editable here)", false);
            }
        }
    }

    /// A text field, kept as typed while it has the focus (the data's text
    /// otherwise); its text when it's let go.
    fn text_field(&mut self, ui: &mut egui::Ui, key: u32, from_data: String, mixed: bool) -> Option<String> {
        let shown = self.shown?;
        let mut text = match &self.text {
            Some((e, k, t)) if *e == shown && *k == key => t.clone(),
            _ => from_data,
        };
        let r = ui::text(ui, &mut text, if mixed { "—" } else { "" });
        if r.lost_focus() {
            self.text = None;
            return (!text.trim().is_empty()).then_some(text);
        }
        if r.has_focus() {
            self.text = Some((shown, key, text));
        }
        None
    }

    fn pending_value(&self, key: u32) -> Option<f64> {
        self.pending_field.filter(|(k, _)| *k == key).map(|(_, v)| v)
    }

    /// A number field's edit: shown while dragged, one step when let go.
    fn commit_number(
        &mut self,
        editor: &mut Editor,
        r: &egui::Response,
        key: u32,
        value: f64,
        label: &str,
        set: impl Fn(&mut DataBag, f64),
    ) {
        if r.changed() {
            self.pending_field = Some((key, value));
        }
        if (r.drag_stopped() || (r.changed() && !r.dragged()) || r.lost_focus())
            && let Some((k, v)) = self.pending_field.take()
            && k == key
        {
            editor.modify(label, |d| set(d, v));
        }
    }
}

/// The entity flags as chips in groups: on for all, some ("· some") or none
/// of the selection; a click sets the flag on all, or takes it off all.
fn flags_ui(ui: &mut egui::Ui, editor: &mut Editor, ids: &[EntityId], shown: u32, filter: &str) {
    let all: Vec<u32> = ids.iter().filter_map(|i| editor.entity_def(*i)).map(|d| d.u32("flags")).collect();
    let mut toggle = None;
    for (group, bits) in FLAG_GROUPS {
        let in_group = group.to_lowercase().contains(&filter.to_lowercase());
        let named: Vec<(u32, &str)> = bits
            .iter()
            .filter_map(|b| ENTITY_FLAGS.iter().find(|(x, _)| x == b).map(|(b, n)| (*b, *n)))
            .filter(|(_, n)| in_group || Prop::new(n, "flags").matches(filter))
            .collect();
        if named.is_empty() {
            continue;
        }
        ui::chip_group(ui, group, |ui| {
            for (bit, name) in named {
                let on = all.iter().filter(|f| *f & (1 << bit) != 0).count();
                let state = ui::Chip::of(on == all.len() && on > 0, on > 0);
                if ui::chip(ui, state, name, false).on_hover_text(format!("Bit {bit}")).clicked() {
                    toggle = Some((bit, state != ui::Chip::On));
                }
            }
        });
        ui.add_space(theme::SP_XS);
    }
    let other = shown & !ENTITY_FLAGS.iter().fold(0, |m, (b, _)| m | (1 << b));
    if other != 0 {
        note(ui, &format!("Other bits: 0x{other:08X}"));
    }
    if let Some((bit, on)) = toggle {
        editor.modify("Flags", |d| {
            let f = d.u32("flags");
            d.set_u32("flags", if on { f | (1 << bit) } else { f & !(1 << bit) });
        });
    }
}

/// A name or a `0x…` hash.
fn parse_hash(text: &str) -> u32 {
    let t = text.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).unwrap_or(0),
        None => joaat(&t.to_lowercase()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums_read() {
        assert_eq!(readable_enum("LODTYPES_DEPTH_HD"), "HD");
        assert_eq!(readable_enum("LODTYPES_DEPTH_ORPHANHD"), "Orphan HD");
        assert_eq!(readable_enum("LODTYPES_DEPTH_SLOD1"), "SLOD 1");
        assert_eq!(readable_enum("PRI_OPTIONAL_HIGH"), "Optional high");
        assert_eq!(readable_enum("PRI_REQUIRED"), "Required");
    }

    #[test]
    fn every_named_flag_is_in_a_group() {
        for (bit, _) in ENTITY_FLAGS {
            assert!(FLAG_GROUPS.iter().any(|(_, bits)| bits.contains(&bit)), "bit {bit}");
        }
    }
}
