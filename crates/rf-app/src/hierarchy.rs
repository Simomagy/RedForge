//! The Hierarchy pane: the objects of the ymap (or the interior) the
//! selection is in, or of a ymap picked in the Project pane until the
//! selection changes, as the C# RedForge shows them: grouped (a ymap's by LOD
//! level, an interior's by room and entity set), searchable, each with an eye
//! that hides it in the map view. An object selected on the map is scrolled
//! to; Shift selects a range, and a right click has what's done to objects.
//! An interior's objects are dragged onto a room (its header, or an object in
//! it) to put them in it.

use std::collections::HashSet;

use eframe::egui::{self, RichText};
use rf_editor::{Editor, EntityId, lod};
use rf_formats::formats::databag::{DataBag, Value};

use crate::map::tools::Tools;
use crate::theme::{self, icon};

/// A row: a group's header, or an object.
#[derive(Clone)]
enum Row {
    /// `room`: the interior's room this is, by its place among them.
    Group { name: String, count: usize, room: Option<usize> },
    /// `room`: the room of its group; `drag`: whether it can be dragged to another.
    Object { id: EntityId, name: String, index: u32, group: String, room: Option<usize>, drag: bool },
}

/// Interior entities being dragged onto a room.
struct RoomDrag(Vec<EntityId>);

/// What the rows were made from, to make them again only when it changes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Source {
    node: u32,
    /// The interior instance, when showing an interior.
    interior: Option<u32>,
    /// The data's address: it changes with every edit.
    data: usize,
}

#[derive(Default)]
pub struct Hierarchy {
    source: Option<Source>,
    title: String,
    objects: Vec<Row>,
    filter: String,
    collapsed: HashSet<String>,
    /// A ymap picked in the Project pane, and the selection's last object
    /// then: it's shown until that changes.
    picked: Option<(u32, Option<EntityId>)>,
    /// The selection's last object as last scrolled to.
    followed: Option<EntityId>,
    /// Where a Shift click's range starts.
    anchor: Option<EntityId>,
}

fn lod_group(lod_level: i64) -> &'static str {
    match lod_level {
        0 => "HD",
        1 => "LOD",
        2 => "SLOD1",
        3 => "SLOD2",
        4 => "SLOD3",
        6 => "SLOD4",
        _ => "Objects",
    }
}

/// The interiors the selection can move into, nearest first: the ones placed
/// in the project's ymaps, and the game's drawn around.
pub(crate) fn move_into_interior_menu(ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
    let selection = editor.selection().to_vec();
    let places: Vec<glam::Vec3> = selection.iter().filter_map(|id| editor.placement(*id)).map(|p| p.position).collect();
    if places.is_empty() {
        return;
    }
    let centre = places.iter().fold(glam::Vec3::ZERO, |a, p| a + *p) / places.len() as f32;
    let interiors = editor.interiors_around(centre);
    if interiors.is_empty() {
        ui.label(RichText::new("No interior around: place one, or go near one").weak());
        return;
    }
    for (instance, name, distance) in interiors.into_iter().take(15) {
        // (the one it's all in already)
        let here = selection
            .iter()
            .all(|s| s.interior_entity != u32::MAX && s.node == instance.node && s.entity == instance.entity);
        let button = egui::Button::new(format!("{} {name}", icon::HOUSE)).shortcut_text(format!("{distance:.0} m"));
        let tip = "Into its rooms where it is, out of its ymap; every placed copy of the interior gets it";
        if ui.add_enabled(!here, button).on_hover_text(tip).clicked() {
            tools.move_into_interior(editor, instance);
            ui.close();
        }
    }
}

fn u32s(bag: &DataBag, name: &str) -> Vec<u32> {
    match bag.object(name) {
        Some(Value::U32s(v) | Value::Hashes(v)) => v.clone(),
        _ => Vec::new(),
    }
}

impl Hierarchy {
    /// Shows a ymap's objects (by name hash), until the selection changes.
    pub fn show_map(&mut self, node: u32, editor: &Editor) {
        self.picked = Some((node, editor.selection().last().copied()));
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, editor: &mut Editor, tools: &mut Tools) {
        let last = editor.selection().last().copied();
        if self.picked.is_some_and(|(node, at)| at != last || editor.map(node).is_none()) {
            self.picked = None;
        }
        let shown = match (self.picked, last) {
            (Some((node, _)), _) => EntityId { node, entity: 0, interior_entity: u32::MAX },
            (None, Some(id)) => id,
            (None, None) => {
                ui.label(RichText::new("Select an object on the map, or a ymap in the project").weak());
                self.source = None;
                return;
            }
        };
        self.refresh(editor, shown);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.title).strong());
            if ui.small_button("Show all").on_hover_text("Show the hidden objects again").clicked() {
                editor.world.show_all();
            }
        });
        ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Search objects"));
        let filter = self.filter.trim().to_lowercase();

        // The rows to show: groups, and the objects of the open ones (all when searching).
        let mut rows: Vec<Row> = Vec::new();
        let mut i = 0;
        while i < self.objects.len() {
            let Row::Group { name, room, .. } = &self.objects[i] else {
                i += 1;
                continue;
            };
            let (group, room) = (name.clone(), *room);
            let members: Vec<&Row> = self.objects[i + 1..]
                .iter()
                .take_while(|r| matches!(r, Row::Object { .. }))
                .filter(|r| match r {
                    Row::Object { name, .. } => filter.is_empty() || name.contains(&filter),
                    _ => false,
                })
                .collect();
            let count = self.objects[i + 1..].iter().take_while(|r| matches!(r, Row::Object { .. })).count();
            // (a room with nothing in it is still somewhere to drag to)
            if !members.is_empty() || (room.is_some() && filter.is_empty()) {
                rows.push(Row::Group { name: group.clone(), count: members.len(), room });
                if !self.collapsed.contains(&group) || !filter.is_empty() {
                    rows.extend(members.into_iter().cloned());
                }
            }
            i += 1 + count;
        }

        let row_height = theme::ROW;
        let step = row_height + ui.spacing().item_spacing.y;
        let selection: HashSet<EntityId> = editor.selection().iter().copied().collect();
        // Selected elsewhere (the map): its group opens, and it's scrolled to.
        let mut scroll = egui::ScrollArea::vertical().auto_shrink([false; 2]);
        if last != self.followed {
            self.followed = last;
            let group = self.objects.iter().find_map(|r| match r {
                Row::Object { id, group, .. } if Some(*id) == last => Some(group.clone()),
                _ => None,
            });
            if let Some(g) = group
                && self.collapsed.remove(&g)
            {
                // The rows change with it: next frame.
                self.followed = None;
            } else if let Some(at) = rows.iter().position(|r| matches!(r, Row::Object { id, .. } if Some(*id) == last))
            {
                let shown = ui.available_height();
                scroll = scroll.vertical_scroll_offset((at as f32 * step - shown * 0.4).max(0.0));
            }
        }
        let order: Vec<EntityId> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Object { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        let mut dropped: Option<(Vec<EntityId>, usize)> = None;
        // A row something is dragged over, or dropped on, when it's a room's.
        let mut target = |ui: &egui::Ui, r: &egui::Response, room: Option<usize>| {
            let Some(room) = room else { return };
            if r.dnd_hover_payload::<RoomDrag>().is_some() {
                let stroke = egui::Stroke::new(1.5, theme::ACCENT);
                ui.painter().rect_stroke(r.rect, theme::R_CONTROL, stroke, egui::StrokeKind::Inside);
            }
            if let Some(drag) = r.dnd_release_payload::<RoomDrag>() {
                dropped = Some((drag.0.clone(), room));
            }
        };
        scroll.show_rows(ui, row_height, rows.len(), |ui, range| {
            for row in &rows[range] {
                match row {
                    Row::Group { name, count, room } => {
                        let open = !self.collapsed.contains(name);
                        let header = theme::section(ui, open, icon::STACK, name, *count);
                        if header.clicked() {
                            if open {
                                self.collapsed.insert(name.clone());
                            } else {
                                self.collapsed.remove(name);
                            }
                        }
                        target(ui, &header, *room);
                    }
                    Row::Object { id, name, index, room, drag, .. } => {
                        ui.horizontal(|ui| {
                            let hidden = editor.world.is_hidden(*id);
                            let (eye, tip) = if hidden { (icon::EYE_SLASH, "Show") } else { (icon::EYE, "Hide") };
                            let eye = egui::Button::new(RichText::new(eye).color(theme::WEAK)).frame(false);
                            if ui.add(eye).on_hover_text(tip).clicked() {
                                editor.world.set_hidden(*id, !hidden);
                            }
                            let note = if hidden { format!("#{index}  hidden") } else { format!("#{index}") };
                            // (an interior's object is dragged to a room; a drag-only widget over the
                            // row would take its clicks away, so the row itself senses both)
                            let sense = if *drag { egui::Sense::click_and_drag() } else { egui::Sense::click() };
                            let r = theme::row_sensing(ui, sense, selection.contains(id), icon::CUBE, name, &note);
                            if *drag && r.drag_started() {
                                // The whole selection when it's part of it (what of it is in this interior).
                                let here = |s: &&EntityId| {
                                    s.node == id.node && s.entity == id.entity && s.interior_entity != u32::MAX
                                };
                                let ids: Vec<EntityId> = if selection.contains(id) {
                                    editor.selection().iter().filter(here).copied().collect()
                                } else {
                                    vec![*id]
                                };
                                egui::DragAndDrop::set_payload(ui.ctx(), RoomDrag(ids));
                            }
                            target(ui, &r, *room);
                            if r.clicked() {
                                let (command, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                                let from = self.anchor.and_then(|a| order.iter().position(|o| *o == a));
                                let to = order.iter().position(|o| o == id);
                                match (shift, from, to) {
                                    (true, Some(a), Some(b)) => {
                                        editor.select(order[a.min(b)..=a.max(b)].to_vec());
                                    }
                                    _ if command => editor.toggle(*id),
                                    _ => editor.select(vec![*id]),
                                }
                                if !shift {
                                    self.anchor = Some(*id);
                                }
                                self.followed = editor.selection().last().copied();
                            }
                            if r.double_clicked() {
                                tools.focus = true;
                            }
                            r.context_menu(|ui| {
                                if !selection.contains(id) {
                                    editor.select(vec![*id]);
                                    self.followed = Some(*id);
                                }
                                if ui.button("Look at it").on_hover_text("Home").clicked() {
                                    tools.focus = true;
                                    ui.close();
                                }
                                let label = if hidden { "Show" } else { "Hide" };
                                if ui.button(label).clicked() {
                                    for s in editor.selection().to_vec() {
                                        editor.world.set_hidden(s, !hidden);
                                    }
                                    ui.close();
                                }
                                ui.separator();
                                if ui.add(egui::Button::new("Duplicate").shortcut_text("Ctrl+D")).clicked() {
                                    tools.duplicate(editor);
                                    ui.close();
                                }
                                if ui.add(egui::Button::new("Delete").shortcut_text("Del")).clicked() {
                                    tools.delete(editor);
                                    ui.close();
                                }
                                ui.menu_button("Move into interior", |ui| move_into_interior_menu(ui, editor, tools));
                                ui.separator();
                                if ui.add(egui::Button::new("Edit in Blender").shortcut_text("Ctrl+B")).clicked() {
                                    tools.blender = true;
                                    ui.close();
                                }
                                if ui.button("Export the models…").clicked() {
                                    tools.export_selection = true;
                                    ui.close();
                                }
                            });
                        });
                    }
                }
            }
        });
        // What's dragged, by the pointer.
        if let Some(drag) = egui::DragAndDrop::payload::<RoomDrag>(ui.ctx())
            && let Some(at) = ui.ctx().pointer_interact_pos()
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("hierarchy room drag"));
            let text = match drag.0.len() {
                1 => "1 object: drop it on a room".to_owned(),
                n => format!("{n} objects: drop them on a room"),
            };
            let font = egui::FontId::proportional(theme::SIZE - 1.0);
            let at = at + egui::vec2(14.0, 10.0);
            ui.ctx().layer_painter(layer).text(at, egui::Align2::LEFT_TOP, text, font, theme::TEXT);
        }
        if let Some((ids, room)) = dropped {
            editor.set_room(&ids, room);
        }
    }

    /// Makes the rows again when the selection's ymap or interior, or its
    /// data, changed.
    fn refresh(&mut self, editor: &Editor, id: EntityId) {
        let hashes = editor.hashes();
        let in_interior = id.interior_entity != u32::MAX;
        let mlo = editor.interior_archetype(id).filter(|_| in_interior);
        let Some(map) = editor.map(id.node) else { return };
        let data = match mlo {
            Some(m) => m as *const DataBag as usize,
            None => std::sync::Arc::as_ptr(&map.root) as usize,
        };
        let source = Source { node: id.node, interior: in_interior.then_some(id.entity), data };
        if self.source == Some(source) {
            return;
        }
        self.source = Some(source);
        let mut objects: Vec<Row> = Vec::new();
        // An interior's rooms, by name: each is a group, with or without objects.
        let mut rooms: Vec<String> = Vec::new();
        match mlo {
            Some(mlo) => {
                let instance = lod::entities(&map.root).get(id.entity as usize).and_then(Option::as_ref);
                let name = instance.map(|d| hashes.name(d.hash("archetypeName"))).unwrap_or_default();
                self.title = format!("Interior: {name}");
                rooms = rf_editor::interior::room_names(mlo);
                // Plain entities by the room they're attached to.
                let mut room_of: Vec<Option<String>> = vec![None; lod::entities(mlo).len()];
                for room in mlo.bags("rooms").unwrap_or_default().iter().flatten() {
                    let room_name = room.string("name").unwrap_or_default().to_owned();
                    for i in u32s(room, "attachedObjects") {
                        if let Some(slot) = room_of.get_mut(i as usize) {
                            slot.get_or_insert_with(|| room_name.clone());
                        }
                    }
                }
                let mut k = 0u32;
                for (i, e) in lod::entities(mlo).iter().enumerate() {
                    let group = room_of[i].clone().unwrap_or_else(|| "Objects".into());
                    if let Some(e) = e {
                        let id = EntityId { interior_entity: k, ..id };
                        let name = hashes.name(e.hash("archetypeName"));
                        objects.push(Row::Object { id, name, index: k, group, room: None, drag: true });
                    }
                    k += 1;
                }
                for set in mlo.bags("entitySets").unwrap_or_default().iter().flatten() {
                    let group = format!("Set: {}", hashes.name(set.hash("name")));
                    for e in lod::entities(set) {
                        if let Some(e) = e {
                            let id = EntityId { interior_entity: k, ..id };
                            let name = hashes.name(e.hash("archetypeName"));
                            let group = group.clone();
                            objects.push(Row::Object { id, name, index: k, group, room: None, drag: false });
                        }
                        k += 1;
                    }
                }
            }
            None => {
                self.title = format!("{}.ymap", map.file_name);
                for (i, e) in lod::entities(&map.root).iter().enumerate() {
                    let Some(e) = e else { continue };
                    let group = if rf_editor::placement::is_mlo_instance(e) {
                        "Interiors".to_owned()
                    } else {
                        lod_group(e.enum_value("lodLevel")).to_owned()
                    };
                    let id = EntityId { node: id.node, entity: i as u32, interior_entity: u32::MAX };
                    objects.push(Row::Object {
                        id,
                        name: hashes.name(e.hash("archetypeName")),
                        index: i as u32,
                        group,
                        room: None,
                        drag: false,
                    });
                }
            }
        }
        // Grouped: "Objects" first, then by name; each group's header before its rows.
        let mut groups: Vec<String> = Vec::new();
        for r in &objects {
            if let Row::Object { group, .. } = r
                && !groups.contains(group)
            {
                groups.push(group.clone());
            }
        }
        for room in &rooms {
            if !groups.contains(room) {
                groups.push(room.clone());
            }
        }
        groups.sort_by_key(|g| (g != "Objects", g.to_lowercase()));
        self.objects.clear();
        for g in groups {
            let room = rooms.iter().position(|r| *r == g);
            let members: Vec<Row> = objects
                .iter()
                .filter(|r| matches!(r, Row::Object { group, .. } if *group == g))
                .map(|r| match r {
                    Row::Object { id, name, index, group, drag, .. } => Row::Object {
                        id: *id,
                        name: name.to_lowercase(),
                        index: *index,
                        group: group.clone(),
                        room,
                        drag: *drag,
                    },
                    other => other.clone(),
                })
                .collect();
            self.objects.push(Row::Group { name: g, count: members.len(), room });
            self.objects.extend(members);
        }
    }
}
