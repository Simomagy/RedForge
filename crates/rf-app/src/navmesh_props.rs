//! Properties of the navmesh polygons or vertices selected in "Navmesh" mode:
//! moving them, the polygons' flags, audio and water depth, blocking them off,
//! and growing the selection. And the layer's tool options bar: polygons or
//! vertices, what's shown, making it from collisions.

use eframe::egui::{self, RichText};
use rf_editor::{Editor, PolyRef, VertexRef};
use rf_formats::formats::ynv::{NavmeshPolygon, POLY_FLAG_NAMES, poly_flags};

use crate::map::helpers::navmesh::{group, polygon_key};
use crate::map::helpers::{HelperKey, Mode};
use crate::map::tools::Tools;
use crate::theme::{self, icon};
use crate::ui;

/// The flags by what they're about, by their names in the XML. The rest are
/// unknown.
const GROUPS: [(&str, &[&str]); 4] = [
    (
        "Surface",
        &["Pavement", "Road", "Boardwalk", "Muddy", "Vegetation", "Water", "Stairs", "SteepSlope", "Door", "Interior"],
    ),
    (
        "Peds",
        &[
            "SwitchedOffForPeds",
            "Isolated",
            "DangerKeepAway1",
            "DangerKeepAway2",
            "NetworkSpawnCandidate",
            "NearCarNode",
        ],
    ),
    ("Shelter", &["Sheltered", "Sheltered2", "Sheltered3", "Shelter4"]),
    // Set by the game's tools from the polygons' shapes: shown, not edited.
    ("Layout", &["Small", "Large", "ZeroAreaStitchPolyDLC", "LiesAlongEdgeOfMesh"]),
];

/// What a flag is for, where that's known.
fn tip(name: &str) -> &'static str {
    match name {
        "SwitchedOffForPeds" => {
            "Ambient peds keep off it. Paths that scripts ask for still go through: to keep everyone \
             out, use Block"
        }
        "Isolated" => "Not joined to the navmesh around it",
        "Pavement" => "Walkways: ambient peds keep to them in towns",
        "Road" => "Roads and streets",
        "Boardwalk" => "Wooden walkways in front of buildings",
        "Interior" => "Inside a building",
        "Door" => "A doorway",
        "Stairs" => "Steps and stairs",
        "SteepSlope" => "Too steep to walk on comfortably",
        "Water" => "Under water: the water depth says how deep",
        "NetworkSpawnCandidate" => "Players can spawn on it in multiplayer",
        "DangerKeepAway1" | "DangerKeepAway2" => "Peds avoid it (fire, danger)",
        "Small" | "Large" => "The polygon's size class, set by the game's tools",
        "ZeroAreaStitchPolyDLC" => "A two-corner polygon along the cell's edge, joining it to the next cell",
        "LiesAlongEdgeOfMesh" => "Along the edge of the navmesh",
        _ => "",
    }
}

/// "SwitchedOffForPeds" as "Switched off for peds".
pub fn pretty(name: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
        let prev_lower = i > 0 && chars[i - 1].is_lowercase();
        let prev_digit = i > 0 && chars[i - 1].is_ascii_digit();
        let word = i > 0 && ((c.is_uppercase() && (prev_lower || next_lower)) || (c.is_ascii_digit() && !prev_digit));
        if word {
            out.push(' ');
        }
        // An acronym (DLC) stays as it is.
        let acronym = c.is_uppercase() && !next_lower && chars.get(i + 1).is_some_and(|n| n.is_uppercase());
        let acronym = acronym || (c.is_uppercase() && !next_lower && i > 0 && chars[i - 1].is_uppercase());
        out.push(if i > 0 && !acronym { c.to_ascii_lowercase() } else { c });
    }
    out
}

fn bit(name: &str) -> Option<u64> {
    POLY_FLAG_NAMES.iter().find(|(_, n)| *n == name).map(|(b, _)| *b)
}

/// The selected navmesh polygons.
pub fn selected(tools: &Tools) -> Vec<PolyRef> {
    if tools.mode != Mode::Navmesh {
        return Vec::new();
    }
    tools
        .helper_selection
        .iter()
        .filter(|k| k.group == group::POLYGON)
        .map(|k| PolyRef { navmesh: k.source, index: k.index })
        .collect()
}

fn keys(polys: &[PolyRef]) -> Vec<HelperKey> {
    polys.iter().map(|p| polygon_key(p.navmesh, p.index)).collect()
}

/// The selected navmesh vertices, when they're what's selected.
pub fn selected_vertices(tools: &Tools) -> Vec<VertexRef> {
    if tools.mode != Mode::Navmesh {
        return Vec::new();
    }
    let vertices = tools.helper_selection.iter().filter(|k| k.group == group::VERTEX);
    vertices.map(|k| VertexRef { navmesh: k.source, index: k.index }).collect()
}

/// The tool options bar in "Navmesh" with Select or Move: polygons or
/// vertices; then what's shown (Select), or moving: onto the ground,
/// following it, the snap (Move).
pub fn bar(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools, moving: bool) {
    let mut vertices = tools.navmesh_vertices;
    let what = [(false, icon::POLYGON, "Polygons"), (true, icon::DOTS_NINE, "Vertices")];
    if ui::segmented(ui, &mut vertices, &what) {
        tools.select_vertices(editor, vertices);
    }
    if moving {
        ui::divider(ui);
        let drop = ui::bar_button(ui, icon::ARROW_LINE_DOWN, "Put on the ground").on_hover_text(
            "Each vertex onto the collision nearest under or over it (within 5 m): the ground, the buildings, \
             the interiors and the objects around (End)",
        );
        if drop.clicked() {
            tools.drop_vertices(editor);
        }
        ui::switch_label(ui, &mut tools.navmesh_ground, "Follow the ground")
            .on_hover_text("Moved with the gizmo or the arrows, the vertices stay on the collision under them");
        ui::caption(ui, "Snap");
        crate::map::chrome::snap_move(ui, tools);
        return;
    }
    ui::divider(ui);
    show_ui(ui, tools, true);
}

/// What's drawn over the navmeshes, and "colour by flag" (with `colour`).
pub fn show_ui(ui: &mut egui::Ui, tools: &mut Tools, colour: bool) {
    use crate::map::helpers::navmesh::overlay;
    ui::caption(ui, "Show");
    let shown = [
        (overlay::EDGES, "Edges", "Every polygon's outline (white)"),
        (
            overlay::OPEN_EDGES,
            "Open edges",
            "Edges with nothing across, red: walls, the navmesh's edge, blocked areas. In cyan the \
             two-corner polygons that join the next cell",
        ),
        (overlay::NEIGHBOURS, "Neighbours", "Lines from the selected polygons to those across their edges (green)"),
        (overlay::LINKS, "Links", "Special links: ladders, jumps, climbs and drops between polygons (yellow)"),
    ];
    for (bit, name, tip) in shown {
        let on = if tools.navmesh_overlays & bit != 0 { ui::Chip::On } else { ui::Chip::Off };
        if ui::chip(ui, on, name, false).on_hover_text(tip).clicked() {
            tools.navmesh_overlays ^= bit;
        }
    }
    if !colour {
        return;
    }
    ui::divider(ui);
    ui::caption(ui, "Colour by").on_hover_text("Polygons with the flag in yellow, the others dark");
    let shown = match tools.navmesh_highlight {
        Some(b) => POLY_FLAG_NAMES.iter().find(|(v, _)| *v == b).map_or("?".into(), |(_, n)| pretty(n)),
        None => "None".into(),
    };
    ui::combo_sized(ui, "navmesh-highlight", shown, 130.0, |ui| {
        ui.selectable_value(&mut tools.navmesh_highlight, None, "None");
        for (_, names) in GROUPS {
            for n in names {
                if let Some(b) = bit(n) {
                    ui.selectable_value(&mut tools.navmesh_highlight, Some(b), pretty(n));
                }
            }
        }
    });
}

/// The banner of an edited navmesh.
const EDITED: &str =
    "A changed navmesh goes in the project, and replaces the game's when exported: RedM loads it when you connect.";

/// The selected vertices: where they are, and moving them. Returns false when
/// none are selected.
pub fn vertices_ui(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools, error: &mut Option<String>) -> bool {
    let vertices = selected_vertices(tools);
    if vertices.is_empty() {
        return false;
    }
    for v in &vertices {
        if let Err(e) = editor.open_navmesh(v.navmesh) {
            *error = Some(e);
            return true;
        }
    }
    let free = editor.movable_vertices(&vertices);
    let mut navmeshes: Vec<u32> = vertices.iter().map(|v| v.navmesh).collect();
    navmeshes.sort_unstable();
    navmeshes.dedup();
    let names: Vec<String> = navmeshes.iter().filter_map(|n| editor.navmesh(*n)).map(|d| d.file_name.clone()).collect();
    let edited = navmeshes.iter().any(|n| editor.navmesh(*n).is_some_and(|d| d.is_edited()));
    let title = match vertices.as_slice() {
        [one] => format!("Vertex {}", one.index),
        all => format!("{} vertices", all.len()),
    };
    ui::header(ui, icon::DOTS_NINE, &title, &format!("Navmesh {}", names.join(", ")), edited);
    ui.add_space(theme::SP_M);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(theme::SP_XS, theme::SP_XS);
        let tip = "Each vertex onto the collision nearest under or over it (within 5 m): the ground, the buildings, \
                   the interiors and the objects around (End)";
        if ui::action(ui, icon::ARROW_LINE_DOWN, "Put on the ground", tip).clicked() {
            tools.drop_vertices(editor);
        }
    });
    ui.add_space(theme::SP_S);

    let fixed = vertices.len() - free.len();
    if fixed > 0 {
        let text = match (fixed, vertices.len()) {
            (1, 1) => "On the cell's side: it stays, as the next cell joins this one there.".to_owned(),
            _ => format!("{fixed} on the cell's sides: they stay, as the next cells join this one there."),
        };
        ui::banner(ui, ui::Tone::Warn, icon::LOCK_SIMPLE, &text, None);
    }
    if edited {
        ui::banner(ui, ui::Tone::Info, icon::INFO, EDITED, None);
    }

    ui::section(ui, "navmesh-vertex-transform", "Transform", "", true, false, |ui| {
        let [one] = vertices.as_slice() else {
            note(ui, "Move them together with the gizmo (Q), the arrows and Page Up / Down.");
            return;
        };
        let Some(p) = editor.navmesh_vertex(*one) else { return };
        // A number dragged shows as the gizmo's drag, and is one step.
        let to = tools.navmesh_number.filter(|(v, _)| v == one).map_or(p, |(_, p)| p);
        let mut pos = to.to_array();
        let xyz = [("X", theme::AXIS_X), ("Y", theme::AXIS_Y), ("Z", theme::AXIS_Z)];
        let mut edit = ui::AxesEdit::default();
        let prop = ui::Prop::new("Position", "").tip("Where it is, in metres");
        ui.add_enabled_ui(!free.is_empty(), |ui| {
            ui::prop(ui, prop, |ui| edit = ui::axes_edit(ui, &mut pos, &[false; 3], &xyz, 0.01, 3));
        });
        let to = glam::Vec3::from(pos);
        if edit.changed.is_some() {
            tools.navmesh_number = Some((*one, to));
            tools.navmesh_moving = editor.preview_vertices(&[(*one, to)]);
        }
        if edit.released && tools.navmesh_number.take().is_some() {
            tools.move_vertices(editor, "Move navmesh", &[(*one, to)]);
        }
    });
    note(
        ui,
        "The polygons around go along, with the special links on them, and stop where one would fold over or turn \
         concave: the game's paths need them convex.",
    );
    true
}

/// Nothing selected in "Navmesh" mode.
pub fn nothing_ui(ui: &mut egui::Ui, tools: &Tools) {
    let (what, glyph) = if tools.navmesh_vertices { ("vertex", icon::DOTS_NINE) } else { ("polygon", icon::POLYGON) };
    ui::empty(
        ui,
        glyph,
        "Nothing selected",
        &format!("Click a navmesh {what} to select it: Ctrl adds, Shift+drag paints, Ctrl+drag draws a box."),
    );
}

/// The Make tool's bar: "Make from collisions" for the box around the
/// selected polygons, its settings; Apply or Cancel once it's shown.
pub fn make_bar(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    if tools.navmesh_preview.is_some() {
        ui.label(RichText::new("Made, and shown in place of the navmesh there").color(theme::SOFT));
        if ui::primary(ui, icon::CHECK, "Apply").on_hover_text("Put it in the navmeshes (one undo step)").clicked()
            && let Err(e) = apply_preview(editor, tools)
        {
            tools.fail(e);
        }
        if ui::secondary(ui, icon::X, "Cancel").on_hover_text("Drop it: the navmesh stays as it was").clicked() {
            cancel_preview(tools);
        }
        return;
    }
    let polys = selected(tools);
    let tip = "Make the navmesh of the box around the selected polygons (2 m wider) again, from the collisions \
               there: the ground, the buildings, the interiors and the models of the objects around (doors \
               and gates left out). The polygons around are cut to fit and joined to it, special links follow, \
               and the flags the collision doesn't say (pavement, road...) come from the polygons that were \
               there. The box may cross navmesh cells: each gets its part. It's shown first, to apply or drop. \
               For a custom interior or a new building: select the ground around it first.";
    let make = ui
        .add_enabled_ui(!polys.is_empty(), |ui| ui::primary(ui, icon::MAGIC_WAND, "Make from collisions"))
        .inner
        .on_hover_text(tip)
        .on_disabled_hover_text("Select the polygons around the place first");
    if make.clicked()
        && let Err(e) = make_from_collisions(editor, tools, &polys)
    {
        tools.fail(e);
    }
    ui::divider(ui);
    let s = &mut tools.navgen;
    ui::bar_number(ui, "From walls", &mut s.agent_radius, 0.1..=1.5, "m", "How far from walls the navmesh stays");
    ui::bar_number(ui, "Headroom", &mut s.agent_height, 0.5..=4.0, "m", "The height a ped needs over it");
    ui::bar_number(ui, "Step", &mut s.max_climb, 0.0..=2.0, "m", "The highest step peds walk up");
    ui::bar_number(ui, "Slope", &mut s.max_slope, 10.0..=80.0, "°", "The steepest ground peds walk on");
    ui::bar_number(ui, "Detail", &mut s.cell_size, 0.05..=0.5, "m", "The voxels' size: smaller is finer and slower");
    if ui::bar_button(ui, "", "As the game")
        .on_hover_text("The settings that came closest to the game's navmeshes (#6)")
        .clicked()
    {
        *s = Default::default();
    }
}

/// Makes the navmesh of the box around the polygons from the collisions, and
/// shows it (not applied yet).
fn make_from_collisions(editor: &mut Editor, tools: &mut Tools, polys: &[PolyRef]) -> Result<(), String> {
    use rf_editor::navgen::stitch::Region;
    let corners: Vec<glam::Vec3> = polys.iter().filter_map(|p| editor.navmesh_polygon_corners(*p)).flatten().collect();
    if corners.is_empty() {
        return Ok(());
    }
    let (lo, hi) = corners.iter().fold((glam::Vec3::MAX, glam::Vec3::MIN), |(l, h), c| (l.min(*c), h.max(*c)));
    let region = Region {
        min: lo.truncate() - glam::Vec2::splat(2.0),
        max: hi.truncate() + glam::Vec2::splat(2.0),
        z_min: lo.z - 3.0,
        z_max: hi.z + 12.0,
    };
    let made = editor.make_navmesh(region, &tools.navgen)?;
    // The polygons shown are the preview's, numbered anew.
    let names: Vec<u32> = made.names().collect();
    tools.helper_selection.retain(|k| !names.contains(&k.source));
    tools.navmesh_preview = Some(made);
    Ok(())
}

/// Puts the navmesh made from collisions in, and selects its polygons.
fn apply_preview(editor: &mut Editor, tools: &mut Tools) -> Result<(), String> {
    let Some(made) = tools.navmesh_preview.take() else { return Ok(()) };
    let region = made.region;
    let g = editor.apply_made_navmesh(made)?;
    tools.say(format!("{}: {} polygons made", g.navmeshes.join(", "), g.stitched.added));
    // The polygons made, selected, to make again or edit.
    let mut found = Vec::new();
    for name in &g.navmeshes {
        let n = rf_formats::hash::joaat(name);
        for index in 0..editor.navmesh_polygon_count(n) {
            let r = PolyRef { navmesh: n, index: index as u32 };
            let Some(c) = editor.navmesh_polygon_corners(r) else { continue };
            if c.len() < 3 {
                continue;
            }
            let m = c.iter().sum::<glam::Vec3>() / c.len() as f32;
            if m.x > region.min.x && m.x < region.max.x && m.y > region.min.y && m.y < region.max.y {
                found.push(r);
            }
        }
    }
    tools.helper_selection = keys(&found);
    Ok(())
}

/// Drops the navmesh made from collisions: the navmesh stays as it was.
fn cancel_preview(tools: &mut Tools) {
    if let Some(made) = tools.navmesh_preview.take() {
        let names: Vec<u32> = made.names().collect();
        tools.helper_selection.retain(|k| !names.contains(&k.source));
    }
}

/// Navmesh made from collisions and shown, not applied yet: what it does, and
/// Apply or Cancel.
pub fn preview_ui(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools, error: &mut Option<String>) {
    let Some(made) = &tools.navmesh_preview else { return };
    let g = &made.generated;
    let s = &g.stitched;
    let r = &made.region;
    let mut rows = vec![
        ("Navmeshes", g.navmeshes.join(", ")),
        ("Box", format!("{:.1}, {:.1} to {:.1}, {:.1}", r.min.x, r.min.y, r.max.x, r.max.y)),
        ("Collision", format!("{} triangles", g.triangles)),
        ("Polygons", format!("{} made, {} removed, {} cut to fit", s.added, s.removed, s.pieces)),
    ];
    if s.borders > 0 {
        rows.push(("Cell borders", format!("{} border polygons made again", s.borders)));
    }
    rows.push(("Special links", format!("{} moved", s.links_moved + g.neighbour_links)));
    let lost = s.links_dropped + g.neighbour_links_lost;
    let empty_cells = g.cells_without_navmesh.join(", ");

    ui::header(ui, icon::MAGIC_WAND, "Navmesh made from collisions", "Not applied yet: shown in place of the navmesh there", false);
    ui.add_space(theme::SP_M);
    let (mut apply, mut cancel) = (false, false);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(theme::SP_XS, theme::SP_XS);
        apply = ui::action_primary(ui, icon::CHECK, "Apply", "Put it in the navmeshes (one undo step)").clicked();
        cancel = ui::action(ui, icon::X, "Cancel", "Drop it: the navmesh stays as it was").clicked();
    });
    ui.add_space(theme::SP_S);
    if lost > 0 {
        let text = format!("{lost} special links found no polygon at their end any more.");
        ui::banner(ui, ui::Tone::Warn, icon::WARNING, &text, None);
    }
    if !empty_cells.is_empty() {
        let text = format!("No navmesh in {empty_cells}: nothing made there.");
        ui::banner(ui, ui::Tone::Warn, icon::WARNING, &text, None);
    }
    ui::section(ui, "navmesh-preview-details", "Details", "", true, false, |ui| {
        for (k, v) in &rows {
            ui::prop(ui, ui::Prop::new(k, ""), |ui| ui::value(ui, v, false));
        }
    });
    if apply {
        *error = apply_preview(editor, tools).err();
    }
    if cancel {
        cancel_preview(tools);
        *error = None;
    }
}

/// A number of the selected polygons (audio, water depth) being dragged:
/// which, and its value.
fn pending_id() -> egui::Id {
    egui::Id::new("navmesh-value-pending")
}

/// A number of the selected polygons as a row, "—" when they differ: the
/// value to set them all to when it's let go.
fn value_row(ui: &mut egui::Ui, prop: ui::Prop, values: &[u8], max: u8, which: u8) -> Option<u8> {
    let first = values.first().copied().unwrap_or(0);
    let mixed = values.iter().any(|x| *x != first);
    let pending: Option<(u8, f64)> = ui.data(|d| d.get_temp(pending_id())).filter(|(w, _)| *w == which);
    let mut x = pending.map_or(first as f64, |(_, v)| v);
    let mut out = None;
    ui::prop(ui, prop, |ui| {
        let r = ui::number_edit(ui, &mut x, mixed && pending.is_none(), 0.05, 0, "");
        let x = x.round().clamp(0.0, max as f64);
        if r.changed() {
            ui.data_mut(|d| d.insert_temp(pending_id(), (which, x)));
        }
        if (r.drag_stopped() || (r.changed() && !r.dragged()) || r.lost_focus())
            && let Some((w, v)) = ui.data_mut(|d| d.remove_temp::<(u8, f64)>(pending_id()))
            && w == which
        {
            out = Some(v as u8);
        }
    });
    out
}

/// A dim line of text in the Inspector.
fn note(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(theme::SIZE - 1.0).color(theme::WEAK)).wrap());
}

/// The selected polygons' properties. Returns false when none are selected.
pub fn ui(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    tools: &mut Tools,
    filter: &mut String,
    error: &mut Option<String>,
) -> bool {
    let polys = selected(tools);
    if polys.is_empty() {
        return false;
    }
    let mut navmeshes: Vec<u32> = polys.iter().map(|p| p.navmesh).collect();
    navmeshes.sort_unstable();
    navmeshes.dedup();
    for n in &navmeshes {
        if let Err(e) = editor.open_navmesh(*n) {
            *error = Some(e);
            return true;
        }
    }
    let current: Vec<NavmeshPolygon> = polys.iter().filter_map(|r| editor.navmesh_polygon(*r)).collect();
    let names: Vec<String> = navmeshes.iter().filter_map(|n| editor.navmesh(*n)).map(|d| d.file_name.clone()).collect();
    let edited = navmeshes.iter().any(|n| editor.navmesh(*n).is_some_and(|d| d.is_edited()));
    let title = match polys.as_slice() {
        [one] => format!("Polygon {}", one.index),
        all => format!("{} polygons", all.len()),
    };
    ui::header(ui, icon::POLYGON, &title, &format!("Navmesh {}", names.join(", ")), edited);
    ui.add_space(theme::SP_M);

    // The actions.
    let all = |flag: u64| current.iter().all(|p| p.flags() & flag != 0);
    let on_all = current.iter().fold(u64::MAX, |m, p| m & p.flags());
    let can_restore = navmeshes.iter().all(|n| editor.navmesh(*n).is_some_and(|d| d.can_unblock()));
    let (mut block, mut restore, mut delete, mut grow, mut clear) = (false, false, false, false, false);
    let mut same = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(theme::SP_XS, theme::SP_XS);
        block = ui::action(
            ui,
            icon::PROHIBIT,
            "Block",
            "Cut every edge and special link (climb, drop, jump) between these polygons and the rest, and switch \
             them off for peds: no path goes in or out (peds, horses, scripted walks). For the ground under a new \
             building.",
        )
        .clicked();
        restore = ui
            .add_enabled_ui(can_restore, |ui| {
                let tip = "Put back the game's edges and special links around these polygons, and their flag";
                ui::action(ui, icon::ARROW_COUNTER_CLOCKWISE, "Restore", tip)
            })
            .inner
            .on_disabled_hover_text("The game has no navmesh laid out as this one to take the edges from")
            .clicked();
        delete = ui::action(ui, icon::TRASH, "", "Take these polygons away: nothing walks there any more (Delete)")
            .clicked();
        ui::divider(ui);
        grow = ui::action(ui, icon::ARROWS_OUT, "Grow", "Add the polygons around the selection").clicked();
        let flags: Vec<(u64, &str)> =
            POLY_FLAG_NAMES.iter().filter(|(b, _)| on_all & b != 0).map(|(b, n)| (*b, *n)).collect();
        let r = ui
            .add_enabled_ui(!flags.is_empty(), |ui| {
                ui::action(ui, icon::SELECTION_PLUS, "Same flag", "Select every polygon of these navmeshes with a flag")
            })
            .inner
            .on_disabled_hover_text("No flag is on for all the selected polygons");
        egui::Popup::menu(&r).show(|ui| {
            for (b, n) in &flags {
                if ui::menu_item(ui, true, &pretty(n), "").on_hover_text(tip(n)).clicked() {
                    same = Some(*b);
                    ui.close();
                }
            }
        });
        clear = ui::action(ui, icon::X, "", "Select nothing (Esc)").clicked();
    });
    ui.add_space(theme::SP_S);
    if block {
        match editor.block_polygons(&polys) {
            Ok(b) if b == Default::default() && all(poly_flags::SWITCHED_OFF_FOR_PEDS) => {
                *error = Some("Already blocked".into())
            }
            Ok(_) => *error = None,
            Err(e) => *error = Some(e),
        }
    }
    if restore {
        match editor.unblock_polygons(&polys) {
            Ok(_) => *error = None,
            Err(e) => *error = Some(e),
        }
    }
    if delete {
        tools.delete(editor);
        return true;
    }
    if grow {
        let more = editor.navmesh_neighbours(&polys);
        tools.helper_selection.extend(keys(&more));
    }
    if let Some(flag) = same {
        let found: Vec<PolyRef> = navmeshes.iter().flat_map(|n| editor.navmesh_polygons_with(*n, flag)).collect();
        tools.helper_selection = keys(&found);
    }
    if clear {
        tools.helper_selection.clear();
        return true;
    }

    // What to know, and the filter.
    if edited {
        ui::banner(ui, ui::Tone::Info, icon::INFO, EDITED, None);
    }
    ui.add_space(theme::SP_XS);
    ui::search(ui, filter, "Filter the fields");
    ui.add_space(theme::SP_S);
    let filter = filter.trim().to_owned();
    let filtering = !filter.is_empty();

    // Audio and water depth.
    let audio_prop = ui::Prop::new("Audio", "").tip("The sound of footsteps on it (0-15)");
    let water_prop =
        ui::Prop::new("Water depth", "").tip("How deep the water is, for polygons with the Water flag (0-7)");
    let (mut audio, mut water) = (None, None);
    if audio_prop.matches(&filter) || water_prop.matches(&filter) {
        ui::section(ui, "navmesh-polygon", "Polygon", "", true, filtering, |ui| {
            if audio_prop.matches(&filter) {
                let values: Vec<u8> = current.iter().map(|p| p.audio_properties()).collect();
                audio = value_row(ui, audio_prop, &values, 15, 0);
            }
            if water_prop.matches(&filter) {
                let values: Vec<u8> = current.iter().map(|p| p.water_depth()).collect();
                water = value_row(ui, water_prop, &values, 7, 1);
            }
        });
    }
    if (audio.is_some() || water.is_some())
        && let Err(e) = editor.set_polygon_values(&polys, audio, water)
    {
        *error = Some(e);
    }

    // The flags.
    let (mut set, mut clear) = (0u64, 0u64);
    let mut chips = |ui: &mut egui::Ui, title: &str, names: &[&str], read_only: bool, why: &str| {
        let in_group = title.to_lowercase().contains(&filter.to_lowercase());
        let shown: Vec<&str> = names
            .iter()
            .copied()
            .filter(|n| in_group || ui::Prop::new(&pretty(n), n).matches(&filter))
            .collect();
        if shown.is_empty() {
            return;
        }
        ui::chip_group(ui, title, |ui| {
            for name in shown {
                let Some(b) = bit(name) else { continue };
                let on = current.iter().filter(|p| p.flags() & b != 0).count();
                let state = ui::Chip::of(on == current.len() && on > 0, on > 0);
                // The unknown ones by the XML's name: there's nothing better to call them.
                let label = if title == "Unknown flags" { name.to_owned() } else { pretty(name) };
                let r = ui::chip(ui, state, &label, read_only);
                let text = match (tip(name), why) {
                    ("", "") => String::new(),
                    ("", w) => w.to_owned(),
                    (t, "") => t.to_owned(),
                    (t, w) => format!("{t}. {w}"),
                };
                let r = if text.is_empty() { r } else { r.on_hover_text(text) };
                if r.clicked() && !read_only {
                    if state == ui::Chip::On {
                        clear |= b;
                    } else {
                        set |= b;
                    }
                }
            }
        });
        ui.add_space(theme::SP_XS);
    };
    ui::section(ui, "navmesh-flags", "Flags", "", true, filtering, |ui| {
        for (title, names) in GROUPS {
            let layout = title == "Layout";
            chips(ui, title, names, layout, if layout { "Set by the game's tools from the polygon's shape" } else { "" });
        }
    });
    ui::section(ui, "navmesh-advanced", "Advanced", "", false, filtering, |ui| {
        let known: Vec<&str> = GROUPS.iter().flat_map(|(_, n)| n.iter().copied()).collect();
        let unknown: Vec<&str> = POLY_FLAG_NAMES.iter().map(|(_, n)| *n).filter(|n| !known.contains(n)).collect();
        chips(ui, "Unknown flags", &unknown, false, "What it does isn't known");
        if let Some(last) = current.last() {
            let raw = ui::Prop::new("Flags (raw)", "").tip("The last polygon's flags, as a number");
            if raw.matches(&filter) {
                ui::prop(ui, raw, |ui| ui::value(ui, &format!("0x{:016X}", last.flags()), true));
            }
        }
    });
    if (set | clear) != 0
        && let Err(e) = editor.set_polygon_flags(&polys, set, clear)
    {
        *error = Some(e);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(pretty("SwitchedOffForPeds"), "Switched off for peds");
        assert_eq!(pretty("ZeroAreaStitchPolyDLC"), "Zero area stitch poly DLC");
        assert_eq!(pretty("DangerKeepAway1"), "Danger keep away 1");
        assert_eq!(pretty("Shelter4"), "Shelter 4");
        assert_eq!(pretty("Road"), "Road");
    }

    #[test]
    fn every_grouped_flag_is_a_flag() {
        for (_, names) in GROUPS {
            for n in names {
                assert!(bit(n).is_some(), "{n}");
            }
        }
    }
}
