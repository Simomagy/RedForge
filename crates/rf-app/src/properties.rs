//! The Properties pane: the selected entity's placement and fields, the ymaps
//! being edited, and the archetype the Place tool places.
//!
//! Fields edit every selected entity (as in the C#); the placement edits the
//! one shown. A value dragged with the mouse is one undo step when let go.

use eframe::egui::{self, DragValue, RichText};
use glam::{EulerRot, Quat, Vec3};
use rf_editor::{Editor, EntityId, OccluderId, OccluderKind, Placement, occlusion};
use rf_formats::formats::databag::{DataBag, SchemaField, ValueType};
use rf_formats::formats::meta::rsc_schema;
use rf_formats::hash::joaat;

use crate::map::helpers::HelperPart;
use crate::map::tools::{Tools, occluder_key};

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

/// Fields shown elsewhere in the pane, or not editable here.
const SKIPPED: [&str; 6] = ["archetypeName", "position", "rotation", "scaleXY", "scaleZ", "extensions"];

#[derive(Default)]
pub struct Properties {
    /// A placement being dragged: committed when let go.
    pending: Option<(EntityId, Placement)>,
    /// An occluder's placement being dragged.
    pending_occluder: Option<(OccluderId, Placement)>,
    /// The selected ambient mask volumes' fields.
    amv: crate::amv_props::AmvProps,
    /// A field being dragged.
    pending_field: Option<(u32, f64)>,
    archetype_text: String,
    archetype_for: Option<EntityId>,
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
    /// Asks for the navmesh under the selection to be cut away.
    cut_navmesh: bool,
}

/// The selected helpers of the selection mode (the last one's fields).
fn parts_ui(ui: &mut egui::Ui, parts: &[HelperPart]) {
    let Some(p) = parts.last() else { return };
    if parts.len() > 1 {
        ui.label(format!("{} selected; showing the last", parts.len()));
    }
    let info = &p.info;
    ui.horizontal(|ui| {
        ui.label(&info.type_name);
        ui.label(RichText::new(&info.name).strong());
    });
    if !info.owner.is_empty() {
        ui.horizontal(|ui| {
            ui.label("In");
            ui.label(RichText::new(&info.owner).strong());
        });
    }
    egui::Grid::new("helper-fields").num_columns(2).striped(true).show(ui, |ui| {
        for (k, v) in &info.fields {
            ui.label(k);
            ui.label(v);
            ui.end_row();
        }
    });
}

/// The hours as text: "always", "never", "18:00 to 06:00" for one stretch
/// (through midnight too), or how many.
fn hours_text(hours: u32) -> String {
    let on = |h: u32| hours >> (h % 24) & 1 == 1;
    let starts: Vec<u32> = (0..24).filter(|&h| on(h) && !on(h + 23)).collect();
    match (hours.count_ones(), starts.as_slice()) {
        (24, _) => "always".into(),
        (0, _) => "never".into(),
        (n, [start]) => format!("{start:02}:00 to {:02}:00", (start + n) % 24),
        (n, _) => format!("{n} hours"),
    }
}

/// The hours the lights of an entity are on (the last of `ids`), to change
/// for all of them: each then has its own lights in place of its
/// archetype's, as the game's interiors do it.
fn light_hours_ui(ui: &mut egui::Ui, editor: &mut Editor, ids: &[EntityId]) {
    use rf_editor::light_hours::ALWAYS;
    let Some(&id) = ids.last().filter(|id| id.batch_instance().is_none()) else { return };
    let Some(archetype) = editor.world.entity(id).map(|e| e.archetype) else { return };
    let Some(of_archetype) = editor.data().archetypes.get(&archetype).and_then(|a| a.lights.clone()) else { return };
    let own = editor.world.entity_lights(id);
    let lights = match &own {
        Some(own) => rf_game::lights::entity_lights(&of_archetype, own),
        None => of_archetype.to_vec(),
    };
    let Some(hours) = lights.first().map(|l| l.time_flags & ALWAYS) else { return };
    let differ = lights.iter().any(|l| l.time_flags & ALWAYS != hours);
    let mut set = None;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Lights on");
        ui.label(RichText::new(hours_text(hours)).strong());
        ui.label(RichText::new(if own.is_some() { "(this one's own)" } else { "(its archetype's)" }).weak());
    });
    for row in 0..2u32 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            for h in row * 12..row * 12 + 12 {
                let label = ui.selectable_label(hours >> h & 1 == 1, RichText::new(format!("{h:02}")).small());
                if label.on_hover_text(format!("From {h:02}:00 to {h:02}:59")).clicked() {
                    set = Some(Some(hours ^ (1 << h)));
                }
            }
        });
    }
    ui.horizontal(|ui| {
        let always = ui.add_enabled(hours != ALWAYS || differ, egui::Button::new("Always").small());
        if always.on_hover_text("On at every hour: for a crypt, a cave, a room with no window").clicked() {
            set = Some(Some(ALWAYS));
        }
        let back = ui.add_enabled(own.is_some(), egui::Button::new("As its archetype").small());
        if back.on_hover_text("Takes its own lights away: the hours of every object like it again").clicked() {
            set = Some(None);
        }
    });
    if differ {
        ui.label(
            RichText::new("Its lights have different hours: the first's are shown, a change sets them all.").weak(),
        );
    }
    if let Some(hours) = set {
        editor.set_light_hours(ids, hours);
    }
}

impl Properties {
    pub fn ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, tools: Option<&mut Tools>) {
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            let mut tools = tools;
            // The grass brush's options first while it's the tool.
            if let Some(t) = tools.as_deref_mut()
                && t.tool == crate::map::tools::Tool::Brush
            {
                crate::brush::ui(ui, editor, t);
                ui.separator();
            }
            match tools.as_deref_mut() {
                Some(t) if t.navmesh_preview.is_some() => {
                    crate::navmesh_props::preview_ui(ui, editor, t, &mut self.error);
                }
                Some(t) if !crate::navmesh_props::selected(t).is_empty() => {
                    crate::navmesh_props::ui(ui, editor, t, &mut self.error);
                }
                Some(t) if !crate::navmesh_props::selected_vertices(t).is_empty() => {
                    crate::navmesh_props::vertices_ui(ui, editor, t, &mut self.error);
                }
                Some(t) if !t.selected_amv().is_empty() => {
                    self.amv.ui(ui, editor, t, &mut self.error);
                }
                Some(t) if !t.selected_parts.is_empty() => {
                    parts_ui(ui, &t.selected_parts);
                    // A light's hours are its entity's.
                    let of_lights: Vec<EntityId> =
                        t.selected_parts.iter().filter_map(|p| crate::map::helpers::light_entity(&p.key)).collect();
                    light_hours_ui(ui, editor, &of_lights);
                    self.occluder_ui(ui, editor, t);
                }
                Some(t) if t.mode == crate::map::helpers::Mode::Navmesh => {
                    crate::navmesh_props::nothing_ui(ui, editor, t);
                }
                _ => self.selection_ui(ui, editor),
            }
            ui.separator();
            if let Some(tools) = tools {
                if std::mem::take(&mut self.cut_navmesh) {
                    tools.cut_navmesh_under(editor);
                }
                if let Some(a) = self.place_more.take() {
                    tools.place_archetype = Some(a);
                    tools.tool = crate::map::tools::Tool::Place;
                }
                self.place_ui(ui, editor, tools);
                ui.separator();
            }
            if let Some(e) = &self.error {
                ui.separator();
                ui.colored_label(egui::Color32::from_rgb(230, 110, 90), e);
            }
        });
    }

    /// The last selected occluder's placement, to edit: a box's centre, size
    /// and angle, a model's position (its vertices move with it).
    fn occluder_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
        let occluders = tools.selected_occluders();
        let Some(&id) = occluders.last() else { return };
        if !editor.open_map(id.map) {
            return;
        }
        let Some(saved) = editor.occluder_placement(id) else { return };
        let mut p = match self.pending_occluder {
            Some((pid, p)) if pid == id => p,
            _ => saved,
        };
        let is_box = id.kind == OccluderKind::Box;
        let mut pos = p.position.to_array();
        let mut size = p.scale.to_array();
        let mut angle = [occlusion::yaw(&p).to_degrees()];
        let mut changed = false;
        let mut released = false;
        let mut row = |ui: &mut egui::Ui, label: &str, values: &mut [f32], speed: f64| {
            ui.horizontal(|ui| {
                ui.label(label);
                for v in values.iter_mut() {
                    let r = ui.add(DragValue::new(v).speed(speed).max_decimals(4).update_while_editing(false));
                    changed |= r.changed();
                    released |= r.drag_stopped() || (r.changed() && !r.dragged());
                }
            });
        };
        ui.add_space(4.0);
        row(ui, if is_box { "Centre" } else { "Position" }, &mut pos, 0.05);
        if is_box {
            row(ui, "Size", &mut size, 0.05);
            row(ui, "Angle °", &mut angle, 0.5);
        }
        let n = occluders.len();
        let delete = if n == 1 { "Delete".to_owned() } else { format!("Delete {n}") };
        let mut deleted = false;
        ui.horizontal(|ui| {
            if ui.small_button(delete).on_hover_text("Remove from the ymap (Delete)").clicked() {
                deleted = true;
            }
            if editor.map(id.map).is_some_and(|m| m.is_edited()) {
                ui.label(RichText::new("ymap edited").color(egui::Color32::from_rgb(255, 160, 40)));
            }
        });
        ui.label(
            RichText::new(
                "Move, rotate and scale it with the gizmo (Q, E, T). A changed ymap of the game goes in \
                 the project, and replaces the game's when exported.",
            )
            .weak(),
        );
        if deleted {
            self.pending_occluder = None;
            tools.delete(editor);
            return;
        }
        if changed {
            p = Placement {
                position: Vec3::from(pos),
                orientation: if is_box { Quat::from_rotation_z(angle[0].to_radians()) } else { p.orientation },
                scale: if is_box { Vec3::from(size).max(Vec3::splat(0.01)) } else { p.scale },
            };
            self.pending_occluder = Some((id, p));
            tools.helper_preview = vec![(occluder_key(id), occlusion::change(&saved, &p))];
        }
        if released && let Some((pid, p)) = self.pending_occluder.take() {
            tools.helper_preview.clear();
            editor.set_occluders("Edit occluder", &[(pid, saved, p)]);
        }
    }

    fn selection_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor) {
        let selection = editor.selection().to_vec();
        let Some(&id) = selection.last() else {
            ui.label(RichText::new("Nothing selected. Right click (or click) something in the map.").weak());
            return;
        };
        if selection.len() > 1 {
            ui.label(format!("{} selected; showing the last, fields change all of them", selection.len()));
        }
        self.shown = Some(id);
        let hashes = editor.hashes();
        let info = editor.world.entity(id);
        let map = editor.world.map_file_name(id.node).unwrap_or("?").to_owned();
        let edited = editor.map(id.node).is_some_and(|m| m.is_edited());
        ui.horizontal(|ui| {
            ui.label("ymap");
            ui.label(RichText::new(&map).strong());
            if edited {
                ui.label(RichText::new("edited").color(egui::Color32::from_rgb(255, 160, 40)));
            }
        });
        if let Some((grass, batch, instance)) = id.batch_instance() {
            let kind = if grass { "grass" } else { "props" };
            ui.label(format!("Instance {instance} of the {kind} batch {batch}"));
            let name = info.map(|e| hashes.name(e.archetype)).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label("Archetype");
                ui.label(RichText::new(name).strong());
            });
            ui.label(
                RichText::new(if grass {
                    "Instanced grass moves within its batch's box, turns about Z and scales evenly."
                } else {
                    "An instance of its batch: its archetype is the batch's."
                })
                .weak(),
            );
            self.placement_ui(ui, editor, id);
            let Some(def) = editor.entity_def(id).cloned() else { return };
            ui.add_space(4.0);
            egui::Grid::new("fields").num_columns(2).striped(true).show(ui, |ui| {
                for f in def.class.fields().to_vec() {
                    let name = editor.hashes().name(f.name);
                    if f.name == 0x100 || ["InstMat", "Position"].contains(&name.as_str()) {
                        continue;
                    }
                    if self.field_ui(ui, editor, &def, &f, &name) {
                        ui.end_row();
                    }
                }
            });
            return;
        }
        if id.interior_entity != u32::MAX {
            let mlo = editor.entity_def(rf_editor::EntityId { interior_entity: u32::MAX, ..id });
            let name = mlo.map(|d| hashes.name(d.hash("archetypeName"))).unwrap_or_default();
            ui.label(format!("Entity {} of the interior {name} (entity {})", id.interior_entity, id.entity));
            ui.label(RichText::new("Changes go to the interior's ytyp: every place it's in.").weak());
        } else {
            ui.label(format!("Entity {}", id.entity));
        }
        let _ = info;

        // The archetype, by name.
        if self.archetype_for != Some(id) {
            self.archetype_for = Some(id);
            self.error = None;
            self.archetype_text =
                editor.entity_def(id).map(|d| hashes.name(d.hash("archetypeName"))).unwrap_or_default();
        }
        ui.horizontal(|ui| {
            ui.label("Archetype");
            let place = ui
                .button(crate::theme::icon::STAMP)
                .on_hover_text("Place more of this: the Place tool, with this archetype");
            if place.clicked() {
                self.place_more = editor.entity_def(id).map(|d| d.hash("archetypeName"));
            }
            let r = ui.text_edit_singleline(&mut self.archetype_text);
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let h = parse_hash(&self.archetype_text);
                if editor.data().archetypes.contains_key(&h) {
                    editor.modify("Archetype", |d| d.set_hash("archetypeName", h));
                    self.error = None;
                } else {
                    self.error = Some(format!("No archetype called {}", self.archetype_text));
                }
            }
        });

        self.room_ui(ui, editor, id);
        self.interior_flags_ui(ui, editor, id);
        self.placement_ui(ui, editor, id);
        light_hours_ui(ui, editor, &selection);
        let tip = crate::map::navdraw::CUT_UNDER;
        self.cut_navmesh |= ui.button("Cut the navmesh under it").on_hover_text(tip).clicked();
        let Some(def) = editor.entity_def(id).cloned() else { return };
        ui.add_space(4.0);
        egui::Grid::new("fields").num_columns(2).striped(true).show(ui, |ui| {
            for f in def.class.fields().to_vec() {
                let name = editor.hashes().name(f.name);
                if f.name == 0x100 || SKIPPED.contains(&name.as_str()) {
                    continue;
                }
                if self.field_ui(ui, editor, &def, &f, &name) {
                    ui.end_row();
                }
            }
        });
    }

    /// The room an interior's entity is in, and a list to put it (and the
    /// rest of the selection that's in the same interior) in another.
    fn room_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, id: EntityId) {
        if id.interior_entity == u32::MAX {
            return;
        }
        let rooms = editor.interior_archetype(id).map(rf_editor::interior::room_names).unwrap_or_default();
        if rooms.is_empty() {
            return;
        }
        let current = editor.entity_room(id);
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.label("Room");
            let shown = current.and_then(|r| rooms.get(r)).map_or("none", String::as_str);
            egui::ComboBox::from_id_salt("room")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (i, name) in rooms.iter().enumerate() {
                        if ui.selectable_label(current == Some(i), name).clicked() && current != Some(i) {
                            chosen = Some(i);
                        }
                    }
                })
                .response
                .on_hover_text(
                    "The room it's drawn with: seen when the player is in it, or sees it through a portal. \
                     Moving it into another room's box changes it too. limbo is the outside: the shell goes there.",
                );
            if current.is_none() {
                ui.label(RichText::new("in a portal, or in no room").weak());
            }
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
        let warn = ui.visuals().warn_fg_color;
        let glyph = crate::theme::icon::WARNING;
        let text = if missing == total {
            format!("{glyph}  None of this interior's {total} objects has the interior flags")
        } else {
            format!("{glyph}  {missing} of this interior's {total} objects lack the interior flags")
        };
        ui.label(RichText::new(text).color(warn)).on_hover_text(
            "Flags 0x180000, which nearly all of the game's interior objects have. RedForge gives them to \
             what's placed, pasted or moved into an interior; the objects placed before need them added.",
        );
        let button = ui
            .button(format!("Add the flags to {}", if missing == 1 { "it".into() } else { format!("all {missing}") }));
        if button.on_hover_text("One undo step; their other flags stay as they are").clicked()
            && let Err(e) = editor.add_interior_flags(id)
        {
            self.error = Some(e);
        }
    }

    fn placement_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, id: EntityId) {
        let Some(saved) = editor.placement(id) else { return };
        let mut p = match self.pending {
            Some((pid, p)) if pid == id => p,
            _ => saved,
        };
        let (z, y, x) = p.orientation.to_euler(EulerRot::ZYX);
        let mut euler = Vec3::new(x, y, z).to_array().map(f32::to_degrees);
        let mut pos = p.position.to_array();
        let mut scale = [p.scale.x, p.scale.z];
        let mut changed = false;
        let mut released = false;
        let mut row = |ui: &mut egui::Ui, label: &str, values: &mut [f32], speed: f64| {
            ui.horizontal(|ui| {
                ui.label(label);
                for v in values.iter_mut() {
                    // Typed values count when Enter or a click elsewhere ends them.
                    let r = ui.add(DragValue::new(v).speed(speed).max_decimals(4).update_while_editing(false));
                    changed |= r.changed();
                    released |= r.drag_stopped() || (r.changed() && !r.dragged());
                }
            });
        };
        row(ui, "Position", &mut pos, 0.05);
        row(ui, "Rotation °", &mut euler, 0.5);
        row(ui, "Scale XY, Z", &mut scale, 0.01);
        // Copy, paste and reset the placement.
        let mut set = None;
        ui.horizontal(|ui| {
            let tip = "Copy the placement (to paste on another object), and the position as vector3(...)";
            if ui.small_button("Copy").on_hover_text(tip).clicked() {
                self.copied = Some(p);
                let v = p.position;
                ui.ctx().copy_text(format!("vector3({:.3}, {:.3}, {:.3})", v.x, v.y, v.z));
            }
            if ui.add_enabled(self.copied.is_some(), egui::Button::new("Paste").small()).clicked() {
                set = self.copied.map(|c| ("Paste placement", c));
            }
            if ui.small_button("Reset rotation").clicked() {
                set = Some(("Reset rotation", Placement { orientation: Quat::IDENTITY, ..p }));
            }
            if ui.small_button("Reset scale").clicked() {
                set = Some(("Reset scale", Placement { scale: Vec3::ONE, ..p }));
            }
        });
        if let Some((label, to)) = set {
            self.pending = None;
            editor.set_placements(label, &[(id, to)]);
            return;
        }
        if changed {
            let [x, y, z] = euler.map(f32::to_radians);
            p = Placement {
                position: Vec3::from(pos),
                orientation: Quat::from_euler(EulerRot::ZYX, z, y, x),
                scale: Vec3::new(scale[0], scale[0], scale[1]),
            };
            self.pending = Some((id, p));
            editor.preview(&[(id, p)]);
        }
        if released && let Some((pid, p)) = self.pending.take() {
            editor.set_placements("Placement", &[(pid, p)]);
        }
    }

    /// One field's row; false when it isn't shown.
    fn field_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, def: &DataBag, f: &SchemaField, name: &str) -> bool {
        let key = f.name;
        let label = name.to_owned();
        // An entity's flags are a plain number in the schema.
        let entity_flags = name == "flags" && def.class_name() == joaat("CEntityDef");
        let data_type = if entity_flags { ValueType::Flags32 } else { f.data_type };
        match data_type {
            ValueType::Float => {
                let v = self.pending_value(key).map_or(def.f32(key), |v| v as f32);
                let mut x = v;
                ui.label(name);
                let r = ui.add(DragValue::new(&mut x).speed(0.1).max_decimals(3).update_while_editing(false));
                self.number_edit(editor, &r, key, x as f64, &label, move |d, v| d.set_f32(key, v as f32));
            }
            ValueType::UInt8
            | ValueType::UInt16
            | ValueType::UInt32
            | ValueType::Int8
            | ValueType::Int16
            | ValueType::Int32 => {
                let raw: i64 = match f.data_type {
                    ValueType::UInt8 => def.u8(key) as i64,
                    ValueType::UInt16 => def.u16(key) as i64,
                    ValueType::UInt32 => def.u32(key) as i64,
                    ValueType::Int8 => def.i8(key) as i64,
                    ValueType::Int16 => def.i16(key) as i64,
                    _ => def.i32(key) as i64,
                };
                let mut x = self.pending_value(key).map_or(raw, |v| v as i64);
                let t = f.data_type;
                let range = match t {
                    ValueType::UInt8 => 0..=u8::MAX as i64,
                    ValueType::UInt16 => 0..=u16::MAX as i64,
                    ValueType::UInt32 => 0..=u32::MAX as i64,
                    ValueType::Int8 => i8::MIN as i64..=i8::MAX as i64,
                    ValueType::Int16 => i16::MIN as i64..=i16::MAX as i64,
                    _ => i32::MIN as i64..=i32::MAX as i64,
                };
                ui.label(name);
                let r = ui.add(DragValue::new(&mut x).speed(0.2).range(range).update_while_editing(false));
                self.number_edit(editor, &r, key, x as f64, &label, move |d, v| {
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
                ui.label(name);
                if let Some(text) = self.text_field(ui, key, format!("0x{:016X}", def.u64(key))) {
                    let t = text.trim().trim_start_matches("0x").trim_start_matches("0X");
                    if let Ok(v) = u64::from_str_radix(t, 16)
                        && v != def.u64(key)
                    {
                        editor.modify(&label, |d| d.set_u64(key, v));
                    }
                }
            }
            ValueType::Boolean => {
                ui.label(name);
                let mut b = def.bool(key);
                if ui.checkbox(&mut b, "").changed() {
                    editor.modify(&label, |d| d.set_bool(key, b));
                }
            }
            ValueType::Hash => {
                ui.label(name);
                if let Some(text) = self.text_field(ui, key, editor.hashes().name(def.hash(key))) {
                    let h = parse_hash(&text);
                    if h != def.hash(key) {
                        editor.modify(&label, |d| d.set_hash(key, h));
                    }
                }
            }
            ValueType::Enum8 | ValueType::Enum16 | ValueType::Enum32 => {
                ui.label(name);
                let v = def.enum_value(key);
                let values = rsc_schema().enumeration(f.type_name).and_then(|e| e.values.clone()).unwrap_or_default();
                let value_name = |v: i64| {
                    values.iter().find(|e| e.value == v).map_or_else(|| v.to_string(), |e| editor.hashes().name(e.name))
                };
                let mut chosen = v;
                egui::ComboBox::from_id_salt(("enum", key)).selected_text(value_name(v)).show_ui(ui, |ui| {
                    for e in &values {
                        ui.selectable_value(&mut chosen, e.value, value_name(e.value));
                    }
                });
                if chosen != v {
                    editor.modify(&label, |d| d.set_enum_value(key, chosen));
                }
            }
            ValueType::Flags32 => {
                ui.label(name);
                let flags = def.u32(key);
                // Its id isn't the label's, which changes with every flag.
                let header = egui::CollapsingHeader::new(format!("0x{flags:08X}")).id_salt(("flags", key));
                header.show(ui, |ui| {
                    let bits: Vec<(u32, String)> = if entity_flags {
                        ENTITY_FLAGS.iter().map(|(b, n)| (*b, n.to_string())).collect()
                    } else {
                        (0..32).map(|b| (b, format!("bit {b}"))).collect()
                    };
                    for (bit, text) in bits {
                        let mut on = flags & (1 << bit) != 0;
                        if ui.checkbox(&mut on, text).changed() {
                            // Only this bit changes, in every selected entity.
                            editor.modify(&label, |d| {
                                let f = d.u32(key);
                                d.set_u32(key, if on { f | (1 << bit) } else { f & !(1 << bit) });
                            });
                        }
                    }
                    if entity_flags {
                        let other = flags & !ENTITY_FLAGS.iter().fold(0, |m, (b, _)| m | (1 << b));
                        if other != 0 {
                            ui.label(RichText::new(format!("Other bits: 0x{other:08X}")).weak());
                        }
                    }
                });
            }
            _ => return false,
        }
        true
    }

    /// A text field, kept as typed while it has the focus (the data's text
    /// otherwise); its text when it's let go.
    fn text_field(&mut self, ui: &mut egui::Ui, key: u32, from_data: String) -> Option<String> {
        let shown = self.shown?;
        let mut text = match &self.text {
            Some((e, k, t)) if *e == shown && *k == key => t.clone(),
            _ => from_data,
        };
        let r = ui.text_edit_singleline(&mut text);
        if r.lost_focus() {
            self.text = None;
            return Some(text);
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
    fn number_edit(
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

    /// The archetype the Place tool places (chosen in Objects).
    fn place_ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
        ui.heading("Place");
        match tools.place_archetype {
            Some(a) => {
                ui.label(format!("Archetype: {}", editor.hashes().name(a)));
            }
            None => {
                ui.label(
                    RichText::new("Choose an archetype in Objects (View > Objects), then click in the map.").weak(),
                );
            }
        }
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
