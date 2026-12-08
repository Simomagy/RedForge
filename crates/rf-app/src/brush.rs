//! The brush's options, on the map's tool options bar while it's the tool:
//! grass, or trees and plants; painting or erasing; its size, strength and
//! falloff, the density or spacing painted; and in popovers, the types (those
//! around first, then all of the game's) and the rarer options.

use std::collections::HashMap;

use eframe::egui::{self, RichText};
use rf_editor::Editor;

use crate::map::tools::Tools;
use crate::theme::{self, icon};
use crate::ui;

/// How many of the search's types are listed.
const LISTED: usize = 60;

pub fn bar(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    let kinds = [(false, icon::PLANT, "Grass"), (true, icon::TREE, "Trees and plants")];
    ui::segmented(ui, &mut tools.brush_props, &kinds);
    let ways = [(false, icon::PAINT_BRUSH, "Paint"), (true, icon::ERASER, "Erase")];
    ui::segmented(ui, &mut tools.brush_erase, &ways);
    ui::divider(ui);
    let (props, erase) = (tools.brush_props, tools.brush_erase);
    if props {
        props_numbers(ui, tools, erase);
    } else {
        grass_numbers(ui, tools, erase);
    }
    ui::divider(ui);
    // Nothing chosen yet: the commonest around (a tree, for trees), to
    // paint straight away.
    if props && tools.props.types.is_empty() {
        let around = around(editor, false);
        if let Some((a, _)) = around.iter().find(|(a, _)| editor.hashes().name(*a).contains("tree")) {
            tools.props.types.push((*a, 1.0));
        }
    }
    if !props
        && tools.grass.types.is_empty()
        && let Some((a, _)) = around(editor, true).first()
    {
        tools.grass.types.push(*a);
    }
    let n = if props { tools.props.types.len() } else { tools.grass.types.len() };
    let tip = match (props, erase) {
        (_, true) => "What's erased",
        (true, false) => "What's painted: each one at random, as often as its weight says",
        (false, false) => "What's painted: one of them at random for each instance",
    };
    let types = ui::button_count(ui, icon::LIST_BULLETS, "Types", n).on_hover_text(tip);
    popover(&types, 340.0, |ui| {
        if props {
            props_types(ui, editor, tools);
        } else {
            grass_types(ui, editor, tools);
        }
    });
    let more = ui::icon_button(ui, icon::DOTS_THREE, "More of the brush's options");
    popover(&more, 300.0, |ui| {
        if props {
            props_options(ui, tools);
        } else {
            grass_options(ui, tools);
        }
    });
    if !erase {
        ui::divider(ui);
        crate::map::chrome::into_button(ui, editor);
    }
}

/// A popover under a bar's button.
fn popover(button: &egui::Response, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Popup::from_toggle_button_response(button)
        .frame(ui::popover())
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::BOTTOM_START)
        .show(|ui| {
            ui.set_width(width);
            add(ui);
        });
}

fn grass_numbers(ui: &mut egui::Ui, tools: &mut Tools, erase: bool) {
    let b = &mut tools.grass;
    ui::bar_number(ui, "Size", &mut b.radius, 0.25..=60.0, "m", "The brush's radius ([ and ])");
    let tip = if erase {
        "How much of the grass under it a dab takes away: all of it at 1"
    } else {
        "How near the density a dab fills: up to it at 1"
    };
    ui::bar_number(ui, "Strength", &mut b.strength, 0.05..=1.0, "", tip);
    let tip = "The part of the radius, from the edge, where the brush fades out";
    ui::bar_number(ui, "Falloff", &mut b.falloff, 0.0..=1.0, "", tip);
    if !erase {
        let tip = "How many instances a square metre: a dab fills up to it, counting those already there";
        ui::bar_number(ui, "Density", &mut b.density, 0.2..=20.0, "/m²", tip);
    }
}

fn props_numbers(ui: &mut egui::Ui, tools: &mut Tools, erase: bool) {
    let b = &mut tools.props;
    ui::bar_number(ui, "Size", &mut b.radius, 0.5..=80.0, "m", "The brush's radius ([ and ])");
    let tip = if erase {
        "How many of those under it a dab takes away: all of them at 1"
    } else {
        "How many of the free places a dab fills: all of them at 1"
    };
    ui::bar_number(ui, "Strength", &mut b.strength, 0.05..=1.0, "", tip);
    let tip = "The part of the radius, from the edge, where the brush fades out";
    ui::bar_number(ui, "Falloff", &mut b.falloff, 0.0..=1.0, "", tip);
    if !erase {
        let tip = "No two nearer than this, nor nearer what's there already";
        ui::bar_number(ui, "Spacing", &mut b.spacing, 0.5..=50.0, "m", tip);
    }
}

fn grass_options(ui: &mut egui::Ui, tools: &mut Tools) {
    let b = &mut tools.grass;
    if tools.brush_erase {
        note(ui, "Erases from every ymap around; the game's grass ymaps it erases from join the project.");
        return;
    }
    ui::switch_label(ui, &mut b.terrain_only, "Only on the ground").on_hover_text(
        "Only where the ground is grass, dirt, mud, sand, gravel, snow...: not on boardwalks, floors, roofs or rock",
    );
}

fn props_options(ui: &mut egui::Ui, tools: &mut Tools) {
    let b = &mut tools.props;
    if tools.brush_erase {
        ui::switch_label(ui, &mut b.erase_chosen, "Only the types chosen")
            .on_hover_text("Leave the rest under the brush alone");
        note(ui, "Erases from every ymap around; the game's tree ymaps it erases from join the project.");
        return;
    }
    ui::caption(ui, "Size range");
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut b.scale[0]).speed(0.01).range(0.1..=5.0).prefix("× "));
        ui.label("to");
        ui.add(egui::DragValue::new(&mut b.scale[1]).speed(0.01).range(0.1..=5.0).prefix("× "));
    })
    .response
    .on_hover_text("Each one's size, at random between the two");
    if b.scale[1] < b.scale[0] {
        b.scale.swap(0, 1);
    }
    ui.add_space(theme::SP_S);
    ui::switch_label(ui, &mut b.lean, "Lean with the ground").on_hover_text("Rather than upright: for rocks and logs");
    ui::switch_label(ui, &mut b.terrain_only, "Only on the ground").on_hover_text(
        "Only where the ground is grass, dirt, mud, sand, gravel, snow...: not on boardwalks, floors, roofs or rock",
    );
    note(ui, "Exported, their collision follows them: the game bakes that of its trees and rocks.");
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(theme::SIZE - 1.0).color(theme::WEAK));
}

/// The types of the batches around (grass or props), most first.
fn around(editor: &Editor, grass: bool) -> Vec<(u32, usize)> {
    let mut around: HashMap<u32, usize> = HashMap::new();
    for v in editor.world.visible_batches().iter().filter(|v| v.batch.grass == grass) {
        *around.entry(v.batch.archetype).or_default() += v.batch.len();
    }
    let mut around: Vec<(u32, usize)> = around.into_iter().collect();
    around.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    around
}

fn props_types(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    let erase = tools.brush_erase;
    let around = around(editor, false);
    let b = &mut tools.props;
    ui::caption(ui, if erase { "Types erased" } else { "Types: each picked at random, as often as its weight says" });
    let mut remove = None;
    egui::Grid::new("props-types").num_columns(3).show(ui, |ui| {
        for (k, (t, w)) in b.types.iter_mut().enumerate() {
            if ui.small_button(icon::X).on_hover_text("Leave it out").clicked() {
                remove = Some(k);
            }
            ui.label(editor.hashes().name(*t));
            if !erase {
                ui.add(egui::DragValue::new(w).speed(0.05).range(0.0..=100.0)).on_hover_text("How often, against the others");
            }
            ui.end_row();
        }
    });
    if let Some(k) = remove {
        b.types.remove(k);
    }
    if !around.is_empty() {
        ui::chip_group(ui, "Around here", |ui| {
            for (a, n) in around.iter().take(12) {
                let on = if b.types.iter().any(|(t, _)| t == a) { ui::Chip::On } else { ui::Chip::Off };
                if ui::chip(ui, on, &editor.hashes().name(*a), false).on_hover_text(format!("{n} around")).clicked() {
                    toggle_weighted(&mut b.types, *a);
                }
            }
        });
    }
    ui.add_space(theme::SP_S);
    ui::search(ui, &mut tools.props_search, "All of the game's trees, bushes and rocks");
    let search = tools.props_search.trim().to_lowercase();
    let all: Vec<(u32, String)> = editor
        .prop_archetypes()
        .iter()
        .filter(|(_, n)| search.is_empty() || n.contains(&search))
        .take(LISTED + 1)
        .cloned()
        .collect();
    let b = &mut tools.props;
    egui::ScrollArea::vertical().id_salt("props-types-all").max_height(220.0).show(ui, |ui| {
        for (a, name) in all.iter().take(LISTED) {
            let mut on = b.types.iter().any(|(t, _)| t == a);
            if ui.checkbox(&mut on, name).changed() {
                toggle_weighted(&mut b.types, *a);
            }
        }
    });
    if all.len() > LISTED {
        note(ui, "More: search for them");
    }
}

fn toggle_weighted(list: &mut Vec<(u32, f32)>, a: u32) {
    match list.iter().position(|x| x.0 == a) {
        Some(k) => {
            list.remove(k);
        }
        None => list.push((a, 1.0)),
    }
}

fn grass_types(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    let erase = tools.brush_erase;
    let around = around(editor, true);
    let b = &mut tools.grass;
    ui::caption(ui, if erase { "Types erased" } else { "Types: one of them at random for each instance" });
    let mut remove = None;
    ui::chip_group(ui, "", |ui| {
        for (k, t) in b.types.iter().enumerate() {
            let name = format!("{}  {}", editor.hashes().name(*t), icon::X);
            if ui::chip(ui, ui::Chip::On, &name, false).on_hover_text("Leave it out").clicked() {
                remove = Some(k);
            }
        }
    });
    if let Some(k) = remove {
        b.types.remove(k);
    }
    if !around.is_empty() {
        ui::chip_group(ui, "Around here", |ui| {
            for (a, n) in around.iter().take(12) {
                let on = if b.types.contains(a) { ui::Chip::On } else { ui::Chip::Off };
                if ui::chip(ui, on, &editor.hashes().name(*a), false).on_hover_text(format!("{n} around")).clicked() {
                    toggle(&mut b.types, *a);
                }
            }
        });
    }
    ui.add_space(theme::SP_S);
    ui::search(ui, &mut tools.grass_search, "All of the game's grass types");
    let search = tools.grass_search.trim().to_lowercase();
    let all: Vec<(u32, String)> = editor
        .grass_archetypes()
        .iter()
        .filter(|(_, n)| search.is_empty() || n.contains(&search))
        .take(LISTED + 1)
        .cloned()
        .collect();
    let b = &mut tools.grass;
    egui::ScrollArea::vertical().id_salt("grass-types").max_height(220.0).show(ui, |ui| {
        for (a, name) in all.iter().take(LISTED) {
            let mut on = b.types.contains(a);
            if ui.checkbox(&mut on, name).changed() {
                toggle(&mut b.types, *a);
            }
        }
    });
    if all.len() > LISTED {
        note(ui, "More: search for them");
    }
}

fn toggle(list: &mut Vec<u32>, a: u32) {
    match list.iter().position(|x| *x == a) {
        Some(k) => {
            list.remove(k);
        }
        None => list.push(a),
    }
}
