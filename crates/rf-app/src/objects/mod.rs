//! The Assets panel: every archetype of the game, and the project's, as a
//! tile with a 3D thumbnail. Its sections (Props, Interiors, Map, Project)
//! hold categories made from the archetypes' names and ytyps (`catalog`,
//! from `categories.txt`), chosen in a tree beside the tiles or, when the
//! panel is narrow, in a list and chips over them. The search also looks for
//! synonyms, Italian words, the categories named so and the words a typo
//! was close to. Where the game places each archetype tells what goes
//! indoors from what goes outdoors, and sorts by the most used. Choosing one
//! makes it the archetype the Place tool places.
//!
//! The list (100k+ archetypes, with their categories) and the placements are
//! made once on worker threads; the grid only lays out the rows on screen.

mod catalog;
mod thumbnails;

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Stroke, TextStyle, TextWrapMode, Vec2, WidgetText};
use rf_editor::Editor;
use rf_formats::rpf8::{FileRef, LOOSE};
use rf_game::placements::Placements;
use rf_game::{Archetype, AssetType};

use crate::game::Game;
use crate::map::tools::{Tool, Tools};
use crate::theme::icon;
use crate::viewers::{Gpu, Job, status_ui};
use catalog::{CATALOG, Hit, NONE, Place, Section};
use thumbnails::{Thumb, Thumbnails};

/// The tile size setting, in points (the C#'s name and range).
pub const TILE_SIZE: &str = "Objects.TileSize";
const TILE_SIZES: std::ops::RangeInclusive<f32> = 64.0..=256.0;
pub const DEFAULT_TILE: f32 = 128.0;
/// Between tiles, points.
const GAP: f32 = 4.0;
const CORNER: f32 = 4.0;
/// From this wide on, the categories are a tree beside the tiles.
const WIDE: f32 = 600.0;
/// The words the search also looks for, shown at most.
const ALSO_SHOWN: usize = 12;

/// What an archetype is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Drawable,
    Dictionary,
    Fragment,
    Interior,
    /// No model: assetless and the like.
    Other,
}

impl Kind {
    fn of(a: &Archetype) -> Self {
        if a.class == Archetype::MLO_CLASS {
            return Kind::Interior;
        }
        match a.asset_type {
            AssetType::DRAWABLE => Kind::Drawable,
            AssetType::DRAWABLE_DICTIONARY => Kind::Dictionary,
            AssetType::FRAGMENT => Kind::Fragment,
            _ => Kind::Other,
        }
    }

    fn has_model(self) -> bool {
        matches!(self, Kind::Drawable | Kind::Dictionary | Kind::Fragment)
    }

    fn description(self) -> &'static str {
        match self {
            Kind::Drawable => "Prop (ydr)",
            Kind::Dictionary => "In a drawable dictionary (ydd)",
            Kind::Fragment => "Fragment (yft)",
            Kind::Interior => "Interior (MLO)",
            Kind::Other => "No model",
        }
    }

    /// Shown while there's no picture.
    fn glyph(self) -> &'static str {
        match self {
            Kind::Interior => icon::HOUSE,
            Kind::Other => icon::QUESTION,
            _ => icon::CUBE,
        }
    }
}

struct Row {
    hash: u32,
    name: String,
    /// `name` in lowercase, for searching.
    lower: String,
    /// Into [`List::ytyps`].
    ytyp: u32,
    kind: Kind,
    section: Section,
    /// In [`CATALOG`]'s subcategories, or [`NONE`].
    sub: u16,
    /// Shown with the terrain tiles and the LOD only: theirs, and the map's
    /// pieces with no name known (nearly all in the LOD's ytyps).
    hidden: bool,
}

struct Ytyp {
    /// Without the folder and the extension.
    name: String,
    lower: String,
    /// In `props/interior`: an interior's props.
    interior: bool,
}

/// Every archetype, by name (the unnamed ones, `0x…`, last).
struct List {
    rows: Vec<Row>,
    ytyps: Vec<Ytyp>,
    /// Rows by archetype.
    by_hash: HashMap<u32, u32>,
    /// By section.
    sections: [u32; 4],
}

impl List {
    fn build(game: &Game) -> List {
        let started = Instant::now();
        let mut ytyp_index: HashMap<FileRef, u32> = HashMap::new();
        let mut ytyps = Vec::new();
        // The ytyps' paths in lowercase.
        let mut paths: Vec<String> = Vec::new();
        let data = game.data();
        let mut rows = Vec::with_capacity(data.archetypes.len());
        let mut sections = [0; 4];
        for a in data.archetypes.values() {
            let ytyp = *ytyp_index.entry(a.ytyp).or_insert_with(|| {
                let path = game.path(a.ytyp);
                let name = catalog::file_stem(&path).to_owned();
                let lower = path.to_lowercase();
                ytyps.push(Ytyp { lower: name.to_lowercase(), name, interior: lower.contains("/props/interior/") });
                paths.push(lower);
                ytyps.len() as u32 - 1
            });
            let name = game.hashes.get(a.name).unwrap_or_else(|| format!("0x{:08X}", a.name));
            let lower = name.to_lowercase();
            let path = &paths[ytyp as usize];
            let mlo = a.class == Archetype::MLO_CLASS;
            let section = Section::of(path, mlo, a.ytyp.archive == LOOSE);
            let sub = if mlo { CATALOG.mlo() } else { CATALOG.classify(section, &lower, path) };
            let hidden = CATALOG.hidden(sub) || (section == Section::Map && name.starts_with("0x"));
            sections[section as usize] += 1;
            rows.push(Row { hash: a.name, lower, name, ytyp, kind: Kind::of(a), section, sub, hidden });
        }
        rows.sort_unstable_by(|a, b| {
            (a.name.starts_with("0x"), &a.lower, a.hash).cmp(&(b.name.starts_with("0x"), &b.lower, b.hash))
        });
        let by_hash = rows.iter().enumerate().map(|(i, r)| (r.hash, i as u32)).collect();
        log::info!("objects: {} archetypes listed in {:.2?}", rows.len(), started.elapsed());
        List { rows, ytyps, by_hash, sections }
    }

    fn ytyp(&self, row: &Row) -> &str {
        &self.ytyps[row.ytyp as usize].name
    }

    /// Whether the game (or its category) puts it indoors, and outdoors.
    fn place(&self, row: &Row, uses: Option<&Uses>) -> (bool, bool) {
        let category = CATALOG.place(row.sub);
        let p = uses.and_then(|u| u.get(&row.hash)).copied().unwrap_or_default();
        let indoors = row.section == Section::Interiors
            || self.ytyps[row.ytyp as usize].interior
            || category == Some(Place::Indoors)
            || (p.inside > 0 && category != Some(Place::Outdoors));
        let outdoors = row.section == Section::Map
            || category == Some(Place::Outdoors)
            || (p.outside > 0 && category != Some(Place::Indoors));
        (indoors, outdoors)
    }
}

/// Where the game places each archetype.
type Uses = HashMap<u32, Placements>;

/// The category chosen in a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    All,
    Group(u16),
    Sub(u16),
    /// What no category has.
    Other,
}

impl Pick {
    fn has(self, sub: u16) -> bool {
        match self {
            Pick::All => true,
            Pick::Group(g) => CATALOG.subs.get(sub as usize).is_some_and(|s| s.group == g),
            Pick::Sub(s) => sub == s,
            Pick::Other => sub == NONE,
        }
    }

    /// The category it is or is in.
    fn group(self) -> Option<u16> {
        match self {
            Pick::Group(g) => Some(g),
            Pick::Sub(s) => CATALOG.subs.get(s as usize).map(|s| s.group),
            Pick::All | Pick::Other => None,
        }
    }

    fn label(self, section: Section) -> String {
        match self {
            Pick::All => all_of(section).to_owned(),
            Pick::Group(g) => CATALOG.groups[g as usize].name.clone(),
            Pick::Sub(s) => CATALOG.path(s),
            Pick::Other => "Other".to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Where {
    Anywhere,
    Indoors,
    Outdoors,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    /// The most placed by the game first.
    MostUsed,
    Name,
}

/// What the tiles show depends on.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    section: Section,
    search: String,
    place: Where,
    sort: Sort,
    hidden: bool,
    pick: Pick,
    /// Whether the placements were in.
    uses: bool,
}

/// What passes a [`Key`].
#[derive(Default)]
struct Shown {
    rows: Vec<u32>,
    /// What passes the search and the place by subcategory, "Other" last.
    subs: Vec<u32>,
    groups: Vec<u32>,
    /// All of the section's that pass.
    all: u32,
    /// What passes the search, by section.
    sections: [u32; 4],
    /// What the search also looks for.
    also: Vec<String>,
}

/// The rows passing a key, with the counts of the tree.
fn select(list: &List, uses: Option<&Uses>, key: &Key) -> Shown {
    let c = &*CATALOG;
    let query = c.query(&key.search);
    let other = c.subs.len();
    let mut shown =
        Shown { subs: vec![0; other + 1], groups: vec![0; c.groups.len()], also: query.also(c), ..Default::default() };
    let mut hits: Vec<(Hit, u32)> = Vec::new();
    for (i, row) in list.rows.iter().enumerate() {
        if !key.hidden && row.hidden {
            continue;
        }
        let hit = if query.is_empty() {
            Hit::Name
        } else {
            match query.hit(c, &row.lower, &list.ytyps[row.ytyp as usize].lower, row.sub) {
                Some(h) => h,
                None => continue,
            }
        };
        shown.sections[row.section as usize] += 1;
        if row.section != key.section {
            continue;
        }
        let placed = match key.place {
            Where::Anywhere => true,
            Where::Indoors => list.place(row, uses).0,
            Where::Outdoors => list.place(row, uses).1,
        };
        if !placed {
            continue;
        }
        shown.all += 1;
        shown.subs[if row.sub == NONE { other } else { row.sub as usize }] += 1;
        if let Some(s) = c.subs.get(row.sub as usize) {
            shown.groups[s.group as usize] += 1;
        }
        if key.pick.has(row.sub) {
            hits.push((hit, i as u32));
        }
    }
    // The rows are by name already.
    match (key.sort, uses) {
        (Sort::MostUsed, Some(uses)) => hits.sort_by_cached_key(|&(h, i)| {
            let used = uses.get(&list.rows[i as usize].hash).map_or(0, Placements::total);
            (h, Reverse(used), i)
        }),
        _ => hits.sort_by_key(|&(h, i)| (h, i)),
    }
    shown.rows = hits.into_iter().map(|(_, i)| i).collect();
    shown
}

pub struct Objects {
    list: Option<Job<Arc<List>>>,
    /// The game data's version the list was made from.
    list_version: Option<u64>,
    /// Where the game places each archetype (the game's, kept for the
    /// project's data too).
    uses: Option<Job<Arc<Uses>>>,
    section: Section,
    search: String,
    place: Where,
    sort: Sort,
    /// Terrain tiles and LOD shown.
    hidden: bool,
    /// By section.
    picks: [Pick; 4],
    shown: Shown,
    shown_for: Option<Key>,
    /// The search was set from elsewhere (Find in Assets): a section and a
    /// category it finds something in.
    seek: bool,
    /// Points.
    pub tile_size: f32,
    /// Set when the tile size was changed: the app saves it.
    pub tile_size_changed: bool,
    /// Whether the tile size is being dragged: the pictures are made again at
    /// the new size once it's let go.
    resizing: bool,
    thumbnails: Option<Thumbnails>,
    /// For testing: chooses the first object shown, as a click would.
    pub choose_first: bool,
}

impl Objects {
    pub fn new(tile_size: f32) -> Self {
        let mut o = Self {
            list: None,
            list_version: None,
            uses: None,
            section: Section::Props,
            search: String::new(),
            place: Where::Anywhere,
            sort: Sort::MostUsed,
            hidden: false,
            picks: [Pick::All; 4],
            shown: Shown::default(),
            shown_for: None,
            seek: false,
            tile_size: tile_size.clamp(*TILE_SIZES.start(), *TILE_SIZES.end()),
            tile_size_changed: false,
            resizing: false,
            thumbnails: None,
            choose_first: false,
        };
        o.test_view();
        o
    }

    /// For the screenshots: `REDFORGE_OBJECTS_SECTION=map`,
    /// `REDFORGE_OBJECTS_CATEGORY=Furniture/Chairs`,
    /// `REDFORGE_OBJECTS_WHERE=indoors`.
    fn test_view(&mut self) {
        if let Ok(s) = std::env::var("REDFORGE_OBJECTS_SECTION") {
            match Section::ALL.iter().find(|x| x.label().eq_ignore_ascii_case(&s)) {
                Some(&x) => self.section = x,
                None => log::warn!("REDFORGE_OBJECTS_SECTION: no section {s}"),
            }
        }
        if let Ok(path) = std::env::var("REDFORGE_OBJECTS_CATEGORY") {
            let (group, sub) = path.split_once('/').map_or((path.as_str(), None), |(g, s)| (g, Some(s)));
            let c = &*CATALOG;
            let g = c.groups_of(self.section).find(|&g| c.groups[g as usize].name.eq_ignore_ascii_case(group));
            let pick = g.map(|g| match sub {
                Some(s) => c.groups[g as usize]
                    .subs
                    .clone()
                    .find(|&i| c.subs[i as usize].name.eq_ignore_ascii_case(s))
                    .map_or(Pick::Group(g), Pick::Sub),
                None => Pick::Group(g),
            });
            match pick {
                Some(p) => self.picks[self.section as usize] = p,
                None => log::warn!("REDFORGE_OBJECTS_CATEGORY: no category {path} in {}", self.section.label()),
            }
        }
        if let Ok(w) = std::env::var("REDFORGE_OBJECTS_WHERE") {
            self.place = match w.to_lowercase().as_str() {
                "indoors" => Where::Indoors,
                "outdoors" => Where::Outdoors,
                _ => Where::Anywhere,
            };
        }
    }

    /// Searches for something (Find in Assets, Ctrl K): in the section and
    /// the category that have it, if the ones shown don't.
    pub fn set_search(&mut self, search: &str) {
        self.search = search.to_owned();
        self.seek = true;
    }

    /// Frees the thumbnails (the pane was closed); they're made again when
    /// it's shown.
    pub fn free(&mut self, gpu: &Gpu) {
        if let Some(mut t) = self.thumbnails.take() {
            t.free(gpu);
        }
    }

    /// Forgets the game's objects, for another game.
    pub fn reset(&mut self, gpu: &Gpu) {
        self.free(gpu);
        self.list = None;
        self.uses = None;
        self.shown = Shown::default();
        self.shown_for = None;
    }

    fn key(&self, uses: bool) -> Key {
        Key {
            section: self.section,
            search: self.search.clone(),
            place: self.place,
            sort: self.sort,
            hidden: self.hidden,
            pick: self.picks[self.section as usize],
            uses,
        }
    }

    fn pick(&mut self) -> &mut Pick {
        &mut self.picks[self.section as usize]
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, gpu: &Gpu, game: &Arc<Game>, tools: &mut Tools) {
        // The list again when the game data changes (a project's new archetypes).
        if self.list_version != Some(game.data_version()) {
            self.list_version = Some(game.data_version());
            self.list = None;
            self.shown_for = None;
        }
        let job = self.list.get_or_insert_with(|| {
            let g = game.clone();
            Job::spawn(ui.ctx(), move || Ok(Arc::new(List::build(&g))))
        });
        job.poll();
        let list = match job {
            Job::Done(list) => list.clone(),
            _ => {
                status_ui(ui, job, "the objects");
                return;
            }
        };
        let uses_job = self.uses.get_or_insert_with(|| {
            let g = game.clone();
            Job::spawn(ui.ctx(), move || {
                let started = Instant::now();
                let uses = rf_game::placements::count(&g.fs, &g.hashes, &g.data());
                log::info!("objects: placements of {} archetypes counted in {:.2?}", uses.len(), started.elapsed());
                Ok(Arc::new(uses))
            })
        });
        uses_job.poll();
        let counting = matches!(uses_job, Job::Running(_));
        let uses = match uses_job {
            Job::Done(u) => Some(u.clone()),
            _ => None,
        };
        if self.section == Section::Project && list.sections[Section::Project as usize] == 0 {
            self.section = Section::Props;
        }
        let wide = ui.available_width() >= WIDE;

        egui::Panel::top("objects-header").show(ui, |ui| self.header_ui(ui, &list, counting));

        // What's shown, again when something it depends on changed.
        let key = self.key(uses.is_some());
        let mut changed = false;
        if self.shown_for.as_ref() != Some(&key) {
            let started = Instant::now();
            self.shown = select(&list, uses.as_deref(), &key);
            log::debug!("objects: {} shown in {:.2?}", self.shown.rows.len(), started.elapsed());
            self.shown_for = Some(key);
            changed = true;
            ui.ctx().request_repaint();
        }
        if std::mem::take(&mut self.seek) && self.shown.rows.is_empty() {
            self.seek_found();
        }

        if self.choose_first
            && let Some(&i) = self.shown.rows.first()
        {
            self.choose_first = false;
            choose(&list.rows[i as usize], tools);
        }

        egui::Panel::bottom("objects-details").show(ui, |ui| {
            ui.add_space(4.0);
            details_ui(ui, game, &list, uses.as_deref(), tools.place_archetype);
            ui.add_space(2.0);
        });

        if wide {
            egui::Panel::left("objects-tree")
                .resizable(true)
                .default_size(240.0)
                .size_range(160.0..=340.0)
                .show(ui, |ui| self.tree_ui(ui));
        }

        let px = picture_size(self.tile_size, ui.ctx().pixels_per_point());
        // Out of `self` while the tiles are drawn, which the category picker
        // changes.
        let mut thumbs = self.thumbnails.take().unwrap_or_else(|| Thumbnails::new(game.clone(), px));
        if !self.resizing {
            thumbs.set_size(gpu, px);
        }
        let mut chosen = None;
        let mut go = None;
        egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(GAP)).show(ui, |ui| {
            if wide {
                self.breadcrumb_ui(ui);
            } else {
                self.picker_ui(ui);
            }
            ui.add_space(GAP);
            if self.shown.rows.is_empty() {
                go = self.nothing_ui(ui);
                return;
            }
            let tile = self.tile_size;
            let label_height = ui.text_style_height(&TextStyle::Small) + 4.0;
            ui.spacing_mut().item_spacing = Vec2::splat(GAP);
            let columns = (((ui.available_width() + GAP) / (tile + GAP)).floor() as usize).max(1);
            let rows = self.shown.rows.len().div_ceil(columns);
            let background = thumbs.background();
            let mut area = egui::ScrollArea::vertical().id_salt("objects-tiles").auto_shrink([false; 2]);
            if changed {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show_rows(ui, tile + label_height, rows, |ui, range| {
                for r in range {
                    ui.horizontal(|ui| {
                        for &i in self.shown.rows.iter().skip(r * columns).take(columns) {
                            let row = &list.rows[i as usize];
                            let tile = Tile { size: tile, label_height, background };
                            let selected = tools.place_archetype == Some(row.hash);
                            if tile.ui(ui, row, &list, &mut thumbs, selected).clicked() {
                                chosen = Some(i);
                            }
                        }
                    });
                }
            });
        });
        if let Some((section, pick)) = go {
            self.section = section;
            self.picks[section as usize] = pick;
        }
        if let Some(i) = chosen {
            choose(&list.rows[i as usize], tools);
        }
        thumbs.update(gpu);
        if thumbs.busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
        self.thumbnails = Some(thumbs);
    }

    /// The sections, the settings, the search and what it also looks for,
    /// where and the order.
    fn header_ui(&mut self, ui: &mut egui::Ui, list: &List, counting: bool) {
        ui.add_space(6.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        let searching = !self.search.trim().is_empty();
        let labels: Vec<(Section, String)> = Section::ALL
            .iter()
            .filter(|&&s| s != Section::Project || list.sections[s as usize] > 0)
            .map(|&s| {
                let n = self.shown.sections[s as usize];
                (s, if searching { format!("{} {}", s.label(), thousands(n as usize)) } else { s.label().to_owned() })
            })
            .collect();
        let tabs: Vec<(Section, &str, &str)> = labels.iter().map(|(s, l)| (*s, "", l.as_str())).collect();
        ui.horizontal(|ui| {
            crate::ui::segmented(ui, &mut self.section, &tabs);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.resizing = false;
                ui.menu_button(icon::GEAR_SIX, |ui| {
                    ui.label("Preview size");
                    let r = ui.add(egui::Slider::new(&mut self.tile_size, TILE_SIZES).step_by(16.0));
                    self.resizing = r.dragged();
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        self.tile_size_changed = true;
                    }
                    ui.add_space(4.0);
                    crate::ui::switch_label(ui, &mut self.hidden, "Show terrain tiles and LOD").on_hover_text(
                        "The map's ground tiles, the low-detail models seen from afar, and the map's pieces \
                             whose names aren't known",
                    );
                })
                .response
                .on_hover_text("Preview size, terrain tiles and LOD");
            });
        });
        crate::ui::search(ui, &mut self.search, "Search: chair, lamp, sedia, barrel…");
        if searching && !self.shown.also.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                crate::ui::caption(ui, "Also looking for");
                for t in self.shown.also.iter().take(ALSO_SHOWN) {
                    crate::ui::tag(ui, t, crate::theme::CHIP_TEXT, crate::theme::CHIP_BG);
                }
                if self.shown.also.len() > ALSO_SHOWN {
                    crate::ui::caption(ui, &format!("+{}", self.shown.also.len() - ALSO_SHOWN));
                }
            });
        }
        // Where, and the order at the right; under it when there's no room.
        let places = matches!(self.section, Section::Props | Section::Project);
        let alone = places && ui.available_width() < 430.0;
        ui.horizontal(|ui| {
            if places {
                let options = [
                    (Where::Anywhere, "", "Anywhere"),
                    (Where::Indoors, icon::HOUSE, "Indoors"),
                    (Where::Outdoors, icon::TREE, "Outdoors"),
                ];
                crate::ui::segmented(ui, &mut self.place, &options);
            }
            if !alone {
                self.sort_ui(ui, counting);
            }
        });
        if alone {
            ui.horizontal(|ui| self.sort_ui(ui, counting));
        }
        ui.add_space(2.0);
    }

    /// The order, at the right; a spinner while the placements are counted.
    fn sort_ui(&mut self, ui: &mut egui::Ui, counting: bool) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let shown = match self.sort {
                Sort::MostUsed => "Most used",
                Sort::Name => "Name",
            };
            crate::ui::combo_sized(ui, "objects-sort", shown, 96.0, |ui| {
                ui.selectable_value(&mut self.sort, Sort::MostUsed, "Most used")
                    .on_hover_text("The objects the game places the most first");
                ui.selectable_value(&mut self.sort, Sort::Name, "Name");
            });
            if counting && self.sort == Sort::MostUsed {
                ui.add(egui::Spinner::new().size(14.0)).on_hover_text("Counting where the game places each object…");
            }
        });
    }

    /// The categories with what passes the search and the place in each:
    /// the one chosen open.
    fn tree_ui(&mut self, ui: &mut egui::Ui) {
        let c = &*CATALOG;
        let section = self.section;
        let hidden = self.hidden;
        let counts = (self.shown.all, self.shown.groups.clone(), self.shown.subs.clone());
        let pick = self.pick();
        if pick.group().is_some_and(|g| c.groups[g as usize].hidden) && !hidden {
            *pick = Pick::All;
        }
        let (all, groups, subs) = counts;
        ui.add_space(6.0);
        egui::ScrollArea::vertical().id_salt("objects-tree").auto_shrink([false; 2]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let note = |n: u32| thousands(n as usize);
            if crate::ui::list_row(ui, *pick == Pick::All, icon::SQUARES_FOUR, all_of(section), &note(all)).clicked() {
                *pick = Pick::All;
            }
            for g in c.groups_of(section) {
                let group = &c.groups[g as usize];
                let open = pick.group() == Some(g);
                let n = groups[g as usize];
                if (group.hidden && !hidden) || (n == 0 && !open) {
                    continue;
                }
                let r =
                    crate::ui::list_row(ui, *pick == Pick::Group(g), group_icon(&group.name), &group.name, &note(n));
                if r.clicked() {
                    *pick = Pick::Group(g);
                }
                if open && group.subs.len() > 1 {
                    ui.indent(("objects-subs", g), |ui| {
                        for s in group.subs.clone() {
                            let n = subs[s as usize];
                            if n == 0 && *pick != Pick::Sub(s) {
                                continue;
                            }
                            let name = &c.subs[s as usize].name;
                            if crate::ui::list_row(ui, *pick == Pick::Sub(s), "", name, &note(n)).clicked() {
                                *pick = Pick::Sub(s);
                            }
                        }
                    });
                }
            }
            let other = subs[c.subs.len()];
            if (other > 0 || *pick == Pick::Other)
                && crate::ui::list_row(ui, *pick == Pick::Other, icon::DOTS_THREE, "Other", &note(other)).clicked()
            {
                *pick = Pick::Other;
            }
        });
    }

    /// Over the tiles, beside the tree: the category chosen and how many.
    fn breadcrumb_ui(&self, ui: &mut egui::Ui) {
        let pick = self.picks[self.section as usize];
        ui.horizontal(|ui| {
            ui.label(RichText::new(pick.label(self.section)).strong());
            ui.label(RichText::new(objects(self.shown.rows.len())).color(crate::theme::WEAK));
        });
    }

    /// When the panel is narrow: the categories as a list, the chosen one's
    /// subcategories as chips.
    fn picker_ui(&mut self, ui: &mut egui::Ui) {
        let c = &*CATALOG;
        let section = self.section;
        let hidden = self.hidden;
        let (all, groups, subs) = (self.shown.all, self.shown.groups.clone(), self.shown.subs.clone());
        let n_shown = self.shown.rows.len();
        let pick = self.pick();
        if pick.group().is_some_and(|g| c.groups[g as usize].hidden) && !hidden {
            *pick = Pick::All;
        }
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 90.0).max(120.0);
            crate::ui::combo_sized(ui, "objects-category", pick.label(section), width, |ui| {
                let item = |ui: &mut egui::Ui, on: bool, text: String| ui.selectable_label(on, text).clicked();
                if item(ui, *pick == Pick::All, format!("{}  {}", all_of(section), thousands(all as usize))) {
                    *pick = Pick::All;
                }
                for g in c.groups_of(section) {
                    let group = &c.groups[g as usize];
                    let n = groups[g as usize];
                    if (group.hidden && !hidden) || n == 0 {
                        continue;
                    }
                    let text = format!("{} {}  {}", group_icon(&group.name), group.name, thousands(n as usize));
                    if item(ui, *pick == Pick::Group(g), text) {
                        *pick = Pick::Group(g);
                    }
                }
                let other = subs[c.subs.len()];
                if other > 0 && item(ui, *pick == Pick::Other, format!("Other  {}", thousands(other as usize))) {
                    *pick = Pick::Other;
                }
            });
            ui.label(RichText::new(objects(n_shown)).color(crate::theme::WEAK));
        });
        if let Some(g) = pick.group()
            && c.groups[g as usize].subs.len() > 1
        {
            ui.add_space(2.0);
            crate::ui::chip_group(ui, "", |ui| {
                for s in c.groups[g as usize].subs.clone() {
                    let n = subs[s as usize];
                    let on = *pick == Pick::Sub(s);
                    if n == 0 && !on {
                        continue;
                    }
                    let state = if on { crate::ui::Chip::On } else { crate::ui::Chip::Off };
                    let text = format!("{}  {}", c.subs[s as usize].name, thousands(n as usize));
                    if crate::ui::chip(ui, state, &text, false).clicked() {
                        *pick = if on { Pick::Group(g) } else { Pick::Sub(s) };
                    }
                }
            });
        }
    }

    /// When nothing passes: why, and where something does. Returns the
    /// section and the category to go to.
    fn nothing_ui(&self, ui: &mut egui::Ui) -> Option<(Section, Pick)> {
        let pick = self.picks[self.section as usize];
        let mut go = None;
        let text = if pick != Pick::All && self.shown.all > 0 {
            format!("Nothing in {} matches.", pick.label(self.section))
        } else if self.search.trim().is_empty() {
            "Nothing here: try Anywhere, or another section.".to_owned()
        } else {
            "Try another word, or one of these.".to_owned()
        };
        crate::ui::empty(ui, icon::MAGNIFYING_GLASS, "No objects match", &text);
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            if pick != Pick::All && self.shown.all > 0 {
                let label = format!("{} ({})", all_of(self.section), thousands(self.shown.all as usize));
                if crate::ui::secondary(ui, icon::SQUARES_FOUR, &label).clicked() {
                    go = Some((self.section, Pick::All));
                }
            }
            for s in Section::ALL {
                let n = self.shown.sections[s as usize];
                if s != self.section && n > 0 && !self.search.trim().is_empty() {
                    let label = format!("{} ({})", s.label(), thousands(n as usize));
                    if crate::ui::secondary(ui, "", &label).clicked() {
                        go = Some((s, Pick::All));
                    }
                }
            }
        });
        go
    }

    /// After a search from elsewhere found nothing where the panel is: the
    /// whole section, or the section with the most.
    fn seek_found(&mut self) {
        if self.shown.all > 0 {
            *self.pick() = Pick::All;
        } else if let Some(s) = Section::ALL
            .into_iter()
            .filter(|&s| self.shown.sections[s as usize] > 0)
            .max_by_key(|&s| self.shown.sections[s as usize])
        {
            self.section = s;
            self.picks[s as usize] = Pick::All;
        }
    }
}

/// "All props".
fn all_of(section: Section) -> &'static str {
    match section {
        Section::Props => "All props",
        Section::Interiors => "All interiors",
        Section::Map => "All map pieces",
        Section::Project => "All the project's",
    }
}

/// "1 object", "1,234 objects".
fn objects(n: usize) -> String {
    if n == 1 { "1 object".to_owned() } else { format!("{} objects", thousands(n)) }
}

/// A category's icon, by its name in `categories.txt`.
fn group_icon(name: &str) -> &'static str {
    match name {
        "Furniture" => icon::ARMCHAIR,
        "Lighting" => icon::LAMP,
        "Decoration" => icon::FRAME_CORNERS,
        "Kitchen and dining" => icon::FORK_KNIFE,
        "Food and drink" => icon::BREAD,
        "Containers" => icon::PACKAGE,
        "Building parts" => icon::DOOR,
        "Signs and posters" => icon::SIGNPOST,
        "Tools and work" => icon::WRENCH,
        "Farm and ranch" => icon::BARN,
        "Hunting and animals" => icon::PAW_PRINT,
        "Weapons and ammo" => icon::CROSSHAIR,
        "Camp" => icon::TENT,
        "Shops and trades" => icon::STOREFRONT,
        "Games and music" => icon::MUSIC_NOTES,
        "Valuables" => icon::DIAMOND,
        "Textiles and clothing" => icon::T_SHIRT,
        "Religion and death" => icon::CROSS,
        "Vehicles" => icon::VAN,
        "Nature" => icon::TREE,
        "Debris and junk" | "Details and clutter" => icon::TRASH,
        "Sets of props" => icon::STACK,
        "Pickups and story" => icon::STAR,
        "Multiplayer" => icon::USERS,
        "Effects and materials" | "Decals and effects" => icon::SPARKLE,
        "Whole interiors" => icon::HOUSE,
        "Interior pieces" => icon::WALL,
        "Buildings" => icon::BUILDINGS,
        "Roads, rails and cables" => icon::ROAD_HORIZON,
        "Water" => icon::WAVES,
        "Ambient scenes" => icon::CAMPFIRE,
        "Terrain tiles" => icon::MOUNTAINS,
        "LOD" => icon::STACK_SIMPLE,
        _ => icon::CUBE,
    }
}

/// Makes an object the one to place, and picks the Place tool.
fn choose(row: &Row, tools: &mut Tools) {
    tools.place_archetype = Some(row.hash);
    tools.tool = Tool::Place;
}

/// How a tile looks.
struct Tile {
    /// The picture's side, points; the name goes under it.
    size: f32,
    label_height: f32,
    background: Color32,
}

impl Tile {
    fn ui(&self, ui: &mut egui::Ui, row: &Row, list: &List, thumbs: &mut Thumbnails, selected: bool) -> egui::Response {
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(self.size, self.size + self.label_height), Sense::click());
        let image = egui::Rect::from_min_size(rect.min, Vec2::splat(self.size));
        let thumb = if row.kind.has_model() { thumbs.get(row.hash) } else { Thumb::None };
        let painter = ui.painter();
        painter.rect_filled(image, CORNER, self.background);
        match thumb {
            Thumb::Ready(id) => egui::Image::new((id, image.size())).corner_radius(CORNER).paint_at(ui, image),
            Thumb::Loading | Thumb::None => {
                let font = FontId::proportional(self.size * 0.25);
                painter.text(image.center(), Align2::CENTER_CENTER, row.kind.glyph(), font, Color32::from_gray(130));
                if matches!(thumb, Thumb::Loading) {
                    let side = (self.size * 0.12).max(10.0);
                    let spot =
                        egui::Rect::from_min_size(image.right_bottom() - Vec2::splat(side + 6.0), Vec2::splat(side));
                    egui::Spinner::new().size(side).color(Color32::from_gray(150)).paint_at(ui, spot);
                }
            }
        }
        let stroke = if selected {
            Stroke::new(2.0, ui.visuals().selection.bg_fill)
        } else if response.hovered() {
            ui.visuals().widgets.hovered.bg_stroke
        } else {
            Stroke::NONE
        };
        painter.rect_stroke(image, CORNER, stroke, egui::StrokeKind::Inside);
        let name = WidgetText::from(row.name.as_str());
        let galley = name.into_galley(ui, Some(TextWrapMode::Truncate), self.size, TextStyle::Small);
        let colour = if selected { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
        let at = egui::pos2(rect.center().x - galley.size().x * 0.5, image.bottom() + 2.0);
        painter.galley(at, galley, colour);
        response.on_hover_text(format!("{}\n{}.ytyp\n{}", row.name, list.ytyp(row), CATALOG.path(row.sub)))
    }
}

/// The chosen object's name, type, ytyp, category, where the game places it,
/// size and textures.
fn details_ui(ui: &mut egui::Ui, game: &Game, list: &List, uses: Option<&Uses>, chosen: Option<u32>) {
    let data = game.data();
    let Some(a) = chosen.and_then(|h| data.archetypes.get(&h)) else {
        ui.label(RichText::new("Choose an object, then click in the map to place it.").weak());
        return;
    };
    ui.add(egui::Label::new(RichText::new(game.hashes.name(a.name)).strong()).truncate());
    let ytyp = game.path(a.ytyp);
    ui.label(format!("{}, in {}.ytyp", Kind::of(a).description(), catalog::file_stem(&ytyp)));
    if let Some(&i) = list.by_hash.get(&a.name) {
        let row = &list.rows[i as usize];
        ui.label(format!("{} › {}", row.section.label(), CATALOG.path(row.sub)));
    }
    match uses {
        Some(uses) => match uses.get(&a.name).filter(|p| p.total() > 0) {
            Some(p) => ui.label(placed(p)),
            None => ui.label(RichText::new("The game doesn't place it.").weak()),
        },
        None => ui.label(RichText::new("Counting where the game places it…").weak()),
    };
    // Interiors have no box in the game data (see rf-game).
    let size: [f32; 3] = std::array::from_fn(|i| a.bb_max[i] - a.bb_min[i]);
    let lod = format!("LOD distance {:.0} m", a.lod_dist);
    if size == [0.0; 3] {
        ui.label(lod);
    } else {
        ui.label(format!("Size {} × {} × {} m, {lod}", short(size[0]), short(size[1]), short(size[2])));
    }
    if a.texture_dictionary != 0 {
        ui.label(format!("Textures: {}", game.hashes.name(a.texture_dictionary)));
    }
}

/// "Placed 52 times: 12 in 3 interiors, 40 in 7 maps".
fn placed(p: &Placements) -> String {
    let count =
        |n: u32, one: &str, many: &str| format!("{} {}", thousands(n as usize), if n == 1 { one } else { many });
    let times = count(p.total(), "time", "times");
    let inside = count(p.interiors, "interior", "interiors");
    let outside = count(p.maps, "map", "maps");
    match (p.inside > 0, p.outside > 0) {
        (true, true) => format!(
            "Placed {times}: {} in {inside}, {} in {outside}",
            thousands(p.inside as usize),
            thousands(p.outside as usize)
        ),
        (true, false) => format!("Placed {times}, in {inside}"),
        (false, _) => format!("Placed {times}, in {outside}"),
    }
}

/// Where new things go: one of the edited ymaps (pinned in Project), or an
/// interior placed in one of them (its entities are in its ytyp). The list
/// under the status bar's and the tool options bar's "Into". Returns whether
/// one was picked.
pub fn into_list(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    let maps: Vec<(u32, String)> = editor.edited_maps().iter().map(|m| (m.name, m.file_name.clone())).collect();
    let interiors = editor.placed_interiors();
    if editor.place_interior.is_some_and(|i| !interiors.iter().any(|(id, _)| *id == i)) {
        editor.place_interior = None; // (deleted, or its ymap isn't edited any more)
    }
    crate::ui::caption(ui, "Where placed, pasted and painted things go");
    if maps.is_empty() {
        ui.label(
            RichText::new("No ymap in the project yet: make one in Project (New ymap)").color(crate::theme::WARN_TEXT),
        );
        return false;
    }
    let mut picked = false;
    for (name, file) in &maps {
        let chosen = editor.place_interior.is_none() && editor.target == Some(*name);
        if crate::ui::list_row(ui, chosen, icon::MAP_TRIFOLD, &format!("{file}.ymap"), "").clicked() {
            editor.target = Some(*name);
            editor.place_interior = None;
            picked = true;
        }
    }
    if !interiors.is_empty() {
        crate::ui::caption(ui, "Interiors placed in them (their objects go in their ytyp, by room)");
        for (id, name) in &interiors {
            if crate::ui::list_row(ui, editor.place_interior == Some(*id), icon::HOUSE, name, "").clicked() {
                editor.target = Some(id.node);
                editor.place_interior = Some(*id);
                picked = true;
            }
        }
    }
    picked
}

/// The pictures' size in pixels: twice the tile's (egui's linear filter then
/// smooths the edges), in steps of 32, up to 256.
fn picture_size(tile: f32, pixels_per_point: f32) -> u32 {
    let px = (tile * pixels_per_point * 2.0).min(256.0);
    ((px / 32.0).ceil() as u32 * 32).max(64)
}

/// `1234567` as `1,234,567`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A size with up to two decimals, without trailing zeros.
fn short(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(123456789), "123,456,789");
        assert_eq!(short(1.5), "1.5");
        assert_eq!(short(2.0), "2");
        assert_eq!(short(0.126), "0.13");
        assert_eq!(picture_size(128.0, 1.0), 256);
        assert_eq!(picture_size(64.0, 1.0), 128);
        assert_eq!(picture_size(72.0, 1.0), 160);
        assert_eq!(objects(1), "1 object");
        assert_eq!(objects(1200), "1,200 objects");
    }

    #[test]
    fn placements_said() {
        let p = |inside, interiors, outside, maps| Placements { inside, interiors, outside, maps };
        assert_eq!(placed(&p(12, 3, 40, 7)), "Placed 52 times: 12 in 3 interiors, 40 in 7 maps");
        assert_eq!(placed(&p(1, 1, 0, 0)), "Placed 1 time, in 1 interior");
        assert_eq!(placed(&p(0, 0, 1500, 1)), "Placed 1,500 times, in 1 map");
    }

    fn row(name: &str, section: Section, ytyp: &str) -> (List, Row) {
        let lower = name.to_lowercase();
        let sub = CATALOG.classify(section, &lower, &format!("x64/levels/rdr3/props/generic/{ytyp}.ytyp"));
        let list = List {
            rows: Vec::new(),
            ytyps: vec![Ytyp { name: ytyp.to_owned(), lower: ytyp.to_owned(), interior: false }],
            by_hash: HashMap::new(),
            sections: [0; 4],
        };
        let hidden = CATALOG.hidden(sub);
        (list, Row { hash: 1, name: name.to_owned(), lower, ytyp: 0, kind: Kind::Drawable, section, sub, hidden })
    }

    #[test]
    fn indoors_and_outdoors() {
        // Furniture goes indoors, whatever the game does with a chair.
        let (list, chair) = row("p_chair04x", Section::Props, "p_seating");
        assert_eq!(list.place(&chair, None), (true, false));
        // A fence goes outdoors.
        let (list, fence) = row("p_fence02x", Section::Props, "p_fence");
        assert_eq!(list.place(&fence, None), (false, true));
        // A crate is wherever the game puts it.
        let (list, crate_) = row("p_crate01x", Section::Props, "p_storage");
        assert_eq!(list.place(&crate_, None), (false, false));
        let uses = Uses::from([(1, Placements { inside: 3, interiors: 1, outside: 9, maps: 2 })]);
        assert_eq!(list.place(&crate_, Some(&uses)), (true, true));
    }

    #[test]
    fn picks_and_selection() {
        let c = &*CATALOG;
        let (_, chair) = row("p_chair04x", Section::Props, "p_seating");
        let furniture = c.subs[chair.sub as usize].group;
        assert!(Pick::All.has(chair.sub));
        assert!(Pick::Group(furniture).has(chair.sub));
        assert!(Pick::Sub(chair.sub).has(chair.sub));
        assert!(!Pick::Other.has(chair.sub));
        assert_eq!(Pick::Sub(chair.sub).group(), Some(furniture));
        assert_eq!(Pick::Sub(chair.sub).label(Section::Props), "Furniture › Chairs");

        let names = ["p_chair04x", "p_stool05x", "p_lantern04x", "p_fence02x", "p_mystery01x"];
        let rows: Vec<Row> = names.iter().map(|n| row(n, Section::Props, "p_misc").1).collect();
        let list = List {
            ytyps: vec![Ytyp { name: "p_misc".into(), lower: "p_misc".into(), interior: false }],
            by_hash: HashMap::new(),
            sections: [5, 0, 0, 0],
            rows,
        };
        let key = |search: &str, place: Where, pick: Pick| Key {
            section: Section::Props,
            search: search.to_owned(),
            place,
            sort: Sort::Name,
            hidden: false,
            pick,
            uses: false,
        };
        let all = select(&list, None, &key("", Where::Anywhere, Pick::All));
        assert_eq!(all.rows.len(), 5);
        assert_eq!(all.subs[c.subs.len()], 1, "p_mystery01x is Other");
        // "sedia" (Italian) finds the chair and the stool, and says so.
        let seat = select(&list, None, &key("sedia", Where::Anywhere, Pick::All));
        let found: Vec<&str> = seat.rows.iter().map(|&i| list.rows[i as usize].name.as_str()).collect();
        assert_eq!(found, ["p_chair04x", "p_stool05x"]);
        assert!(seat.also.iter().any(|a| a == "chair"), "{:?}", seat.also);
        assert_eq!(seat.groups[furniture as usize], 2);
        // Indoors: the furniture; the lantern and the fence aren't.
        let inside = select(&list, None, &key("", Where::Indoors, Pick::All));
        assert_eq!(inside.rows.len(), 2);
        // A category, and the tree's counts don't depend on it.
        let chairs = select(&list, None, &key("", Where::Anywhere, Pick::Sub(chair.sub)));
        assert_eq!(chairs.rows.len(), 2, "the stool is a chair too");
        assert_eq!(chairs.all, 5);
    }
}
