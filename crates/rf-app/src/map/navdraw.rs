//! Drawing on the navmesh: polygons to add, outlines to cut out of it, lines
//! to split it along. A click puts a corner, on the vertex or the edge near the
//! mouse or where it points; a click on the first one, or Enter, closes the
//! outline. A right click or Backspace takes the last one back.

use eframe::egui::{self, Pos2, Rect, Stroke};
use glam::Vec3;
use rf_editor::Editor;
use rf_editor::navcut::Cut;
use rf_render::CameraView;

use super::helpers::navmesh::polygon_key;
use super::tools::{Tool, Tools, count, to_screen};
use crate::theme::icon;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Split,
    CutOut,
    Add,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Split, Kind::CutOut, Kind::Add];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Split => "Split",
            Kind::CutOut => "Cut out",
            Kind::Add => "Add",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Kind::Split => icon::LINE_SEGMENT,
            Kind::CutOut => icon::SCISSORS,
            Kind::Add => icon::POLYGON,
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Kind::Split => {
                "Cut polygons in two: click where the line starts and where it ends. With polygons selected, only \
                 those are split"
            }
            Kind::CutOut => {
                "Take the navmesh inside an outline away: click its corners, then the first again (or Enter). The \
                 polygons it crosses are cut to fit"
            }
            Kind::Add => {
                "Put a polygon in: click its corners, then the first again (or Enter). Corners go on the vertices and \
                 edges near the mouse, so that it joins what's there; the navmesh under it is cut away. One that isn't \
                 convex is put in as convex parts"
            }
        }
    }

    fn hint(self, corners: usize) -> &'static str {
        match (self, corners) {
            (Kind::Split, 0) => "Click where the line starts",
            (Kind::Split, _) => "Click where it ends",
            (_, 0) => "Click the corners, one after the other",
            (_, 1 | 2) => "Right click takes the last corner back",
            _ => "Click the first corner, or Enter, to close it",
        }
    }

    fn colour(self) -> egui::Color32 {
        match self {
            Kind::Split => egui::Color32::from_rgb(255, 215, 60),
            Kind::CutOut => egui::Color32::from_rgb(255, 110, 85),
            Kind::Add => egui::Color32::from_rgb(120, 230, 110),
        }
    }
}

/// What's being drawn.
#[derive(Default)]
pub struct Draw {
    pub kind: Kind,
    pub points: Vec<Vec3>,
    /// Where a click puts a corner now, and whether it's on a vertex or an
    /// edge there.
    pub next: Option<(Vec3, bool)>,
}

/// "Cut the navmesh under it", explained.
pub const CUT_UNDER: &str = "Take the navmesh away where a ped would bump into the selected objects (their collision \
                             from the ground to 2 m up, or their box), and a ped's width around: peds and horses find \
                             their way around them. The Navmesh mode shows it";

/// How near the first corner a click closes the outline, in points.
const CLOSE: f32 = 12.0;

impl Tools {
    /// Starts drawing (or stops, when it's that already).
    pub fn draw_navmesh(&mut self, kind: Kind) {
        let on = self.tool == Tool::Draw && self.draw.kind == kind;
        self.tool = if on { Tool::Select } else { Tool::Draw };
        self.draw = Draw { kind, ..Default::default() };
    }

    /// A click at `mouse`: a corner there, or the end of it.
    pub fn draw_click(&mut self, editor: &mut Editor, view: &CameraView, rect: Rect, mouse: Pos2) {
        let closes = self.draw.kind != Kind::Split
            && self.draw.points.len() >= 3
            && view.project(self.draw.points[0]).is_some_and(|n| to_screen(rect, n).distance(mouse) < CLOSE);
        if closes {
            self.draw_finish(editor);
            return;
        }
        let Some((p, on)) = self.draw.next else { return };
        // On the ground itself, not on what's drawn of it.
        let p = if on { p } else { editor.on_collision(&[p])[0].filter(|g| (g.z - p.z).abs() < 0.5).unwrap_or(p) };
        self.draw.points.push(p);
        if self.draw.kind == Kind::Split && self.draw.points.len() == 2 {
            self.draw_finish(editor);
        }
    }

    /// Takes the last corner back, or stops drawing when there's none.
    pub fn draw_back(&mut self) {
        if self.draw.points.pop().is_none() {
            self.tool = Tool::Select;
        }
    }

    /// Does what was drawn. An outline that can't be used stays, to change it.
    pub fn draw_finish(&mut self, editor: &mut Editor) {
        if self.navmesh_preview.is_some() {
            self.fail("Apply the navmesh made from collisions first, or drop it");
            return;
        }
        let points = self.draw.points.clone();
        let polys = crate::navmesh_props::selected(self);
        let done = match self.draw.kind {
            Kind::Split => editor.split_polygons(points[0], points[1], &polys),
            Kind::CutOut => editor.cut_navmesh(&points),
            Kind::Add => editor.add_polygon(&points),
        };
        match done {
            Ok(cut) => {
                self.say(summary(self.draw.kind, &cut));
                // The polygons are numbered anew. What's added is selected, and
                // the pieces of the selected ones: a line goes on splitting
                // only those.
                let new = match self.draw.kind {
                    Kind::Split if !polys.is_empty() => cut.made.as_slice(),
                    Kind::Split | Kind::CutOut => &[],
                    Kind::Add => cut.drawn.as_slice(),
                };
                self.forget_polygons();
                if !self.navmesh_vertices {
                    self.helper_selection = new.iter().map(|p| polygon_key(p.navmesh, p.index)).collect();
                }
                self.draw.points.clear();
            }
            Err(e) => {
                self.fail(e);
                if self.draw.kind == Kind::Split {
                    self.draw.points.clear();
                }
            }
        }
    }

    /// Takes the navmesh under the selected objects away.
    pub fn cut_navmesh_under(&mut self, editor: &mut Editor) {
        let ids = editor.selection().to_vec();
        match editor.cut_navmesh_under(&ids) {
            Ok(cut) => {
                self.forget_polygons();
                self.say(format!(
                    "Cut the navmesh under {}: {} changed ({})",
                    count(ids.len(), "object"),
                    count(cut.removed, "polygon"),
                    cut.navmeshes.join(", ")
                ));
            }
            Err(e) => self.fail(e),
        }
    }

    /// Drops the navmesh selection: the polygons and vertices are others now.
    pub fn forget_polygons(&mut self) {
        self.hover_helper = None;
        self.helper_selection.clear();
        self.selected_parts.clear();
        self.navmesh_moving.clear();
    }

    /// The outline so far, to the mouse.
    pub fn paint_draw(&self, painter: &egui::Painter, view: &CameraView, rect: Rect, mouse: Option<Pos2>) {
        let d = &self.draw;
        let colour = d.kind.colour();
        let at = |p: Vec3| view.project(p + Vec3::Z * 0.03).map(|n| to_screen(rect, n));
        let next = d.next.filter(|_| mouse.is_some());
        let line: Vec<Pos2> = d.points.iter().copied().chain(next.map(|n| n.0)).filter_map(at).collect();
        for w in line.windows(2) {
            painter.line_segment([w[0], w[1]], Stroke::new(2.0, colour));
        }
        if d.kind != Kind::Split && line.len() > 2 {
            let close = Stroke::new(1.0, colour.gamma_multiply(0.6));
            painter.line_segment([line[line.len() - 1], line[0]], close);
        }
        for (i, p) in d.points.iter().filter_map(|p| at(*p)).enumerate() {
            let first = i == 0 && d.kind != Kind::Split && d.points.len() >= 3;
            painter.circle(
                p,
                if first { 6.0 } else { 4.0 },
                colour,
                Stroke::new(1.0, egui::Color32::from_black_alpha(160)),
            );
        }
        if let Some((p, on)) = next
            && let Some(p) = at(p)
        {
            painter.circle_stroke(p, if on { 7.0 } else { 4.0 }, Stroke::new(if on { 2.5 } else { 1.5 }, colour));
        }
        if let Some(mouse) = mouse {
            let font = egui::FontId::proportional(13.0);
            let galley = painter.layout_no_wrap(d.kind.hint(d.points.len()).to_owned(), font, egui::Color32::WHITE);
            let mut at = mouse + egui::vec2(18.0, 18.0);
            at.x = at.x.min(rect.right() - galley.size().x - 8.0);
            painter.rect_filled(
                Rect::from_min_size(at, galley.size()).expand(4.0),
                3.0,
                egui::Color32::from_black_alpha(170),
            );
            painter.galley(at, galley, egui::Color32::WHITE);
        }
    }
}

/// What was done, to say.
fn summary(kind: Kind, cut: &Cut) -> String {
    let mut text = match kind {
        Kind::Split => format!("Split {} into {}", count(cut.removed, "polygon"), cut.pieces),
        Kind::CutOut => match cut.pieces {
            0 => format!("Took {} away", count(cut.removed, "polygon")),
            n => format!("Cut {} to {}", count(cut.removed, "polygon"), count(n, "piece")),
        },
        Kind::Add => match cut.removed {
            0 => format!("Added {}", count(cut.added, "polygon")),
            n => format!("Added {}, {n} under it cut to fit", count(cut.added, "polygon")),
        },
    };
    if cut.links_dropped > 0 {
        text += &format!("; {} went with it", count(cut.links_dropped, "special link"));
    }
    text
}
