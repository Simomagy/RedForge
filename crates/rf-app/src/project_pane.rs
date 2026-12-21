//! The Project pane: the project's files (opened from it, made or edited in
//! the editor), saving them, and exporting them as a RedM resource, as the
//! C# RedForge's Project pane does.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use rf_editor::progress::STOPPED;
use rf_editor::{DocKey, Editor, ProjectEntry, redm, zones};
use rf_formats::formats::{self, Kind, XmlContext, externals_folder};
use rf_formats::hash::HashIndex;

use crate::exporting::Exporting;
use crate::map::place_into::Target;
use crate::settings::Settings;
use crate::theme::{self, icon};

pub(crate) const RESOURCES_FOLDER: &str = "RedM.ResourcesFolder";
pub(crate) const AUTHOR: &str = "RedM.Author";
/// The C#'s project settings: the .rfproj files opened, most recent first
/// (separated by `|`), the one open when quitting, and whether it opens again.
const RECENT: &str = "Project.Recent";
const LAST: &str = "Project.Last";
pub(crate) const REOPEN_LAST: &str = "Project.ReopenLast";
/// The project's `export` setting for the ymap new things go in (its file name).
const PLACE_IN: &str = "placeIn";
/// Whether files added from elsewhere are copied into the project's folder.
pub(crate) const COPY_ADDED: &str = "Project.CopyAdded";
/// The project's `export` setting with the files the last export wrote
/// (`|`-separated): the next one takes out those that left the project.
const EXPORTED: &str = "exported";
/// In a project's export settings: the number of the zone its ambient mask
/// volumes are baked into.
const AMV_ZONE: &str = "amvZone";
/// Whether the fog outdoors is kept out of its interiors.
const NO_FOG: &str = "noFog";
/// How often the changed files are autosaved.
const AUTOSAVE_EVERY: Duration = Duration::from_secs(120);

/// Where a project's autosave goes (a project not saved yet has one too).
/// A screenshot for testing: it leaves the user's autosaves alone (neither
/// writing one nor asking about one, where a stray key could restore or
/// discard it), as it does the session, unless it's testing them.
fn testing() -> bool {
    std::env::var_os("REDFORGE_SCREENSHOT").is_some() && std::env::var_os("REDFORGE_SESSION").is_none()
}

fn autosave_dir(editor: &Editor) -> Option<PathBuf> {
    let key = match editor.project.as_ref().and_then(|p| p.file.as_ref()) {
        Some(f) => format!("{:08x}", rf_formats::hash::joaat(&f.display().to_string().to_lowercase())),
        None => "unsaved".into(),
    };
    Some(dirs::config_dir()?.join("RedForge").join("autosave").join(key))
}

/// "12 minutes ago".
fn ago(time: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    match now.saturating_sub(time) / 60 {
        0 => "a moment ago".into(),
        1 => "a minute ago".into(),
        m if m < 120 => format!("{m} minutes ago"),
        m if m < 48 * 60 => format!("{} hours ago", m / 60),
        m => format!("{} days ago", m / (24 * 60)),
    }
}

/// Whether a file can join a project: a game file, an XML export of one, an
/// animation being made, or a folder of them.
pub fn can_add(file: &Path) -> bool {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    file.is_dir()
        || rf_editor::project::is_game_file(file)
        || rf_editor::project::is_animation(file)
        || Kind::of_xml_name(&name).is_some()
}

/// An XML export (`x.ydr.xml`, Sollumz's) as its game file,
/// written next to it (with what's in its folder, the textures).
fn convert_xml(hashes: &HashIndex, file: &Path) -> Result<PathBuf, String> {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let xml = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let base = name.strip_suffix(".xml").unwrap_or(&name);
    let base = base.strip_suffix(".rsc").or(base.strip_suffix(".pso")).or(base.strip_suffix(".rbf")).unwrap_or(base);
    let dir = file.parent().unwrap_or(Path::new(""));
    let cx = XmlContext { hashes, folder: Some(externals_folder(dir, base)) };
    let data = formats::from_xml(&name, &xml, &cx).map_err(|e| e.to_string())?;
    // (Sollumz's interiors lack what the game's have.)
    let data = if base.to_lowercase().ends_with(".ytyp") { formats::meta::fix_sollumz_ytyp(data) } else { data };
    let to = dir.join(base);
    std::fs::write(&to, data).map_err(|e| e.to_string())?;
    Ok(to)
}

/// Files go in groups by what they are, as in the C#'s pane, with an icon
/// for the group and one for its files; the last group takes everything else.
const GROUPS: [(&str, &[&str], &str, &str); 9] = [
    ("Maps", &["ymap"], icon::MAP_TRIFOLD, icon::MAP_PIN),
    ("Archetypes", &["ytyp"], icon::STACK, icon::FILE_CODE),
    ("Models", &["ydr", "ydd", "yft"], icon::CUBE, icon::CUBE),
    ("Textures", &["ytd"], icon::IMAGE, icon::IMAGE),
    ("Collisions", &["ybn"], icon::CUBE_TRANSPARENT, icon::CUBE_TRANSPARENT),
    ("Other", &[], icon::FILES, icon::FILE),
    // Last, for the groups' numbers (kept for the folded ones) to stay.
    ("Animations", &["json"], icon::PERSON_ARMS_SPREAD, icon::PERSON_ARMS_SPREAD),
    ("Navmeshes", &["ynv"], icon::FOOTPRINTS, icon::POLYGON),
    // The game's zones edited, and zones of the project's own: `amv_zone_<n>`'s
    // ymt and ytd (see `group_of`).
    ("Ambient zones", &[], icon::SUN_DIM, icon::BOUNDING_BOX),
];

/// The group of the ambient mask volume zones' files.
const AMBIENT_ZONES: usize = 8;

/// The group of what has none of its own.
const OTHER: usize = 5;

fn group_of(name: &str) -> usize {
    if name.to_lowercase().starts_with("amv_zone_") {
        return AMBIENT_ZONES;
    }
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    GROUPS.iter().position(|g| g.1.contains(&ext.as_str())).unwrap_or(OTHER)
}

/// Where a file is: its folder in the project's, or the whole folder when
/// it's somewhere else.
fn folder_text(root: Option<&Path>, path: Option<&Path>) -> String {
    let Some(path) = path else { return "not saved".into() };
    let dir = path.parent().unwrap_or(Path::new(""));
    match root.and_then(|r| dir.strip_prefix(r).ok()) {
        Some(rel) => rel.display().to_string(),
        None => dir.display().to_string(),
    }
}

/// A row's identity, for the selection.
fn entry_key(e: &ProjectEntry) -> String {
    match &e.path {
        Some(p) => p.display().to_string(),
        None => e.name.clone(),
    }
}

/// Something that waits for "close the project?" or "discard unsaved changes?".
enum Pending {
    Open(PathBuf),
    Close,
    /// A new project, in place of the one open.
    New,
    /// A file out of the project, its unsaved changes lost.
    Remove(ProjectEntry),
    App(Ask),
}

/// What the app asks about when files have unsaved changes, and does once the
/// answer is yes ([`ProjectPane::update`] returns it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Quit,
    /// File > Game folder…: the game loads again, without the changes.
    GameFolder,
}

/// Whether two paths are the same file.
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn file_name(file: &Path) -> String {
    file.file_stem().unwrap_or(file.as_os_str()).to_string_lossy().into_owned()
}

#[derive(Default)]
pub struct ProjectPane {
    /// The last thing the pane has to say, and whether it's a problem.
    status: Option<(String, bool)>,
    new_map_name: String,
    confirm: Option<Pending>,
    /// The export form, filled from the project when it opens.
    export: Option<ExportForm>,
    filter: String,
    collapsed: HashSet<usize>,
    /// The selected files ([`entry_key`]).
    selected: HashSet<String>,
    /// A ymap just picked in the list (by name hash), for the Hierarchy to show.
    pub picked_map: Option<u32>,
    /// An animation of the project asked for (double click, or Open): the
    /// app opens it in the animation editor and takes this.
    pub open_animation: Option<PathBuf>,
    /// The Pause map entry was opened: its tab.
    pub open_pause_map: bool,
    /// The animations open in the editor with changes not saved (the app
    /// says each frame): an export bakes them as last saved, and says so.
    pub unsaved_animations: Vec<PathBuf>,
    /// Whether the last project was opened again at start.
    started: bool,
    /// The ymap new things go in, as last kept in the project.
    target: Option<u32>,
    /// What saving or exporting did, for the app to show (and whether it
    /// failed).
    pub toast: Option<(String, bool)>,
    /// The Export window (File › Export settings…) is open.
    pub export_open: bool,
    /// An export found no resources folder: the Export window says so.
    export_needs_folder: bool,
    /// How tall the RedM resource card and the status were last frame:
    /// the files' list takes the rest.
    bottom_height: f32,
    /// When the changed files were last autosaved.
    autosaved: Option<Instant>,
    /// An autosave found when the project opened, to ask about.
    restore: Option<(PathBuf, rf_editor::autosave::Autosave)>,
    /// The project's files that aren't there, and when that was looked at.
    missing: HashSet<PathBuf>,
    checked: Option<Instant>,
    /// The export going on.
    exporting: Option<Exporting>,
    /// What to do once it's done: it was asked for meanwhile, or it's what the
    /// project was saved for.
    after_export: Option<Pending>,
}

#[derive(Default, Clone)]
struct ExportForm {
    resource: String,
    folder: String,
    author: String,
    version: String,
    description: String,
    /// The number of the zone of ambient mask volumes the export bakes.
    amv_zone: String,
    /// Whether the rooms get time cycles without the fog outdoors.
    no_fog: bool,
}

impl ProjectPane {
    /// Every frame, whether the pane shows or not: at start, the project to
    /// open (`incoming`, from the command line) or the last one; then the
    /// projects opened from outside (the file manager, dropped on the
    /// window), and the question before closing the open one, or before what
    /// the app [asked](Self::ask) about, which it returns once the answer is
    /// yes.
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        editor: &mut Editor,
        settings: &mut Settings,
        incoming: Option<PathBuf>,
    ) -> Option<Ask> {
        if !std::mem::replace(&mut self.started, true) {
            match incoming {
                Some(file) => self.open(editor, settings, &file),
                None => self.reopen(editor, settings),
            }
        } else if let Some(file) = incoming {
            self.open_from_outside(editor, settings, file);
        }
        self.keep_target(editor);
        self.autosave(editor);
        self.restore_ui(ctx, editor);
        if self.exporting.is_some() {
            return self.exporting_ui(ctx, editor, settings);
        }
        self.confirm_ui(ctx, editor, settings)
    }

    /// The export going on: its window, then what it did, and what waited for
    /// it (not when it failed: that's to be seen).
    fn exporting_ui(&mut self, ctx: &egui::Context, editor: &mut Editor, settings: &mut Settings) -> Option<Ask> {
        let exporting = self.exporting.as_ref()?;
        let Some(result) = exporting.poll() else {
            exporting.ui(ctx);
            return None;
        };
        let exporting = self.exporting.take()?;
        let after = self.after_export.take();
        match result {
            Ok(done) => self.exported(editor, &exporting, done),
            Err(e) if e == STOPPED => {
                let text = format!("Export stopped: {} is as it was", exporting.name);
                self.tell(text.clone(), false);
                self.toast = Some((text, false));
            }
            Err(e) => {
                self.fail(format!("The export failed: {e}"));
                return None;
            }
        }
        // Something changed meanwhile (from Blender): that's asked about.
        if editor.has_unsaved() {
            self.confirm = after;
            return None;
        }
        self.go(after?, editor, settings)
    }

    /// Whether an export is going on: nothing else is done with the project
    /// meanwhile.
    pub fn is_exporting(&self) -> bool {
        self.exporting.is_some()
    }

    /// Does what was asked about.
    fn go(&mut self, pending: Pending, editor: &mut Editor, settings: &mut Settings) -> Option<Ask> {
        match pending {
            Pending::Open(file) => self.open(editor, settings, &file),
            Pending::Close => self.close(editor, settings),
            Pending::New => self.new_project(editor, settings),
            Pending::Remove(e) => self.remove(editor, &e),
            Pending::App(what) => return Some(what),
        }
        None
    }

    /// Every couple of minutes while files have unsaved changes: them, where
    /// [`ProjectPane::restore_ui`] finds them if RedForge closes first.
    fn autosave(&mut self, editor: &Editor) {
        if !editor.has_unsaved() || self.restore.is_some() || testing() {
            return;
        }
        if self.autosaved.is_some_and(|t| t.elapsed() < AUTOSAVE_EVERY) {
            return;
        }
        self.autosaved = Some(Instant::now());
        let Some(dir) = autosave_dir(editor) else { return };
        let project = editor.project.as_ref().and_then(|p| p.file.clone());
        if let Err(e) = editor.autosave(&dir, project.as_deref()) {
            log::warn!("autosaving: {e}");
        }
    }

    /// The autosave goes: the changes were saved, or let go.
    fn clear_autosave(&mut self, editor: &Editor) {
        if let Some(dir) = autosave_dir(editor) {
            let _ = std::fs::remove_dir_all(dir);
        }
        self.autosaved = None;
    }

    /// Just opened (or started without a project): an autosave left from
    /// last time is asked about.
    fn find_autosave(&mut self, editor: &Editor) {
        if testing() {
            return;
        }
        let Some(dir) = autosave_dir(editor) else { return };
        if let Some(a) = rf_editor::autosave::Autosave::read(&dir).filter(|a| !a.files.is_empty()) {
            self.restore = Some((dir, a));
        }
    }

    /// "Restore unsaved changes?", for an autosave found.
    fn restore_ui(&mut self, ctx: &egui::Context, editor: &mut Editor) {
        let Some((dir, found)) = &self.restore else { return };
        let what = match editor.project.as_ref() {
            Some(p) => format!("{} of {}", crate::map::tools::count(found.files.len(), "file"), p.name()),
            None => crate::map::tools::count(found.files.len(), "file"),
        };
        let names: Vec<&str> =
            found.files.iter().take(5).map(|f| f.name.rsplit('/').next().unwrap_or(&f.name)).collect();
        let (mut restore, mut discard) = (false, false);
        let modal = egui::Modal::new(egui::Id::new("restore-autosave")).frame(theme::card(20)).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::CLOCK_COUNTER_CLOCKWISE).size(26.0).color(theme::ACCENT));
                ui.vertical(|ui| {
                    ui.label(RichText::new("Restore unsaved changes?").font(theme::heading(theme::SIZE + 4.0)));
                    ui.label(
                        RichText::new(format!(
                            "RedForge closed before saving {what}. They were autosaved {}.",
                            ago(found.time)
                        ))
                        .color(theme::WEAK),
                    );
                    ui.label(RichText::new(names.join(", ")).small().color(theme::WEAK));
                });
            });
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                restore = ui.add(theme::primary("Restore")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter));
                discard = ui.add(theme::secondary("Discard")).clicked();
            });
        });
        let dir = dir.clone();
        if restore {
            self.restore = None;
            match editor.restore_autosave(&dir) {
                Ok(n) => {
                    let done = format!("Restored the unsaved changes of {}", crate::map::tools::count(n, "file"));
                    self.tell(done.clone(), false);
                    self.toast = Some((done, false));
                }
                Err(e) => self.fail(format!("Restoring the autosave: {e}")),
            }
        } else if discard {
            self.restore = None;
            let _ = std::fs::remove_dir_all(&dir);
        } else if modal.should_close() {
            // Asked again next time.
            self.restore = None;
        }
    }

    /// The ymap new things go in, when it changes: kept in the project, to
    /// choose it again when the project opens.
    fn keep_target(&mut self, editor: &mut Editor) {
        if editor.target == self.target || editor.project.is_none() {
            return;
        }
        self.target = editor.target;
        let name = editor.target.and_then(|t| map_names(editor).into_iter().find(|m| m.0 == t)).map(|m| m.1);
        let Some(p) = &mut editor.project else { return };
        let changed = match name {
            Some(n) => p.export.insert(PLACE_IN.into(), n.clone()).as_ref() != Some(&n),
            None => p.export.remove(PLACE_IN).is_some(),
        };
        if changed && p.file.is_some() {
            let _ = editor.save_project_file();
        }
    }

    /// Just opened: the ymap new things go in, as kept, or the only one.
    fn restore_target(&mut self, editor: &mut Editor) {
        let maps = map_names(editor);
        let kept = editor.project.as_ref().and_then(|p| p.export.get(PLACE_IN)).cloned();
        let kept = kept.and_then(|n| maps.iter().find(|m| m.1.eq_ignore_ascii_case(&n)));
        let only = (maps.len() == 1).then(|| &maps[0]);
        editor.target = kept.or(only).map(|m| m.0);
        self.target = editor.target;
    }

    /// Asks before `what`, as files have unsaved changes.
    pub fn ask(&mut self, what: Ask) {
        match self.exporting {
            Some(_) => self.after_export = Some(Pending::App(what)),
            None => self.confirm = Some(Pending::App(what)),
        }
    }

    /// A project opened from outside RedForge: the open project closes, if
    /// the answer is yes.
    fn open_from_outside(&mut self, editor: &mut Editor, settings: &mut Settings, file: PathBuf) {
        let open = editor.project.as_ref().and_then(|p| p.file.clone());
        if open.as_deref().is_some_and(|f| same_file(f, &file)) {
            self.tell(format!("{} is open already", file_name(&file)), false);
        } else if self.exporting.is_some() {
            self.after_export = Some(Pending::Open(file));
        } else if editor.project.is_some() || editor.has_unsaved() {
            self.confirm = Some(Pending::Open(file));
        } else {
            self.open(editor, settings, &file);
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, settings: &mut Settings) {
        self.header(ui, editor, settings);
        ui.add_space(theme::SP_S);
        ui.horizontal_wrapped(|ui| {
            let tip = "Game files, their XML from Sollumz (converted), or animations made here \
                       (.rfanim.json); you can drop them on the window too";
            if crate::ui::secondary(ui, icon::FILE_PLUS, "Add files…").on_hover_text(tip).clicked() {
                let mut dialog = rfd::FileDialog::new().add_filter(
                    "Game files and their XML",
                    &["ymap", "ytyp", "ydr", "ydd", "yft", "ytd", "ybn", "ynv", "ymf", "xml", "json"],
                );
                if let Some(dir) = editor.project.as_ref().and_then(|p| p.dir()) {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(files) = dialog.pick_files() {
                    self.add_files(editor, settings, files);
                }
            }
            if crate::ui::secondary(ui, icon::FOLDER_PLUS, "Add folder…")
                .on_hover_text("Its game files and its subfolders' are in the project")
                .clicked()
                && let Some(folder) = rfd::FileDialog::new().pick_folder()
            {
                let problems = editor.add_project_folder(&folder);
                self.after_load(editor, problems);
            }
        });
        ui.horizontal(|ui| {
            let suggested = suggested_map_name(editor);
            let button_w = 104.0;
            let width = (ui.available_width() - button_w - ui.spacing().item_spacing.x).max(80.0);
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.new_map_name)
                    .hint_text(&suggested)
                    .desired_width(width)
                    .min_size(egui::vec2(width, theme::H_BUTTON))
                    .vertical_align(egui::Align::Center),
            );
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let made = crate::ui::secondary(ui, icon::MAP_PIN, "New ymap")
                .on_hover_text("An empty ymap to place things in (the name in the field, or the one it suggests)")
                .clicked();
            if made || enter {
                let name = match self.new_map_name.trim() {
                    "" => suggested,
                    n => n.to_owned(),
                };
                match editor.new_map(&name) {
                    Ok(_) => {
                        let done = format!("Made {name}.ymap: new things go in it");
                        self.tell(done.clone(), false);
                        self.toast = Some((done, false));
                        self.new_map_name.clear();
                    }
                    Err(e) => self.fail(e),
                }
            }
        });
        ui.add_space(theme::SP_XS);
        ui.separator();

        let entries = editor.project_entries();
        // Which files aren't there any more (looked at now and then).
        if self.checked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.checked = Some(Instant::now());
            self.missing = entries.iter().filter_map(|e| e.path.clone()).filter(|p| !p.exists()).collect();
        }
        if entries.is_empty() {
            ui.label(RichText::new("No files yet: edit the map, make a ymap, or add files.").weak());
            let recent = recent(settings);
            if editor.project.is_none() && !recent.is_empty() {
                ui.label(RichText::new("Recent projects").strong());
                for file in recent.iter().take(6) {
                    let name = file.file_stem().unwrap_or_default().to_string_lossy();
                    if ui.link(name).on_hover_text(file.display().to_string()).clicked() {
                        self.open_asking(editor, settings, file.clone());
                    }
                }
            }
        } else {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Search files"));
        }
        let filter = self.filter.trim().to_lowercase();
        let root = editor.project.as_ref().and_then(|p| p.dir()).map(Path::to_path_buf);
        let list_height = (ui.available_height() - self.bottom_height - 12.0).max(72.0);
        egui::ScrollArea::vertical().id_salt("project-files").max_height(list_height).show(ui, |ui| {
            for (g, (name, _, glyph, _)) in GROUPS.iter().enumerate() {
                let mut rows: Vec<&ProjectEntry> = entries
                    .iter()
                    .filter(|e| {
                        group_of(&e.name) == g && (filter.is_empty() || e.name.to_lowercase().contains(&filter))
                    })
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                rows.sort_by_key(|e| e.name.to_lowercase());
                // Collapsed groups show their header only, unless searching.
                let open = !self.collapsed.contains(&g) || !filter.is_empty();
                let click = theme::section(ui, open, glyph, name, rows.len());
                if click.clicked() && !self.collapsed.remove(&g) {
                    self.collapsed.insert(g);
                }
                if open {
                    for e in rows {
                        self.entry_ui(ui, editor, settings, e, root.as_deref());
                    }
                }
            }
        });
        let bottom = ui.scope(|ui| {
            ui.add_space(theme::SP_S);
            self.export_card(ui, editor, settings);
            if let Some((text, bad)) = &self.status {
                ui.add_space(theme::SP_S);
                let (tone, glyph) = match bad {
                    true => (crate::ui::Tone::Warn, icon::WARNING),
                    false => (crate::ui::Tone::Neutral, icon::INFO),
                };
                if crate::ui::notice(ui, tone, glyph, text) {
                    self.status = None;
                }
            }
        });
        self.bottom_height = bottom.response.rect.height();
    }

    fn entry_ui(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut Editor,
        settings: &mut Settings,
        e: &ProjectEntry,
        root: Option<&Path>,
    ) {
        let missing = e.path.as_ref().is_some_and(|p| self.missing.contains(p));
        // Where new objects go: this ymap (its pin on), or an interior placed in it.
        let into = match e.doc {
            Some(DocKey::Map(name)) if editor.target == Some(name) => match Target::of(editor) {
                Target::Interior { interior, .. } => Some(Some(interior)),
                Target::Map(_) => Some(None),
                Target::Nowhere => None,
            },
            _ => None,
        };
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            if let Some(DocKey::Map(name)) = e.doc {
                let (state, tip) = match &into {
                    Some(None) => (
                        crate::ui::Pin::On,
                        "New objects go into this ymap: the ones placed, pasted and painted.\nInto, over the map, \
                         chooses another ymap or an interior"
                            .to_owned(),
                    ),
                    Some(Some(interior)) => (
                        crate::ui::Pin::Inside,
                        format!(
                            "New objects go into {interior}, an interior placed in this ymap.\nClick to put them in \
                             this ymap itself"
                        ),
                    ),
                    None => (
                        crate::ui::Pin::Off,
                        "Click so that new objects go into this ymap: the ones placed, pasted and painted".to_owned(),
                    ),
                };
                if crate::ui::pin(ui, state, &tip).clicked() {
                    editor.target = Some(name);
                    editor.place_interior = None;
                }
            }
            let tip = match &e.path {
                Some(p) => p.display().to_string(),
                None => "Changed game file, not saved to disk yet".into(),
            };
            let key = entry_key(e);
            let name = format!("{}{}", e.name, if e.dirty { "  •" } else { "" });
            let mut folder =
                if missing { "missing: right click to locate it".into() } else { folder_text(root, e.path.as_deref()) };
            if !missing && let Some(here) = &into {
                // (short: a long name leaves the note little room)
                let what = match here {
                    None => "new objects".to_owned(),
                    Some(interior) => format!("new objects: {interior}"),
                };
                folder = if folder.is_empty() { what } else { format!("{what} · {folder}") };
            }
            let glyph = if missing { icon::WARNING } else { GROUPS[group_of(&e.name)].3 };
            let row = theme::row(ui, self.selected.contains(&key), glyph, &name, &folder).on_hover_text(tip);
            if row.clicked() {
                if ui.input(|i| i.modifiers.command) {
                    if !self.selected.remove(&key) {
                        self.selected.insert(key);
                    }
                } else {
                    self.selected = HashSet::from([key]);
                }
                // A ymap picked shows in the Hierarchy (until the map's selection changes).
                if let Some(DocKey::Map(name)) = e.doc {
                    self.picked_map = Some(name);
                }
            }
            let pause_map = e.doc == Some(DocKey::PauseMap);
            if pause_map && row.double_clicked() {
                self.open_pause_map = true;
            }
            let animation = e.path.as_ref().filter(|p| rf_editor::project::is_animation(p) && !missing);
            if let Some(file) = animation
                && row.double_clicked()
            {
                self.open_animation = Some(file.clone());
            }
            row.context_menu(|ui| {
                if let Some(file) = animation
                    && ui.button("Open").on_hover_text("In the animation editor (or double click)").clicked()
                {
                    self.open_animation = Some(file.clone());
                    ui.close();
                }
                if pause_map && ui.button("Open").on_hover_text("The Pause map tab (or double click)").clicked() {
                    self.open_pause_map = true;
                    ui.close();
                }
                if let Some(doc) = e.doc {
                    if ui.button("Save").clicked() {
                        match editor.save_path(doc) {
                            Some(path) => self.report(editor.save_doc(doc, &path).map(|_| format!("Saved {}", e.name))),
                            None => self.save_as(editor, doc, &e.name),
                        }
                        ui.close();
                    }
                    // The pause map is saved in the .rfproj.
                    if !pause_map && ui.button("Save as…").clicked() {
                        self.save_as(editor, doc, &e.name);
                        ui.close();
                    }
                }
                if missing && ui.button("Locate…").on_hover_text("Where the file is now").clicked() {
                    let ext =
                        Path::new(&e.name).extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                    if let Some(found) =
                        rfd::FileDialog::new().set_file_name(&e.name).add_filter(&ext, &[&ext]).pick_file()
                    {
                        editor.remove_from_project(e);
                        self.add_files(editor, settings, vec![found]);
                    }
                    ui.close();
                }
                if ui.button("Remove from project").on_hover_text("The game's file is used again").clicked() {
                    if e.dirty {
                        self.confirm = Some(Pending::Remove(e.clone()));
                    } else {
                        self.remove(editor, e);
                    }
                    ui.close();
                }
            });
        });
    }

    /// New… (the pane's and File's): asks first when the open project has
    /// unsaved changes.
    pub fn new_asking(&mut self, editor: &mut Editor, settings: &mut Settings) {
        if editor.project.is_some() && editor.has_unsaved() {
            self.confirm = Some(Pending::New);
        } else {
            self.new_project(editor, settings);
        }
    }

    /// Open…: a project chosen in a dialog.
    pub fn open_dialog(&mut self, editor: &mut Editor, settings: &mut Settings) {
        if let Some(file) = rfd::FileDialog::new().add_filter("RedForge project", &["rfproj"]).pick_file() {
            self.open_asking(editor, settings, file);
        }
    }

    /// Close: asks first when files have unsaved changes.
    pub fn close_asking(&mut self, editor: &mut Editor, settings: &mut Settings) {
        if editor.project.is_none() {
            return;
        }
        if editor.has_unsaved() {
            self.confirm = Some(Pending::Close);
        } else {
            self.close(editor, settings);
        }
    }

    /// Files and folders added (dropped on the window, or Add files…): game
    /// files join the project, copied into its folder when they're elsewhere
    /// (unless More says not to); XML exports (`x.ydr.xml`) as their game
    /// file, converted next to them; folders with what's in them.
    pub fn add_files(&mut self, editor: &mut Editor, settings: &mut Settings, paths: Vec<PathBuf>) {
        let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| p.is_dir());
        let mut problems = Vec::new();
        for f in &folders {
            problems.extend(editor.add_project_folder(f));
        }
        let (mut games, mut converted) = (Vec::new(), 0);
        for file in files {
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if Kind::of_xml_name(&name).is_some() {
                match convert_xml(editor.hashes(), &file) {
                    Ok(game_file) => {
                        games.push(game_file);
                        converted += 1;
                    }
                    Err(e) => problems.push(format!("{name}: {e}")),
                }
            } else if rf_editor::project::is_game_file(&file) || rf_editor::project::is_animation(&file) {
                games.push(file);
            } else {
                problems.push(format!("{name} isn't a game file"));
            }
        }
        // Into the project's folder, when it has one.
        let dir = editor.project.as_ref().and_then(|p| p.dir()).map(Path::to_path_buf);
        let mut copied = 0;
        if settings.get(COPY_ADDED) != Some("false")
            && let Some(dir) = &dir
        {
            for f in &mut games {
                let Some(name) = f.file_name().filter(|_| !f.starts_with(dir)) else { continue };
                let to = dir.join(name);
                match std::fs::copy(&*f, &to) {
                    Ok(_) => {
                        *f = to;
                        copied += 1;
                    }
                    Err(e) => problems.push(format!("copying {}: {e}", f.display())),
                }
            }
        }
        let added = games.len();
        if !games.is_empty() {
            problems.extend(editor.add_project_files(&games));
        }
        if !folders.is_empty() || added > 0 {
            let _ = editor.save_project_file();
        }
        let mut done = vec![format!("Added {}", crate::map::tools::count(added + folders.len(), "file"))];
        if folders.len() == 1 && added == 0 {
            done = vec!["Added the folder".into()];
        }
        if converted > 0 {
            done.push(format!("{converted} converted from XML"));
        }
        if copied > 0 {
            done.push(format!("{copied} copied into the project's folder"));
        }
        let done = done.join(", ");
        if problems.is_empty() {
            self.tell(done.clone(), false);
            self.toast = Some((done, false));
        } else {
            self.tell(format!("{done}\n{}", problems.join("\n")), true);
            self.toast = Some((format!("{done}; {}", problems[0]), true));
        }
    }

    /// Whether a question waits for an answer, or an export is going on.
    pub fn asking(&self) -> bool {
        self.confirm.is_some() || self.exporting.is_some()
    }

    /// Export (File's, Ctrl+E): saves first, and exports as the RedM
    /// resource section says.
    pub fn export_now(&mut self, editor: &mut Editor, settings: &mut Settings) {
        self.export(editor, settings, false);
    }

    /// Asks where the new project goes, and makes it: empty, as the one open
    /// closes, or with what's edited now when none is.
    fn new_project(&mut self, editor: &mut Editor, settings: &mut Settings) {
        let Some(file) = rfd::FileDialog::new().add_filter("RedForge project", &["rfproj"]).save_file() else {
            return;
        };
        let file = with_extension(file, "rfproj");
        if editor.project.is_some() {
            self.close(editor, settings);
        }
        let made = editor.new_project(&file);
        if made.is_ok() {
            remember(settings, &file);
        }
        self.export = None;
        self.restore_target(editor);
        self.report(made.map(|_| "Project made".into()));
    }

    fn remove(&mut self, editor: &mut Editor, e: &ProjectEntry) {
        editor.remove_from_project(e);
        self.report(editor.save_project_file().map(|_| format!("Removed {}", e.name)));
    }

    fn save_as(&mut self, editor: &mut Editor, doc: DocKey, name: &str) {
        // The pause map goes in the project's .rfproj, which isn't saved yet.
        let name = if doc == DocKey::PauseMap { "project.rfproj" } else { name };
        let ext = Path::new(name).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let mut dialog = rfd::FileDialog::new().set_file_name(name).add_filter(&ext, &[&ext]);
        if let Some(dir) = editor.project.as_ref().and_then(|p| p.dir()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.save_file() {
            self.report(editor.save_doc(doc, &path).map(|_| format!("Saved {name}")));
        }
    }

    fn open(&mut self, editor: &mut Editor, settings: &mut Settings, file: &Path) {
        let t = Instant::now();
        let opened = editor.open_project(file);
        log::info!("{} opened ({:.2?})", file.display(), t.elapsed());
        match opened {
            Ok(problems) => {
                remember(settings, file);
                self.after_load(editor, problems);
            }
            Err(e) => self.tell(e, true),
        }
        self.export = None;
        self.selected.clear();
        self.restore_target(editor);
        self.autosaved = None;
        self.find_autosave(editor);
    }

    fn close(&mut self, editor: &mut Editor, settings: &mut Settings) {
        editor.close_project();
        settings.set(LAST, "");
        self.export = None;
        self.selected.clear();
    }

    /// At start: the project `REDFORGE_PROJECT` names (for testing, not
    /// remembered), or the last one, as the C# does.
    fn reopen(&mut self, editor: &mut Editor, settings: &mut Settings) {
        if let Ok(file) = std::env::var("REDFORGE_PROJECT") {
            let t = Instant::now();
            let opened = editor.open_project(Path::new(&file));
            log::info!("{file} opened ({:.2?})", t.elapsed());
            match opened {
                Ok(problems) => self.after_load(editor, problems),
                Err(e) => self.tell(e, true),
            }
            self.restore_target(editor);
            self.find_autosave(editor);
            return;
        }
        let last = settings.get(LAST).map(PathBuf::from).filter(|f| f.is_file());
        if settings.get(REOPEN_LAST) != Some("false")
            && let Some(file) = last
        {
            self.open(editor, settings, &file);
        } else {
            self.find_autosave(editor);
        }
    }

    fn after_load(&mut self, editor: &mut Editor, problems: Vec<String>) {
        let _ = editor.save_project_file();
        let bad = !problems.is_empty();
        let text = match bad {
            false => format!("{} files in the project", editor.project_entries().len()),
            true => problems.join("\n"),
        };
        self.tell(text, bad);
    }

    fn report(&mut self, result: Result<String, String>) {
        match result {
            Ok(s) => self.tell(s, false),
            Err(e) => self.tell(e, true),
        }
    }

    /// What the pane says under the export card, until closed or replaced;
    /// `bad` for a problem.
    fn tell(&mut self, text: impl Into<String>, bad: bool) {
        self.status = Some((text.into(), bad));
    }

    /// Saves every changed file (asking where the project goes if it has no
    /// file yet), then exports if the project says so.
    pub fn save_all(&mut self, editor: &mut Editor, settings: &mut Settings) {
        if editor.project.as_ref().is_none_or(|p| p.file.is_none()) && editor.has_unsaved() {
            let Some(file) = rfd::FileDialog::new()
                .set_title("Where the project goes (its files are saved next to it)")
                .add_filter("RedForge project", &["rfproj"])
                .save_file()
            else {
                return;
            };
            let file = with_extension(file, "rfproj");
            if let Err(e) = editor.new_project(&file) {
                self.tell(e, true);
                return;
            }
            remember(settings, &file);
        }
        let changed = editor.project_entries().iter().filter(|e| e.dirty).count();
        match editor.save_all() {
            Ok(homeless) if homeless.is_empty() => {
                let saved = match changed {
                    0 => "Nothing to save".to_owned(),
                    n => format!("Saved {}", crate::map::tools::count(n, "file")),
                };
                self.tell(saved.clone(), false);
                self.toast = Some((saved, false));
                let on_save =
                    editor.project.as_ref().is_some_and(|p| p.export.get("onSave").is_some_and(|v| v == "true"));
                if on_save {
                    self.export(editor, settings, true);
                }
                if !editor.has_unsaved() {
                    self.clear_autosave(editor);
                }
            }
            Ok(homeless) => {
                self.fail(format!("{} have nowhere to go", crate::map::tools::count(homeless.len(), "file")))
            }
            Err(e) => self.fail(e),
        }
    }

    /// Opens a project from the pane, asking first if files have unsaved
    /// changes.
    pub fn open_asking(&mut self, editor: &mut Editor, settings: &mut Settings, file: PathBuf) {
        if editor.has_unsaved() {
            self.confirm = Some(Pending::Open(file));
        } else {
            self.open(editor, settings, &file);
        }
    }

    /// "Open X? Y will be closed", with saving first when files have unsaved
    /// changes.
    fn confirm_ui(&mut self, ctx: &egui::Context, editor: &mut Editor, settings: &mut Settings) -> Option<Ask> {
        let pending = self.confirm.as_ref()?;
        let open = editor.project.as_ref().map(|p| p.name());
        let unsaved = editor.has_unsaved();
        let (title, go, save) = match pending {
            Pending::Open(file) => (format!("Open {}?", file_name(file)), "Open", "Save and open"),
            Pending::Close => {
                (format!("Close {}?", open.as_deref().unwrap_or("the project")), "Close", "Save and close")
            }
            Pending::New => ("A new project?".into(), "Continue", "Save and continue"),
            Pending::Remove(e) => (format!("Remove {} from the project?", e.name), "Remove", ""),
            Pending::App(Ask::Quit) => ("Quit RedForge?".into(), "Quit", "Save and quit"),
            Pending::App(Ask::GameFolder) => ("Change the game folder?".into(), "Continue", "Save and continue"),
        };
        // Removing a file lets its changes go: nothing to save first.
        let unsaved = unsaved && !matches!(pending, Pending::Remove(_));
        let mut text = match (pending, &open) {
            (Pending::Remove(_), _) => {
                vec!["Its unsaved changes are lost, the game's file is used again, and undo starts over.".into()]
            }
            (Pending::Open(_) | Pending::New, Some(name)) => vec![format!("{name} will be closed.")],
            (Pending::App(Ask::GameFolder), _) => vec!["The game loads again, and changes not saved are lost.".into()],
            _ => vec![],
        };
        if unsaved {
            text.push(
                if open.is_some() {
                    "Some of its files have unsaved changes."
                } else {
                    "Some files have unsaved changes."
                }
                .into(),
            );
        }
        let text = text.join(" ");
        // Which files, as the C# lists them.
        let dirty: Vec<String> = editor.project_entries().into_iter().filter(|e| e.dirty).map(|e| e.name).collect();
        let files = match dirty.len() {
            0 => String::new(),
            n if n <= 5 => dirty.join(", "),
            n => format!("{} and {} more", dirty[..4].join(", "), n - 4),
        };
        #[derive(PartialEq)]
        enum Answer {
            Save,
            Go,
            Cancel,
        }
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::new("close-project")).frame(theme::card(20)).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.horizontal(|ui| {
                let glyph = if unsaved { icon::WARNING } else { icon::FOLDER_OPEN };
                ui.label(RichText::new(glyph).size(26.0).color(theme::ACCENT));
                ui.vertical(|ui| {
                    ui.label(RichText::new(&title).font(theme::heading(theme::SIZE + 4.0)));
                    if !text.is_empty() {
                        ui.label(RichText::new(&text).color(theme::WEAK));
                    }
                    if unsaved && !files.is_empty() {
                        ui.label(RichText::new(&files).small().color(theme::WEAK));
                    }
                });
            });
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if unsaved {
                    if ui.add(theme::primary(save)).clicked() {
                        answer = Some(Answer::Save);
                    }
                    if ui.add(theme::secondary("Don't save")).clicked() {
                        answer = Some(Answer::Go);
                    }
                } else if ui.add(theme::primary(go)).clicked() {
                    answer = Some(Answer::Go);
                }
                if ui.add(theme::secondary("Cancel")).clicked() {
                    answer = Some(Answer::Cancel);
                }
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(Answer::Cancel);
        }
        let answer = answer?;
        let pending = self.confirm.take();
        if answer == Answer::Cancel {
            return None;
        }
        if answer == Answer::Save {
            self.save_all(editor, settings);
            // Not saved (cancelled, or it failed): the project stays.
            if editor.has_unsaved() {
                return None;
            }
        } else if unsaved {
            // "Don't save": the changes are let go, autosaved ones too.
            self.clear_autosave(editor);
        }
        // Saving exports too, if the project says so: first that.
        if self.exporting.is_some() {
            self.after_export = pending;
            return None;
        }
        self.go(pending?, editor, settings)
    }

    /// The export form, filled the first time from the project (and an
    /// existing resource, and the last export's folder and author).
    fn form(&mut self, editor: &Editor, settings: &Settings) -> Option<&mut ExportForm> {
        let project = editor.project.as_ref()?;
        Some(self.export.get_or_insert_with(|| {
            let saved = &project.export;
            let get = |k: &str| saved.get(k).cloned();
            let folder = get("folder").unwrap_or_else(|| settings.get(RESOURCES_FOLDER).unwrap_or_default().into());
            let resource = get("resource").unwrap_or_else(|| redm::safe_name(&project.name()));
            let existing = redm::read_info(&Path::new(&folder).join(&resource));
            let info = |k: &str| get(k).or_else(|| existing.get(k).cloned());
            ExportForm {
                author: info("author").unwrap_or_else(|| settings.get(AUTHOR).unwrap_or_default().into()),
                version: info("version").unwrap_or_else(|| "1.0.0".into()),
                description: info("description").unwrap_or_default(),
                amv_zone: get(AMV_ZONE)
                    .unwrap_or_else(|| zones::zones_in(Path::new(&folder)).number_for(&resource).to_string()),
                no_fog: get(NO_FOG).is_some_and(|v| v == "true"),
                resource,
                folder,
            }
        }))
    }

    /// The RedM resource at the pane's foot, on a card: what it is and
    /// where it goes, then Settings… (the Export window) and Export.
    fn export_card(&mut self, ui: &mut egui::Ui, editor: &mut Editor, settings: &mut Settings) {
        let Some(form) = self.form(editor, settings) else { return };
        let name = redm::safe_name(&form.resource);
        let no_folder = !Path::new(form.folder.trim()).is_dir();
        let sub = match (form.folder.trim().is_empty(), no_folder) {
            (true, _) => "No resources folder yet".to_owned(),
            (false, true) => format!("{} isn't there", form.folder.trim()),
            (false, false) => Path::new(&form.folder).join(&name).display().to_string(),
        };
        let (mut export, mut open) = (false, false);
        crate::ui::card().inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::PACKAGE).size(theme::SIZE + 4.0).color(theme::ACCENT));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(
                        egui::Label::new(RichText::new(&name).font(theme::strong(theme::SIZE)).color(theme::TEXT))
                            .truncate(),
                    );
                    let colour = if no_folder { theme::WARN_TEXT } else { theme::WEAK };
                    ui.add(egui::Label::new(RichText::new(&sub).size(theme::SIZE - 2.0).color(colour)).truncate())
                        .on_hover_text(&sub);
                });
            });
            ui.add_space(theme::SP_S);
            // Two buttons sharing the width.
            let gap = theme::SP_S;
            let w = ((ui.available_width() - gap) / 2.0).floor();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let half = egui::vec2(w, theme::H_BUTTON);
                let layout = egui::Layout::top_down_justified(egui::Align::Center);
                open = ui
                    .allocate_ui_with_layout(half, layout, |ui| {
                        crate::ui::secondary(ui, icon::SLIDERS_HORIZONTAL, "Settings…")
                    })
                    .inner
                    .on_hover_text("Export settings: name, folder, author… (File › Export settings…)")
                    .clicked();
                export = ui
                    .allocate_ui_with_layout(half, layout, |ui| crate::ui::primary(ui, icon::EXPORT, "Export"))
                    .inner
                    .on_hover_text("Export the RedM resource (Ctrl+E)")
                    .clicked();
            });
        });
        if open {
            self.export_open = true;
        }
        if export {
            self.export(editor, settings, false);
        }
    }

    /// File › Export settings…: the RedM resource's choices (kept in the
    /// project), what an export writes, and Export.
    pub fn export_window(&mut self, ctx: &egui::Context, editor: &mut Editor, settings: &mut Settings) {
        if !self.export_open {
            return;
        }
        if editor.project.is_none() {
            self.export_open = false;
            return;
        }
        let mut open = true;
        let (mut filled, mut export, mut manifest, mut on_save_to) = (None, false, false, None);
        let files = editor.project_entries().iter().filter(|e| e.path.is_some()).count();
        egui::Window::new("Export")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(theme::card(16))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                let needs_folder = self.export_needs_folder;
                let Some(form) = self.form(editor, settings) else { return };
                let Some(project) = &editor.project else { return };
                let has_interior = editor.has_interior();
                let own_zone = project.items().iter().find_map(|f| zones::own_number(f));
                use crate::ui::{self as w, Prop};
                if needs_folder && !Path::new(&form.folder).is_dir() {
                    let text = "Choose the folder the RedM resource goes in, such as the server's \
                                resources/[maps], then Export.";
                    w::banner(ui, w::Tone::Warn, icon::FOLDER_OPEN, text, None);
                    ui.add_space(theme::SP_S);
                }
                w::section(ui, "export-resource", "Resource", "", true, false, |ui| {
                    w::prop(
                        ui,
                        Prop::new("Name", "").tip("The resource's folder, and what server.cfg ensures"),
                        |ui| {
                            w::text(ui, &mut form.resource, "my_map");
                        },
                    );
                    let tip = "Where resources go, such as the server's resources/[maps]";
                    w::prop(ui, Prop::new("Folder", "").tip(tip), |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = theme::SP_XS;
                            if w::icon_button(ui, icon::FOLDER_OPEN, "Choose the folder").clicked()
                                && let Some(f) = rfd::FileDialog::new().pick_folder()
                            {
                                form.folder = f.display().to_string();
                            }
                            w::text(ui, &mut form.folder, "resources/[maps]");
                        });
                    });
                    w::prop(ui, Prop::new("Author", "").tip("In fxmanifest.lua"), |ui| {
                        w::text(ui, &mut form.author, "");
                    });
                    w::prop(ui, Prop::new("Version", "").tip("In fxmanifest.lua"), |ui| {
                        w::text(ui, &mut form.version, "1.0.0");
                    });
                    w::prop(ui, Prop::new("Description", "").tip("In fxmanifest.lua"), |ui| {
                        w::text(ui, &mut form.description, "");
                    });
                });
                // The light of the project's interiors.
                if has_interior {
                    w::section(ui, "export-interiors", "Interiors", "", true, false, |ui| {
                        let tip = "The number of the amv_zone file the export bakes for the project's interiors \
                                   (without one they are lit as outdoors by day, caves too, and their metals are \
                                   black). The game's own are 0 to 182, and it loads those after them only up to the \
                                   first one missing: 183 for the first resource on a server, 184 for the second...";
                        w::prop(ui, Prop::new("Ambient zone", "").tip(tip), |ui| match own_zone {
                            Some(n) => {
                                w::value(ui, &format!("{n}, the project's own: the export bakes none"), false);
                            }
                            None => {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = theme::SP_XS;
                                    let fill = w::secondary(ui, icon::STACK, "Fill the gaps").on_hover_text(format!(
                                        "Writes the resource {} in the resources folder, with an empty zone for each \
                                         number from {} to {}. The maps' own replace them, and none is missing \
                                         whatever maps the server has. Keep its name: it has to come before the \
                                         maps' in the alphabet.",
                                        zones::FILLER,
                                        rf_editor::amv::FIRST_FREE_ZONE,
                                        zones::FILLED_TO
                                    ));
                                    if fill.clicked() {
                                        filled = Some(match Path::new(&form.folder).is_dir() {
                                            true => zones::write_filler(Path::new(&form.folder)).map(|to| {
                                                format!(
                                                    "Wrote {}: add `ensure {}` to server.cfg and restart the server",
                                                    to.display(),
                                                    zones::FILLER
                                                )
                                            }),
                                            false => Err("Choose the resources folder first".into()),
                                        });
                                    }
                                    w::text(ui, &mut form.amv_zone, "183");
                                });
                            }
                        });
                        let tip = "The weather's fog and New Austin's dust go through walls. With this each room gets \
                                   a time cycle of the resource's own, its usual one with the fog starting past the \
                                   interior: it still shows outdoors, through the windows. The project's files stay \
                                   as they are.";
                        w::prop(ui, Prop::new("Keep the fog out", "").tip(tip), |ui| {
                            w::switch(ui, &mut form.no_fog);
                        });
                    });
                }
                w::section(ui, "export-when", "When", "", true, false, |ui| {
                    let mut on_save = project.export.get("onSave").is_some_and(|v| v == "true");
                    let tip = "Every Save all exports too";
                    w::prop(ui, Prop::new("Export on save", "").tip(tip), |ui| {
                        if w::switch(ui, &mut on_save).changed() {
                            on_save_to = Some(on_save);
                        }
                    });
                });
                // What it writes.
                let target = Path::new(&form.folder).join(redm::safe_name(&form.resource));
                let what = match files {
                    0 => "fxmanifest.lua (the project has no files yet)".to_owned(),
                    1 => "the project's file in stream/, and fxmanifest.lua".to_owned(),
                    n => format!("the project's {n} files in stream/, and fxmanifest.lua"),
                };
                let text = format!(
                    "Writes {what} to {}. An existing fxmanifest.lua is kept: only author, version, description and \
                     what the map needs are updated in it.",
                    target.display()
                );
                w::banner(ui, w::Tone::Neutral, icon::INFO, &text, None);
                ui.add_space(theme::SP_M);
                ui.horizontal(|ui| {
                    let tip = "Which ytyps the project's ymaps need, in the project's folder";
                    manifest = w::secondary(ui, icon::FILE_TEXT, "Generate _manifest.ymf").on_hover_text(tip).clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        export = w::primary(ui, icon::EXPORT, "Export").on_hover_text("Ctrl+E").clicked();
                    });
                });
            });
        if let Some(on) = on_save_to
            && let Some(p) = &mut editor.project
        {
            p.export.insert("onSave".into(), on.to_string());
            let _ = editor.save_project_file();
        }
        match filled {
            Some(Ok(text)) => {
                self.tell(text.clone(), false);
                self.toast = Some((text, false));
            }
            Some(Err(e)) => self.fail(e),
            None => {}
        }
        if manifest {
            self.generate_manifest(editor);
        }
        if export {
            self.export(editor, settings, false);
            // Started: the window has done its job.
            if self.exporting.is_some() {
                open = false;
            }
        }
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.export_open = false;
            self.export_needs_folder = false;
        }
    }

    /// The project's card: its name and file, and the ⋯ menu with New,
    /// Open, Save all and Close.
    fn header(&mut self, ui: &mut egui::Ui, editor: &mut Editor, settings: &mut Settings) {
        let name = match &editor.project {
            Some(p) => p.name(),
            None => "No project".into(),
        };
        let note = match (&editor.project, editor.project.as_ref().and_then(|p| p.file.as_ref())) {
            (_, Some(f)) => f.display().to_string(),
            (Some(_), None) => "Not saved yet".into(),
            (None, None) => "What's edited goes in a new project when it's saved".into(),
        };
        crate::ui::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // The name and the file, then the ⋯ menu at the right (as tall as the text).
                let text_w = ui.available_width() - theme::H_BUTTON - 8.0;
                ui.allocate_ui_with_layout(egui::vec2(text_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.label(RichText::new(&name).font(theme::strong(theme::SIZE + 1.0)));
                    ui.add(egui::Label::new(RichText::new(&note).small().color(theme::WEAK)).truncate())
                        .on_hover_text(&note);
                });
                let more = crate::ui::icon_button(ui, icon::DOTS_THREE, "New, open, save or close the project");
                egui::Popup::menu(&more).show(|ui| self.project_menu(ui, editor, settings));
            });
        });
    }

    /// The project card's ⋯ menu (the File menu has the same).
    fn project_menu(&mut self, ui: &mut egui::Ui, editor: &mut Editor, settings: &mut Settings) {
        use crate::commands::Cmd;
        let item = |ui: &mut egui::Ui, cmd: Cmd, enabled: bool| {
            let i = cmd.info();
            crate::ui::menu_item(ui, enabled, i.label, i.keys).on_hover_text(i.tip).clicked()
        };
        let open = editor.project.is_some();
        if item(ui, Cmd::NewProject, true) {
            self.new_asking(editor, settings);
        }
        if item(ui, Cmd::OpenProject, true) {
            self.open_dialog(editor, settings);
        }
        let recent = recent(settings);
        ui.add_enabled_ui(!recent.is_empty(), |ui| {
            ui.menu_button("Open recent", |ui| {
                for file in recent.iter().take(10) {
                    if ui.button(file_name(file)).on_hover_text(file.display().to_string()).clicked() {
                        ui.close();
                        self.open_asking(editor, settings, file.clone());
                    }
                }
            });
        });
        ui.separator();
        if item(ui, Cmd::SaveAll, true) {
            self.save_all(editor, settings);
        }
        if item(ui, Cmd::CloseProject, open) {
            self.close_asking(editor, settings);
        }
    }

    /// File > Generate _manifest.ymf: which ytyps the project's ymaps need,
    /// in the project's folder (or where the user says, with no project).
    pub fn generate_manifest(&mut self, editor: &mut Editor) {
        let path = editor
            .project
            .as_ref()
            .and_then(|p| p.dir())
            .map(|d| d.join("_manifest.ymf"))
            .or_else(|| rfd::FileDialog::new().set_file_name("_manifest.ymf").save_file());
        if let Some(path) = path {
            let result = editor.write_manifest(&path).map(|_| format!("Wrote {}", path.display()));
            self.toast = Some(match &result {
                Ok(text) => (text.clone(), false),
                Err(e) => (e.clone(), true),
            });
            self.report(result);
        }
    }

    /// Exports the project's saved files (after saving them, unless this is
    /// the export that comes with saving).
    fn export(&mut self, editor: &mut Editor, settings: &mut Settings, after_save: bool) {
        let Some(form) = self.form(editor, settings).cloned() else {
            self.tell("Make or open a project first", true);
            return;
        };
        if !after_save && editor.has_unsaved() {
            self.save_all(editor, settings);
            // Not saved; or saving exports already.
            if editor.has_unsaved() || self.exporting.is_some() {
                return;
            }
        }
        if !Path::new(&form.folder).is_dir() {
            // The one thing an export can't guess: the Export window asks for it.
            self.export_open = true;
            self.export_needs_folder = true;
            return;
        }
        self.export_needs_folder = false;
        let name = redm::safe_name(&form.resource);
        let resource = Path::new(&form.folder).join(&name);
        settings.set(RESOURCES_FOLDER, form.folder.clone());
        settings.set(AUTHOR, form.author.trim());
        // The project's _manifest.ymf, made again for what its ymaps need now.
        let manifest = editor.project_entries().into_iter().find(|e| e.name.eq_ignore_ascii_case("_manifest.ymf"));
        if let Some(path) = manifest.and_then(|e| e.path)
            && let Err(e) = editor.write_manifest(&path)
        {
            self.fail(format!("_manifest.ymf: {e}"));
            return;
        }
        // The pause map is in the .rfproj: its edited tiles go instead.
        let (files, missing): (Vec<PathBuf>, Vec<PathBuf>) = editor
            .project_entries()
            .into_iter()
            .filter(|e| e.doc != Some(DocKey::PauseMap))
            .filter_map(|e| e.path)
            .partition(|p| p.exists());
        let before: Vec<String> = editor
            .project
            .as_ref()
            .and_then(|p| p.export.get(EXPORTED))
            .map(|l| l.split('|').filter(|n| !n.is_empty()).map(str::to_owned).collect())
            .unwrap_or_default();
        let info: BTreeMap<String, String> = [
            ("author", form.author.trim()),
            ("version", form.version.trim()),
            ("description", form.description.trim()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let zone = form.amv_zone.trim().parse().unwrap_or(rf_editor::amv::FIRST_FREE_ZONE);
        let has_interior = editor.has_interior();
        let no_fog = has_interior && form.no_fog;
        if let Some(p) = &mut editor.project {
            if has_interior {
                p.export.insert(AMV_ZONE.into(), zone.to_string());
                p.export.insert(NO_FOG.into(), form.no_fog.to_string());
            }
            p.export.insert("resource".into(), name.clone());
            p.export.insert("folder".into(), form.folder.clone());
            p.export.extend(info.clone());
        }
        let _ = editor.save_project_file();
        let file_name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let missing = missing.iter().map(file_name).collect();
        let stale = files.iter().filter(|f| self.unsaved_animations.contains(f)).map(file_name).collect();
        // The interiors' probes and volumes, kept between exports: each is
        // baked again only when what it's made of changes.
        let kept = dirs::cache_dir().map(|d| d.join("RedForge").join("Bakes"));
        let job = editor.export_job(redm::Request { resource, files, info, before, zone, no_fog, kept });
        self.exporting = Some(Exporting::start(job, name, form.folder.into(), missing, stale));
    }

    /// Says what an export did.
    fn exported(&mut self, editor: &mut Editor, e: &Exporting, what: redm::Done) {
        let Exporting { name, folder, missing, stale, .. } = e;
        let redm::Done { exported: done, tiles, lost_tiles, props } = what;
        if let Some(p) = &mut editor.project {
            p.export.insert(EXPORTED.into(), done.written.join("|"));
        }
        let _ = editor.save_project_file();
        let mut left_out: Vec<String> = missing.iter().map(|n| format!("{n} (missing)")).collect();
        left_out.extend(done.skipped.iter().cloned());
        let removed = match done.removed.len() {
            0 => String::new(),
            _ => format!("; took out of stream what's no longer in the project: {}", done.removed.join(", ")),
        };
        // What was baked for the interiors, and what their lighting lacks.
        let removed = match (tiles, lost_tiles.len()) {
            (0, _) => removed,
            (n, 0) => format!("{removed}; drew {n} pause map tiles"),
            (n, l) => format!(
                "{removed}; drew {n} pause map tiles ({l} where the game has no tile, so what's drawn there doesn't show: {})",
                lost_tiles.join(", ")
            ),
        };
        let removed = match done.volumes {
            0 => removed,
            1 => format!("{removed}; baked an ambient mask volume for its interior"),
            n => format!("{removed}; baked ambient mask volumes for its {n} interiors"),
        };
        let removed = match done.probes {
            0 => removed,
            1 => format!("{removed}; drew a reflection probe for a room"),
            n => format!("{removed}; drew reflection probes for {n} rooms"),
        };
        let removed = match (done.reused, done.volumes + done.probes) {
            (0, _) => removed,
            (1, 1) => format!("{removed} (unchanged since an export before: as baked then)"),
            (n, all) if n == all => format!("{removed} (all unchanged since an export before: as baked then)"),
            (n, _) => format!("{removed} ({n} of them unchanged since an export before: as baked then)"),
        };
        let removed = match done.rooms {
            0 => removed,
            1 => format!("{removed}; kept the fog out of a room"),
            n => format!("{removed}; kept the fog out of {n} rooms"),
        };
        let removed = match done.doors {
            0 => removed,
            1 => format!("{removed}; gave a door a door hash, so that scripts can lock it"),
            n => format!("{removed}; gave {n} doors a door hash each, so that scripts can lock them"),
        };
        let cut_files = props.files.iter().filter(|(n, _)| n.contains("static_instance")).count();
        let removed = match cut_files {
            0 => removed,
            n => format!(
                "{removed}; took the deleted trees' and rocks' collision out of {n} of the game's collision file{}",
                if n == 1 { "" } else { "s" }
            ),
        };
        let removed = match (props.baked, props.left) {
            (0, 0) => removed,
            (b, 0) => format!("{removed}; baked the collision of {b} placed trees and rocks"),
            (b, l) => format!(
                "{removed}; baked the collision of {b} placed trees and rocks ({l} bushes and small props left to the game)"
            ),
        };
        let removed = match props.without.is_empty() {
            true => removed,
            false => format!("{removed}; no collision found for {}", props.without.join(", ")),
        };
        let mut notes = done.notes;
        // A zone is no use where the game doesn't get to its number.
        let own: BTreeSet<u32> = done.written.iter().filter_map(|f| zones::own_number(Path::new(f))).collect();
        if !own.is_empty() {
            let all = zones::zones_in(folder);
            notes.extend(own.iter().flat_map(|n| all.notes(name, *n)));
        }
        let removed = match notes.is_empty() {
            true => removed,
            false => format!("{removed}; {}", notes.join("; ")),
        };
        if !stale.is_empty() {
            let left = if left_out.is_empty() { String::new() } else { format!("; left out: {}", left_out.join(", ")) };
            self.fail(format!(
                "Exported {name}, but with these animations as last saved (they have changes not saved): {}{left}{removed}",
                stale.join(", ")
            ));
        } else if left_out.is_empty() {
            self.tell(
                format!("Exported {name}: add `ensure {name}` to server.cfg and restart the server{removed}"),
                false,
            );
            let saved = self.toast.take().map(|(s, _)| format!("{s}, exported {name}"));
            self.toast = Some((saved.unwrap_or_else(|| format!("Exported {name}")) + &removed, false));
        } else {
            self.fail(format!("Exported {name}, but left out: {}{removed}", left_out.join(", ")));
        }
    }

    /// A failure: in the pane, and shown by the app.
    fn fail(&mut self, text: String) {
        self.tell(text.clone(), true);
        self.toast = Some((text, true));
    }
}

/// A name for a new ymap: the project's, numbered, that no ymap has.
fn suggested_map_name(editor: &Editor) -> String {
    let base = editor.project.as_ref().map(|p| redm::safe_name(&p.name()).to_lowercase()).unwrap_or("my_map".into());
    (1..)
        .map(|n| format!("{base}_{n:02}"))
        .find(|n| {
            let hash = rf_formats::hash::joaat(n);
            editor.world.map_file_name(hash).is_none() && editor.map(hash).is_none()
        })
        .unwrap_or(base)
}

/// The project's ymaps: name hash and file name.
fn map_names(editor: &Editor) -> Vec<(u32, String)> {
    let entries = editor.project_entries().into_iter();
    entries
        .filter_map(|e| match e.doc {
            Some(DocKey::Map(name)) => Some((name, e.name)),
            _ => None,
        })
        .collect()
}

/// The recent projects that are still there.
pub fn recent(settings: &Settings) -> Vec<PathBuf> {
    settings
        .get(RECENT)
        .unwrap_or_default()
        .split('|')
        .filter(|f| !f.is_empty())
        .map(PathBuf::from)
        .filter(|f| f.is_file())
        .collect()
}

/// A project opened: first of the recent ones, and the last one.
fn remember(settings: &mut Settings, file: &Path) {
    let file = file.display().to_string();
    let mut list: Vec<String> = settings.get(RECENT).unwrap_or_default().split('|').map(str::to_owned).collect();
    list.retain(|f| !f.is_empty() && *f != file);
    list.insert(0, file.clone());
    list.truncate(10);
    settings.set(RECENT, list.join("|"));
    settings.set(LAST, file);
}

fn with_extension(mut file: PathBuf, ext: &str) -> PathBuf {
    if file.extension().is_none_or(|e| !e.eq_ignore_ascii_case(ext)) {
        file.set_extension(ext);
    }
    file
}
