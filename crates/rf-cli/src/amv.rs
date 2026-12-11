//! `rf amv-bake`: an ambient mask volume for an interior, baked from the
//! models next to its files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use glam::Vec3;
use rf_editor::amv::{self, Mesh, Settings};
use rf_editor::progress::Progress;
use rf_editor::{Editor, interior, zones};
use rf_formats::formats::databag::DataBag;
use rf_formats::formats::meta::Meta;
use rf_formats::hash::HashIndex;
use rf_formats::rpf8::Rpf8FileSystem;
use rf_game::GameData;

pub struct Options {
    pub ytyp: PathBuf,
    pub ymap: PathBuf,
    /// More models than those found next to the ytyp and the ymap.
    pub models: Vec<PathBuf>,
    pub out: Option<PathBuf>,
    pub zone: Option<u32>,
    pub cell: f32,
    pub rays: u32,
    pub centre: Option<Vec3>,
    pub half: Option<Vec3>,
    pub heading: Option<f32>,
    pub cells: Option<[u32; 3]>,
}

/// `x,y,z` as three numbers.
pub fn triple<T: std::str::FromStr>(text: &str) -> Result<[T; 3], String> {
    let parts: Vec<_> = text.split(',').map(|p| p.trim().parse::<T>()).collect();
    match parts.as_slice() {
        [Ok(_), Ok(_), Ok(_)] => {
            let mut it = parts.into_iter().flatten();
            Ok([(); 3].map(|_| it.next().expect("three numbers")))
        }
        _ => Err("three numbers are needed, as x,y,z".into()),
    }
}

fn root(path: &Path) -> Result<DataBag> {
    let data = std::fs::read(path).with_context(|| path.display().to_string())?;
    Meta::read(&data)?.root.with_context(|| format!("{}: nothing in it", path.display()))
}

/// `rf amv-project`.
pub fn run_project(fs: Rpf8FileSystem, strings: HashIndex, project: &Path, zone: u32, out: &Path) -> Result<()> {
    let (fs, strings) = (Arc::new(fs), Arc::new(strings));
    let data = Arc::new(GameData::load(&fs, &strings));
    let mut ed = Editor::new(fs, strings, data);
    let problems = if project.is_dir() {
        ed.add_project_folder(project)
    } else {
        ed.open_project(project).map_err(anyhow::Error::msg).with_context(|| project.display().to_string())?
    };
    for e in problems {
        log::warn!("{e}");
    }
    let files: Vec<PathBuf> = ed.project_entries().into_iter().filter_map(|e| e.path).collect();
    let terrain = ed.terrain();
    let baked =
        amv::bake_project(&files, zone, ed.hashes(), &|lo, hi| terrain.triangles(lo, hi), None, &Progress::default());
    for note in &baked.notes {
        println!("{note}");
    }
    let Some(zone) = baked.zone else { bail!("no volume was baked") };
    std::fs::create_dir_all(out)?;
    let base = out.join(amv::zone_name(zone.number));
    std::fs::write(base.with_extension("ymt"), &zone.ymt)?;
    std::fs::write(base.with_extension("ytd"), &zone.ytd)?;
    println!("{} volumes -> {}.ymt, .ytd", baked.volumes, base.display());
    Ok(())
}

/// `rf amv-zones`.
pub fn run_zones(resources: &Path, list: bool) -> Result<()> {
    if !resources.is_dir() {
        bail!("{}: no such folder", resources.display());
    }
    let found = zones::zones_in(resources);
    for (number, who) in &found.by_number {
        println!("{number}: {}", who.join(", "));
    }
    for (number, who) in &found.by_number {
        for note in who.iter().flat_map(|w| found.notes(w, *number)) {
            println!("{note}");
        }
    }
    if !list {
        let filler = zones::write_filler(resources).map_err(anyhow::Error::msg)?;
        println!("wrote {}: add `ensure {}` to server.cfg", filler.display(), zones::FILLER);
    }
    Ok(())
}

pub fn run(o: &Options, hashes: &HashIndex) -> Result<()> {
    let (ytyps, maps) = ([root(&o.ytyp)?], [root(&o.ymap)?]);
    let Some(interior) = amv::placed(&ytyps, &maps).into_iter().next() else {
        bail!("{} places no interior of {}", o.ymap.display(), o.ytyp.display());
    };
    let (mlo, name) = (interior.mlo, interior.name());

    // Every ydr next to the two files, and those given.
    let folders = [o.ytyp.parent(), o.ymap.parent()].map(|f| f.map(Path::to_owned).unwrap_or_default());
    let beside = folders
        .iter()
        .filter_map(|f| std::fs::read_dir(if f.as_os_str().is_empty() { Path::new(".") } else { f }).ok());
    let files = amv::model_files(beside.flatten().flatten().map(|e| e.path()).chain(o.models.iter().cloned()));
    let (triangles, used) = interior.occluders(&files, hashes).map_err(anyhow::Error::msg)?;
    for (path, count) in &used {
        println!("{}: {count} triangles", path.display());
    }
    if triangles.is_empty() {
        bail!("no model of the interior was found next to its files (its ydr files, named as its archetypes are)");
    }
    let mesh = Mesh::new(triangles);

    let mut volume = interior.volume(o.cell).context("the interior's first room has no size")?;
    volume.centre = o.centre.unwrap_or(volume.centre);
    volume.half = o.half.unwrap_or(volume.half);
    volume.heading = o.heading.map_or(volume.heading, f32::to_radians);
    volume.cells = o.cells.unwrap_or(volume.cells);
    if volume.half.min_element() <= 0.0 || volume.cells.contains(&0) {
        bail!("the volume has no size: {volume:?}");
    }

    let baked = amv::bake(
        &volume,
        &mesh,
        &Mesh::new(Vec::new()),
        &Settings { rays: o.rays, ..Default::default() },
        &Progress::default(),
    );
    let mean = baked.values.iter().flatten().sum::<f32>() / (baked.values.len() * 6) as f32;
    println!(
        "volume at {:.3} {:.3} {:.3}, half {:.3} {:.3} {:.3}, heading {:.2}°, {}x{}x{} cells, {} triangles: {:.1}% of the sky seen",
        volume.centre.x,
        volume.centre.y,
        volume.centre.z,
        volume.half.x,
        volume.half.y,
        volume.half.z,
        volume.heading.to_degrees(),
        volume.cells[0],
        volume.cells[1],
        volume.cells[2],
        mesh.len(),
        mean * 100.0
    );

    let zone = o.zone.unwrap_or(amv::FIRST_FREE_ZONE);
    let uuid = amv::uuid_for(name, 0);
    let item = amv::zone_item(&volume, uuid).context("no schema for an ambient mask volume")?;
    let dir = o.out.clone().unwrap_or_else(|| folders[0].clone());
    std::fs::create_dir_all(&dir)?;
    let base = dir.join(amv::zone_name(zone));
    std::fs::write(base.with_extension("ymt"), amv::zone_file(zone, vec![item])?)?;
    std::fs::write(base.with_extension("ytd"), amv::zone_textures(baked.textures(uuid).into()))?;
    println!("{} -> {}.ymt, .ytd", o.ytyp.display(), base.display());

    // What else the interior's lighting lacks, next to the game's own.
    for note in amv::lighting_notes(&hashes.name(name), &interior::lighting(mlo)) {
        println!("{note}");
    }
    Ok(())
}
