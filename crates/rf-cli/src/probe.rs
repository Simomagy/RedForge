//! `rf probe-bake`: reflection probes for an interior (one a room), drawn
//! from the models next to its files, with the textures of the texture
//! dictionaries there.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use glam::Vec3;
use rf_editor::amv;
use rf_editor::placement::Placement;
use rf_editor::probe::{self, SIZES, Scene};
use rf_editor::progress::Progress;
use rf_formats::formats::databag::DataBag;
use rf_formats::formats::meta::Meta;
use rf_formats::hash::HashIndex;

pub struct Options {
    pub ytyp: PathBuf,
    pub ymap: PathBuf,
    pub models: Vec<PathBuf>,
    pub out: Option<PathBuf>,
    /// Where it is drawn from, in the interior's space (default: the middle of its first room).
    pub from: Option<Vec3>,
    pub guid: Option<u64>,
}

fn root(path: &Path) -> Result<DataBag> {
    let data = std::fs::read(path).with_context(|| path.display().to_string())?;
    Meta::read(&data)?.root.with_context(|| format!("{}: nothing in it", path.display()))
}

pub fn run(o: &Options, hashes: &HashIndex) -> Result<()> {
    let (ytyps, maps) = ([root(&o.ytyp)?], [root(&o.ymap)?]);
    let Some(interior) = amv::placed(&ytyps, &maps).into_iter().next() else {
        bail!("{} places no interior of {}", o.ymap.display(), o.ytyp.display());
    };
    let folders = [o.ytyp.parent(), o.ymap.parent()].map(|f| f.map(Path::to_owned).unwrap_or_default());
    let beside = folders
        .iter()
        .filter_map(|f| std::fs::read_dir(if f.as_os_str().is_empty() { Path::new(".") } else { f }).ok());
    let paths: Vec<PathBuf> = beside.flatten().flatten().map(|e| e.path()).chain(o.models.iter().cloned()).collect();
    let files = amv::model_files(paths.iter().cloned());
    let is_ytd = |p: &&PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ytd"));
    let dictionaries: Vec<PathBuf> = paths.iter().filter(is_ytd).cloned().collect();
    let scene = Scene::of_interior(&interior, &files, &dictionaries, hashes).map_err(anyhow::Error::msg)?;
    if scene.is_empty() {
        bail!("no model of the interior was found next to its files (its ydr files, named as its archetypes are)");
    }
    let dir = o.out.clone().unwrap_or_else(|| folders[0].clone());
    std::fs::create_dir_all(&dir)?;
    if o.from.is_none() && o.guid.is_none() {
        // As an export does it: a probe a room, and with its ytyp given them.
        let mut room = |room: &str| eprintln!("drawing {room}");
        let baked =
            probe::bake_interior(&interior, &files, &dictionaries, hashes, None, &Progress::default(), &mut room)
                .map_err(anyhow::Error::msg)?
                .context("the interior has no room with a size")?;
        for (name, data) in &baked.dictionaries {
            std::fs::write(dir.join(name), data)?;
            println!("{}", dir.join(name).display());
        }
        let names = rf_editor::interior::room_names(interior.mlo);
        for (room, data) in &baked.probes {
            let middle = (Vec3::from(data.vec3("minExtents")) + Vec3::from(data.vec3("maxExtents"))) * 0.5;
            let from = middle + Vec3::from(data.vec3("centerOffset"));
            let name = names.get(*room).map_or("", String::as_str);
            println!("{name}: probe {:#018X} drawn from {:.2} {:.2} {:.2}", data.u64("guid"), from.x, from.y, from.z);
        }
        if probe::has_probe(interior.mlo) {
            println!("{} has a probe already: it is left as it is", o.ytyp.display());
            return Ok(());
        }
        let name = interior.name();
        let mut ytyp = ytyps[0].clone();
        let mlos = rf_editor::interior::archetypes_mut(&mut ytyp).into_iter().flatten().flatten();
        for mlo in mlos.filter(|m| m.hash("name") == name) {
            probe::add_to_rooms(mlo, baked.probes.clone());
        }
        // Never over the ytyp it was read from.
        let file = o.ytyp.file_name().unwrap_or_default();
        let to = if dir.join(file) == o.ytyp { o.ytyp.with_extension("probe.ytyp") } else { dir.join(file) };
        std::fs::write(&to, Meta::new(Some(ytyp)).save()?)?;
        println!("{} -> {} (with a probe in each room)", o.ytyp.display(), to.display());
        return Ok(());
    }

    let whole =
        interior.mlo.bags("rooms").and_then(|r| r.iter().flatten().next()).context("the interior has no room")?;
    let (min, max) = (Vec3::from(whole.vec3("bbMin")), Vec3::from(whole.vec3("bbMax")));
    let from = o.from.unwrap_or((min + max) * 0.5);
    let placed = Placement::of_entity(interior.instance);
    let origin = placed.position + placed.orientation * from;
    let guid = o.guid.unwrap_or_else(|| amv::uuid_for(interior.name(), 0));
    let name = probe::texture_name(guid, interior.name());
    let mut drawn = probe::draw(&scene, origin, SIZES[0].0, &Progress::default());
    for (size, suffix) in SIZES {
        while drawn.size > size {
            drawn = drawn.halved();
        }
        std::fs::write(dir.join(format!("{name}{suffix}.ytd")), probe::dictionary(drawn.textures(name)))?;
    }
    println!(
        "probe {guid:#018X} drawn from {:.3} {:.3} {:.3} -> {}/{name}.ytd, _lo, _hi, _ul",
        origin.x,
        origin.y,
        origin.z,
        dir.display()
    );
    Ok(())
}
