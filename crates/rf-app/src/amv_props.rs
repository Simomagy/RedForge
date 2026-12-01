//! Properties of the ambient mask volumes selected in "Ambient Mask Volume"
//! mode: switched on or off, their falloffs, blending and flags (for every
//! one selected), the last one's box; deleting and duplicating them. A change
//! opens its zone and puts it in the project.

use eframe::egui::{self, DragValue, RichText};
use rf_editor::{AmvRef, Editor, Placement, amv, occlusion};
use rf_formats::formats::databag::{DataBag, ValueType as T};

use crate::map::tools::Tools;

/// `blendingMode`'s values (`BM_Overwrite`...), in order.
const BLENDING: [&str; 5] = ["Overwrite", "Lerp", "Min", "Max", "Multiply"];

/// The flags, by their fields.
const FLAGS: [(&str, &str); 5] = [
    ("interior", "Interior"),
    ("exterior", "Exterior"),
    ("natural", "Natural"),
    ("attachedToDoor", "Attached to door"),
    ("vehicleInterior", "Vehicle interior"),
];

/// The values of how a volume is applied: field, label, speed.
const FALLOFF: [(&str, &str, f64); 7] = [
    ("falloffScaleMin", "Falloff scale min", 0.01),
    ("falloffScaleMax", "Falloff scale max", 0.01),
    ("falloffPower", "Falloff power", 0.05),
    ("samplingOffsetStrength", "Sampling offset", 0.01),
    ("distance", "Distance", 0.1),
    ("layer", "Layer", 0.1),
    ("order", "Order", 0.1),
];

/// A value being dragged or typed: kept here, written once it's let go.
#[derive(Default)]
pub struct AmvProps {
    pending: Option<(Vec<AmvRef>, &'static str, [f64; 4])>,
}

/// A number field's values (up to four), how many, and whether whole.
type Number = ([f64; 4], usize, bool);

fn number(item: &DataBag, field: &str) -> Option<Number> {
    let f = item.class.field(field)?;
    let mut v = [0.0; 4];
    let (n, whole) = match f.data_type {
        T::Float => {
            v[0] = item.f32(field) as f64;
            (1, false)
        }
        T::Float3 => {
            for (o, x) in v.iter_mut().zip(item.vec3(field)) {
                *o = x as f64;
            }
            (3, false)
        }
        T::Float4 => {
            for (o, x) in v.iter_mut().zip(item.vec4(field)) {
                *o = x as f64;
            }
            (4, false)
        }
        T::Int8 => (v[0] = item.i8(field) as f64, (1, true)).1,
        T::UInt8 => (v[0] = item.u8(field) as f64, (1, true)).1,
        T::Int16 => (v[0] = item.i16(field) as f64, (1, true)).1,
        T::UInt16 => (v[0] = item.u16(field) as f64, (1, true)).1,
        T::Int32 => (v[0] = item.i32(field) as f64, (1, true)).1,
        T::UInt32 => (v[0] = item.u32(field) as f64, (1, true)).1,
        _ => return None,
    };
    Some((v, n, whole))
}

fn set_number(item: &mut DataBag, field: &str, v: [f64; 4]) {
    let Some(t) = item.class.field(field).map(|f| f.data_type) else { return };
    let r = v[0].round();
    match t {
        T::Float => item.set_f32(field, v[0] as f32),
        T::Float3 => item.set_vec3(field, [v[0] as f32, v[1] as f32, v[2] as f32]),
        T::Float4 => item.set_vec4(field, v.map(|x| x as f32)),
        T::Int8 => item.set_i8(field, r as i8),
        T::UInt8 => item.set_u8(field, r.max(0.0) as u8),
        T::Int16 => item.set_i16(field, r as i16),
        T::UInt16 => item.set_u16(field, r.max(0.0) as u16),
        T::Int32 => item.set_i32(field, r as i32),
        T::UInt32 => item.set_u32(field, r.max(0.0) as u32),
        _ => {}
    }
}

impl AmvProps {
    /// Drag values for a field (or the box's parts): the values to write
    /// once let go.
    fn values(
        &mut self,
        ui: &mut egui::Ui,
        refs: &[AmvRef],
        field: &'static str,
        (now, n, whole): Number,
        speed: f64,
    ) -> Option<[f64; 4]> {
        let mut v = match &self.pending {
            Some((r, f, v)) if r == refs && *f == field => *v,
            _ => now,
        };
        let (mut changed, mut released) = (false, false);
        ui.horizontal(|ui| {
            for x in v.iter_mut().take(n) {
                let dv = DragValue::new(x).speed(speed).update_while_editing(false);
                let r = ui.add(if whole { dv.fixed_decimals(0) } else { dv.max_decimals(4) });
                changed |= r.changed();
                released |= r.drag_stopped() || (r.changed() && !r.dragged());
            }
        });
        if released {
            self.pending = None;
            return (v != now).then_some(v);
        }
        if changed {
            self.pending = Some((refs.to_vec(), field, v));
        }
        None
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools, error: &mut Option<String>) {
        let refs = tools.selected_amv();
        for r in &refs {
            if let Err(e) = editor.open_amv_zone(r.zone) {
                *error = Some(e);
                return;
            }
        }
        let Some(&last) = refs.last() else { return };
        let Some(item) = editor.amv_item(last).cloned() else {
            ui.label(RichText::new("That volume isn't there any more.").weak());
            return;
        };
        let mut fail = |e: String| *error = Some(e);
        let zone = amv::zone_name(last.zone);
        ui.horizontal(|ui| {
            ui.label("Ambient Mask Volume");
            ui.label(RichText::new(format!("{} in {zone}", last.index)).strong());
        });
        if refs.len() > 1 {
            ui.label(format!("{} selected: changes go to all of them, the box to the last one", refs.len()));
        }
        let in_project = editor.amv_zone(last.zone).is_some_and(|z| z.in_project);
        let place = if in_project {
            format!("{zone} is in the project: saved with its textures as {zone}.ymt and .ytd")
        } else {
            format!("The game's zone: a change puts {zone} in the project")
        };
        ui.label(RichText::new(place).weak());
        if editor.amv_moved(last) {
            let why = if editor.amv_original(last).is_some() {
                "Not where the game has it: its textures were baked for the building there, and light this place as \
                 they lit that one."
            } else {
                "A copy: its textures are its source's, baked for the building that one is on."
            };
            ui.colored_label(egui::Color32::from_rgb(230, 170, 80), why);
        }

        ui.horizontal(|ui| {
            let on = item.bool("enabled");
            let label = if on { "Switch off" } else { "Switch on" };
            let tip = "Switched off, the volume darkens nothing (tested in RedM), and stays in the zone";
            if ui.button(label).on_hover_text(tip).clicked()
                && let Err(e) = editor.set_amv_enabled(&refs, !on)
            {
                fail(e);
            }
            if ui.button("Duplicate").on_hover_text("A copy with a new uuid, and copies of its textures").clicked() {
                tools.duplicate(editor);
            }
            if ui.button("Delete").clicked() {
                tools.delete(editor);
            }
        });
        if !item.bool("enabled") {
            ui.label(RichText::new("Switched off").weak());
        }
        // The rest is drawn from what the buttons left.
        let Some(item) = editor.amv_item(last).cloned() else { return };
        let one = [last];

        ui.separator();
        ui.label(RichText::new("Box").strong());
        let p = rf_editor::amvzone::placement(&item);
        let mut moved: Option<Placement> = None;
        egui::Grid::new("amv-box").num_columns(2).show(ui, |ui| {
            let to4 = |v: glam::Vec3| [v.x as f64, v.y as f64, v.z as f64, 0.0];
            ui.label("Position");
            if let Some(v) = self.values(ui, &one, "position", (to4(p.position), 3, false), 0.05) {
                moved = Some(Placement { position: glam::Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32), ..p });
            }
            ui.end_row();
            ui.label("Heading").on_hover_text("`rotation`'s first number, as the file has it: degrees, clockwise");
            // Clockwise, where the gizmo's turn about Z is anticlockwise.
            let yaw = -occlusion::yaw(&p).to_degrees() as f64;
            if let Some(v) = self.values(ui, &one, "heading", ([yaw, 0.0, 0.0, 0.0], 1, false), 0.5) {
                moved = Some(Placement { orientation: glam::Quat::from_rotation_z(-(v[0] as f32).to_radians()), ..p });
            }
            ui.end_row();
            ui.label("Half size").on_hover_text("`scale`: half the box's size along each of its axes");
            if let Some(v) = self.values(ui, &one, "scale", (to4(p.scale), 3, false), 0.02) {
                moved = Some(Placement { scale: glam::Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32), ..p });
            }
            ui.end_row();
        });
        if let Some(to) = moved {
            match editor.set_amv_placements("Edit volume box", &[(last, to)]) {
                Ok(true) => tools.say("Its textures were baked for the building it was on"),
                Ok(false) => {}
                Err(e) => fail(e),
            }
        }

        ui.separator();
        ui.label(RichText::new("Falloff and blending").strong());
        egui::Grid::new("amv-falloff").num_columns(2).show(ui, |ui| {
            ui.label("Blending");
            let mode = item.enum_value("blendingMode");
            let shown = BLENDING.get(mode as usize).map_or_else(|| mode.to_string(), |s| (*s).to_owned());
            egui::ComboBox::from_id_salt("amv-blending").selected_text(shown).show_ui(ui, |ui| {
                for (k, name) in BLENDING.iter().enumerate() {
                    if ui.selectable_label(mode == k as i64, *name).clicked()
                        && let Err(e) = editor
                            .edit_amv_items("Volume blending", &refs, |i| i.set_enum_value("blendingMode", k as i64))
                    {
                        fail(e);
                    }
                }
            });
            ui.end_row();
            for (field, label, speed) in FALLOFF {
                let Some(number) = number(&item, field) else { continue };
                ui.label(label);
                if let Some(v) = self.values(ui, &refs, field, number, speed)
                    && let Err(e) = editor
                        .edit_amv_items(&format!("Volume {}", label.to_lowercase()), &refs, |i| set_number(i, field, v))
                {
                    fail(e);
                }
                ui.end_row();
            }
        });

        ui.separator();
        ui.label(RichText::new("Flags").strong());
        ui.horizontal_wrapped(|ui| {
            for (field, label) in FLAGS {
                let mut on = item.bool(field);
                if ui.checkbox(&mut on, label).changed()
                    && let Err(e) =
                        editor.edit_amv_items(&format!("Volume flag {label}"), &refs, |i| i.set_bool(field, on))
                {
                    fail(e);
                }
            }
        });

        egui::CollapsingHeader::new("Clip planes").id_salt("amv-clip").show(ui, |ui| {
            egui::Grid::new("amv-clip-grid").num_columns(2).show(ui, |ui| {
                for k in 0..4 {
                    let (plane, blend): (&'static str, &'static str) = match k {
                        0 => ("clipPlane0", "clipPlaneBlend0"),
                        1 => ("clipPlane1", "clipPlaneBlend1"),
                        2 => ("clipPlane2", "clipPlaneBlend2"),
                        _ => ("clipPlane3", "clipPlaneBlend3"),
                    };
                    for (field, label, speed) in
                        [(plane, format!("Plane {k}"), 0.01), (blend, format!("Blend {k}"), 0.1)]
                    {
                        let Some(number) = number(&item, field) else { continue };
                        ui.label(&label);
                        if let Some(v) = self.values(ui, &refs, field, number, speed)
                            && let Err(e) =
                                editor.edit_amv_items(&format!("Volume clip {}", label.to_lowercase()), &refs, |i| {
                                    set_number(i, field, v)
                                })
                        {
                            fail(e);
                        }
                        ui.end_row();
                    }
                }
            });
        });

        ui.separator();
        egui::Grid::new("amv-fixed").num_columns(2).striped(true).show(ui, |ui| {
            let cells = ["cellCountX", "cellCountY", "cellCountZ"].map(|f| item.i32(f).to_string()).join(" × ");
            ui.label("Texture cells").on_hover_text("Its textures' size: baked with the volume, not edited");
            ui.label(cells);
            ui.end_row();
            ui.label("uuid").on_hover_text("Its textures are named after it: <uuid>_0 and <uuid>_1");
            ui.label(item.u64("uuid").to_string());
            ui.end_row();
        });
    }
}
