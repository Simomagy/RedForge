//! Every widget of the library in one window (`REDFORGE_GALLERY=1`), to
//! check them together and against the mockup.

use eframe::egui::{self, Color32, RichText};

use super::{Chip, FieldNames, Kind, Prop, Tone};
use crate::theme::{self, AXIS_X, AXIS_Y, AXIS_Z, icon};

pub struct Gallery {
    seg: u8,
    on: bool,
    off: bool,
    chips: [Chip; 4],
    search: String,
    text: String,
    pos: [f32; 3],
    scale: [f32; 2],
    lod: f32,
    hours: u32,
    names: FieldNames,
    level: usize,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            seg: 0,
            on: true,
            off: false,
            chips: [Chip::On, Chip::Off, Chip::Mixed, Chip::Off],
            search: String::new(),
            text: "valentine_saloon".into(),
            pos: [-288.0, 864.0, 119.93],
            scale: [1.0, 1.0],
            lod: 400.0,
            hours: 0xFC003F,
            names: FieldNames::Both,
            level: 0,
        }
    }
}

impl Gallery {
    pub fn show(&mut self, ctx: &egui::Context) {
        egui::Window::new("Widget gallery")
            .default_pos([40.0, 60.0])
            .default_size([1100.0, 760.0])
            .frame(theme::card(16))
            .show(ctx, |ui| {
                ui.columns(3, |cols| {
                    self.controls(&mut cols[0]);
                    self.fields(&mut cols[1]);
                    self.inspector(&mut cols[2]);
                });
            });
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        super::caption(ui, "Buttons");
        ui.horizontal(|ui| {
            super::primary(ui, icon::UPLOAD_SIMPLE, "Export");
            super::secondary(ui, icon::FLOPPY_DISK, "Save all");
            super::ghost(ui, "", "Cancel");
            super::icon_button(ui, icon::GEAR_SIX, "Preferences");
        });
        ui.horizontal(|ui| {
            super::button(ui, Kind::Secondary, "", "Secondary");
            super::small(ui, "Reset rotation");
            super::small(ui, "Drop to ground");
        });
        super::caption(ui, "Tool rail");
        super::overlay().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                super::tool_button(ui, false, icon::CURSOR, "Select (V)");
                super::tool_button(ui, true, icon::ARROWS_OUT_CARDINAL, "Move (Q)");
                super::tool_button(ui, false, icon::ARROW_CLOCKWISE, "Rotate (E)");
                super::tool_button(ui, false, icon::RESIZE, "Scale (T)");
                super::tool_button(ui, false, icon::STAMP, "Place (P)");
                super::tool_button(ui, false, icon::PAINT_BRUSH, "Brush (B)");
            });
        });
        super::caption(ui, "Tabs");
        ui.horizontal(|ui| {
            super::tab(ui, true, icon::CUBE, "Objects", "");
            super::tab(ui, false, icon::LIGHTBULB, "Lights", "");
            super::tab(ui, false, icon::POLYGON, "Navmesh", "");
        });
        super::caption(ui, "Segmented, switches");
        super::segmented(ui, &mut self.seg, &[(0, "", "World"), (1, "", "Local")]);
        super::segmented(ui, &mut self.seg, &[(0, icon::POLYGON, "Polygons"), (1, icon::DOTS_NINE, "Vertices")]);
        super::switch_label(ui, &mut self.on, "Reopen the last project at start");
        super::switch_label(ui, &mut self.off, "Export when saving");
        super::caption(ui, "Chips: on, off, some, read-only");
        super::chip_group(ui, "Shadows", |ui| {
            for (i, label) in ["Cast static shadows", "Cast dynamic shadows", "Pavement", "Small"].iter().enumerate() {
                let ro = i == 3;
                if super::chip(ui, self.chips[i], label, ro).clicked() {
                    self.chips[i] = if self.chips[i] == Chip::On { Chip::Off } else { Chip::On };
                }
            }
        });
        super::caption(ui, "Tags, badges, keys");
        ui.horizontal(|ui| {
            super::edited_tag(ui);
            super::tag(ui, "YMAP", theme::ACCENT_LIGHT, theme::ACCENT_SOFT);
            super::tag(ui, "YTYP", Color32::from_rgb(0x9C, 0xC7, 0xF0), Color32::from_rgb(0x22, 0x30, 0x3B));
            super::count_badge(ui, 3);
            super::keycap(ui, "Ctrl K");
            super::dot(ui, theme::OK);
        });
    }

    fn fields(&mut self, ui: &mut egui::Ui) {
        super::caption(ui, "Fields");
        super::search(ui, &mut self.search, "Search 123,440 archetypes");
        super::text(ui, &mut self.text, "Resource name");
        super::axes(ui, &mut self.pos, &[("X", AXIS_X), ("Y", AXIS_Y), ("Z", AXIS_Z)], 0.1, 2);
        super::axes(ui, &mut self.scale, &[("XY", theme::SOFT), ("Z", AXIS_Z)], 0.01, 2);
        super::number(ui, &mut self.lod, "m", 1.0, 1);
        let levels = ["Depth LOD", "High detail", "LOD", "Super LOD"];
        super::combo(ui, "gallery-level", levels[self.level], |ui| {
            for (i, l) in levels.iter().enumerate() {
                ui.selectable_value(&mut self.level, i, *l);
            }
        });
        super::link(ui, "l_09__lod_1_1_-1", icon::MAGNIFYING_GLASS);
        super::caption(ui, "Banners");
        super::banner(
            ui,
            Tone::Info,
            icon::INFO,
            "A game ymap: your first change put a copy of l_09_.ymap in the project.",
            None,
        );
        if super::banner(
            ui,
            Tone::Warn,
            icon::WARNING,
            "The interior's flags hide it from outside: it can't be entered.",
            Some("Fix the flags"),
        ) {
            log::info!("gallery: fix clicked");
        }
        super::banner(ui, Tone::Neutral, icon::LOCK, "The archetype's light: read-only.", None);
        super::caption(ui, "Hours");
        ui.label(RichText::new(super::hours_text(self.hours)).strong());
        super::hours(ui, &mut self.hours);
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        super::caption(ui, "Field names");
        if super::segmented(
            ui,
            &mut self.names,
            &[(FieldNames::Both, "", "Both"), (FieldNames::Readable, "", "Readable"), (FieldNames::Raw, "", "Raw")],
        ) {
            super::set_field_names(ui.ctx(), self.names);
        }
        super::header(ui, icon::CUBE, "l_09__lod_1_1_-1", "Entity #33 · l_09_.ymap", true);
        ui.horizontal(|ui| {
            super::action(ui, icon::CROSSHAIR, "Look at it", "Home");
            super::action(ui, icon::STAMP, "Place more", "");
            super::action(ui, icon::DOTS_THREE, "", "More");
        });
        super::section(ui, "g-transform", "Transform", "", true, false, |ui| {
            let r = super::prop(ui, Prop::new("Position", "position").modified(true), |ui| {
                super::axes(ui, &mut self.pos, &[("X", AXIS_X), ("Y", AXIS_Y), ("Z", AXIS_Z)], 0.1, 2)
            });
            if r.reset {
                self.pos = [-288.0, 864.0, 119.93];
            }
            super::prop(ui, Prop::new("Scale", "scaleXY, scaleZ"), |ui| {
                super::axes(ui, &mut self.scale, &[("XY", theme::SOFT), ("Z", AXIS_Z)], 0.01, 2)
            });
        });
        super::section(ui, "g-object", "Object", "", true, false, |ui| {
            super::prop(ui, Prop::new("LOD distance", "lodDist"), |ui| super::number(ui, &mut self.lod, "m", 1.0, 1));
            super::prop(ui, Prop::new("Children", "numChildren"), |ui| super::value(ui, "1", false));
            super::prop(ui, Prop::new("Id", "id"), |ui| super::value(ui, "0x40DCE8624CAF8655", true));
        });
        super::section(ui, "g-flags", "Flags", "0x00180000", false, false, |ui| {
            super::chip_group(ui, "Placement", |ui| {
                super::chip(ui, Chip::Off, "Allow full rotation", false);
                super::chip(ui, Chip::On, "Static entity", false);
            });
        });
        super::section(ui, "g-empty", "Empty state", "", false, false, |ui| {
            super::empty(ui, icon::CURSOR, "Nothing selected", "Click an object in the map or in the Outliner.");
        });
    }
}
