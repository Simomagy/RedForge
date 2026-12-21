//! RedForge's widget library. Every pane draws its controls with these, so
//! they share one look: the theme's colours, the three corner sizes
//! (controls [`R_CONTROL`], boxes [`R_BOX`], panels [`R_PANEL`]), the
//! heights ([`H_FIELD`], [`H_BUTTON`], [`H_BAR`]) and the spacing steps.

pub mod gallery;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Margin, Response, RichText, Sense, Shadow, Stroke,
    StrokeKind, Ui, pos2, vec2,
};

use crate::theme::{
    ACCENT, ACCENT_LIGHT, ACCENT_SOFT, ACCENT_TEXT, BORDER, CARD, CHIP_BG, CHIP_LINE, CHIP_TEXT, FIELD, H_BUTTON,
    H_FIELD, HOVER, INFO_BG, INFO_TEXT, LINE, MIXED_BG, MIXED_LINE, MIXED_TEXT, ON_ACCENT, PANEL, PRESSED, R_BOX,
    R_CONTROL, R_INNER, SIZE, SOFT, TEXT, WARN_BG, WARN_TEXT, WEAK, WIDGET, icon, strong,
};

pub fn radius(r: u8) -> CornerRadius {
    CornerRadius::same(r)
}

// ---------------------------------------------------------------- frames

/// A card on a panel: a group of things, the project's header.
pub fn card() -> egui::Frame {
    egui::Frame::new().fill(CARD).corner_radius(radius(R_BOX)).inner_margin(Margin::same(10))
}

/// A bar of controls: the tool options.
pub fn bar() -> egui::Frame {
    egui::Frame::new().fill(CARD).corner_radius(radius(R_BOX)).inner_margin(Margin::symmetric(8, 6))
}

/// Something floating over the map: the tool rail, Go to, the hint.
pub fn overlay() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL.gamma_multiply(0.94))
        .corner_radius(radius(R_BOX))
        .inner_margin(Margin::same(4))
        .shadow(Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(100) })
}

/// A popover's or a menu's box.
pub fn popover() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(radius(R_BOX))
        .inner_margin(Margin::same(6))
        .shadow(Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(140) })
}

// ---------------------------------------------------------------- text

/// A small, dim label over a group of controls.
pub fn caption(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).small().color(WEAK))
}

/// An icon, then a label: the icon dimmer (or in `glyph_colour`).
fn icon_job(glyph: &str, label: &str, glyph_colour: Color32, colour: Color32, font: FontId) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    if !glyph.is_empty() {
        let f =
            egui::TextFormat { font_id: FontId::proportional(font.size), color: glyph_colour, ..Default::default() };
        job.append(glyph, 0.0, f);
    }
    if !label.is_empty() {
        let f = egui::TextFormat { font_id: font, color: colour, ..Default::default() };
        job.append(label, if glyph.is_empty() { 0.0 } else { 6.0 }, f);
    }
    job
}

// ---------------------------------------------------------------- buttons

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// What a window or a bar is for: filled with the accent.
    Primary,
    /// The others, on a grey of their own.
    Secondary,
    /// No fill until the mouse is over it: in rows of many, on bars.
    Ghost,
}

/// A button: an icon (may be empty) and a label (may be empty), [`H_BUTTON`] tall.
pub fn button(ui: &mut Ui, kind: Kind, glyph: &str, label: &str) -> Response {
    let (fill, colour, glyph_colour, font) = match kind {
        Kind::Primary => (ACCENT, ON_ACCENT, ON_ACCENT, strong(SIZE)),
        Kind::Secondary => (WIDGET, TEXT, SOFT, FontId::proportional(SIZE)),
        Kind::Ghost => (Color32::TRANSPARENT, TEXT, SOFT, FontId::proportional(SIZE)),
    };
    let side = if label.is_empty() { H_BUTTON } else { 0.0 };
    let b = egui::Button::new(icon_job(glyph, label, glyph_colour, colour, font))
        .fill(fill)
        .corner_radius(radius(R_CONTROL))
        .min_size(vec2(side, H_BUTTON))
        .wrap_mode(egui::TextWrapMode::Extend);
    ui.add(b)
}

pub fn primary(ui: &mut Ui, glyph: &str, label: &str) -> Response {
    button(ui, Kind::Primary, glyph, label)
}

pub fn secondary(ui: &mut Ui, glyph: &str, label: &str) -> Response {
    button(ui, Kind::Secondary, glyph, label)
}

pub fn ghost(ui: &mut Ui, glyph: &str, label: &str) -> Response {
    button(ui, Kind::Ghost, glyph, label)
}

/// A [`secondary`] button with a count on the accent after its label
/// (Save all and the files not saved); no count when it's 0.
pub fn button_count(ui: &mut Ui, glyph: &str, label: &str, n: usize) -> Response {
    let job = icon_job(glyph, label, SOFT, TEXT, FontId::proportional(SIZE));
    let text = ui.painter().layout_job(job);
    let count = (n > 0).then(|| ui.painter().layout_no_wrap(n.to_string(), strong(SIZE - 3.0), ON_ACCENT));
    let badge_w = count.as_ref().map_or(0.0, |g| (g.size().x + 10.0).max(18.0) + 6.0);
    let size = vec2(text.size().x + badge_w + 20.0, H_BUTTON);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    let fill = match (enabled, resp.is_pointer_button_down_on(), resp.hovered()) {
        (true, true, _) => PRESSED,
        (true, _, true) => HOVER,
        _ => WIDGET,
    };
    let painter = ui.painter();
    painter.rect_filled(rect, radius(R_CONTROL), fill);
    let left = pos2(rect.left() + 10.0, rect.center().y - text.size().y / 2.0);
    let width = text.size().x;
    if enabled {
        painter.galley(left, text, TEXT);
    } else {
        painter.galley_with_override_text_color(left, text, WEAK);
    }
    if let Some(g) = count {
        let r = egui::Rect::from_min_size(
            pos2(left.x + width + 6.0, rect.center().y - 9.0),
            vec2((g.size().x + 10.0).max(18.0), 18.0),
        );
        painter.rect_filled(r, radius(R_CONTROL), if enabled { ACCENT } else { WIDGET.lerp_to_gamma(ACCENT, 0.4) });
        painter.galley(r.center() - g.size() / 2.0, g, ON_ACCENT);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What looks like a search field and opens the command search: the
/// magnifier, a word, and the keys at the right.
pub fn search_button(ui: &mut Ui, label: &str, keys: &str, width: f32) -> Response {
    let b = egui::Button::new(icon_job(icon::MAGNIFYING_GLASS, label, WEAK, WEAK, FontId::proportional(SIZE)))
        .shortcut_text(RichText::new(keys).size(SIZE - 3.0).color(WEAK))
        .fill(FIELD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(radius(R_CONTROL))
        .min_size(vec2(width, H_BUTTON));
    ui.add(b)
}

/// A square button with an icon only, and what it does when hovered.
pub fn icon_button(ui: &mut Ui, glyph: &str, tip: &str) -> Response {
    ghost(ui, glyph, "").on_hover_text(tip)
}

/// A tool's button on the rail: the accent while it's the tool in use.
pub fn tool_button(ui: &mut Ui, on: bool, glyph: &str, tip: &str) -> Response {
    let colour = if on { ON_ACCENT } else { TEXT };
    let b = egui::Button::new(RichText::new(glyph).size(SIZE + 3.0).color(colour))
        .fill(if on { ACCENT } else { Color32::TRANSPARENT })
        .corner_radius(radius(R_CONTROL))
        .min_size(vec2(34.0, 34.0));
    ui.add(b).on_hover_text(tip)
}

/// A small button inside a row or a section (Copy, Reset rotation…): [`H_FIELD`] tall.
pub fn small(ui: &mut Ui, label: &str) -> Response {
    let b = egui::Button::new(RichText::new(label).size(SIZE - 1.0).color(SOFT))
        .fill(CARD)
        .corner_radius(radius(R_CONTROL))
        .min_size(vec2(0.0, H_FIELD - 2.0));
    ui.add(b)
}

/// A tab: an icon and a label, the accent's line under it while it's the one.
pub fn tab(ui: &mut Ui, on: bool, glyph: &str, label: &str, tip: &str) -> Response {
    let colour = if on { Color32::WHITE } else { SOFT };
    let b = egui::Button::new(icon_job(glyph, label, colour, colour, FontId::proportional(SIZE)))
        .fill(if on { WIDGET } else { Color32::TRANSPARENT })
        .corner_radius(radius(R_CONTROL))
        .min_size(vec2(0.0, H_BUTTON + 2.0));
    let r = ui.add(b).on_hover_text(tip);
    if on {
        let line = egui::Rect::from_min_max(
            pos2(r.rect.min.x + 4.0, r.rect.max.y - 2.0),
            pos2(r.rect.max.x - 4.0, r.rect.max.y),
        );
        ui.painter().rect_filled(line, radius(1), ACCENT);
    }
    r
}

/// How wide [`tab`] draws an icon and a label, to fit a row of them.
pub fn tab_width(ui: &Ui, glyph: &str, label: &str) -> f32 {
    let job = icon_job(glyph, label, SOFT, SOFT, FontId::proportional(SIZE));
    ui.painter().layout_job(job).size().x + 2.0 * ui.spacing().button_padding.x
}

// ---------------------------------------------------------------- choices

/// One of a row of choices: the one picked on a lighter grey, inside a field.
/// Returns true when the value changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, &str)]) -> bool {
    match segmented_pick(ui, *value, options) {
        Some(v) if v != *value => {
            *value = v;
            true
        }
        _ => false,
    }
}

/// [`segmented`], saying which choice was clicked, the one picked too
/// (the workspace switch opens its workspace again).
pub fn segmented_pick<T: PartialEq + Copy>(ui: &mut Ui, value: T, options: &[(T, &str, &str)]) -> Option<T> {
    let mut clicked = None;
    egui::Frame::new().fill(FIELD).corner_radius(radius(R_CONTROL)).inner_margin(Margin::same(2)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        // In a row laid out from the right, the first option still on the left.
        let from_right = ui.layout().prefer_right_to_left();
        ui.horizontal(|ui| {
            let order: Vec<_> = if from_right { options.iter().rev().collect() } else { options.iter().collect() };
            for (v, glyph, label) in order {
                let on = value == *v;
                let colour = if on { Color32::WHITE } else { WEAK };
                let b = egui::Button::new(icon_job(glyph, label, colour, colour, FontId::proportional(SIZE - 1.0)))
                    .fill(if on { HOVER } else { Color32::TRANSPARENT })
                    .corner_radius(radius(R_INNER))
                    .min_size(vec2(if label.is_empty() { H_FIELD - 4.0 } else { 0.0 }, H_FIELD - 4.0));
                if ui.add(b).clicked() {
                    clicked = Some(*v);
                }
            }
        });
    });
    clicked
}

/// A switch: a track with a knob, on the accent when it's on.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(34.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let track = Color32::from_gray(0x47).lerp_to_gamma(ACCENT, t);
    let painter = ui.painter();
    painter.rect_filled(rect, radius(R_CONTROL), track);
    let knob = egui::Rect::from_center_size(pos2(rect.left() + 10.0 + t * 14.0, rect.center().y), vec2(14.0, 14.0));
    painter.rect_filled(knob, radius(R_INNER), Color32::WHITE);
    resp
}

/// A [`switch`] with its label after it (clicking the label switches too).
pub fn switch_label(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    ui.horizontal(|ui| {
        let s = switch(ui, on);
        let l = ui.add(egui::Label::new(label).sense(Sense::click()));
        if l.clicked() {
            *on = !*on;
        }
        let mut r = s.union(l.clone());
        if l.clicked() {
            r.mark_changed();
        }
        r
    })
    .inner
}

/// A choice that is on for all, some or none of what's selected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chip {
    Off,
    On,
    Mixed,
}

impl Chip {
    pub fn of(all: bool, any: bool) -> Self {
        if all {
            Chip::On
        } else if any {
            Chip::Mixed
        } else {
            Chip::Off
        }
    }
}

/// A toggle as a chip (flags, overlays): as tall and as round as the fields.
pub fn chip(ui: &mut Ui, state: Chip, label: &str, read_only: bool) -> Response {
    let (bg, line, fg) = match state {
        Chip::On => (ACCENT_SOFT, ACCENT, ACCENT_TEXT),
        Chip::Mixed => (MIXED_BG, MIXED_LINE, MIXED_TEXT),
        Chip::Off => (CHIP_BG, CHIP_LINE, if read_only { WEAK } else { CHIP_TEXT }),
    };
    let text = if state == Chip::Mixed { format!("{label} · some") } else { label.to_owned() };
    let font = FontId::proportional(SIZE - 1.0);
    let galley = ui.painter().layout_no_wrap(text, font, fg);
    let size = vec2(galley.size().x + 18.0, H_FIELD);
    let sense = if read_only { Sense::hover() } else { Sense::click() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let hovered = resp.hovered() && !read_only;
    let fill = if hovered { bg.lerp_to_gamma(HOVER, 0.35) } else { bg };
    ui.painter().rect(rect, radius(R_CONTROL), fill, Stroke::new(1.0, line), StrokeKind::Inside);
    ui.painter().galley(pos2(rect.left() + 9.0, rect.center().y - galley.size().y / 2.0), galley, fg);
    resp
}

/// A group of chips under a small caption, wrapping.
pub fn chip_group<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    if !title.is_empty() {
        caption(ui, title);
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
        add(ui)
    })
    .inner
}

// ---------------------------------------------------------------- tags

/// A small label on a tint: "edited", a file's kind.
pub fn tag(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(SIZE - 3.0), fg);
    let size = vec2(galley.size().x + 12.0, galley.size().y + 2.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, radius(R_CONTROL), bg);
    ui.painter().galley(pos2(rect.left() + 6.0, rect.top() + 1.0), galley, fg);
    resp
}

/// The "edited" tag: the file has changes not saved.
pub fn edited_tag(ui: &mut Ui) -> Response {
    tag(ui, "edited", ACCENT_LIGHT, ACCENT_SOFT)
}

/// A count on the accent: files not saved, messages not read.
pub fn count_badge(ui: &mut Ui, n: usize) -> Response {
    let galley = ui.painter().layout_no_wrap(n.to_string(), strong(SIZE - 3.0), ON_ACCENT);
    let size = vec2((galley.size().x + 10.0).max(18.0), 18.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, radius(R_CONTROL), ACCENT);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ON_ACCENT);
    resp
}

/// A key to press, outlined: "Ctrl K".
pub fn keycap(ui: &mut Ui, keys: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(keys.to_owned(), FontId::proportional(SIZE - 3.0), SOFT);
    let size = vec2(galley.size().x + 10.0, 18.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_stroke(rect, radius(R_CONTROL), Stroke::new(1.0, LINE), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, SOFT);
    resp
}

/// A status dot (green: connected, the accent: unsaved…).
pub fn dot(ui: &mut Ui, colour: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, colour);
    resp
}

// ---------------------------------------------------------------- fields

/// Text fields, drag values and combos inside: the field's grey, no outline.
fn field_visuals(ui: &mut Ui) {
    let w = &mut ui.visuals_mut().widgets;
    for v in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        v.bg_fill = Color32::TRANSPARENT;
        v.weak_bg_fill = Color32::TRANSPARENT;
        v.bg_stroke = Stroke::NONE;
    }
}

fn field_frame(hovered: bool) -> egui::Frame {
    egui::Frame::new()
        .fill(if hovered { FIELD.lerp_to_gamma(WIDGET, 0.5) } else { FIELD })
        .corner_radius(radius(R_CONTROL))
        .inner_margin(Margin::symmetric(8, 0))
}

/// A search field: the magnifier, then the text.
pub fn search(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    search_sized(ui, text, hint, ui.available_width())
}

pub fn search_sized(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    field_frame(false)
        .show(ui, |ui| {
            ui.set_width(width - 16.0);
            ui.set_height(H_FIELD);
            ui.horizontal_centered(|ui| {
                ui.label(RichText::new(icon::MAGNIFYING_GLASS).color(WEAK));
                field_visuals(ui);
                let clear_w = if text.is_empty() { 0.0 } else { 22.0 };
                let edit = egui::TextEdit::singleline(text)
                    .hint_text(hint)
                    .frame(egui::Frame::NONE)
                    .desired_width(ui.available_width() - clear_w);
                let r = ui.add(edit);
                if !text.is_empty()
                    && ui.add(egui::Button::new(RichText::new(icon::X).color(WEAK)).frame(false)).clicked()
                {
                    text.clear();
                    r.request_focus();
                }
                r
            })
            .inner
        })
        .inner
}

/// A one-line text field, [`H_FIELD`] tall.
pub fn text(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    let edit = egui::TextEdit::singleline(text)
        .hint_text(hint)
        .background_color(FIELD)
        .margin(Margin::symmetric(8, 4))
        .min_size(vec2(0.0, H_FIELD))
        .desired_width(ui.available_width());
    ui.add(edit)
}

/// A number dragged or typed, with its unit after it, in a field.
pub fn number<N: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut N,
    unit: &str,
    speed: f64,
    decimals: usize,
) -> Response {
    let width = ui.available_width();
    field_frame(false)
        .show(ui, |ui| {
            ui.set_width(width - 16.0);
            ui.set_height(H_FIELD);
            ui.horizontal_centered(|ui| {
                field_visuals(ui);
                let unit_w = if unit.is_empty() { 0.0 } else { 26.0 };
                let r = ui.add_sized(
                    vec2(ui.available_width() - unit_w, H_FIELD - 4.0),
                    egui::DragValue::new(value).speed(speed).max_decimals(decimals),
                );
                if !unit.is_empty() {
                    ui.label(RichText::new(unit).small().color(WEAK));
                }
                r
            })
            .inner
        })
        .inner
}

/// A row of numbers, one per axis, each with its letter in the axis'
/// colour: a position, a rotation. Returns the union of the fields.
pub fn axes(ui: &mut Ui, values: &mut [f32], letters: &[(&str, Color32)], speed: f64, decimals: usize) -> Response {
    let n = values.len().max(1) as f32;
    let gap = 4.0;
    let each = ((ui.available_width() - gap * (n - 1.0)) / n).max(40.0);
    let mut out: Option<Response> = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (v, (letter, colour)) in values.iter_mut().zip(letters) {
            let r = field_frame(false)
                .inner_margin(Margin::symmetric(6, 0))
                .show(ui, |ui| {
                    ui.set_width(each - 12.0);
                    ui.set_height(H_FIELD);
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        ui.label(RichText::new(*letter).font(strong(SIZE - 3.0)).color(*colour));
                        field_visuals(ui);
                        ui.add_sized(
                            vec2(ui.available_width(), H_FIELD - 4.0),
                            egui::DragValue::new(v).speed(speed).fixed_decimals(decimals),
                        )
                    })
                    .inner
                })
                .inner;
            out = Some(match out.take() {
                Some(o) => o.union(r),
                None => r,
            });
        }
    });
    out.unwrap_or_else(|| ui.label(""))
}

/// A number in a bar (the brush's size, the navmesh's settings): a dim label,
/// then a narrow field with its unit, dragged or typed.
pub fn bar_number(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    unit: &str,
    tip: &str,
) -> Response {
    bar_number_with(ui, label, value, range, unit, tip, None)
}

/// [`bar_number`] of whole numbers (a frame).
pub fn bar_count(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    tip: &str,
) -> Response {
    bar_number_with(ui, label, value, range, "", tip, Some(0))
}

fn bar_number_with(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    unit: &str,
    tip: &str,
    decimals: Option<usize>,
) -> Response {
    // Its width first, so that a bar that wraps puts it on the next row whole.
    let font = egui::TextStyle::Small.resolve(ui.style());
    let label_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), WEAK).size().x;
    let unit_w =
        if unit.is_empty() { 0.0 } else { ui.painter().layout_no_wrap(unit.to_owned(), font, WEAK).size().x + 4.0 };
    let field_w = 46.0;
    let width = label_w + 5.0 + 12.0 + field_w + unit_w;
    let layout = Layout::left_to_right(Align::Center);
    ui.allocate_ui_with_layout(vec2(width, H_FIELD), layout, |ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        caption(ui, label);
        field_frame(false)
            .inner_margin(Margin::symmetric(6, 0))
            .show(ui, |ui| {
                ui.set_height(H_FIELD);
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    field_visuals(ui);
                    // Slower over wide ranges (sizes from 0.25 m to 80 m).
                    let (lo, hi) = (*range.start(), *range.end());
                    let speed = if lo > 0.0 && hi / lo > 50.0 { (*value * 0.01).max(0.01) } else { (hi - lo) * 0.005 };
                    let drag = egui::DragValue::new(value).range(range.clone()).speed(speed);
                    let drag = match decimals {
                        Some(d) => drag.fixed_decimals(d),
                        None => drag.max_decimals(2),
                    };
                    let r = ui.add_sized(vec2(field_w, H_FIELD - 4.0), drag);
                    if !unit.is_empty() {
                        ui.label(RichText::new(unit).small().color(WEAK));
                    }
                    r
                })
                .inner
            })
            .inner
    })
    .inner
    .on_hover_text(tip)
}

/// A button on a bar (Drop to the ground, Put on the ground): a field's
/// height, on the widgets' grey (the bar is a card's).
pub fn bar_button(ui: &mut Ui, glyph: &str, label: &str) -> Response {
    let b = egui::Button::new(icon_job(glyph, label, SOFT, TEXT, FontId::proportional(SIZE - 1.0)))
        .fill(WIDGET)
        .corner_radius(radius(R_CONTROL))
        .min_size(vec2(if label.is_empty() { H_FIELD } else { 0.0 }, H_FIELD));
    ui.add(b)
}

/// A thin upright line between groups on a bar.
pub fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, H_FIELD - 6.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, LINE));
}

/// [`combo`] of a given width (on a bar, where the room isn't the combo's).
pub fn combo_sized<R>(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    shown: impl Into<egui::WidgetText>,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let mut out = None;
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = FIELD;
        w.inactive.bg_fill = FIELD;
        w.inactive.bg_stroke = Stroke::NONE;
        w.hovered.weak_bg_fill = HOVER;
        w.hovered.bg_stroke = Stroke::NONE;
        w.open.weak_bg_fill = HOVER;
        ui.spacing_mut().interact_size.y = H_FIELD;
        out = egui::ComboBox::from_id_salt(id).selected_text(shown).width(width).height(360.0).show_ui(ui, add).inner;
    });
    out
}

/// A choice as a field with a caret, whose response is changed when another
/// value was picked (`add` says whether it was), for edits kept as undo
/// steps. `on_bar` takes the bar's darker field, else the Inspector's.
pub fn pick(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    shown: impl Into<egui::WidgetText>,
    width: f32,
    on_bar: bool,
    add: impl FnOnce(&mut Ui) -> bool,
) -> Response {
    ui.scope(|ui| {
        let fill = if on_bar { FIELD } else { CARD };
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = fill;
        w.inactive.bg_fill = fill;
        w.hovered.weak_bg_fill = HOVER;
        w.open.weak_bg_fill = HOVER;
        if on_bar {
            w.inactive.bg_stroke = Stroke::NONE;
            w.hovered.bg_stroke = Stroke::NONE;
        }
        ui.spacing_mut().interact_size.y = H_FIELD;
        let r = egui::ComboBox::from_id_salt(id).selected_text(shown).width(width).height(400.0).show_ui(ui, add);
        let mut resp = r.response;
        if r.inner == Some(true) {
            resp.mark_changed();
        }
        resp
    })
    .inner
}

/// A [`pin`]'s state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin {
    /// New objects go elsewhere.
    Off,
    /// New objects go into this ymap.
    On,
    /// New objects go into an interior placed in this ymap.
    Inside,
}

/// Where new objects go (a ymap in Project): a pin, on the accent when it's
/// this ymap, a dimmer accent when it's an interior placed in it.
pub fn pin(ui: &mut Ui, state: Pin, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
    let colour = match (state, resp.hovered()) {
        (Pin::On, _) => ACCENT,
        (Pin::Inside, _) => ACCENT.gamma_multiply(0.55),
        (Pin::Off, true) => SOFT,
        (Pin::Off, false) => WEAK.gamma_multiply(0.6),
    };
    if resp.hovered() {
        ui.painter().rect_filled(rect, radius(R_CONTROL), HOVER);
    }
    let glyph = if state == Pin::Off { icon::PUSH_PIN_SIMPLE } else { icon::PUSH_PIN };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(SIZE + 1.0), colour);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

/// What happened to a row of [`axes_edit`]: which axis changed, whether by
/// a drag (rather than typed), and whether the edit ended (one undo step).
#[derive(Clone, Copy, Debug, Default)]
pub struct AxesEdit {
    pub changed: Option<usize>,
    pub dragged: bool,
    pub released: bool,
}

/// A number with `decimals` places, "0.00" rather than "-0.00".
fn fixed(x: f64, decimals: usize) -> String {
    let t = format!("{x:.decimals$}");
    match t.strip_prefix('-') {
        Some(rest) if rest.chars().all(|c| c == '0' || c == '.') => rest.to_owned(),
        _ => t,
    }
}

/// [`axes`] for the Inspector: typed values count when Enter or a click
/// elsewhere ends them, and an axis that differs across the selection
/// (`mixed`) shows "—". Side by side when the numbers fit, else one under
/// another (a map's coordinates in a narrow Inspector).
pub fn axes_edit(
    ui: &mut Ui,
    values: &mut [f32],
    mixed: &[bool],
    letters: &[(&str, Color32)],
    speed: f64,
    decimals: usize,
) -> AxesEdit {
    let n = values.len().max(1) as f32;
    let gap = 4.0;
    let room = ui.available_width();
    // The widest field the numbers need: its letter, the number, the margins.
    let font = egui::TextStyle::Button.resolve(ui.style());
    let pad = 2.0 * ui.spacing().button_padding.x + 12.0 + 3.0 + 4.0;
    let need = values
        .iter()
        .zip(letters)
        .enumerate()
        .map(|(i, (v, (letter, _)))| {
            let m = mixed.get(i).copied().unwrap_or(false);
            let text = if m { "—".to_owned() } else { fixed(f64::from(*v), decimals) };
            let painter = ui.painter();
            let letter = painter.layout_no_wrap((*letter).to_owned(), strong(SIZE - 3.0), TEXT).size().x;
            letter + painter.layout_no_wrap(text, font.clone(), TEXT).size().x + pad
        })
        .fold(0.0_f32, f32::max);
    // Kept while one of these numbers is dragged or typed, so the fields
    // don't move under it.
    let key = ui.id().with("axes-stacked");
    let stacked = match ui.data(|d| d.get_temp::<(bool, bool)>(key)) {
        Some((kept, true)) => kept,
        _ => need * n + gap * (n - 1.0) > room,
    };
    let mut busy = false;
    let each = if stacked { room } else { ((room - gap * (n - 1.0)) / n).max(40.0) };
    let mut out = AxesEdit::default();
    let layout = if stacked { Layout::top_down(Align::Min) } else { Layout::left_to_right(Align::Center) };
    ui.with_layout(layout, |ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        for (i, (v, (letter, colour))) in values.iter_mut().zip(letters).enumerate() {
            let m = mixed.get(i).copied().unwrap_or(false);
            field_frame(false).inner_margin(Margin::symmetric(6, 0)).show(ui, |ui| {
                ui.set_width(each - 12.0);
                ui.set_height(H_FIELD);
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    ui.label(RichText::new(*letter).font(strong(SIZE - 3.0)).color(*colour));
                    field_visuals(ui);
                    let drag = egui::DragValue::new(v)
                        .speed(speed)
                        .max_decimals(decimals.max(3))
                        .update_while_editing(false)
                        .custom_formatter(move |x, _| if m { "—".to_owned() } else { fixed(x, decimals) });
                    let r = ui.add_sized(vec2(ui.available_width(), H_FIELD - 4.0), drag);
                    if r.changed() {
                        out.changed = Some(i);
                        out.dragged = r.dragged();
                    }
                    out.released |= r.drag_stopped() || (r.changed() && !r.dragged());
                    busy |= r.dragged() || r.has_focus();
                });
            });
        }
    });
    ui.data_mut(|d| d.insert_temp(key, (stacked, busy)));
    out
}

/// A number field for the Inspector: typed values count when let go, "—"
/// when it differs across the selection. Returns the drag value's response.
pub fn number_edit(ui: &mut Ui, value: &mut f64, mixed: bool, speed: f64, decimals: usize, unit: &str) -> Response {
    let width = ui.available_width();
    field_frame(false)
        .show(ui, |ui| {
            ui.set_width(width - 16.0);
            ui.set_height(H_FIELD);
            ui.horizontal_centered(|ui| {
                field_visuals(ui);
                let unit_w = if unit.is_empty() { 0.0 } else { 26.0 };
                let drag = egui::DragValue::new(value)
                    .speed(speed)
                    .max_decimals(decimals)
                    .update_while_editing(false)
                    .custom_formatter(move |x, _| {
                        if mixed {
                            "—".to_owned()
                        } else if decimals == 0 {
                            format!("{x:.0}")
                        } else {
                            let t = fixed(x, decimals);
                            t.trim_end_matches('0').trim_end_matches('.').to_owned()
                        }
                    });
                let r = ui.add_sized(vec2(ui.available_width() - unit_w, H_FIELD - 4.0), drag);
                if !unit.is_empty() {
                    ui.label(RichText::new(unit).small().color(WEAK));
                }
                r
            })
            .inner
        })
        .inner
}

/// A value to choose from a list, as a field with a caret.
pub fn combo<R>(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    shown: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let width = ui.available_width();
    let mut out = None;
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = CARD;
        w.inactive.bg_fill = CARD;
        w.hovered.weak_bg_fill = HOVER;
        w.open.weak_bg_fill = HOVER;
        ui.spacing_mut().interact_size.y = H_FIELD;
        out = egui::ComboBox::from_id_salt(id).selected_text(shown).width(width).height(360.0).show_ui(ui, add).inner;
    });
    out
}

/// A read-only value: dim, and in mono when it's an id or a number to copy.
pub fn value(ui: &mut Ui, text: &str, mono: bool) -> Response {
    let rt = RichText::new(text).color(SOFT);
    let rt = if mono { rt.monospace() } else { rt };
    ui.add(egui::Label::new(rt).truncate().sense(Sense::click())).on_hover_text("Read-only")
}

/// A value that leads somewhere (the archetype to Assets, the LOD parent to
/// it): a button as wide as the field with an icon at its end.
pub fn link(ui: &mut Ui, text: &str, glyph: &str) -> Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, H_FIELD), Sense::click());
    let fill = if resp.hovered() { HOVER } else { CARD };
    let painter = ui.painter();
    painter.rect_filled(rect, radius(R_CONTROL), fill);
    let galley = painter.layout(text.to_owned(), FontId::proportional(SIZE - 1.0), TEXT, width - 32.0);
    painter.galley(pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    painter.text(
        pos2(rect.right() - 8.0, rect.center().y),
        Align2::RIGHT_CENTER,
        glyph,
        FontId::proportional(SIZE),
        WEAK,
    );
    resp
}

// ---------------------------------------------------------------- properties

/// How fields are named: readable with the game's name under it (the
/// default), readable only, or the game's only (Preferences > Editing).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FieldNames {
    #[default]
    Both,
    Readable,
    Raw,
}

impl FieldNames {
    pub const SETTING: &str = "UI.FieldNames";

    pub fn parse(s: &str) -> Self {
        match s {
            "readable" => FieldNames::Readable,
            "raw" => FieldNames::Raw,
            _ => FieldNames::Both,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            FieldNames::Both => "both",
            FieldNames::Readable => "readable",
            FieldNames::Raw => "raw",
        }
    }
}

fn field_names_id() -> Id {
    Id::new("ui-field-names")
}

pub fn field_names(ctx: &egui::Context) -> FieldNames {
    ctx.data(|d| d.get_temp(field_names_id())).unwrap_or_default()
}

pub fn set_field_names(ctx: &egui::Context, names: FieldNames) {
    ctx.data_mut(|d| d.insert_temp(field_names_id(), names));
}

/// A property's label: readable, the game's name (may be empty), and what it
/// does (the tooltip).
#[derive(Clone, Copy, Debug)]
pub struct Prop<'a> {
    pub label: &'a str,
    pub raw: &'a str,
    pub tip: &'a str,
    /// Changed from the game's value: a dot, and a reset button.
    pub modified: bool,
}

impl<'a> Prop<'a> {
    pub fn new(label: &'a str, raw: &'a str) -> Self {
        Prop { label, raw, tip: "", modified: false }
    }

    pub fn tip(mut self, tip: &'a str) -> Self {
        self.tip = tip;
        self
    }

    pub fn modified(mut self, modified: bool) -> Self {
        self.modified = modified;
        self
    }

    /// Whether the Inspector's filter shows it: it finds either name.
    pub fn matches(&self, filter: &str) -> bool {
        filter.is_empty() || {
            let f = filter.to_lowercase();
            self.label.to_lowercase().contains(&f) || self.raw.to_lowercase().contains(&f)
        }
    }
}

/// The labels' column.
pub const LABEL_W: f32 = 118.0;

pub struct PropResponse<R> {
    pub inner: R,
    /// The reset button was clicked: back to the game's value.
    pub reset: bool,
}

/// A property row: the label column (a dot when modified, the readable
/// name and the game's under it, as [`field_names`] says), then the value
/// `add` draws, then a reset button when it's modified.
pub fn prop<R>(ui: &mut Ui, p: Prop, add: impl FnOnce(&mut Ui) -> R) -> PropResponse<R> {
    let names = field_names(ui.ctx());
    let (main, sub) = match names {
        FieldNames::Raw if !p.raw.is_empty() => (p.raw, ""),
        FieldNames::Both => (p.label, p.raw),
        _ => (p.label, ""),
    };
    let tip = match (names, p.tip.is_empty()) {
        (FieldNames::Raw, true) => p.label.to_owned(),
        (FieldNames::Raw, false) => format!("{}: {}", p.label, p.tip),
        (_, true) if !p.raw.is_empty() && names == FieldNames::Readable => p.raw.to_owned(),
        (_, true) => String::new(),
        (_, false) if !p.raw.is_empty() => format!("{} ({})", p.tip, p.raw),
        (_, false) => p.tip.to_owned(),
    };
    let height = if sub.is_empty() { H_FIELD } else { H_FIELD + 6.0 };
    let mut reset = false;
    let inner = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (rect, resp) = ui.allocate_exact_size(vec2(LABEL_W, height), Sense::hover());
            let painter = ui.painter();
            if p.modified {
                painter.circle_filled(pos2(rect.left() + 3.0, rect.center().y), 3.0, ACCENT);
            }
            let x = rect.left() + 11.0;
            let colour = if p.modified { TEXT } else { SOFT };
            let w = LABEL_W - 11.0;
            let label = painter.layout_no_wrap(main.to_owned(), FontId::proportional(SIZE - 1.0), colour);
            let label = truncate(ui, label, main, FontId::proportional(SIZE - 1.0), colour, w);
            if sub.is_empty() {
                painter.galley(pos2(x, rect.center().y - label.size().y / 2.0), label, colour);
            } else {
                let raw = truncate(
                    ui,
                    painter.layout_no_wrap(sub.to_owned(), FontId::monospace(SIZE - 4.0), WEAK),
                    sub,
                    FontId::monospace(SIZE - 4.0),
                    WEAK,
                    w,
                );
                let top = rect.center().y - (label.size().y + raw.size().y) / 2.0;
                let lh = label.size().y;
                painter.galley(pos2(x, top), label, colour);
                painter.galley(pos2(x, top + lh), raw, WEAK);
            }
            if !tip.is_empty() {
                resp.on_hover_text(tip);
            }
            let reset_w = if p.modified { H_FIELD } else { 0.0 };
            let size = vec2((ui.available_width() - reset_w).max(40.0), H_FIELD);
            let inner = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), add).inner;
            if p.modified {
                let b = egui::Button::new(RichText::new(icon::ARROW_COUNTER_CLOCKWISE).color(ACCENT_LIGHT))
                    .fill(Color32::TRANSPARENT)
                    .corner_radius(radius(R_CONTROL))
                    .min_size(vec2(H_FIELD - 4.0, H_FIELD - 4.0));
                reset = ui.add(b).on_hover_text("Changed from the game's value: back to it").clicked();
            }
            inner
        })
        .inner;
    PropResponse { inner, reset }
}

/// A galley no wider than `width`, cut with an ellipsis.
fn truncate(
    ui: &Ui,
    galley: std::sync::Arc<egui::Galley>,
    text: &str,
    font: FontId,
    colour: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    if galley.size().x <= width {
        return galley;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

// ---------------------------------------------------------------- sections

fn section_id(ui: &Ui, salt: &str) -> Id {
    ui.id().with(("ui-section", salt))
}

/// A section of a panel: a line over it, its title with a caret (click to
/// open or close; remembered), a badge at the right. `force` opens it
/// whatever was chosen (while filtering). Returns what `add` returned when open.
pub fn section<R>(
    ui: &mut Ui,
    salt: &str,
    title: &str,
    badge: &str,
    open_at_first: bool,
    force: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let id = section_id(ui, salt);
    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, open_at_first));
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    let painter = ui.painter();
    painter.hline(rect.x_range(), rect.top(), Stroke::new(1.0, BORDER));
    let shown = open || force;
    let caret = if shown { icon::CARET_DOWN } else { icon::CARET_RIGHT };
    painter.text(
        pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        caret,
        FontId::proportional(SIZE - 2.0),
        WEAK,
    );
    let colour = if resp.hovered() { Color32::WHITE } else { TEXT };
    painter.text(pos2(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, title, strong(SIZE), colour);
    if !badge.is_empty() {
        painter.text(rect.right_center(), Align2::RIGHT_CENTER, badge, FontId::monospace(SIZE - 3.0), WEAK);
    }
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_persisted(id, open));
    }
    if !(open || force) {
        return None;
    }
    let r = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = SP_S;
        add(ui)
    });
    ui.add_space(SP_L - SP_S);
    Some(r.inner)
}

use crate::theme::{SP_L, SP_S};

// ---------------------------------------------------------------- messages

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    /// Something to know: blue.
    Info,
    /// Something to look at: amber.
    Warn,
    /// A fact about what's shown (read-only…): grey.
    Neutral,
}

/// A banner over a panel's content: an icon and a text, and an action button
/// when `action` is given. Returns true when the action was clicked.
pub fn banner(ui: &mut Ui, tone: Tone, glyph: &str, text: &str, action: Option<&str>) -> bool {
    let (bg, fg) = match tone {
        Tone::Info => (INFO_BG, INFO_TEXT),
        Tone::Warn => (WARN_BG, WARN_TEXT),
        Tone::Neutral => (CARD, SOFT),
    };
    let mut clicked = false;
    egui::Frame::new().fill(bg).corner_radius(radius(R_BOX)).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(glyph).color(fg));
            ui.vertical(|ui| {
                ui.add(egui::Label::new(RichText::new(text).size(SIZE - 1.0).color(fg)).wrap());
                if let Some(a) = action {
                    clicked = small(ui, a).clicked();
                }
            });
        });
    });
    clicked
}

/// A message that stays until closed: an icon, the text, and an ✕ at the
/// right. Returns true when the ✕ was clicked.
pub fn notice(ui: &mut Ui, tone: Tone, glyph: &str, text: &str) -> bool {
    let (bg, fg) = match tone {
        Tone::Info => (INFO_BG, INFO_TEXT),
        Tone::Warn => (WARN_BG, WARN_TEXT),
        Tone::Neutral => (CARD, SOFT),
    };
    let mut closed = false;
    egui::Frame::new().fill(bg).corner_radius(radius(R_BOX)).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(glyph).color(fg));
            // The text wraps in what's left of the row, the ✕ at its end.
            let x_w = 18.0;
            let w = (ui.available_width() - x_w - ui.spacing().item_spacing.x).max(40.0);
            ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                ui.add(egui::Label::new(RichText::new(text).size(SIZE - 1.0).color(fg)).wrap());
            });
            let x = egui::Button::new(RichText::new(icon::X).size(SIZE - 1.0).color(fg))
                .frame(false)
                .min_size(vec2(x_w, x_w));
            closed = ui.add(x).on_hover_text("Close").clicked();
        });
    });
    closed
}

/// What a panel shows when there's nothing to show: an icon in a tile, a
/// title, and what to do.
pub fn empty(ui: &mut Ui, glyph: &str, title: &str, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(36.0);
        let (rect, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
        ui.painter().rect_filled(rect, radius(crate::theme::R_PANEL), CARD);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(24.0), WEAK);
        ui.add_space(8.0);
        ui.label(RichText::new(title).font(strong(SIZE)).color(TEXT));
        ui.add_space(2.0);
        ui.set_max_width(260.0_f32.min(ui.available_width()));
        ui.add(egui::Label::new(RichText::new(text).size(SIZE - 1.0).color(WEAK)).wrap());
    });
}

/// The Inspector's header: an icon in a tile, the name, where it is, and
/// the "edited" tag.
pub fn header(ui: &mut Ui, glyph: &str, title: &str, sub: &str, edited: bool) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
        ui.painter().rect_filled(rect, radius(R_BOX), CARD);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(20.0), ACCENT);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(egui::Label::new(RichText::new(title).font(strong(SIZE + 1.0)).color(TEXT)).truncate());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add(egui::Label::new(RichText::new(sub).size(SIZE - 2.0).color(WEAK)).truncate());
                if edited {
                    edited_tag(ui);
                }
            });
        });
    });
}

/// An action of the Inspector's row (Look at it, Place more…).
pub fn action(ui: &mut Ui, glyph: &str, label: &str, tip: &str) -> Response {
    let b = egui::Button::new(icon_job(glyph, label, SOFT, TEXT, FontId::proportional(SIZE - 1.0)))
        .fill(CARD)
        .corner_radius(radius(R_CONTROL))
        .min_size(vec2(if label.is_empty() { H_BUTTON } else { 0.0 }, H_BUTTON))
        .wrap_mode(egui::TextWrapMode::Extend);
    let r = ui.add(b);
    if tip.is_empty() { r } else { r.on_hover_text(tip) }
}

/// The primary action of the Inspector's row (Apply).
pub fn action_primary(ui: &mut Ui, glyph: &str, label: &str, tip: &str) -> Response {
    let r = primary(ui, glyph, label);
    if tip.is_empty() { r } else { r.on_hover_text(tip) }
}

// ---------------------------------------------------------------- hours

/// When a light is on, as a sentence: "Always", "18:00 to 06:00", "9 hours".
pub fn hours_text(mask: u32) -> String {
    let on = |h: i32| (mask >> h.rem_euclid(24)) & 1 == 1;
    let n = (0..24).filter(|h| on(*h)).count();
    match n {
        24 => return "Always".into(),
        0 => return "Never".into(),
        _ => {}
    }
    let starts: Vec<i32> = (0..24).filter(|h| on(*h) && !on(h - 1)).collect();
    if let [a] = starts[..] {
        let b = (a + n as i32) % 24;
        return format!("{a:02}:00 to {b:02}:00");
    }
    format!("{n} hours")
}

/// The 24 hours as two rows of toggles: on the accent when it's on then.
/// Returns true when one was clicked.
pub fn hours(ui: &mut Ui, mask: &mut u32) -> bool {
    let mut changed = false;
    let gap = 2.0;
    let each = ((ui.available_width() - gap * 11.0) / 12.0).max(16.0);
    for row in 0..2 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for h in row * 12..row * 12 + 12 {
                let on = (*mask >> h) & 1 == 1;
                let (rect, resp) = ui.allocate_exact_size(vec2(each, 24.0), Sense::click());
                let fill = match (on, resp.hovered()) {
                    (true, _) => ACCENT,
                    (false, true) => HOVER,
                    (false, false) => CARD,
                };
                ui.painter().rect_filled(rect, radius(R_CONTROL), fill);
                let colour = if on { ON_ACCENT } else { WEAK };
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    format!("{h:02}"),
                    FontId::proportional(SIZE - 3.0),
                    colour,
                );
                if resp.on_hover_text(format!("From {h}:00 to {h}:59")).clicked() {
                    *mask ^= 1 << h;
                    changed = true;
                }
            }
        });
    }
    changed
}

// ---------------------------------------------------------------- lists

/// A row of a list: its icon and name, a dim note after; selected, a
/// lighter grey with the accent's bar.
pub fn list_row(ui: &mut Ui, selected: bool, glyph: &str, name: &str, note: &str) -> Response {
    crate::theme::row(ui, selected, glyph, name, note)
}

/// A thin line between groups in a box.
pub fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(rect.x_range().shrink(4.0), rect.center().y, Stroke::new(1.0, LINE));
}

/// A menu item: the label, and its shortcut dim at the right.
pub fn menu_item(ui: &mut Ui, enabled: bool, label: &str, keys: &str) -> Response {
    let b = egui::Button::new(label).shortcut_text(RichText::new(keys).color(WEAK)).min_size(vec2(240.0, 0.0));
    ui.add_enabled(enabled, b)
}

/// A menu item that switches something: a check before it while it's on.
pub fn menu_toggle(ui: &mut Ui, enabled: bool, on: bool, label: &str, keys: &str) -> Response {
    let check = if on { TEXT } else { Color32::TRANSPARENT };
    let job = icon_job(icon::CHECK, label, check, TEXT, FontId::proportional(SIZE));
    let b = egui::Button::new(job).shortcut_text(RichText::new(keys).color(WEAK)).min_size(vec2(240.0, 0.0));
    ui.add_enabled(enabled, b)
}

/// A row of the command search: the command's icon and label, its menu dim
/// and its keys at the right; the one picked with the arrows on a lighter grey.
pub fn palette_row(
    ui: &mut Ui,
    picked: bool,
    enabled: bool,
    glyph: &str,
    label: &str,
    note: &str,
    keys: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), H_BUTTON + 2.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if picked || resp.hovered() {
        ui.painter().rect_filled(
            rect,
            radius(R_CONTROL),
            if picked { WIDGET } else { CARD.lerp_to_gamma(WIDGET, 0.5) },
        );
    }
    let colour = if enabled { TEXT } else { WEAK };
    let painter = ui.painter();
    let mid = rect.center().y;
    painter.text(pos2(rect.left() + 10.0, mid), Align2::LEFT_CENTER, glyph, FontId::proportional(SIZE), SOFT);
    painter.text(pos2(rect.left() + 34.0, mid), Align2::LEFT_CENTER, label, FontId::proportional(SIZE), colour);
    let mut right = rect.right() - 10.0;
    if !keys.is_empty() {
        let galley = painter.layout_no_wrap(keys.to_owned(), FontId::proportional(SIZE - 3.0), SOFT);
        let cap = egui::Rect::from_min_size(
            pos2(right - galley.size().x - 10.0, mid - 9.0),
            vec2(galley.size().x + 10.0, 18.0),
        );
        painter.rect_stroke(cap, radius(R_CONTROL), Stroke::new(1.0, LINE), StrokeKind::Inside);
        painter.galley(cap.center() - galley.size() / 2.0, galley, SOFT);
        right = cap.left() - 8.0;
    }
    painter.text(pos2(right, mid), Align2::RIGHT_CENTER, note, FontId::proportional(SIZE - 2.0), WEAK);
    resp
}

/// A button of the activity bar: an icon, white with the accent's bar at
/// its left while its panel is open.
pub fn activity(ui: &mut Ui, on: bool, glyph: &str, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    let resp = resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();
    if resp.hovered() || on {
        painter.rect_filled(rect, radius(R_CONTROL), if on { WIDGET } else { CARD });
    }
    if on {
        let bar = egui::Rect::from_center_size(pos2(rect.left() - 5.0, rect.center().y), vec2(3.0, 18.0));
        painter.rect_filled(bar, radius(2), ACCENT);
    }
    let colour = if on || resp.hovered() { TEXT } else { WEAK };
    painter.text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(SIZE + 5.0), colour);
    resp
}

/// A panel's header row: its title, and its buttons at the right.
pub fn panel_header<R>(ui: &mut Ui, title: &str, buttons: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.set_height(H_BUTTON);
        ui.label(RichText::new(title).font(crate::theme::heading(SIZE + 2.0)).color(TEXT));
        ui.with_layout(Layout::right_to_left(Align::Center), buttons).inner
    })
    .inner
}
