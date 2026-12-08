//! Help's windows (the keyboard shortcuts, About) and the messages that show
//! over the bottom of the window for a few seconds.

use std::time::Duration;

use eframe::egui::{self, RichText};

use crate::map::tools::Tools;
use crate::theme::{self, icon};

/// The keys that aren't commands' (those come from [`crate::commands`]):
/// the map's and the tools', which work on what's under the mouse or
/// selected.
pub(crate) const GESTURES: [(&str, &[(&str, &str)]); 6] = [
    (
        "Map",
        &[
            ("Drag (left or right button)", "Look around"),
            ("W A S D, R / F", "Move, up / down"),
            ("Shift, wheel", "Faster, speed"),
            ("Go to", "A town, or coordinates (x, y, z or vector3)"),
            ("Right click (or click)", "Select; with Ctrl, add or remove"),
            ("Alt+F", "Look at the selection, as Home"),
            ("Esc", "Cancel a drag, clear the selection, leave Place or the brush"),
        ],
    ),
    (
        "Tools",
        &[
            ("1 … 0", "Layers: objects, lights, navmesh, collisions, interiors, then those in More"),
            ("V, Q, E, T, P", "Select, move, rotate, scale, place"),
            (".", "Gizmo along the world's or the object's axes"),
            ("Shift at the start of a drag", "Drag copies"),
            ("Alt during a drag", "Ten times slower, for precision"),
            ("Q / E while placing", "Turn what's placed (Shift: faster)"),
            ("Right click while placing", "Stop placing"),
            ("B", "Brush: drag to paint grass, or trees and plants (Shift: erase them)"),
            ("[ / ] with the brush", "Smaller, bigger brush"),
            ("N in the Navmesh layer", "Select vertices, or polygons again"),
            ("Enter, Backspace while drawing on it", "Close the outline, take the last corner back"),
        ],
    ),
    ("Moving", &[("Arrows, Page Up / Down", "Move the selection a snap step (Shift: ten)")]),
    (
        "Panels",
        &[
            ("Drag a panel's tab", "Put it anywhere: beside the map, under another, with others as tabs"),
            ("Right click a panel's tab", "Open it in a window of its own (on another screen too)"),
            ("Close its window", "Back in the dock"),
            ("View › Reset layout", "Every panel where it was at first"),
        ],
    ),
    (
        "Pause map",
        &[
            ("V, A, P, T, B, E, H", "Select, direct select, pen, label, building, eraser, hand"),
            ("I", "A picture stamp"),
            ("0", "The whole map"),
            ("Ctrl+G, Ctrl+Shift+G", "Group, ungroup"),
            ("Ctrl+L, Ctrl+Shift+H", "Lock, hide the selected"),
        ],
    ),
    (
        "Animation",
        &[
            ("Space", "Play, pause"),
            ("Left / Right, Down / Up", "A frame back / on, the key before / after"),
            ("G, R in the view", "Move, turn the bone (X, Y, Z keep to an axis)"),
            ("I, Alt+I", "Insert, delete the bone's key"),
            ("Alt+G, Alt+R", "Its location, rotation back at rest"),
        ],
    ),
];

/// Help > Keyboard shortcuts (F1): the map's and the tools' keys, then the
/// commands' by menu (`commands`).
pub fn shortcuts(ctx: &egui::Context, open: &mut bool, commands: &[(&str, Vec<(&str, &str)>)]) {
    let groups: Vec<(&str, Vec<(&str, &str)>)> =
        GESTURES.iter().map(|(g, keys)| (*g, keys.to_vec())).chain(commands.iter().cloned()).collect();
    // Three columns as wide as the screen has room for, the lines wrapping
    // in them (a long one would widen the window past the screen).
    let screen = ctx.content_rect();
    let gap = 24.0;
    let width = (screen.width() - 100.0).clamp(480.0, 1320.0);
    let column_w = ((width - 2.0 * gap) / 3.0).floor();
    let key_w = (column_w * 0.4).floor();
    let what_w = column_w - key_w - 12.0;
    // The groups in order, a column filled up to a third of the lines.
    let lines: usize = groups.iter().map(|(_, k)| k.len() + 2).sum();
    // (indices into `groups`)
    let mut columns: Vec<Vec<usize>> = vec![Vec::new()];
    let mut filled = 0;
    for (i, (_, keys)) in groups.iter().enumerate() {
        if filled >= lines.div_ceil(3) && columns.len() < 3 {
            columns.push(Vec::new());
            filled = 0;
        }
        filled += keys.len() + 2;
        columns.last_mut().unwrap().push(i);
    }
    let text = |ui: &mut egui::Ui, w: f32, t: RichText| {
        ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(w);
            ui.add(egui::Label::new(t).wrap());
        });
    };
    egui::Window::new("Keyboard shortcuts")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .frame(theme::card(18))
        .show(ctx, |ui| {
            ui.set_width(width);
            // As tall as the lines, up to the screen's room (then it scrolls).
            let room = (screen.height() - 160.0).max(200.0);
            egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for column in &columns {
                        ui.allocate_ui_with_layout(
                            egui::vec2(column_w, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(column_w);
                                for (i, (group, keys)) in column.iter().map(|&g| &groups[g]).enumerate() {
                                    if i > 0 {
                                        ui.add_space(8.0);
                                    }
                                    ui.label(RichText::new(*group).font(theme::strong(theme::SIZE)));
                                    for (key, what) in keys {
                                        ui.horizontal_top(|ui| {
                                            ui.spacing_mut().item_spacing.x = 12.0;
                                            text(ui, key_w, RichText::new(*key).color(theme::ACCENT));
                                            text(ui, what_w, RichText::new(*what));
                                        });
                                    }
                                }
                            },
                        );
                    }
                });
            });
        });
}

/// Help > About RedForge.
pub fn about(ctx: &egui::Context, open: &mut bool, icon: &egui::TextureHandle) {
    egui::Window::new("About RedForge")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .title_bar(true)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .frame(theme::card(20))
        .show(ctx, |ui| {
            ui.set_width(340.0);
            ui.vertical_centered(|ui| {
                ui.add(egui::Image::new(icon).fit_to_exact_size(egui::vec2(72.0, 72.0)));
                ui.label(RichText::new("RedForge").font(theme::heading(theme::SIZE + 12.0)));
                ui.label(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).color(theme::WEAK));
                ui.add_space(6.0);
                ui.label("A map editor for RedM, by Prysma Studio.");
                ui.add_space(6.0);
                ui.hyperlink_to("github.com/Simomagy/RedForge", "https://github.com/Simomagy/RedForge");
                ui.hyperlink_to(
                    "What's new in each version",
                    "https://github.com/Simomagy/RedForge/blob/master/CHANGELOG.md",
                );
                ui.add_space(6.0);
                ui.label(RichText::new("MIT or Apache-2.0").small().color(theme::WEAK));
                ui.label(
                    RichText::new("Red Dead Redemption 2 is Rockstar Games'. RedForge isn't affiliated with them.")
                        .small()
                        .color(theme::WEAK),
                );
            });
        });
}

/// The message showing now, over the bottom of the window: what an action
/// did, or in red what went wrong. It fades away at its end.
pub fn toast(ctx: &egui::Context, tools: &Tools) {
    let Some(t) = tools.toast() else { return };
    let left = t.lasts().saturating_sub(t.at.elapsed());
    ctx.request_repaint_after(left.min(Duration::from_millis(50)));
    let (glyph, colour) = if t.error {
        (icon::WARNING_CIRCLE, ctx.global_style().visuals.error_fg_color)
    } else {
        (icon::CHECK_CIRCLE, theme::ACCENT)
    };
    egui::Area::new(egui::Id::new("toast"))
        .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -40.0])
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_opacity((left.as_secs_f32() / 0.4).min(1.0));
            theme::card(10).show(ui, |ui| {
                ui.set_max_width(560.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(glyph).size(18.0).color(colour));
                    ui.add(egui::Label::new(&t.text).wrap());
                });
            });
        });
}
