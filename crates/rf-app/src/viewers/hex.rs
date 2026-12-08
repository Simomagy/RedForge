//! The hex viewer: any game file's bytes (decrypted and decompressed), 16 to a
//! row with their text, as the C# RedForge's `HexViewer` shows them.

use std::sync::Arc;

use eframe::egui;
use rf_formats::rpf8::FileRef;

use super::{Job, status_ui};
use crate::game::Game;
use crate::theme;
use crate::ui;

pub struct HexViewer {
    pub title: String,
    pub path: String,
    job: Job<Vec<u8>>,
    /// Where to scroll to, typed as hex.
    goto: String,
}

/// One row: offset, bytes and their text.
fn row(data: &[u8], start: usize) -> String {
    let bytes = &data[start..(start + 16).min(data.len())];
    let mut s = format!("{start:08X}  ");
    for i in 0..16 {
        match bytes.get(i) {
            Some(b) => s.push_str(&format!("{b:02X} ")),
            None => s.push_str("   "),
        }
        if i == 7 {
            s.push(' ');
        }
    }
    s.push(' ');
    s.extend(bytes.iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' }));
    s
}

impl HexViewer {
    pub fn open(ctx: &egui::Context, game: &Arc<Game>, file: FileRef) -> Self {
        let path = game.path(file);
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        let g = game.clone();
        let job = Job::spawn(ctx, move || Ok(g.fs.extract(file)?));
        Self { title: name, path, job, goto: String::new() }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.job.poll();
        let Job::Done(data) = &self.job else {
            status_ui(ui, &self.job, &self.title);
            return;
        };
        let mut scroll_to = None;
        ui::bar().show(ui, |ui| {
            let size = egui::vec2(ui.available_width(), theme::H_FIELD + 4.0);
            ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.set_min_size(size);
                ui.spacing_mut().item_spacing.x = theme::SP_S;
                let r = ui.allocate_ui(egui::vec2(100.0, theme::H_FIELD), |ui| ui::text(ui, &mut self.goto, "offset")).inner;
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let t = self.goto.trim().trim_start_matches("0x");
                    scroll_to = usize::from_str_radix(t, 16).ok().map(|o| o / 16);
                }
                ui::caption(ui, "Go to").on_hover_text("An offset in hex, then Enter");
                ui::divider(ui);
                ui.label(egui::RichText::new(format!("{} bytes", data.len())).color(theme::SOFT));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&self.path).color(theme::WEAK)).truncate());
                });
            });
        });
        ui.add_space(theme::SP_S);
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
        let rows = data.len().div_ceil(16);
        let mut area = egui::ScrollArea::both().auto_shrink(false);
        if let Some(r) = scroll_to {
            let spacing = ui.spacing().item_spacing.y;
            area = area.vertical_scroll_offset(r.min(rows) as f32 * (row_height + spacing));
        }
        area.show_rows(ui, row_height, rows, |ui, range| {
            for r in range {
                ui.label(egui::RichText::new(row(data, r * 16)).monospace());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::row;

    #[test]
    fn rows() {
        let data: Vec<u8> = (0x40..0x55).collect();
        assert_eq!(row(&data, 0), "00000000  40 41 42 43 44 45 46 47  48 49 4A 4B 4C 4D 4E 4F  @ABCDEFGHIJKLMNO");
        assert!(row(&data, 16).starts_with("00000010  50 51 52 53 54    "));
        assert!(row(&data, 16).ends_with("PQRST"));
    }
}
