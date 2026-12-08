//! The Inspector of the ambient mask volumes selected in their layer, in the
//! Inspector's shape: switched on or off, duplicating and deleting them; the
//! last one's box; their falloffs, blending and flags (for every one
//! selected, "—" where they differ); clip planes and textures in Advanced.
//! A change opens its zone and puts it in the project.

use eframe::egui::{self, Color32};
use rf_editor::{AmvRef, Editor, Placement, amv, occlusion};
use rf_formats::formats::databag::{DataBag, ValueType as T};

use crate::map::tools::Tools;
use crate::theme::{self, AXIS_X, AXIS_Y, AXIS_Z, icon};
use crate::ui::{self, Prop};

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

const XYZW: [(&str, Color32); 4] = [("X", AXIS_X), ("Y", AXIS_Y), ("Z", AXIS_Z), ("W", theme::SOFT)];

/// A value being dragged or typed: kept here (with the part changed),
/// written once it's let go.
#[derive(Default)]
pub struct AmvProps {
    pending: Option<(Vec<AmvRef>, &'static str, [f64; 4], usize)>,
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

/// Which parts of a field differ across the volumes.
fn mixed(items: &[DataBag], field: &str) -> [bool; 4] {
    let all: Vec<[f64; 4]> = items.iter().filter_map(|i| number(i, field)).map(|n| n.0).collect();
    let Some(first) = all.first() else { return [false; 4] };
    [0, 1, 2, 3].map(|k| all.iter().any(|v| (v[k] - first[k]).abs() > 1e-6))
}

impl AmvProps {
    /// The fields for a value (or the box's parts): the part changed and its
    /// value, once let go. "—" for a part that differs across `refs`.
    #[allow(clippy::too_many_arguments)]
    fn values(
        &mut self,
        ui: &mut egui::Ui,
        refs: &[AmvRef],
        field: &'static str,
        (now, n, whole): Number,
        mixed: [bool; 4],
        speed: f64,
        letters: &[(&str, Color32)],
    ) -> Option<(usize, f64)> {
        let pending = match &self.pending {
            Some((r, f, v, _)) if r == refs && *f == field => Some(*v),
            _ => None,
        };
        let mut v = pending.unwrap_or(now);
        let decimals = if whole { 0 } else { 3 };
        let (changed, released) = if n == 1 {
            let r = ui::number_edit(ui, &mut v[0], mixed[0] && pending.is_none(), speed, decimals, "");
            (r.changed().then_some(0), r.drag_stopped() || (r.changed() && !r.dragged()) || r.lost_focus())
        } else {
            let mut f: Vec<f32> = v.iter().take(n).map(|x| *x as f32).collect();
            let m: Vec<bool> = mixed.iter().take(n).map(|m| *m && pending.is_none()).collect();
            let e = ui::axes_edit(ui, &mut f, &m, &letters[..n.min(letters.len())], speed, decimals);
            for (o, x) in v.iter_mut().zip(f) {
                *o = x as f64;
            }
            (e.changed, e.released)
        };
        if whole {
            v = v.map(f64::round);
        }
        if let Some(k) = changed {
            self.pending = Some((refs.to_vec(), field, v, k));
        }
        if released
            && let Some((_, _, v, k)) = self.pending.take_if(|(r, f, ..)| r == refs && *f == field)
        {
            return (v[k] != now[k] || mixed[k]).then_some((k, v[k]));
        }
        None
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut Editor,
        tools: &mut Tools,
        filter: &mut String,
        error: &mut Option<String>,
    ) {
        let refs = tools.selected_amv();
        for r in &refs {
            if let Err(e) = editor.open_amv_zone(r.zone) {
                *error = Some(e);
                return;
            }
        }
        let Some(&last) = refs.last() else { return };
        let Some(item) = editor.amv_item(last).cloned() else {
            ui::empty(ui, icon::SUN_HORIZON, "Not there any more", "That volume was deleted, or its zone closed.");
            return;
        };
        let zone = amv::zone_name(last.zone);
        let doc = editor.amv_zone(last.zone);
        let in_project = doc.is_some_and(|z| z.in_project);
        let edited = doc.is_some_and(|z| z.is_edited());
        let n = refs.len();
        let (title, sub) = match n {
            1 => (format!("Volume {}", last.index), format!("Ambient mask volume · zone {zone}")),
            n => (format!("{n} volumes"), format!("Volume {} of {zone} shown; a change goes to all", last.index)),
        };
        ui::header(ui, icon::SUN_HORIZON, &title, &sub, edited);
        ui.add_space(theme::SP_M);

        // The actions.
        let on = item.bool("enabled");
        let (mut switch, mut duplicate, mut delete) = (false, false, false);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(theme::SP_XS, theme::SP_XS);
            if ui::action(ui, icon::CROSSHAIR, "Look at", "The camera onto the selection (Alt+F)").clicked() {
                tools.focus = true;
            }
            let (glyph, label) = if on { (icon::TOGGLE_RIGHT, "Switch off") } else { (icon::TOGGLE_LEFT, "Switch on") };
            let tip = "Switched off, the volume darkens nothing (tested in RedM), and stays in the zone";
            switch = ui::action(ui, glyph, label, tip).clicked();
            let tip = "A copy with a new uuid, and copies of its textures (Ctrl+D)";
            duplicate = ui::action(ui, icon::COPY, "Duplicate", tip).clicked();
            delete = ui::action(ui, icon::TRASH, "", "Take it out of the zone (Delete)").clicked();
        });
        ui.add_space(theme::SP_S);
        if switch
            && let Err(e) = editor.set_amv_enabled(&refs, !on)
        {
            *error = Some(e);
        }
        if duplicate {
            tools.duplicate(editor);
            return;
        }
        if delete {
            tools.delete(editor);
            return;
        }
        // The rest is drawn from what the buttons left.
        let Some(item) = editor.amv_item(last).cloned() else { return };
        let items: Vec<DataBag> = refs.iter().filter_map(|r| editor.amv_item(*r).cloned()).collect();

        // What to know.
        if !item.bool("enabled") {
            let text = "Switched off: it darkens nothing, and stays in the zone.";
            ui::banner(ui, ui::Tone::Neutral, icon::TOGGLE_LEFT, text, None);
        }
        if in_project {
            let text = format!("{zone} is in the project: saved with its textures as {zone}.ymt and .ytd.");
            ui::banner(ui, ui::Tone::Info, icon::INFO, &text, None);
        } else {
            let text = format!("The game's zone: a change puts {zone} in the project.");
            ui::banner(ui, ui::Tone::Neutral, icon::INFO, &text, None);
        }
        if editor.amv_moved(last) {
            let why = if editor.amv_original(last).is_some() {
                "Not where the game has it: its textures were baked for the building there, and light this place as \
                 they lit that one."
            } else {
                "A copy: its textures are its source's, baked for the building that one is on."
            };
            ui::banner(ui, ui::Tone::Warn, icon::WARNING, why, None);
        }

        // The filter.
        ui.add_space(theme::SP_XS);
        ui::search(ui, filter, "Filter the fields");
        ui.add_space(theme::SP_S);
        let filter = filter.trim().to_owned();
        let filtering = !filter.is_empty();
        let mut fails = Vec::new();

        // The box: the last one's.
        let one = [last];
        let p = rf_editor::amvzone::placement(&item);
        let mut moved: Option<Placement> = None;
        let rows = [
            Prop::new("Position", "position").tip("The box's centre, in metres"),
            Prop::new("Heading", "rotation").tip("`rotation`'s first number, as the file has it: degrees, clockwise"),
            Prop::new("Half size", "scale").tip("Half the box's size along each of its axes"),
        ];
        if rows.iter().any(|r| r.matches(&filter)) {
            let badge = if n > 1 { "the last one's" } else { "" };
            ui::section(ui, "amv-transform", "Transform", badge, true, filtering, |ui| {
                let to4 = |v: glam::Vec3| [v.x as f64, v.y as f64, v.z as f64, 0.0];
                let v3 = |p: glam::Vec3, k: usize, x: f64| {
                    let mut a = p.to_array();
                    a[k] = x as f32;
                    glam::Vec3::from(a)
                };
                if rows[0].matches(&filter) {
                    ui::prop(ui, rows[0], |ui| {
                        let now = (to4(p.position), 3, false);
                        if let Some((k, x)) = self.values(ui, &one, "position", now, [false; 4], 0.05, &XYZW) {
                            moved = Some(Placement { position: v3(p.position, k, x), ..p });
                        }
                    });
                }
                if rows[1].matches(&filter) {
                    ui::prop(ui, rows[1], |ui| {
                        // Clockwise, where the gizmo's turn about Z is anticlockwise.
                        let yaw = -occlusion::yaw(&p).to_degrees() as f64;
                        let now = ([yaw, 0.0, 0.0, 0.0], 1, false);
                        if let Some((_, x)) = self.values(ui, &one, "heading", now, [false; 4], 0.5, &XYZW) {
                            let orientation = glam::Quat::from_rotation_z(-(x as f32).to_radians());
                            moved = Some(Placement { orientation, ..p });
                        }
                    });
                }
                if rows[2].matches(&filter) {
                    ui::prop(ui, rows[2], |ui| {
                        let now = (to4(p.scale), 3, false);
                        if let Some((k, x)) = self.values(ui, &one, "scale", now, [false; 4], 0.02, &XYZW) {
                            moved = Some(Placement { scale: v3(p.scale, k, x), ..p });
                        }
                    });
                }
            });
        }
        if let Some(to) = moved {
            match editor.set_amv_placements("Edit volume box", &[(last, to)]) {
                Ok(true) => tools.say("Its textures were baked for the building it was on"),
                Ok(false) => {}
                Err(e) => fails.push(e),
            }
        }

        // Falloff and blending, for all.
        let mut edits: Vec<(String, &'static str, usize, f64)> = Vec::new();
        let blending = Prop::new("Blending", "blendingMode").tip("How it mixes with the volumes it overlaps");
        let shown: Vec<_> = FALLOFF.iter().filter(|(f, l, _)| Prop::new(l, f).matches(&filter)).collect();
        let mut blend_to = None;
        if blending.matches(&filter) || !shown.is_empty() {
            ui::section(ui, "amv-falloff", "Falloff and blending", "", true, filtering, |ui| {
                if blending.matches(&filter) {
                    let mode = item.enum_value("blendingMode");
                    let differ = items.iter().any(|i| i.enum_value("blendingMode") != mode);
                    let name = BLENDING.get(mode as usize).map_or_else(|| mode.to_string(), |s| (*s).to_owned());
                    let shown = if differ { "—".to_owned() } else { name };
                    ui::prop(ui, blending, |ui| {
                        ui::combo(ui, "amv-blending", &shown, |ui| {
                            for (k, name) in BLENDING.iter().enumerate() {
                                if ui.selectable_label(!differ && mode == k as i64, *name).clicked()
                                    && (differ || mode != k as i64)
                                {
                                    blend_to = Some(k as i64);
                                }
                            }
                        });
                    });
                }
                for (field, label, speed) in shown {
                    let Some(number) = number(&item, field) else { continue };
                    let m = mixed(&items, field);
                    ui::prop(ui, Prop::new(label, field), |ui| {
                        if let Some((k, x)) = self.values(ui, &refs, field, number, m, *speed, &XYZW) {
                            edits.push((format!("Volume {}", label.to_lowercase()), field, k, x));
                        }
                    });
                }
            });
        }
        if let Some(k) = blend_to
            && let Err(e) = editor.edit_amv_items("Volume blending", &refs, |i| i.set_enum_value("blendingMode", k))
        {
            fails.push(e);
        }

        // The flags, for all.
        let mut flag_to = None;
        let flags: Vec<_> =
            FLAGS.iter().filter(|(f, l)| "flags".contains(&filter.to_lowercase()) || Prop::new(l, f).matches(&filter)).collect();
        if !flags.is_empty() {
            ui::section(ui, "amv-flags", "Flags", "", true, filtering, |ui| {
                ui::chip_group(ui, "", |ui| {
                    for (field, label) in flags {
                        let count = items.iter().filter(|i| i.bool(*field)).count();
                        let state = ui::Chip::of(count == items.len() && count > 0, count > 0);
                        if ui::chip(ui, state, label, false).on_hover_text(*field).clicked() {
                            flag_to = Some((*field, *label, state != ui::Chip::On));
                        }
                    }
                });
            });
        }
        if let Some((field, label, on)) = flag_to
            && let Err(e) = editor.edit_amv_items(&format!("Volume flag {label}"), &refs, |i| i.set_bool(field, on))
        {
            fails.push(e);
        }

        // Clip planes, textures and uuid.
        ui::section(ui, "amv-advanced", "Advanced", "", false, filtering, |ui| {
            for k in 0..4 {
                let (plane, blend): (&'static str, &'static str) = match k {
                    0 => ("clipPlane0", "clipPlaneBlend0"),
                    1 => ("clipPlane1", "clipPlaneBlend1"),
                    2 => ("clipPlane2", "clipPlaneBlend2"),
                    _ => ("clipPlane3", "clipPlaneBlend3"),
                };
                for (field, label, speed) in [(plane, format!("Clip plane {k}"), 0.01), (blend, format!("Clip blend {k}"), 0.1)]
                {
                    let Some(number) = number(&item, field) else { continue };
                    let prop = Prop::new(&label, field);
                    if !prop.matches(&filter) {
                        continue;
                    }
                    let m = mixed(&items, field);
                    ui::prop(ui, prop, |ui| {
                        if let Some((c, x)) = self.values(ui, &refs, field, number, m, speed, &XYZW) {
                            edits.push((format!("Volume {}", label.to_lowercase()), field, c, x));
                        }
                    });
                }
            }
            let cells = Prop::new("Texture cells", "cellCount").tip("Its textures' size: baked with the volume, not edited");
            if cells.matches(&filter) {
                let text = ["cellCountX", "cellCountY", "cellCountZ"].map(|f| item.i32(f).to_string()).join(" × ");
                ui::prop(ui, cells, |ui| ui::value(ui, &text, true));
            }
            let uuid = Prop::new("Uuid", "uuid").tip("Its textures are named after it: <uuid>_0 and <uuid>_1");
            if uuid.matches(&filter) {
                ui::prop(ui, uuid, |ui| ui::value(ui, &item.u64("uuid").to_string(), true));
            }
        });

        // A part of a value, set on every volume selected.
        for (label, field, k, x) in edits {
            let r = editor.edit_amv_items(&label, &refs, |i| {
                if let Some((mut v, _, _)) = number(i, field) {
                    v[k] = x;
                    set_number(i, field, v);
                }
            });
            if let Err(e) = r {
                fails.push(e);
            }
        }
        if let Some(e) = fails.pop() {
            *error = Some(e);
        }
    }
}
