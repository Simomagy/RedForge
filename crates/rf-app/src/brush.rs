//! The brush's options, in Properties while it's the tool: grass, or trees
//! and plants; painting or erasing, its size, strength and falloff, the
//! density or spacing painted and where, and the types (those around first,
//! then all of the game's).

use std::collections::HashMap;

use eframe::egui::{self, RichText};
use rf_editor::Editor;

use crate::map::tools::Tools;
use crate::theme::icon;

/// How many of the search's types are listed.
const LISTED: usize = 60;

pub fn ui(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    ui.heading("Brush");
    ui.horizontal(|ui| {
        ui.selectable_value(&mut tools.brush_props, false, format!("{} Grass", icon::PLANT));
        ui.selectable_value(&mut tools.brush_props, true, format!("{} Trees and plants", icon::TREE));
    });
    ui.horizontal(|ui| {
        ui.selectable_value(&mut tools.brush_erase, false, format!("{} Paint", icon::PAINT_BRUSH));
        ui.selectable_value(&mut tools.brush_erase, true, format!("{} Erase", icon::ERASER));
    });
    ui.label(RichText::new("Drag on the ground; Shift does the other. [ and ] change the size.").weak());
    if tools.brush_props {
        props_ui(ui, editor, tools);
    } else {
        grass_ui(ui, editor, tools);
    }
}

/// Where painting puts what's painted: the target ymap.
fn target_ui(ui: &mut egui::Ui, editor: &Editor) {
    match editor.target.and_then(|t| editor.map(t)) {
        Some(m) => {
            ui.horizontal(|ui| {
                ui.label("Into");
                ui.label(RichText::new(format!("{}.ymap", m.file_name)).strong())
                    .on_hover_text("Each type goes in this ymap's batch of it (Place in, in the toolbar, changes it)");
            });
        }
        None => {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "No ymap to paint into: make one in Project (New ymap), or choose one in Place in",
            );
        }
    }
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

fn props_ui(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    let erase = tools.brush_erase;
    let b = &mut tools.props;
    egui::Grid::new("props-brush").num_columns(2).show(ui, |ui| {
        ui.label("Size");
        ui.add(egui::Slider::new(&mut b.radius, 0.5..=80.0).logarithmic(true).suffix(" m"))
            .on_hover_text("The brush's radius");
        ui.end_row();
        ui.label("Strength");
        let tip = if erase {
            "How many of those under it a dab takes away: all of them at 1"
        } else {
            "How many of the free places a dab fills: all of them at 1"
        };
        ui.add(egui::Slider::new(&mut b.strength, 0.05..=1.0)).on_hover_text(tip);
        ui.end_row();
        ui.label("Falloff");
        ui.add(egui::Slider::new(&mut b.falloff, 0.0..=1.0))
            .on_hover_text("The part of the radius, from the edge, where the brush fades out");
        ui.end_row();
        if !erase {
            ui.label("Spacing");
            ui.add(egui::Slider::new(&mut b.spacing, 0.5..=50.0).logarithmic(true).suffix(" m"))
                .on_hover_text("No two nearer than this, nor nearer what's there already");
            ui.end_row();
            ui.label("Size range");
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
            ui.end_row();
        }
    });
    if erase {
        ui.checkbox(&mut b.erase_chosen, "Only the types chosen").on_hover_text("Leave the rest under the brush alone");
        ui.label(
            RichText::new("Erases from every ymap around; the game's tree ymaps it erases from join the project.")
                .weak(),
        );
        if !b.erase_chosen {
            return;
        }
    } else {
        ui.checkbox(&mut b.lean, "Lean with the ground").on_hover_text("Rather than upright: for rocks and logs");
        ui.checkbox(&mut b.terrain_only, "Only on the ground").on_hover_text(
            "Only where the ground is grass, dirt, mud, sand, gravel, snow...: not on boardwalks, floors, roofs or rock",
        );
        target_ui(ui, editor);
        ui.label(
            RichText::new("Exported, their collision follows them: the game bakes that of its trees and rocks.").weak(),
        );
    }

    ui.separator();
    ui.label(RichText::new("Types").strong());
    let around = around(editor, false);
    let b = &mut tools.props;
    // Nothing chosen yet: the commonest tree around.
    if b.types.is_empty()
        && let Some((a, _)) = around.iter().find(|(a, _)| editor.hashes().name(*a).contains("tree"))
    {
        b.types.push((*a, 1.0));
    }
    if !erase {
        ui.label(RichText::new("Each one picked at random, as often as its weight says.").weak());
    }
    let mut remove = None;
    egui::Grid::new("props-types").num_columns(3).show(ui, |ui| {
        for (k, (t, w)) in b.types.iter_mut().enumerate() {
            if ui.button(icon::X).on_hover_text("Leave it out").clicked() {
                remove = Some(k);
            }
            ui.label(editor.hashes().name(*t));
            if !erase {
                ui.add(egui::DragValue::new(w).speed(0.05).range(0.0..=100.0))
                    .on_hover_text("How often, against the others");
            }
            ui.end_row();
        }
    });
    if let Some(k) = remove {
        b.types.remove(k);
    }
    if !around.is_empty() {
        ui.label(RichText::new("Around here").weak());
        ui.horizontal_wrapped(|ui| {
            for (a, n) in around.iter().take(12) {
                let on = b.types.iter().any(|(t, _)| t == a);
                if ui.selectable_label(on, editor.hashes().name(*a)).on_hover_text(format!("{n} around")).clicked() {
                    toggle_weighted(&mut b.types, *a);
                }
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label(icon::MAGNIFYING_GLASS);
        ui.add(
            egui::TextEdit::singleline(&mut tools.props_search).hint_text("All of the game's trees, bushes and rocks"),
        );
    });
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
        ui.label(RichText::new("More: search for them").weak());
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

fn grass_ui(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    let erase = tools.brush_erase;
    let b = &mut tools.grass;
    egui::Grid::new("grass-brush").num_columns(2).show(ui, |ui| {
        ui.label("Size");
        ui.add(egui::Slider::new(&mut b.radius, 0.25..=60.0).logarithmic(true).suffix(" m"))
            .on_hover_text("The brush's radius");
        ui.end_row();
        ui.label("Strength");
        let tip = if erase {
            "How much of the grass under it a dab takes away: all of it at 1"
        } else {
            "How near the density a dab fills: up to it at 1"
        };
        ui.add(egui::Slider::new(&mut b.strength, 0.05..=1.0)).on_hover_text(tip);
        ui.end_row();
        ui.label("Falloff");
        ui.add(egui::Slider::new(&mut b.falloff, 0.0..=1.0))
            .on_hover_text("The part of the radius, from the edge, where the brush fades out");
        ui.end_row();
        if !erase {
            ui.label("Density");
            ui.add(egui::Slider::new(&mut b.density, 0.2..=20.0).logarithmic(true).suffix(" a m²"))
                .on_hover_text("How many instances a square metre: a dab fills up to it, counting those already there");
            ui.end_row();
        }
    });
    if erase {
        ui.label(
            RichText::new("Erases from every ymap around; the game's grass ymaps it erases from join the project.")
                .weak(),
        );
        return;
    }
    ui.checkbox(&mut b.terrain_only, "Only on the ground").on_hover_text(
        "Only where the ground is grass, dirt, mud, sand, gravel, snow...: not on boardwalks, floors, roofs or rock",
    );
    target_ui(ui, editor);

    ui.separator();
    ui.label(RichText::new("Types").strong());
    ui.label(RichText::new("One of them at random for each instance.").weak());
    let mut remove = None;
    ui.horizontal_wrapped(|ui| {
        for (k, t) in b.types.iter().enumerate() {
            if ui.button(format!("{} {}", icon::X, editor.hashes().name(*t))).on_hover_text("Leave it out").clicked() {
                remove = Some(k);
            }
        }
    });
    if let Some(k) = remove {
        b.types.remove(k);
    }
    let around = around(editor, true);
    // Nothing chosen yet: the commonest around, to paint straight away.
    if b.types.is_empty()
        && let Some((a, _)) = around.first()
    {
        b.types.push(*a);
    }
    if !around.is_empty() {
        ui.label(RichText::new("Around here").weak());
        ui.horizontal_wrapped(|ui| {
            for (a, n) in around.iter().take(12) {
                let on = b.types.contains(a);
                let name = editor.hashes().name(*a);
                if ui.selectable_label(on, &name).on_hover_text(format!("{n} around")).clicked() {
                    toggle(&mut b.types, *a);
                }
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label(icon::MAGNIFYING_GLASS);
        ui.add(egui::TextEdit::singleline(&mut tools.grass_search).hint_text("All of the game's grass types"));
    });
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
        ui.label(RichText::new("More: search for them").weak());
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
