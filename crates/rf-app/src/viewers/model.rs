//! The model viewer: a drawable, ydd entry or fragment in 3D.

use std::path::Path;
use std::sync::Arc;

use eframe::egui::{self, Sense, Vec2};
use rf_formats::formats::ytd::TextureDictionary;
use rf_formats::hash::HashIndex;
use rf_formats::rpf8::{FileRef, LOOSE};
use rf_render::assets::{DictionaryTextures, ModelFile, read_model, read_texture_dictionary, related_dictionaries};
use rf_render::{DebugView, GpuModel, OrbitCamera, RenderTargets, ViewSettings};

use super::{Gpu, Job, status_ui};
use crate::game::Game;
use crate::theme::{self, icon};
use crate::ui::{self, Prop};

struct Loaded {
    file: ModelFile,
    dictionaries: Vec<TextureDictionary>,
}

struct Ready {
    file: ModelFile,
    textures: DictionaryTextures,
    models: Vec<Option<GpuModel>>,
    selected: usize,
    camera: OrbitCamera,
    view: ViewSettings,
    targets: Option<RenderTargets>,
    texture_id: Option<egui::TextureId>,
    dirty: bool,
}

pub struct ModelViewer {
    pub title: String,
    pub path: String,
    job: Job<Loaded>,
    ready: Option<Box<Ready>>,
}

/// Most files taken from around a model on disk, and most dictionaries of
/// its folder tried for its textures.
const MAX_AROUND: usize = 5000;
const MAX_BESIDE: usize = 32;

/// What's around a model on disk.
#[derive(Default)]
struct Around {
    /// The texture dictionaries and ytyps of its resource, mounted.
    resource: Vec<FileRef>,
    /// The texture dictionaries of its own folder.
    beside: Vec<FileRef>,
}

/// The texture dictionaries and ytyps of a model on disk's resource: its
/// `stream` folder when it's in one (with the folders in it), or else its
/// own folder.
fn files_around(game: &Game, model: &Path) -> Around {
    let Some(folder) = model.parent() else { return Around::default() };
    let is_stream = |p: &&Path| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("stream"));
    let root = folder.ancestors().find(is_stream).unwrap_or(folder);
    let mut around = Around::default();
    let mut folders = vec![root.to_owned()];
    while let Some(dir) = folders.pop() {
        let mut entries: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if around.resource.len() >= MAX_AROUND {
                return around;
            }
            if path.is_dir() {
                if root != folder {
                    folders.push(path);
                }
                continue;
            }
            let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            if ext != "ytd" && ext != "ytyp" {
                continue;
            }
            match game.fs.mount(&path) {
                Ok(f) => {
                    around.resource.push(f);
                    if ext == "ytd" && path.parent() == Some(folder) && around.beside.len() < MAX_BESIDE {
                        around.beside.push(f);
                    }
                }
                Err(e) => log::warn!("{}: {e}", path.display()),
            }
        }
    }
    around
}

impl ModelViewer {
    pub fn open(ctx: &egui::Context, game: &Arc<Game>, file: FileRef) -> Self {
        let path = game.path(file);
        let title = path.rsplit('/').next().unwrap_or(&path).to_owned();
        let g = game.clone();
        let p = path.clone();
        let is_on_disk = file.archive == LOOSE;
        let job = Job::spawn(ctx, move || {
            let data = g.fs.extract_loose(file)?;
            let file = read_model(&p, &data, &g.hashes)?;
            // The dictionaries the game would use for each drawable's archetype,
            // then the ones named like the file.
            let file_name = p.rsplit(['/', '\\']).next().unwrap_or(&p);
            let file_hash = rf_game::file_hash(file_name);
            let mut refs: Vec<FileRef> = Vec::new();
            // A model on disk (one of Game Files' own folders): what's around
            // it counts as the game's, as a RedM resource's files do.
            let around = if is_on_disk { files_around(&g, Path::new(&p)) } else { Around::default() };
            let data = match around.resource.is_empty() {
                true => g.data(),
                false => Arc::new(g.data().with_project(&g.fs, &g.hashes, &around.resource)),
            };
            if is_on_disk {
                let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s).to_lowercase();
                let named =
                    |suffix: &str| data.stream_entry("ytd", rf_formats::hash::joaat(&format!("{stem}{suffix}")));
                refs.extend(["+hidr", "+hi", ""].into_iter().filter_map(named).filter(|f| f.archive == LOOSE));
            }
            for (name, _) in &file.drawables {
                let piece = rf_formats::hash::joaat(&name.to_lowercase());
                refs.extend(data.txds_for_piece(piece, file_hash));
            }
            refs.extend(related_dictionaries(&g.fs, &g.index, &p));
            // Last, the other dictionaries of its folder: a model no ytyp
            // there names still finds its textures.
            refs.extend(around.beside);
            let mut seen = std::collections::HashSet::new();
            refs.retain(|f| seen.insert(*f));
            let mut dictionaries = Vec::new();
            for f in refs {
                let loaded =
                    g.fs.extract_loose(f)
                        .map_err(anyhow::Error::from)
                        .and_then(|d| Ok(read_texture_dictionary(&d, &g.hashes)?));
                match loaded {
                    Ok(d) => dictionaries.push(d),
                    Err(e) => log::warn!("{}: {e:#}", g.path(f)),
                }
            }
            Ok(Loaded { file, dictionaries })
        });
        Self { title, path, job, ready: None }
    }

    pub fn free(&mut self, gpu: &Gpu) {
        if let Some(r) = &mut self.ready {
            gpu.free_texture(r.texture_id.take());
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, gpu: &Gpu, hashes: &HashIndex) {
        if self.job.poll()
            && let Job::Done(_) = &self.job
        {
            let Job::Done(loaded) = std::mem::replace(&mut self.job, Job::Failed(String::new())) else {
                unreachable!()
            };
            let count = loaded.file.drawables.len();
            let textures = DictionaryTextures::new(gpu.ctx.clone(), loaded.dictionaries);
            let mut r = Ready {
                file: loaded.file,
                textures,
                models: (0..count).map(|_| None).collect(),
                selected: 0,
                camera: OrbitCamera::default(),
                view: ViewSettings::default(),
                targets: None,
                texture_id: None,
                dirty: true,
            };
            r.select(0, gpu, hashes);
            self.ready = Some(Box::new(r));
        }
        let Some(r) = &mut self.ready else {
            status_ui(ui, &self.job, &self.title);
            return;
        };
        if r.file.drawables.is_empty() {
            ui.label("This file has no drawables.");
            return;
        }

        let frame = egui::Frame::new().inner_margin(egui::Margin { left: theme::GAP, ..Default::default() });
        let panel = egui::Panel::right(egui::Id::new(("model-side", &self.path))).default_size(280.0).frame(frame);
        panel.show_separator_line(false).show(ui, |ui| {
            r.side_ui(ui, gpu, hashes, &self.path);
        });
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| r.viewport_ui(ui, gpu));
    }
}

impl Ready {
    fn select(&mut self, i: usize, gpu: &Gpu, hashes: &HashIndex) {
        self.selected = i;
        if self.models[i].is_none() {
            let (name, d) = &self.file.drawables[i];
            self.models[i] =
                Some(GpuModel::from_drawable(&gpu.ctx, &gpu.renderer, name, d, hashes, &mut self.textures));
        }
        let m = self.models[i].as_ref().unwrap();
        self.camera.frame(m.min.into(), m.max.into());
        self.view.lod = m.highest_lod();
        self.dirty = true;
    }

    /// The side: the drawables, how the model is shown, and what it's made of.
    fn side_ui(&mut self, ui: &mut egui::Ui, gpu: &Gpu, hashes: &HashIndex, path: &str) {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        ui::header(ui, icon::CUBE, name, path, false);
        ui.add_space(theme::SP_S);
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            if self.file.drawables.len() > 1 {
                let n = self.file.drawables.len().to_string();
                let mut pick = None;
                ui::section(ui, "model-drawables", "Drawables", &n, true, false, |ui| {
                    egui::ScrollArea::vertical().id_salt("drawables").max_height(180.0).show(ui, |ui| {
                        for (i, (name, _)) in self.file.drawables.iter().enumerate() {
                            if ui::list_row(ui, i == self.selected, icon::CUBE, name, "").clicked() {
                                pick = Some(i);
                            }
                        }
                    });
                });
                if let Some(i) = pick {
                    self.select(i, gpu, hashes);
                }
            }
            let Some(m) = &self.models[self.selected] else { return };
            let mut changed = false;
            ui::section(ui, "model-view", "View", "", true, false, |ui| {
                ui::prop(ui, Prop::new("Detail", "LOD").tip("The level of detail shown"), |ui| {
                    let lods: Vec<(usize, &str, &str)> = ["High", "Med", "Low", "VLow"]
                        .into_iter()
                        .enumerate()
                        .filter(|(i, _)| !m.lods[*i].is_empty())
                        .map(|(i, name)| (i, "", name))
                        .collect();
                    changed |= ui::segmented(ui, &mut self.view.lod, &lods);
                });
                ui::prop(ui, Prop::new("Shading", ""), |ui| {
                    let w = ui.available_width();
                    let shown = format!("{:?}", self.view.debug);
                    let r = ui::pick(ui, ("model-shading", path), shown, w, false, |ui| {
                        let views = [
                            DebugView::Lit,
                            DebugView::Albedo,
                            DebugView::Normals,
                            DebugView::Material,
                            DebugView::VertexColour,
                            DebugView::Occlusion,
                        ];
                        views.into_iter().any(|v| ui.selectable_value(&mut self.view.debug, v, format!("{v:?}")).changed())
                    });
                    changed |= r.changed();
                });
                ui::prop(ui, Prop::new("Exposure", "").tip("In EV"), |ui| {
                    let mut ev = f64::from(self.view.exposure_ev);
                    if theme::slider(ui, &mut ev, -4.0..=4.0, 0.1, ui.available_width() - 50.0).changed() {
                        self.view.exposure_ev = ev as f32;
                        changed = true;
                    }
                    ui.label(egui::RichText::new(format!("{ev:+.1}")).monospace().color(theme::SOFT));
                });
                if ui::small(ui, "Frame the model").clicked() {
                    self.camera.frame(m.min.into(), m.max.into());
                    changed = true;
                }
            });
            self.dirty |= changed;
            let lod = &m.lods[self.view.lod.min(3)];
            let size = [m.max[0] - m.min[0], m.max[1] - m.min[1], m.max[2] - m.min[2]];
            ui::section(ui, "model-info", "Model", "", true, false, |ui| {
                let size = format!("{:.2} × {:.2} × {:.2} m", size[0], size[1], size[2]);
                ui::prop(ui, Prop::new("Size", ""), |ui| ui::value(ui, &size, true));
                ui::prop(ui, Prop::new("Draws", "").tip("In this level of detail"), |ui| {
                    ui::value(ui, &lod.len().to_string(), true)
                });
            });
            ui::section(ui, "model-materials", "Materials", &lod.len().to_string(), false, false, |ui| {
                for (i, d) in lod.iter().enumerate() {
                    ui.collapsing(format!("{i}: {}", d.material.name), |ui| {
                        ui::caption(ui, &format!("{:?}", d.alpha));
                        for (slot, t) in &d.material.textures {
                            ui.label(egui::RichText::new(format!("{slot}: {}", t.name)).color(theme::SOFT));
                        }
                    });
                }
            });
            if !m.missing_textures.is_empty() {
                let n = m.missing_textures.len();
                ui::section(ui, "model-missing", "Missing textures", &n.to_string(), false, false, |ui| {
                    for t in &m.missing_textures {
                        ui.label(egui::RichText::new(t).color(theme::WARN_TEXT));
                    }
                });
            }
        });
    }

    fn viewport_ui(&mut self, ui: &mut egui::Ui, gpu: &Gpu) {
        let size = ui.available_size().max(Vec2::splat(16.0));
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let (w, h) = ((rect.width() * ppp) as u32, (rect.height() * ppp) as u32);

        // Left drag orbits, right or middle drag pans, the wheel zooms.
        let d = response.drag_delta();
        if response.dragged_by(egui::PointerButton::Primary) && d != Vec2::ZERO {
            self.camera.orbit(d.x * 0.008, d.y * 0.008);
            self.dirty = true;
        }
        if (response.dragged_by(egui::PointerButton::Secondary) || response.dragged_by(egui::PointerButton::Middle))
            && d != Vec2::ZERO
        {
            self.camera.pan(d.x / rect.height(), d.y / rect.height());
            self.dirty = true;
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.camera.zoom((-scroll * 0.002).exp());
                self.dirty = true;
            }
        }
        if response.double_clicked()
            && let Some(m) = &self.models[self.selected]
        {
            self.camera.frame(m.min.into(), m.max.into());
            self.dirty = true;
        }

        if self.targets.as_ref().is_none_or(|t| t.width != w || t.height != h) {
            self.targets = Some(gpu.renderer.create_targets(&gpu.ctx, w, h));
            self.dirty = true;
        }
        let targets = self.targets.as_ref().unwrap();
        if self.dirty
            && let Some(m) = &self.models[self.selected]
        {
            gpu.renderer.render_model(&gpu.ctx, targets, &self.camera, &self.view, m);
            gpu.show_texture(&mut self.texture_id, &targets.display_view);
            self.dirty = false;
        }
        if let Some(id) = self.texture_id {
            ui.painter().image(
                id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
    }
}
