use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use eframe::egui;
use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
use rf_editor::Editor;
use rf_render::{GpuContext, Renderer, TexturePreview};

use crate::blender::BlenderLink;
use crate::browser::{Browser, BrowserAction};
use crate::game::{Game, LoadMessage, find_installs, is_game_folder, start_loading};
use crate::hierarchy::Hierarchy;
use crate::map::MapView;
use crate::map::tools::Tools;
use crate::objects::Objects;
use crate::project_pane::{Ask, ProjectPane};
use crate::properties::Properties;
use crate::settings::{GAME_FOLDER, Settings};
use crate::theme::{self, icon};
use crate::tour::{self, Tour, TourEvent};
use crate::viewers::Gpu;
use crate::viewers::anim::AnimViewer;
use crate::viewers::anim_editor::AnimEditor;
use crate::viewers::hex::HexViewer;
use crate::viewers::model::ModelViewer;
use crate::viewers::text::TextViewer;
use crate::viewers::texture::TextureViewer;

enum GameState {
    /// Asking for the game folder.
    NoFolder {
        input: String,
        error: Option<String>,
        /// Where the launchers installed the game.
        found: Vec<(PathBuf, &'static str)>,
        /// The game open before (File > Game folder…), to go back to.
        previous: Option<Arc<Game>>,
    },
    Loading {
        rx: Receiver<LoadMessage>,
        status: String,
        started: Instant,
    },
    Ready(Arc<Game>),
}

impl GameState {
    /// Asking for the game folder: `input` to start with, or the first
    /// install found.
    fn ask(input: String, error: Option<String>, previous: Option<Arc<Game>>) -> Self {
        let found = find_installs();
        let input = match (input.is_empty(), found.first()) {
            (true, Some((dir, _))) => dir.display().to_string(),
            _ => input,
        };
        GameState::NoFolder { input, error, found, previous }
    }
}

pub enum Tab {
    Welcome,
    Model(Box<ModelViewer>),
    /// A clip dictionary's clips played on a ped.
    Anim(Box<AnimViewer>),
    /// An animation being made: a ped posed at frames.
    AnimEdit(Box<AnimEditor>),
    Texture(Box<TextureViewer>),
    Text(Box<TextViewer>),
    Hex(Box<HexViewer>),
    Map(Box<MapView>),
    /// The selection's properties.
    Properties,
    /// The project's files, saving, the RedM export.
    Project,
    /// The objects of the selection's ymap or interior.
    Hierarchy,
    /// The game's archives.
    GameFiles,
    /// The game's archetypes, to choose the one to place.
    Objects,
    /// The pause map and minimap, and what's drawn on them.
    PauseMap,
    /// The pause map's layers.
    MapLayers,
}

impl Tab {
    /// The panes beside the map, which share a leaf of the dock.
    fn is_side(&self) -> bool {
        matches!(self, Tab::Properties | Tab::Objects)
    }
}

/// For testing without anyone at the screen: opens a file, takes a screenshot
/// of the window and quits (`REDFORGE_OPEN=<path> REDFORGE_SCREENSHOT=<png>`).
///
/// `REDFORGE_OPEN` can also be `welcome` (nothing opened), `folder` (the game
/// folder's dialog), `world`, `world:<place>` or
/// `world:x,y,z[,yaw,pitch]` for the world map, and
/// `REDFORGE_SCREENSHOT_DELAY` sets the seconds to wait (6 by default), and
/// `REDFORGE_SELECT_CENTRE=1` selects what's in the middle of the world map
/// two seconds before, with the Move tool; `REDFORGE_TEST_DRAG=1` then drags
/// the gizmo's X arrow 100 pixels with made-up mouse events and logs what
/// happened (`=copy`: with Shift, dragging copies). `REDFORGE_OBJECTS_SEARCH=<text>` shows the Objects pane beside
/// the world map with that search, and chooses the first object shown.
/// `REDFORGE_TEST_QUIT=1` closes the window a second and a half before, to
/// see the question about unsaved changes; `REDFORGE_TEST_KEY=<key>` (`F1`,
/// `ctrl+d`...) presses a key a second before; `REDFORGE_TEST_HOVER=x,y`
/// keeps the mouse at that point of the window (fractions of its size) for
/// the last two seconds. `REDFORGE_TEST_GESTURES` plays clicks, drags and
/// keys over the last ten seconds (see [`test_gestures`]) and logs the undo
/// steps they made.
struct AutoShot {
    open: String,
    out: PathBuf,
    delay: f32,
    select_centre: bool,
    /// `REDFORGE_TEST_BLENDER=<seconds>`: Edit in Blender on what's selected
    /// in the middle, then that much longer before the screenshot.
    blender_test: Option<f32>,
    drag_test: Option<DragTest>,
    /// Whether to close the window before the screenshot, and if it was.
    quit_test: Option<bool>,
    /// A key to press before the screenshot, and how far its press got.
    key_test: Option<(egui::Key, egui::Modifiers, u8)>,
    /// A second screenshot half a second after the first
    /// (`REDFORGE_SCREENSHOT_AGAIN=<png>`), to see what changes between
    /// frames of a still view (flickering); or after
    /// `REDFORGE_SCREENSHOT_AGAIN_DELAY` seconds.
    again: Option<PathBuf>,
    tab_shown: bool,
    objects_search: Option<String>,
    /// `REDFORGE_TEST_GESTURES`, and its frames once the window's size is
    /// known.
    gestures: Option<(String, Option<std::collections::VecDeque<Vec<egui::Event>>>)>,
    opened: Option<Instant>,
    requested: bool,
}

/// A frame's events each for `;`-separated steps at fractions of the
/// window: `move:x,y`, `click:x,y`, `sclick:x,y` (with Shift),
/// `drag:x,y>x,y`, `hold:x,y>x,y` (a drag not let go), `key:<name>` and
/// `ckey:<name>` (with Ctrl), with a pause after each (no double clicks).
fn test_gestures(spec: &str, r: egui::Rect) -> std::collections::VecDeque<Vec<egui::Event>> {
    use egui::{Event, Modifiers, PointerButton};
    let at = |s: &str| -> Option<egui::Pos2> {
        let v: Vec<f32> = s.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        (v.len() == 2).then(|| r.min + egui::vec2(r.width() * v[0], r.height() * v[1]))
    };
    let button =
        |pos, pressed, modifiers| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers };
    let mut frames = std::collections::VecDeque::new();
    for step in spec.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let (kind, arg) = step.split_once(':').unwrap_or((step, ""));
        match kind {
            "move" if at(arg).is_some() => frames.push_back(vec![Event::PointerMoved(at(arg).unwrap())]),
            "click" | "sclick" if at(arg).is_some() => {
                let (p, m) = (at(arg).unwrap(), if kind == "sclick" { Modifiers::SHIFT } else { Modifiers::NONE });
                frames.push_back(vec![Event::ModifiersChanged(m), Event::PointerMoved(p)]);
                frames.push_back(vec![button(p, true, m)]);
                frames.push_back(vec![button(p, false, m)]);
                frames.push_back(vec![Event::ModifiersChanged(Modifiers::NONE)]);
            }
            "drag" | "hold" if arg.split_once('>').is_some_and(|(a, b)| at(a).is_some() && at(b).is_some()) => {
                let (a, b) = arg.split_once('>').map(|(a, b)| (at(a).unwrap(), at(b).unwrap())).unwrap();
                frames.push_back(vec![Event::PointerMoved(a)]);
                frames.push_back(vec![button(a, true, Modifiers::NONE)]);
                for k in 1..=8 {
                    frames.push_back(vec![Event::PointerMoved(a + (b - a) * (k as f32 / 8.0))]);
                }
                if kind == "drag" {
                    frames.push_back(vec![button(b, false, Modifiers::NONE)]);
                }
            }
            "key" | "ckey" if egui::Key::from_name(arg).is_some() => {
                let key = egui::Key::from_name(arg).unwrap();
                let modifiers = if kind == "ckey" { Modifiers::CTRL | Modifiers::COMMAND } else { Modifiers::NONE };
                frames.push_back(vec![Event::ModifiersChanged(modifiers)]);
                for pressed in [true, false] {
                    frames.push_back(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
                }
                frames.push_back(vec![Event::ModifiersChanged(Modifiers::NONE)]);
            }
            _ => log::warn!("REDFORGE_TEST_GESTURES: what's {step:?}?"),
        }
        frames.extend(std::iter::repeat_with(Vec::new).take(20));
    }
    frames
}

/// Points a world map at a place (`Valentine`) or a camera (`x,y,z[,yaw,pitch]`),
/// with or without a leading `:` (as `AutoShot`'s `world:<target>` has it);
/// false when there's no such place.
fn aim(v: &mut MapView, editor: &Editor, target: &str) -> bool {
    let at = target.strip_prefix(':').unwrap_or(target).trim();
    if at.is_empty() {
        return true;
    }
    let numbers: Vec<f32> = at.split(',').filter_map(|n| n.trim().parse().ok()).collect();
    if numbers.len() >= 3 {
        let (yaw, pitch) = (numbers.get(3).copied().unwrap_or(0.0), numbers.get(4).copied().unwrap_or(-0.3));
        v.set_camera(glam::Vec3::new(numbers[0], numbers[1], numbers[2]), yaw, pitch);
        return true;
    }
    let Some((_, p)) = editor.world.places().into_iter().find(|(n, _)| n.eq_ignore_ascii_case(at)) else {
        return false;
    };
    v.view_place(p.into());
    true
}

/// RedForge's editors, switched between in the menu bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    World,
    PauseMap,
    Animation,
}

/// A tab's kind and file, to find it open already.
fn tab_key(t: &Tab) -> Option<(&'static str, &str)> {
    Some(match t {
        Tab::Model(v) => ("model", v.path.as_str()),
        Tab::Anim(v) => ("anim", v.path.as_str()),
        Tab::AnimEdit(v) => ("anim-edit", v.path.as_str()),
        Tab::Texture(v) => ("texture", v.path.as_str()),
        Tab::Text(v) => ("text", v.path.as_str()),
        Tab::Hex(v) => ("hex", v.path.as_str()),
        Tab::Map(v) => ("map", v.path.as_str()),
        _ => return None,
    })
}

pub struct RedForgeApp {
    auto: Option<AutoShot>,
    settings: Settings,
    gpu: Gpu,
    game: GameState,
    dock: DockState<Tab>,
    browser: Browser,
    /// The world being edited, from when the game is loaded.
    editor: Option<Editor>,
    tools: Tools,
    properties: Properties,
    project_pane: ProjectPane,
    hierarchy: Hierarchy,
    /// The pause map's selection, tools and view, and its layers pane.
    pause: crate::pausemap::PauseMap,
    map_layers: crate::pausemap::layers::Layers,
    /// The Blender add-on's link, from when the game is loaded.
    blender: Option<BlenderLink>,
    /// Game files or the selection's models being exported.
    export: Option<crate::export::Job>,
    objects: Objects,
    /// The loading screen, while the game loads and as it fades away.
    loading: Option<crate::loading::LoadingScreen>,
    /// The tour of the panels, and where each panel was drawn last frame.
    tour: Tour,
    panel_rects: HashMap<&'static str, egui::Rect>,
    /// The app's icon, for the welcome page.
    icon: egui::TextureHandle,
    /// A project to open once the game is loaded: from the command line,
    /// another RedForge, or dropped on the window.
    incoming: Option<PathBuf>,
    /// The projects other RedForges hand over.
    from_others: Option<Receiver<PathBuf>>,
    /// Game files dropped on the window, to add to the project.
    adding: Vec<PathBuf>,
    /// Files are dragged over the window (Wayland, where egui doesn't say).
    dragging: bool,
    /// The drags over the window on Wayland, which winit doesn't report.
    #[cfg(target_os = "linux")]
    wayland_drops: Option<Receiver<crate::wayland_drop::WaylandDrop>>,
    /// The window closes: the unsaved changes were saved or let go.
    quitting: bool,
    /// The editor worked in last: the world map, the pause map or an
    /// animation (the menu bar's switch shows it).
    mode: Mode,
    /// Help's windows.
    shortcuts_open: bool,
    about_open: bool,
    /// The window's title as last set.
    title: String,
    /// The world map was open last time: it opens again once the game is.
    reopen_world: bool,
    /// Frames since the start, to look at the window's size once.
    frames: u32,
    /// New versions: the check, the update window, What's new.
    update: crate::update::Updater,
}

/// The setting that's set once the tour was seen (or skipped).
const TOUR_DONE: &str = "Onboarding.Done";

impl RedForgeApp {
    pub fn new(cc: &eframe::CreationContext, project: Option<PathBuf>) -> Self {
        crate::theme::apply(&cc.egui_ctx);
        let rs = cc.wgpu_render_state.as_ref().expect("RedForge needs the wgpu backend");
        let ctx = GpuContext::new(rs.device.clone(), rs.queue.clone());
        if !ctx.has_bc() {
            log::warn!("the GPU has no BC texture support: textures won't show");
        }
        log::info!("GPU: {} ({:?})", rs.adapter.get_info().name, rs.adapter.get_info().backend);
        let gpu = Gpu {
            renderer: Arc::new(Renderer::new(&ctx)),
            preview: Arc::new(TexturePreview::new(&ctx)),
            egui: rs.renderer.clone(),
            format: rs.target_format,
            ctx,
        };
        let mut settings = Settings::load();
        let folder = std::env::var("REDFORGE_GAME_DIR").ok().or_else(|| settings.get(GAME_FOLDER).map(str::to_owned));
        let auto = match (std::env::var("REDFORGE_OPEN"), std::env::var("REDFORGE_SCREENSHOT")) {
            (Ok(open), Ok(out)) => Some(AutoShot {
                open,
                out: out.into(),
                delay: std::env::var("REDFORGE_SCREENSHOT_DELAY").ok().and_then(|d| d.parse().ok()).unwrap_or(6.0),
                select_centre: std::env::var("REDFORGE_SELECT_CENTRE").is_ok(),
                blender_test: std::env::var("REDFORGE_TEST_BLENDER").ok().and_then(|s| s.parse().ok()),
                drag_test: std::env::var("REDFORGE_TEST_DRAG").ok().map(|v| DragTest {
                    copy: v == "copy",
                    grab: v == "grab",
                    ..Default::default()
                }),
                quit_test: std::env::var("REDFORGE_TEST_QUIT").is_ok().then_some(false),
                again: std::env::var("REDFORGE_SCREENSHOT_AGAIN").ok().map(PathBuf::from),
                key_test: std::env::var("REDFORGE_TEST_KEY").ok().and_then(|k| {
                    let mut parts: Vec<&str> = k.split('+').collect();
                    let name = parts.pop()?;
                    let mut modifiers = egui::Modifiers::NONE;
                    for m in parts {
                        match m.to_lowercase().as_str() {
                            "ctrl" => modifiers |= egui::Modifiers::COMMAND,
                            "shift" => modifiers |= egui::Modifiers::SHIFT,
                            "alt" => modifiers |= egui::Modifiers::ALT,
                            _ => return None,
                        }
                    }
                    let key = egui::Key::from_name(&name.to_uppercase()).or_else(|| egui::Key::from_name(name))?;
                    Some((key, modifiers, 0))
                }),
                tab_shown: false,
                objects_search: std::env::var("REDFORGE_OBJECTS_SEARCH").ok(),
                gestures: std::env::var("REDFORGE_TEST_GESTURES").ok().map(|s| (s, None)),
                opened: None,
                requested: false,
            }),
            _ => None,
        };
        let tile_size = settings.get(crate::objects::TILE_SIZE).and_then(|v| v.parse().ok());
        let browser = Browser::new(&mut settings, std::env::var("REDFORGE_FILES_SEARCH").unwrap_or_default());
        let known_user = settings.get(TOUR_DONE).is_some();
        let update = crate::update::Updater::new(&mut settings, known_user);
        let mut app = Self {
            auto,
            settings,
            gpu,
            game: GameState::ask(folder.clone().unwrap_or_default(), None, None),
            dock: default_dock(),
            browser,
            editor: None,
            tools: Tools::default(),
            properties: Properties::default(),
            project_pane: ProjectPane::default(),
            hierarchy: Hierarchy::default(),
            pause: crate::pausemap::PauseMap::default(),
            map_layers: Default::default(),
            blender: None,
            export: None,
            objects: Objects::new(tile_size.unwrap_or(crate::objects::DEFAULT_TILE)),
            loading: None,
            tour: Tour::default(),
            panel_rects: HashMap::new(),
            icon: {
                let i = crate::icon();
                let image = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
                cc.egui_ctx.load_texture("redforge icon", image, egui::TextureOptions::LINEAR)
            },
            incoming: project,
            from_others: {
                let c = cc.egui_ctx.clone();
                crate::instance::listen(move || c.request_repaint())
            },
            dragging: std::env::var("REDFORGE_DROP_HOVER").is_ok(),
            // REDFORGE_TEST_DROP=<path;path...>: as if they were dropped (for testing).
            adding: std::env::var("REDFORGE_TEST_DROP")
                .map(|l| l.split(';').filter(|p| !p.is_empty()).map(PathBuf::from).collect())
                .unwrap_or_default(),
            #[cfg(target_os = "linux")]
            wayland_drops: crate::wayland_drop::start(cc),
            quitting: false,
            mode: Mode::World,
            shortcuts_open: false,
            about_open: false,
            title: "RedForge".into(),
            reopen_world: false,
            frames: 0,
            update,
        };
        // The layout, the world map and the tools as they were last time.
        if app.keeps_session() {
            let saved = cc.storage.and_then(|s| eframe::get_value(s, crate::session::DOCK));
            if let Some((dock, world)) = saved.as_ref().and_then(crate::session::restore_dock) {
                app.dock = dock;
                app.reopen_world = world;
            }
            crate::session::restore_tools(&mut app.tools, &app.settings);
        }
        // `REDFORGE_OPEN=folder`: the game folder's dialog, for its screenshot.
        if let Some(f) = folder.filter(|_| app.auto.as_ref().is_none_or(|a| a.open != "folder")) {
            app.load_game(&cc.egui_ctx, PathBuf::from(f));
        }
        app
    }

    /// Whether the layout, the world map and the tools are kept between runs:
    /// not while testing, unless `REDFORGE_SESSION=1`.
    fn keeps_session(&self) -> bool {
        self.auto.is_none() || std::env::var("REDFORGE_SESSION").is_ok()
    }

    /// The window's title: the project, with a dot while files have unsaved
    /// changes.
    fn set_title(&mut self, ctx: &egui::Context) {
        let title = match self.editor.as_ref().and_then(|e| Some((e.project.as_ref()?.name(), e.has_unsaved()))) {
            Some((name, dirty)) => format!("{name}{} – RedForge", if dirty { " •" } else { "" }),
            None if self.editor.as_ref().is_some_and(Editor::has_unsaved) => "• RedForge".into(),
            None => "RedForge".into(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    /// File > Game folder…: the folder's dialog, with Cancel back to the game.
    fn ask_game_folder(&mut self) {
        let input = self.settings.get(GAME_FOLDER).unwrap_or_default().to_owned();
        let previous = match &self.game {
            GameState::Ready(g) => Some(g.clone()),
            _ => None,
        };
        self.game = GameState::ask(input, None, previous);
    }

    fn load_game(&mut self, ctx: &egui::Context, folder: PathBuf) {
        if !is_game_folder(&folder) {
            let previous = match &self.game {
                GameState::NoFolder { previous, .. } => previous.clone(),
                _ => None,
            };
            let error = Some(format!("RDR2.exe isn't in {}", folder.display()));
            self.game = GameState::ask(folder.display().to_string(), error, previous);
            return;
        }
        self.settings.set(GAME_FOLDER, folder.display().to_string());
        let c = ctx.clone();
        let rx = start_loading(folder, move || c.request_repaint());
        self.game = GameState::Loading { rx, status: "Starting…".into(), started: Instant::now() };
        self.loading = Some(crate::loading::LoadingScreen::new());
    }

    fn open(&mut self, ctx: &egui::Context, game: &Arc<Game>, action: BrowserAction) {
        // Open already: brought to the front.
        let path = game.path(match action {
            BrowserAction::Open(f) | BrowserAction::OpenXml(f) | BrowserAction::OpenHex(f) => f,
            BrowserAction::Export(..) => return,
        });
        let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
        let kind = match (&action, ext.as_str()) {
            (BrowserAction::OpenHex(_), _) => "hex",
            (BrowserAction::Open(_), "ydr" | "ydd" | "yft") => "model",
            (BrowserAction::Open(_), "ycd") => "anim",
            (BrowserAction::Open(_), "ytd") => "texture",
            (BrowserAction::Open(_), "ymap") => "map",
            _ => "text",
        };
        if self.focus_tab(|t| tab_key(t).is_some_and(|(k, p)| k == kind && p == path)) {
            return;
        }
        let tab = match action {
            BrowserAction::Export(..) => return,
            BrowserAction::OpenXml(f) => Tab::Text(Box::new(TextViewer::open_xml(ctx, game, f))),
            BrowserAction::OpenHex(f) => Tab::Hex(Box::new(HexViewer::open(ctx, game, f))),
            BrowserAction::Open(f) => {
                let path = game.path(f).to_lowercase();
                let ext = path.rsplit('.').next().unwrap_or("");
                match ext {
                    "ydr" | "ydd" | "yft" => Tab::Model(Box::new(ModelViewer::open(ctx, game, f))),
                    "ycd" => Tab::Anim(Box::new(AnimViewer::open(ctx, game, f))),
                    "ytd" => Tab::Texture(Box::new(TextureViewer::open(ctx, game, f))),
                    "ymap" => match MapView::ymap(game, &self.gpu, f) {
                        Ok(v) => Tab::Map(Box::new(v)),
                        Err(e) => {
                            log::warn!("{e:#}");
                            Tab::Text(Box::new(TextViewer::open_xml(ctx, game, f)))
                        }
                    },
                    _ => Tab::Text(Box::new(TextViewer::open_xml(ctx, game, f))),
                }
            }
        };
        self.show_tab(tab);
    }

    /// The world map, with the editor (made the first time), and Properties
    /// and Objects beside it.
    /// One world map only: open already, it's brought to the front and
    /// looks at the place.
    fn open_world(&mut self, game: &Arc<Game>, place: Option<&str>) -> bool {
        self.mode = Mode::World;
        self.editor.get_or_insert_with(|| Editor::new(game.fs.clone(), game.hashes.clone(), game.data()));
        let place = place.unwrap_or_default();
        let is_world = |t: &Tab| matches!(t, Tab::Map(v) if v.is_world());
        if self.focus_tab(is_world) {
            let editor = self.editor.as_ref().unwrap();
            let open = self.dock.iter_all_tabs_mut().find_map(|(_, t)| match t {
                Tab::Map(v) if v.is_world() => Some(v),
                _ => None,
            });
            return open.is_some_and(|v| aim(v, editor, place));
        }
        let keeps = self.keeps_session();
        let editor = self.editor.as_mut().unwrap();
        let mut view = MapView::world(game, &self.gpu, editor);
        if keeps {
            // As it was last time; at the project, when it's another one.
            let project = editor.project.as_ref().and_then(|p| p.file.clone());
            let kept = crate::session::kept_map(&self.settings);
            if let Some(s) = &kept {
                view.set_state(s, editor);
            }
            let same = kept.is_some() && crate::session::camera_project(&self.settings) == project;
            if !same && let Some(c) = editor.project_centre() {
                view.view_place(c);
            }
        }
        if !aim(&mut view, editor, place) {
            return false;
        }
        self.show_tab(Tab::Map(Box::new(view)));
        self.show_side_tab(Tab::Properties, false);
        self.show_side_tab(Tab::Objects, false);
        true
    }

    /// A pane of the left column (View's): to the front, or back beside the
    /// others.
    fn show_pane(&mut self, tab: Tab) {
        let kind = std::mem::discriminant(&tab);
        if self.focus_tab(|t| std::mem::discriminant(t) == kind) {
            return;
        }
        let left = |t: &Tab| matches!(t, Tab::Project | Tab::GameFiles | Tab::Hierarchy);
        match self.dock.find_tab_from(left).and_then(|p| self.dock.leaf_mut(p.node_path()).ok()) {
            Some(leaf) => leaf.append_tab(tab),
            None => {
                self.dock.main_surface_mut().split_left(NodeIndex::root(), 0.22, vec![tab]);
            }
        }
    }

    /// The editor in front: the focused document's (or the last one's).
    fn current_mode(&mut self) -> Mode {
        let mode = match self.dock.find_active_focused() {
            Some((_, Tab::Map(v))) if v.is_world() => Some(Mode::World),
            Some((_, Tab::PauseMap)) => Some(Mode::PauseMap),
            Some((_, Tab::AnimEdit(_))) => Some(Mode::Animation),
            _ => None,
        };
        if let Some(m) = mode {
            self.mode = m;
        }
        self.mode
    }

    /// The menu bar's switch between the editors, in its middle: the map
    /// editor (the world map), the pause map editor and the animation editor.
    fn mode_switch(&mut self, ctx: &egui::Context) {
        use crate::theme::{self, icon};
        let mode = self.current_mode();
        let mut chosen = None;
        egui::Area::new(egui::Id::new("mode-switch")).anchor(egui::Align2::CENTER_TOP, [0.0, 2.0]).show(ctx, |ui| {
            theme::group(ui, |ui| {
                for (m, glyph, label, tip) in [
                    (Mode::World, icon::MAP_TRIFOLD, "Map editor", "The world map: entities, interiors, navmeshes"),
                    (Mode::PauseMap, icon::MAP_PIN_AREA, "Pause map", "The pause map and minimap, to draw on"),
                    (Mode::Animation, icon::PERSON_ARMS_SPREAD, "Animation", "Pose a ped's bones at frames, and export the ycd"),
                ] {
                    if theme::segment(ui, mode == m, glyph, label, tip).clicked() {
                        chosen = Some(m);
                    }
                }
            });
        });
        match chosen {
            Some(Mode::World) => {
                if let GameState::Ready(g) = &self.game {
                    let g = g.clone();
                    self.open_world(&g, None);
                }
                self.pause.active = false;
                self.mode = Mode::World;
            }
            Some(Mode::PauseMap) => {
                self.show_pause_map();
                self.mode = Mode::PauseMap;
            }
            Some(Mode::Animation) => {
                if !self.focus_tab(|t| matches!(t, Tab::AnimEdit(_))) {
                    self.new_animation(ctx);
                }
                self.mode = Mode::Animation;
            }
            None => {}
        }
    }

    /// View > Pause map: its tab (with the documents), and its layers pane.
    fn show_pause_map(&mut self) {
        self.mode = Mode::PauseMap;
        if !self.focus_tab(|t| matches!(t, Tab::PauseMap)) {
            self.show_tab(Tab::PauseMap);
        }
        if self.dock.find_tab_from(|t| matches!(t, Tab::MapLayers)).is_none() {
            self.show_pane(Tab::MapLayers);
        }
        self.pause.active = true;
    }

    /// View > Reset layout: the panes where they start, with the documents.
    fn reset_layout(&mut self) {
        let mut documents = Vec::new();
        self.dock.retain_tabs(|t| {
            if tab_key(t).is_some() {
                documents.push(std::mem::replace(t, Tab::Welcome));
            }
            false
        });
        self.dock = default_dock();
        let world = documents.iter().any(|t| matches!(t, Tab::Map(v) if v.is_world()));
        for d in documents {
            self.show_tab(d);
        }
        if world {
            self.show_side_tab(Tab::Properties, false);
            self.show_side_tab(Tab::Objects, false);
        }
    }

    /// Brings the first tab `which` matches to the front; false when none does.
    fn focus_tab(&mut self, which: impl Fn(&Tab) -> bool) -> bool {
        let Some(path) = self.dock.find_tab_from(which) else { return false };
        self.dock.set_focused_node_and_surface(path.node_path());
        let _ = self.dock.set_active_tab(path);
        true
    }

    /// Shows a document with the others (in place of the welcome page).
    /// File > New animation: the animation editor, with nothing keyed.
    fn new_animation(&mut self, ctx: &egui::Context) {
        let GameState::Ready(game) = &self.game else { return };
        let game = game.clone();
        let number = self.dock.iter_all_tabs().filter(|(_, t)| matches!(t, Tab::AnimEdit(_))).count() + 1;
        self.show_tab(Tab::AnimEdit(Box::new(AnimEditor::new(ctx, &game, number))));
    }

    /// File > Open animation: an animation's keys (asked for when not given),
    /// in the editor; open already, its tab comes to the front.
    fn open_animation(&mut self, ctx: &egui::Context, file: Option<PathBuf>) {
        let GameState::Ready(game) = &self.game else { return };
        let game = game.clone();
        let file = file.or_else(|| {
            rfd::FileDialog::new()
                .set_title("Open an animation")
                .add_filter("RedForge animation", &["json"])
                .pick_file()
        });
        let Some(file) = file else { return };
        let path = file.display().to_string();
        if self.focus_tab(|t| tab_key(t).is_some_and(|(k, p)| k == "anim-edit" && p == path)) {
            return;
        }
        match AnimEditor::open(ctx, &game, file) {
            Ok(v) => self.show_tab(Tab::AnimEdit(Box::new(v))),
            Err(e) => self.tools.fail(format!("Can't open {path}: {e:#}")),
        }
    }

    fn show_tab(&mut self, tab: Tab) {
        if matches!(tab, Tab::AnimEdit(_)) {
            self.mode = Mode::Animation;
        }
        let document = |t: &Tab| {
            matches!(
                t,
                Tab::Welcome
                    | Tab::Map(_)
                    | Tab::Model(_)
                    | Tab::Anim(_)
                    | Tab::AnimEdit(_)
                    | Tab::Texture(_)
                    | Tab::Text(_)
                    | Tab::Hex(_)
            )
        };
        if let Some(path) = self.dock.find_tab_from(document) {
            self.dock.set_focused_node_and_surface(egui_dock::NodePath { surface: path.surface, node: path.node });
        }
        self.dock.push_to_focused_leaf(tab);
        if let Some(path) = self.dock.find_tab_from(|t| matches!(t, Tab::Welcome)) {
            self.dock.remove_tab(path);
        }
    }

    /// Opens a side pane (Properties, Objects) if it isn't open: beside the
    /// other one, or on the right of everything. `activate` brings it to the
    /// front.
    fn show_side_tab(&mut self, tab: Tab, activate: bool) {
        let kind = std::mem::discriminant(&tab);
        if let Some(path) = self.dock.find_tab_from(|t| std::mem::discriminant(t) == kind) {
            if activate {
                let _ = self.dock.set_active_tab(path);
            }
            return;
        }
        match self.dock.find_tab_from(Tab::is_side).and_then(|p| self.dock.leaf_mut(p.node_path()).ok()) {
            Some(leaf) => {
                let active = leaf.active;
                leaf.append_tab(tab);
                if !activate {
                    leaf.active = active;
                }
            }
            None => {
                self.dock.main_surface_mut().split_right(NodeIndex::root(), 0.76, vec![tab]);
            }
        }
    }

    /// The projects from outside: handed over by another RedForge (which
    /// brings this one to the front), or dropped on the window (egui's drops
    /// on X11 and Windows, ours on Wayland), with a card while files are
    /// dragged over it. They open once the game is loaded; game files
    /// dropped join the project then.
    fn take_projects(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.from_others {
            while let Ok(file) = rx.try_recv() {
                self.incoming = Some(file);
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                let attention = egui::UserAttentionType::Informational;
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(attention));
            }
        }
        let (hovered, dropped) = ctx.input(|i| {
            let hovered: Vec<Option<PathBuf>> = i.raw.hovered_files.iter().map(|f| f.path.clone()).collect();
            let dropped: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect();
            (hovered, dropped)
        });
        #[cfg(target_os = "linux")]
        let dropped = self.wayland_drops(dropped);
        if !dropped.is_empty() {
            match dropped.iter().find(|f| is_project(f)) {
                Some(file) => self.incoming = Some(file.clone()),
                None if dropped.iter().any(|f| crate::project_pane::can_add(f)) => self.adding.extend(dropped),
                None => self.tools.fail(
                    "Drop a RedForge project (.rfproj) to open it, or game files (ydr, ytd, ymap…, or their XML) \
                     to add them",
                ),
            }
        }
        if hovered.is_empty() && !self.dragging {
            return;
        }
        // X11 and Windows say which files while they're dragged, Wayland only
        // at the drop.
        let known: Vec<&PathBuf> = hovered.iter().flatten().collect();
        let what = if known.is_empty() {
            Dropping::Unknown
        } else if known.iter().any(|f| is_project(f)) {
            Dropping::Project
        } else if known.iter().any(|f| crate::project_pane::can_add(f)) {
            Dropping::Files
        } else {
            Dropping::Refused
        };
        drop_card(ctx, what);
    }

    /// What Wayland's drags did since the last frame: whether files are over
    /// the window, and the files dropped (added to `dropped`).
    #[cfg(target_os = "linux")]
    fn wayland_drops(&mut self, mut dropped: Vec<PathBuf>) -> Vec<PathBuf> {
        use crate::wayland_drop::WaylandDrop;
        if let Some(rx) = &self.wayland_drops {
            while let Ok(event) = rx.try_recv() {
                match event {
                    WaylandDrop::Hover(on) => self.dragging = on,
                    WaylandDrop::Files(files) => dropped.extend(files),
                }
            }
        }
        dropped
    }

    /// The game folder's dialog: a card with the installs the launchers
    /// know of, the folder, and Open.
    fn folder_ui(&mut self, ui: &mut egui::Ui) {
        let GameState::NoFolder { input, error, found, previous } = &mut self.game else { return };
        let (mut chosen, mut back) = (None, false);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ui, |_| {});
        let card = theme::card(28);
        egui::Area::new(egui::Id::new("game-folder")).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(
            ui.ctx(),
            |ui| {
                card.show(ui, |ui| {
                    ui.set_width(520.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::Image::new(&self.icon).fit_to_exact_size(egui::vec2(52.0, 52.0)));
                        ui.vertical(|ui| {
                            let title = if previous.is_some() { "The game folder" } else { "Welcome to RedForge" };
                            ui.label(egui::RichText::new(title).font(theme::heading(theme::SIZE + 10.0)));
                            ui.label(
                                egui::RichText::new("Where is Red Dead Redemption 2 installed?").color(theme::WEAK),
                            );
                        });
                    });
                    ui.add_space(10.0);
                    ui.label(
                        "RedForge reads the game's files from its folder, the one with RDR2.exe, and never \
                         changes them.",
                    );
                    ui.add_space(14.0);
                    if !found.is_empty() {
                        ui.label(egui::RichText::new("Found on this computer").font(theme::strong(theme::SIZE)));
                        for (dir, launcher) in found.iter() {
                            let path = dir.display().to_string();
                            let selected = input.trim() == path;
                            let row = install_row(ui, selected, launcher, &path);
                            if row.clicked() {
                                *input = path.clone();
                            }
                            if row.double_clicked() {
                                chosen = Some(dir.clone());
                            }
                        }
                        ui.add_space(10.0);
                    }
                    ui.label(egui::RichText::new("Folder").font(theme::strong(theme::SIZE)));
                    ui.horizontal(|ui| {
                        let browse = 96.0;
                        let width = ui.available_width() - browse - ui.spacing().item_spacing.x;
                        let field = ui.add(
                            egui::TextEdit::singleline(input)
                                .desired_width(width)
                                .min_size(egui::vec2(width, 30.0))
                                .vertical_align(egui::Align::Center)
                                .hint_text("The folder with RDR2.exe"),
                        );
                        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            chosen = Some(PathBuf::from(input.trim()));
                        }
                        let button = egui::Button::new(theme::icon_text(icon::FOLDER_OPEN, "Browse…"))
                            .min_size(egui::vec2(browse, 30.0));
                        if ui.add(button).clicked()
                            && let Some(dir) =
                                rfd::FileDialog::new().set_title("The Red Dead Redemption 2 folder").pick_folder()
                        {
                            *input = dir.display().to_string();
                        }
                    });
                    if let Some(e) = error {
                        ui.add_space(4.0);
                        let red = ui.visuals().error_fg_color;
                        ui.label(egui::RichText::new(format!("{}  {e}", icon::WARNING)).color(red));
                    }
                    ui.add_space(18.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(!input.trim().is_empty(), theme::primary("Open")).clicked() {
                            chosen = Some(PathBuf::from(input.trim()));
                        }
                        if previous.is_some() && ui.add(theme::secondary("Cancel")).clicked() {
                            back = true;
                        }
                    });
                });
            },
        );
        // The folder of the game open: nothing to load again.
        let same = |g: &Arc<Game>| chosen.as_deref().is_some_and(|f| same_folder(f, &g.folder));
        if let GameState::NoFolder { previous: Some(g), .. } = &self.game
            && (back || same(g))
        {
            self.game = GameState::Ready(g.clone());
        } else if let Some(f) = chosen {
            let ctx = ui.ctx().clone();
            self.load_game(&ctx, f);
        }
    }
}

fn same_folder(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn is_project(file: &Path) -> bool {
    file.extension().is_some_and(|e| e.eq_ignore_ascii_case("rfproj"))
}

/// What files dragged over the window would do.
#[derive(PartialEq)]
enum Dropping {
    Project,
    Files,
    /// Wayland doesn't say which files until they're dropped.
    Unknown,
    Refused,
}

/// The card over the window while files are dragged over it: what dropping
/// them does.
fn drop_card(ctx: &egui::Context, what: Dropping) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop-card")));
    let screen = ctx.content_rect();
    painter.rect_filled(screen, 0, egui::Color32::from_black_alpha(150));
    let card = egui::Rect::from_center_size(screen.center(), egui::vec2(440.0, 180.0));
    let colour = if what == Dropping::Refused { theme::WEAK } else { theme::ACCENT };
    let stroke = egui::Stroke::new(2.0, colour);
    painter.rect(card, theme::BIG_RADIUS, theme::PANEL, stroke, egui::StrokeKind::Inside);
    let (glyph, title, note) = match what {
        Dropping::Project => {
            (icon::FILE_ARROW_DOWN, "Drop to open the project", "RedForge asks before closing the one open")
        }
        Dropping::Files => {
            (icon::FILE_PLUS, "Drop to add to the project", "XML from Sollumz becomes the game's file")
        }
        Dropping::Unknown => {
            (icon::FILE_ARROW_DOWN, "Drop a project to open it", "or game files and their XML to add them")
        }
        Dropping::Refused => {
            (icon::PROHIBIT, "Not a project or a game file", "Projects open here, game files join the project")
        }
    };
    let at = |dy: f32| card.center() + egui::vec2(0.0, dy);
    let centre = egui::Align2::CENTER_CENTER;
    painter.text(at(-38.0), centre, glyph, egui::FontId::proportional(46.0), colour);
    painter.text(at(20.0), centre, title, theme::heading(theme::SIZE + 6.0), theme::TEXT);
    painter.text(at(50.0), centre, note, egui::FontId::proportional(theme::SIZE - 1.0), theme::WEAK);
}

/// An install in the game folder's dialog: the launcher and the folder.
fn install_row(ui: &mut egui::Ui, selected: bool, launcher: &str, path: &str) -> egui::Response {
    let glyph = if launcher == "Steam" { icon::STEAM_LOGO } else { icon::GAME_CONTROLLER };
    let frame = egui::Frame::new()
        .fill(if selected { theme::WIDGET } else { theme::CARD })
        .stroke(egui::Stroke::new(1.0, if selected { theme::ACCENT } else { theme::CARD }))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::symmetric(12, 8));
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let colour = if selected { theme::ACCENT } else { theme::WEAK };
            ui.label(egui::RichText::new(glyph).size(22.0).color(colour));
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(launcher).font(theme::strong(theme::SIZE)));
                ui.add(egui::Label::new(egui::RichText::new(path).small().color(theme::WEAK)).truncate());
            });
        });
    });
    let row = shown.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if row.hovered() && !selected {
        ui.painter().rect_stroke(
            row.rect,
            egui::CornerRadius::same(theme::RADIUS),
            egui::Stroke::new(1.0, theme::HOVER),
            egui::StrokeKind::Inside,
        );
    }
    row
}

/// The fixed tabs' titles.
fn tab_title(t: &Tab) -> &'static str {
    match t {
        Tab::Project => "Project",
        Tab::Hierarchy => "Hierarchy",
        Tab::GameFiles => "Game Files",
        Tab::Properties => "Properties",
        _ => "",
    }
}

/// The layout to start with, as the C#'s: project and game files on the left
/// with the hierarchy under them, documents in the middle (Properties joins
/// on the right with the world map).
fn default_dock() -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Welcome]);
    let surface = dock.main_surface_mut();
    let [_, left] = surface.split_left(NodeIndex::root(), 0.22, vec![Tab::Project, Tab::GameFiles]);
    surface.split_below(left, 0.6, vec![Tab::Hierarchy]);
    dock
}

/// Made-up mouse events for testing the gizmo.
#[derive(Default)]
struct DragTest {
    /// Where to press, and which way to drag.
    start: Option<(egui::Pos2, egui::Vec2)>,
    entity: Option<(rf_editor::EntityId, glam::Vec3)>,
    step: u32,
    /// With Shift held (`REDFORGE_TEST_DRAG=copy`): copies are dragged.
    copy: bool,
    /// `REDFORGE_TEST_DRAG=grab`: the gizmo is where the entity was hit.
    grab: bool,
}

impl RedForgeApp {
    /// After the test drag: what the editor made of it.
    fn report_drag(&self) {
        let Some(d) = self.auto.as_ref().and_then(|a| a.drag_test.as_ref()) else { return };
        let (Some(ed), Some((id, before))) = (&self.editor, d.entity) else {
            log::warn!("drag test: nothing selected");
            return;
        };
        let after = ed.placement(id).map(|p| p.position);
        log::info!(
            "drag test: undo has {:?}, the entity moved from {before:?} to {after:?}",
            ed.undo_labels().collect::<Vec<_>>()
        );
    }

    /// `REDFORGE_OPEN=folder`: the game folder's dialog's screenshot.
    fn folder_shot(&mut self, ctx: &egui::Context) {
        let Some(a) = self.auto.as_mut().filter(|a| a.open == "folder") else { return };
        ctx.request_repaint();
        let opened = *a.opened.get_or_insert_with(Instant::now);
        if !a.requested && opened.elapsed().as_secs_f32() > a.delay {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            a.requested = true;
        }
        self.save_shot(ctx);
    }

    fn auto_shot(&mut self, ctx: &egui::Context, game: &Arc<Game>) {
        let Some(a) = &mut self.auto else { return };
        ctx.request_repaint();
        match a.opened {
            None => {
                a.opened = Some(Instant::now());
                // REDFORGE_TEST_EXPORT_FILES=<how>:<path start>: those files, as
                // Game Files' menus export them (a folder's under its name).
                if let Ok(spec) = std::env::var("REDFORGE_TEST_EXPORT_FILES")
                    && let Some((how, start)) = spec.split_once(':')
                {
                    let how = match how {
                        "xml" => crate::export::How::Xml,
                        "loose" => crate::export::How::Loose,
                        _ => crate::export::How::Uncompressed,
                    };
                    let base = start.rsplit_once('/').map_or("", |(b, _)| b);
                    let files: Vec<_> = game
                        .paths
                        .iter()
                        .filter(|(p, _)| p.starts_with(start))
                        .map(|(p, f)| (*f, PathBuf::from(p.strip_prefix(base).unwrap_or(p).trim_start_matches('/'))))
                        .collect();
                    log::info!("export test: {} files", files.len());
                    if let Some(folder) = crate::export::choose_folder(&mut self.settings, "") {
                        self.export = Some(crate::export::game_files(game, files, how, folder));
                    }
                }
                if let Some(target) = a.open.strip_prefix("world") {
                    let target = target.to_owned();
                    let search = a.objects_search.clone();
                    if !self.open_world(game, Some(&target)) {
                        log::error!("no place {target}");
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if let Some(s) = search {
                        self.show_side_tab(Tab::Objects, true);
                        self.objects.set_search(&s);
                        self.objects.choose_first = true;
                    }
                    return;
                }
                // `pausemap`: the pause map's tab; `pausemap:<file>` with a
                // Map Editor or Aether project imported. REDFORGE_PAUSEMAP_VIEW
                // =x0,y0,x1,y1 frames a box of the map; REDFORGE_PAUSEMAP_SELECT
                // selects the layer with that text or name.
                if let Some(rest) = a.open.strip_prefix("pausemap") {
                    if let (Some(file), Some(ed)) = (rest.strip_prefix(':'), self.editor.as_mut()) {
                        match ed.import_map_project(Path::new(file)) {
                            Ok(notes) => notes.iter().for_each(|n| log::info!("{n}")),
                            Err(e) => log::error!("{file}: {e}"),
                        }
                    }
                    self.show_pause_map();
                    self.show_side_tab(Tab::Properties, true);
                    if let Ok(v) = std::env::var("REDFORGE_PAUSEMAP_VIEW") {
                        let n: Vec<f64> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                        if let [x0, y0, x1, y1] = n[..] {
                            self.pause.frame_on = Some([x0, y0, x1, y1]);
                        }
                    }
                    if let (Ok(want), Some(ed)) = (std::env::var("REDFORGE_PAUSEMAP_SELECT"), self.editor.as_ref()) {
                        let found = ed.pause_map().objects.iter().find(|o| {
                            rf_editor::pausemap::project::object_name(o).eq_ignore_ascii_case(&want)
                        });
                        if let Some(o) = found {
                            self.pause.select(vec![o.id().to_owned()]);
                        }
                    }
                    return;
                }
                // `welcome`: the app as it starts.
                if a.open == "welcome" {
                    return;
                }
                // `anim-edit`: a new animation; `anim-edit:<file>`: an animation's keys.
                if let Some(file) = a.open.strip_prefix("anim-edit").map(str::to_owned) {
                    match file.strip_prefix(':') {
                        Some(f) => self.open_animation(ctx, Some(PathBuf::from(f))),
                        None => self.new_animation(ctx),
                    }
                    return;
                }
                let (path, hex) = match a.open.strip_prefix("hex:") {
                    Some(p) => (p.to_owned(), true),
                    None => (a.open.clone(), false),
                };
                // (a file on disk opens as one of Game Files' own folders does)
                let on_disk = || Path::new(&path).is_file().then(|| game.fs.mount(Path::new(&path)).ok()).flatten();
                match game.fs.find(&path).or_else(on_disk) {
                    Some(f) if hex => self.open(ctx, game, BrowserAction::OpenHex(f)),
                    Some(f) => self.open(ctx, game, BrowserAction::Open(f)),
                    None => {
                        log::error!("{} not found", a.open);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            Some(t) if a.select_centre && t.elapsed().as_secs_f32() > a.delay - 2.0 => {
                a.select_centre = false;
                if let Some(ed) = &mut self.editor {
                    for (_, tab) in self.dock.iter_all_tabs_mut() {
                        if let Tab::Map(v) = tab
                            && v.is_world()
                            && v.select_centre(&self.gpu, ed, &mut self.tools)
                        {
                            self.tools.tool = crate::map::tools::Tool::Move;
                            // The X arrow: from the entity along world X on screen
                            // (`=grab`: from where the middle of the view hit it).
                            if let (Some(d), Some(id)) = (&mut a.drag_test, ed.selection().first().copied())
                                && let Some(p) = ed.placement(id)
                                && let at = match self.tools.grab {
                                    Some((g, offset)) if d.grab && g == id => p.position + offset,
                                    _ => p.position,
                                }
                                && let (Some(o), Some(x)) = (v.screen_point(at), v.screen_point(at + glam::Vec3::X))
                            {
                                let dir = (x - o).normalized();
                                d.start = Some((o + dir * 50.0, dir));
                                d.entity = Some((id, p.position));
                            }
                        }
                    }
                }
                if let Some(wait) = a.blender_test {
                    self.tools.blender = true;
                    a.delay += wait;
                }
                // REDFORGE_TEST_EXPORT with a selection: Export selection.
                if std::env::var_os("REDFORGE_TEST_EXPORT").is_some() && a.drag_test.is_none() {
                    self.tools.export_selection = true;
                }
            }
            Some(t) if a.quit_test == Some(false) && t.elapsed().as_secs_f32() > a.delay - 1.5 => {
                a.quit_test = Some(true);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(t) if !a.requested && t.elapsed().as_secs_f32() > a.delay - 1.0 && !a.tab_shown => {
                // REDFORGE_SHOW_TAB=<title> brings a tab to the front for the screenshot.
                a.tab_shown = true;
                if let Ok(title) = std::env::var("REDFORGE_SHOW_TAB")
                    && let Some(path) = self.dock.find_tab_from(|t| tab_title(t) == title)
                {
                    let _ = self.dock.set_active_tab(path);
                }
            }
            Some(t) if !a.requested && t.elapsed().as_secs_f32() > a.delay => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                a.requested = true;
            }
            _ => {}
        }
        self.save_shot(ctx);
    }

    /// Saves the screenshot asked for, when it comes, and quits.
    fn save_shot(&mut self, ctx: &egui::Context) {
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            self.report_drag();
            let a = self.auto.as_mut().unwrap();
            let [w, h] = img.size;
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            match image::save_buffer(&a.out, &bytes, w as u32, h as u32, image::ColorType::Rgba8) {
                Ok(()) => log::info!("screenshot saved to {}", a.out.display()),
                Err(e) => log::error!("screenshot: {e}"),
            }
            // The second one, a little later.
            if let Some(again) = a.again.take() {
                a.out = again;
                a.requested = false;
                let later = std::env::var("REDFORGE_SCREENSHOT_AGAIN_DELAY").ok().and_then(|d| d.parse().ok());
                a.delay = a.opened.map_or(0.0, |t| t.elapsed().as_secs_f32()) + later.unwrap_or(0.5);
                return;
            }
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

struct Tabs<'a> {
    gpu: &'a Gpu,
    game: Option<&'a Arc<Game>>,
    editor: Option<&'a mut Editor>,
    tools: &'a mut Tools,
    properties: &'a mut Properties,
    project: &'a mut ProjectPane,
    hierarchy: &'a mut Hierarchy,
    pause: &'a mut crate::pausemap::PauseMap,
    map_layers: &'a mut crate::pausemap::layers::Layers,
    browser: &'a mut Browser,
    settings: &'a mut Settings,
    /// What the Game Files browser asked to open.
    action: &'a mut Option<BrowserAction>,
    objects: &'a mut Objects,
    /// The welcome page asked for the world map (at a place, or where it starts).
    open_world: &'a mut Option<String>,
    /// Where each panel is drawn ([`crate::tour`]'s names).
    rects: &'a mut HashMap<&'static str, egui::Rect>,
    icon: &'a egui::TextureHandle,
}

impl Tabs<'_> {
    /// The welcome page: the world map a click away (and at a town), and
    /// what else there is to open.
    fn welcome_ui(&mut self, ui: &mut egui::Ui) {
        let all_places = self.editor.as_deref().map(|e| e.world.places()).unwrap_or_default();
        let places: Vec<String> = all_places.iter().map(|p| p.0.clone()).collect();
        let kept = crate::session::kept_map(self.settings);
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.16).max(24.0));
            ui.add(egui::Image::new(self.icon).fit_to_exact_size(egui::vec2(96.0, 96.0)));
            ui.label(egui::RichText::new("RedForge").font(crate::theme::heading(34.0)));
            ui.label(egui::RichText::new("A map editor for RedM").weak());
            ui.add_space(24.0);
            // Where the camera was last time, or the map's start.
            let (label, tip) = match kept {
                Some(_) => ("Continue where you left off", "The world map, with the camera where it was"),
                None => ("Open the world map", "The game's map, streamed around you (View > World map)"),
            };
            let text = format!("{}  {label}", crate::theme::icon::MAP_TRIFOLD);
            let open = egui::Button::new(egui::RichText::new(text).size(18.0).color(crate::theme::ON_ACCENT))
                .fill(crate::theme::ACCENT)
                .corner_radius(egui::CornerRadius::same(crate::theme::BIG_RADIUS))
                .min_size(egui::vec2(300.0, 44.0));
            let enabled = self.game.is_some();
            if ui.add_enabled(enabled, open).on_hover_text(tip).clicked() {
                *self.open_world = Some(String::new());
            }
            if let Some(k) = &kept {
                let project = self.editor.as_deref().and_then(|e| e.project.as_ref().map(|p| p.name()));
                let near = crate::session::nearest_place(&all_places, k.position).map(|n| format!("near {n}"));
                let what: Vec<String> = project.into_iter().chain(near).collect();
                ui.label(egui::RichText::new(what.join(", ")).small().weak());
            }
            if enabled && !places.is_empty() {
                ui.add_space(12.0);
                ui.label(egui::RichText::new("or start at").weak());
                ui.add_space(4.0);
                // The towns, in rows centred under the button.
                let width = ui.available_width().min(560.0);
                ui.allocate_ui(egui::vec2(width, 0.0), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for p in &places {
                            if ui.small_button(p).clicked() {
                                *self.open_world = Some(p.clone());
                            }
                        }
                    });
                });
            }
            // Projects: the recent ones, a new one, one from disk.
            if let Some(ed) = self.editor.as_deref_mut() {
                ui.add_space(28.0);
                ui.label(egui::RichText::new("Projects").font(crate::theme::strong(crate::theme::SIZE + 1.0)));
                ui.add_space(4.0);
                let open = ed.project.as_ref().and_then(|p| p.file.clone());
                let recent: Vec<PathBuf> = crate::project_pane::recent(self.settings)
                    .into_iter()
                    .filter(|f| open.as_deref() != Some(f.as_path()))
                    .take(5)
                    .collect();
                let width = ui.available_width().min(560.0);
                ui.allocate_ui(egui::vec2(width, 0.0), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        use crate::theme::{icon, icon_text};
                        if ui.button(icon_text(icon::PLUS, "New…")).clicked() {
                            self.project.new_asking(ed, self.settings);
                        }
                        if ui.button(icon_text(icon::FOLDER_OPEN, "Open…")).clicked() {
                            self.project.open_dialog(ed, self.settings);
                        }
                        for file in recent {
                            let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                            let link = ui.link(icon_text(icon::FILE, &name)).on_hover_text(file.display().to_string());
                            if link.clicked() {
                                self.project.open_asking(ed, self.settings, file);
                            }
                        }
                    });
                });
            }
            ui.add_space(28.0);
            ui.label(
                egui::RichText::new(
                    "Or open a model (ydr, ydd, yft), a texture dictionary (ytd), a clip dictionary (ycd) or any other \
                     file from Game Files.",
                )
                .weak(),
            );
        });
    }
}

impl TabViewer for Tabs<'_> {
    type Tab = Tab;

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        use crate::theme::{icon, icon_text};
        match tab {
            Tab::Welcome => icon_text(icon::HOUSE, "Welcome"),
            Tab::Model(v) => icon_text(icon::CUBE, &v.title),
            Tab::Anim(v) => icon_text(icon::PERSON_SIMPLE_RUN, &v.title),
            Tab::AnimEdit(v) if v.is_dirty() => icon_text(icon::PERSON_ARMS_SPREAD, &format!("{} •", v.title)),
            Tab::AnimEdit(v) => icon_text(icon::PERSON_ARMS_SPREAD, &v.title),
            Tab::Texture(v) => icon_text(icon::IMAGE, &v.title),
            Tab::Text(v) => icon_text(icon::FILE_CODE, &v.title),
            Tab::Hex(v) => icon_text(icon::BINARY, &format!("{} (hex)", v.title)),
            Tab::Map(v) => icon_text(icon::MAP_TRIFOLD, &v.title),
            Tab::Properties => icon_text(icon::SLIDERS_HORIZONTAL, "Properties"),
            Tab::Project => icon_text(icon::FOLDER_OPEN, "Project"),
            Tab::Hierarchy => icon_text(icon::TREE_STRUCTURE, "Hierarchy"),
            Tab::GameFiles => icon_text(icon::PACKAGE, "Game Files"),
            Tab::Objects => icon_text(icon::SHAPES, "Objects"),
            Tab::PauseMap if self.editor.as_deref().is_some_and(Editor::pause_map_dirty) => {
                icon_text(icon::MAP_PIN_AREA, "Pause map •")
            }
            Tab::PauseMap => icon_text(icon::MAP_PIN_AREA, "Pause map"),
            Tab::MapLayers => icon_text(icon::STACK, "Map layers"),
        }
        .into()
    }

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        match tab {
            Tab::Welcome => egui::Id::new("welcome"),
            Tab::Model(_)
            | Tab::Anim(_)
            | Tab::AnimEdit(_)
            | Tab::Texture(_)
            | Tab::Text(_)
            | Tab::Hex(_)
            | Tab::Map(_) => egui::Id::new(tab_key(tab)),
            Tab::Properties => egui::Id::new("properties"),
            Tab::Project => egui::Id::new("project"),
            Tab::Hierarchy => egui::Id::new("hierarchy"),
            Tab::GameFiles => egui::Id::new("game-files"),
            Tab::Objects => egui::Id::new("objects"),
            Tab::PauseMap => egui::Id::new("pause-map"),
            Tab::MapLayers => egui::Id::new("map-layers"),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        let panel = match tab {
            Tab::Project => tour::PROJECT,
            Tab::Hierarchy => tour::HIERARCHY,
            Tab::GameFiles => tour::GAME_FILES,
            Tab::Properties => tour::PROPERTIES,
            Tab::Objects => tour::OBJECTS,
            _ => tour::DOCUMENTS,
        };
        self.rects.insert(panel, ui.max_rect());
        match tab {
            Tab::Welcome => self.welcome_ui(ui),
            Tab::Model(v) => match self.game {
                Some(g) => v.ui(ui, self.gpu, &g.hashes),
                None => {
                    ui.label("The game isn't loaded.");
                }
            },
            Tab::Anim(v) => v.ui(ui, self.gpu),
            Tab::AnimEdit(v) => {
                let file = v.file().map(Path::to_path_buf);
                // Listed in it, that is: one saved into a project's folder isn't until it's added.
                v.in_project = self.editor.as_deref().filter(|e| e.project.is_some()).map(|e| {
                    file.as_ref().is_some_and(|f| e.project_entries().iter().any(|entry| entry.path.as_ref() == Some(f)))
                });
                v.ui(ui, self.gpu);
                // One saved into a folder of the project is the project's, without asking.
                let folders = v.in_project == Some(false)
                    && self.editor.as_deref().and_then(|e| e.project.as_ref()).zip(file.as_ref()).is_some_and(|(p, f)| {
                        f.exists() && p.in_folders(f) && !p.excluded.contains(f)
                    });
                if (std::mem::take(&mut v.add_to_project) || folders)
                    && let (Some(file), Some(ed)) = (file, self.editor.as_deref_mut())
                {
                    for problem in ed.add_project_files(&[file]) {
                        self.tools.fail(problem);
                    }
                }
            }
            Tab::Texture(v) => v.ui(ui, self.gpu),
            Tab::Text(v) => v.ui(ui),
            Tab::Hex(v) => v.ui(ui),
            Tab::Map(v) => {
                // Using the world map: Properties and the editing keys are its.
                if ui.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(ui.max_rect()) {
                    self.pause.active = false;
                }
                if v.is_world() {
                    let s = v.state();
                    self.pause.world_camera = Some(([s.position.x as f64, s.position.y as f64], s.yaw));
                    if let Some(p) = self.pause.jump_world.take() {
                        let [x, y] = rf_editor::pausemap::families::map_to_world(p);
                        // At the camera's height (the ground's isn't known there yet).
                        v.view_place(glam::Vec3::new(x as f32, y as f32, s.position.z - 30.0));
                    }
                }
                v.ui(ui, self.gpu, self.editor.as_deref_mut(), self.tools)
            }
            Tab::PauseMap => match self.editor.as_deref_mut() {
                Some(ed) => crate::pausemap::pane::ui(ui, self.pause, ed, self.gpu, self.tools),
                None => {
                    ui.label("The game isn't loaded.");
                }
            },
            Tab::MapLayers => match self.editor.as_deref_mut() {
                Some(ed) => self.map_layers.ui(ui, self.pause, ed),
                None => {
                    ui.label("The game isn't loaded.");
                }
            },
            Tab::Properties if self.pause.active => match self.editor.as_deref_mut() {
                Some(ed) => {
                    egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                        crate::pausemap::inspector::ui(ui, self.pause, ed, self.settings);
                    });
                }
                None => {
                    ui.label("The game isn't loaded.");
                }
            },
            Tab::Properties => match self.editor.as_deref_mut() {
                Some(ed) => self.properties.ui(ui, ed, Some(self.tools)),
                None => {
                    ui.label("The game isn't loaded.");
                }
            },
            Tab::Project => match self.editor.as_deref_mut() {
                Some(ed) => self.project.ui(ui, ed, self.settings),
                None => {
                    ui.label("The game isn't loaded.");
                }
            },
            Tab::Hierarchy => match self.editor.as_deref_mut() {
                Some(ed) => {
                    if let Some(node) = self.project.picked_map.take() {
                        self.hierarchy.show_map(node, ed);
                    }
                    self.hierarchy.ui(ui, ed, self.tools)
                }
                None => {
                    ui.label("The game isn't loaded.");
                }
            },
            Tab::GameFiles => match self.game {
                Some(g) => {
                    if let Some(a) = self.browser.ui(ui, g, self.settings) {
                        *self.action = Some(a);
                    }
                }
                None => {
                    ui.label("The game isn't loaded.");
                }
            },
            Tab::Objects => match self.game {
                Some(g) => self.objects.ui(ui, self.gpu, g, self.editor.as_deref_mut(), self.tools),
                None => {
                    ui.label("The game isn't loaded.");
                }
            },
        }
    }

    fn on_close(&mut self, tab: &mut Tab) -> egui_dock::widgets::tab_viewer::OnCloseResponse {
        match tab {
            Tab::Model(v) => v.free(self.gpu),
            Tab::Anim(v) => v.free(self.gpu),
            Tab::AnimEdit(v) => v.free(self.gpu),
            Tab::Texture(v) => v.free(self.gpu),
            Tab::Map(v) => {
                if v.is_world() {
                    let project = self.editor.as_deref().and_then(|e| e.project.as_ref()?.file.clone());
                    crate::session::remember_map(self.settings, &v.state(), project.as_deref());
                }
                v.free(self.gpu)
            }
            Tab::Objects => self.objects.free(self.gpu),
            _ => {}
        }
        egui_dock::widgets::tab_viewer::OnCloseResponse::Close
    }
}

impl eframe::App for RedForgeApp {
    /// egui's memory (what's open, scrolled...) is kept with the session.
    fn persist_egui_memory(&self) -> bool {
        self.keeps_session()
    }

    /// Now and then and when quitting: the layout (in eframe's storage, with
    /// the window), and the world map (in the settings).
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if !self.keeps_session() {
            return;
        }
        eframe::set_value(storage, crate::session::DOCK, &crate::session::saved_dock(&self.dock));
        let world = self.dock.iter_all_tabs().find_map(|(_, t)| match t {
            Tab::Map(v) if v.is_world() => Some(v.state()),
            _ => None,
        });
        if let Some(s) = world {
            let project = self.editor.as_ref().and_then(|e| e.project.as_ref()?.file.clone());
            crate::session::remember_map(&mut self.settings, &s, project.as_deref());
        }
    }

    /// The update's last step, if one is ready (the MSI installed, the new
    /// version started).
    fn on_exit(&mut self) {
        self.update.on_exit();
    }

    /// Closing the window (its X, Alt+F4, File > Quit) asks first when files
    /// have unsaved changes, and waits for an export going on; here, as this runs when the window is minimised
    /// too.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update.poll(ctx);
        self.update.still_running(self.project_pane.asking());
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && self.auto.as_ref().is_none_or(|a| a.quit_test.is_some())
            && matches!(self.game, GameState::Ready(_))
            && (self.project_pane.is_exporting() || self.editor.as_ref().is_some_and(Editor::has_unsaved))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.project_pane.ask(Ask::Quit);
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // REDFORGE_TEST_HOVER: the mouse over a point of the window.
        if let Some(a) = &self.auto
            && a.opened.is_some_and(|t| t.elapsed().as_secs_f32() > a.delay - 2.0)
            && let Ok(at) = std::env::var("REDFORGE_TEST_HOVER")
            && let [x, y] = at.split(',').filter_map(|n| n.trim().parse::<f32>().ok()).collect::<Vec<_>>()[..]
        {
            let r = ctx.content_rect();
            raw.events.push(egui::Event::PointerMoved(r.min + egui::vec2(r.width() * x, r.height() * y)));
        }
        // REDFORGE_TEST_GESTURES: a frame's events at a time.
        if let Some(a) = &mut self.auto
            && a.opened.is_some_and(|t| t.elapsed().as_secs_f32() > a.delay - 10.0)
            && let Some((spec, frames)) = &mut a.gestures
        {
            let frames = frames.get_or_insert_with(|| test_gestures(spec, ctx.content_rect()));
            if let Some(events) = frames.pop_front() {
                raw.events.extend(events);
                if frames.is_empty()
                    && let Some(ed) = &self.editor
                {
                    log::info!("test gestures: undo has {:?}", ed.undo_labels().collect::<Vec<_>>());
                }
                ctx.request_repaint();
            }
        }
        // The game folder's screenshot: no clicks from the real mouse.
        if self.auto.as_ref().is_some_and(|a| a.open == "folder") {
            raw.events.retain(|e| !matches!(e, egui::Event::PointerButton { .. }));
        }
        // REDFORGE_TEST_KEY: down a second before the screenshot, then up
        // (egui takes Ctrl from the modifiers' events).
        if let Some(a) = &mut self.auto
            && let Some((key, modifiers, step)) = &mut a.key_test
            && *step < 2
            && a.opened.is_some_and(|t| t.elapsed().as_secs_f32() > a.delay - 1.0)
        {
            let pressed = *step == 0;
            let held = if pressed { *modifiers } else { egui::Modifiers::NONE };
            if pressed {
                raw.events.push(egui::Event::ModifiersChanged(held));
            }
            raw.events.push(egui::Event::Key {
                key: *key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: *modifiers,
            });
            if !pressed {
                raw.events.push(egui::Event::ModifiersChanged(held));
            }
            *step += 1;
        }
        let Some(d) = self.auto.as_mut().and_then(|a| a.drag_test.as_mut()) else { return };
        let Some((start, dir)) = d.start else { return };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let at = |k: u32| start + dir * (k as f32 * 10.0);
        if d.copy && (d.step == 0 || d.step == 13) {
            let shift = if d.step == 0 { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE };
            raw.events.push(egui::Event::ModifiersChanged(shift));
        }
        match d.step {
            0 => raw.events.push(egui::Event::PointerMoved(start)),
            1 => raw.events.push(button(start, true)),
            2..=11 => raw.events.push(egui::Event::PointerMoved(at(d.step - 1))),
            12 => raw.events.push(button(at(10), false)),
            // Shift goes up.
            13 => {}
            _ => return,
        }
        d.step += 1;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        // A window the compositor remembered tiny (KWin keeps sizes by app)
        // gets a usable size.
        self.frames = self.frames.saturating_add(1);
        if self.frames == 10 {
            let size = ctx.content_rect().size();
            if size.x < 640.0 || size.y < 400.0 {
                log::info!("the window is {size:?}: making it bigger");
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1600.0, 950.0)));
            }
        }
        if let GameState::Loading { rx, status, .. } = &mut self.game {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    LoadMessage::Progress(s) => {
                        if let Some(l) = &mut self.loading {
                            l.set_status(&s);
                        }
                        *status = s;
                    }
                    LoadMessage::Done(result) => match *result {
                        Ok(g) => {
                            if let Some(l) = &mut self.loading {
                                l.finish();
                            }
                            // Another game folder: the project open goes on in it.
                            let open = self.editor.as_ref().and_then(|e| e.project.as_ref()?.file.clone());
                            if self.incoming.is_none() {
                                self.incoming = open;
                            }
                            let g = Arc::new(g);
                            let mut ed = Editor::new(g.fs.clone(), g.hashes.clone(), g.data());
                            crate::pausemap::inspector::load_user_fonts(&mut ed, &self.settings);
                            self.editor = Some(ed);
                            self.blender.get_or_insert_with(|| BlenderLink::start(ctx, &self.settings));
                            self.game = GameState::Ready(g);
                            self.objects.reset(&self.gpu);
                            break;
                        }
                        Err(e) => {
                            self.loading = None;
                            let input = self.settings.get(GAME_FOLDER).unwrap_or_default().to_owned();
                            self.game = GameState::ask(input, Some(format!("{e:#}")), None);
                            break;
                        }
                    },
                }
            }
        }

        self.take_projects(ctx);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Q)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
            self.shortcuts_open = !self.shortcuts_open;
        }
        crate::help::shortcuts(ctx, &mut self.shortcuts_open);
        crate::help::about(ctx, &mut self.about_open, &self.icon);

        let game_ready = matches!(self.game, GameState::Ready(_));
        let bar = egui::Frame::new().fill(crate::theme::BG).inner_margin(egui::Margin::symmetric(8, 4));
        egui::Panel::top("menu").frame(bar).show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.add(egui::Image::new(&self.icon).fit_to_exact_size(egui::vec2(18.0, 18.0)));
                ui.menu_button("File", |ui| {
                    if let Some(ed) = self.editor.as_mut().filter(|_| game_ready) {
                        self.project_pane.file_menu(ui, ed, &mut self.settings);
                        ui.separator();
                    }
                    if game_ready {
                        if ui
                            .button("New animation")
                            .on_hover_text("Pose a ped's bones at frames, and export the ycd")
                            .clicked()
                        {
                            self.new_animation(ctx);
                            ui.close();
                        }
                        if ui.button("Open animation…").clicked() {
                            self.open_animation(ctx, None);
                            ui.close();
                        }
                        ui.separator();
                    }
                    if ui.button("Game folder…").clicked() {
                        match &self.editor {
                            Some(ed) if ed.has_unsaved() && game_ready => self.project_pane.ask(Ask::GameFolder),
                            _ => self.ask_game_folder(),
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui.add(egui::Button::new("Quit").shortcut_text("Ctrl+Q")).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                if let GameState::Ready(g) = &self.game {
                    let g = g.clone();
                    if let Some(ed) = &mut self.editor {
                        ui.menu_button("Edit", |ui| {
                            let undo = ed.undo_labels().next().map(|l| format!("Undo {l}"));
                            if ui
                                .add_enabled(
                                    undo.is_some(),
                                    egui::Button::new(undo.as_deref().unwrap_or("Undo")).shortcut_text("Ctrl+Z"),
                                )
                                .clicked()
                            {
                                self.tools.undo(ed);
                            }
                            let redo = ed.redo_labels().next().map(|l| format!("Redo {l}"));
                            if ui
                                .add_enabled(
                                    redo.is_some(),
                                    egui::Button::new(redo.as_deref().unwrap_or("Redo")).shortcut_text("Ctrl+Y"),
                                )
                                .clicked()
                            {
                                self.tools.redo(ed);
                            }
                            ui.separator();
                            let any = !ed.selection().is_empty();
                            if ui.add_enabled(any, egui::Button::new("Cut").shortcut_text("Ctrl+X")).clicked() {
                                self.tools.copy(ctx, ed);
                                self.tools.delete(ed);
                            }
                            if ui.add_enabled(any, egui::Button::new("Copy").shortcut_text("Ctrl+C")).clicked() {
                                self.tools.copy(ctx, ed);
                            }
                            if ui
                                .add_enabled(ed.can_paste(), egui::Button::new("Paste").shortcut_text("Ctrl+V"))
                                .clicked()
                            {
                                self.tools.paste(ed);
                            }
                            if ui.add_enabled(any, egui::Button::new("Duplicate").shortcut_text("Ctrl+D")).clicked() {
                                self.tools.duplicate(ed);
                            }
                            if ui.add_enabled(any, egui::Button::new("Delete").shortcut_text("Del")).clicked() {
                                self.tools.delete(ed);
                            }
                            ui.separator();
                            let drop = egui::Button::new("Drop to ground").shortcut_text("End");
                            if ui
                                .add_enabled(any, drop)
                                .on_hover_text("Onto the terrain or building under it")
                                .clicked()
                            {
                                self.tools.drop = true;
                            }
                            if ui
                                .add_enabled(any, egui::Button::new("Cut the navmesh under it"))
                                .on_hover_text(crate::map::navdraw::CUT_UNDER)
                                .clicked()
                            {
                                self.tools.cut_navmesh_under(ed);
                            }
                            ui.separator();
                            if ui
                                .add_enabled(any, egui::Button::new("Edit in Blender").shortcut_text("Ctrl+B"))
                                .clicked()
                            {
                                self.tools.blender = true;
                            }
                            if ui
                                .add_enabled(any, egui::Button::new("Export selection…"))
                                .on_hover_text("The models as XML, with the textures they use as DDS files")
                                .clicked()
                            {
                                self.tools.export_selection = true;
                            }
                        });
                    }
                    ui.menu_button("View", |ui| {
                        if ui.button("World map").clicked() {
                            self.open_world(&g, None);
                            ui.close();
                        }
                        for (label, tab) in
                            [("Project", Tab::Project), ("Hierarchy", Tab::Hierarchy), ("Game Files", Tab::GameFiles)]
                        {
                            if ui.button(label).clicked() {
                                self.show_pane(tab);
                                ui.close();
                            }
                        }
                        if ui.button("Properties").clicked() {
                            self.show_side_tab(Tab::Properties, true);
                            ui.close();
                        }
                        if ui.button("Objects").clicked() {
                            self.show_side_tab(Tab::Objects, true);
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Pause map").on_hover_text("The game's pause map and minimap, to draw on").clicked() {
                            self.show_pause_map();
                            ui.close();
                        }
                        if ui.button("Map layers").clicked() {
                            self.show_pane(Tab::MapLayers);
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Reset layout").on_hover_text("The panes where they are at first").clicked() {
                            self.reset_layout();
                            ui.close();
                        }
                    });
                }
                ui.menu_button("Help", |ui| {
                    if ui.add(egui::Button::new("Keyboard shortcuts").shortcut_text("F1")).clicked() {
                        self.shortcuts_open = true;
                        ui.close();
                    }
                    if ui.add_enabled(game_ready, egui::Button::new("Tour of the panels")).clicked() {
                        self.tour.start();
                        ui.close();
                    }
                    ui.separator();
                    self.update.help_menu(ui, &mut self.settings);
                    ui.separator();
                    if ui.button("About RedForge").clicked() {
                        self.about_open = true;
                        ui.close();
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.update.badge(ui));
            });
        });
        // The update's window and What's new (once the loading screen has gone).
        if self.update.windows(ctx, &mut self.settings, game_ready && self.loading.is_none()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        if game_ready {
            self.mode_switch(ctx);
        }

        let game = match &self.game {
            GameState::Ready(g) => Some(g.clone()),
            GameState::NoFolder { .. } => {
                self.folder_ui(ui);
                self.folder_shot(ctx);
                return;
            }
            GameState::Loading { status, started, .. } => {
                log::debug!("{status} ({:.1} s)", started.elapsed().as_secs_f32());
                if let Some(l) = &mut self.loading {
                    l.ui(ctx);
                }
                return;
            }
        };
        // The loading screen fading away over the app.
        if let Some(l) = &mut self.loading {
            l.ui(ctx);
            if l.gone() {
                self.loading = None;
            }
        }

        egui::Panel::bottom("status").frame(bar).show(ui, |ui| {
            use crate::theme::icon;
            ui.horizontal(|ui| {
                if let Some(g) = &game {
                    let files =
                        format!("{}  {} files in {} archives", icon::PACKAGE, g.fs.file_count(), g.fs.archives.len());
                    ui.label(egui::RichText::new(files).small().weak());
                    ui.separator();
                    ui.label(egui::RichText::new(g.folder.display().to_string()).small().weak());
                }
                // The version installed at the right end, whether a game is open or not.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).small().weak())
                        .on_hover_text(concat!("RedForge ", env!("CARGO_PKG_VERSION")));
                    if self.blender.as_ref().is_some_and(BlenderLink::connected) {
                        ui.separator();
                        let on = egui::Color32::from_rgb(110, 200, 120);
                        ui.label(egui::RichText::new(format!("{}  Blender", icon::CIRCLE)).small().color(on))
                            .on_hover_text("The Blender add-on is connected");
                    }
                });
            });
        });

        // Blender's requests, answered between frames.
        if let (Some(b), Some(ed), Some(g)) = (&mut self.blender, &mut self.editor, &game) {
            b.poll(ed, g);
        }
        // The project's files changed the game data: the caches start over.
        if let (Some(ed), Some(g)) = (&mut self.editor, &game)
            && let Some(data) = ed.take_data_change()
        {
            g.set_data(data);
        }

        // The project's and the editing keys, wherever the focus is (but in
        // a text field, or while a question waits).
        if let Some(ed) = &mut self.editor {
            let (pane, settings) = (&mut self.project_pane, &mut self.settings);
            let key = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, k));
            if pane.is_exporting() {
                // Its window is in front.
            } else if key(egui::Key::S) {
                pane.save_all(ed, settings);
            } else if key(egui::Key::O) {
                pane.open_dialog(ed, settings);
            } else if key(egui::Key::E) {
                pane.export_now(ed, settings);
            }
            if !ctx.text_edit_focused() && !pane.asking() && !self.tour.is_open() {
                if self.pause.active {
                    crate::pausemap::pane::edit_keys(ctx, &mut self.pause, ed, &mut self.tools);
                } else {
                    self.tools.edit_keys(ctx, ed);
                }
            }
        }
        // Edit in Blender, from the menu, the map's toolbar, Hierarchy or Ctrl+B.
        self.tools.blender_connected = self.blender.as_ref().is_some_and(BlenderLink::connected);
        if std::mem::take(&mut self.tools.blender) {
            let any = self.editor.as_ref().is_some_and(|ed| !ed.selection().is_empty());
            match self.blender.as_ref().filter(|_| any).map(BlenderLink::edit_selection) {
                Some(Ok(msg)) => self.tools.say(msg),
                Some(Err(e)) => self.tools.fail(e),
                None if !any => self.tools.fail("Select the objects to edit in Blender first"),
                None => {}
            }
        }
        // The project to open at start, or from outside, with the Project
        // pane in front; and its questions.
        if let Some(ed) = &mut self.editor {
            let incoming = self.incoming.take();
            if incoming.is_some()
                && let Some(path) = self.dock.find_tab_from(|t| matches!(t, Tab::Project))
            {
                let _ = self.dock.set_active_tab(path);
            }
            self.project_pane.unsaved_animations = self
                .dock
                .iter_all_tabs()
                .filter_map(|(_, t)| match t {
                    Tab::AnimEdit(v) if v.is_dirty() => v.file().map(Path::to_path_buf),
                    _ => None,
                })
                .collect();
            match self.project_pane.update(ctx, ed, &mut self.settings, incoming) {
                Some(Ask::Quit) => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Some(Ask::GameFolder) => self.ask_game_folder(),
                None => {}
            }
        }
        if std::mem::take(&mut self.project_pane.open_pause_map) {
            self.show_pause_map();
        }
        if let Some(file) = self.project_pane.open_animation.take() {
            self.open_animation(ctx, Some(file));
        }
        if std::mem::take(&mut self.reopen_world)
            && let Some(g) = &game
        {
            self.open_world(g, None);
        }
        // Game files dropped: into the project, with its pane in front.
        if !self.adding.is_empty()
            && let Some(ed) = &mut self.editor
        {
            let files = std::mem::take(&mut self.adding);
            self.project_pane.add_files(ed, &mut self.settings, files);
            self.focus_tab(|t| matches!(t, Tab::Project));
        }
        if self.keeps_session() {
            crate::session::remember_tools(&self.tools, &mut self.settings);
        }

        // The tour: the first time the game is open (once the loading screen
        // is gone), with its step's panel in front.
        if self.settings.get(TOUR_DONE).is_none() && self.loading.is_none() && !self.tour.is_open() {
            match (&self.auto, std::env::var("REDFORGE_TOUR").ok().and_then(|s| s.parse().ok())) {
                (None, _) => self.tour.start(),
                (Some(_), Some(step)) => self.tour.start_at(step),
                (Some(_), None) => {}
            }
        }
        match self.tour.target() {
            Some(tour::PROJECT) => self.show_side_tab(Tab::Project, true),
            Some(tour::HIERARCHY) => self.show_side_tab(Tab::Hierarchy, true),
            Some(tour::GAME_FILES) => self.show_side_tab(Tab::GameFiles, true),
            Some(tour::PROPERTIES) => self.show_side_tab(Tab::Properties, true),
            Some(tour::OBJECTS) => self.show_side_tab(Tab::Objects, true),
            _ => {}
        }
        self.panel_rects.clear();
        let mut action = None;
        let mut open_world = None;
        // The islands, with the gap around them too.
        let gap = crate::theme::GAP;
        let around = egui::Frame::new().fill(crate::theme::BG).inner_margin(egui::Margin::same(gap));
        egui::CentralPanel::default().frame(around).show(ui, |ui| {
            let mut tabs = Tabs {
                gpu: &self.gpu,
                game: game.as_ref(),
                editor: self.editor.as_mut(),
                tools: &mut self.tools,
                properties: &mut self.properties,
                project: &mut self.project_pane,
                hierarchy: &mut self.hierarchy,
                pause: &mut self.pause,
                map_layers: &mut self.map_layers,
                browser: &mut self.browser,
                settings: &mut self.settings,
                action: &mut action,
                objects: &mut self.objects,
                open_world: &mut open_world,
                rects: &mut self.panel_rects,
                icon: &self.icon,
            };
            DockArea::new(&mut self.dock).style(crate::theme::dock(ui.style())).show_inside(ui, &mut tabs);
        });
        match (action, &game) {
            (Some(BrowserAction::Export(files, how)), Some(g)) => {
                let title = match how {
                    crate::export::How::Xml => "Export as XML to",
                    _ => "Extract to",
                };
                if let Some(folder) = crate::export::choose_folder(&mut self.settings, title) {
                    self.export = Some(crate::export::game_files(g, files, how, folder));
                    self.tools.say("Exporting…");
                }
            }
            (Some(a), Some(g)) => self.open(ctx, g, a),
            _ => {}
        }
        // The selection's models (Edit > Export selection…), and the export's end.
        if std::mem::take(&mut self.tools.export_selection)
            && let (Some(g), Some(ed)) = (&game, &self.editor)
        {
            let archetypes: Vec<u32> =
                ed.selection().iter().filter_map(|id| ed.world.entity(*id).map(|e| e.archetype)).collect();
            if archetypes.is_empty() {
                self.tools.fail("Select the objects whose models to export first");
            } else if let Some(folder) = crate::export::choose_folder(&mut self.settings, "Export the models to") {
                self.export = Some(crate::export::models(g, archetypes, folder));
                self.tools.say("Exporting…");
            }
        }
        if self.export.is_some() {
            match self.export.as_mut().and_then(crate::export::Job::poll) {
                Some(done) => {
                    self.export = None;
                    log::info!("export: {done:?}");
                    match done {
                        Ok(text) => self.tools.say(text),
                        Err(e) => self.tools.fail(e),
                    }
                }
                None => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        if let (Some(place), Some(g)) = (open_world, &game) {
            self.open_world(g, (!place.is_empty()).then_some(place.as_str()));
        }
        if self.tour.ui(ctx, &self.panel_rects) == TourEvent::Closed {
            self.settings.set(TOUR_DONE, "true");
        }
        if std::mem::take(&mut self.objects.tile_size_changed) {
            self.settings.set(crate::objects::TILE_SIZE, self.objects.tile_size.to_string());
        }

        if let Some((text, error)) = self.project_pane.toast.take() {
            if error {
                self.tools.fail(text);
            } else {
                self.tools.say(text);
            }
        }
        crate::help::toast(ctx, &self.tools);
        self.set_title(ctx);

        if let Some(g) = &game {
            self.auto_shot(ctx, g);
        }

        // Viewers waiting on a background job need frames to notice it finishing.
        let waiting = self.dock.iter_all_tabs().any(|(_, t)| match t {
            Tab::Model(_) | Tab::Anim(_) | Tab::AnimEdit(_) | Tab::Texture(_) | Tab::Text(_) | Tab::Hex(_) => true,
            // The map and Objects ask for frames themselves while they load.
            Tab::Map(_)
            | Tab::Welcome
            | Tab::Properties
            | Tab::Project
            | Tab::Hierarchy
            | Tab::GameFiles
            | Tab::Objects
            | Tab::PauseMap
            | Tab::MapLayers => false,
        });
        if waiting {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}
