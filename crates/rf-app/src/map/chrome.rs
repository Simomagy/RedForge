//! The world map's chrome, around and over the viewport:
//! - over it, the layer tabs (keys 1 to 0) and the tool options bar;
//! - floating at its top left, the tool rail: the layer's tools;
//! - at its bottom left, Go to, the hour and the weather, and View; at its
//!   bottom right, the tool's hint; at its top right, the statistics.
//!
//! A layer is one of the C#'s selection modes ([`Mode`]): what the map shows
//! and selects. A layer has tools, and a tool has options.

use eframe::egui::{self, Align2, Key, Margin, RichText, Vec2};
use glam::Vec3;
use rf_editor::Editor;

use super::helpers::Mode;
use super::navdraw::Kind;
use super::tools::{ANGLE_SNAPS, MOVE_SNAPS, Tool, Tools};
use super::{MapView, parse_point};
use crate::theme::{self, icon};
use crate::ui;

/// A layer: its tab (or its row in More) and its key.
pub struct Layer {
    pub mode: Mode,
    pub name: &'static str,
    pub glyph: &'static str,
    pub key: Key,
}

pub const LAYERS: [Layer; 10] = [
    Layer { mode: Mode::Entity, name: "Objects", glyph: icon::CUBE, key: Key::Num1 },
    Layer { mode: Mode::Light, name: "Lights", glyph: icon::LIGHTBULB, key: Key::Num2 },
    Layer { mode: Mode::Navmesh, name: "Navmesh", glyph: icon::PERSON_SIMPLE_WALK, key: Key::Num3 },
    Layer { mode: Mode::Physics, name: "Collisions", glyph: icon::CUBE_TRANSPARENT, key: Key::Num4 },
    Layer { mode: Mode::InteriorInstance, name: "Interiors", glyph: icon::DOOR, key: Key::Num5 },
    Layer { mode: Mode::AmbientMaskVolume, name: "Ambient volumes", glyph: icon::SUN_HORIZON, key: Key::Num6 },
    Layer { mode: Mode::Occlusion, name: "Occluders", glyph: icon::EYE_SLASH, key: Key::Num7 },
    Layer { mode: Mode::TimeCycleModifier, name: "Time cycle boxes", glyph: icon::CLOUD_SUN, key: Key::Num8 },
    Layer { mode: Mode::Scenario, name: "Scenario", glyph: icon::MAP_PIN, key: Key::Num9 },
    Layer { mode: Mode::Skeleton, name: "Skeletons", glyph: icon::BONE, key: Key::Num0 },
];

fn layer(mode: Mode) -> &'static Layer {
    LAYERS.iter().find(|l| l.mode == mode).unwrap_or(&LAYERS[0])
}

pub fn layer_name(mode: Mode) -> &'static str {
    layer(mode).name
}

pub fn layer_glyph(mode: Mode) -> &'static str {
    layer(mode).glyph
}

/// The layer whose key (1 to 0, no modifier) was pressed.
pub fn layer_key(ui: &egui::Ui) -> Option<Mode> {
    ui.input(|i| {
        if i.modifiers.any() {
            return None;
        }
        LAYERS.iter().find(|l| i.key_pressed(l.key)).map(|l| l.mode)
    })
}

/// One of the rail's buttons: a tool, or a way to draw on the navmesh.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rail {
    Tool(Tool),
    Draw(Kind),
}

const OBJECTS: &[Rail] = &[
    Rail::Tool(Tool::Select),
    Rail::Tool(Tool::Move),
    Rail::Tool(Tool::Rotate),
    Rail::Tool(Tool::Scale),
    Rail::Tool(Tool::Place),
    Rail::Tool(Tool::Brush),
];
const NAVMESH: &[Rail] = &[
    Rail::Tool(Tool::Select),
    Rail::Tool(Tool::Move),
    Rail::Draw(Kind::CutOut),
    Rail::Draw(Kind::Split),
    Rail::Draw(Kind::Add),
    Rail::Tool(Tool::Make),
];
const SHAPES: &[Rail] =
    &[Rail::Tool(Tool::Select), Rail::Tool(Tool::Move), Rail::Tool(Tool::Rotate), Rail::Tool(Tool::Scale)];
const SELECT: &[Rail] = &[Rail::Tool(Tool::Select)];

/// The layer's tools, top to bottom.
fn rail(mode: Mode) -> &'static [Rail] {
    match mode {
        Mode::Entity => OBJECTS,
        Mode::Navmesh => NAVMESH,
        Mode::AmbientMaskVolume | Mode::Occlusion => SHAPES,
        _ => SELECT,
    }
}

/// Whether the layer has the tool.
pub fn offers(mode: Mode, tool: Tool) -> bool {
    rail(mode).iter().any(|r| match r {
        Rail::Tool(t) => *t == tool,
        Rail::Draw(_) => tool == Tool::Draw,
    })
}

/// A rail button's icon and tooltip.
fn look(r: Rail) -> (&'static str, String) {
    match r {
        Rail::Tool(t) => {
            let (glyph, tip) = match t {
                Tool::Select => (icon::CURSOR, "Select (V): click, or right click; Ctrl adds or takes away"),
                Tool::Move => (icon::ARROWS_OUT_CARDINAL, "Move (Q)"),
                Tool::Rotate => (icon::ARROW_CLOCKWISE, "Rotate (E)"),
                Tool::Scale => (icon::ARROWS_OUT, "Scale (T)"),
                Tool::Place => (icon::STAMP, "Place (P) the object chosen in Assets"),
                Tool::Brush => (icon::PAINT_BRUSH, "Brush (B): paint grass, or trees and plants, or erase them"),
                Tool::Make => (
                    icon::MAGIC_WAND,
                    "Make from collisions: the navmesh of the box around the selected polygons, made again from \
                     the collisions there",
                ),
                Tool::Draw => (icon::POLYGON, "Draw"),
            };
            (glyph, tip.to_owned())
        }
        Rail::Draw(k) => (k.icon(), format!("{}: {}", draw_name(k), k.tip())),
    }
}

fn draw_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Add => "Add polygon",
        k => k.name(),
    }
}

/// The tool's name, for the status bar: a way to draw is its own.
pub fn tool_label(tools: &Tools) -> &'static str {
    match tools.tool {
        Tool::Select => "Select",
        Tool::Move => "Move",
        Tool::Rotate => "Rotate",
        Tool::Scale => "Scale",
        Tool::Place => "Place",
        Tool::Brush => "Brush",
        Tool::Draw => draw_name(tools.draw.kind),
        Tool::Make => "Make from collisions",
    }
}

/// What the tool does with the mouse and the keys, in a line.
fn hint(tools: &Tools) -> &'static str {
    match (tools.mode, tools.tool) {
        (_, Tool::Place) => "Click places it · Q / E turn · right click or Esc stops",
        (_, Tool::Brush) => "Drag on the ground · Shift does the other · [ and ] size",
        (_, Tool::Draw) => tools.draw.kind.hint(tools.draw.points.len()),
        (_, Tool::Make) => "Select the polygons around the place, then Make",
        (_, Tool::Move | Tool::Rotate | Tool::Scale) => "Drag the gizmo · Shift copies · Alt is slower · . axes",
        (Mode::Navmesh, _) => "Click selects · Ctrl adds · Shift+drag paints · Ctrl+drag a box · N vertices",
        _ => "Click selects · Ctrl+click adds or takes away · Alt+F looks at it",
    }
}

/// "off", "0.5 m".
fn snap_text(v: f32, unit: &str) -> String {
    if v == 0.0 { "off".to_owned() } else { format!("{v} {unit}") }
}

/// The move snap, on a bar.
pub fn snap_move(ui: &mut egui::Ui, tools: &mut Tools) {
    let shown = theme::icon_text(icon::MAGNET, &snap_text(tools.snap_move, "m"));
    ui::combo_sized(ui, "snap-move", shown, 74.0, |ui| {
        for v in MOVE_SNAPS {
            ui.selectable_value(&mut tools.snap_move, v, snap_text(v, "m"));
        }
    });
}

/// The turn snap, on a bar.
pub fn snap_angle(ui: &mut egui::Ui, tools: &mut Tools) {
    let shown = theme::icon_text(icon::ANGLE, &snap_text(tools.snap_angle, "°"));
    ui::combo_sized(ui, "snap-angle", shown, 66.0, |ui| {
        for v in ANGLE_SNAPS {
            ui.selectable_value(&mut tools.snap_angle, v, snap_text(v, "°"));
        }
    });
}

/// "Into <ymap>": where new things go, a click chooses. On the place tool's
/// and the brush's bars (the status bar has its own).
pub fn into_button(ui: &mut egui::Ui, editor: &mut Editor) {
    let (text, colour) = match editor.place_destination() {
        Some((name, false)) => (format!("{}  Into {name}.ymap", icon::PUSH_PIN), theme::SOFT),
        Some((name, true)) => (format!("{}  Into {name}", icon::PUSH_PIN), theme::SOFT),
        None => (format!("{}  No ymap chosen", icon::PUSH_PIN), theme::WARN_TEXT),
    };
    let b = egui::Button::new(RichText::new(text).color(colour))
        .fill(egui::Color32::TRANSPARENT)
        .corner_radius(ui::radius(theme::R_CONTROL))
        .min_size(egui::vec2(0.0, theme::H_FIELD));
    let r = ui.add(b).on_hover_text("Where new and pasted objects go");
    into_popover(&r, editor, egui::RectAlign::BOTTOM_START);
}

/// The list of ymaps and interiors to put new things in, under (or over) a
/// button.
pub fn into_popover(button: &egui::Response, editor: &mut Editor, align: egui::RectAlign) {
    egui::Popup::from_toggle_button_response(button)
        .frame(ui::popover())
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(align)
        .show(|ui| {
            ui.set_width(280.0);
            if crate::objects::into_list(ui, editor) {
                ui.close();
            }
        });
}

impl MapView {
    /// The layer tabs and the tool options bar, over the viewport.
    pub(super) fn chrome_top(&mut self, ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
        tools.keep_tool();
        let frame = egui::Frame::new().inner_margin(Margin { bottom: theme::GAP, ..Default::default() });
        let panel = egui::Panel::top(egui::Id::new(("map-chrome", &self.path))).frame(frame);
        panel.show_separator_line(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                layer_tabs(ui, tools);
            });
            ui.add_space(theme::SP_S);
            ui::bar().show(ui, |ui| {
                // As tall whatever the tool (a row of fields), wrapping when narrow.
                let size = egui::vec2(ui.available_width(), theme::H_FIELD + 4.0);
                let layout = egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true);
                ui.allocate_ui_with_layout(size, layout, |ui| {
                    ui.set_min_size(size);
                    ui.spacing_mut().item_spacing.x = theme::SP_S;
                    options(ui, editor, tools);
                });
            });
        });
    }

    /// The rail, Go to, the hour, View and the hint over the viewport
    /// (`editor` for the world map; a ymap's has View only).
    pub(super) fn overlays(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        mut editor: Option<&mut Editor>,
        tools: &mut Tools,
    ) {
        let ctx = ui.ctx().clone();
        let gap = theme::GAP as f32;
        let path = self.path.clone();
        let area =
            |name: &str| egui::Area::new(egui::Id::new((name, &path))).order(egui::Order::Middle).constrain_to(rect);
        let world = editor.is_some();
        if world {
            let rail_area = area("map-rail").fixed_pos(rect.left_top() + Vec2::splat(gap));
            rail_area.show(&ctx, |ui| rail_ui(ui, tools));
        }
        let view_area = area("map-view").pivot(Align2::LEFT_BOTTOM);
        let view = view_area.fixed_pos(rect.left_bottom() + egui::vec2(gap, -gap)).show(&ctx, |ui| {
            ui::overlay().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if let Some(ed) = editor.as_deref_mut() {
                        self.go_to_ui(ui, ed, tools);
                        self.hour_ui(ui);
                    }
                    self.view_ui(ui, editor);
                });
            });
        });
        // The hint in what the view's buttons leave, cut short when it's
        // narrow, and not shown when there's hardly room.
        let room = rect.right() - view.response.rect.right() - 2.0 * gap - 20.0;
        if world && room > 120.0 {
            let hint_area = area("map-hint").pivot(Align2::RIGHT_BOTTOM).interactable(false);
            hint_area.fixed_pos(rect.right_bottom() + egui::vec2(-gap, -gap)).show(&ctx, |ui| {
                ui::overlay().inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.set_max_width(room);
                    let text = RichText::new(hint(tools)).size(theme::SIZE - 1.0).color(theme::SOFT);
                    ui.add(egui::Label::new(text).truncate());
                });
            });
        }
    }

    /// Go to: coordinates, the camera's to copy, the towns.
    fn go_to_ui(&mut self, ui: &mut egui::Ui, editor: &Editor, tools: &mut Tools) {
        let button = ui::ghost(ui, icon::MAP_PIN, "Go to").on_hover_text("A town, or coordinates");
        let popup = egui::Popup::from_toggle_button_response(&button)
            .frame(ui::popover())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::TOP_START);
        popup.show(|ui| {
            ui.set_width(260.0);
            ui::caption(ui, "Coordinates");
            let field = ui::text(ui, &mut self.go_to, "x, y, z or vector3(...)");
            field.on_hover_text("Coordinates to look at: \"-296, 691, 178\" or vector3(...); Enter goes there");
            if ui.input(|i| i.key_pressed(Key::Enter)) && !self.go_to.trim().is_empty() {
                match parse_point(&self.go_to) {
                    Some(p) => {
                        self.look_at(p);
                        ui.close();
                    }
                    None => tools.fail("Three numbers are needed: x, y, z"),
                }
            }
            let p = self.camera.position;
            if ui::ghost(ui, icon::COPY, "Copy the camera's position").clicked() {
                ui.ctx().copy_text(format!("vector3({:.2}, {:.2}, {:.2})", p.x, p.y, p.z));
                tools.say("Copied the camera's position");
                ui.close();
            }
            ui::separator(ui);
            ui::caption(ui, "Towns and places");
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for (name, p) in editor.world.places() {
                    if ui::list_row(ui, false, icon::MAP_PIN, &name, "").clicked() {
                        self.view_place(Vec3::from(p));
                        ui.close();
                    }
                }
            });
        });
    }

    /// The hour and the weather.
    fn hour_ui(&mut self, ui: &mut egui::Ui) {
        let weather = self.timecycle.as_ref().map_or("sunny", |t| t.weather.as_str()).to_owned();
        let (h, m) = (self.hour as u32 % 24, (self.hour.fract() * 60.0) as u32);
        let glyph = if (6..20).contains(&h) { icon::SUN } else { icon::MOON };
        let button =
            ui::ghost(ui, glyph, &format!("{h:02}:{m:02} · {weather}")).on_hover_text("The hour and the weather");
        let popup = egui::Popup::from_toggle_button_response(&button)
            .frame(ui::popover())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::TOP_START);
        let mut chosen = weather.clone();
        popup.show(|ui| {
            ui.set_width(300.0);
            ui::caption(ui, "Hour");
            ui.add(egui::Slider::new(&mut self.hour, 0.0..=24.0).fixed_decimals(1));
            ui.add_space(theme::SP_S);
            ui::chip_group(ui, "Weather", |ui| {
                for w in rf_game::timecycle::WEATHERS {
                    let state = if w == weather { ui::Chip::On } else { ui::Chip::Off };
                    if ui::chip(ui, state, w, false).clicked() {
                        chosen = w.to_owned();
                    }
                }
            });
        });
        if chosen != weather || self.timecycle.is_none() {
            self.timecycle = Some(rf_game::timecycle::TimeCycle::load(&self.game.fs, &chosen));
        }
    }

    /// View: the speed, the exposure, the statistics, the scripted maps.
    fn view_ui(&mut self, ui: &mut egui::Ui, editor: Option<&mut Editor>) {
        let button = ui::ghost(ui, icon::SLIDERS_HORIZONTAL, "View")
            .on_hover_text("The camera's speed, the exposure, statistics, scripted maps");
        let popup = egui::Popup::from_toggle_button_response(&button)
            .frame(ui::popover())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::TOP_START);
        popup.show(|ui| {
            ui.set_width(260.0);
            ui::caption(ui, "Speed (m/s; the wheel changes it)");
            ui.add(egui::Slider::new(&mut self.speed, 1.0..=5000.0).logarithmic(true).fixed_decimals(0));
            ui::caption(ui, "Exposure (EV)");
            ui.add(egui::Slider::new(&mut self.exposure, -4.0..=4.0).fixed_decimals(1));
            ui::separator(ui);
            ui::switch_label(ui, &mut self.show_stats, "Statistics")
                .on_hover_text("What's drawn and loaded, and the frame time, over the map");
            if let Some(world) = editor {
                let tip = "Ymaps the game's scripts switch on and off: lockdowns, camps, mission states";
                if ui::switch_label(ui, &mut self.scripted, "Scripted maps").on_hover_text(tip).changed() {
                    world.world.set_hide_scripted(!self.scripted);
                }
            }
        });
    }

    /// The statistics (View), or the speed a moment after the wheel changed
    /// it, at the viewport's top right.
    pub(super) fn stats_ui(&self, ui: &egui::Ui, rect: egui::Rect, text: Option<String>) {
        let Some(text) = text else { return };
        let painter = ui.painter();
        let galley = painter.layout_no_wrap(text, egui::FontId::monospace(12.0), theme::TEXT);
        let gap = theme::GAP as f32;
        let at = rect.right_top() + egui::vec2(-gap - 8.0 - galley.size().x, gap + 6.0);
        let backing = egui::Rect::from_min_size(at, galley.size()).expand2(egui::vec2(8.0, 6.0));
        painter.rect_filled(backing, ui::radius(theme::R_BOX), theme::PANEL.gamma_multiply(0.94));
        painter.galley(at, galley, theme::TEXT);
    }
}

/// The layer tabs: as many as the width has room for, then More with the
/// others (none when they all fit).
fn layer_tabs(ui: &mut egui::Ui, tools: &mut Tools) {
    let gap = ui.spacing().item_spacing.x;
    let widths: Vec<f32> = LAYERS.iter().map(|l| ui::tab_width(ui, l.glyph, l.name) + gap).collect();
    let room = ui.available_width();
    let mode = tools.mode;
    let more_label = |shown: usize| match LAYERS[shown..].iter().find(|l| l.mode == mode) {
        Some(l) => (l.glyph, format!("{}  {}", l.name, icon::CARET_DOWN)),
        None => (icon::STACK, format!("More  {}", icon::CARET_DOWN)),
    };
    let shown = if widths.iter().sum::<f32>() <= room {
        LAYERS.len()
    } else {
        // The most that leave room for More, as it would read; one at least.
        (1..LAYERS.len())
            .rev()
            .find(|&n| {
                let (glyph, label) = more_label(n);
                widths[..n].iter().sum::<f32>() + ui::tab_width(ui, glyph, &label) <= room
            })
            .unwrap_or(1)
    };
    for l in &LAYERS[..shown] {
        let tip = format!("{} ({}): {}", l.name, l.key.name(), l.mode.tip());
        if ui::tab(ui, tools.mode == l.mode, l.glyph, l.name, &tip).clicked() {
            tools.set_mode(l.mode);
        }
    }
    let more = &LAYERS[shown..];
    if more.is_empty() {
        return;
    }
    let current = more.iter().any(|l| l.mode == tools.mode);
    let (glyph, label) = more_label(shown);
    let tip = more.iter().map(|l| l.name.to_lowercase()).collect::<Vec<_>>().join(", ");
    let r = ui::tab(ui, current, glyph, &label, &tip);
    egui::Popup::menu(&r).show(|ui| {
        for l in more {
            if ui::menu_toggle(ui, true, tools.mode == l.mode, l.name, l.key.name())
                .on_hover_text(l.mode.tip())
                .clicked()
            {
                tools.set_mode(l.mode);
                ui.close();
            }
        }
    });
}

/// The rail: the layer's tools, the one in use on the accent.
fn rail_ui(ui: &mut egui::Ui, tools: &mut Tools) {
    ui::overlay().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (i, r) in rail(tools.mode).iter().enumerate() {
            // Drawing on the navmesh, after Select and Move.
            if tools.mode == Mode::Navmesh && i == 2 {
                ui.add_space(2.0);
                let (line, _) = ui.allocate_exact_size(egui::vec2(34.0, 1.0), egui::Sense::hover());
                ui.painter().rect_filled(line.shrink2(egui::vec2(6.0, 0.0)), 0.0, theme::LINE);
                ui.add_space(2.0);
            }
            let on = match r {
                Rail::Tool(t) => tools.tool == *t,
                Rail::Draw(k) => tools.tool == Tool::Draw && tools.draw.kind == *k,
            };
            let (glyph, tip) = look(*r);
            if ui::tool_button(ui, on, glyph, &tip).clicked() {
                match r {
                    Rail::Draw(k) => tools.draw_navmesh(*k),
                    Rail::Tool(Tool::Place) if tools.place_archetype.is_none() => {
                        tools.say("Choose what to place in Assets first");
                        tools.open_assets = true;
                    }
                    Rail::Tool(t) => tools.tool = *t,
                }
            }
        }
    });
}

/// The tool options bar's content: the tool's options in the layer.
fn options(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    match (tools.mode, tools.tool) {
        (_, Tool::Brush) => crate::brush::bar(ui, editor, tools),
        (_, Tool::Place) => place_options(ui, editor, tools),
        (Mode::Navmesh, Tool::Draw) => draw_options(ui, editor, tools),
        (Mode::Navmesh, Tool::Make) => crate::navmesh_props::make_bar(ui, editor, tools),
        (Mode::Navmesh, tool) => crate::navmesh_props::bar(ui, editor, tools, tool == Tool::Move),
        (_, Tool::Move | Tool::Rotate | Tool::Scale) => transform_options(ui, tools),
        (mode, _) => {
            let l = layer(mode);
            ui.label(RichText::new(l.glyph).color(theme::WEAK));
            ui.add(egui::Label::new(RichText::new(about(mode)).color(theme::SOFT)).truncate());
        }
    }
}

/// A layer in a line, for the bar while it's Select.
fn about(mode: Mode) -> &'static str {
    match mode {
        Mode::Entity => "Click an object to select it; Q, E and T move, rotate and scale it, P places, B paints",
        Mode::Light => "The objects' lights: select one to see it, and the hours its object's lights are on",
        Mode::Navmesh => "Where peds and horses walk",
        Mode::Physics => "The collisions: the world's, and the objects'",
        Mode::InteriorInstance => "The interiors' rooms, portals and time cycle modifiers",
        Mode::AmbientMaskVolume => "Boxes that darken the ambient light inside buildings: select one to edit it",
        Mode::Occlusion => "Boxes and models that hide what's behind them from the game's renderer",
        Mode::TimeCycleModifier => "The ymaps' time cycle modifier boxes",
        Mode::Scenario => "The scenario points: where peds and animals do things",
        Mode::Skeleton => "The skeletons of the objects that have one",
    }
}

/// Move, rotate, scale: the gizmo's axes and the snaps.
fn transform_options(ui: &mut egui::Ui, tools: &mut Tools) {
    ui::caption(ui, "Axes").on_hover_text("The gizmo along the world's axes or the object's (.)");
    let axes = [(false, icon::GLOBE_HEMISPHERE_WEST, "World"), (true, icon::CUBE_FOCUS, "Object")];
    ui::segmented(ui, &mut tools.local, &axes);
    ui::divider(ui);
    ui::caption(ui, "Snap");
    snap_move(ui, tools);
    snap_angle(ui, tools);
    if tools.mode == Mode::Entity && tools.tool == Tool::Move {
        ui::divider(ui);
        let drop = ui::bar_button(ui, icon::ARROW_LINE_DOWN, "Drop to the ground");
        if drop.on_hover_text("Each selected object onto what's under it (End)").clicked() {
            tools.drop = true;
        }
    }
}

/// Place: what, how it turns, where it goes.
fn place_options(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    match tools.place_archetype {
        Some(a) => {
            ui::caption(ui, "Placing");
            ui.label(RichText::new(editor.hashes().name(a)).color(theme::TEXT).strong());
            if ui::bar_button(ui, "", "Change").on_hover_text("Choose another in Assets").clicked() {
                tools.open_assets = true;
            }
        }
        None => {
            ui.label(RichText::new("Nothing to place: choose an object in Assets").color(theme::WARN_TEXT));
            if ui::bar_button(ui, icon::CUBE, "Assets").clicked() {
                tools.open_assets = true;
            }
        }
    }
    ui::divider(ui);
    ui::caption(ui, "Turn");
    ui::keycap(ui, "Q");
    ui::keycap(ui, "E");
    snap_angle(ui, tools);
    ui::divider(ui);
    into_button(ui, editor);
}

/// Drawing on the navmesh: what the next click does, the corners so far.
fn draw_options(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    let kind = tools.draw.kind;
    let corners = tools.draw.points.len();
    ui.label(theme::icon_text(kind.icon(), draw_name(kind))).on_hover_text(kind.tip());
    ui.label(RichText::new(kind.hint(corners)).color(theme::SOFT));
    if corners > 0 {
        ui::divider(ui);
        ui::caption(ui, &format!("{corners} {}", if corners == 1 { "corner" } else { "corners" }));
        let back = ui::bar_button(ui, icon::ARROW_U_UP_LEFT, "Back");
        if back.on_hover_text("Take the last corner back (Backspace, or right click)").clicked() {
            tools.draw_back();
        }
        if kind != Kind::Split
            && corners >= 3
            && ui::bar_button(ui, icon::CHECK, "Close").on_hover_text("Close the outline (Enter)").clicked()
        {
            tools.draw_finish(editor);
        }
    }
    ui::divider(ui);
    crate::navmesh_props::show_ui(ui, tools, false);
}
