//! Where new objects go: a ymap of the project, or an interior placed in one
//! (each object then goes in the room it lands in). Placed, pasted and
//! painted objects go there.
//!
//! Three places choose it, and all show the editor's one choice
//! ([`Editor::target`], [`Editor::place_interior`]):
//! - the picker on the tool options bar over the map, while the Objects
//!   layer is edited: the main one ([`picker`]);
//! - Into, in the status bar ([`status_button`]);
//! - the pin beside a ymap in Project.
//!
//! The picker and Into open the same list ([`popover`]): searchable, and
//! scrolled when the project has many ymaps.

use eframe::egui::{self, Align2, FontId, Response, RichText, Sense, Stroke, StrokeKind, vec2};
use rf_editor::{Editor, EntityId};

use crate::theme::{self, icon};
use crate::ui;

/// The list's width.
const WIDTH: f32 = 340.0;
/// The widest the picker's field gets; longer names are cut short.
const FIELD_MAX: f32 = 280.0;
/// From how many choices the list has a search field.
const SEARCH_FROM: usize = 8;

/// Where new objects go, as shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A ymap: its file name, with `.ymap`.
    Map(String),
    /// An interior placed in a ymap: its archetype's name, and the ymap's
    /// file name with `.ymap`.
    Interior { interior: String, map: String },
    /// Nothing chosen yet (or the project has no ymap).
    Nowhere,
}

impl Target {
    pub fn of(editor: &Editor) -> Self {
        match editor.place_destination() {
            Some((name, false)) => Target::Map(format!("{name}.ymap")),
            Some((name, true)) => {
                let (map, interior) = split_interior(&name);
                Target::Interior { interior, map }
            }
            None => Target::Nowhere,
        }
    }

    fn glyph(&self) -> &'static str {
        match self {
            Target::Map(_) => icon::MAP_TRIFOLD,
            Target::Interior { .. } => icon::HOUSE,
            Target::Nowhere => icon::WARNING,
        }
    }

    /// What it does, for the tooltips.
    pub fn tip(&self) -> String {
        match self {
            Target::Map(map) => format!("New objects go into {map}: the ones placed, pasted and painted"),
            Target::Interior { interior, map } => format!(
                "New objects go into the interior {interior} (placed in {map}), each in the room it lands in; \
                 every placed copy of the interior gets them"
            ),
            Target::Nowhere => "No ymap chosen for new objects yet: click to choose one".to_owned(),
        }
    }
}

/// "town.ymap > interior_name" as ("town.ymap", "interior_name").
fn split_interior(name: &str) -> (String, String) {
    match name.split_once(" > ") {
        Some((map, interior)) => (format!("{map}.ymap"), interior.to_owned()),
        None => (String::new(), name.to_owned()),
    }
}

/// The picker's text: the icon, the name, and for an interior its ymap, dim.
/// `dim` for the status bar, whose text is all dim.
fn job(target: &Target, prefix: &str, size: f32, dim: bool) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let format = |colour| egui::TextFormat { font_id: FontId::proportional(size), color: colour, ..Default::default() };
    let (glyph_colour, colour) = match target {
        Target::Nowhere => (theme::WARN_TEXT, theme::WARN_TEXT),
        _ if dim => (theme::WEAK, theme::WEAK),
        _ => (theme::SOFT, theme::TEXT),
    };
    job.append(target.glyph(), 0.0, format(glyph_colour));
    if !prefix.is_empty() {
        job.append(prefix, 6.0, format(theme::WEAK));
    }
    let gap = 6.0;
    match target {
        Target::Map(map) => job.append(map, gap, format(colour)),
        Target::Interior { interior, map } => {
            job.append(interior, gap, format(colour));
            let faint = if dim { theme::WEAK.gamma_multiply(0.7) } else { theme::WEAK };
            job.append(&format!("in {map}"), 8.0, format(faint));
        }
        Target::Nowhere => job.append("Choose a ymap", gap, format(colour)),
    }
    job
}

/// How wide [`picker`] is now, its divider too: for the bar to leave it room.
pub fn picker_width(ui: &egui::Ui, editor: &Editor) -> f32 {
    DIVIDER + 2.0 * ui.spacing().item_spacing.x + caption_width(ui) + field_width(ui, &Target::of(editor))
}

/// [`ui::divider`]'s width.
const DIVIDER: f32 = 9.0;
/// The narrowest the field is cut to for it to stay on the bar's row.
const FIELD_MIN: f32 = 150.0;

/// "Into" and the gap after it.
fn caption_width(ui: &egui::Ui) -> f32 {
    let font = egui::TextStyle::Small.resolve(ui.style());
    ui.painter().layout_no_wrap("Into".into(), font, theme::WEAK).size().x + ui.spacing().item_spacing.x
}

fn field_width(ui: &egui::Ui, target: &Target) -> f32 {
    let natural = ui.painter().layout_job(job(target, "", theme::SIZE - 1.0, false)).size().x;
    natural.min(FIELD_MAX - CHROME) + CHROME
}

/// What the field has besides its text: the margins and the caret.
const CHROME: f32 = 8.0 + 8.0 + 16.0;

/// The main picker, on the tool options bar while the Objects layer is
/// edited, after the tool's options: a divider, "Into", then where new
/// objects go as a field with a caret; a click lists the ymaps and
/// interiors. On the row when it fits there, its name cut shorter if need
/// be; else at the start of the next.
pub fn picker(ui: &mut egui::Ui, editor: &mut Editor) {
    let target = Target::of(editor);
    let natural = field_width(ui, &target);
    let caption = caption_width(ui);
    let room = ui.available_size_before_wrap().x - DIVIDER - ui.spacing().item_spacing.x - caption;
    let width = if room >= FIELD_MIN {
        ui::divider(ui);
        natural.min(room)
    } else {
        ui.end_row();
        natural.min(ui.available_size_before_wrap().x - caption).max(FIELD_MIN)
    };
    ui::caption(ui, "Into").on_hover_text("Where new objects go: placed, pasted and painted");
    let (rect, resp) = ui.allocate_exact_size(vec2(width, theme::H_FIELD), Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if open || resp.hovered() { theme::HOVER } else { theme::FIELD };
        painter.rect_filled(rect, ui::radius(theme::R_CONTROL), fill);
        if matches!(target, Target::Nowhere) {
            let stroke = Stroke::new(1.0, theme::WARN_TEXT.gamma_multiply(0.6));
            painter.rect_stroke(rect, ui::radius(theme::R_CONTROL), stroke, StrokeKind::Inside);
        }
        let mut text = job(&target, "", theme::SIZE - 1.0, false);
        text.wrap = egui::text::TextWrapping::truncate_at_width(width - CHROME);
        let galley = painter.layout_job(text);
        let at = rect.left_center() + vec2(8.0, -galley.size().y / 2.0);
        painter.galley(at, galley, theme::TEXT);
        let caret = rect.right_center() - vec2(10.0, 0.0);
        let caret_font = FontId::proportional(theme::SIZE - 2.0);
        painter.text(caret, Align2::CENTER_CENTER, icon::CARET_DOWN, caret_font, theme::WEAK);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(target.tip());
    popover(&resp, editor, egui::RectAlign::BOTTOM_START);
}

/// Into, in the status bar: where new objects go, dim, cut short when long.
/// The caller opens [`popover`] over it.
pub fn status_button(ui: &mut egui::Ui, editor: &Editor, height: f32) -> Response {
    let target = Target::of(editor);
    let mut text = job(&target, "Into", theme::SIZE - 2.0, true);
    text.wrap = egui::text::TextWrapping::truncate_at_width(FIELD_MAX);
    let b = egui::Button::new(text)
        .fill(egui::Color32::TRANSPARENT)
        .corner_radius(ui::radius(theme::R_CONTROL))
        .min_size(vec2(0.0, height));
    let tip = format!("{}\nClick to choose; the picker over the map and the pin in Project choose too", target.tip());
    ui.add(b).on_hover_text(tip)
}

/// A choice of the list.
struct Choice {
    map: u32,
    interior: Option<EntityId>,
    name: String,
    /// For an interior, its ymap.
    note: String,
}

/// The ymaps and interiors new objects can go in. Forgets an interior
/// chosen that isn't there any more (deleted, or its ymap isn't edited).
fn choices(editor: &mut Editor) -> (Vec<Choice>, Vec<Choice>) {
    let maps: Vec<Choice> = editor
        .edited_maps()
        .iter()
        .map(|m| Choice { map: m.name, interior: None, name: format!("{}.ymap", m.file_name), note: String::new() })
        .collect();
    let interiors: Vec<Choice> = editor
        .placed_interiors()
        .into_iter()
        .map(|(id, name)| {
            let (map, interior) = split_interior(&name);
            Choice { map: id.node, interior: Some(id), name: interior, note: map }
        })
        .collect();
    if editor.place_interior.is_some_and(|i| !interiors.iter().any(|c| c.interior == Some(i))) {
        editor.place_interior = None;
    }
    (maps, interiors)
}

fn chosen(editor: &Editor, c: &Choice) -> bool {
    match c.interior {
        Some(i) => editor.place_interior == Some(i),
        None => editor.place_interior.is_none() && editor.target == Some(c.map),
    }
}

fn choose(editor: &mut Editor, c: &Choice) {
    editor.target = Some(c.map);
    editor.place_interior = c.interior;
}

/// Whether a choice matches the search: every word in its name or its ymap.
fn matches(c: &Choice, words: &[String]) -> bool {
    let name = c.name.to_lowercase();
    let note = c.note.to_lowercase();
    words.iter().all(|w| name.contains(w.as_str()) || note.contains(w.as_str()))
}

/// The list of ymaps and interiors under (or over) a button that opens it:
/// a search field when there are many, scrolled past a height, names cut
/// short at its width.
pub fn popover(button: &Response, editor: &mut Editor, align: egui::RectAlign) {
    let opened = button.clicked();
    egui::Popup::from_toggle_button_response(button)
        .frame(ui::popover())
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(align)
        .show(|ui| {
            ui.set_width(WIDTH);
            if list(ui, editor, opened) {
                ui.close();
            }
        });
}

/// The list's content; returns whether one was picked.
fn list(ui: &mut egui::Ui, editor: &mut Editor, opened: bool) -> bool {
    let (maps, interiors) = choices(editor);
    ui::caption(ui, "Where new objects go: placed, pasted and painted");
    if maps.is_empty() {
        ui.add_space(theme::SP_XS);
        let text = "No ymap in the project yet: New ymap, in Project, makes one";
        ui.add(egui::Label::new(RichText::new(text).color(theme::WARN_TEXT)).wrap());
        return false;
    }
    let search_id = egui::Id::new("place-into-search");
    let mut search: String = ui.data_mut(|d| d.get_temp(search_id)).unwrap_or_default();
    if opened {
        search.clear();
    }
    let searching = maps.len() + interiors.len() >= SEARCH_FROM;
    let mut enter = false;
    if searching {
        ui.add_space(theme::SP_XS);
        let field = ui::search(ui, &mut search, "Search ymaps and interiors");
        if opened {
            field.request_focus();
        }
        enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.data_mut(|d| d.insert_temp(search_id, search.clone()));
    }
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    let maps: Vec<&Choice> = maps.iter().filter(|c| matches(c, &words)).collect();
    let interiors: Vec<&Choice> = interiors.iter().filter(|c| matches(c, &words)).collect();
    // Enter takes the first that matches.
    if enter
        && !words.is_empty()
        && let Some(c) = interiors.iter().chain(&maps).next()
    {
        choose(editor, c);
        return true;
    }
    ui.add_space(theme::SP_XS);
    let room = ui.ctx().content_rect().height() * 0.6;
    let mut picked = None;
    egui::ScrollArea::vertical().max_height(room.clamp(160.0, 400.0)).auto_shrink([false, true]).show(ui, |ui| {
        if maps.is_empty() && interiors.is_empty() {
            ui::caption(ui, "Nothing matches the search");
            return;
        }
        // The interiors first: few, they'd be lost under many ymaps.
        if !interiors.is_empty() {
            ui::caption(ui, &format!("Interiors placed in them ({})", interiors.len())).on_hover_text(
                "Their objects go in their ytyp, each in the room it lands in: every placed copy of the interior \
                 gets them",
            );
            for c in &interiors {
                if row(ui, editor, c, icon::HOUSE, opened).clicked() {
                    picked = Some(*c);
                }
            }
            ui.add_space(theme::SP_XS);
        }
        if !maps.is_empty() {
            ui::caption(ui, &format!("Ymaps ({})", maps.len()));
            for c in &maps {
                if row(ui, editor, c, icon::MAP_TRIFOLD, opened).clicked() {
                    picked = Some(*c);
                }
            }
        }
    });
    ui::separator(ui);
    let pin = format!("{}  The pin beside a ymap in Project chooses it too", icon::PUSH_PIN);
    ui.add(egui::Label::new(RichText::new(pin).small().color(theme::WEAK)).truncate());
    match picked {
        Some(c) => {
            choose(editor, c);
            true
        }
        None => false,
    }
}

/// A choice's row; the chosen one is scrolled to when the list opens.
fn row(ui: &mut egui::Ui, editor: &Editor, c: &Choice, glyph: &str, opened: bool) -> Response {
    let on = chosen(editor, c);
    let r = ui::list_row(ui, on, glyph, &c.name, &c.note);
    if on && opened {
        r.scroll_to_me(Some(egui::Align::Center));
    }
    let tip = match c.interior {
        Some(_) => format!("{}, placed in {}", c.name, c.note),
        None => c.name.clone(),
    };
    r.on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interior_names() {
        assert_eq!(split_interior("town > int_saloon"), ("town.ymap".to_owned(), "int_saloon".to_owned()));
        assert_eq!(split_interior("int_saloon"), (String::new(), "int_saloon".to_owned()));
    }

    #[test]
    fn search_words() {
        let c = Choice { map: 1, interior: None, name: "Valentine_Props.ymap".into(), note: String::new() };
        let words = |s: &str| s.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();
        assert!(matches(&c, &words("")));
        assert!(matches(&c, &words("valentine PROPS")));
        assert!(!matches(&c, &words("valentine saloon")));
        let i = Choice { map: 1, interior: None, name: "int_saloon".into(), note: "valentine.ymap".into() };
        assert!(matches(&i, &words("saloon valentine")));
    }
}
