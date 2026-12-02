//! An export going on: on a thread of its own, as an interior's light takes
//! it a while, with a window over the app that says how far it is.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use rf_editor::progress::Progress;
use rf_editor::redm;

use crate::theme::{self, icon};

/// A quick export shows no window.
const SHOWN_AFTER: Duration = Duration::from_millis(250);

pub struct Exporting {
    /// The resource's name, and the folder it's in.
    pub name: String,
    pub folder: PathBuf,
    /// The project's files that weren't there.
    pub missing: Vec<String>,
    /// The animations with changes not saved.
    pub stale: Vec<String>,
    progress: Arc<Progress>,
    result: Receiver<Result<redm::Done, String>>,
    started: Instant,
}

impl Exporting {
    pub fn start(job: redm::Job, name: String, folder: PathBuf, missing: Vec<String>, stale: Vec<String>) -> Self {
        let progress = Arc::new(Progress::default());
        let (tx, result) = channel();
        let told = progress.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job.run(&told));
        });
        Self { name, folder, missing, stale, progress, result, started: Instant::now() }
    }

    /// What it did, once it ends.
    pub fn poll(&self) -> Option<Result<redm::Done, String>> {
        match self.result.try_recv() {
            Ok(r) => {
                if r.is_ok() {
                    log::info!("{} exported in {:.1?}", self.name, self.started.elapsed());
                }
                Some(r)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("something went wrong in it (see the log)".into())),
        }
    }

    pub fn ui(&self, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_millis(33));
        if self.started.elapsed() < SHOWN_AFTER {
            return;
        }
        let (step, done) = self.progress.now();
        let stopping = self.progress.stopped();
        egui::Modal::new(egui::Id::new("exporting")).frame(theme::card(20)).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::PACKAGE).size(26.0).color(theme::ACCENT));
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("Exporting {}", self.name)).font(theme::heading(theme::SIZE + 4.0)));
                    let step = if stopping { "Stopping…".into() } else { format!("{step}…") };
                    ui.label(RichText::new(step).color(theme::WEAK));
                });
            });
            ui.add_space(8.0);
            ui.add(egui::ProgressBar::new(done).show_percentage().fill(theme::ACCENT));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let seconds = self.started.elapsed().as_secs();
                ui.label(RichText::new(format!("{}:{:02}", seconds / 60, seconds % 60)).small().color(theme::WEAK));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cancel = ui.add_enabled(!stopping, theme::secondary("Cancel"));
                    if cancel.on_hover_text("The resource stays as it was").clicked() {
                        self.progress.stop();
                    }
                });
            });
        });
    }
}
