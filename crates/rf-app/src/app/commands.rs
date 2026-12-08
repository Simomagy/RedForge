//! The commands ([`crate::commands`]) as the app runs them: whether one can
//! run now, its label now (Undo says what it undoes), running it, the title
//! bar's menus, the keys read wherever the focus is, and the command search
//! (Ctrl+K).

use eframe::egui::{self, Key};

use super::preferences::Category;
use super::shell::Panel;
use super::{GameState, Mode, RedForgeApp, Tab};
use crate::commands::{Cmd, Menu};
use crate::project_pane::Ask;
use crate::theme;
use crate::theme::icon;

/// The command search's state while it's open.
#[derive(Default)]
pub(super) struct Palette {
    query: String,
    /// The row picked with the arrows.
    at: usize,
    /// It was just opened: the field takes the focus.
    fresh: bool,
}

impl Palette {
    /// Open, with this already typed (for tests).
    pub(super) fn with(query: &str) -> Self {
        Palette { query: query.to_owned(), at: 0, fresh: true }
    }
}

impl RedForgeApp {
    pub(super) fn game_ready(&self) -> bool {
        matches!(self.game, GameState::Ready(_))
    }

    /// Whether a command can run now.
    pub(super) fn enabled(&self, cmd: Cmd) -> bool {
        let ready = self.game_ready() && self.editor.is_some();
        let ed = self.editor.as_ref().filter(|_| ready);
        let project = ed.is_some_and(|e| e.project.is_some());
        let selected = ed.is_some_and(|e| !e.selection().is_empty());
        let free = !self.project_pane.is_exporting();
        match cmd {
            Cmd::NewProject | Cmd::OpenProject | Cmd::SaveAll => ready && free,
            Cmd::Export | Cmd::ExportSettings | Cmd::Manifest | Cmd::CloseProject => ready && free && project,
            Cmd::NewAnimation | Cmd::OpenAnimation => ready,
            Cmd::GameFolder | Cmd::Preferences | Cmd::Quit => true,
            // The animation's own, in its workspace.
            Cmd::Undo if self.mode == Mode::Animation => self.anim_front().is_some_and(|a| a.can_undo()),
            Cmd::Redo if self.mode == Mode::Animation => self.anim_front().is_some_and(|a| a.can_redo()),
            Cmd::Undo => ed.is_some_and(|e| e.undo_labels().next().is_some()),
            Cmd::Redo => ed.is_some_and(|e| e.redo_labels().next().is_some()),
            Cmd::Paste => ed.is_some_and(|e| e.can_paste()),
            Cmd::Cut
            | Cmd::Copy
            | Cmd::Duplicate
            | Cmd::DuplicateAgain
            | Cmd::Delete
            | Cmd::LookAt
            | Cmd::DropToGround
            | Cmd::CutNavmesh
            | Cmd::EditInBlender
            | Cmd::ExportModels => selected,
            Cmd::Search | Cmd::Shortcuts | Cmd::WhatsNew | Cmd::CheckUpdates | Cmd::About => true,
            Cmd::ShowProject
            | Cmd::ShowAssets
            | Cmd::ShowGameFiles
            | Cmd::ShowOutliner
            | Cmd::ShowInspector
            | Cmd::MapEditor
            | Cmd::PauseMap
            | Cmd::Animation
            | Cmd::ResetLayout
            | Cmd::Tour => ready,
        }
    }

    /// Whether a command that switches something is on (View's panels and
    /// workspaces); `None` for the others.
    pub(super) fn checked(&self, cmd: Cmd) -> Option<bool> {
        Some(match cmd {
            Cmd::ShowProject => self.panel_shown(Panel::Project),
            Cmd::ShowAssets => self.panel_shown(Panel::Assets),
            Cmd::ShowGameFiles => self.panel_shown(Panel::GameFiles),
            Cmd::ShowOutliner => self.panel_shown(Panel::Outliner),
            Cmd::ShowInspector => self.panel_shown(Panel::Inspector),
            Cmd::MapEditor => self.mode == Mode::World,
            Cmd::PauseMap => self.mode == Mode::PauseMap,
            Cmd::Animation => self.mode == Mode::Animation,
            _ => return None,
        })
    }

    /// Its label now: Undo and Redo say what they'd take back or make again.
    pub(super) fn label(&self, cmd: Cmd) -> String {
        let ed = self.editor.as_ref();
        match cmd {
            Cmd::Undo | Cmd::Redo if self.mode == Mode::Animation => cmd.info().label.to_owned(),
            Cmd::Undo => match ed.and_then(|e| e.undo_labels().next()) {
                Some(l) => format!("Undo {l}"),
                None => "Undo".into(),
            },
            Cmd::Redo => match ed.and_then(|e| e.redo_labels().next()) {
                Some(l) => format!("Redo {l}"),
                None => "Redo".into(),
            },
            _ => cmd.info().label.to_owned(),
        }
    }

    /// Runs a command (it isn't run when it can't now).
    pub(super) fn run(&mut self, ctx: &egui::Context, cmd: Cmd) {
        if !self.enabled(cmd) {
            return;
        }
        let game = match &self.game {
            GameState::Ready(g) => Some(g.clone()),
            _ => None,
        };
        // Undo and Redo in the Animation workspace: the animation's.
        if self.mode == Mode::Animation
            && matches!(cmd, Cmd::Undo | Cmd::Redo)
            && let Some(a) = super::anim_front_mut(&mut self.dock, self.anim_focus.as_deref())
        {
            if cmd == Cmd::Undo {
                a.undo()
            } else {
                a.redo()
            }
            return;
        }
        // The project's and the editing commands, with the editor.
        if let Some(ed) = self.editor.as_mut().filter(|_| game.is_some()) {
            let (pane, settings, tools) = (&mut self.project_pane, &mut self.settings, &mut self.tools);
            match cmd {
                Cmd::NewProject => pane.new_asking(ed, settings),
                Cmd::OpenProject => pane.open_dialog(ed, settings),
                Cmd::SaveAll => pane.save_all(ed, settings),
                Cmd::Export => pane.export_now(ed, settings),
                Cmd::ExportSettings => pane.export_open = true,
                Cmd::Manifest => pane.generate_manifest(ed),
                Cmd::CloseProject => pane.close_asking(ed, settings),
                Cmd::Undo => tools.undo(ed),
                Cmd::Redo => tools.redo(ed),
                Cmd::Cut => {
                    tools.copy(ctx, ed);
                    tools.delete(ed);
                }
                Cmd::Copy => tools.copy(ctx, ed),
                Cmd::Paste => tools.paste(ed),
                Cmd::Duplicate => tools.duplicate(ed),
                Cmd::DuplicateAgain => tools.duplicate_again(ed),
                Cmd::Delete => tools.delete(ed),
                Cmd::CutNavmesh => tools.cut_navmesh_under(ed),
                _ => {}
            }
        }
        match cmd {
            Cmd::NewAnimation => self.new_animation(ctx),
            Cmd::OpenAnimation => self.open_animation(ctx, None),
            Cmd::GameFolder => match &self.editor {
                Some(ed) if ed.has_unsaved() && game.is_some() => self.project_pane.ask(Ask::GameFolder),
                _ => self.ask_game_folder(),
            },
            Cmd::Preferences => self.preferences.show(None),
            Cmd::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Cmd::Search => {
                self.palette = match self.palette {
                    Some(_) => None,
                    None => Some(Palette { fresh: true, ..Default::default() }),
                }
            }
            Cmd::LookAt => self.tools.focus = true,
            Cmd::DropToGround => self.tools.drop = true,
            Cmd::EditInBlender => self.tools.blender = true,
            Cmd::ExportModels => self.tools.export_selection = true,
            Cmd::ShowProject => self.toggle_panel(Panel::Project),
            Cmd::ShowAssets => self.toggle_panel(Panel::Assets),
            Cmd::ShowGameFiles => self.toggle_panel(Panel::GameFiles),
            Cmd::ShowOutliner => self.toggle_panel(Panel::Outliner),
            Cmd::ShowInspector => self.toggle_panel(Panel::Inspector),
            Cmd::MapEditor => self.switch_mode(ctx, Mode::World),
            Cmd::PauseMap => self.switch_mode(ctx, Mode::PauseMap),
            Cmd::Animation => self.switch_mode(ctx, Mode::Animation),
            Cmd::ResetLayout => self.reset_layout(),
            Cmd::Shortcuts => self.shortcuts_open = !self.shortcuts_open,
            Cmd::Tour => self.tour.start(),
            Cmd::WhatsNew => self.update.show_whats_new(),
            Cmd::CheckUpdates => self.update.check_now(ctx),
            Cmd::About => self.about_open = true,
            _ => {}
        }
    }

    /// The commands' keys the app reads wherever the focus is (but while a
    /// question waits, or the tour shows).
    pub(super) fn command_keys(&mut self, ctx: &egui::Context) {
        if self.project_pane.asking() || self.tour.is_open() {
            return;
        }
        for cmd in Cmd::ALL {
            if let Some(keys) = cmd.shortcut()
                && ctx.input_mut(|i| i.consume_shortcut(&keys))
            {
                self.run(ctx, cmd);
            }
        }
    }

    /// One of the title bar's menus, from the commands: their groups apart,
    /// with Open recent, Move into interior and the updates' switch where
    /// they belong.
    pub(super) fn menu(&mut self, ui: &mut egui::Ui, menu: Menu) {
        let mut group = None;
        for cmd in Cmd::of(menu) {
            let info = cmd.info();
            if group.is_some_and(|g| g != info.group) {
                ui.separator();
            }
            group = Some(info.group);
            if cmd == Cmd::CutNavmesh {
                self.interior_menu(ui);
            }
            if menu == Menu::Help && cmd == Cmd::Shortcuts {
                self.menu_entry(ui, Cmd::Search);
            }
            self.menu_entry(ui, cmd);
            if cmd == Cmd::OpenProject {
                self.recent_menu(ui);
            }
            if cmd == Cmd::ShowInspector {
                self.layers_menu(ui);
            }
        }
    }

    fn menu_entry(&mut self, ui: &mut egui::Ui, cmd: Cmd) {
        let info = cmd.info();
        let label = self.label(cmd);
        let enabled = self.enabled(cmd);
        let r = match self.checked(cmd) {
            Some(on) => crate::ui::menu_toggle(ui, enabled, on, &label, info.keys),
            None => crate::ui::menu_item(ui, enabled, &label, info.keys),
        };
        if r.on_hover_text(info.tip).clicked() {
            ui.close();
            let ctx = ui.ctx().clone();
            self.run(&ctx, cmd);
        }
    }

    /// View > Layer: the map's layers, with their keys.
    fn layers_menu(&mut self, ui: &mut egui::Ui) {
        let world = self.game_ready() && self.mode == Mode::World;
        ui.add_enabled_ui(world, |ui| {
            ui.menu_button("Layer", |ui| {
                for l in &crate::map::chrome::LAYERS {
                    let on = self.tools.mode == l.mode;
                    if crate::ui::menu_toggle(ui, true, on, l.name, l.key.name()).on_hover_text(l.mode.tip()).clicked()
                    {
                        self.tools.set_mode(l.mode);
                        self.tools.keep_tool();
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("What the map edits: objects, lights, the navmesh… (1 to 0)");
        });
    }

    /// File > Open recent.
    fn recent_menu(&mut self, ui: &mut egui::Ui) {
        let recent = crate::project_pane::recent(&self.settings);
        let ready = self.enabled(Cmd::OpenProject);
        ui.add_enabled_ui(ready && !recent.is_empty(), |ui| {
            ui.menu_button("Open recent", |ui| {
                for file in recent.iter().take(10) {
                    let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    if ui.button(name).on_hover_text(file.display().to_string()).clicked()
                        && let Some(ed) = self.editor.as_mut()
                    {
                        ui.close();
                        self.project_pane.open_asking(ed, &mut self.settings, file.clone());
                    }
                }
            });
        });
    }

    /// Selection > Move into interior: the interiors around the selection.
    fn interior_menu(&mut self, ui: &mut egui::Ui) {
        let enabled = self.enabled(Cmd::CutNavmesh);
        ui.add_enabled_ui(enabled, |ui| {
            ui.menu_button("Move into interior", |ui| {
                if let Some(ed) = self.editor.as_mut() {
                    crate::hierarchy::move_into_interior_menu(ui, ed, &mut self.tools);
                }
            })
            .response
            .on_hover_text("Into the rooms of an interior around it, out of its ymap");
        });
    }

    /// The workspace switch and View's: the world map, the pause map or an
    /// animation, opened when it isn't.
    pub(super) fn switch_mode(&mut self, ctx: &egui::Context, mode: Mode) {
        match mode {
            Mode::World => {
                if let GameState::Ready(g) = &self.game {
                    let g = g.clone();
                    self.open_world(&g, None);
                }
                self.pause.active = false;
            }
            Mode::PauseMap => self.show_pause_map(),
            Mode::Animation => {
                if !self.focus_tab(|t| matches!(t, Tab::AnimEdit(_))) {
                    self.new_animation(ctx);
                }
            }
        }
        self.mode = mode;
    }

    /// The command search (Ctrl+K): a field, and what it finds (commands,
    /// layers, places, coordinates, settings, a search in Assets) to run
    /// with a click or Enter. `>` finds commands only, `@` places, `:`
    /// coordinates.
    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) {
        let Some(p) = self.palette.as_ref() else { return };
        let query = p.query.trim().to_owned();
        let (prefix, rest) = match query.chars().next() {
            Some(c @ ('>' | '@' | ':')) => (Some(c), query[1..].trim().to_owned()),
            _ => (None, query.clone()),
        };
        let words: Vec<String> = rest.split_whitespace().map(str::to_lowercase).collect();
        let has = |text: &str| {
            let t = text.to_lowercase();
            words.iter().all(|w| t.contains(w.as_str()))
        };
        let world = self.game_ready() && self.mode == Mode::World;
        let searching = !words.is_empty();
        let mut found: Vec<Found> = Vec::new();
        // Coordinates: "x, y, z" or vector3(...).
        let numeric = rest.starts_with("vector3") || rest.chars().all(|c| c.is_ascii_digit() || " ,.-".contains(c));
        if world
            && (prefix == Some(':') || (prefix.is_none() && numeric))
            && let Some(point) = crate::map::parse_point(&rest)
        {
            found.push(Found::Point(point));
        }
        if matches!(prefix, None | Some('>')) {
            found.extend(
                Cmd::ALL
                    .into_iter()
                    .filter(|c| {
                        let i = c.info();
                        has(&format!("{} {} {}", i.menu.label(), i.label, i.tip))
                    })
                    .map(Found::Cmd),
            );
        }
        if prefix.is_none() && searching {
            if world {
                let layers = crate::map::chrome::LAYERS.iter().filter(|l| has(&format!("layer {}", l.name)));
                found.extend(layers.map(|l| Found::Layer(l.mode)));
            }
            let settings = Category::ALL.into_iter().filter(|c| has(&format!("preferences settings {}", c.name())));
            found.extend(settings.map(Found::Setting));
        }
        if world && (prefix == Some('@') || (prefix.is_none() && searching)) {
            let places = self.editor.as_ref().map(|e| e.world.places()).unwrap_or_default();
            let max = if prefix == Some('@') { usize::MAX } else { 6 };
            found.extend(places.into_iter().filter(|(n, _)| has(n)).take(max).map(|(n, p)| Found::Place(n, p)));
        }
        if prefix.is_none() && searching && self.game_ready() {
            found.push(Found::Asset(rest.clone()));
        }

        let (up, down, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
            )
        });
        let p = self.palette.as_mut().unwrap();
        if down {
            p.at = (p.at + 1).min(found.len().saturating_sub(1));
        }
        if up {
            p.at = p.at.saturating_sub(1);
        }
        p.at = p.at.min(found.len().saturating_sub(1));
        let mut chosen = if enter { found.get(p.at).cloned() } else { None };
        let mut close = escape;

        // The rows, read before the window borrows the search.
        let rows: Vec<Row> = found.iter().map(|f| self.row(f)).collect();
        let p = self.palette.as_mut().unwrap();
        let screen = ctx.content_rect();
        let area = egui::Area::new(egui::Id::new("command-search"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, [0.0, theme::H_BAR + 40.0])
            .show(ctx, |ui| {
                crate::ui::popover().inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                    ui.set_width(560.0_f32.min(screen.width() - 40.0));
                    let hint = "Commands, layers, places, settings…  (> commands, @ places, : coordinates)";
                    let field = crate::ui::search(ui, &mut p.query, hint);
                    if std::mem::take(&mut p.fresh) {
                        field.request_focus();
                    }
                    if field.changed() {
                        p.at = 0;
                    }
                    ui.add_space(theme::SP_S);
                    if rows.is_empty() {
                        crate::ui::caption(ui, "Nothing has these words");
                    }
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for (i, row) in rows.iter().enumerate() {
                            let r = crate::ui::palette_row(
                                ui,
                                i == p.at,
                                row.enabled,
                                row.glyph,
                                &row.label,
                                row.note,
                                row.keys,
                            );
                            if i == p.at && (up || down) {
                                r.scroll_to_me(None);
                            }
                            if r.clicked() {
                                chosen = found.get(i).cloned();
                            }
                            if r.hovered() && !row.tip.is_empty() {
                                r.on_hover_text(row.tip);
                            }
                        }
                    });
                });
            });
        // A click outside closes it.
        if ctx.input(|i| i.pointer.any_pressed())
            && let Some(at) = ctx.input(|i| i.pointer.interact_pos())
            && !area.response.rect.contains(at)
        {
            close = true;
        }
        if let Some(f) = chosen {
            if let Found::Cmd(cmd) = f
                && !self.enabled(cmd)
            {
                return;
            }
            self.palette = None;
            self.go(ctx, f);
            return;
        }
        if close {
            self.palette = None;
        }
    }

    /// How a find shows in the list.
    fn row(&self, f: &Found) -> Row {
        let row = |glyph, label: String, note, keys, tip| Row { glyph, label, note, keys, tip, enabled: true };
        match f {
            Found::Cmd(c) => {
                let i = c.info();
                Row { enabled: self.enabled(*c), ..row(i.glyph, self.label(*c), i.menu.label(), i.keys, i.tip) }
            }
            Found::Layer(m) => {
                let l = crate::map::chrome::LAYERS.iter().find(|l| l.mode == *m).expect("a layer");
                row(l.glyph, format!("{} layer", l.name), "Layer", l.key.symbol_or_name(), m.tip())
            }
            Found::Place(name, _) => row(icon::MAP_PIN, name.clone(), "Place", "", "The camera over it"),
            Found::Point(p) => row(
                icon::CROSSHAIR,
                format!("Go to {:.1}, {:.1}, {:.1}", p.x, p.y, p.z),
                "Coordinates",
                "",
                "The camera onto the point",
            ),
            Found::Setting(c) => row(icon::GEAR_SIX, format!("Preferences › {}", c.name()), "Settings", "", ""),
            Found::Asset(text) => {
                row(icon::MAGNIFYING_GLASS, format!("Find “{text}” in Assets"), "Assets", "", "Archetypes by name")
            }
        }
    }

    /// Does what was found: runs the command, shows the layer, the place...
    fn go(&mut self, ctx: &egui::Context, f: Found) {
        match f {
            Found::Cmd(cmd) => self.run(ctx, cmd),
            Found::Layer(m) => {
                self.tools.set_mode(m);
                self.tools.keep_tool();
            }
            Found::Place(_, p) => {
                if let Some(v) = self.world_view() {
                    v.view_place(glam::Vec3::from(p));
                }
            }
            Found::Point(p) => {
                if let Some(v) = self.world_view() {
                    v.look_at(p);
                }
            }
            Found::Setting(c) => self.preferences.show(Some(c)),
            Found::Asset(text) => {
                self.objects.set_search(&text);
                self.show_panel(Panel::Assets);
            }
        }
    }
}

/// What the command search found.
#[derive(Clone, Debug)]
enum Found {
    Cmd(Cmd),
    Layer(crate::map::helpers::Mode),
    Place(String, [f32; 3]),
    Point(glam::Vec3),
    Setting(Category),
    Asset(String),
}

/// A find as a row of the list.
struct Row {
    glyph: &'static str,
    label: String,
    note: &'static str,
    keys: &'static str,
    tip: &'static str,
    enabled: bool,
}

/// The keyboard shortcuts' list (F1): the commands' keys by menu, after
/// the map's and the tools' own.
pub(super) fn command_shortcuts() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    Menu::ALL
        .into_iter()
        .map(|m| {
            let keys = Cmd::of(m)
                .map(|c| c.info())
                .filter(|i| !i.keys.is_empty())
                .map(|i| (i.keys, i.label))
                .collect::<Vec<_>>();
            (m.label(), keys)
        })
        .filter(|(_, keys)| !keys.is_empty())
        .collect()
}
