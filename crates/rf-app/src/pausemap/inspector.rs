//! The pause map's side of the Inspector: the selected layer's header,
//! actions and fields (a value dragged is one undo step when let go, a text
//! one when the field is left), or, with nothing selected, the tool's
//! settings and the fonts.

use eframe::egui::{self, RichText};
use rf_editor::Editor;
use rf_editor::pausemap::families::Layer;
use rf_editor::pausemap::fonts::{Font, file_font_name};
use rf_editor::pausemap::project::*;
use rf_editor::pausemap::{buildings, commands};

use super::{PauseMap, Tool};
use crate::settings::Settings;
use crate::theme::{self, icon};
use crate::ui::{self, Prop};

/// A number of an object: its name, value, ranges, step, unit and where it
/// goes.
struct Field<T> {
    name: &'static str,
    value: f64,
    /// The slider's range, and the value's.
    soft: std::ops::RangeInclusive<f64>,
    hard: std::ops::RangeInclusive<f64>,
    step: f64,
    unit: &'static str,
    field: fn(&mut T) -> &mut f64,
}

/// A [`Field`]: name, value, the slider's range, the value's, step, unit,
/// where it goes.
macro_rules! field {
    ($name:expr, $value:expr, $soft:expr, $hard:expr, $step:expr, $unit:expr, $f:expr) => {
        Field { name: $name, value: $value, soft: $soft, hard: $hard, step: $step, unit: $unit, field: $f }
    };
}

/// The font files added, one path a line.
const FONTS: &str = "PauseMap.Fonts";

/// The fonts added before, into the editor.
pub fn load_user_fonts(ed: &mut Editor, settings: &Settings) {
    let Some(list) = settings.get(FONTS) else { return };
    for path in list.lines().filter(|l| !l.is_empty()) {
        let p = std::path::Path::new(path);
        match std::fs::read(p).map_err(|e| e.to_string()).and_then(|d| Font::from_file(&file_font_name(p), path, d)) {
            Ok(f) => ed.pause_assets.fonts.add(f),
            Err(e) => log::warn!("{path}: {e}"),
        }
    }
    ed.pause_assets.lettering.clear();
}

/// A change to one object from a field: kept as a draft while the field is
/// dragged or typed in, one step when it's let go.
fn change(
    pm: &mut PauseMap,
    ed: &mut Editor,
    id: &str,
    label: &str,
    r: &egui::Response,
    f: impl FnOnce(&mut MapObject),
) {
    if r.changed() {
        let mut d = pm.objects(ed).to_vec();
        if let Some(o) = d.iter_mut().find(|o| o.id() == id) {
            f(o);
        }
        if r.dragged() || r.has_focus() {
            pm.draft = Some(d);
        } else {
            pm.edit(ed, label, d);
        }
    }
    if (r.drag_stopped() || r.lost_focus()) && pm.draft.is_some() && !pm.busy() {
        pm.commit(ed, label);
    }
}

/// A number's row: a slider over `soft`, then its value (typed or dragged),
/// which may go anywhere in `hard`.
fn number(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f64,
    soft: std::ops::RangeInclusive<f64>,
    hard: std::ops::RangeInclusive<f64>,
    step: f64,
    unit: &str,
) -> [egui::Response; 2] {
    let decimals = if step >= 1.0 {
        0
    } else if step >= 0.1 {
        1
    } else {
        2
    };
    ui::prop(ui, Prop::new(label, ""), |ui| {
        ui.spacing_mut().item_spacing.x = theme::SP_S;
        let field_w = 72.0;
        let slider_w = (ui.available_width() - field_w - theme::SP_S).max(40.0);
        let s = theme::slider(ui, v, soft, step, slider_w);
        let size = egui::vec2(field_w, theme::H_FIELD);
        let d = ui.allocate_ui(size, |ui| ui::number_edit(ui, v, false, step, decimals, unit)).inner;
        *v = v.clamp(*hard.start(), *hard.end());
        [s, d]
    })
    .inner
}

/// [`change`] for a number's slider and value.
fn change_number(
    pm: &mut PauseMap,
    ed: &mut Editor,
    id: &str,
    label: &str,
    rs: &[egui::Response; 2],
    f: impl Fn(&mut MapObject),
) {
    for r in rs {
        change(pm, ed, id, label, r, &f);
    }
}

/// A switch's row.
fn switch(ui: &mut egui::Ui, label: &str, on: &mut bool, tip: &str) -> egui::Response {
    ui::prop(ui, Prop::new(label, "").tip(tip), |ui| ui::switch(ui, on)).inner
}

/// A choice's row: `pick` draws the picker as wide as the row leaves.
fn choice(ui: &mut egui::Ui, label: &str, pick: impl FnOnce(&mut egui::Ui, f32) -> egui::Response) -> egui::Response {
    ui::prop(ui, Prop::new(label, ""), |ui| {
        let w = ui.available_width();
        pick(ui, w)
    })
    .inner
}

/// A dim line of help under the fields.
fn note(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(theme::SIZE - 1.0).color(theme::WEAK)).wrap());
}

/// A layer's glyph and kind.
fn kind(o: &MapObject) -> (&'static str, &'static str) {
    match o {
        MapObject::Line(_) => (icon::PATH, "Line"),
        MapObject::Label(_) => (icon::TEXT_T, "Label"),
        MapObject::Building(_) => (icon::HOUSE_LINE, "Building"),
        MapObject::Stamp(_) => (icon::IMAGE, "Picture stamp"),
        MapObject::Erase(_) => (icon::ERASER, "Eraser"),
        MapObject::Group(_) => (icon::FOLDER_SIMPLE, "Group"),
    }
}

pub fn ui(ui: &mut egui::Ui, pm: &mut PauseMap, ed: &mut Editor, settings: &mut Settings) {
    if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(ui.max_rect()) {
        pm.active = true;
    }
    let objects = pm.objects(ed).to_vec();
    let Some(o) = pm.primary().and_then(|id| objects.iter().find(|o| o.id() == id)).cloned() else {
        tool_ui(ui, pm, ed, settings);
        return;
    };
    let n = pm.selection.len();
    let (glyph, what) = kind(&o);
    let sub = if n > 1 {
        format!("{n} layers selected · the last one's fields")
    } else {
        let mut sub = what.to_owned();
        if o.common().hidden {
            sub.push_str(" · hidden");
        }
        if o.common().locked {
            sub.push_str(" · locked");
        }
        sub
    };
    ui::header(ui, glyph, &object_name(&o), &sub, false);
    ui.add_space(theme::SP_S);
    actions_ui(ui, pm, ed, &o, &objects);
    ui.add_space(theme::SP_S);
    match &o {
        MapObject::Line(l) => line_ui(ui, pm, ed, &o, l),
        MapObject::Label(l) => label_ui(ui, pm, ed, &o, l),
        MapObject::Building(b) => building_ui(ui, pm, ed, &o, b),
        MapObject::Stamp(s) => stamp_ui(ui, pm, ed, &o, s),
        MapObject::Erase(e) => erase_ui(ui, pm, ed, &o, e),
        MapObject::Group(_) => {
            ui::section(ui, "pause-group", "Group", "", true, false, |ui| {
                name_row(ui, pm, ed, &o);
                note(ui, "Double-click it on the map to work inside it.");
            });
        }
    }
}

/// The row of actions under the header: group or ungroup, hide, lock,
/// another picture, delete. Hide and lock act on the whole selection.
fn actions_ui(ui: &mut egui::Ui, pm: &mut PauseMap, ed: &mut Editor, o: &MapObject, objects: &[MapObject]) {
    let chosen = |f: fn(&Common) -> bool| {
        pm.selection.iter().all(|id| objects.iter().any(|o| o.id() == id && f(o.common())))
    };
    let (hidden, locked) = (chosen(|c| c.hidden), chosen(|c| c.locked));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(theme::SP_XS, theme::SP_XS);
        if pm.selection.len() > 1
            && ui::action(ui, icon::FOLDER_SIMPLE_PLUS, "Group", "Put them in a group (Ctrl+G)").clicked()
            && let Some((d, sel)) = commands::group(objects, &pm.selection)
        {
            pm.edit(ed, "Group", d);
            pm.select(sel);
        }
        if o.is_group()
            && ui::action(ui, icon::FOLDER_SIMPLE, "Ungroup", "Take the group apart (Ctrl+Shift+G)").clicked()
            && let Some((d, sel)) = commands::ungroup(objects, &pm.selection)
        {
            pm.edit(ed, "Ungroup", d);
            pm.select(sel);
        }
        let (glyph, label) = if hidden { (icon::EYE, "Show") } else { (icon::EYE_SLASH, "Hide") };
        if ui::action(ui, glyph, label, "Not drawn on the map, nor in the game (Ctrl+Shift+H)").clicked() {
            pm.edit(ed, label, commands::toggle_hidden(objects, &pm.selection));
        }
        let (glyph, label) = if locked { (icon::LOCK_SIMPLE_OPEN, "Unlock") } else { (icon::LOCK_SIMPLE, "Lock") };
        if ui::action(ui, glyph, label, "Locked layers can't be selected on the map (Ctrl+L)").clicked() {
            pm.edit(ed, label, commands::toggle_lock(objects, &pm.selection));
        }
        if let MapObject::Stamp(s) = o
            && ui::action(ui, icon::IMAGE, "Picture…", "Another picture for this stamp").clicked()
        {
            repicture(pm, ed, &s.common.id);
        }
        if ui::action(ui, icon::TRASH, "", "Delete (Del)").clicked() {
            super::pane::delete(pm, ed);
        }
    });
}

/// The layer's name: the one the layers list shows.
fn name_row(ui: &mut egui::Ui, pm: &mut PauseMap, ed: &mut Editor, o: &MapObject) {
    let id = o.id().to_owned();
    let mut name = o.common().name.clone().unwrap_or_default();
    // What it's called without a name of its own.
    let mut unnamed = o.clone();
    unnamed.common_mut().name = None;
    let hint = object_name(&unnamed);
    let r = ui::prop(ui, Prop::new("Name", "").tip("The name in the layers list"), |ui| ui::text(ui, &mut name, &hint))
        .inner;
    change(pm, ed, &id, "Rename", &r, |x| {
        let n = name.trim();
        x.common_mut().name = (!n.is_empty()).then(|| n.to_owned());
    });
}

pub(super) fn style_combo(
    ui: &mut egui::Ui,
    salt: &str,
    style: &mut LineStyle,
    width: f32,
    on_bar: bool,
) -> egui::Response {
    ui::pick(ui, salt, style_info(*style).label, width, on_bar, |ui| {
        let mut changed = false;
        for s in &LINE_STYLES {
            changed |= ui.selectable_value(style, s.style, s.label).changed();
        }
        changed
    })
}

/// The label presets: size, letter spacing, weight and capitals at once.
pub(super) fn preset_combo(ui: &mut egui::Ui, salt: &str, preset: &mut usize, width: f32, on_bar: bool) -> egui::Response {
    ui::pick(ui, salt, LABEL_PRESETS[*preset].label, width, on_bar, |ui| {
        let mut changed = false;
        for (i, p) in LABEL_PRESETS.iter().enumerate() {
            changed |= ui.selectable_value(preset, i, p.label).on_hover_text(p.note).changed();
        }
        changed
    })
}

fn line_ui(ui: &mut egui::Ui, pm: &mut PauseMap, ed: &mut Editor, o: &MapObject, l: &LineObject) {
    let id = l.common.id.clone();
    ui::section(ui, "pause-line", "Line", "", true, false, |ui| {
        name_row(ui, pm, ed, o);
        let mut style = l.style;
        let r = choice(ui, "Style", |ui, w| style_combo(ui, "line-style", &mut style, w, false));
        change(pm, ed, &id, "Line style", &r, |x| {
            if let MapObject::Line(x) = x {
                // A new style starts with its own width and spacing.
                let info = style_info(style);
                (x.style, x.width, x.spacing) = (style, info.width, info.spacing);
            }
        });
        let mut width = l.width;
        let r = number(ui, "Width", &mut width, 0.1..=6.0, 0.1..=40.0, 0.05, "");
        change_number(pm, ed, &id, "Line width", &r, |x| {
            if let MapObject::Line(x) = x {
                x.width = width;
            }
        });
        if matches!(l.style, LineStyle::Trail | LineStyle::Boundary | LineStyle::Railroad) {
            let mut spacing = l.spacing;
            let r = number(ui, "Spacing", &mut spacing, 1.0..=40.0, 0.5..=200.0, 0.5, "");
            change_number(pm, ed, &id, "Line spacing", &r, |x| {
                if let MapObject::Line(x) = x {
                    x.spacing = spacing;
                }
            });
        }
        let mut closed = l.closed;
        let r = switch(ui, "Closed", &mut closed, "The last anchor joins the first");
        change(pm, ed, &id, "Close line", &r, |x| {
            if let MapObject::Line(x) = x {
                x.closed = closed && x.nodes.len() > 2;
            }
        });
    });
    let badge = if pm.nodes.is_empty() {
        format!("{}", l.nodes.len())
    } else {
        format!("{} of {}", pm.nodes.len(), l.nodes.len())
    };
    ui::section(ui, "pause-anchors", "Anchors", &badge, true, false, |ui| {
        let nodes: Vec<usize> = if pm.nodes.is_empty() { (0..l.nodes.len()).collect() } else { pm.nodes.clone() };
        let which = if pm.nodes.is_empty() { "all the anchors" } else { "the chosen anchors" };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(theme::SP_XS, theme::SP_XS);
            if ui::small(ui, "Smooth").on_hover_text(format!("Curves through {which}")).clicked() {
                pm.edit(ed, "Make smooth", commands::convert_nodes(pm.objects(ed), &id, &nodes, true));
            }
            if ui::small(ui, "Corners").on_hover_text(format!("Straight through {which}")).clicked() {
                pm.edit(ed, "Make corners", commands::convert_nodes(pm.objects(ed), &id, &nodes, false));
            }
            if ui::small(ui, "Reverse").on_hover_text("The line runs the other way").clicked() {
                pm.edit(ed, "Reverse line", commands::reverse_line(pm.objects(ed), &id));
            }
        });
        note(
            ui,
            "Double-click the line for its anchors; Alt+click on it adds one, on an anchor makes it a corner or \
             smooth.",
        );
    });
}

/// The fonts' previews made so far.
#[derive(Default)]
pub struct Previews {
    textures: std::collections::HashMap<String, egui::TextureHandle>,
    named: std::collections::HashSet<String>,
}

impl Previews {
    /// Forgets a font's (it was added again or removed).
    pub fn forget(&mut self, name: &str) {
        self.textures.remove(name);
        self.named.remove(name);
    }
}

/// How tall a font's preview is, in points.
const PREVIEW: f32 = 26.0;

/// A font's name lettered in it (made once); `named` gets the fonts whose
/// preview isn't their name, to show it next to it.
fn preview(
    ui: &egui::Ui,
    previews: &mut std::collections::HashMap<String, egui::TextureHandle>,
    named: &mut std::collections::HashSet<String>,
    ed: &Editor,
    name: &str,
) -> Option<egui::TextureHandle> {
    if let Some(t) = previews.get(name) {
        return Some(t.clone());
    }
    let fonts = &ed.pause_assets.fonts;
    let font = fonts.get(name)?;
    let ppp = ui.ctx().pixels_per_point();
    let height = (PREVIEW * ppp).round() as usize;
    let mut lettered = font.preview(&fonts.all()[0], name, height, (360.0 * ppp) as usize);
    // A font of figures only (RDR Lino Numbers) has blank letters: its figures.
    if lettered.0.iter().all(|&a| a == 0) {
        lettered = font.preview(&fonts.all()[0], "0123456789", height, (360.0 * ppp) as usize);
        named.insert(name.to_owned());
    }
    let (alpha, w, h) = lettered;
    let rgba: Vec<u8> = alpha.iter().flat_map(|&a| [255, 255, 255, a]).collect();
    let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
    let t = ui.ctx().load_texture(format!("font preview {name}"), image, egui::TextureOptions::LINEAR);
    previews.insert(name.to_owned(), t.clone());
    Some(t)
}

/// The fonts to choose from, each shown in itself.
fn font_combo(
    ui: &mut egui::Ui,
    salt: &str,
    font: &mut String,
    ed: &Editor,
    previews: &mut Previews,
    width: f32,
) -> egui::Response {
    let Previews { textures, named } = previews;
    let fonts = ed.pause_assets.fonts.all();
    let shown = |ui: &egui::Ui, t: &egui::TextureHandle, tint: egui::Color32, scale: f32| {
        let ppp = ui.ctx().pixels_per_point();
        let [w, h] = t.size();
        egui::Image::new(t).fit_to_exact_size(egui::vec2(w as f32 / ppp * scale, h as f32 / ppp * scale)).tint(tint)
    };
    let current = font.clone();
    ui::pick(ui, salt, current, width, false, |ui| {
        let mut changed = false;
        for (origin, title) in [("bundled", "Bundled"), ("game", "The game's"), ("", "Added")] {
            let these: Vec<String> = fonts
                .iter()
                .filter(|f| if origin.is_empty() { f.origin != "bundled" && f.origin != "game" } else { f.origin == origin })
                .map(|f| f.name.clone())
                .collect();
            if these.is_empty() {
                continue;
            }
            ui::caption(ui, title);
            for name in these {
                let on = *font == name;
                let r = match preview(ui, textures, named, ed, &name) {
                    Some(t) if named.contains(&name) => ui.add(
                        egui::Button::selectable(
                            on,
                            (shown(ui, &t, theme::TEXT, 0.8), RichText::new(&name).small().color(theme::WEAK)),
                        )
                        .frame_when_inactive(false),
                    ),
                    Some(t) => {
                        ui.add(egui::Button::selectable(on, shown(ui, &t, theme::TEXT, 1.0)).frame_when_inactive(false))
                    }
                    None => ui.add(egui::Button::selectable(on, name.as_str())),
                }
                .on_hover_text(&name);
                if r.clicked() && !on {
                    *font = name;
                    changed = true;
                }
            }
        }
        changed
    })
}

/// The font's row, then how it looks under it.
fn font_row(ui: &mut egui::Ui, salt: &str, font: &mut String, ed: &Editor, previews: &mut Previews) -> egui::Response {
    let r = choice(ui, "Font", |ui, w| font_combo(ui, salt, font, ed, previews, w));
    let Previews { textures, named } = previews;
    if let Some(t) = preview(ui, textures, named, ed, font) {
        ui.horizontal(|ui| {
            ui.add_space(ui::LABEL_W + 8.0);
            let ppp = ui.ctx().pixels_per_point();
            let [w, h] = t.size();
            let size = egui::vec2(w as f32 / ppp * 0.8, h as f32 / ppp * 0.8);
            let room = ui.available_width();
            let size = if size.x > room { size * (room / size.x) } else { size };
            ui.add(egui::Image::new(&t).fit_to_exact_size(size).tint(theme::WEAK));
        });
    }
    r
}

fn label_ui(ui: &mut egui::Ui, pm: &mut PauseMap, ed: &mut Editor, o: &MapObject, l: &LabelObject) {
    let id = l.common.id.clone();
    if ed.pause_assets.fonts.get(&l.font).is_none() {
        let text = format!(
            "{} isn't among the fonts, so {} stands in. Add its file in Preferences › Pause map.",
            l.font,
            ed.pause_assets.fonts.all()[0].name
        );
        ui::banner(ui, ui::Tone::Warn, icon::WARNING, &text, None);
        ui.add_space(theme::SP_S);
    }
    ui::section(ui, "pause-label", "Label", "", true, false, |ui| {
        let mut text = l.text.clone();
        let edit = egui::TextEdit::multiline(&mut text)
            .desired_rows(1)
            .desired_width(f32::INFINITY)
            .hint_text("Its text")
            .background_color(theme::FIELD)
            .margin(egui::Margin::symmetric(8, 5));
        let r = ui.add(edit);
        if pm.focus_text.as_deref() == Some(id.as_str()) {
            r.request_focus();
            pm.focus_text = None;
        }
        change(pm, ed, &id, "Label text", &r, |x| {
            if let MapObject::Label(x) = x {
                x.text = text.clone();
            }
        });
        name_row(ui, pm, ed, o);
        ui::chip_group(ui, "Presets", |ui| {
            for p in &LABEL_PRESETS {
                let on = (l.size, l.tracking, l.weight, l.caps) == (p.size, p.tracking, p.weight, p.caps);
                let state = if on { ui::Chip::On } else { ui::Chip::Off };
                if ui::chip(ui, state, p.label, false).on_hover_text(p.note).clicked() && !on {
                    let mut d = pm.objects(ed).to_vec();
                    if let Some(MapObject::Label(x)) = d.iter_mut().find(|o| o.id() == id) {
                        (x.size, x.tracking, x.weight, x.caps) = (p.size, p.tracking, p.weight, p.caps);
                    }
                    pm.edit(ed, "Label preset", d);
                }
            }
        });
    });
    ui::section(ui, "pause-lettering", "Lettering", "", true, false, |ui| {
        let mut font = l.font.clone();
        let r = font_row(ui, "label-font", &mut font, ed, &mut pm.font_previews);
        change(pm, ed, &id, "Label font", &r, |x| {
            if let MapObject::Label(x) = x {
                x.font = font.clone();
            }
        });
        let fields: [Field<LabelObject>; 5] = [
            field!("Size", l.size, 6.0..=100.0, 4.0..=400.0, 0.5, "", |x| &mut x.size),
            field!("Letter spacing", l.tracking, 0.0..=2.0, 0.0..=3.0, 0.01, "", |x| &mut x.tracking),
            field!("Curve", l.curve, -1.0..=1.0, -2.0..=2.0, 0.01, "", |x| &mut x.curve),
            field!("Weight", l.weight, -1.0..=4.0, -1.0..=6.0, 0.05, "", |x| &mut x.weight),
            field!("Rotation", l.rotation, -180.0..=180.0, -180.0..=180.0, 0.5, "°", |x| &mut x.rotation),
        ];
        for f in fields {
            let mut value = f.value;
            let r = number(ui, f.name, &mut value, f.soft, f.hard, f.step, f.unit);
            change_number(pm, ed, &id, &format!("Label {}", f.name.to_lowercase()), &r, |x| {
                if let MapObject::Label(x) = x {
                    *(f.field)(x) = value;
                }
            });
        }
        let mut caps = l.caps;
        let r = switch(ui, "Capitals", &mut caps, "Lettered in capitals, whatever the text's case");
        change(pm, ed, &id, "Label capitals", &r, |x| {
            if let MapObject::Label(x) = x {
                x.caps = caps;
            }
        });
    });
}

/// A building shape's picker; `why_not` says why a shape can't be picked
/// (greyed out with that as its tip).
pub(super) fn shape_combo(
    ui: &mut egui::Ui,
    salt: &str,
    shape: &mut BuildingShape,
    width: f32,
    on_bar: bool,
    why_not: impl Fn(BuildingShape) -> Option<&'static str>,
) -> egui::Response {
    let shown = BUILDING_SHAPES.iter().find(|(s, _)| s == shape).unwrap().1;
    ui::pick(ui, salt, shown, width, on_bar, |ui| {
        let mut changed = false;
        for (s, name) in BUILDING_SHAPES {
            let why = why_not(s);
            let r = ui.add_enabled_ui(why.is_none(), |ui| ui.selectable_value(shape, s, name)).inner;
            let r = match why {
                Some(why) => r.on_disabled_hover_text(why),
                None if s == BuildingShape::Freehand => {
                    r.on_hover_text("Its own outline, drawn as the pen draws: corners and curves")
                }
                None => r,
            };
            changed |= r.changed();
        }
        changed
    })
}

fn building_ui(ui: &mut egui::Ui, pm: &mut PauseMap, ed: &mut Editor, o: &MapObject, b: &BuildingObject) {
    let id = b.common.id.clone();
    let freehand = b.is_freehand();
    ui::section(ui, "pause-building", "Building", "", true, false, |ui| {
        name_row(ui, pm, ed, o);
        let mut shape = b.shape;
        let r = choice(ui, "Shape", |ui, w| {
            shape_combo(ui, "building-shape", &mut shape, w, false, |s| match b.shape {
                _ if s == b.shape => None,
                BuildingShape::Courtyard if s == BuildingShape::Freehand => {
                    Some("A courtyard's hole can't be drawn freehand")
                }
                BuildingShape::Station if s == BuildingShape::Freehand => Some("A station is a ring, not a footprint"),
                _ => None,
            })
        });
        change(pm, ed, &id, "Building shape", &r, |x| {
            if let MapObject::Building(x) = x
                && let Some(new) = buildings::reshape(x, shape)
            {
                *x = new;
            }
        });
        let station = b.shape == BuildingShape::Station;
        let fields: Vec<Field<BuildingObject>> = if freehand {
            Vec::new()
        } else if station {
            vec![field!("Ring", b.w, 2.0..=60.0, 1.0..=400.0, 0.5, "", |x| &mut x.w)]
        } else {
            vec![
                field!("Width", b.w, 2.0..=120.0, 1.0..=400.0, 0.5, "", |x| &mut x.w),
                field!("Depth", b.h, 2.0..=120.0, 1.0..=400.0, 0.5, "", |x| &mut x.h),
            ]
        };
        for f in fields {
            let mut value = f.value;
            let r = number(ui, f.name, &mut value, f.soft, f.hard, f.step, f.unit);
            change_number(pm, ed, &id, "Resize", &r, |x| {
                if let MapObject::Building(x) = x {
                    *(f.field)(x) = value;
                    if station {
                        x.h = value;
                    }
                }
            });
        }
        if !freehand {
            let mut rot = b.rotation;
            let r = number(ui, "Rotation", &mut rot, -180.0..=180.0, -180.0..=180.0, 0.5, "°");
            change_number(pm, ed, &id, "Rotate", &r, |x| {
                if let MapObject::Building(x) = x {
                    x.rotation = rot;
                }
            });
        }
        let mut outline = b.outline;
        let r = number(ui, "Outline", &mut outline, 0.2..=3.0, 0.1..=10.0, 0.05, "");
        change_number(pm, ed, &id, "Building outline", &r, |x| {
            if let MapObject::Building(x) = x {
                x.outline = outline;
            }
        });
        if station {
            let mut dot = b.dot.unwrap_or(b.w.min(b.h) * 0.3);
            let r = number(ui, "Dot", &mut dot, 0.0..=20.0, 0.0..=100.0, 0.1, "");
            change_number(pm, ed, &id, "Station dot", &r, |x| {
                if let MapObject::Building(x) = x {
                    x.dot = Some(dot);
                }
            });
        }
        if freehand {
            note(
                ui,
                &format!(
                    "{} anchors. Direct select (A, or double-click it) moves them and their handles; Alt+click the \
                     outline adds one, Alt+click an anchor turns it smooth or a corner.",
                    b.nodes.len()
                ),
            );
        } else if !matches!(b.shape, BuildingShape::Courtyard | BuildingShape::Station) {
            note(ui, "Freehand (Shape) turns its outline into anchors you can move and curve.");
        }
    });
}

pub(super) fn target_combo(
    ui: &mut egui::Ui,
    salt: &str,
    target: &mut Layer,
    width: f32,
    on_bar: bool,
    with_relief: bool,
) -> egui::Response {
    let name = |l: Layer| match l {
        Layer::Text => "Labels",
        Layer::Lines => "Roads and lines",
        _ => "Fills",
    };
    let mut options = vec![Layer::Text, Layer::Lines];
    if with_relief {
        options.push(Layer::Relief);
    }
    ui::pick(ui, salt, name(*target), width, on_bar, |ui| {
        options.iter().any(|l| ui.selectable_value(target, *l, name(*l)).changed())
    })
}

/// Another picture for a stamp, from a file.
fn repicture(pm: &mut PauseMap, ed: &mut Editor, id: &str) {
    if let Some(path) =
        rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "webp", "bmp", "gif"]).pick_file()
        && let Ok(bytes) = std::fs::read(path)
        && let Ok((asset, aspect)) = ed.add_pause_picture(bytes)
    {
        let mut d = pm.objects(ed).to_vec();
        if let Some(MapObject::Stamp(x)) = d.iter_mut().find(|o| o.id() == id) {
            (x.asset, x.aspect) = (asset, aspect);
        }
        pm.edit(ed, "Stamp picture", d);
    }
}

fn stamp_ui(ui: &mut egui::Ui, pm: &mut PauseMap, ed: &mut Editor, o: &MapObject, s: &StampObject) {
    let id = s.common.id.clone();
    if ed.pause_assets.pictures.get(&s.asset).is_none() {
        let text = "Its picture isn't in the project: choose it again.";
        if ui::banner(ui, ui::Tone::Warn, icon::WARNING, text, Some("Choose a picture…")) {
            repicture(pm, ed, &id);
        }
        ui.add_space(theme::SP_S);
    }
    ui::section(ui, "pause-stamp", "Picture stamp", "", true, false, |ui| {
        name_row(ui, pm, ed, o);
        let mut target = s.target;
        let r = choice(ui, "Drawn as", |ui, w| target_combo(ui, "stamp-target", &mut target, w, false, false));
        change(pm, ed, &id, "Stamp layer", &r, |x| {
            if let MapObject::Stamp(x) = x {
                x.target = target;
            }
        });
        let fields: [Field<StampObject>; 3] = [
            field!("Width", s.width, 8.0..=800.0, 2.0..=4000.0, 1.0, "", |x| &mut x.width),
            field!("Rotation", s.rotation, -180.0..=180.0, -180.0..=180.0, 0.5, "°", |x| &mut x.rotation),
            field!("Ink below", s.threshold, 0.0..=1.0, 0.0..=1.0, 0.01, "", |x| &mut x.threshold),
        ];
        for f in fields {
            let mut value = f.value;
            let r = number(ui, f.name, &mut value, f.soft, f.hard, f.step, f.unit);
            change_number(pm, ed, &id, "Stamp", &r, |x| {
                if let MapObject::Stamp(x) = x {
                    *(f.field)(x) = value;
                }
            });
        }
        let mut invert = s.invert;
        let r = switch(ui, "Light is ink", &mut invert, "The picture's light pixels become ink, not its dark ones");
        change(pm, ed, &id, "Stamp", &r, |x| {
            if let MapObject::Stamp(x) = x {
                x.invert = invert;
            }
        });
    });
}

fn erase_ui(ui: &mut egui::Ui, pm: &mut PauseMap, ed: &mut Editor, o: &MapObject, e: &EraseObject) {
    let id = e.common.id.clone();
    ui::section(ui, "pause-erase", "Eraser", "", true, false, |ui| {
        name_row(ui, pm, ed, o);
        let mut target = e.target;
        let r = choice(ui, "Takes away", |ui, w| target_combo(ui, "erase-target", &mut target, w, false, true));
        change(pm, ed, &id, "Eraser layer", &r, |x| {
            if let MapObject::Erase(x) = x {
                x.target = target;
            }
        });
        let mut radius = e.radius;
        let r = number(ui, "Radius", &mut radius, 2.0..=80.0, 1.0..=120.0, 0.5, "");
        change_number(pm, ed, &id, "Eraser size", &r, |x| {
            if let MapObject::Erase(x) = x {
                x.radius = radius;
            }
        });
        note(ui, "An eraser takes away the game's own marks under it, never what's drawn.");
    });
}

/// Nothing selected: the tool's settings and the fonts.
fn tool_ui(ui: &mut egui::Ui, pm: &mut PauseMap, ed: &mut Editor, settings: &mut Settings) {
    let (_, glyph, name, _) = super::pane::RAIL.into_iter().find(|r| r.0 == pm.tool).unwrap_or(super::pane::RAIL[0]);
    let tip = match pm.tool {
        Tool::Select => "Click a layer on the map, or drag a box around some.",
        Tool::Direct => "Click a line or a freehand building to edit its anchors and handles.",
        Tool::Pen => "Click for corners, drag for curves; click the first anchor to close, Enter to end.",
        Tool::Text => "Click the map to place a label.",
        Tool::Building if pm.building_shape == BuildingShape::Freehand => {
            "Click for corners, drag for curves (Shift keeps 45° steps); click the first anchor or press Enter to \
             finish. Backspace takes the last anchor back."
        }
        Tool::Building => "Click the map for a block, or drag its size. Freehand draws its outline.",
        Tool::Erase => "Paint over the game's own marks to take them away.",
        Tool::Hand => "Drag the map.",
    };
    ui::header(ui, glyph, name, "Nothing selected: the tool's settings", false);
    ui.add_space(theme::SP_S);
    note(ui, tip);
    ui.add_space(theme::SP_M);
    if matches!(pm.tool, Tool::Pen | Tool::Erase | Tool::Building | Tool::Text) {
        ui::section(ui, "pause-tool", "What it makes", "", true, false, |ui| match pm.tool {
            Tool::Pen => {
                choice(ui, "Style", |ui, w| style_combo(ui, "pen-style", &mut pm.line_style, w, false));
            }
            Tool::Erase => {
                choice(ui, "Takes away", |ui, w| target_combo(ui, "tool-erase", &mut pm.erase_target, w, false, true));
                number(ui, "Radius", &mut pm.erase_radius, 2.0..=80.0, 2.0..=80.0, 0.5, "");
            }
            Tool::Building => {
                choice(ui, "Shape", |ui, w| shape_combo(ui, "tool-shape", &mut pm.building_shape, w, false, |_| None));
            }
            Tool::Text => {
                choice(ui, "Preset", |ui, w| preset_combo(ui, "tool-preset", &mut pm.label_preset, w, false));
                let mut font = pm.label_font.clone();
                font_row(ui, "tool-font", &mut font, ed, &mut pm.font_previews);
                pm.label_font = font;
            }
            _ => {}
        });
    }
    let n = ed.pause_assets.fonts.all().len();
    ui::section(ui, "pause-fonts", "Fonts", &n.to_string(), false, false, |ui| fonts_ui(ui, pm, ed, settings));
}

/// The fonts added for labels: each with Remove, and Add (also in
/// Preferences › Pause map).
pub(crate) fn fonts_ui(ui: &mut egui::Ui, pm: &mut PauseMap, ed: &mut Editor, settings: &mut Settings) {
    note(
        ui,
        "Labels can use Zilla Slab, the game's own fonts, and TrueType or OpenType files added here (named after \
         the file).",
    );
    let added: Vec<(String, String)> = ed
        .pause_assets
        .fonts
        .all()
        .iter()
        .filter(|f| f.origin != "bundled" && f.origin != "game")
        .map(|f| (f.name.clone(), f.origin.clone()))
        .collect();
    for (name, path) in &added {
        let size = egui::vec2(ui.available_width(), theme::H_FIELD);
        ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(ui, icon::TRASH, "Remove it from the fonts").clicked() {
                ed.pause_assets.fonts.remove(name);
                ed.pause_assets.lettering.clear();
                pm.font_previews.forget(name);
                let list: Vec<String> =
                    settings.get(FONTS).unwrap_or_default().lines().filter(|l| l != path).map(str::to_owned).collect();
                settings.set(FONTS, list.join("\n"));
            }
            ui.add(egui::Label::new(RichText::new(name).color(theme::TEXT)).truncate()).on_hover_text(path);
        });
    }
    if ui::secondary(ui, icon::PLUS, "Add font files…").clicked()
        && let Some(files) = rfd::FileDialog::new().add_filter("Fonts", &["ttf", "otf"]).pick_files()
    {
        let mut list: Vec<String> = settings.get(FONTS).unwrap_or_default().lines().map(str::to_owned).collect();
        for f in files {
            let path = f.display().to_string();
            match std::fs::read(&f)
                .map_err(|e| e.to_string())
                .and_then(|d| Font::from_file(&file_font_name(&f), &path, d))
            {
                Ok(font) => {
                    pm.font_previews.forget(&font.name);
                    ed.pause_assets.fonts.add(font);
                    if !list.contains(&path) {
                        list.push(path);
                    }
                }
                Err(e) => log::warn!("{path}: {e}"),
            }
        }
        ed.pause_assets.lettering.clear();
        settings.set(FONTS, list.join("\n"));
    }
}
