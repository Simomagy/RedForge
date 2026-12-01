//! The grass brush's options, in Properties while it's the tool: painting or
//! erasing, its size, strength and falloff, the density painted and where,
//! and the grass types (those around first, then all of the game's).

use std::collections::HashMap;

use eframe::egui::{self, RichText};
use rf_editor::Editor;

use crate::map::tools::Tools;
use crate::theme::icon;

/// How many of the search's types are listed.
const LISTED: usize = 60;

pub fn ui(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    ui.heading("Grass brush");
    ui.horizontal(|ui| {
        ui.selectable_value(&mut tools.grass_erase, false, format!("{} Paint", icon::PAINT_BRUSH));
        ui.selectable_value(&mut tools.grass_erase, true, format!("{} Erase", icon::ERASER));
    });
    ui.label(RichText::new("Drag on the ground; Shift does the other. [ and ] change the size.").weak());
    let erase = tools.grass_erase;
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
    // The types around, most first.
    let mut around: HashMap<u32, usize> = HashMap::new();
    for v in editor.world.visible_batches().iter().filter(|v| v.batch.grass) {
        *around.entry(v.batch.archetype).or_default() += v.batch.len();
    }
    let mut around: Vec<(u32, usize)> = around.into_iter().collect();
    around.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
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
