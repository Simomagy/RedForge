//! RedForge's editor: the map data being edited, the selection, undo and
//! redo, and saving ymaps. No UI and no GPU: the app drives it and draws what
//! it says.
//!
//! - **Maps** ([`MapDoc`]): a ymap is opened from the game when one of its
//!   entities is selected, and becomes edited when changed: from then on the
//!   [`World`] streams the edited data instead of the file (as the C#
//!   RedForge adopts a game ymap into the project when it's edited). New ymaps
//!   are made with [`Editor::new_map`].
//! - **Undo**: every change is one step holding the maps it changed, before
//!   and after (the data is shared, so a step costs little), and the selection
//!   around it. A gizmo drag or a Properties edit is one step; selecting isn't.
//! - **Entities** are known by [`EntityId`]: the ymap's name hash and the
//!   index in its `entities`. Removing entities moves the indices after them,
//!   so a delete fixes `parentIndex` and `numChildren` in the map, its parent
//!   map and its child maps (the C# hides entities instead).
//! - **Interior entities** live in their interior's MLO archetype, in a ytyp
//!   ([`TypesDoc`]), shared by every placed instance of it: editing one edits
//!   the ytyp, and the world places every instance again. Rooms, portals and
//!   entity sets point at them by index, which deletes keep right.

pub mod amv;
pub mod amvzone;
pub mod anim;
pub mod autosave;
pub mod bake_cache;
pub mod batches;
pub mod doors;
pub mod fog;
pub mod grass;
pub mod interior;
pub mod light_hours;
pub mod lod;
pub mod lodlights;
pub mod navcut;
pub mod navgen;
pub mod navmesh;
pub mod navverts;
pub mod occlusion;
pub mod pausemap;
pub mod placement;
pub mod prebake;
pub mod probe;
pub mod progress;
pub mod project;
pub mod props;
pub mod redm;
pub mod save;
pub mod zones;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rf_formats::formats::databag::{DataBag, Value};
use rf_formats::formats::meta::Meta;
use rf_formats::hash::{HashIndex, joaat};
use rf_formats::rpf8::{FileRef, Rpf8FileSystem};
use rf_game::GameData;
pub use rf_world::{EntityId, World};

pub use crate::amvzone::{AmvRef, ZoneDoc};
pub use crate::navmesh::{NavmeshDoc, PolyRef};
pub use crate::navverts::VertexRef;
pub use crate::occlusion::{OccluderId, OccluderKind};
pub use crate::placement::Placement;
pub use crate::project::Project;

/// `lodLevel` values (`rage__eLodType`).
pub mod lod_level {
    pub const HD: i64 = 0;
    pub const LOD: i64 = 1;
    pub const SLOD1: i64 = 2;
    pub const ORPHAN_HD: i64 = 5;
}

/// A ymap open in the editor.
pub struct MapDoc {
    /// The name hash the world knows it by (its file name's).
    pub name: u32,
    /// Lowercase, without folder or extension.
    pub file_name: String,
    /// The game file it came from; `None` for a new ymap.
    pub source: Option<FileRef>,
    /// The file's header and schema, for saving (its root is in `root`).
    header: Meta,
    /// Its `CMapData` now.
    pub root: Arc<DataBag>,
    /// As the game has it; `None` for a new ymap.
    original: Option<Arc<DataBag>>,
    /// As last saved.
    saved: Option<Arc<DataBag>>,
    /// Where it was last saved.
    pub path: Option<PathBuf>,
    /// False for a new ymap whose making was undone.
    pub exists: bool,
    /// In the project: loaded from it, made in the editor, or edited.
    pub in_project: bool,
}

impl MapDoc {
    /// Whether it differs from the game's.
    pub fn is_edited(&self) -> bool {
        self.original.as_ref().is_none_or(|o| !Arc::ptr_eq(o, &self.root))
    }

    /// Whether it has changes that aren't saved.
    pub fn is_dirty(&self) -> bool {
        match (&self.saved, &self.original) {
            (Some(s), _) => !Arc::ptr_eq(s, &self.root),
            (None, Some(o)) => !Arc::ptr_eq(o, &self.root),
            (None, None) => self.exists,
        }
    }
}

/// A ytyp open in the editor, for its interiors.
pub struct TypesDoc {
    pub file: FileRef,
    /// Lowercase, without folder or extension.
    pub file_name: String,
    header: Meta,
    /// Its `CMapTypes` now.
    pub root: Arc<DataBag>,
    original: Arc<DataBag>,
    saved: Option<Arc<DataBag>>,
    pub path: Option<PathBuf>,
    pub in_project: bool,
}

impl TypesDoc {
    pub fn is_edited(&self) -> bool {
        !Arc::ptr_eq(&self.original, &self.root)
    }

    pub fn is_dirty(&self) -> bool {
        !Arc::ptr_eq(self.saved.as_ref().unwrap_or(&self.original), &self.root)
    }
}

/// A file the editor changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocKey {
    /// A ymap, by name hash.
    Map(u32),
    /// A ytyp.
    Types(FileRef),
    /// A navmesh (ynv), by name hash.
    Navmesh(u32),
    /// What's drawn on the pause map (kept in the `.rfproj`).
    PauseMap,
    /// An ambient mask volume zone (`amv_zone_<n>.ymt`), by number.
    AmvZone(u32),
}

/// A file's data, shared between the document and the undo steps.
#[derive(Clone)]
pub(crate) enum Root {
    Bag(Arc<DataBag>),
    Navmesh(Arc<rf_formats::formats::ynv::Navmesh>),
    PauseMap(Arc<pausemap::PauseMapData>),
}

/// A file's root before and after a step; `None` when it didn't exist.
type DocChange = (DocKey, Option<Root>, Option<Root>);

/// A file of the project, for showing it.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectEntry {
    /// File name, with its extension.
    pub name: String,
    /// The open document; `None` for a file that isn't loaded.
    pub doc: Option<DocKey>,
    /// Where it is on disk; `None` until it's saved.
    pub path: Option<PathBuf>,
    pub dirty: bool,
}

/// One undoable change.
struct Step {
    label: String,
    docs: Vec<DocChange>,
    selection: [Vec<EntityId>; 2],
}

/// Where an interior entity is defined.
#[derive(Clone, Copy, Debug)]
struct InteriorRef {
    ytyp: FileRef,
    /// The MLO archetype's index in the ytyp's `archetypes`.
    archetype: usize,
    slot: interior::Slot,
    /// Its instance's placement (an MLO instance's rotation is stored as is).
    instance: Placement,
}

pub struct Editor {
    pub world: World,
    fs: Arc<Rpf8FileSystem>,
    hashes: Arc<HashIndex>,
    /// The game's data, with the project's files on top.
    data: Arc<GameData>,
    /// The game's own.
    base_data: Arc<GameData>,
    /// Whether `data` changed since the app last asked.
    data_changed: bool,
    maps: HashMap<u32, MapDoc>,
    types: HashMap<FileRef, TypesDoc>,
    navmeshes: HashMap<u32, navmesh::NavmeshDoc>,
    amv_zones: HashMap<u32, amvzone::ZoneDoc>,
    /// The brush stroke going on: each document it changed, as it was before.
    stroke: HashMap<DocKey, Option<Root>>,
    /// The static collision read for the brush, by square.
    ground: HashMap<(i32, i32), Arc<grass::GroundTile>>,
    /// The collisions read for making navmesh and putting it on the ground.
    collision: std::sync::Mutex<navgen::collision::Cache>,
    materials: std::sync::OnceLock<rf_game::materials::Materials>,
    /// The grass batches' and prop batches' archetypes, by name.
    batch_types: std::sync::OnceLock<[Vec<(u32, String)>; 2]>,
    selection: Vec<EntityId>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Copied entities, as definitions with their world placement.
    clipboard: Vec<DataBag>,
    /// Where new entities go: a ymap made in the editor or edited.
    pub target: Option<u32>,
    /// The interior new entities go in instead (its instance, an entity of a
    /// ymap): they're added to its archetype, in the room they're placed in.
    pub place_interior: Option<EntityId>,
    /// The project: made when something is first edited, as in the C#.
    pub project: Option<Project>,
    /// The project's other files (models, textures, collisions...): the game
    /// data uses them in place of the game's of the same name.
    pub assets: Vec<PathBuf>,
    /// What's drawn on the pause map, and as last saved.
    pause_map: Arc<pausemap::PauseMapData>,
    pause_map_saved: Arc<pausemap::PauseMapData>,
    /// The game's pause map tiles, read when first needed.
    pause_tiles: Arc<std::sync::OnceLock<Arc<pausemap::Library>>>,
    /// The fonts and pictures the pause map's marks are made with.
    pub pause_assets: pausemap::Assets,
}

/// How many steps undo keeps.
const UNDO_LIMIT: usize = 500;

impl Editor {
    pub fn new(fs: Arc<Rpf8FileSystem>, hashes: Arc<HashIndex>, data: Arc<GameData>) -> Self {
        let world = World::new(fs.clone(), hashes.clone(), data.clone());
        // The game's own fonts for the pause map's labels (a few milliseconds).
        let mut pause_assets = pausemap::Assets::default();
        let library = pausemap::gfxfont::LIBRARIES.iter().find_map(|p| fs.find(p));
        match library
            .map(|f| fs.extract(f).map_err(|e| e.to_string()).and_then(|d| pause_assets.fonts.add_game_fonts(&d)))
        {
            Some(Ok(_)) => {}
            Some(Err(e)) => log::warn!("the game's fonts: {e}"),
            None => log::warn!("the game's fonts: no font_lib_efigs.gfx"),
        }
        Self {
            world,
            fs,
            hashes,
            base_data: data.clone(),
            data,
            data_changed: false,
            maps: HashMap::new(),
            types: HashMap::new(),
            navmeshes: HashMap::new(),
            amv_zones: HashMap::new(),
            stroke: HashMap::new(),
            ground: HashMap::new(),
            collision: Default::default(),
            materials: std::sync::OnceLock::new(),
            batch_types: std::sync::OnceLock::new(),
            selection: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            clipboard: Vec::new(),
            target: None,
            place_interior: None,
            project: None,
            assets: Vec::new(),
            pause_map: Arc::default(),
            pause_map_saved: Arc::default(),
            pause_tiles: Arc::default(),
            pause_assets,
        }
    }

    /// The game data with the project's files, when it changed since last
    /// asked (the app's model caches then start over).
    pub fn take_data_change(&mut self) -> Option<Arc<GameData>> {
        std::mem::take(&mut self.data_changed).then(|| self.data.clone())
    }

    /// The game data with the project's files on top: every project file but
    /// the ymaps ([mounted](Rpf8FileSystem::mount)) replaces the game's of the
    /// same name, and the project's ytyps add their archetypes.
    fn refresh_data(&mut self) {
        let files: Vec<PathBuf> = self
            .project
            .as_ref()
            .map(|p| p.items())
            .unwrap_or_default()
            .into_iter()
            .filter(|f| project::extension(f) != "ymap")
            .collect();
        let mut refs = Vec::new();
        for f in &files {
            match self.fs.mount(f) {
                Ok(r) => {
                    // A project file's name isn't in the game's strings: learn
                    // it, so its archetype shows by name and not by hash.
                    if let Some(stem) = f.file_stem() {
                        self.hashes.ensure(&stem.to_string_lossy().to_lowercase());
                    }
                    refs.push(r)
                }
                Err(e) => log::warn!("{}: {e}", f.display()),
            }
        }
        let data = if refs.is_empty() {
            self.base_data.clone()
        } else {
            Arc::new(self.base_data.with_project(&self.fs, &self.hashes, &refs))
        };
        if !Arc::ptr_eq(&data, &self.data) {
            self.ground.clear();
            *self.collision.lock().unwrap() = Default::default();
            self.data = data.clone();
            self.world.set_data(data);
            self.data_changed = true;
        }
    }

    pub fn data(&self) -> &GameData {
        &self.data
    }

    pub fn hashes(&self) -> &HashIndex {
        &self.hashes
    }

    // -----------------------------------------------------------------------
    // Maps

    pub fn map(&self, name: u32) -> Option<&MapDoc> {
        self.maps.get(&name).filter(|m| m.exists)
    }

    /// The middle of what the project's ymaps place, to look at when it
    /// opens; `None` without entities.
    pub fn project_centre(&self) -> Option<glam::Vec3> {
        let (mut lo, mut hi) = (glam::Vec3::splat(f32::MAX), glam::Vec3::splat(f32::MIN));
        for m in self.maps.values().filter(|m| m.in_project && m.exists) {
            for def in lod::entities(&m.root).iter().flatten() {
                let p = glam::Vec3::from(def.vec3("position"));
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        (lo.x <= hi.x).then(|| (lo + hi) * 0.5)
    }

    /// The ymaps edited or made in the editor, by file name.
    pub fn edited_maps(&self) -> Vec<&MapDoc> {
        let mut list: Vec<&MapDoc> = self.maps.values().filter(|m| m.exists && m.is_edited()).collect();
        list.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        list
    }

    /// Opens a ymap of the game (or the world's edited data for it).
    fn open(&mut self, name: u32) -> Result<&mut MapDoc, String> {
        if !self.maps.contains_key(&name) {
            let file = self.world.map_file(name).ok_or("not a ymap of the game")?;
            let file_name = self.world.map_file_name(name).unwrap_or_default().to_owned();
            let bytes = self.fs.extract_loose(file).map_err(|e| format!("{file_name}: {e}"))?;
            let mut header = Meta::read(&bytes).map_err(|e| format!("{file_name}: {e}"))?;
            let root = Arc::new(header.root.take().ok_or_else(|| format!("{file_name}: no map data"))?);
            let doc = MapDoc {
                name,
                file_name,
                source: Some(file),
                header,
                root: root.clone(),
                original: Some(root),
                saved: None,
                path: None,
                exists: true,
                in_project: false,
            };
            self.maps.insert(name, doc);
        }
        Ok(self.maps.get_mut(&name).unwrap())
    }

    /// The ytyps whose interiors were edited, by file name.
    pub fn edited_types(&self) -> Vec<&TypesDoc> {
        let mut list: Vec<&TypesDoc> = self.types.values().filter(|t| t.is_edited()).collect();
        list.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        list
    }

    fn open_types(&mut self, file: FileRef) -> Result<&mut TypesDoc, String> {
        if !self.types.contains_key(&file) {
            let path = self.fs.path(file);
            let file_name = path.rsplit('/').next().unwrap_or(&path);
            let file_name = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s).to_lowercase();
            let bytes = self.fs.extract_loose(file).map_err(|e| format!("{file_name}: {e}"))?;
            let mut header = Meta::read(&bytes).map_err(|e| format!("{file_name}: {e}"))?;
            let root = Arc::new(header.root.take().ok_or_else(|| format!("{file_name}: no data"))?);
            let doc = TypesDoc {
                file,
                file_name,
                header,
                root: root.clone(),
                original: root,
                saved: None,
                path: None,
                in_project: false,
            };
            self.types.insert(file, doc);
        }
        Ok(self.types.get_mut(&file).unwrap())
    }

    /// A ytyp as it's saved: its interiors' doors with what the game's doors
    /// have ([`doors::complete`]).
    fn types_bytes(&self, file: FileRef) -> Result<Vec<u8>, String> {
        let doc = self.types.get(&file).ok_or("no such ytyp")?;
        let mut root = (*doc.root).clone();
        let is_door = |a| doors::is_door(&self.data, a);
        doors::complete(&mut root, Some(&doc.header.schema), &doc.file_name, &is_door, &mut HashSet::new());
        let mut meta = doc.header.clone();
        meta.root = Some(root);
        meta.save().map_err(|e| e.to_string())
    }

    /// Writes an edited ytyp.
    pub fn save_types(&mut self, file: FileRef, path: &Path) -> Result<(), String> {
        self.project.get_or_insert_with(Project::new).add_file(path);
        let bytes = self.types_bytes(file)?;
        autosave::write_safely(path, &bytes)?;
        let doc = self.types.get_mut(&file).unwrap();
        doc.saved = Some(doc.root.clone());
        doc.path = Some(path.to_owned());
        self.refresh_data();
        Ok(())
    }

    /// Puts a ytyp's data in place, and its interiors in the world.
    fn apply_types(&mut self, file: FileRef, root: Arc<DataBag>) {
        let Some(doc) = self.types.get_mut(&file) else { return };
        doc.root = root;
        let edited = doc.is_edited();
        let mlo = joaat("CMloArchetypeDef");
        for a in interior::archetypes(&doc.root).iter().flatten().filter(|a| a.class_name() == mlo) {
            self.world.set_interior(a.hash("name"), edited.then_some(a));
        }
    }

    fn apply(&mut self, key: DocKey, root: Option<Root>) {
        match (key, root) {
            (DocKey::Map(name), Some(Root::Bag(root))) => self.apply_map(name, Some(root)),
            (DocKey::Map(name), None) => self.apply_map(name, None),
            (DocKey::Types(file), Some(Root::Bag(root))) => self.apply_types(file, root),
            (DocKey::Navmesh(name), Some(Root::Navmesh(root))) => self.apply_navmesh(name, root),
            (DocKey::AmvZone(number), Some(Root::Bag(root))) => self.apply_amv_zone(number, root),
            (DocKey::PauseMap, Some(Root::PauseMap(root))) => self.apply_pause_map(root),
            (DocKey::PauseMap, None) => self.apply_pause_map(Arc::default()),
            _ => {}
        }
    }

    /// A file's data now, as an undo step keeps it.
    fn doc_root(&self, key: DocKey) -> Option<Root> {
        match key {
            DocKey::Navmesh(name) => self.navmeshes.get(&name).map(|n| Root::Navmesh(n.root.clone())),
            DocKey::PauseMap => Some(Root::PauseMap(self.pause_map.clone())),
            _ => self.root(key).cloned().map(Root::Bag),
        }
    }

    fn root(&self, key: DocKey) -> Option<&Arc<DataBag>> {
        match key {
            DocKey::Map(name) => self.map(name).map(|m| &m.root),
            DocKey::Types(file) => self.types.get(&file).map(|t| &t.root),
            DocKey::AmvZone(number) => self.amv_zones.get(&number).map(|z| &z.root),
            DocKey::Navmesh(_) | DocKey::PauseMap => None,
        }
    }

    /// Makes a new, empty ymap and makes it the [target](Self::target).
    pub fn new_map(&mut self, file_name: &str) -> Result<u32, String> {
        let file_name = file_name.trim().trim_end_matches(".ymap").to_lowercase();
        if file_name.is_empty() {
            return Err("the ymap needs a name".into());
        }
        let name = joaat(&file_name);
        if self.world.map_file_name(name).is_some() || self.maps.get(&name).is_some_and(|m| m.exists) {
            return Err(format!("there's already a ymap called {file_name}"));
        }
        let mut root = Meta::create("CMapData").ok_or("no CMapData in the schema")?;
        root.set_hash("name", name);
        let root = Arc::new(root);
        let doc = MapDoc {
            name,
            file_name,
            source: None,
            header: Meta::new(None),
            root: root.clone(),
            original: None,
            saved: None,
            path: None,
            exists: false,
            in_project: true,
        };
        self.maps.insert(name, doc);
        self.project.get_or_insert_with(Project::new);
        let before = self.selection.clone();
        self.apply_map(name, Some(root.clone()));
        self.push(Step {
            label: "New ymap".into(),
            docs: vec![(DocKey::Map(name), None, Some(Root::Bag(root)))],
            selection: [before.clone(), before],
        });
        self.target = Some(name);
        Ok(name)
    }

    /// A ymap as it's saved (as a resource, like the game's), its doors with
    /// what the game's doors have ([`doors::complete`]).
    fn map_bytes(&self, name: u32) -> Result<Vec<u8>, String> {
        let doc = self.maps.get(&name).filter(|m| m.exists).ok_or("no such ymap")?;
        let mut root = (*doc.root).clone();
        save::update_map(&mut root, &self.data.archetypes);
        let is_door = |a| doors::is_door(&self.data, a);
        doors::complete(&mut root, Some(&doc.header.schema), &doc.file_name, &is_door, &mut HashSet::new());
        let mut meta = doc.header.clone();
        meta.root = Some(root);
        meta.save().map_err(|e| e.to_string())
    }

    /// Writes an edited ymap.
    pub fn save_map(&mut self, name: u32, path: &Path) -> Result<(), String> {
        self.project.get_or_insert_with(Project::new).add_file(path);
        let bytes = self.map_bytes(name)?;
        autosave::write_safely(path, &bytes)?;
        let doc = self.maps.get_mut(&name).unwrap();
        doc.saved = Some(doc.root.clone());
        doc.path = Some(path.to_owned());
        Ok(())
    }

    /// Puts a map's data in place (and in the world).
    fn apply_map(&mut self, name: u32, root: Option<Arc<DataBag>>) {
        let Some(doc) = self.maps.get_mut(&name) else { return };
        match root {
            Some(root) => {
                doc.exists = true;
                doc.root = root.clone();
                if doc.is_edited() {
                    self.world.set_map(name, &doc.file_name, root);
                } else {
                    self.world.clear_map(name, doc.original.as_deref());
                }
            }
            None => {
                doc.exists = false;
                if self.target == Some(name) {
                    self.target = None;
                }
                self.world.clear_map(name, None);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Project

    /// Puts a changed file in the project (making one if there's none).
    fn adopt(&mut self, key: DocKey) {
        self.project.get_or_insert_with(Project::new);
        match key {
            DocKey::Map(name) => {
                if let Some(m) = self.maps.get_mut(&name) {
                    m.in_project = true;
                }
            }
            DocKey::Types(file) => {
                if let Some(t) = self.types.get_mut(&file) {
                    t.in_project = true;
                }
            }
            DocKey::Navmesh(name) => {
                if let Some(n) = self.navmeshes.get_mut(&name) {
                    n.in_project = true;
                }
            }
            DocKey::AmvZone(number) => {
                if let Some(z) = self.amv_zones.get_mut(&number) {
                    z.in_project = true;
                }
            }
            DocKey::PauseMap => {}
        }
    }

    /// Makes a new project, saved to `file` (an `.rfproj`); what's edited now
    /// stays in it.
    pub fn new_project(&mut self, file: &Path) -> Result<(), String> {
        let mut p = self.project.take().unwrap_or_default();
        p.file = None;
        let saved = p.save(Some(file));
        self.project = Some(p);
        saved.map(|_| ())
    }

    /// Closes the project: its files go back to the game's, and undo starts
    /// over.
    pub fn close_project(&mut self) {
        let maps: Vec<u32> = self.maps.values().filter(|m| m.in_project).map(|m| m.name).collect();
        for name in maps {
            let doc = self.maps.remove(&name).unwrap();
            self.world.clear_map(name, None);
            let _ = doc;
        }
        let types: Vec<FileRef> = self.types.values().filter(|t| t.in_project).map(|t| t.file).collect();
        for file in types {
            let doc = self.types.remove(&file).unwrap();
            let original = doc.original.clone();
            self.types.insert(file, TypesDoc { root: original.clone(), ..doc });
            self.apply_types(file, original);
            self.types.remove(&file);
        }
        self.navmeshes.clear();
        self.amv_zones.clear();
        self.project = None;
        self.assets.clear();
        self.load_pause_map(None);
        self.refresh_data();
        self.selection.clear();
        self.target = None;
        self.undo.clear();
        self.redo.clear();
    }

    /// Opens an `.rfproj` (closing the project there is): its ymaps and ytyps
    /// replace the game's, or add to them.
    pub fn open_project(&mut self, file: &Path) -> Result<Vec<String>, String> {
        let project = Project::load(file)?;
        self.close_project();
        let items = project.items();
        self.load_pause_map(project.pause_map.as_ref());
        self.project = Some(project);
        Ok(self.load_project_files(&items))
    }

    /// Adds files to the project and loads them; returns the problems.
    pub fn add_project_files(&mut self, files: &[PathBuf]) -> Vec<String> {
        let project = self.project.get_or_insert_with(Project::new);
        for f in files {
            project.add_file(f);
        }
        let mut files = files.to_vec();
        files.sort_by_key(|f| project::load_order(f));
        self.load_project_files(&files)
    }

    /// Adds a folder (its game files) to the project and loads them.
    pub fn add_project_folder(&mut self, folder: &Path) -> Vec<String> {
        let project = self.project.get_or_insert_with(Project::new);
        let before = project.items();
        project.add_folder(folder);
        let new: Vec<PathBuf> = project.items().into_iter().filter(|f| !before.contains(f)).collect();
        self.load_project_files(&new)
    }

    fn load_project_files(&mut self, files: &[PathBuf]) -> Vec<String> {
        // The models, textures and ytyps first, so the ymaps find them.
        self.refresh_data();
        let mut problems = Vec::new();
        for f in files {
            let result = match project::extension(f).as_str() {
                "ymap" => self.load_map_file(f),
                "ytyp" => self.load_types_file(f),
                "ynv" => self.load_navmesh_file(f),
                "ymt" if amvzone::zone_number(f).is_some() => self.load_amv_zone_file(f),
                _ => Err(String::new()),
            };
            match result {
                Ok(()) => {}
                Err(e) if e.is_empty() => {
                    if !self.assets.contains(f) {
                        self.assets.push(f.clone());
                    }
                }
                Err(e) => problems.push(e),
            }
        }
        problems
    }

    /// A ymap from disk, in place of the game's of the same name (or added).
    fn load_map_file(&mut self, path: &Path) -> Result<(), String> {
        let shown = path.display().to_string();
        let bytes = std::fs::read(path).map_err(|e| format!("{shown}: {e}"))?;
        let mut header = Meta::read(&bytes).map_err(|e| format!("{shown}: {e}"))?;
        let saved = Arc::new(header.root.take().ok_or_else(|| format!("{shown}: no map data"))?);
        // Trees painted before the brush knew the game's values for their
        // batches get them, which leaves the ymap to save.
        let mut fixed = (*saved).clone();
        let root = if batches::as_the_games(&mut fixed) { Arc::new(fixed) } else { saved.clone() };
        let file_name = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        let name = self.hashes.ensure(&file_name);
        let doc = MapDoc {
            name,
            source: self.world.map_file(name),
            file_name,
            header,
            root: root.clone(),
            original: None,
            saved: Some(saved),
            path: Some(path.to_owned()),
            exists: true,
            in_project: true,
        };
        self.maps.insert(name, doc);
        self.apply_map(name, Some(root));
        Ok(())
    }

    /// A ytyp from disk in place of the game's of the same name, for its
    /// interiors. (New ytyps, with new archetypes, aren't loaded yet.)
    fn load_types_file(&mut self, path: &Path) -> Result<(), String> {
        let shown = path.display().to_string();
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        let file = self.data.stream_entry("ytyp", joaat(&stem)).ok_or_else(String::new)?;
        let bytes = std::fs::read(path).map_err(|e| format!("{shown}: {e}"))?;
        let mut meta = Meta::read(&bytes).map_err(|e| format!("{shown}: {e}"))?;
        let root = Arc::new(meta.root.take().ok_or_else(|| format!("{shown}: no data"))?);
        let doc = self.open_types(file)?;
        doc.root = root.clone();
        doc.saved = Some(root.clone());
        doc.path = Some(path.to_owned());
        doc.in_project = true;
        self.apply_types(file, root);
        Ok(())
    }

    /// The project's files, loaded or not, and what's edited but not saved
    /// yet.
    pub fn project_entries(&self) -> Vec<ProjectEntry> {
        let mut out = Vec::new();
        for m in self.maps.values().filter(|m| m.in_project && m.exists) {
            out.push(ProjectEntry {
                name: format!("{}.ymap", m.file_name),
                doc: Some(DocKey::Map(m.name)),
                path: m.path.clone(),
                dirty: m.is_dirty(),
            });
        }
        for t in self.types.values().filter(|t| t.in_project) {
            out.push(ProjectEntry {
                name: format!("{}.ytyp", t.file_name),
                doc: Some(DocKey::Types(t.file)),
                path: t.path.clone(),
                dirty: t.is_dirty(),
            });
        }
        for n in self.navmeshes.values().filter(|n| n.in_project) {
            out.push(ProjectEntry {
                name: format!("{}.ynv", n.file_name),
                doc: Some(DocKey::Navmesh(n.name)),
                path: n.path.clone(),
                dirty: n.is_dirty(),
            });
        }
        for z in self.amv_zones.values().filter(|z| z.in_project) {
            out.push(ProjectEntry {
                name: format!("{}.ymt", z.file_name()),
                doc: Some(DocKey::AmvZone(z.number)),
                path: z.path.clone(),
                dirty: z.is_dirty(),
            });
        }
        for f in &self.assets {
            let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            out.push(ProjectEntry { name, doc: None, path: Some(f.clone()), dirty: false });
        }
        if !self.pause_map.is_empty() || self.pause_map_dirty() {
            out.push(ProjectEntry {
                name: pausemap::DOC_NAME.into(),
                doc: Some(DocKey::PauseMap),
                path: self.project.as_ref().and_then(|p| p.file.clone()),
                dirty: self.pause_map_dirty(),
            });
        }
        out.sort_by(|a, b| {
            let order = |e: &ProjectEntry| project::load_order(Path::new(&e.name));
            order(a).cmp(&order(b)).then_with(|| a.name.cmp(&b.name))
        });
        out
    }

    /// Where a file of the project is saved: where it was, or the project's
    /// folder.
    pub fn save_path(&self, doc: DocKey) -> Option<PathBuf> {
        let (path, name) = match doc {
            DocKey::Map(n) => self.maps.get(&n).map(|m| (m.path.clone(), format!("{}.ymap", m.file_name)))?,
            DocKey::Types(f) => self.types.get(&f).map(|t| (t.path.clone(), format!("{}.ytyp", t.file_name)))?,
            DocKey::Navmesh(n) => self.navmeshes.get(&n).map(|d| (d.path.clone(), format!("{}.ynv", d.file_name)))?,
            DocKey::AmvZone(n) => self.amv_zones.get(&n).map(|z| (z.path.clone(), format!("{}.ymt", z.file_name())))?,
            // In the .rfproj.
            DocKey::PauseMap => return self.project.as_ref()?.file.clone(),
        };
        path.or_else(|| Some(self.project.as_ref()?.dir()?.join(name)))
    }

    pub fn save_doc(&mut self, doc: DocKey, path: &Path) -> Result<(), String> {
        match doc {
            DocKey::Map(n) => self.save_map(n, path)?,
            DocKey::Types(f) => self.save_types(f, path)?,
            DocKey::Navmesh(n) => self.save_navmesh(n, path)?,
            DocKey::AmvZone(n) => self.save_amv_zone(n, path)?,
            // It goes in the .rfproj: a project not saved yet is saved there.
            DocKey::PauseMap => {
                let p = self.project.get_or_insert_with(Project::new);
                if p.file.is_none() {
                    p.file = Some(path.to_owned());
                }
            }
        }
        self.save_project_file()
    }

    /// Writes the `.rfproj`, if the project has one.
    pub fn save_project_file(&mut self) -> Result<(), String> {
        match &mut self.project {
            Some(p) if p.file.is_some() => {
                p.pause_map = (!self.pause_map.is_empty()).then(|| self.pause_map.to_json());
                p.save(None)?;
                self.pause_map_saved = self.pause_map.clone();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Saves every changed file of the project where it goes. Returns the
    /// ones that have nowhere to go yet (the project isn't saved).
    pub fn save_all(&mut self) -> Result<Vec<DocKey>, String> {
        let mut homeless = Vec::new();
        for e in self.project_entries().into_iter().filter(|e| e.dirty) {
            let Some(doc) = e.doc else { continue };
            match self.save_path(doc) {
                Some(path) => match doc {
                    DocKey::Map(n) => self.save_map(n, &path)?,
                    DocKey::Types(f) => self.save_types(f, &path)?,
                    DocKey::Navmesh(n) => self.save_navmesh(n, &path)?,
                    DocKey::AmvZone(n) => self.save_amv_zone(n, &path)?,
                    // Written with the .rfproj, below.
                    DocKey::PauseMap => {}
                },
                None => homeless.push(doc),
            }
        }
        self.save_project_file()?;
        Ok(homeless)
    }

    /// The project's `_manifest.ymf`, as XML (the C#'s
    /// `RDR2ProjectYmfGenerator`): the ytyps each of its ymaps needs, and for
    /// interiors the ytyps their entities need.
    pub fn manifest_xml(&self) -> String {
        use std::collections::{BTreeMap, BTreeSet};
        let ytyp_of = |archetype: u32| {
            let a = self.data.archetypes.get(&archetype)?;
            // Its file name: a project file's path has the system's separators.
            let name = self.fs.name(a.ytyp);
            Some(name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s).to_lowercase())
        };
        let mut imaps: BTreeMap<String, (BTreeSet<String>, bool)> = BTreeMap::new();
        let mut ityps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        // The interiors placed, by archetype name: each one's bounds are the
        // ybn of its name.
        let mut interiors: BTreeSet<String> = BTreeSet::new();
        let mlo_class = joaat("CMloArchetypeDef");
        for m in self.maps.values().filter(|m| m.in_project && m.exists) {
            let (deps, interior) = imaps.entry(m.file_name.clone()).or_default();
            for def in lod::entities(&m.root).iter().flatten() {
                let archetype = def.hash("archetypeName");
                let Some(ytyp) = ytyp_of(archetype) else { continue };
                deps.insert(ytyp.clone());
                if placement::is_mlo_instance(def) {
                    *interior = true;
                    interiors.insert(self.hashes.xml_name(archetype));
                    let typdeps = ityps.entry(ytyp.clone()).or_default();
                    // The interior's own entities, from its (maybe edited) ytyp.
                    let a = &self.data.archetypes[&archetype];
                    let root = match self.types.get(&a.ytyp) {
                        Some(t) => Some(t.root.clone()),
                        None => self.data.archetype_bag(&self.fs, &self.hashes, archetype).map(|b| {
                            let mut wrap = Meta::create("CMapTypes").expect("CMapTypes");
                            wrap.set_object(
                                "archetypes",
                                Some(rf_formats::formats::databag::Value::Bags(vec![Some(b)])),
                            );
                            Arc::new(wrap)
                        }),
                    };
                    let Some(root) = root else { continue };
                    for mlo in interior::archetypes(&root).iter().flatten().filter(|b| b.class_name() == mlo_class) {
                        if mlo.hash("name") != archetype {
                            continue;
                        }
                        let sets = mlo.bags("entitySets").unwrap_or_default().iter().flatten();
                        for e in lod::entities(mlo).iter().chain(sets.flat_map(|s| lod::entities(s).iter())).flatten() {
                            // Not itself: no ytyp of the game depends on itself.
                            if let Some(y) = ytyp_of(e.hash("archetypeName")).filter(|y| *y != ytyp) {
                                typdeps.insert(y);
                            }
                        }
                    }
                }
            }
            if deps.is_empty() {
                imaps.remove(&m.file_name);
            }
        }
        let mut x =
            String::from("<CPackFileMetaData>\n  <MapDataGroups/>\n  <HDTxdBindingArray/>\n  <imapDependencies/>\n");
        if imaps.is_empty() {
            x.push_str("  <imapDependencies_2/>\n");
        } else {
            x.push_str("  <imapDependencies_2>\n");
            for (name, (deps, interior)) in &imaps {
                x.push_str(&format!("    <Item>\n      <imapName>{name}</imapName>\n"));
                x.push_str(if *interior {
                    "      <manifestFlags>INTERIOR_DATA</manifestFlags>\n"
                } else {
                    "      <manifestFlags/>\n"
                });
                x.push_str("      <itypDepArray>\n");
                for d in deps {
                    x.push_str(&format!("        <Item>{d}</Item>\n"));
                }
                x.push_str("      </itypDepArray>\n    </Item>\n");
            }
            x.push_str("  </imapDependencies_2>\n");
        }
        if ityps.is_empty() {
            x.push_str("  <itypDependencies_2/>\n");
        } else {
            x.push_str("  <itypDependencies_2>\n");
            for (name, deps) in &ityps {
                x.push_str(&format!(
                    "    <Item>\n      <itypName>{name}</itypName>\n      <manifestFlags>INTERIOR_DATA</manifestFlags>\n      <itypDepArray>\n"
                ));
                for d in deps {
                    x.push_str(&format!("        <Item>{d}</Item>\n"));
                }
                x.push_str("      </itypDepArray>\n    </Item>\n");
            }
            x.push_str("  </itypDependencies_2>\n");
        }
        if interiors.is_empty() {
            x.push_str("  <Interiors/>\n");
        } else {
            x.push_str("  <Interiors itemType=\"CInteriorBoundsFiles\">\n");
            for name in &interiors {
                x.push_str(&format!(
                    "    <Item>\n      <Name>{name}</Name>\n      <Bounds>\n        <Item>{name}</Item>\n      </Bounds>\n    </Item>\n"
                ));
            }
            x.push_str("  </Interiors>\n");
        }
        x.push_str("</CPackFileMetaData>\n");
        x
    }

    /// Writes the project's `_manifest.ymf` (PSO, as the game's) and adds it
    /// to the project.
    pub fn write_manifest(&mut self, path: &Path) -> Result<(), String> {
        let cx = rf_formats::formats::XmlContext { hashes: &self.hashes, folder: None };
        let data = rf_formats::formats::pso::from_xml(&self.manifest_xml(), &cx).map_err(|e| e.to_string())?;
        autosave::write_safely(path, &data)?;
        let project = self.project.get_or_insert_with(Project::new);
        project.add_file(path);
        if !self.assets.iter().any(|f| f == path) {
            self.assets.push(path.to_owned());
        }
        self.save_project_file()
    }

    /// Whether the project has an interior that one of its ymaps places: the
    /// export bakes its light.
    pub fn has_interior(&self) -> bool {
        let types = self.types.values().filter(|t| t.in_project);
        let mlos: HashSet<u32> = types
            .flat_map(|t| interior::archetypes(&t.root).iter().flatten())
            .filter(|a| a.bags("rooms").is_some())
            .map(|a| a.hash("name"))
            .collect();
        let maps = self.maps.values().filter(|m| m.in_project && m.exists);
        !mlos.is_empty()
            && maps
                .flat_map(|m| lod::entities(&m.root).iter().flatten())
                .any(|e| placement::is_mlo_instance(e) && mlos.contains(&e.hash("archetypeName")))
    }

    /// Whether anything changed isn't saved (the files or the `.rfproj`).
    pub fn has_unsaved(&self) -> bool {
        self.project_entries().iter().any(|e| e.dirty)
    }

    /// Takes a file out of the project: the game's is used again (its edits
    /// are dropped).
    pub fn remove_from_project(&mut self, entry: &ProjectEntry) {
        if let Some(path) = &entry.path
            && let Some(p) = &mut self.project
            && entry.doc != Some(DocKey::PauseMap)
        {
            p.remove_file(path);
        }
        match entry.doc {
            Some(DocKey::Map(name)) => {
                self.maps.remove(&name);
                self.world.clear_map(name, None);
                if self.target == Some(name) {
                    self.target = None;
                }
            }
            Some(DocKey::Types(file)) => {
                if let Some(doc) = self.types.remove(&file) {
                    let original = doc.original.clone();
                    self.types.insert(file, TypesDoc { root: original.clone(), ..doc });
                    self.apply_types(file, original);
                    self.types.remove(&file);
                }
            }
            Some(DocKey::Navmesh(name)) => {
                self.navmeshes.remove(&name);
            }
            Some(DocKey::AmvZone(number)) => {
                self.amv_zones.remove(&number);
            }
            // Nothing drawn on the pause map any more.
            Some(DocKey::PauseMap) => {
                self.pause_map = Arc::default();
                if let Some(p) = &mut self.project {
                    p.pause_map = None;
                }
            }
            None => self.assets.retain(|f| Some(f) != entry.path.as_ref()),
        }
        self.refresh_data();
        self.selection.retain(|id| self.maps.contains_key(&id.node));
        self.undo.clear();
        self.redo.clear();
    }

    // -----------------------------------------------------------------------
    // Selection

    pub fn selection(&self) -> &[EntityId] {
        &self.selection
    }

    /// Selects entities (not an undo step); opens their maps, and the ytyps
    /// of interior entities.
    pub fn select(&mut self, ids: Vec<EntityId>) {
        for id in &ids {
            self.open_entity(*id);
        }
        self.selection = ids;
    }

    /// Opens what an entity is in, to read and change it: its ymap, and for
    /// an interior entity or an interior instance (to list its entities) the
    /// interior's ytyp.
    fn open_entity(&mut self, id: EntityId) {
        if let Err(e) = self.open(id.node) {
            log::warn!("{e}");
            return;
        }
        if let Some(def) = lod::entities(&self.maps[&id.node].root).get(id.entity as usize).cloned().flatten()
            && (id.interior_entity != u32::MAX || placement::is_mlo_instance(&def))
            && let Some(a) = self.data.archetypes.get(&def.hash("archetypeName"))
            && let Err(e) = self.open_types(a.ytyp)
        {
            log::warn!("{e}");
        }
    }

    /// Where an interior entity is defined (its ytyp must be open).
    fn interior_ref(&self, id: EntityId) -> Option<InteriorRef> {
        if id.interior_entity == u32::MAX || id.batch_instance().is_some() {
            return None;
        }
        let def = lod::entities(&self.map(id.node)?.root).get(id.entity as usize)?.as_ref()?;
        let a = self.data.archetypes.get(&def.hash("archetypeName"))?;
        let mlo = interior::archetypes(&self.types.get(&a.ytyp)?.root).get(a.index as usize)?.as_ref()?;
        let slot = interior::slot(mlo, id.interior_entity as usize)?;
        Some(InteriorRef { ytyp: a.ytyp, archetype: a.index as usize, slot, instance: Placement::of_entity(def) })
    }

    /// The interior archetype (`CMloArchetypeDef`) an entity is in, or that an
    /// interior instance places; its ytyp must be open (selecting opens it).
    pub fn interior_archetype(&self, id: EntityId) -> Option<&DataBag> {
        if id.batch_instance().is_some() {
            return None;
        }
        let def = lod::entities(&self.map(id.node)?.root).get(id.entity as usize)?.as_ref()?;
        if id.interior_entity == u32::MAX && !placement::is_mlo_instance(def) {
            return None;
        }
        let a = self.data.archetypes.get(&def.hash("archetypeName"))?;
        interior::archetypes(&self.types.get(&a.ytyp)?.root).get(a.index as usize)?.as_ref()
    }

    fn interior_def(&self, r: &InteriorRef) -> Option<&DataBag> {
        let mlo = interior::archetypes(&self.types.get(&r.ytyp)?.root).get(r.archetype)?.as_ref()?;
        interior::entity(mlo, r.slot)
    }

    /// Adds an entity to the selection, or takes it out.
    pub fn toggle(&mut self, id: EntityId) {
        let mut ids = self.selection.clone();
        match ids.iter().position(|s| *s == id) {
            Some(i) => {
                ids.remove(i);
            }
            None => ids.push(id),
        }
        self.select(ids);
    }

    /// An entity's definition: a ymap's `CEntityDef` or `CMloInstanceDef`, or
    /// an interior's `CEntityDef` (placed in the interior's space).
    pub fn entity_def(&self, id: EntityId) -> Option<&DataBag> {
        if let Some(r) = id.batch_instance() {
            return batches::instance(&self.map(id.node)?.root, r).map(|(_, item)| item);
        }
        if id.interior_entity != u32::MAX {
            return self.interior_def(&self.interior_ref(id)?);
        }
        lod::entities(&self.map(id.node)?.root).get(id.entity as usize)?.as_ref()
    }

    /// A ymap entity as the game has it (found by its id, as the entities
    /// may have moved in the list): for the Inspector's "changed" marks.
    /// `None` for new ymaps, new entities, interiors' and batches'.
    pub fn original_entity_def(&self, id: EntityId) -> Option<&DataBag> {
        if id.batch_instance().is_some() || id.interior_entity != u32::MAX {
            return None;
        }
        let doc = self.map(id.node)?;
        let original = doc.original.as_ref()?;
        let now = lod::entities(&doc.root).get(id.entity as usize)?.as_ref()?;
        let key = joaat("id");
        let guid = now.u64(key);
        let list = lod::entities(original);
        // Where it was, if it's still the same one; else by its id.
        match list.get(id.entity as usize).and_then(Option::as_ref) {
            Some(d) if d.u64(key) == guid => Some(d),
            _ => list.iter().flatten().find(|d| d.u64(key) == guid && guid != 0),
        }
    }

    /// Where an entity is in the world.
    pub fn placement(&self, id: EntityId) -> Option<Placement> {
        if let Some(r) = id.batch_instance() {
            return match self.map(id.node) {
                Some(doc) => batches::placement(&doc.root, r),
                None => {
                    let e = self.world.entity(id)?;
                    let (scale, orientation, position) =
                        glam::Mat4::from_cols_array(&e.transform).to_scale_rotation_translation();
                    Some(Placement { position, orientation, scale })
                }
            };
        }
        if let Some(r) = self.interior_ref(id) {
            let local = Placement::of_entity(self.interior_def(&r)?);
            let mlo = r.instance;
            return Some(Placement {
                position: mlo.position + mlo.orientation * local.position,
                orientation: (mlo.orientation * local.orientation).normalize(),
                scale: local.scale,
            });
        }
        if let Some(def) = self.entity_def(id) {
            return Some(Placement::of_entity(def));
        }
        let e = self.world.entity(id)?;
        let (scale, orientation, position) = glam::Mat4::from_cols_array(&e.transform).to_scale_rotation_translation();
        Some(Placement { position, orientation, scale })
    }

    /// A world placement in an interior's space (`RDR2Entity.ApplyTransforms`).
    fn to_interior(r: &InteriorRef, p: Placement) -> Placement {
        let inv = r.instance.orientation.inverse();
        Placement {
            position: inv * (p.position - r.instance.position),
            orientation: (inv * p.orientation).normalize(),
            scale: p.scale,
        }
    }

    /// Whether an entity can be changed here.
    pub fn is_editable(&self, id: EntityId) -> bool {
        self.entity_def(id).is_some()
    }

    // -----------------------------------------------------------------------
    // Changes

    /// Shows entities elsewhere while dragging, without a step.
    pub fn preview(&mut self, items: &[(EntityId, Placement)]) {
        for (id, p) in items {
            self.world.preview_transform(*id, p.matrix().to_cols_array());
        }
    }

    /// Moves entities: one step.
    pub fn set_placements(&mut self, label: &str, items: &[(EntityId, Placement)]) {
        // Instances of batches: their batches' maps changed first.
        let mut seed: HashMap<DocKey, DataBag> = HashMap::new();
        let instances: Vec<(EntityId, Placement)> =
            items.iter().copied().filter(|(id, _)| id.batch_instance().is_some() && self.is_editable(*id)).collect();
        for (id, p) in &instances {
            let key = DocKey::Map(id.node);
            let Some(base) = self.root(key) else { continue };
            let root = seed.entry(key).or_insert_with(|| (**base).clone());
            let bounds = self.batch_bounds();
            batches::set(root, &[(id.batch_instance().unwrap(), *p)], &bounds);
        }
        let edits: Vec<(EntityId, Placement)> = items
            .iter()
            .filter(|(id, _)| id.batch_instance().is_none() && self.is_editable(*id))
            .map(|&(id, p)| match self.interior_ref(id) {
                Some(r) => (id, Self::to_interior(&r, p)),
                None => (id, p),
            })
            .collect();
        // An interior's entity moved into another room is that room's from then on.
        for (id, local) in &edits {
            let Some(r) = self.interior_ref(*id) else { continue };
            let key = DocKey::Types(r.ytyp);
            let position: [f32; 3] = local.position.into();
            let Some(base) = self.root(key) else { continue };
            let root = seed.get(&key).unwrap_or(base);
            let room = interior::archetypes(root)
                .get(r.archetype)
                .and_then(Option::as_ref)
                .and_then(|mlo| interior::room_after_move(mlo, r.slot, position));
            let Some(room) = room else { continue };
            let root = seed.entry(key).or_insert_with(|| (**base).clone());
            if let Some(Some(mlo)) = interior::archetypes_mut(root).and_then(|l| l.get_mut(r.archetype)) {
                interior::set_room(mlo, r.slot, room);
            }
        }
        self.change_entities_into(seed, label, edits.iter().map(|(id, _)| *id), |id, def| {
            if let Some((_, p)) = edits.iter().find(|(i, _)| *i == id) {
                p.write_entity(def);
            }
        });
    }

    /// The room an interior's entity is in, by its place among the interior's
    /// rooms ([`interior::room_names`]); `None` for one in no room, and for
    /// what isn't an interior's entity.
    pub fn entity_room(&self, id: EntityId) -> Option<usize> {
        let r = self.interior_ref(id)?;
        let mlo = interior::archetypes(&self.types.get(&r.ytyp)?.root).get(r.archetype)?.as_ref()?;
        interior::room_of(mlo, r.slot)
    }

    /// Puts interior entities in a room of their interior, and in that one
    /// only: one step. Returns how many changed room.
    pub fn set_room(&mut self, ids: &[EntityId], room: usize) -> usize {
        let mut roots: HashMap<DocKey, DataBag> = HashMap::new();
        let mut moved = 0;
        for &id in ids {
            let Some(r) = self.interior_ref(id) else { continue };
            let key = DocKey::Types(r.ytyp);
            let Some(base) = self.root(key) else { continue };
            // (a file is in the step only once something in it changed)
            let changed_before = roots.remove(&key);
            let kept = changed_before.is_some();
            let mut root = changed_before.unwrap_or_else(|| (**base).clone());
            let changed = interior::archetypes_mut(&mut root)
                .and_then(|l| l.get_mut(r.archetype))
                .and_then(Option::as_mut)
                .is_some_and(|mlo| interior::set_room(mlo, r.slot, room));
            moved += usize::from(changed);
            if changed || kept {
                roots.insert(key, root);
            }
        }
        if moved == 0 {
            return 0;
        }
        let selection = self.selection.clone();
        self.commit("Move to room", roots.into_iter().collect(), selection);
        moved
    }

    /// The archetype's box and radius of a batch's bag, for refitting it.
    fn batch_bounds(&self) -> impl Fn(&DataBag) -> Option<batches::Bounds> + '_ {
        |batch: &DataBag| self.data.archetypes.get(&batch.hash(0xA023_A02C)).map(batches::Bounds::of)
    }

    /// Changes the selected entities' definitions with `f`: one step.
    pub fn modify(&mut self, label: &str, mut f: impl FnMut(&mut DataBag)) {
        let ids: Vec<EntityId> = self.selection.iter().copied().filter(|id| self.is_editable(*id)).collect();
        self.change_entities(label, ids.into_iter(), |_, def| f(def));
    }

    /// The light extensions of an archetype, from its ytyp (the one being
    /// edited, or the game's).
    fn light_extensions(&self, archetype: u32) -> Vec<DataBag> {
        let Some(a) = self.data.archetypes.get(&archetype) else { return Vec::new() };
        let read = || Meta::read(&self.fs.extract_loose(a.ytyp).ok()?).ok()?.root.map(Arc::new);
        let Some(root) = self.types.get(&a.ytyp).map(|d| d.root.clone()).or_else(read) else { return Vec::new() };
        let of = interior::archetypes(&root).get(a.index as usize).and_then(Option::as_ref);
        of.map(light_hours::extensions).unwrap_or_default()
    }

    /// Sets the hours the lights of entities are on (a bit an hour), by
    /// giving each its own copies of its archetype's lights; `None` takes
    /// them away, and the entities have their archetypes' hours again.
    pub fn set_light_hours(&mut self, ids: &[EntityId], hours: Option<u32>) {
        // (a light picked in the Light mode is of an entity that isn't selected)
        for id in ids.iter().filter(|id| id.batch_instance().is_none()) {
            self.open_entity(*id);
        }
        let mut of: HashMap<u32, Vec<DataBag>> = HashMap::new();
        for id in ids {
            if let Some(a) = self.entity_def(*id).map(|d| d.hash("archetypeName")) {
                of.entry(a).or_insert_with(|| self.light_extensions(a));
            }
        }
        let plain = |id: &EntityId| id.batch_instance().is_none() && self.is_editable(*id);
        let ids: Vec<EntityId> = ids.iter().copied().filter(plain).collect();
        self.change_entities("Light hours", ids.into_iter(), |_, def| {
            let archetype = of.get(&def.hash("archetypeName")).map_or(&[][..], Vec::as_slice);
            light_hours::set(def, archetype, hours);
        });
    }

    fn change_entities(
        &mut self,
        label: &str,
        ids: impl Iterator<Item = EntityId>,
        f: impl FnMut(EntityId, &mut DataBag),
    ) {
        self.change_entities_into(HashMap::new(), label, ids, f);
    }

    /// [`Editor::change_entities`], over files already changed (`roots`).
    fn change_entities_into(
        &mut self,
        mut roots: HashMap<DocKey, DataBag>,
        label: &str,
        ids: impl Iterator<Item = EntityId>,
        mut f: impl FnMut(EntityId, &mut DataBag),
    ) {
        for id in ids {
            if let Some((grass, b, i)) = id.batch_instance() {
                let key = DocKey::Map(id.node);
                let Some(base) = self.root(key) else { continue };
                let root = roots.entry(key).or_insert_with(|| (**base).clone());
                if let Some(Some(item)) = rf_world::batch::batch_list_mut(root, grass)
                    .and_then(|l| l.get_mut(b as usize))
                    .and_then(Option::as_mut)
                    .and_then(rf_world::batch::instance_list_mut)
                    .and_then(|l| l.get_mut(i as usize))
                {
                    f(id, item);
                }
                continue;
            }
            match self.interior_ref(id) {
                Some(r) => {
                    let key = DocKey::Types(r.ytyp);
                    let Some(base) = self.root(key) else { continue };
                    let root = roots.entry(key).or_insert_with(|| (**base).clone());
                    if let Some(def) = interior::archetypes_mut(root)
                        .and_then(|l| l.get_mut(r.archetype))
                        .and_then(Option::as_mut)
                        .and_then(|mlo| interior::entity_mut(mlo, r.slot))
                    {
                        f(id, def);
                    }
                }
                None => {
                    let key = DocKey::Map(id.node);
                    let Some(base) = self.root(key) else { continue };
                    let root = roots.entry(key).or_insert_with(|| (**base).clone());
                    if let Some(Some(def)) = lod::entities_mut(root).get_mut(id.entity as usize) {
                        f(id, def);
                    }
                }
            }
        }
        if roots.is_empty() {
            return;
        }
        let selection = self.selection.clone();
        self.commit(label, roots.into_iter().collect(), selection);
    }

    /// Records a step changing files to `roots`, and applies it.
    fn commit(&mut self, label: &str, roots: Vec<(DocKey, DataBag)>, selection: Vec<EntityId>) {
        let roots = roots.into_iter().map(|(k, r)| (k, Root::Bag(Arc::new(r)))).collect();
        self.commit_with_selection(label, roots, selection);
    }

    /// [`Editor::commit`] for files of any kind, keeping the selection.
    pub(crate) fn commit_roots(&mut self, label: &str, roots: Vec<(DocKey, Root)>) {
        let selection = self.selection.clone();
        self.commit_with_selection(label, roots, selection);
    }

    fn commit_with_selection(&mut self, label: &str, roots: Vec<(DocKey, Root)>, selection: Vec<EntityId>) {
        self.end_stroke("Brush stroke");
        let mut docs = Vec::new();
        for (key, after) in roots {
            let before = self.doc_root(key);
            self.apply(key, Some(after.clone()));
            self.adopt(key);
            docs.push((key, before, Some(after)));
        }
        let before = std::mem::replace(&mut self.selection, selection.clone());
        self.push(Step { label: label.to_owned(), docs, selection: [before, selection] });
    }

    fn push(&mut self, step: Step) {
        self.undo.push(step);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Removes the selected entities, fixing the indices that point at the
    /// ones after them (LOD parents; for interiors, rooms, portals and sets).
    /// Refuses entities with LOD children.
    pub fn delete_selected(&mut self) -> Result<(), String> {
        let mut roots = HashMap::new();
        self.remove_entities(&self.selection.clone(), &mut roots)?;
        if !roots.is_empty() {
            self.commit("Delete", roots.into_iter().collect(), Vec::new());
        }
        Ok(())
    }

    /// Removes entities from their files, as changed in `roots` (taken from
    /// the open ones when not there yet): ymaps, the maps that point into
    /// them by index, and their interiors' ytyps. Refuses entities with LOD
    /// children, and ones that can't be edited. Returns, for each ymap that
    /// lost entities, each old index's new one.
    fn remove_entities(
        &mut self,
        ids: &[EntityId],
        roots: &mut HashMap<DocKey, DataBag>,
    ) -> Result<HashMap<u32, Vec<Option<u32>>>, String> {
        let mut by_map: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut by_interior: HashMap<(FileRef, usize), Vec<interior::Slot>> = HashMap::new();
        let mut instances: HashMap<u32, Vec<batches::InstanceRef>> = HashMap::new();
        for id in ids {
            if !self.is_editable(*id) {
                return Err("something selected can't be edited".into());
            }
            if let Some(r) = id.batch_instance() {
                instances.entry(id.node).or_default().push(r);
                continue;
            }
            match self.interior_ref(*id) {
                Some(r) => by_interior.entry((r.ytyp, r.archetype)).or_default().push(r.slot),
                None => by_map.entry(id.node).or_default().push(id.entity),
            }
        }
        // (refused before anything changes)
        for (name, removed) in &by_map {
            let doc = self.map(*name).ok_or("map not open")?;
            if let Some(i) = lod::with_children(&doc.root, removed) {
                let archetype = lod::entities(&doc.root)[i as usize].as_ref().map_or(0, |d| d.hash("archetypeName"));
                return Err(format!("{} has LOD children: delete them first", self.hashes.name(archetype)));
            }
        }
        for ((ytyp, archetype), slots) in by_interior {
            let root = roots.entry(DocKey::Types(ytyp)).or_insert_with(|| (*self.types[&ytyp].root).clone());
            if let Some(Some(mlo)) = interior::archetypes_mut(root).and_then(|l| l.get_mut(archetype)) {
                interior::remove(mlo, &slots);
            }
        }
        for (name, refs) in instances {
            let root = roots.entry(DocKey::Map(name)).or_insert_with(|| (*self.maps[&name].root).clone());
            batches::remove(root, &refs, &self.batch_bounds());
        }
        let mut remaps = HashMap::new();
        for (name, mut removed) in by_map {
            removed.sort_unstable();
            removed.dedup();
            let root = roots.entry(DocKey::Map(name)).or_insert_with(|| (*self.maps[&name].root).clone());
            let r = lod::remove(root, &removed);
            // Child maps point into this one by index.
            for child in self.world.child_maps(name) {
                if self.open(child).is_err() {
                    continue;
                }
                let key = DocKey::Map(child);
                let changed = roots.remove(&key);
                let was_changed = changed.is_some();
                let mut c = changed.unwrap_or_else(|| (*self.maps[&child].root).clone());
                if lod::follow_parent_map(&mut c, &r.remap) || was_changed {
                    roots.insert(key, c);
                }
            }
            // The parents of removed entities in the parent map have fewer children.
            if !r.parent_lost.is_empty()
                && let Some(parent) = self.world.parent_map(name)
                && self.open(parent).is_ok()
            {
                let root = roots.entry(DocKey::Map(parent)).or_insert_with(|| (*self.maps[&parent].root).clone());
                lod::drop_children(root, &r.parent_lost);
            }
            remaps.insert(name, r.remap);
        }
        Ok(remaps)
    }

    /// Copies the selected entities, as standalone ones (no LOD links).
    fn detached(def: &DataBag) -> DataBag {
        let mut d = def.clone();
        d.set_i32("parentIndex", -1);
        d.set_u32("numChildren", 0);
        d.set_u64("id", 0);
        d.set_u32("flags", d.u32("flags") & !lod::LOD_IN_PARENT_MAP);
        if d.enum_value("lodLevel") == lod_level::HD {
            d.set_enum_value("lodLevel", lod_level::ORPHAN_HD);
        }
        d
    }

    /// A copy of an entity, [detached](Self::detached): a door without its
    /// door hash, which saving gives it one of its own ([`doors`]).
    fn copied(def: &DataBag) -> DataBag {
        let mut d = Self::detached(def);
        doors::forget_hash(&mut d);
        d
    }

    /// Duplicates the selected entities where they are (as the C#'s
    /// Shift+drag): into their ymaps, or their interiors (in the same rooms).
    /// Selects the copies.
    pub fn duplicate_selected(&mut self) -> Result<(), String> {
        let mut roots: HashMap<DocKey, DataBag> = HashMap::new();
        // Interior copies: (their id without the index, the MLO, the slot).
        let mut interior_copies = Vec::new();
        let mut copies = Vec::new();
        for id in self.selection.clone() {
            if let Some(r) = id.batch_instance() {
                let key = DocKey::Map(id.node);
                let root = roots.entry(key).or_insert_with(|| (*self.maps[&id.node].root).clone());
                for (grass, b, i) in batches::duplicate(root, &[r], &self.batch_bounds()) {
                    copies.push(EntityId::instance(id.node, grass, b, i));
                }
                continue;
            }
            let def = self.entity_def(id).ok_or("something selected can't be edited")?;
            let copy = Self::copied(def);
            match self.interior_ref(id) {
                Some(r) => {
                    let key = DocKey::Types(r.ytyp);
                    let root = roots.entry(key).or_insert_with(|| (*self.types[&r.ytyp].root).clone());
                    let mlo = interior::archetypes_mut(root)
                        .and_then(|l| l.get_mut(r.archetype))
                        .and_then(Option::as_mut)
                        .ok_or("interior not found")?;
                    let slot = interior::duplicate(mlo, r.slot, copy).ok_or("interior not found")?;
                    interior_copies.push((copies.len(), r, slot));
                    copies.push(id);
                }
                None => {
                    let key = DocKey::Map(id.node);
                    let root = roots.entry(key).or_insert_with(|| (*self.maps[&id.node].root).clone());
                    let list = lod::entities_mut(root);
                    copies.push(EntityId { node: id.node, entity: list.len() as u32, interior_entity: u32::MAX });
                    list.push(Some(copy));
                }
            }
        }
        // Copies in interiors count after every change to their interior.
        for (i, r, slot) in interior_copies {
            let root = &roots[&DocKey::Types(r.ytyp)];
            if let Some(mlo) = interior::archetypes(root).get(r.archetype).and_then(Option::as_ref) {
                copies[i].interior_entity = interior::world_index(mlo, slot);
            }
        }
        if !copies.is_empty() {
            self.commit("Duplicate", roots.into_iter().collect(), copies);
        }
        Ok(())
    }

    /// Copies the selected entities, as standalone ones placed in the world.
    pub fn copy(&mut self) {
        self.clipboard = self
            .selection
            .iter()
            .filter_map(|id| {
                if id.batch_instance().is_some() {
                    return self.instance_as_entity(*id);
                }
                let mut def = Self::copied(self.entity_def(*id)?);
                if id.interior_entity != u32::MAX {
                    self.placement(*id)?.write_entity(&mut def);
                }
                Some(def)
            })
            .collect();
    }

    /// A batch's instance as a standalone entity of its archetype, where it is.
    fn instance_as_entity(&self, id: EntityId) -> Option<DataBag> {
        let (grass, b, _) = id.batch_instance()?;
        let archetype = batches::batch(&self.map(id.node)?.root, grass, b)?.hash(0xA023_A02C);
        let arch = self.data.archetypes.get(&archetype)?;
        let mut def = Meta::create("CEntityDef")?;
        def.set_hash("archetypeName", archetype);
        def.set_i32("parentIndex", -1);
        def.set_f32("lodDist", arch.lod_dist);
        def.set_enum_value("lodLevel", lod_level::ORPHAN_HD);
        def.set_u8("blendAgeLayer", 255);
        def.set_u8("blendAgeDirt", 255);
        let mut p = self.placement(id)?;
        p.scale.y = p.scale.x;
        p.write_entity(&mut def);
        Some(def)
    }

    pub fn can_paste(&self) -> bool {
        !self.clipboard.is_empty()
    }

    /// The ymap new things go in, or what to do to have one.
    fn target_map(&self) -> Result<u32, String> {
        if let Some(t) = self.target.filter(|t| self.map(*t).is_some()) {
            return Ok(t);
        }
        Err(if self.maps.values().any(|m| m.in_project && m.exists) {
            "Choose where new objects go: Into, over the map, or the pin beside a ymap in Project".into()
        } else {
            "Make a ymap for new things first: New ymap in the Project pane".into()
        })
    }

    /// Pastes copied entities where they were, into the target ymap.
    /// With an interior to place in ([`Editor::place_interior`]), into that
    /// interior instead, each in the room it's in.
    pub fn paste(&mut self) -> Result<(), String> {
        if let Some(instance) = self.place_interior {
            let defs = self.clipboard.clone();
            let (key, root, ids) = self.add_to_interior(instance, defs)?;
            self.commit("Paste", vec![(key, root)], ids);
            return Ok(());
        }
        let target = self.target_map()?;
        let mut root = (*self.maps[&target].root).clone();
        let list = lod::entities_mut(&mut root);
        let mut ids = Vec::new();
        for def in &self.clipboard {
            ids.push(EntityId { node: target, entity: list.len() as u32, interior_entity: u32::MAX });
            list.push(Some(def.clone()));
        }
        self.commit("Paste", vec![(DocKey::Map(target), root)], ids);
        Ok(())
    }

    /// Whether an archetype is one the game places in prop batches
    /// (`MAP_ENTITY_TYPE_PROP_BATCH`: its trees and bushes).
    fn is_prop_batch(&self, archetype: u32) -> bool {
        let schema = rf_formats::formats::meta::rsc_schema();
        self.data
            .archetype_bag(&self.fs, &self.hashes, archetype)
            .and_then(|a| a.enum_string(0x07D1_64A8u32, Some(schema), &self.hashes))
            .is_some_and(|t| t == "MAP_ENTITY_TYPE_PROP_BATCH")
    }

    /// The interiors placed in the edited ymaps, each with its ymap's and its
    /// archetype's names: where objects can be placed besides a ymap.
    pub fn placed_interiors(&self) -> Vec<(EntityId, String)> {
        let mut list = Vec::new();
        for m in self.edited_maps() {
            for (i, def) in lod::entities(&m.root).iter().enumerate() {
                if let Some(def) = def.as_ref().filter(|d| placement::is_mlo_instance(d)) {
                    let id = EntityId { node: m.name, entity: i as u32, interior_entity: u32::MAX };
                    list.push((id, format!("{} > {}", m.file_name, self.hashes.name(def.hash("archetypeName")))));
                }
            }
        }
        list
    }

    /// The interiors objects can go in: the ones placed in the edited ymaps,
    /// and the game's whose entities are drawn; each with its ymap's and its
    /// archetype's names and how far it is from `from`, nearest first.
    pub fn interiors_around(&self, from: glam::Vec3) -> Vec<(EntityId, String, f32)> {
        let mut list: Vec<(EntityId, String, f32)> = Vec::new();
        for (id, name) in self.placed_interiors() {
            if let Some(p) = self.placement(id) {
                list.push((id, name, p.position.distance(from)));
            }
        }
        for e in self.world.visible() {
            if e.id.interior_entity == u32::MAX || e.id.batch_instance().is_some() {
                continue;
            }
            let id = EntityId { interior_entity: u32::MAX, ..e.id };
            if list.iter().any(|(i, ..)| *i == id) {
                continue;
            }
            let (Some(info), Some(file)) = (self.world.entity(id), self.world.map_file_name(id.node)) else { continue };
            let at = glam::Vec3::new(info.transform[12], info.transform[13], info.transform[14]);
            list.push((id, format!("{file} > {}", self.hashes.name(info.archetype)), at.distance(from)));
        }
        list.sort_by(|a, b| a.2.total_cmp(&b.2));
        list
    }

    /// The interior an instance places (a `CMloInstanceDef` of a ymap): its
    /// ymap and ytyp opened.
    /// Where placed and pasted objects go, by name: the interior chosen in
    /// Place in (`true`, named "ymap > interior"), or the target ymap.
    pub fn place_destination(&self) -> Option<(String, bool)> {
        if let Some(i) = self.place_interior {
            return self.placed_interiors().into_iter().find(|(id, _)| *id == i).map(|(_, n)| (n, true));
        }
        let t = self.target?;
        self.map(t).map(|m| (m.file_name.clone(), false))
    }

    /// The interior placed in the edited ymaps whose rooms (but limbo, the
    /// outside) hold a point of the world: the one what's placed there
    /// belongs to. Opens the interiors' ytyps.
    pub fn interior_at(&mut self, at: glam::Vec3) -> Option<EntityId> {
        for (id, _) in self.placed_interiors() {
            let Ok(r) = self.interior_target(id) else { continue };
            let local = Self::to_interior(&r, Placement { position: at, ..Default::default() }).position;
            let mlo = interior::archetypes(&self.types[&r.ytyp].root).get(r.archetype).and_then(Option::as_ref);
            if mlo.is_some_and(|mlo| interior::room_at(mlo, local.into()).is_some()) {
                return Some(id);
            }
        }
        None
    }

    /// The name of the room of an interior (`instance` places it) that holds
    /// a point of the world: the one something placed there goes in. None
    /// outside its rooms. Opens the interior's ytyp.
    pub fn room_name_at(&mut self, instance: EntityId, at: glam::Vec3) -> Option<String> {
        let r = self.interior_target(instance).ok()?;
        let local = Self::to_interior(&r, Placement { position: at, ..Default::default() }).position;
        let mlo = interior::archetypes(&self.types[&r.ytyp].root).get(r.archetype).and_then(Option::as_ref)?;
        let room = interior::room_at(mlo, local.into())?;
        interior::room_names(mlo).into_iter().nth(room)
    }

    /// Whether an archetype is the project's: from a ytyp of the project, not
    /// the game's.
    fn is_own_archetype(&self, archetype: u32) -> bool {
        let Some(a) = self.data.archetypes.get(&archetype) else { return false };
        self.base_data.archetypes.get(&archetype).is_none_or(|b| b.ytyp != a.ytyp)
    }

    /// For an interior of the project's own, the one `id` is in or places: how
    /// many of its entities have neither of the flags the game's interior
    /// entities have ([`interior::USUAL_ENTITY_FLAGS`]), and how many it has.
    /// `None` for the game's interiors, and for what isn't in one.
    pub fn interior_flags(&self, id: EntityId) -> Option<(usize, usize)> {
        if id.batch_instance().is_some() {
            return None;
        }
        let def = lod::entities(&self.map(id.node)?.root).get(id.entity as usize)?.as_ref()?;
        if !placement::is_mlo_instance(def) || !self.is_own_archetype(def.hash("archetypeName")) {
            return None;
        }
        let l = interior::lighting(self.interior_archetype(id)?);
        Some((l.unflagged, l.entities))
    }

    /// Gives the entities of the interior `id` is in or places that have
    /// neither of the usual flags both (see [`Editor::interior_flags`]): one
    /// step. Returns how many changed.
    pub fn add_interior_flags(&mut self, id: EntityId) -> Result<usize, String> {
        if id.batch_instance().is_some() {
            return Err("that isn't in an interior".into());
        }
        let r = self.interior_target(EntityId { interior_entity: u32::MAX, ..id })?;
        let mut root = (*self.types[&r.ytyp].root).clone();
        let mlo = interior::archetypes_mut(&mut root)
            .and_then(|l| l.get_mut(r.archetype))
            .and_then(Option::as_mut)
            .ok_or("interior not found")?;
        let n = interior::add_usual_flags(mlo);
        if n > 0 {
            let selection = self.selection.clone();
            self.commit("Interior flags", vec![(DocKey::Types(r.ytyp), root)], selection);
        }
        Ok(n)
    }

    fn interior_target(&mut self, instance: EntityId) -> Result<InteriorRef, String> {
        if instance.interior_entity != u32::MAX || instance.batch_instance().is_some() {
            return Err("that isn't an interior".into());
        }
        self.open(instance.node)?;
        let def = lod::entities(&self.map(instance.node).ok_or("the interior's ymap isn't open")?.root)
            .get(instance.entity as usize)
            .and_then(Option::as_ref)
            .filter(|d| placement::is_mlo_instance(d))
            .ok_or("the interior isn't there any more")?;
        let a = self.data.archetypes.get(&def.hash("archetypeName")).ok_or("unknown interior")?;
        let (ytyp, archetype) = (a.ytyp, a.index as usize);
        let placed = Placement::of_entity(def);
        self.open_types(ytyp)?;
        let slot = interior::Slot { set: None, index: 0 };
        Ok(InteriorRef { ytyp, archetype, slot, instance: placed })
    }

    /// Adds entities placed in the world to an interior's archetype (in its
    /// ytyp's root): in the interior's space, each attached to the room it's
    /// in. Returns their indices as the world counts them.
    fn add_to_mlo(r: &InteriorRef, ytyp: &mut DataBag, defs: Vec<DataBag>) -> Result<Vec<u32>, String> {
        if defs.iter().any(placement::is_mlo_instance) {
            return Err("an interior can't go inside an interior".into());
        }
        let mlo = interior::archetypes_mut(ytyp)
            .and_then(|l| l.get_mut(r.archetype))
            .and_then(Option::as_mut)
            .ok_or("interior not found")?;
        let mut slots = Vec::with_capacity(defs.len());
        for mut def in defs {
            let local = Self::to_interior(r, Placement::of_entity(&def));
            local.write_entity(&mut def);
            slots.push(interior::add(mlo, def, local.position.into()));
        }
        Ok(slots.into_iter().map(|s| interior::world_index(mlo, s)).collect())
    }

    /// [`Editor::add_to_mlo`] for the interior `instance` places: the ytyp
    /// changed, and the entities' ids.
    fn add_to_interior(
        &mut self,
        instance: EntityId,
        defs: Vec<DataBag>,
    ) -> Result<(DocKey, DataBag, Vec<EntityId>), String> {
        let r = self.interior_target(instance)?;
        let mut root = (*self.types[&r.ytyp].root).clone();
        let ids = Self::add_to_mlo(&r, &mut root, defs)?;
        let ids = ids.into_iter().map(|i| EntityId { interior_entity: i, ..instance }).collect();
        Ok((DocKey::Types(r.ytyp), root, ids))
    }

    /// A new entity of an archetype in an interior (`instance` places it): in
    /// its archetype's `entities`, in the interior's space, attached to the
    /// room it's in. Every instance of the interior gets it.
    fn place_in_interior(&mut self, instance: EntityId, archetype: u32, placed: Placement) -> Result<EntityId, String> {
        let arch = self.data.archetypes.get(&archetype).ok_or("unknown archetype")?;
        if arch.class == rf_game::Archetype::MLO_CLASS {
            return Err("an interior can't go inside an interior".into());
        }
        let lod_dist = arch.lod_dist;
        let mut entity = Meta::create("CEntityDef").ok_or("no CEntityDef in the schema")?;
        entity.set_hash("archetypeName", archetype);
        entity.set_i32("parentIndex", -1);
        entity.set_f32("lodDist", lod_dist);
        entity.set_enum_value("lodLevel", lod_level::ORPHAN_HD);
        entity.set_u8("blendAgeLayer", 255);
        entity.set_u8("blendAgeDirt", 255);
        placed.write_entity(&mut entity);
        let (key, root, ids) = self.add_to_interior(instance, vec![entity])?;
        self.commit("Place", vec![(key, root)], ids.clone());
        Ok(ids[0])
    }

    /// Moves entities into an interior (`instance`, an interior placed in a
    /// ymap): out of their ymaps (or interiors) and into the interior's
    /// archetype, where they are in the world, each in the room it's in.
    /// Every placed copy of the interior gets them. Batches' instances (trees,
    /// bushes) become entities of their archetypes. Refuses interiors and
    /// entities with LOD children; leaves out what is in that interior
    /// already. One step, selecting them; returns how many moved.
    pub fn move_into_interior(&mut self, ids: &[EntityId], instance: EntityId) -> Result<usize, String> {
        let r = self.interior_target(instance)?;
        let mut moving = Vec::new();
        for &id in ids {
            if !self.is_editable(id) {
                return Err("something selected can't be edited".into());
            }
            if self.interior_ref(id).is_some_and(|s| s.ytyp == r.ytyp && s.archetype == r.archetype) {
                continue;
            }
            let placed = self.placement(id).ok_or("something selected isn't there any more")?;
            let mut def = match id.batch_instance() {
                Some(_) => self.instance_as_entity(id).ok_or("a batch's instance couldn't be read")?,
                None => {
                    let def = self.entity_def(id).ok_or("something selected isn't there any more")?;
                    // (a move, not a copy: it keeps its id)
                    let mut moved = Self::detached(def);
                    moved.set_u64("id", def.u64("id"));
                    moved
                }
            };
            // (no LOD links in an interior)
            def.set_enum_value("lodLevel", lod_level::ORPHAN_HD);
            placed.write_entity(&mut def);
            moving.push((id, def));
        }
        if moving.is_empty() {
            return Ok(0);
        }
        let moved: Vec<EntityId> = moving.iter().map(|(id, _)| *id).collect();
        let defs: Vec<DataBag> = moving.into_iter().map(|(_, def)| def).collect();
        if defs.iter().any(placement::is_mlo_instance) {
            return Err("an interior can't go inside an interior".into());
        }
        let mut roots = HashMap::new();
        let remaps = self.remove_entities(&moved, &mut roots)?;
        let key = DocKey::Types(r.ytyp);
        let root = roots.entry(key).or_insert_with(|| (*self.types[&r.ytyp].root).clone());
        let indices = Self::add_to_mlo(&r, root, defs)?;
        // The interior's own index in its ymap, if that lost entities before it.
        let entity = match remaps.get(&instance.node) {
            Some(remap) => remap.get(instance.entity as usize).copied().flatten().ok_or("the interior moved")?,
            None => instance.entity,
        };
        let selection: Vec<EntityId> =
            indices.into_iter().map(|i| EntityId { node: instance.node, entity, interior_entity: i }).collect();
        let n = selection.len();
        if self.place_interior == Some(instance) {
            self.place_interior = Some(EntityId { entity, ..instance });
        }
        self.commit("Move into interior", roots.into_iter().collect(), selection);
        Ok(n)
    }

    /// A new entity of an archetype in the target ymap, with the C#'s
    /// defaults: standalone, its archetype's `lodDist`.
    pub fn place(&mut self, archetype: u32, placement: Placement) -> Result<EntityId, String> {
        if let Some(instance) = self.place_interior {
            return self.place_in_interior(instance, archetype, placement);
        }
        let target = self.target_map()?;
        let arch = self.data.archetypes.get(&archetype).ok_or("unknown archetype")?;
        let is_mlo = arch.class == rf_game::Archetype::MLO_CLASS;
        // A prop batch (the game's trees and bushes): the game only makes it
        // as an instance of a batch, never from a `CEntityDef`.
        if !is_mlo && self.is_prop_batch(archetype) {
            let mut root = (*self.maps[&target].root).clone();
            let bounds = self.batch_bounds();
            let (grass, b, i) = batches::add(&mut root, archetype, arch.lod_dist, &placement, &bounds)
                .ok_or("the object's batch couldn't be made")?;
            drop(bounds);
            let id = EntityId::instance(target, grass, b, i);
            self.commit("Place", vec![(DocKey::Map(target), root)], vec![id]);
            return Ok(id);
        }
        let class = if is_mlo { "CMloInstanceDef" } else { "CEntityDef" };
        let mut def = Meta::create(class).ok_or("no entity class in the schema")?;
        def.set_hash("archetypeName", archetype);
        def.set_i32("parentIndex", -1);
        def.set_f32("lodDist", arch.lod_dist);
        def.set_enum_value("lodLevel", lod_level::ORPHAN_HD);
        def.set_u8("blendAgeLayer", 255);
        def.set_u8("blendAgeDirt", 255);
        placement.write_entity(&mut def);
        let mut root = (*self.maps[&target].root).clone();
        if is_mlo {
            let mlo = self.data.archetype_bag(&self.fs, &self.hashes, archetype);
            placement::mlo_instance_defaults(&mut def, mlo.as_ref());
            // Its collisions, as every interior ymap of the game lists them:
            // the ybn named as the archetype.
            if self.data.stream_entry("ybn", archetype).is_some() {
                let mut dicts = root.hashes("physicsDictionaries").unwrap_or_default().to_vec();
                if !dicts.contains(&archetype) {
                    dicts.push(archetype);
                    root.set_object("physicsDictionaries", Some(Value::Hashes(dicts)));
                }
            }
        }
        let list = lod::entities_mut(&mut root);
        let id = EntityId { node: target, entity: list.len() as u32, interior_entity: u32::MAX };
        list.push(Some(def));
        self.commit("Place", vec![(DocKey::Map(target), root)], vec![id]);
        Ok(id)
    }

    // -----------------------------------------------------------------------
    // Undo

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The steps that can be undone, latest first.
    pub fn undo_labels(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().rev().map(|s| s.label.as_str())
    }

    pub fn redo_labels(&self) -> impl Iterator<Item = &str> {
        self.redo.iter().rev().map(|s| s.label.as_str())
    }

    /// Makes the last two steps one, called `label`: a copy dragged, its
    /// duplicate and its move.
    pub fn merge_last_steps(&mut self, label: &str) {
        if self.undo.len() < 2 {
            return;
        }
        let last = self.undo.pop().unwrap();
        let first = self.undo.last_mut().unwrap();
        for (key, before, after) in last.docs {
            match first.docs.iter_mut().find(|d| d.0 == key) {
                Some(d) => d.2 = after,
                None => first.docs.push((key, before, after)),
            }
        }
        first.selection[1] = last.selection[1].clone();
        first.label = label.to_owned();
    }

    pub fn undo(&mut self) -> Option<String> {
        self.end_stroke("Brush stroke");
        let step = self.undo.pop()?;
        for (key, before, _) in &step.docs {
            self.apply(*key, before.clone());
        }
        self.selection = step.selection[0].clone();
        let label = step.label.clone();
        self.redo.push(step);
        Some(label)
    }

    pub fn redo(&mut self) -> Option<String> {
        self.end_stroke("Brush stroke");
        let step = self.redo.pop()?;
        for (key, _, after) in &step.docs {
            self.apply(*key, after.clone());
        }
        self.selection = step.selection[1].clone();
        let label = step.label.clone();
        self.undo.push(step);
        Some(label)
    }
}
