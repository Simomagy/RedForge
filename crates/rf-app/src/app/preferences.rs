//! Preferences (Ctrl+,): every setting in one window, by category, with a
//! search over them all. Each row writes the same `RedForge.Settings.ini`
//! key as before (the C# app and older versions keep reading the file), and
//! changes the open views at once.

use eframe::egui::{self, RichText};

use super::{GameState, RedForgeApp, Tab};
use crate::commands::Cmd;
use crate::project_pane::{AUTHOR, COPY_ADDED, REOPEN_LAST, RESOURCES_FOLDER};
use crate::settings::GAME_FOLDER;
use crate::theme::{self, icon};
use crate::ui::{self, FieldNames};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Category {
    #[default]
    General,
    Viewport,
    Editing,
    Export,
    Blender,
    PauseMap,
    Updates,
    Keyboard,
}

impl Category {
    pub(crate) const ALL: [Category; 8] = [
        Category::General,
        Category::Viewport,
        Category::Editing,
        Category::Export,
        Category::Blender,
        Category::PauseMap,
        Category::Updates,
        Category::Keyboard,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Category::General => "General",
            Category::Viewport => "Viewport",
            Category::Editing => "Editing",
            Category::Export => "RedM export",
            Category::Blender => "Blender",
            Category::PauseMap => "Pause map",
            Category::Updates => "Updates",
            Category::Keyboard => "Keyboard",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Category::General => icon::GEAR_SIX,
            Category::Viewport => icon::MONITOR,
            Category::Editing => icon::CURSOR,
            Category::Export => icon::EXPORT,
            Category::Blender => icon::CUBE,
            Category::PauseMap => icon::MAP_TRIFOLD,
            Category::Updates => icon::ARROW_CIRCLE_UP,
            Category::Keyboard => icon::KEYBOARD,
        }
    }
}

/// Every row: its category, label and what it does (searched, and shown
/// under the label).
const ROWS: &[(Category, &str, &str)] = &[
    (Category::General, "Game folder", "Where Red Dead Redemption 2 is installed"),
    (Category::General, "Reopen the last project at start", "The project open when RedForge was closed"),
    (
        Category::General,
        "Copy added files into the project",
        "Files added from another folder are copied into the project's, so the project keeps them",
    ),
    (Category::General, "Tour", "The tour of RedForge's panels, again"),
    (Category::Viewport, "Camera speed", "How fast the camera flies, in metres a second (the wheel changes it)"),
    (Category::Viewport, "Statistics", "What's drawn and loaded, at the map's top right"),
    (Category::Viewport, "Scripted maps", "The ymaps the game's scripts switch on and off (IPLs)"),
    (Category::Viewport, "Asset tile size", "How big the pictures in Assets are"),
    (
        Category::Viewport,
        "Vertical sync",
        "Frames wait for the screen's refresh. Off (Linux's default), RedForge stays smooth while shared or recorded",
    ),
    (
        Category::Editing,
        "Field names",
        "The Inspector's names: readable (LOD distance), the game's (lodDist), or both, the game's under it",
    ),
    (Category::Editing, "Move snap", "The steps the gizmo moves in"),
    (Category::Editing, "Angle snap", "The steps the gizmo turns in"),
    (Category::Editing, "Axes", "The gizmo along the world's axes or the object's"),
    (Category::Export, "Author", "In a new resource's fxmanifest.lua; a project's Export settings come first"),
    (Category::Export, "Resources folder", "Where new resources go, such as the server's resources/[maps]"),
    (Category::Blender, "RedForge for Blender", "The add-on that edits the selection's models in Blender (Ctrl+B)"),
    (Category::PauseMap, "Fonts", "TrueType or OpenType files for the pause map's labels"),
    (Category::Updates, "Check for updates at start", "Whether there's a new version, a few seconds after starting"),
    (Category::Updates, "Skipped version", "A version chosen not to install: offered again if forgotten"),
    (Category::Keyboard, "Shortcuts", "Every key and gesture"),
];

fn tip(label: &str) -> &'static str {
    ROWS.iter().find(|r| r.1 == label).map_or("", |r| r.2)
}

/// The window's state.
#[derive(Default)]
pub(crate) struct Preferences {
    pub(crate) open: bool,
    category: Category,
    search: String,
    fresh: bool,
}

impl Preferences {
    /// Opens it at a category (the command search's "Preferences › …").
    pub(crate) fn show(&mut self, category: Option<Category>) {
        self.open = true;
        self.fresh = true;
        if let Some(c) = category {
            self.category = c;
            self.search.clear();
        }
    }

    fn matches(&self, label: &str) -> bool {
        let q = self.search.trim().to_lowercase();
        q.is_empty() || label.to_lowercase().contains(&q) || tip(label).to_lowercase().contains(&q)
    }

    /// The categories to draw: the one chosen, or (searching) every one
    /// with a row found.
    fn shown(&self) -> Vec<Category> {
        if self.search.trim().is_empty() {
            return vec![self.category];
        }
        Category::ALL.into_iter().filter(|c| ROWS.iter().any(|r| r.0 == *c && self.matches(r.1))).collect()
    }
}

/// A row: the label, what it does under it, and the control at the right.
fn row<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let control_w = 240.0_f32.min(ui.available_width() * 0.5);
    let r = ui.horizontal(|ui| {
        // Every width counted (the spacing too): a row wider than the window
        // would widen it frame by frame.
        let gap = ui.spacing().item_spacing.x;
        let text_w = (ui.available_width() - control_w - theme::SP_L - 2.0 * gap).max(80.0);
        ui.allocate_ui_with_layout(egui::vec2(text_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(text_w);
            ui.label(RichText::new(label).color(theme::TEXT));
            let t = tip(label);
            if !t.is_empty() {
                ui.add(egui::Label::new(RichText::new(t).size(theme::SIZE - 2.0).color(theme::WEAK)).wrap());
            }
        });
        ui.add_space(theme::SP_L);
        ui.allocate_ui_with_layout(
            egui::vec2(control_w, theme::H_FIELD),
            egui::Layout::right_to_left(egui::Align::Center),
            add,
        )
        .inner
    });
    ui.add_space(theme::SP_M);
    r.inner
}

impl RedForgeApp {
    /// The Preferences window, when open.
    pub(super) fn preferences_ui(&mut self, ctx: &egui::Context) {
        if !self.preferences.open {
            return;
        }
        let mut open = true;
        let mut run = None;
        let screen = ctx.content_rect();
        let size = egui::vec2(780.0_f32.min(screen.width() - 60.0), 540.0_f32.min(screen.height() - 120.0));
        egui::Window::new("Preferences")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(theme::card(16))
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    // The categories, and the search over them all.
                    ui.vertical(|ui| {
                        ui.set_width(180.0);
                        let field = ui::search(ui, &mut self.preferences.search, "Search the settings");
                        if std::mem::take(&mut self.preferences.fresh) {
                            field.request_focus();
                        }
                        ui.add_space(theme::SP_S);
                        let searching = !self.preferences.search.trim().is_empty();
                        for c in Category::ALL {
                            let on = !searching && self.preferences.category == c;
                            if ui::list_row(ui, on, c.glyph(), c.name(), "").clicked() {
                                self.preferences.category = c;
                                self.preferences.search.clear();
                            }
                        }
                    });
                    ui.add_space(theme::SP_L);
                    ui.separator();
                    ui.add_space(theme::SP_L);
                    // What's in them.
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical().id_salt("preferences").auto_shrink([false; 2]).show(ui, |ui| {
                            let shown = self.preferences.shown();
                            if shown.is_empty() {
                                ui::empty(ui, icon::MAGNIFYING_GLASS, "Nothing found", "No setting has these words.");
                            }
                            for c in shown {
                                ui.label(RichText::new(c.name()).font(theme::strong(theme::SIZE + 2.0)));
                                ui.add_space(theme::SP_M);
                                match c {
                                    Category::General => self.general_prefs(ui, &mut run),
                                    Category::Viewport => self.viewport_prefs(ui),
                                    Category::Editing => self.editing_prefs(ui),
                                    Category::Export => self.export_prefs(ui),
                                    Category::Blender => self.blender_prefs(ui),
                                    Category::PauseMap => self.pause_prefs(ui),
                                    Category::Updates => self.update_prefs(ui),
                                    Category::Keyboard => self.keyboard_prefs(ui),
                                }
                                ui.add_space(theme::SP_L);
                            }
                        });
                    });
                });
            });
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.preferences.open = false;
        }
        if let Some(cmd) = run {
            self.preferences.open = false;
            self.run(ctx, cmd);
        }
    }

    fn general_prefs(&mut self, ui: &mut egui::Ui, run: &mut Option<Cmd>) {
        let p = &self.preferences;
        if p.matches("Game folder") {
            let folder = self.settings.get(GAME_FOLDER).unwrap_or("Not chosen").to_owned();
            row(ui, "Game folder", |ui| {
                if ui::secondary(ui, icon::FOLDER_OPEN, "Change…").clicked() {
                    *run = Some(Cmd::GameFolder);
                }
                ui.add(egui::Label::new(RichText::new(&folder).color(theme::SOFT)).truncate()).on_hover_text(&folder);
            });
        }
        for (label, key) in
            [("Reopen the last project at start", REOPEN_LAST), ("Copy added files into the project", COPY_ADDED)]
        {
            if self.preferences.matches(label) {
                let mut on = self.settings.get(key) != Some("false");
                row(ui, label, |ui| {
                    if ui::switch(ui, &mut on).changed() {
                        self.settings.set(key, on.to_string());
                    }
                });
            }
        }
        if self.preferences.matches("Tour") {
            row(ui, "Tour", |ui| {
                if ui::secondary(ui, icon::SIGNPOST, "Show the tour").clicked() {
                    *run = Some(Cmd::Tour);
                }
            });
        }
    }

    /// The world map's view, while it's open.
    pub(super) fn world_view(&mut self) -> Option<&mut crate::map::MapView> {
        self.dock.iter_all_tabs_mut().find_map(|(_, t)| match t {
            Tab::Map(v) if v.is_world() => Some(&mut **v),
            _ => None,
        })
    }

    fn viewport_prefs(&mut self, ui: &mut egui::Ui) {
        let p = &self.preferences;
        let (speed, stats, scripted) = (p.matches("Camera speed"), p.matches("Statistics"), p.matches("Scripted maps"));
        let (tiles, vsync) = (p.matches("Asset tile size"), p.matches("Vertical sync"));
        if speed || stats || scripted {
            let mut editor = self.editor.take();
            match (self.world_view(), editor.as_mut()) {
                (Some(view), Some(ed)) => {
                    if speed {
                        row(ui, "Camera speed", |ui| {
                            let size = egui::vec2(140.0, theme::H_FIELD);
                            ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui::number(ui, view.speed_mut(), "m/s", 1.0, 0);
                            });
                        });
                    }
                    if stats {
                        row(ui, "Statistics", |ui| ui::switch(ui, view.stats_mut()));
                    }
                    if scripted {
                        row(ui, "Scripted maps", |ui| {
                            let mut on = view.scripted();
                            if ui::switch(ui, &mut on).changed() {
                                view.set_scripted(on, ed);
                            }
                        });
                    }
                }
                _ => {
                    let text = "The camera's speed, the statistics and the scripted maps are the world map's: open \
                                it to change them.";
                    ui::banner(ui, ui::Tone::Neutral, icon::INFO, text, None);
                    ui.add_space(theme::SP_M);
                }
            }
            self.editor = editor;
        }
        if tiles {
            row(ui, "Asset tile size", |ui| {
                let o = &mut self.objects;
                let size = egui::vec2(ui.available_width(), theme::H_FIELD);
                ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let r = ui.add(egui::Slider::new(&mut o.tile_size, 64.0..=256.0).step_by(16.0).suffix(" px"));
                    if r.changed() {
                        o.tile_size_changed = true;
                    }
                });
            });
        }
        if vsync {
            row(ui, "Vertical sync", |ui| {
                let mut on = crate::pacing::wanted(&self.settings);
                if ui::switch(ui, &mut on).changed() {
                    self.settings.set(crate::pacing::VSYNC, on.to_string());
                }
                if on != self.pacing.vsync() {
                    ui.label(RichText::new("From the next start").color(theme::WEAK));
                }
            });
        }
    }

    fn editing_prefs(&mut self, ui: &mut egui::Ui) {
        let p = &self.preferences;
        if p.matches("Field names") {
            row(ui, "Field names", |ui| {
                let mut names = ui::field_names(ui.ctx());
                let options = [
                    (FieldNames::Readable, "", "Readable"),
                    (FieldNames::Raw, "", "Game's"),
                    (FieldNames::Both, "", "Both"),
                ];
                if ui::segmented(ui, &mut names, &options) {
                    ui::set_field_names(ui.ctx(), names);
                    self.settings.set(FieldNames::SETTING, names.as_str());
                }
            });
        }
        if self.preferences.matches("Move snap") {
            row(ui, "Move snap", |ui| crate::map::chrome::snap_move(ui, &mut self.tools));
        }
        if self.preferences.matches("Angle snap") {
            row(ui, "Angle snap", |ui| crate::map::chrome::snap_angle(ui, &mut self.tools));
        }
        if self.preferences.matches("Axes") {
            row(ui, "Axes", |ui| {
                let options = [(false, "", "World"), (true, "", "Object")];
                ui::segmented(ui, &mut self.tools.local, &options);
            });
        }
    }

    fn export_prefs(&mut self, ui: &mut egui::Ui) {
        if self.preferences.matches("Author") {
            let mut author = self.settings.get(AUTHOR).unwrap_or_default().to_owned();
            row(ui, "Author", |ui| {
                if ui::text(ui, &mut author, "Your name").changed() {
                    self.settings.set(AUTHOR, author.trim());
                }
            });
        }
        if self.preferences.matches("Resources folder") {
            let mut folder = self.settings.get(RESOURCES_FOLDER).unwrap_or_default().to_owned();
            row(ui, "Resources folder", |ui| {
                let mut changed = false;
                if ui::icon_button(ui, icon::FOLDER_OPEN, "Choose the folder").clicked()
                    && let Some(f) = rfd::FileDialog::new().pick_folder()
                {
                    folder = f.display().to_string();
                    changed = true;
                }
                changed |= ui::text(ui, &mut folder, "resources/[maps]").changed();
                if changed {
                    self.settings.set(RESOURCES_FOLDER, folder.trim());
                }
            });
        }
    }

    fn blender_prefs(&mut self, ui: &mut egui::Ui) {
        if self.preferences.matches("RedForge for Blender") {
            let connected = self.tools.blender_connected;
            row(ui, "RedForge for Blender", |ui| {
                let (colour, text) = if connected { (theme::OK, "Connected") } else { (theme::WEAK, "Not connected") };
                ui.label(RichText::new(text).color(colour));
                ui::dot(ui, colour);
            });
            if !connected {
                let text = "Install the RedForge for Blender add-on (Edit › Preferences › Add-ons in Blender) and \
                            open Blender: the dot in the status bar shows when it's connected.";
                ui::banner(ui, ui::Tone::Neutral, icon::INFO, text, None);
            }
        }
    }

    fn pause_prefs(&mut self, ui: &mut egui::Ui) {
        if !self.preferences.matches("Fonts") {
            return;
        }
        row(ui, "Fonts", |_| {});
        match (self.editor.as_mut(), matches!(self.game, GameState::Ready(_))) {
            (Some(ed), true) => crate::pausemap::inspector::fonts_ui(ui, &mut self.pause, ed, &mut self.settings),
            _ => {
                ui::banner(ui, ui::Tone::Neutral, icon::INFO, "The fonts load with the game.", None);
            }
        }
    }

    fn update_prefs(&mut self, ui: &mut egui::Ui) {
        if self.preferences.matches("Check for updates at start") {
            row(ui, "Check for updates at start", |ui| {
                let mut on = self.update.enabled();
                if ui::switch(ui, &mut on).changed() {
                    self.update.set_enabled(on, &mut self.settings);
                }
                if ui::secondary(ui, icon::ARROW_CLOCKWISE, "Check now").clicked() {
                    let ctx = ui.ctx().clone();
                    self.update.check_now(&ctx);
                }
            });
        }
        if self.preferences.matches("Skipped version")
            && let Some(v) = self.update.skipped().map(str::to_owned)
        {
            row(ui, "Skipped version", |ui| {
                if ui::secondary(ui, icon::ARROW_COUNTER_CLOCKWISE, "Forget").clicked() {
                    self.update.forget_skipped(&mut self.settings);
                }
                ui.label(RichText::new(v).color(theme::SOFT));
            });
        }
    }

    fn keyboard_prefs(&mut self, ui: &mut egui::Ui) {
        if !self.preferences.matches("Shortcuts") {
            return;
        }
        let commands = super::commands::command_shortcuts();
        let gestures = crate::help::GESTURES.iter().map(|(g, keys)| (*g, keys.to_vec()));
        // Two columns of the same widths in every group, both wrapping: a
        // long line would widen the window.
        let gap = theme::SP_L;
        let width = ui.available_width() - ui.spacing().item_spacing.x - 4.0;
        let key_w = (width * 0.38).clamp(140.0, 220.0);
        let what_w = (width - key_w - gap).max(80.0);
        let column = |ui: &mut egui::Ui, w: f32, text: RichText| {
            ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(w);
                ui.add(egui::Label::new(text).wrap());
            });
        };
        for (group, keys) in gestures.chain(commands) {
            ui::caption(ui, group);
            for (key, what) in keys {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    column(ui, key_w, RichText::new(key).color(theme::ACCENT));
                    column(ui, what_w, RichText::new(what).color(theme::SOFT));
                });
                ui.add_space(2.0);
            }
            ui.add_space(theme::SP_M);
        }
    }
}
