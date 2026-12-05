use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

mod amv;
mod compare;
mod navmake;
mod pausemap;
mod probe;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use rayon::prelude::*;
use rf_editor::navgen::Settings;
use rf_formats::hash::{HashIndex, joaat};
use rf_formats::rpf8::{FileRef, Rpf8FileSystem, Rpf8Keys};

#[derive(Parser)]
#[command(name = "rf", version, about = "RedForge command-line tools for RDR2 game files")]
struct Cli {
    /// The RDR2 game folder (the one with RDR2.exe).
    #[arg(long, global = true, env = "REDFORGE_GAME_DIR")]
    game: Option<PathBuf>,

    /// The strings dictionary (default: data/rdr2/strings.txt).
    #[arg(long, global = true)]
    strings: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Find the AES key in RDR2.exe and decode the RPF8 keys.
    Keys,
    /// List the files in the archives.
    Ls {
        /// Only paths containing this text (case-insensitive).
        filter: Option<String>,
        /// List archives instead of files.
        #[arg(long)]
        archives: bool,
        /// Show entry details (size, compression, encryption).
        #[arg(short, long)]
        long: bool,
    },
    /// Extract files by path, or every file whose path contains --filter.
    Extract {
        paths: Vec<String>,
        #[arg(long)]
        filter: Option<String>,
        /// Output folder.
        #[arg(short, long, default_value = ".")]
        out: PathBuf,
        /// Write resources as loose files (RSC8 header, compressed), the way RedM
        /// loads them from a stream folder, instead of their decompressed data.
        #[arg(long)]
        loose: bool,
        /// With --loose, recompress resources with deflate (as RedForge saves them)
        /// instead of keeping the game's Oodle data.
        #[arg(long, requires = "loose")]
        deflate: bool,
        /// Keep the archive folder structure under the output folder.
        #[arg(long)]
        tree: bool,
    },
    /// Counts of archives, files, extensions, encryption and compression.
    Stats,
    /// Decrypt and decompress files to check that they read, reporting failures.
    Check {
        /// Only paths containing this text.
        filter: Option<String>,
        /// Check at most this many files (spread over all of them).
        #[arg(long)]
        limit: Option<usize>,
        /// Print every failure, not just the first few.
        #[arg(short, long)]
        verbose: bool,
    },
    /// Print the joaat hash of each string.
    Hash {
        /// (Not `strings`: that's the global option's name, and clap mixes them up.)
        #[arg(value_name = "STRING")]
        names: Vec<String>,
    },
    /// Convert loose game files to XML (textures go to a folder next to the XML).
    Xml {
        files: Vec<PathBuf>,
        /// Output folder (default: next to each file).
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Convert XML files (foo.ydr.xml, foo.ymap.rsc.xml, ...) back to game files.
    FromXml {
        files: Vec<PathBuf>,
        /// Output folder (default: next to each file).
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// List the bones of a ped's skeleton: their tags, parents and rest pose,
    /// as an animation's keys are written.
    Skeleton {
        /// A ped's skeleton by name (`player`, `male`, `female`: the game's
        /// `meta_base_<name>.yft`), or a yft file.
        model: String,
        /// Only bones whose name contains this text.
        #[arg(long)]
        filter: Option<String>,
        /// As JSON: every bone with its tag, parent, rotation and position.
        #[arg(long)]
        json: bool,
    },
    /// Bake animations being made (their keys, as JSON) into the ycd the game
    /// plays, named after each one's dictionary.
    AnimBake {
        files: Vec<PathBuf>,
        /// Output folder (default: next to each file).
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Write the game's LOD light ymaps without the lights around a point
    /// (the lights of far buildings and of interiors seen from outside), to
    /// stream in place of the game's.
    LodlightsCut {
        /// The middle of what loses its lights, as x,y,z.
        #[arg(long, value_parser = amv::triple::<f32>, allow_hyphen_values = true)]
        centre: [f32; 3],
        /// How far from it, in metres.
        #[arg(long, default_value_t = 100.0)]
        radius: f32,
        /// Output folder.
        #[arg(short, long, default_value = ".")]
        out: PathBuf,
    },
    /// Bake an ambient mask volume for an interior that has none (without one
    /// its metals are black by day): an amv_zone_<n>.ymt and .ytd to stream with
    /// it, from the interior's ytyp, the ymap placing it and the ydr models next
    /// to them.
    AmvBake {
        /// The ytyp with the interior.
        ytyp: PathBuf,
        /// The ymap that places it.
        #[arg(long)]
        ymap: PathBuf,
        /// More models (ydr) than those next to the ytyp and the ymap.
        models: Vec<PathBuf>,
        /// Output folder (default: next to the ytyp).
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// The zone's number: the game's own are 0 to 182, and it loads those after
        /// them only with none missing, so 183, then 184 for a second resource
        /// on the same server (default: 183).
        #[arg(long)]
        zone: Option<u32>,
        /// The width of a cell, in metres.
        #[arg(long, default_value_t = 0.5)]
        cell: f32,
        /// Rays cast from a cell for each of its six directions.
        #[arg(long, default_value_t = 96)]
        rays: u32,
        /// The volume's centre in the world, as x,y,z (default: the interior's).
        #[arg(long, value_parser = amv::triple::<f32>, allow_hyphen_values = true)]
        centre: Option<[f32; 3]>,
        /// Half the volume's size, as x,y,z (default: the interior's).
        #[arg(long, value_parser = amv::triple::<f32>)]
        half: Option<[f32; 3]>,
        /// The volume's heading, in degrees (default: the interior's).
        #[arg(long, allow_hyphen_values = true)]
        heading: Option<f32>,
        /// The cells along each side, as x,y,z (default: from --cell).
        #[arg(long, value_parser = amv::triple::<u32>)]
        cells: Option<[u32; 3]>,
    },
    /// Bake the ambient mask volumes of a project's interiors, as its export
    /// does: against one another and the terrain over them, which makes caves and
    /// cellars dark.
    AmvProject {
        /// The project (.rfproj), or a resource's stream folder.
        project: PathBuf,
        /// The zone's number (see amv-bake).
        #[arg(long)]
        zone: Option<u32>,
        /// Output folder.
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Write the resource with an empty ambient zone for each number a map can
    /// have, which the maps' own replace: the game loads the zones only up to the
    /// first number missing, and the interiors of the rest are lit as outdoors.
    /// Says which numbers the maps there have.
    AmvZones {
        /// The server's resources folder.
        resources: PathBuf,
        /// Only say which numbers there are.
        #[arg(long)]
        list: bool,
    },
    /// Draw reflection probes for an interior (what its metals and glass
    /// reflect), one a room: four dictionaries of textures each, and its ytyp
    /// with them in its rooms, from the interior's ytyp, the ymap placing it
    /// and the models (ydr) and texture dictionaries (ytd) next to them. With
    /// --from or --guid, a single one.
    ProbeBake {
        /// The ytyp with the interior.
        ytyp: PathBuf,
        /// The ymap that places it.
        #[arg(long)]
        ymap: PathBuf,
        /// More models (ydr) and texture dictionaries (ytd) than those next to the ytyp and the ymap.
        models: Vec<PathBuf>,
        /// Output folder (default: next to the ytyp).
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Where it is drawn from in the interior's space, as x,y,z (default: where one stands in each room).
        #[arg(long, value_parser = amv::triple::<f32>, allow_hyphen_values = true)]
        from: Option<[f32; 3]>,
        /// The probe's guid, in hexadecimal (default: one from the interior's name and the room's place).
        #[arg(long, value_parser = |s: &str| u64::from_str_radix(s.trim_start_matches("0x"), 16))]
        guid: Option<u64>,
    },
    /// Make a box of a navmesh cell again from the collision there (the game's,
    /// with a project's or a resource's on top): the navmeshes that changed (the
    /// cell's, and the next cells' whose special links lead into it) go to the
    /// output folder, for a resource's stream.
    NavmeshMake {
        /// The box seen from above: min x, min y, max x, max y (it may cross cells).
        #[arg(long = "box", value_parser = navmake::four, allow_hyphen_values = true)]
        area: [f32; 4],
        /// The heights to look for ground in: lowest, highest (default: around the
        /// navmesh in the box).
        #[arg(long, value_parser = navmake::two, allow_hyphen_values = true)]
        heights: Option<[f32; 2]>,
        /// An .rfproj, or a folder of game files (a resource's stream), on top of the game.
        #[arg(long)]
        project: Option<PathBuf>,
        /// Output folder.
        #[arg(short, long)]
        out: PathBuf,
        /// How far from walls the navmesh stays, in metres.
        #[arg(long, default_value_t = Settings::default().agent_radius)]
        radius: f32,
        /// The highest step peds walk up, in metres.
        #[arg(long, default_value_t = Settings::default().max_climb)]
        climb: f32,
        /// The steepest ground peds walk on, in degrees.
        #[arg(long, default_value_t = Settings::default().max_slope)]
        slope: f32,
    },
    /// Draw what's on the pause map (an .rfproj's, or a Map Editor or Aether
    /// Cartography project's) into the game's pause map tiles, and write them as
    /// a RedM resource
    PausemapExport {
        /// An .rfproj, a map-project.json or an aether-project.json.
        map: PathBuf,
        /// The resource's folder.
        #[arg(short, long)]
        out: PathBuf,
        /// Font files (TTF, OTF) for the labels, named after the file.
        #[arg(long)]
        font: Vec<PathBuf>,
    },
    /// Convert game files with both this port and the C# RedForge (rf-oracle) and
    /// report every difference.
    Compare {
        /// File extension, e.g. ytd, ydr, ymap.
        ext: String,
        /// Only paths containing this text.
        #[arg(long)]
        filter: Option<String>,
        /// How many files (spread over all of them).
        #[arg(long, default_value_t = 100)]
        limit: usize,
        /// Working folder (emptied first).
        #[arg(long, default_value = "target/compare")]
        work: PathBuf,
        /// Also check writing: XML → game file, read back by the C#.
        #[arg(long)]
        write: bool,
        /// The rf-oracle executable (default: built next to this one, or $REDFORGE_ORACLE).
        #[arg(long)]
        oracle: Option<PathBuf>,
        #[arg(short, long)]
        verbose: bool,
    },
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let cli = Cli::parse();

    match &cli.command {
        Command::Hash { names } => {
            for s in names {
                let h = joaat(&s.to_lowercase());
                println!("0x{h:08X}  {h:>10}  {s}");
            }
            Ok(())
        }
        Command::Keys => {
            let game = game_folder(&cli)?;
            let t = Instant::now();
            let keys = Rpf8Keys::from_game_folder(&game)?;
            println!("AES key found and keys decoded in {:.2?}", t.elapsed());
            println!("AES key SHA-1 verified; first bytes {:02X?}...", &keys.aes_key[..4]);
            Ok(())
        }
        Command::Xml { files, out } => {
            let strings = load_strings(&cli)?;
            convert_files(files, out.as_deref(), &strings, true)
        }
        Command::FromXml { files, out } => {
            let strings = load_strings(&cli)?;
            convert_files(files, out.as_deref(), &strings, false)
        }
        Command::AnimBake { files, out } => bake_animations(files, out.as_deref()),
        Command::NavmeshMake { area, heights, project, out, radius, climb, slope } => {
            let strings = load_strings(&cli)?;
            let fs = open_fs_with(&cli, &strings)?;
            let settings =
                Settings { agent_radius: *radius, max_climb: *climb, max_slope: *slope, ..Default::default() };
            let options = navmake::Options {
                project: project.clone(),
                area: *area,
                heights: *heights,
                out: out.clone(),
                settings,
            };
            navmake::run(fs, strings, &options)
        }
        Command::PausemapExport { map, out, font } => {
            let strings = load_strings(&cli)?;
            let fs = open_fs_with(&cli, &strings)?;
            pausemap::run(&fs, &strings, &pausemap::Options { map: map.clone(), out: out.clone(), fonts: font.clone() })
        }
        Command::ProbeBake { ytyp, ymap, models, out, from, guid } => {
            let strings = load_strings(&cli)?;
            let options = probe::Options {
                ytyp: ytyp.clone(),
                ymap: ymap.clone(),
                models: models.clone(),
                out: out.clone(),
                from: from.map(Into::into),
                guid: *guid,
            };
            probe::run(&options, &strings)
        }
        Command::LodlightsCut { centre, radius, out } => {
            let fs = open_fs(&cli)?;
            lodlights_cut(&fs, glam::Vec3::from(*centre), *radius, out)
        }
        Command::AmvBake { ytyp, ymap, models, out, zone, cell, rays, centre, half, heading, cells } => {
            let strings = load_strings(&cli)?;
            let options = amv::Options {
                ytyp: ytyp.clone(),
                ymap: ymap.clone(),
                models: models.clone(),
                out: out.clone(),
                zone: *zone,
                cell: *cell,
                rays: *rays,
                centre: centre.map(Into::into),
                half: half.map(Into::into),
                heading: *heading,
                cells: *cells,
            };
            amv::run(&options, &strings)
        }
        Command::AmvProject { project, zone, out } => {
            let (fs, strings) = (open_fs(&cli)?, load_strings(&cli)?);
            amv::run_project(fs, strings, project, zone.unwrap_or(rf_editor::amv::FIRST_FREE_ZONE), out)
        }
        Command::AmvZones { resources, list } => amv::run_zones(resources, *list),
        Command::Skeleton { model, filter, json } => {
            let strings = load_strings(&cli)?;
            let cx = rf_formats::formats::XmlContext { hashes: &strings, folder: None };
            let data = if Path::new(model).is_file() {
                std::fs::read(model)?
            } else {
                // The game's later archives (updates) replace the earlier ones' files.
                let fs = open_fs_with(&cli, &strings)?;
                let names = [format!("/{model}.yft"), format!("/meta_base_{model}.yft")];
                let found =
                    fs.files().filter(|(p, _)| names.iter().any(|n| p.to_lowercase().ends_with(&n.to_lowercase())));
                let Some((path, file)) = found.last() else {
                    bail!("no {model}.yft or meta_base_{model}.yft in the game")
                };
                log::info!("{path}");
                fs.extract_loose(file)?
            };
            let skeleton = rf_formats::formats::yft::read(&data, &cx)?.drawable.and_then(|d| d.base.skeleton);
            let Some(skeleton) = skeleton else { bail!("{model} has no skeleton") };
            let rig = rf_editor::anim::Rig::from_skeleton(&skeleton);
            if *json {
                println!("{}", serde_json::to_string_pretty(&rig)?);
                return Ok(());
            }
            let wanted = filter.as_deref().unwrap_or("").to_lowercase();
            println!("{:>5}  {:<28} {:<24} {:<36} position", "tag", "bone", "parent", "rotation (x y z w)");
            for b in rig.bones.iter().filter(|b| b.name.to_lowercase().contains(&wanted)) {
                let parent = b.parent.map_or("-", |p| rig.bones[p].name.as_str());
                let [x, y, z, w] = b.rotation;
                let [px, py, pz] = b.position;
                let rotation = format!("{x:.4} {y:.4} {z:.4} {w:.4}");
                println!("{:>5}  {:<28} {:<24} {:<36} {px:.4} {py:.4} {pz:.4}", b.tag, b.name, parent, rotation);
            }
            Ok(())
        }
        Command::Compare { ext, filter, limit, work, write, oracle, verbose } => {
            let strings = load_strings(&cli)?;
            let fs = open_fs_with(&cli, &strings)?;
            let o = compare::Options {
                ext: ext.clone(),
                filter: filter.clone(),
                limit: *limit,
                work: work.clone(),
                write: *write,
                oracle: oracle.clone(),
                verbose: *verbose,
            };
            compare::run(&fs, &strings, &o)
        }
        _ => {
            let fs = open_fs(&cli)?;
            run_fs_command(&cli.command, &fs)
        }
    }
}

fn run_fs_command(cmd: &Command, fs: &Rpf8FileSystem) -> Result<()> {
    match cmd {
        Command::Ls { filter, archives, long } => {
            let filter = filter.as_deref().map(str::to_lowercase);
            if *archives {
                for a in &fs.archives {
                    if filter.as_ref().is_none_or(|f| a.path.contains(f.as_str())) {
                        println!("{:>8} files  {:>12}  {}", a.entries.len(), a.size, a.path);
                    }
                }
                return Ok(());
            }
            let mut files: Vec<(String, FileRef)> = fs
                .files()
                .filter(|(p, _)| filter.as_ref().is_none_or(|f| p.contains(f.as_str())))
                .map(|(_, f)| (fs.path(f), f))
                .collect();
            files.sort();
            for (path, f) in &files {
                if *long {
                    let e = fs.entry(*f);
                    println!(
                        "{:>11} {:>11} {} {} {}  {}",
                        e.file_size(),
                        e.decompressed_size(),
                        ["-", "D", "K"].get(e.compressor() as usize).unwrap_or(&"?"),
                        if e.is_encrypted() { "E" } else { "-" },
                        if e.is_resource() { format!("R{:<3}", e.version()) } else { "    ".into() },
                        path
                    );
                } else {
                    println!("{path}");
                }
            }
            eprintln!("{} files", files.len());
            Ok(())
        }
        Command::Extract { paths, filter, out, loose, deflate, tree } => {
            let mut targets: Vec<FileRef> = Vec::new();
            for p in paths {
                targets.push(fs.find(p).with_context(|| format!("not found: {p}"))?);
            }
            if let Some(f) = filter {
                let f = f.to_lowercase();
                targets.extend(fs.files().filter(|(p, _)| p.contains(f.as_str())).map(|(_, r)| r));
            }
            if targets.is_empty() {
                bail!("nothing to extract: give paths or --filter");
            }
            targets.sort_by_cached_key(|&f| fs.path(f));
            targets.dedup();
            if !*tree {
                // Flat output: of several files with the same name, only the first is written.
                let mut seen = std::collections::HashSet::new();
                let before = targets.len();
                targets.retain(|&f| seen.insert(fs.path(f).rsplit('/').next().unwrap_or_default().to_lowercase()));
                if targets.len() < before {
                    eprintln!(
                        "{} files skipped because another one has the same name (use --tree to keep them all)",
                        before - targets.len()
                    );
                }
            }
            std::fs::create_dir_all(out)?;
            let failed = AtomicUsize::new(0);
            targets.par_iter().for_each(|&f| {
                let path = fs.path(f);
                let rel = if *tree { path.clone() } else { path.rsplit('/').next().unwrap_or(&path).to_owned() };
                let dest = out.join(&rel);
                let result = match (*loose, *deflate) {
                    (true, true) => fs.extract_loose_deflate(f),
                    (true, false) => fs.extract_loose(f),
                    _ => fs.extract(f),
                };
                let result = result.map_err(anyhow::Error::from).and_then(|data| {
                    if let Some(parent) = dest.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::write(&dest, data)?;
                    Ok(())
                });
                if let Err(e) = result {
                    failed.fetch_add(1, Ordering::Relaxed);
                    eprintln!("{path}: {e}");
                }
            });
            let failed = failed.into_inner();
            println!("extracted {} of {} files to {}", targets.len() - failed, targets.len(), out.display());
            Ok(())
        }
        Command::Stats => {
            let mut by_ext: BTreeMap<String, (usize, u64)> = BTreeMap::new();
            let (mut enc, mut res, mut unknown) = (0, 0, 0);
            let mut comp = [0usize; 4];
            for a in &fs.archives {
                for (i, e) in a.entries.iter().enumerate() {
                    let name = &a.names[i];
                    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
                    let slot = by_ext.entry(ext).or_default();
                    slot.0 += 1;
                    slot.1 += e.decompressed_size();
                    enc += e.is_encrypted() as usize;
                    res += e.is_resource() as usize;
                    comp[(e.compressor() as usize).min(3)] += 1;
                    unknown += name.starts_with("0x") as usize;
                }
            }
            let total: usize = by_ext.values().map(|v| v.0).sum();
            println!(
                "{} archives ({} on disk), {} files",
                fs.archives.len(),
                fs.archives.iter().filter(|a| a.parent.is_none()).count(),
                total
            );
            println!("resources {res}, encrypted {enc}, unknown names {unknown}");
            println!("stored {}, deflate {}, oodle {}, other {}", comp[0], comp[1], comp[2], comp[3]);
            let mut exts: Vec<_> = by_ext.into_iter().collect();
            exts.sort_by_key(|e| std::cmp::Reverse(e.1.0));
            for (ext, (n, size)) in exts.iter().take(40) {
                println!("  .{ext:<8} {n:>9}  {:>10.1} MB", *size as f64 / 1e6);
            }
            Ok(())
        }
        Command::Check { filter, limit, verbose } => {
            let filter = filter.as_deref().map(str::to_lowercase);
            let mut files: Vec<(&str, FileRef)> =
                fs.files().filter(|(p, _)| filter.as_ref().is_none_or(|f| p.contains(f.as_str()))).collect();
            files.sort_by_key(|(p, _)| *p);
            if let Some(n) = *limit
                && n < files.len()
            {
                let step = files.len() as f64 / n as f64;
                files = (0..n).map(|i| files[(i as f64 * step) as usize]).collect();
            }
            let t = Instant::now();
            let bytes = AtomicUsize::new(0);
            let failures: Vec<(String, String, String)> = files
                .par_iter()
                .filter_map(|&(_, f)| {
                    let e = fs.entry(f);
                    // Nested archives are read as archives, not decompressed.
                    if e.is_archive_like() {
                        return None;
                    }
                    match fs.extract(f) {
                        Ok(d) => {
                            bytes.fetch_add(d.len(), Ordering::Relaxed);
                            None
                        }
                        Err(err) => {
                            let kind = format!(
                                "{} {}{}",
                                ["stored", "deflate", "oodle"].get(e.compressor() as usize).unwrap_or(&"?"),
                                if e.is_encrypted() {
                                    format!("enc cfg 0x{:02X}", e.enc_config)
                                } else {
                                    "plain".into()
                                },
                                if e.is_resource() { " resource" } else { "" }
                            );
                            Some((fs.path(f), kind, err.to_string()))
                        }
                    }
                })
                .collect();
            let elapsed = t.elapsed();
            let mb = bytes.into_inner() as f64 / 1e6;
            println!(
                "checked {} files in {:.2?} ({:.0} MB, {:.0} MB/s): {} failed",
                files.len(),
                elapsed,
                mb,
                mb / elapsed.as_secs_f64(),
                failures.len()
            );
            let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
            for (_, k, _) in &failures {
                *kinds.entry(k).or_default() += 1;
            }
            for (k, n) in kinds {
                println!("  {n:>7}  {k}");
            }
            for (p, k, e) in failures.iter().take(if *verbose { usize::MAX } else { 20 }) {
                println!("  {p} [{k}]: {e}");
            }
            Ok(())
        }
        _ => unreachable!(),
    }
}

fn game_folder(cli: &Cli) -> Result<PathBuf> {
    cli.game.clone().context("no game folder: pass --game or set REDFORGE_GAME_DIR")
}

/// Finds a data file shipped with RedForge: next to the executable, in
/// `../share/redforge` from it (the Linux packages), in the source tree when
/// running from `target/`, or in the current folder.
fn data_file(rel: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(dir) = std::env::var("REDFORGE_DATA") {
        candidates.push(PathBuf::from(dir).join(rel));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("data").join(rel));
        candidates.push(dir.join("../share/redforge/data").join(rel));
        candidates.push(dir.join("../../data").join(rel));
    }
    candidates.push(Path::new("data").join(rel));
    candidates.into_iter().find(|p| p.is_file())
}

fn load_strings(cli: &Cli) -> Result<HashIndex> {
    let strings_path = match &cli.strings {
        Some(p) => p.clone(),
        None => data_file("rdr2/strings.txt").context("strings.txt not found: pass --strings")?,
    };
    let t = Instant::now();
    let strings = HashIndex::new();
    let n = strings.load_file(&strings_path).with_context(|| format!("reading {}", strings_path.display()))?;
    log::info!("{n} strings loaded in {:.2?}", t.elapsed());
    Ok(strings)
}

fn open_fs(cli: &Cli) -> Result<Rpf8FileSystem> {
    let strings = load_strings(cli)?;
    open_fs_with(cli, &strings)
}

fn open_fs_with(cli: &Cli, strings: &HashIndex) -> Result<Rpf8FileSystem> {
    let game = game_folder(cli)?;
    let t = Instant::now();
    let keys = Rpf8Keys::from_game_folder(&game)?;
    log::info!("keys decoded in {:.2?}", t.elapsed());

    let t = Instant::now();
    let fs = Rpf8FileSystem::open(&game, keys, strings)?;
    log::info!("{} archives, {} files indexed in {:.2?}", fs.archives.len(), fs.file_count(), t.elapsed());
    for e in &fs.errors {
        log::warn!("{}: {}", e.path, e.error);
    }
    Ok(fs)
}

/// `rf anim-bake`: each source's ycd, next to it or in `out`.
fn bake_animations(files: &[PathBuf], out: Option<&Path>) -> Result<()> {
    let mut failed = 0;
    for file in files {
        let result = (|| -> Result<PathBuf> {
            let source = rf_editor::anim::AnimSource::from_json(&std::fs::read_to_string(file)?)?;
            let data = source.bake()?;
            let dir = out.map(Path::to_owned).unwrap_or_else(|| file.parent().map(Path::to_owned).unwrap_or_default());
            std::fs::create_dir_all(&dir)?;
            let dest = dir.join(format!("{}.ycd", source.dictionary));
            std::fs::write(&dest, data)?;
            Ok(dest)
        })();
        match result {
            Ok(dest) => println!("{} -> {}", file.display(), dest.display()),
            Err(e) => {
                failed += 1;
                eprintln!("{}: {e:#}", file.display());
            }
        }
    }
    if failed > 0 {
        bail!("{failed} of {} files failed", files.len());
    }
    Ok(())
}

/// `rf xml` and `rf from-xml`.
fn convert_files(files: &[PathBuf], out: Option<&Path>, strings: &HashIndex, to_xml: bool) -> Result<()> {
    use rf_formats::formats::{self, Kind, XmlContext, externals_folder};
    let mut failed = 0;
    for file in files {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = out.map(Path::to_owned).unwrap_or_else(|| file.parent().map(Path::to_owned).unwrap_or_default());
        let result = (|| -> Result<PathBuf> {
            std::fs::create_dir_all(&dir)?;
            if to_xml {
                let data = std::fs::read(file)?;
                let kind = Kind::of_file(&name, &data);
                let folder = kind.filter(|k| k.has_folder()).map(|_| externals_folder(&dir, &name));
                let cx = XmlContext { hashes: strings, folder };
                let xml = formats::to_xml(&name, &data, &cx)?;
                let dest = dir.join(kind.map(|k| k.xml_file_name(&name)).unwrap_or_else(|| format!("{name}.xml")));
                std::fs::write(&dest, xml)?;
                Ok(dest)
            } else {
                let xml = std::fs::read_to_string(file)?;
                let base = name.strip_suffix(".xml").unwrap_or(&name);
                let base = base
                    .strip_suffix(".rsc")
                    .or(base.strip_suffix(".pso"))
                    .or(base.strip_suffix(".rbf"))
                    .unwrap_or(base);
                let src_dir = file.parent().map(Path::to_owned).unwrap_or_default();
                let cx = XmlContext { hashes: strings, folder: Some(externals_folder(&src_dir, base)) };
                let data = formats::from_xml(&name, &xml, &cx)?;
                let dest = dir.join(base);
                std::fs::write(&dest, data)?;
                Ok(dest)
            }
        })();
        match result {
            Ok(dest) => println!("{} -> {}", file.display(), dest.display()),
            Err(e) => {
                failed += 1;
                eprintln!("{}: {e:#}", file.display());
            }
        }
    }
    if failed > 0 {
        bail!("{failed} of {} files failed", files.len());
    }
    Ok(())
}

/// `rf lodlights-cut`: each pair of LOD light ymaps with lights within
/// `radius` of `centre`, written without them.
fn lodlights_cut(fs: &Rpf8FileSystem, centre: glam::Vec3, radius: f32, out: &Path) -> Result<()> {
    use rf_editor::lodlights;
    use rf_formats::formats::meta::Meta;

    // The game's files by name; an update's wins over the base game's.
    let mut files: std::collections::BTreeMap<String, (bool, rf_formats::rpf8::FileRef)> = Default::default();
    for (path, file) in fs.files() {
        let lower = path.to_lowercase();
        let Some((folder, name)) = lower.rsplit_once('/') else { continue };
        if !folder.ends_with("/lodlights.rpf") || !name.ends_with(".ymap") {
            continue;
        }
        let update = lower.starts_with("update");
        if files.get(name).is_none_or(|(u, _)| update || !u) {
            files.insert(name.to_owned(), (update, file));
        }
    }
    let read = |name: &str| -> Result<Meta> {
        let (_, file) = files.get(name).with_context(|| format!("{name} not found"))?;
        Ok(Meta::read(&fs.extract_loose(*file)?)?)
    };
    std::fs::create_dir_all(out)?;
    let (mut total, mut written) = (0, 0);
    for name in files.keys().filter(|n| n.starts_with("distlodlights_")) {
        let mut distant = read(name)?;
        let Some(root) = distant.root.as_mut() else { continue };
        let gone: Vec<bool> = lodlights::positions(root).iter().map(|p| p.distance(centre) <= radius).collect();
        let n = gone.iter().filter(|g| **g).count();
        if n == 0 {
            continue;
        }
        let near_name = name.trim_start_matches("dist");
        let mut near = read(near_name)?;
        let near_root = near.root.as_mut().context("no map data")?;
        if lodlights::count(near_root) != gone.len() {
            bail!("{near_name} and {name} don't have the same lights");
        }
        lodlights::remove(root, &gone);
        lodlights::remove(near_root, &gone);
        std::fs::write(out.join(name), distant.save()?)?;
        std::fs::write(out.join(near_name), near.save()?)?;
        println!("{near_name} + {name}: {n} of {} lights removed", gone.len());
        total += n;
        written += 2;
    }
    println!("{total} lights removed, {written} ymaps written to {}", out.display());
    Ok(())
}
