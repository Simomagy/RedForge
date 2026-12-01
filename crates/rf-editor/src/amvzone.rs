//! Editing the game's ambient mask volume zones (`amv_zone_<n>.ymt`, PSO):
//! their items, the volumes that darken the ambient light inside buildings.
//!
//! A zone is opened when one of its items is selected, and becomes the
//! project's when it's changed, as ymaps do. It's saved as
//! `amv_zone_<n>.ymt` with its textures next to it in `amv_zone_<n>.ytd`
//! (two 3D textures an item, `<uuid>_0` and `<uuid>_1`): exported, the two
//! replace the game's zone of that number (tested in RedM, which numbers the
//! zones as update_4 does, 0 to 182).
//!
//! - **Switching off** (`enabled`) and **deleting** both take the volume's
//!   darkening away (tested in RedM).
//! - The **falloffs, blending and flags** change how it's applied.
//! - **Moving, turning or resizing** an item is allowed, but its textures
//!   were baked for the building it was on: [`Editor::amv_moved`] says so.
//!   Only its heading is kept: the game reads the first number of
//!   `rotation` alone (degrees, clockwise).
//! - **Duplicating** gives the copy a new uuid, and its textures are copied
//!   under that name when the zone is saved.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{EulerRot, Quat, Vec3};
use rf_formats::formats::databag::DataBag;
use rf_formats::formats::pso::{PsoFile, pso_schema};
use rf_formats::formats::ytd::TextureDictionary;
use rf_formats::hash::{HashIndex, joaat};
use rf_formats::rsc8::read_resource;

use crate::placement::Placement;
use crate::{DocKey, Editor, Project, Root, amv, autosave};

/// An item of a zone: the zone's number and the item's place in its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AmvRef {
    pub zone: u32,
    pub index: u32,
}

/// A zone open in the editor.
pub struct ZoneDoc {
    pub number: u32,
    /// Its data now: the PSO's root, bound to the built-in schema.
    pub root: Arc<DataBag>,
    /// The game's, `None` for a zone the game hasn't.
    original: Option<Arc<DataBag>>,
    /// As opened: the game's, or the project's file.
    opened: Arc<DataBag>,
    /// As last saved.
    saved: Option<Arc<DataBag>>,
    /// Where it was last saved or loaded from.
    pub path: Option<PathBuf>,
    pub in_project: bool,
    /// Its texture dictionary as opened or last saved (a loose file).
    ytd: Arc<Vec<u8>>,
    /// The textures to copy when it's saved: a duplicate's uuid, and the uuid
    /// it was copied from.
    copies: HashMap<u64, u64>,
}

impl ZoneDoc {
    /// `amv_zone_<n>`.
    pub fn file_name(&self) -> String {
        amv::zone_name(self.number)
    }

    pub fn is_dirty(&self) -> bool {
        !Arc::ptr_eq(self.saved.as_ref().unwrap_or(&self.opened), &self.root)
    }

    /// Whether it differs from the game's.
    pub fn is_edited(&self) -> bool {
        self.original.as_ref().is_none_or(|o| !Arc::ptr_eq(o, &self.root))
    }

    /// How many items its list has (deleted ones leave no gap).
    pub fn len(&self) -> usize {
        items(&self.root).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A zone file's number: `amv_zone_13.ymt` is 13.
pub fn zone_number(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    name.strip_prefix("amv_zone_")?.strip_suffix(".ymt")?.parse().ok()
}

/// Reads a zone file, bound to the built-in PSO schema (writing needs it).
pub fn read_zone(bytes: &[u8], hashes: &HashIndex) -> Result<DataBag, String> {
    let file = PsoFile::read(bytes, hashes).map_err(|e| e.to_string())?;
    let (root, schema) = file.root().map_err(|e| e.to_string())?.ok_or("no zone data")?;
    let xml = root.to_xml(hashes, Some(&schema));
    DataBag::from_xml(&xml, Some(&pso_schema().schema), hashes).map_err(|e| e.to_string())?.ok_or("no zone data".into())
}

/// A zone as it's saved.
pub fn zone_bytes(root: &DataBag) -> Result<Vec<u8>, String> {
    Ok(PsoFile::from_root(root).map_err(|e| e.to_string())?.write())
}

/// A zone's items (`amvList`).
pub fn items(root: &DataBag) -> &[Option<DataBag>] {
    root.bags("amvList").unwrap_or_default()
}

fn items_mut(root: &mut DataBag) -> &mut Vec<Option<DataBag>> {
    if root.bags("amvList").is_none() {
        root.set_object("amvList", Some(rf_formats::formats::databag::Value::Bags(Vec::new())));
    }
    root.bags_mut("amvList").expect("amvList")
}

/// An item's box as a placement: at its centre, turned, scaled by its half
/// size (`scale`).
pub fn placement(item: &DataBag) -> Placement {
    Placement {
        position: item.vec3("position").into(),
        orientation: orientation(item.vec3("rotation")),
        scale: item.vec3("scale").into(),
    }
}

/// The orientation of an item's `rotation`, as the C# reads it (euler
/// degrees, the turn about Z in X).
pub fn orientation(rotation: [f32; 3]) -> Quat {
    let [x, y, z] = rotation.map(f32::to_radians);
    Quat::from_euler(EulerRot::ZYX, -x, z, y)
}

/// Puts an item's box where a placement has it: its heading alone, which is
/// all the game reads of `rotation`.
fn set_placement(item: &mut DataBag, p: &Placement) {
    let (yaw, _, _) = p.orientation.to_euler(EulerRot::ZYX);
    item.set_vec3("position", p.position.into());
    item.set_vec3("rotation", [-yaw.to_degrees(), 0.0, 0.0]);
    item.set_vec3("scale", p.scale.abs().max(Vec3::splat(0.01)).into());
}

/// The names of an item's two textures.
pub fn texture_names(uuid: u64) -> [String; 2] {
    [format!("{uuid}_0"), format!("{uuid}_1")]
}

/// A zone's texture dictionary with the copies made: each duplicate's two
/// textures, copied from its source's, under its own uuid (unless it has
/// them already). The file as it is when nothing is copied.
fn textures_with_copies(ytd: &[u8], copies: &HashMap<u64, u64>, uuids: &[u64]) -> Result<Vec<u8>, String> {
    let wanted: Vec<(u64, u64)> = uuids.iter().filter_map(|u| Some((*u, *copies.get(u)?))).collect();
    if wanted.is_empty() {
        return Ok(ytd.to_vec());
    }
    let dict = read_resource(ytd, |r, _| TextureDictionary::read(r, &HashIndex::new())).map_err(|e| e.to_string())?;
    let mut textures: Vec<_> = dict.textures.unwrap_or_default().into_iter().flatten().collect();
    let has =
        |textures: &[rf_formats::formats::ytd::Texture], name: &str| textures.iter().any(|t| t.name() == Some(name));
    for (uuid, from) in wanted {
        for (to, source) in texture_names(uuid).iter().zip(texture_names(from)) {
            if has(&textures, to) {
                continue;
            }
            let Some(mut copy) = textures.iter().find(|t| t.name() == Some(source.as_str())).cloned() else {
                return Err(format!("the textures of the volume {uuid} was copied from ({source}) aren't there"));
            };
            copy.base.name = Some(to.clone());
            textures.push(copy);
        }
    }
    Ok(amv::zone_textures(textures))
}

/// A uuid no item of `root` has, from `seed`.
fn new_uuid(root: &DataBag, seed: u64) -> u64 {
    let taken: Vec<u64> = items(root).iter().flatten().map(|i| i.u64("uuid")).collect();
    // splitmix64: well spread, never 0 for these seeds.
    let mut x = seed;
    loop {
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        if z != 0 && !taken.contains(&z) {
            return z;
        }
    }
}

/// Whether two items hold the same values (bags don't compare).
fn same(a: &DataBag, b: &DataBag) -> bool {
    let hashes = HashIndex::new();
    a.to_xml(&hashes, None) == b.to_xml(&hashes, None)
}

/// The items by zone, each list sorted.
fn by_zone(refs: &[AmvRef]) -> Vec<(u32, Vec<u32>)> {
    let mut map: HashMap<u32, Vec<u32>> = HashMap::new();
    for r in refs {
        map.entry(r.zone).or_default().push(r.index);
    }
    let mut out: Vec<(u32, Vec<u32>)> = map.into_iter().collect();
    for (_, list) in &mut out {
        list.sort_unstable();
        list.dedup();
    }
    out.sort_by_key(|(n, _)| *n);
    out
}

impl Editor {
    /// A zone open in the editor.
    pub fn amv_zone(&self, number: u32) -> Option<&ZoneDoc> {
        self.amv_zones.get(&number)
    }

    /// The zones open, edited or not.
    pub fn amv_zones(&self) -> impl Iterator<Item = &ZoneDoc> {
        self.amv_zones.values()
    }

    /// The game's zone of a number, as it has it.
    fn game_zone(&self, number: u32) -> Option<Arc<DataBag>> {
        let file = self.base_data.stream_entry("ymt", joaat(&amv::zone_name(number)))?;
        let bytes = self.fs.extract(file).ok()?;
        read_zone(&bytes, &self.hashes).ok().map(Arc::new)
    }

    /// A zone's textures in the game data (the project's, or the game's).
    fn zone_ytd(&self, number: u32) -> Vec<u8> {
        let name = joaat(&amv::zone_name(number));
        let loaded = self.data.stream_entry("ytd", name).and_then(|f| self.fs.extract_loose(f).ok());
        loaded.unwrap_or_else(|| amv::zone_textures(Vec::new()))
    }

    /// Opens a zone by number: the project's, or the game's.
    pub fn open_amv_zone(&mut self, number: u32) -> Result<&ZoneDoc, String> {
        if !self.amv_zones.contains_key(&number) {
            let name = amv::zone_name(number);
            let file = self.data.stream_entry("ymt", joaat(&name)).ok_or_else(|| format!("no {name}"))?;
            let original = self.game_zone(number);
            let opened = match &original {
                Some(z) if self.base_data.stream_entry("ymt", joaat(&name)) == Some(file) => z.clone(),
                _ => {
                    let bytes = self.fs.extract(file).map_err(|e| format!("{name}: {e}"))?;
                    Arc::new(read_zone(&bytes, &self.hashes).map_err(|e| format!("{name}: {e}"))?)
                }
            };
            let doc = ZoneDoc {
                number,
                root: opened.clone(),
                original,
                opened,
                saved: None,
                path: None,
                in_project: false,
                ytd: Arc::new(self.zone_ytd(number)),
                copies: HashMap::new(),
            };
            self.amv_zones.insert(number, doc);
        }
        Ok(&self.amv_zones[&number])
    }

    /// A zone from disk in place of the game's of its number, with the
    /// textures next to it (or the game's).
    pub(crate) fn load_amv_zone_file(&mut self, path: &Path) -> Result<(), String> {
        let shown = path.display().to_string();
        let number = zone_number(path).ok_or_else(|| format!("{shown}: not an amv_zone_<n>.ymt"))?;
        let bytes = std::fs::read(path).map_err(|e| format!("{shown}: {e}"))?;
        let root = Arc::new(read_zone(&bytes, &self.hashes).map_err(|e| format!("{shown}: {e}"))?);
        let ytd = match std::fs::read(path.with_extension("ytd")) {
            Ok(b) => b,
            Err(_) => self.zone_ytd(number),
        };
        let doc = ZoneDoc {
            number,
            root: root.clone(),
            original: self.game_zone(number),
            opened: root.clone(),
            saved: Some(root),
            path: Some(path.to_owned()),
            in_project: true,
            ytd: Arc::new(ytd),
            copies: HashMap::new(),
        };
        self.amv_zones.insert(number, doc);
        Ok(())
    }

    /// A zone as it's saved: its `.ymt` and its `.ytd`.
    pub(crate) fn amv_zone_bytes(&self, number: u32) -> Result<(Vec<u8>, Vec<u8>), String> {
        let doc = self.amv_zones.get(&number).ok_or("no such zone")?;
        let uuids: Vec<u64> = items(&doc.root).iter().flatten().map(|i| i.u64("uuid")).collect();
        let ytd =
            textures_with_copies(&doc.ytd, &doc.copies, &uuids).map_err(|e| format!("{}: {e}", doc.file_name()))?;
        Ok((zone_bytes(&doc.root)?, ytd))
    }

    /// Writes an edited zone, and its textures next to it (in the project
    /// too, so that they're exported with it).
    pub fn save_amv_zone(&mut self, number: u32, path: &Path) -> Result<(), String> {
        let (ymt, ytd) = self.amv_zone_bytes(number)?;
        let ytd_path = path.with_extension("ytd");
        autosave::write_safely(path, &ymt)?;
        autosave::write_safely(&ytd_path, &ytd)?;
        let project = self.project.get_or_insert_with(Project::new);
        project.add_file(path);
        project.add_file(&ytd_path);
        if !self.assets.contains(&ytd_path) {
            self.assets.push(ytd_path);
            self.refresh_data();
        }
        let doc = self.amv_zones.get_mut(&number).unwrap();
        doc.saved = Some(doc.root.clone());
        doc.path = Some(path.to_owned());
        doc.ytd = Arc::new(ytd);
        Ok(())
    }

    /// Puts an autosaved zone back as the document's unsaved data, with its
    /// textures.
    pub(crate) fn restore_amv_zone(&mut self, number: u32, ymt: &[u8], ytd: Option<Vec<u8>>) -> Result<Root, String> {
        self.open_amv_zone(number)?;
        let root = read_zone(ymt, &self.hashes).map_err(|e| format!("{}: {e}", amv::zone_name(number)))?;
        if let Some(ytd) = ytd {
            self.amv_zones.get_mut(&number).unwrap().ytd = Arc::new(ytd);
        }
        Ok(Root::Bag(Arc::new(root)))
    }

    pub(crate) fn apply_amv_zone(&mut self, number: u32, root: Arc<DataBag>) {
        if let Some(doc) = self.amv_zones.get_mut(&number) {
            doc.root = root;
        }
    }

    /// Changes the zones of `refs`, each with its items' indices: one step
    /// (none when nothing changed).
    fn edit_amv_zones(
        &mut self,
        label: &str,
        refs: &[AmvRef],
        mut f: impl FnMut(u32, &mut DataBag, &[u32]) -> bool,
    ) -> Result<bool, String> {
        let mut roots = Vec::new();
        for (zone, list) in by_zone(refs) {
            self.open_amv_zone(zone)?;
            let mut root = (*self.amv_zones[&zone].root).clone();
            if f(zone, &mut root, &list) {
                roots.push((DocKey::AmvZone(zone), Root::Bag(Arc::new(root))));
            }
        }
        let changed = !roots.is_empty();
        if changed {
            self.commit_roots(label, roots);
        }
        Ok(changed)
    }

    /// An item as it is now (its zone open), or as the game has it.
    pub fn amv_item(&self, r: AmvRef) -> Option<&DataBag> {
        items(&self.amv_zones.get(&r.zone)?.root).get(r.index as usize)?.as_ref()
    }

    /// The game's item an item is (by its uuid), if the game has it.
    pub fn amv_original(&self, r: AmvRef) -> Option<&DataBag> {
        let uuid = self.amv_item(r)?.u64("uuid");
        let original = self.amv_zones.get(&r.zone)?.original.as_ref()?;
        items(original).iter().flatten().find(|i| i.u64("uuid") == uuid)
    }

    /// Whether an item's box isn't where the game has it (or the game hasn't
    /// it): its textures were baked for the building there.
    pub fn amv_moved(&self, r: AmvRef) -> bool {
        let Some(item) = self.amv_item(r) else { return false };
        match self.amv_original(r) {
            Some(o) => ["position", "rotation", "scale"].iter().any(|f| o.vec3(*f) != item.vec3(*f)),
            None => true,
        }
    }

    /// An item's box as a placement.
    pub fn amv_placement(&self, r: AmvRef) -> Option<Placement> {
        self.amv_item(r).map(placement)
    }

    /// Changes items with `f`: one step, labelled; whether anything changed.
    pub fn edit_amv_items(
        &mut self,
        label: &str,
        refs: &[AmvRef],
        mut f: impl FnMut(&mut DataBag),
    ) -> Result<bool, String> {
        self.edit_amv_zones(label, refs, |_, root, list| {
            let mut changed = false;
            let items = items_mut(root);
            for &i in list {
                if let Some(Some(item)) = items.get_mut(i as usize) {
                    let before = item.clone();
                    f(item);
                    changed |= !same(item, &before);
                }
            }
            changed
        })
    }

    /// Switches items on or off: one step.
    pub fn set_amv_enabled(&mut self, refs: &[AmvRef], on: bool) -> Result<bool, String> {
        let label = match (on, refs.len()) {
            (true, 1) => "Switch volume on",
            (true, _) => "Switch volumes on",
            (false, 1) => "Switch volume off",
            (false, _) => "Switch volumes off",
        };
        self.edit_amv_items(label, refs, |item| item.set_bool("enabled", on))
    }

    /// Puts items' boxes where placements have them: one step.
    pub fn set_amv_placements(&mut self, label: &str, moves: &[(AmvRef, Placement)]) -> Result<bool, String> {
        let refs: Vec<AmvRef> = moves.iter().map(|(r, _)| *r).collect();
        let to: HashMap<AmvRef, Placement> = moves.iter().copied().collect();
        self.edit_amv_zones(label, &refs, |zone, root, list| {
            let mut changed = false;
            let items = items_mut(root);
            for &i in list {
                if let (Some(Some(item)), Some(p)) = (items.get_mut(i as usize), to.get(&AmvRef { zone, index: i })) {
                    let before = item.clone();
                    set_placement(item, p);
                    changed |= !same(item, &before);
                }
            }
            changed
        })
    }

    /// Deletes items: one step. The ones after them in their zone move up.
    pub fn delete_amv_items(&mut self, refs: &[AmvRef]) -> Result<usize, String> {
        let mut n = 0;
        let label = if refs.len() == 1 { "Delete volume" } else { "Delete volumes" };
        self.edit_amv_zones(label, refs, |_, root, list| {
            let items = items_mut(root);
            for &i in list.iter().rev() {
                if (i as usize) < items.len() {
                    items.remove(i as usize);
                    n += 1;
                }
            }
            !list.is_empty()
        })?;
        Ok(n)
    }

    /// Copies items in their zones, each with a new uuid (its textures are
    /// copied when the zone is saved): one step. Gives the copies.
    pub fn duplicate_amv_items(&mut self, refs: &[AmvRef]) -> Result<Vec<AmvRef>, String> {
        let mut copies = Vec::new();
        let mut uuids: Vec<(u32, u64, u64)> = Vec::new();
        let seed =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        let label = if refs.len() == 1 { "Duplicate volume" } else { "Duplicate volumes" };
        self.edit_amv_zones(label, refs, |zone, root, list| {
            for &i in list {
                let Some(Some(item)) = items(root).get(i as usize).cloned() else { continue };
                let mut copy = item.clone();
                let uuid = new_uuid(root, seed ^ (u64::from(zone) << 32) ^ u64::from(i));
                copy.set_u64("uuid", uuid);
                uuids.push((zone, uuid, item.u64("uuid")));
                let list = items_mut(root);
                list.push(Some(copy));
                copies.push(AmvRef { zone, index: list.len() as u32 - 1 });
            }
            !copies.is_empty()
        })?;
        for (zone, uuid, from) in uuids {
            if let Some(doc) = self.amv_zones.get_mut(&zone) {
                // A copy of a copy takes its source's textures.
                let from = doc.copies.get(&from).copied().unwrap_or(from);
                doc.copies.insert(uuid, from);
            }
        }
        Ok(copies)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rf_formats::formats::ytd::{Texture, TextureBase};

    fn item(uuid: u64) -> DataBag {
        let mut i = pso_schema().schema.create(0x2395_C18C).unwrap();
        i.set_bool("enabled", true);
        i.set_vec3("position", [1.0, 2.0, 3.0]);
        i.set_vec3("rotation", [30.0, 0.0, 0.0]);
        i.set_vec3("scale", [2.0, 1.0, 0.5]);
        i.set_u64("uuid", uuid);
        i
    }

    fn texture(name: &str) -> Texture {
        let base = TextureBase { name: Some(name.into()), width: 2, height: 1, depth: 1, ..Default::default() };
        Texture { base, ..Default::default() }
    }

    #[test]
    fn numbers_and_placements() {
        assert_eq!(zone_number(Path::new("/x/AMV_ZONE_13.ymt")), Some(13));
        assert_eq!(zone_number(Path::new("amv_zone_13.ytd")), None);
        let mut i = item(5);
        let p = placement(&i);
        assert!((p.position - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-6);
        // Turned the other way about Z, by the gizmo: the heading alone is kept.
        let turned = Placement { orientation: Quat::from_rotation_z(-1.0) * Quat::from_rotation_x(0.2), ..p };
        set_placement(&mut i, &turned);
        let r = i.vec3("rotation");
        assert!((r[0] - 1f32.to_degrees()).abs() < 1e-3 && r[1] == 0.0 && r[2] == 0.0, "{r:?}");
        let back = placement(&i);
        let (yaw, _, _) = back.orientation.to_euler(EulerRot::ZYX);
        assert!((yaw + 1.0).abs() < 1e-4);
    }

    #[test]
    fn a_zone_reads_back_and_copies_textures() {
        let file = amv::zone_file(40, vec![item(7), item(8)]).unwrap();
        let hashes = HashIndex::new();
        let root = read_zone(&file, &hashes).unwrap();
        assert_eq!(items(&root).len(), 2);
        assert_eq!(zone_bytes(&root).unwrap(), file);
        let u = new_uuid(&root, 1);
        assert!(u != 7 && u != 8 && u != 0);

        let ytd = amv::zone_textures(vec![texture("7_0"), texture("7_1"), texture("8_0"), texture("8_1")]);
        // Nothing to copy: the file as it is.
        assert_eq!(textures_with_copies(&ytd, &HashMap::new(), &[7, 8]).unwrap(), ytd);
        let copies = HashMap::from([(99, 7), (100, 1234)]);
        let out = textures_with_copies(&ytd, &copies, &[7, 8, 99]).unwrap();
        let dict = read_resource(&out, |r, _| TextureDictionary::read(r, &hashes)).unwrap();
        let mut names: Vec<String> =
            dict.textures.unwrap().into_iter().flatten().filter_map(|t| t.name().map(str::to_owned)).collect();
        names.sort();
        assert_eq!(names, ["7_0", "7_1", "8_0", "8_1", "99_0", "99_1"]);
        // A copy whose source's textures are missing.
        assert!(textures_with_copies(&ytd, &copies, &[100]).is_err());
    }
}
