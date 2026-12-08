//! The window's frame around the documents: the title bar (the menus, the
//! workspace switch, Undo and Redo, Save all and Export), the activity bar,
//! the panels and the status bar.
//!
//! The panels are tabs of the dock, as the documents are: Project, Assets
//! and Game Files on the left and the Outliner over the Inspector on the
//! right at first, they're dragged anywhere in it, or each into a window of
//! its own (its tab's "Open in its own window", or dragged out of the dock),
//! which can go to another screen; closing that window docks it again.

use std::sync::Arc;

use eframe::egui::{self, Id, Margin, RichText, pos2, vec2};
use egui_dock::{DockState, NodeIndex, TabPath, Tree};
use serde::{Deserialize, Serialize};

use super::{Mode, RedForgeApp, Tab};
use crate::blender::BlenderLink;
use crate::browser::BrowserAction;
use crate::commands::{Cmd, Menu};
use crate::game::Game;
use crate::map::chrome;
use crate::theme::{self, icon};
use crate::{tour, ui};

/// The panels around the documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Panel {
    /// The project's files, saving, the RedM export.
    Project,
    /// The game's and the project's archetypes, to place (Objects before).
    Assets,
    /// The game's archives, and the user's folders.
    GameFiles,
    /// The objects of the selection's ymap or interior; an animation's
    /// bones, the pause map's layers.
    Outliner,
    /// What's selected, to edit.
    Inspector,
}

impl Panel {
    pub const ALL: [Panel; 5] = [Panel::Project, Panel::Assets, Panel::GameFiles, Panel::Outliner, Panel::Inspector];

    fn key(self) -> &'static str {
        match self {
            Panel::Project => "Project",
            Panel::Assets => "Assets",
            Panel::GameFiles => "GameFiles",
            Panel::Outliner => "Outliner",
            Panel::Inspector => "Inspector",
        }
    }

    pub(super) fn cmd(self) -> Cmd {
        match self {
            Panel::Project => Cmd::ShowProject,
            Panel::Assets => Cmd::ShowAssets,
            Panel::GameFiles => Cmd::ShowGameFiles,
            Panel::Outliner => Cmd::ShowOutliner,
            Panel::Inspector => Cmd::ShowInspector,
        }
    }

    /// The tour's name for it.
    pub(super) fn tour(self) -> &'static str {
        match self {
            Panel::Project => tour::PROJECT,
            Panel::Assets => tour::OBJECTS,
            Panel::GameFiles => tour::GAME_FILES,
            Panel::Outliner => tour::HIERARCHY,
            Panel::Inspector => tour::PROPERTIES,
        }
    }

    /// On the left at first; the others are on the right.
    pub(super) fn on_left(self) -> bool {
        matches!(self, Panel::Project | Panel::Assets | Panel::GameFiles)
    }
}

/// A panel in a window of its own.
pub(super) struct PanelWindow {
    panel: Panel,
    /// The size and the place it opened with (the place isn't known on
    /// Wayland); the window's builder keeps them, or egui would size it back.
    size: egui::Vec2,
    at: Option<egui::Pos2>,
    /// Where it is now, to open it there next time.
    now: Option<egui::Rect>,
    /// Brought to the front at the next frame.
    focus: bool,
}

/// The status bar's height.
const STATUS: f32 = 28.0;

/// The panels in windows of their own: `Assets:x,y,w,h|GameFiles:w,h`.
const WINDOWS: &str = "UI.PanelWindows";
const WINDOW_SIZE: egui::Vec2 = vec2(380.0, 720.0);

/// The documents with the panels around them, where they are at first:
/// Project, Assets and Game Files on the left, the Outliner over the
/// Inspector on the right.
pub(super) fn with_panels(mut dock: DockState<Tab>) -> DockState<Tab> {
    let surface = dock.main_surface_mut();
    if surface.is_empty() {
        *surface = Tree::new(vec![Tab::Welcome]);
    }
    let left = vec![Tab::Panel(Panel::Project), Tab::Panel(Panel::Assets), Tab::Panel(Panel::GameFiles)];
    let [documents, _] = surface.split_left(NodeIndex::root(), 0.23, left);
    let [_, outliner] = surface.split_right(documents, 0.69, vec![Tab::Panel(Panel::Outliner)]);
    surface.split_below(outliner, 0.42, vec![Tab::Panel(Panel::Inspector)]);
    dock
}

impl RedForgeApp {
    /// The panels in windows of their own last time (but while testing,
    /// unless `REDFORGE_SESSION=1`).
    pub(super) fn restore_windows(&mut self) {
        if !self.keeps_session() {
            return;
        }
        let Some(kept) = self.settings.get(WINDOWS).map(str::to_owned) else { return };
        for item in kept.split('|') {
            let Some((key, numbers)) = item.split_once(':') else { continue };
            let Some(panel) = Panel::ALL.into_iter().find(|p| p.key() == key) else { continue };
            let n: Vec<f32> = numbers.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            let rect = match n[..] {
                [x, y, w, h] => Some(egui::Rect::from_min_size(pos2(x, y), vec2(w, h))),
                _ => None,
            };
            let size = match n[..] {
                [_, _, w, h] | [w, h] => vec2(w, h),
                _ => WINDOW_SIZE,
            };
            self.detach_panel(panel, None);
            if let Some(w) = self.windows.iter_mut().find(|w| w.panel == panel) {
                w.size = size.max(vec2(260.0, 240.0));
                w.at = rect.map(|r| r.min);
                w.focus = false;
            }
        }
    }

    /// Keeps the panels' windows in the settings (once a drag is over: the
    /// file is written when something changed).
    pub(super) fn remember_windows(&mut self, ctx: &egui::Context) {
        if !self.keeps_session() || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let kept: Vec<String> = self
            .windows
            .iter()
            .map(|w| {
                let size = w.now.map_or(w.size, |r| r.size());
                match w.now.map(|r| r.min).or(w.at) {
                    Some(p) => format!("{}:{:.0},{:.0},{:.0},{:.0}", w.panel.key(), p.x, p.y, size.x, size.y),
                    None => format!("{}:{:.0},{:.0}", w.panel.key(), size.x, size.y),
                }
            })
            .collect();
        self.settings.set(WINDOWS, kept.join("|"));
    }

    /// View > Reset layout's panels: none in a window (the dock has them all
    /// again).
    pub(super) fn reset_panels(&mut self) {
        self.windows.clear();
    }

    /// Where a panel's tab is in the dock, if it's there.
    fn panel_tab(&self, panel: Panel) -> Option<TabPath> {
        self.dock.find_tab_from(|t| matches!(t, Tab::Panel(p) if *p == panel))
    }

    /// Whether a panel shows: the tab in front in its place of the dock, or
    /// in a window.
    pub(super) fn panel_shown(&self, panel: Panel) -> bool {
        self.windows.iter().any(|w| w.panel == panel)
            || self
                .panel_tab(panel)
                .is_some_and(|path| self.dock.leaf(path.node_path()).is_ok_and(|leaf| leaf.active == path.tab))
    }

    /// The activity bar's buttons and View's panels: a panel showing in the
    /// dock closes; one behind another comes to the front, one closed comes
    /// back where it goes; one in a window comes to the front.
    pub(super) fn toggle_panel(&mut self, panel: Panel) {
        let in_front = !self.windows.iter().any(|w| w.panel == panel) && self.panel_shown(panel);
        match self.panel_tab(panel) {
            Some(path) if in_front => {
                self.dock.remove_tab(path);
            }
            _ => self.show_panel(panel),
        }
    }

    /// Brings a panel up (the tour, dropped files, the tests): in its window,
    /// or in front in the dock, docked where it goes if it was closed.
    pub(super) fn show_panel(&mut self, panel: Panel) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.panel == panel) {
            w.focus = true;
            return;
        }
        if self.panel_tab(panel).is_none() {
            self.dock_panel(panel);
        }
        if let Some(path) = self.panel_tab(panel) {
            let _ = self.dock.set_active_tab(path);
        }
    }

    /// A panel back in the dock: with another panel of its side, or on its
    /// side of everything (the Outliner over the Inspector).
    fn dock_panel(&mut self, panel: Panel) {
        let tab = Tab::Panel(panel);
        let mate = |t: &Tab| matches!(t, Tab::Panel(p) if *p != panel && p.on_left() == panel.on_left());
        let surface = self.dock.main_surface_mut();
        if surface.is_empty() {
            *surface = Tree::new(vec![tab]);
            return;
        }
        let near = surface.find_tab_from(mate).map(|(node, _)| node);
        match (near, panel) {
            (Some(node), Panel::Outliner) => {
                surface.split_above(node, 0.42, vec![tab]);
            }
            (Some(node), Panel::Inspector) => {
                surface.split_below(node, 0.42, vec![tab]);
            }
            (Some(node), _) => {
                if let Some(leaf) = surface[node].get_leaf_mut() {
                    leaf.append_tab(tab);
                }
            }
            (None, p) if p.on_left() => {
                surface.split_left(NodeIndex::root(), 0.23, vec![tab]);
            }
            (None, _) => {
                surface.split_right(NodeIndex::root(), 0.77, vec![tab]);
            }
        }
    }

    /// A panel into a window of its own (out of the dock), `rect` where it
    /// was on the screen when known.
    pub(super) fn detach_panel(&mut self, panel: Panel, rect: Option<egui::Rect>) {
        if let Some(path) = self.panel_tab(panel) {
            self.dock.remove_tab(path);
        }
        if self.windows.iter().any(|w| w.panel == panel) {
            return;
        }
        let size = rect.filter(|r| r.is_positive()).map_or(WINDOW_SIZE, |r| r.size().max(vec2(320.0, 420.0)));
        let at = rect.filter(|r| r.is_positive()).map(|r| r.min);
        self.windows.push(PanelWindow { panel, size, at, now: None, focus: true });
    }

    /// A panel's window closed: the panel back in the dock, in front.
    fn attach_panel(&mut self, panel: Panel) {
        self.windows.retain(|w| w.panel != panel);
        self.show_panel(panel);
    }

    /// Panels dragged out of the dock, or "Open in its own window": into
    /// windows of their own, where egui_dock's window was.
    pub(super) fn windows_from_dock(&mut self, ctx: &egui::Context) {
        let origin = ctx.input(|i| i.viewport().inner_rect).map(|r| r.min.to_vec2());
        let floating: Vec<(Panel, TabPath)> = self
            .dock
            .iter_all_tabs()
            .filter(|(path, _)| !path.surface.is_main())
            .filter_map(|(path, t)| match t {
                Tab::Panel(p) => Some((*p, path)),
                _ => None,
            })
            .collect();
        for (panel, path) in floating {
            let state = self.dock.get_window_state(path.surface);
            if state.is_some_and(|s| s.dragged()) {
                continue;
            }
            let rect = state.map(|s| s.rect()).filter(|r| r.is_positive());
            let on_screen = rect.zip(origin).map(|(r, o)| r.translate(o));
            self.detach_panel(panel, on_screen.or(rect.map(|r| egui::Rect::from_min_size(pos2(0.0, 0.0), r.size()))));
            if on_screen.is_none()
                && let Some(w) = self.windows.iter_mut().find(|w| w.panel == panel)
            {
                w.at = None;
            }
        }
    }

    /// The panels' windows; a window closed docks its panel again.
    pub(super) fn panel_windows(&mut self, ctx: &egui::Context, game: &Arc<Game>) -> Option<BrowserAction> {
        let mut action = None;
        let mut closed = Vec::new();
        for i in 0..self.windows.len() {
            let w = &mut self.windows[i];
            let (panel, size, at) = (w.panel, w.size, w.at);
            let focus = std::mem::take(&mut w.focus);
            let id = egui::ViewportId::from_hash_of(("panel-window", panel));
            let mut builder = egui::ViewportBuilder::default()
                .with_title(format!("{} – RedForge", self.panel_title(panel)))
                .with_app_id(self.app_id.clone())
                .with_icon(self.window_icon.clone())
                .with_inner_size(size)
                .with_min_inner_size([260.0, 240.0]);
            if let Some(p) = at {
                builder = builder.with_position(p);
            }
            if focus {
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            }
            let (close, now, act) = ctx.show_viewport_immediate(id, builder, |ui, class| {
                let mut act = None;
                if class == egui::ViewportClass::EmbeddedWindow {
                    act = self.panel_ui(ui, panel, game);
                } else {
                    let frame = egui::Frame::new().fill(theme::PANEL).inner_margin(Margin::same(10));
                    egui::CentralPanel::default().frame(frame).show(ui, |ui| {
                        act = self.panel_ui(ui, panel, game);
                    });
                    // The commands' keys work from the panel's window too.
                    self.command_keys(&ui.ctx().clone());
                }
                let (close, now) = ui.ctx().input(|i| (i.viewport().close_requested(), i.viewport().outer_rect));
                (close, now, act)
            });
            if let Some(w) = self.windows.get_mut(i) {
                w.now = now.or(w.now);
            }
            action = action.or(act);
            if close {
                closed.push(panel);
            }
        }
        for panel in closed {
            self.attach_panel(panel);
        }
        action
    }

    /// A panel's title: the Outliner's says what it lists.
    pub(super) fn panel_title(&self, panel: Panel) -> &'static str {
        match panel {
            Panel::Outliner if self.mode == Mode::Animation && self.anim_front().is_some() => "Bones",
            Panel::Outliner if self.pause.active => "Map layers",
            p => p.cmd().info().label,
        }
    }

    /// A panel's contents (in its place in the dock, or in its window);
    /// what Game Files asked to open comes back.
    pub(super) fn panel_ui(&mut self, ui: &mut egui::Ui, panel: Panel, game: &Arc<Game>) -> Option<BrowserAction> {
        let mut action = None;
        match panel {
            Panel::Project => {
                if let Some(ed) = self.editor.as_mut() {
                    self.project_pane.ui(ui, ed, &mut self.settings);
                }
            }
            Panel::Assets => self.objects.ui(ui, &self.gpu, game, &mut self.tools),
            Panel::GameFiles => action = self.browser.ui(ui, game, &mut self.settings),
            Panel::Outliner => self.outliner_ui(ui),
            Panel::Inspector => self.inspector_ui(ui),
        }
        action
    }

    /// The Outliner: the objects of the selection's ymap or interior, the
    /// pause map's layers, or the animation's bones.
    fn outliner_ui(&mut self, ui: &mut egui::Ui) {
        if self.mode == Mode::Animation
            && let Some(v) = super::anim_front_mut(&mut self.dock, self.anim_focus.as_deref())
        {
            v.bones_ui(ui);
            return;
        }
        let Some(ed) = self.editor.as_mut() else { return };
        if self.pause.active {
            self.map_layers.ui(ui, &mut self.pause, ed);
        } else {
            if let Some(node) = self.project_pane.picked_map.take() {
                self.hierarchy.show_map(node, ed);
            }
            self.hierarchy.ui(ui, ed, &mut self.tools);
        }
    }

    /// The Inspector: the selection's properties (the pause map's, or the
    /// animation's bone).
    fn inspector_ui(&mut self, ui: &mut egui::Ui) {
        if self.mode == Mode::Animation
            && let Some(v) = super::anim_front_mut(&mut self.dock, self.anim_focus.as_deref())
        {
            v.inspector_ui(ui);
            return;
        }
        match self.editor.as_mut() {
            Some(ed) if self.pause.active => {
                egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                    crate::pausemap::inspector::ui(ui, &mut self.pause, ed, &mut self.settings);
                });
            }
            Some(ed) => self.properties.ui(ui, ed, Some(&mut self.tools)),
            None => {}
        }
    }

    /// `REDFORGE_SHOW_TAB=<title>` for the screenshots: the panel by its name
    /// (and its name before the new layout).
    pub(super) fn show_named(&mut self, title: &str) {
        match title {
            "Project" => self.show_panel(Panel::Project),
            "Assets" | "Objects" => self.show_panel(Panel::Assets),
            "Game Files" => self.show_panel(Panel::GameFiles),
            "Outliner" | "Hierarchy" => self.show_panel(Panel::Outliner),
            "Inspector" | "Properties" => self.show_panel(Panel::Inspector),
            "Export" => self.project_pane.export_open = true,
            t if t.starts_with("Window:") => {
                let name = &t["Window:".len()..];
                match Panel::ALL.into_iter().find(|p| p.key().eq_ignore_ascii_case(name.trim())) {
                    Some(p) => self.detach_panel(p, None),
                    None => log::warn!("REDFORGE_SHOW_TAB: no panel {name}"),
                }
            }
            t if t.starts_with("Search") => {
                self.palette = Some(super::commands::Palette::with(t.split_once(':').map_or("", |(_, q)| q)));
            }
            t if t.starts_with("Preferences") => {
                let category = t.split_once(':').and_then(|(_, c)| {
                    super::preferences::Category::ALL.into_iter().find(|x| x.name().eq_ignore_ascii_case(c.trim()))
                });
                self.preferences.show(category);
            }
            _ => log::warn!("REDFORGE_SHOW_TAB: no panel {title}"),
        }
    }

    /// The tour's step's panel, shown when the step changes.
    pub(super) fn show_tour_target(&mut self) {
        let target = self.tour.target();
        if target == self.tour_shown {
            return;
        }
        self.tour_shown = target;
        let panels: Vec<Panel> = match target {
            Some(tour::HIERARCHY) => vec![Panel::Outliner, Panel::Inspector],
            Some(t) => Panel::ALL.into_iter().filter(|p| p.tour() == t).collect(),
            None => Vec::new(),
        };
        for p in panels {
            self.show_panel(p);
        }
    }

    // ------------------------------------------------------------ title bar

    /// The title bar: the icon and the menus, the workspace switch in the
    /// middle, and at the right the command search, Undo and Redo, Save all
    /// (with how many files aren't saved) and Export.
    pub(super) fn title_bar(&mut self, ui: &mut egui::Ui) {
        let ready = self.game_ready() && self.editor.is_some();
        let frame = egui::Frame::new().fill(theme::BG).inner_margin(Margin::symmetric(8, 6));
        egui::Panel::top("title-bar").exact_size(theme::H_BAR).show_separator_line(false).frame(frame).show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.add(egui::Image::new(&self.icon).fit_to_exact_size(egui::vec2(18.0, 18.0)));
                ui.add_space(4.0);
                for menu in Menu::ALL {
                    // Before the game's loaded, only what can run then.
                    if !ready && matches!(menu, Menu::Edit | Menu::Selection | Menu::View) {
                        continue;
                    }
                    ui.menu_button(menu.label(), |ui| self.menu(ui, menu));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ready {
                        self.title_actions(ui);
                    }
                    self.update.badge(ui);
                });
            });
        });
        if ready {
            self.workspace_switch(ui.ctx());
        }
    }

    /// The title bar's buttons, right to left.
    fn title_actions(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut run = None;
        let tip = |c: Cmd| format!("{} ({})", c.info().tip, c.info().keys);
        let export = ui.add_enabled_ui(self.enabled(Cmd::Export), |ui| ui::primary(ui, icon::EXPORT, "Export")).inner;
        if export.on_hover_text(tip(Cmd::Export)).on_disabled_hover_text("Make or open a project first").clicked() {
            run = Some(Cmd::Export);
        }
        let unsaved = self.editor.as_ref().map_or(0, |e| e.project_entries().iter().filter(|e| e.dirty).count());
        let save = ui
            .add_enabled_ui(self.enabled(Cmd::SaveAll), |ui| {
                ui::button_count(ui, icon::FLOPPY_DISK, "Save all", unsaved)
            })
            .inner;
        let save_tip = match unsaved {
            0 => "Nothing to save (Ctrl+S)".to_owned(),
            1 => "1 file has changes (Ctrl+S)".to_owned(),
            n => format!("{n} files have changes (Ctrl+S)"),
        };
        if save.on_hover_text(save_tip).clicked() {
            run = Some(Cmd::SaveAll);
        }
        ui.add_space(4.0);
        for cmd in [Cmd::Redo, Cmd::Undo] {
            let label = format!("{} ({})", self.label(cmd), cmd.info().keys);
            let b = ui.add_enabled_ui(self.enabled(cmd), |ui| ui::icon_button(ui, cmd.info().glyph, &label)).inner;
            if b.clicked() {
                run = Some(cmd);
            }
        }
        ui.add_space(4.0);
        let search = ui::search_button(ui, "Search", "Ctrl K", 190.0).on_hover_text(Cmd::Search.info().tip);
        if search.clicked() {
            run = Some(Cmd::Search);
        }
        if let Some(cmd) = run {
            self.run(&ctx, cmd);
        }
    }

    /// The switch between the workspaces, in the middle of the title bar:
    /// clicking the one in use opens it again when its document was closed.
    fn workspace_switch(&mut self, ctx: &egui::Context) {
        let mode = self.current_mode();
        let at = [0.0, (theme::H_BAR - theme::H_FIELD) / 2.0];
        let picked = egui::Area::new(Id::new("workspace-switch"))
            .anchor(egui::Align2::CENTER_TOP, at)
            .show(ctx, |ui| {
                ui::segmented_pick(
                    ui,
                    mode,
                    &[
                        (Mode::World, icon::MAP_TRIFOLD, "Map editor"),
                        (Mode::PauseMap, icon::MAP_PIN_AREA, "Pause map"),
                        (Mode::Animation, icon::PERSON_ARMS_SPREAD, "Animation"),
                    ],
                )
            })
            .inner;
        if let Some(m) = picked {
            self.switch_mode(ctx, m);
        }
    }

    // ------------------------------------------------------------ left

    /// The activity bar, on the far left: a button for each panel (the right
    /// side's after a line); a right click puts it in the dock, in a window
    /// of its own, or closes it.
    pub(super) fn activity_bar(&mut self, ui: &mut egui::Ui) {
        let gap = theme::GAP;
        let frame =
            egui::Frame::new().fill(theme::BG).inner_margin(Margin { left: 8, right: 4, top: gap, bottom: gap });
        let (mut toggled, mut moved) = (None, None);
        egui::Panel::left("activity-bar").exact_size(48.0).show_separator_line(false).frame(frame).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = theme::SP_XS;
            for panel in Panel::ALL {
                if panel == Panel::Outliner {
                    ui.add_space(theme::SP_XS);
                    let (line, _) = ui.allocate_exact_size(vec2(36.0, 1.0), egui::Sense::hover());
                    ui.painter().rect_filled(line.shrink2(vec2(8.0, 0.0)), 0.0, theme::LINE);
                    ui.add_space(theme::SP_XS);
                }
                let info = panel.cmd().info();
                let tip = format!("{}: {}\nRight click: in the dock or in a window of its own", info.label, info.tip);
                let r = ui::activity(ui, self.panel_shown(panel), info.glyph, &tip);
                if r.clicked() {
                    toggled = Some(panel);
                }
                r.context_menu(|ui| {
                    let windowed = self.windows.iter().any(|w| w.panel == panel);
                    let docked = self.panel_tab(panel).is_some();
                    if ui::menu_toggle(ui, true, docked, "In the dock", "").clicked() {
                        moved = Some((panel, Some(false)));
                        ui.close();
                    }
                    if ui::menu_toggle(ui, true, windowed, "In its own window", "").clicked() {
                        moved = Some((panel, Some(true)));
                        ui.close();
                    }
                    ui::separator(ui);
                    if ui::menu_item(ui, docked || windowed, "Close", "").clicked() {
                        moved = Some((panel, None));
                        ui.close();
                    }
                });
            }
        });
        if let Some(panel) = toggled {
            self.toggle_panel(panel);
        }
        match moved {
            Some((panel, Some(true))) => self.detach_panel(panel, None),
            Some((panel, Some(false))) => self.attach_panel(panel),
            Some((panel, None)) => {
                self.windows.retain(|w| w.panel != panel);
                if let Some(path) = self.panel_tab(panel) {
                    self.dock.remove_tab(path);
                }
            }
            None => {}
        }
    }

    // ------------------------------------------------------------ status bar

    /// The status bar: what's selected, the layer and the tool, where new
    /// things go, the snaps and the export at the left; Blender, the camera,
    /// the messages and the version at the right.
    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui, game: Option<&Arc<Game>>) {
        let frame = egui::Frame::new().fill(theme::BG).inner_margin(Margin::symmetric(12, 0));
        let small = |t: String| RichText::new(t).size(theme::SIZE - 2.0).color(theme::WEAK);
        let mut into_button = None;
        let world = self.dock.iter_all_tabs().any(|(_, t)| matches!(t, Tab::Map(v) if v.is_world()));
        egui::Panel::bottom("status-bar").exact_size(STATUS).show_separator_line(false).frame(frame).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SP_L;
                if let Some(ed) = self.editor.as_ref().filter(|_| game.is_some()) {
                    // The selection of the workspace in front (an animation's is its own).
                    let n = match self.mode {
                        Mode::World if !world => None,
                        // A layer of helpers: its polygons, volumes, lights...
                        Mode::World if self.tools.mode != crate::map::helpers::Mode::Entity => {
                            Some(self.tools.helper_selection.len())
                        }
                        Mode::World => Some(ed.selection().len()),
                        Mode::PauseMap => Some(self.pause.selection.len()),
                        Mode::Animation => None,
                    };
                    let selected = match n {
                        Some(0) => "Nothing selected".to_owned(),
                        Some(n) => format!("{n} selected"),
                        None => String::new(),
                    };
                    if !selected.is_empty() {
                        ui.label(small(format!("{}  {selected}", icon::SELECTION)));
                    }
                    if self.mode == Mode::World && world {
                        let layer = chrome::layer_name(self.tools.mode);
                        ui.label(small(format!("{layer} · {}", chrome::tool_label(&self.tools))))
                            .on_hover_text("The layer edited, and the tool");
                        // Where new things go: the objects' layer's (placed, pasted, painted).
                        let objects = self.tools.mode == crate::map::helpers::Mode::Entity;
                        let (text, colour) = match ed.place_destination() {
                            Some((name, false)) => (format!("{}  Into {name}.ymap", icon::PUSH_PIN), theme::WEAK),
                            Some((name, true)) => (format!("{}  Into {name}", icon::PUSH_PIN), theme::WEAK),
                            None => (format!("{}  No ymap chosen", icon::PUSH_PIN), theme::WARN_TEXT),
                        };
                        let into = egui::Button::new(RichText::new(text).size(theme::SIZE - 2.0).color(colour))
                            .fill(egui::Color32::TRANSPARENT)
                            .corner_radius(ui::radius(theme::R_CONTROL))
                            .min_size(egui::vec2(0.0, STATUS - 6.0));
                        if objects {
                            let tip = "Where new and pasted objects go: click to choose";
                            into_button = Some(ui.add(into).on_hover_text(tip));
                        }
                        let snap = match (self.tools.snap_move, self.tools.snap_angle) {
                            (m, a) if m <= 0.0 && a <= 0.0 => "Snap off".to_owned(),
                            (m, a) if a <= 0.0 => format!("Snap {m} m"),
                            (m, a) if m <= 0.0 => format!("Snap {a}°"),
                            (m, a) => format!("Snap {m} m · {a}°"),
                        };
                        ui.label(small(snap));
                    }
                }
                if self.project_pane.is_exporting() || self.export.is_some() {
                    ui.add(egui::Spinner::new().size(12.0).color(theme::ACCENT));
                    ui.label(small("Exporting…".into()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let version = concat!("v", env!("CARGO_PKG_VERSION"));
                    let about = match game {
                        Some(g) => format!(
                            "RedForge {}\n{} files in {} archives\n{}",
                            env!("CARGO_PKG_VERSION"),
                            g.fs.file_count(),
                            g.fs.archives.len(),
                            g.folder.display()
                        ),
                        None => format!("RedForge {}", env!("CARGO_PKG_VERSION")),
                    };
                    ui.label(small(version.into())).on_hover_text(about);
                    self.bell(ui);
                    let camera = self.dock.iter_all_tabs().find_map(|(_, t)| match t {
                        Tab::Map(v) if v.is_world() => Some(v.state().position),
                        _ => None,
                    });
                    if let Some(p) = camera {
                        ui.label(small(format!("{:.0}, {:.0}, {:.0}", p.x, p.y, p.z)))
                            .on_hover_text("Where the camera is (x, y, z)");
                    }
                    if self.blender.as_ref().is_some_and(BlenderLink::connected) {
                        ui.label(RichText::new("Blender").size(theme::SIZE - 2.0).color(theme::OK))
                            .on_hover_text("The Blender add-on is connected");
                        ui::dot(ui, theme::OK);
                    }
                });
            });
        });
        if let (Some(button), Some(ed)) = (into_button, self.editor.as_mut()) {
            chrome::into_popover(&button, ed, egui::RectAlign::TOP_START);
        }
    }

    /// The bell, with how many messages came since they were looked at; a
    /// click lists this session's.
    fn bell(&mut self, ui: &mut egui::Ui) {
        let unread = self.tools.unread;
        let colour = if unread > 0 { theme::ACCENT } else { theme::WEAK };
        let text = match unread {
            0 => icon::BELL.to_owned(),
            n => format!("{}  {n}", icon::BELL),
        };
        let bell = ui.add(
            egui::Button::new(RichText::new(text).size(theme::SIZE - 1.0).color(colour))
                .fill(egui::Color32::TRANSPARENT)
                .corner_radius(ui::radius(theme::R_CONTROL))
                .min_size(egui::vec2(24.0, STATUS - 6.0)),
        );
        let bell = bell.on_hover_text("Messages");
        let popup = egui::Popup::from_toggle_button_response(&bell)
            .frame(ui::popover())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::TOP_END);
        let shown = popup.show(|ui| {
            ui.set_width(420.0);
            ui::panel_header(ui, "Messages", |ui| {
                if !self.tools.history.is_empty() && ui::small(ui, "Clear").clicked() {
                    self.tools.history.clear();
                }
            });
            if self.tools.history.is_empty() {
                ui::caption(ui, "Nothing yet: what the actions did, and what went wrong, shows here.");
                return;
            }
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for t in self.tools.history.iter().rev() {
                    let (glyph, colour) = match t.error {
                        true => (icon::WARNING_CIRCLE, theme::BAD),
                        false => (icon::CHECK_CIRCLE, theme::OK),
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(glyph).color(colour));
                        ui.add(egui::Label::new(&t.text).wrap());
                    });
                    ui.label(RichText::new(ago(t.at.elapsed())).small().color(theme::WEAK));
                    ui.add_space(theme::SP_XS);
                }
            });
        });
        if shown.is_some() {
            self.tools.unread = 0;
        }
    }
}

/// How long ago, in words.
fn ago(d: std::time::Duration) -> String {
    match d.as_secs() {
        0..=9 => "just now".into(),
        s @ 10..=59 => format!("{s} s ago"),
        s @ 60..=3599 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}
