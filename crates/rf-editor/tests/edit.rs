//! Editing a real RDR2 install's map. These only run when `REDFORGE_GAME_DIR`
//! points at the game folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec3;
use rf_editor::{Editor, EntityId, Placement, lod};
use rf_formats::formats::meta::Meta;
use rf_formats::hash::HashIndex;
use rf_formats::rpf8::{Rpf8FileSystem, Rpf8Keys};
use rf_game::GameData;

fn editor() -> Option<Editor> {
    let dir = PathBuf::from(std::env::var_os("REDFORGE_GAME_DIR")?);
    let strings = HashIndex::new();
    strings.load_file(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rdr2/strings.txt")).unwrap();
    let fs = Rpf8FileSystem::open(&dir, Rpf8Keys::from_game_folder(&dir).unwrap(), &strings).unwrap();
    let gd = Arc::new(GameData::load(&fs, &strings));
    Some(Editor::new(Arc::new(fs), Arc::new(strings), gd))
}

fn settle(ed: &mut Editor, p: [f32; 3]) {
    let start = Instant::now();
    loop {
        ed.world.update(p, 12.0);
        if ed.world.stats().nodes_loading == 0 {
            ed.world.update(p, 12.0);
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "still loading");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn position(ed: &Editor, id: EntityId) -> Vec3 {
    let t = ed.world.entity(id).unwrap().transform;
    Vec3::new(t[12], t[13], t[14])
}

#[test]
fn move_delete_place_and_undo() {
    let Some(mut ed) = editor() else { return };
    let val = ed.world.places().into_iter().find(|(n, _)| n == "Valentine").unwrap().1;
    settle(&mut ed, val);

    // An HD entity whose LOD parent is in the parent map.
    let ids: Vec<EntityId> = ed.world.visible().iter().map(|e| e.id).collect();
    let id = ids
        .into_iter()
        .find(|id| {
            id.interior_entity == u32::MAX && {
                ed.select(vec![*id]);
                ed.entity_def(*id).and_then(lod::lod_parent).is_some_and(|(_, other)| other)
                    && ed.entity_def(*id).unwrap().u32("numChildren") == 0
            }
        })
        .expect("an HD entity with its LOD in the parent map");
    let map = id.node;
    let archetype = ed.world.entity(id).unwrap().archetype;
    let parent_map = ed.world.parent_map(map).unwrap();

    // Move it 10 m east: the world shows it there, the map is edited.
    let start = ed.placement(id).unwrap();
    let before = position(&ed, id);
    let mut moved = start;
    moved.position += Vec3::X * 10.0;
    ed.set_placements("Move", &[(id, moved)]);
    assert!(ed.map(map).unwrap().is_edited() && ed.map(map).unwrap().is_dirty());
    assert!(ed.world.map_override(map).is_some());
    assert!((position(&ed, id) - before - Vec3::X * 10.0).length() < 1e-3);
    assert!(ed.undo().is_some());
    assert!(!ed.map(map).unwrap().is_edited() && ed.world.map_override(map).is_none());
    assert!((position(&ed, id) - before).length() < 1e-3);
    assert!(ed.redo().is_some());
    assert!((position(&ed, id) - before - Vec3::X * 10.0).length() < 1e-3);
    assert!(ed.undo().is_some());

    // Delete it: its LOD parent in the parent map counts one child fewer.
    let (lod_index, _) = lod::lod_parent(ed.entity_def(id).unwrap()).unwrap();
    let count = lod::entities(&ed.map(map).unwrap().root).len();
    ed.select(vec![EntityId { node: parent_map, entity: lod_index, interior_entity: u32::MAX }]);
    let children = ed.entity_def(ed.selection()[0]).unwrap().u32("numChildren");
    ed.select(vec![id]);
    ed.delete_selected().unwrap();
    assert!(ed.selection().is_empty());
    assert_eq!(lod::entities(&ed.map(map).unwrap().root).len(), count - 1);
    let lod_def = |ed: &Editor| {
        lod::entities(&ed.map(parent_map).unwrap().root)[lod_index as usize].as_ref().unwrap().u32("numChildren")
    };
    assert_eq!(lod_def(&ed), children - 1);
    assert!(ed.map(parent_map).unwrap().is_edited());
    // The LOD parent itself can't go while it has children.
    ed.select(vec![EntityId { node: parent_map, entity: lod_index, interior_entity: u32::MAX }]);
    if children > 1 {
        assert!(ed.delete_selected().is_err());
    }
    assert_eq!(ed.undo().as_deref(), Some("Delete"));
    assert_eq!(lod_def(&ed), children);
    assert!(ed.edited_maps().is_empty(), "undo leaves nothing edited");

    // A new ymap, an entity placed in it, saved and read back.
    let name = ed.new_map("rf_editor_test").unwrap();
    assert_eq!(ed.target, Some(name));
    let placed = Placement { position: Vec3::from(val), ..Default::default() };
    let new_id = ed.place(archetype, placed).unwrap();
    assert_eq!(ed.selection(), [new_id]);
    settle(&mut ed, val);
    assert!(ed.world.visible().iter().any(|e| e.id == new_id), "the placed entity shows");
    let dir = std::env::temp_dir().join(format!("rf-editor-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rf_editor_test.ymap");
    ed.save_map(name, &path).unwrap();
    assert!(!ed.map(name).unwrap().is_dirty());
    let back = Meta::read(&std::fs::read(&path).unwrap()).unwrap();
    let root = back.root.unwrap();
    assert_eq!(lod::entities(&root).len(), 1);
    assert_eq!(lod::entities(&root)[0].as_ref().unwrap().hash("archetypeName"), archetype);
    // Saving worked out its extents: they hold the placed entity.
    let inside = |min: &str, max: &str| {
        let (lo, hi) = (Vec3::from(root.vec3(min)), Vec3::from(root.vec3(max)));
        lo.cmple(placed.position).all() && hi.cmpge(placed.position).all() && lo != hi
    };
    assert!(inside("entitiesExtentsMin", "entitiesExtentsMax"));
    assert!(inside("streamingExtentsMin", "streamingExtentsMax"));
    assert_ne!(root.u32("contentFlags"), 0);
    // The manifest names the ymap and the ytyp its archetype comes from.
    let ymf = dir.join("_manifest.ymf");
    ed.write_manifest(&ymf).unwrap();
    let cx = rf_formats::formats::XmlContext { hashes: ed.hashes(), folder: None };
    let xml = rf_formats::formats::to_xml("_manifest.ymf", &std::fs::read(&ymf).unwrap(), &cx).unwrap();
    assert!(xml.contains("<imapName>rf_editor_test</imapName>"), "{xml}");
    assert!(xml.matches("<Item>").count() >= 2, "{xml}");
    std::fs::remove_dir_all(&dir).unwrap();

    // Undoing everything removes the new ymap.
    while ed.undo().is_some() {}
    assert!(ed.map(name).is_none() && ed.target.is_none());
}

#[test]
fn interior_entities() {
    let Some(mut ed) = editor() else { return };
    let val = ed.world.places().into_iter().find(|(n, _)| n == "Valentine").unwrap().1;
    settle(&mut ed, val);

    // A plain interior entity (not in an entity set) that's shown.
    let ids: Vec<EntityId> =
        ed.world.visible().iter().map(|e| e.id).filter(|id| id.interior_entity != u32::MAX).collect();
    assert!(!ids.is_empty(), "interiors show from the town centre");
    let id = ids
        .into_iter()
        .find(|id| {
            ed.select(vec![*id]);
            ed.is_editable(*id)
        })
        .expect("an editable interior entity");
    let before = position(&ed, id);
    let p = ed.placement(id).unwrap();
    assert!((p.position - before).length() < 1e-3, "the editor places it where the world does");

    // Moving it edits the interior's ytyp, and the world follows.
    let mut moved = p;
    moved.position += Vec3::X;
    ed.set_placements("Move", &[(id, moved)]);
    assert_eq!(ed.edited_types().len(), 1);
    assert!((position(&ed, id) - before - Vec3::X).length() < 1e-3);
    assert!((ed.placement(id).unwrap().position - moved.position).length() < 1e-3);
    ed.undo();
    assert!(ed.edited_types().is_empty());
    assert!((position(&ed, id) - before).length() < 1e-3);

    // A copy lands next to it in the interior, selected.
    ed.select(vec![id]);
    ed.duplicate_selected().unwrap();
    let copy = ed.selection()[0];
    assert_ne!(copy, id);
    assert_eq!((copy.node, copy.entity), (id.node, id.entity));
    ed.world.update(val, 12.0);
    assert!((position(&ed, copy) - before).length() < 1e-3, "the copy is where the original is");
    ed.undo();

    // Deleting keeps the rooms' and portals' entity indices in range.
    ed.select(vec![id]);
    ed.delete_selected().unwrap();
    let ytyp = ed.edited_types()[0].root.clone();
    for mlo in rf_editor::interior::archetypes(&ytyp).iter().flatten() {
        let n = lod::entities(mlo).len() as u32;
        for holder in ["rooms", "portals"] {
            for b in mlo.bags(holder).unwrap_or_default().iter().flatten() {
                if let Some(rf_formats::formats::databag::Value::U32s(v)) = b.object("attachedObjects") {
                    assert!(v.iter().all(|&i| i < n), "{holder}: {v:?} with {n} entities");
                }
            }
        }
    }
    ed.undo();
    assert!(ed.edited_types().is_empty());
}

#[test]
fn project_round_trip() {
    let Some(mut ed) = editor() else { return };
    let val = ed.world.places().into_iter().find(|(n, _)| n == "Valentine").unwrap().1;
    settle(&mut ed, val);
    let ids: Vec<EntityId> = ed.world.visible().iter().map(|e| e.id).collect();
    let id = ids
        .into_iter()
        .find(|id| {
            id.interior_entity == u32::MAX && {
                ed.select(vec![*id]);
                ed.is_editable(*id)
            }
        })
        .unwrap();
    let before = position(&ed, id);

    // Editing a game ymap puts it in a (new) project; saving puts it in the project's folder.
    let mut p = ed.placement(id).unwrap();
    p.position += Vec3::Z * 5.0;
    ed.set_placements("Move", &[(id, p)]);
    let dir = tempfile::tempdir().unwrap();
    let proj = dir.path().join("test.rfproj");
    ed.new_project(&proj).unwrap();
    assert!(ed.has_unsaved());
    assert!(ed.save_all().unwrap().is_empty());
    assert!(!ed.has_unsaved());
    let file = ed.world.map_file_name(id.node).unwrap().to_owned();
    assert!(dir.path().join(format!("{file}.ymap")).exists());

    // Closing goes back to the game's ymap; opening brings the edit back.
    ed.close_project();
    assert!(ed.world.map_override(id.node).is_none());
    settle(&mut ed, val);
    assert!((position(&ed, id) - before).length() < 1e-3);
    let problems = ed.open_project(&proj).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    assert!((position(&ed, id) - before - Vec3::Z * 5.0).length() < 1e-3);
    let entries = ed.project_entries();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].path.is_some() && !entries[0].dirty);
}

#[test]
fn custom_props_from_a_project() {
    let Some(mut ed) = editor() else { return };
    let val = ed.world.places().into_iter().find(|(n, _)| n == "Valentine").unwrap().1;
    settle(&mut ed, val);
    // A drawable archetype of the game to copy.
    let ids: Vec<EntityId> = ed.world.visible().iter().map(|e| e.id).collect();
    let (source, model) = ids
        .iter()
        .filter_map(|id| ed.world.entity(*id).map(|e| e.archetype))
        .find_map(|a| {
            let m = rf_world::model_files(ed.data(), a)?;
            (m.kind == rf_world::ModelKind::Ydr).then_some((a, m))
        })
        .expect("a ydr archetype");

    // A project with a new ytyp (one archetype, `rf_test_prop`) and its ydr.
    let dir = tempfile::tempdir().unwrap();
    let name = rf_formats::hash::joaat("rf_test_prop");
    let fs = rf_formats::rpf8::Rpf8FileSystem::open(
        Path::new(&std::env::var("REDFORGE_GAME_DIR").unwrap()),
        rf_formats::rpf8::Rpf8Keys::from_game_folder(Path::new(&std::env::var("REDFORGE_GAME_DIR").unwrap())).unwrap(),
        ed.hashes(),
    )
    .unwrap();
    let mut arch = ed.data().archetype_bag(&fs, ed.hashes(), source).unwrap();
    arch.set_hash("name", name);
    arch.set_hash("assetName", name);
    let mut types = Meta::create("CMapTypes").unwrap();
    types.set_hash("name", rf_formats::hash::joaat("rf_test_types"));
    types.set_object("archetypes", Some(rf_formats::formats::databag::Value::Bags(vec![Some(arch)])));
    std::fs::write(dir.path().join("rf_test_types.ytyp"), Meta::new(Some(types)).save().unwrap()).unwrap();
    std::fs::write(dir.path().join("rf_test_prop.ydr"), fs.extract_loose(model.file).unwrap()).unwrap();

    ed.new_project(&dir.path().join("p.rfproj")).unwrap();
    let problems = ed.add_project_folder(dir.path());
    assert!(problems.is_empty(), "{problems:?}");
    assert!(ed.take_data_change().is_some());
    let a = ed.data().archetypes.get(&name).expect("the project's archetype");
    assert_eq!(a.asset_name, name);
    let files = rf_world::model_files(ed.data(), name).expect("its model");
    assert_eq!(files.file.archive, rf_formats::rpf8::LOOSE, "the model is the project's file");

    // Placed in a new ymap, it shows.
    ed.new_map("rf_test_map").unwrap();
    let id = ed.place(name, Placement { position: Vec3::from(val), ..Default::default() }).unwrap();
    settle(&mut ed, val);
    assert!(ed.world.visible().iter().any(|e| e.id == id && e.archetype == name));

    // Out of the project, the archetype goes.
    ed.close_project();
    assert!(!ed.data().archetypes.contains_key(&name));
}

#[test]
fn batch_instances() {
    let Some(mut ed) = editor() else { return };
    let val = ed.world.places().into_iter().find(|(n, _)| n == "Valentine").unwrap().1;
    settle(&mut ed, val);

    // A prop batch's instance (a tree, bush or rock near Valentine).
    let vb = ed.world.visible_batches().iter().find(|b| !b.batch.grass && b.batch.len() > 3).unwrap().clone();
    let id = EntityId::instance(vb.key.0, false, vb.batch.list_index, vb.batch.source_index(1));
    ed.select(vec![id]);
    assert!(ed.is_editable(id));
    let before = ed.placement(id).unwrap();
    assert!((before.position - position(&ed, id)).length() < 1e-3);

    // Moved: the ymap's instance and the world's.
    let moved = Placement { position: before.position + Vec3::new(3.0, 0.0, 0.0), ..before };
    ed.set_placements("Move", &[(id, moved)]);
    ed.world.update(val, 12.0);
    assert!((position(&ed, id) - moved.position).length() < 1e-3);
    assert!((ed.placement(id).unwrap().position - moved.position).length() < 1e-3);
    assert!(ed.map(id.node).unwrap().is_edited());
    ed.undo();
    ed.world.update(val, 12.0);
    assert!((position(&ed, id) - before.position).length() < 1e-3);

    // Duplicated in its batch, then the copy deleted.
    let count = rf_world::read_batches(&ed.map(id.node).unwrap().root)
        .iter()
        .find(|b| !b.grass && b.list_index == vb.batch.list_index)
        .unwrap()
        .len();
    ed.duplicate_selected().unwrap();
    let copy = ed.selection()[0];
    assert_eq!(copy.batch_instance(), Some((false, vb.batch.list_index, count as u32)));
    assert!((ed.placement(copy).unwrap().position - before.position).length() < 1e-3);
    ed.delete_selected().unwrap();
    let after = rf_world::read_batches(&ed.map(id.node).unwrap().root);
    assert_eq!(after.iter().find(|b| !b.grass && b.list_index == vb.batch.list_index).unwrap().len(), count);

    // Copied, it pastes as an entity of its archetype.
    ed.select(vec![id]);
    ed.copy();
    assert!(ed.can_paste());

    // Saved and read back, the moved instance is where it was put.
    ed.select(vec![id]);
    ed.set_placements("Move", &[(id, moved)]);
    let dir = std::env::temp_dir().join(format!("rf-batches-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("moved.ymap");
    ed.save_map(id.node, &file).unwrap();
    let meta = Meta::read(&std::fs::read(&file).unwrap()).unwrap();
    let batches = rf_world::read_batches(meta.root.as_ref().unwrap());
    let b = batches.iter().find(|b| !b.grass && b.list_index == vb.batch.list_index).unwrap();
    let t = b.transform(b.index_of(id.batch_instance().unwrap().2).unwrap());
    assert!((Vec3::new(t[12], t[13], t[14]) - moved.position).length() < 1e-3);
    std::fs::remove_dir_all(&dir).ok();
}

/// The game's occluders around Valentine: moved, deleted, undone, and saved.
#[test]
fn occluders_move_delete_undo_and_save() {
    use rf_editor::{OccluderId, OccluderKind, occlusion};

    let Some(mut ed) = editor() else { return };
    let val = ed.world.places().into_iter().find(|(n, _)| n == "Valentine").unwrap().1;
    settle(&mut ed, val);
    let helpers = ed.world.map_helpers();
    let (boxes, _) = helpers.iter().find(|(_, h)| !h.box_occluders.is_empty()).expect("a ymap with box occluders");
    let (models, m) = helpers.iter().find(|(_, h)| h.occlude_models.len() > 1).expect("a ymap with occlude models");
    let (boxes, models, model_count) = (*boxes, *models, m.occlude_models.len());

    // A box: 5 m up, a quarter turn, twice as wide.
    let id = OccluderId { map: boxes, kind: OccluderKind::Box, index: 0 };
    assert!(ed.open_map(boxes));
    let from = ed.occluder_placement(id).unwrap();
    let to = Placement {
        position: from.position + Vec3::Z * 5.0,
        orientation: glam::Quat::from_rotation_z(occlusion::yaw(&from) + 1.0),
        scale: from.scale * Vec3::new(2.0, 1.0, 1.0),
    };
    assert!(ed.set_occluders("Move occluder", &[(id, from, to)]));
    let shown = |ed: &Editor, map: u32| ed.world.map_helpers().into_iter().find(|(n, _)| *n == map).unwrap().1;
    let b = &shown(&ed, boxes).box_occluders[0];
    assert!((Vec3::from(b.centre) - to.position).length() < 1e-4);
    assert!((Vec3::from(b.size) - to.scale).length() < 1e-3);
    assert!((b.angle - occlusion::yaw(&to)).abs() < 1e-4);
    assert!(ed.map(boxes).unwrap().is_edited() && ed.map(boxes).unwrap().in_project);

    // A model: 3 m east; its vertices and box follow.
    let mid = OccluderId { map: models, kind: OccluderKind::Model, index: 1 };
    assert!(ed.open_map(models));
    let before = shown(&ed, models).occlude_models[1].clone();
    let mfrom = ed.occluder_placement(mid).unwrap();
    let mto = Placement { position: mfrom.position + Vec3::X * 3.0, ..mfrom };
    assert!(ed.set_occluders("Move occluder", &[(mid, mfrom, mto)]));
    let after = shown(&ed, models).occlude_models[1].clone();
    assert_eq!((after.vertices.len(), &after.indices), (before.vertices.len(), &before.indices));
    for (a, b) in after.vertices.iter().zip(&before.vertices) {
        assert!((Vec3::from(*a) - Vec3::from(*b) - Vec3::X * 3.0).length() < 1e-3);
    }
    assert!((after.min[0] - before.min[0] - 3.0).abs() < 1e-3);

    // Deleted, the others stay; undone, it's back as moved.
    let other = shown(&ed, models).occlude_models[0].clone();
    assert_eq!(ed.delete_occluders(&[mid]).unwrap(), 1);
    let left = shown(&ed, models);
    assert_eq!((left.occlude_models.len(), &left.occlude_models[0]), (model_count - 1, &other));
    ed.undo();
    assert_eq!(shown(&ed, models).occlude_models[1], after);
    ed.undo();
    assert_eq!(shown(&ed, models).occlude_models[1], before);
    assert!(!ed.map(models).unwrap().is_edited());
    ed.redo();
    ed.redo();

    // Saved and read again: the ymap has what the editor shows.
    let dir = std::env::temp_dir().join(format!("rf-occluders-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for map in [boxes, models] {
        let path = dir.join(format!("{}.ymap", ed.map(map).unwrap().file_name));
        ed.save_map(map, &path).unwrap();
        let root = Meta::read(&std::fs::read(&path).unwrap()).unwrap().root.unwrap();
        assert_eq!(
            occlusion::count(&root, OccluderKind::Model),
            occlusion::count(&ed.map(map).unwrap().root, OccluderKind::Model)
        );
        if map == boxes {
            let p = occlusion::placement(&root, OccluderKind::Box, 0).unwrap();
            assert!(
                (p.position - to.position).length() < 1e-4 && (occlusion::yaw(&p) - occlusion::yaw(&to)).abs() < 1e-4
            );
        } else {
            assert_eq!(occlusion::count(&root, OccluderKind::Model), model_count - 1);
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A stretch of Valentine's main street blocked off, as the in-game test had
/// it: undo, saving into a project, opening it again and unblocking.
#[test]
fn navmesh_block_save_and_unblock() {
    use rf_editor::PolyRef;
    use rf_editor::navmesh::neighbours;
    let Some(mut ed) = editor() else { return };
    let name = rf_formats::hash::joaat("navmesh[312][333]");
    let game = ed.open_navmesh(name).unwrap().root.clone();
    assert!(ed.navmesh(name).unwrap().can_unblock());

    // The polygons whose centre is in the stretch.
    let (verts, idx, polys) = (game.vertex_positions().unwrap(), game.indices().unwrap(), game.polygons().unwrap());
    let set: Vec<PolyRef> = polys
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            let n = p.index_count() as usize;
            n >= 3 && {
                let c = (0..n).map(|i| Vec3::from(p.vertex(i, &verts, &idx))).sum::<Vec3>() / n as f32;
                (-286.0..=-276.0).contains(&c.x) && (786.0..=800.0).contains(&c.y)
            }
        })
        .map(|(i, _)| PolyRef { navmesh: name, index: i as u32 })
        .collect();
    assert_eq!(set.len(), 126);
    let outside = ed.navmesh_neighbours(&set);
    assert!(!outside.is_empty());

    // Blocked: nothing inside has a neighbour outside, and the other way round.
    let blocked = ed.block_polygons(&set).unwrap();
    assert_eq!(blocked.edges, 86);
    let joined = |ed: &Editor| {
        let nm = &ed.navmesh(name).unwrap().root;
        let (p, e) = (nm.polygons().unwrap(), nm.edges().unwrap());
        let inside: std::collections::HashSet<u32> = set.iter().map(|r| r.index).collect();
        (0..p.len() as u32)
            .filter(|i| neighbours(nm, &p, &e, *i).iter().any(|q| inside.contains(i) != inside.contains(q)))
            .count()
    };
    assert_eq!(joined(&ed), 0);
    assert!(ed.navmesh_neighbours(&set).is_empty());
    assert!(
        ed.navmesh_polygon(set[0]).unwrap().flags() & rf_formats::formats::ynv::poly_flags::SWITCHED_OFF_FOR_PEDS != 0
    );
    assert!(ed.undo().is_some());
    assert!(Arc::ptr_eq(&ed.navmesh(name).unwrap().root, &game));
    assert!(ed.redo().is_some());
    assert_eq!(joined(&ed), 0);

    // Saved with the project, and opened again.
    let dir = tempfile::tempdir().unwrap();
    let proj = dir.path().join("nav.rfproj");
    ed.new_project(&proj).unwrap();
    assert!(ed.has_unsaved());
    assert!(ed.save_all().unwrap().is_empty());
    let file = dir.path().join("navmesh[312][333].ynv");
    assert!(file.exists());
    ed.close_project();
    assert!(ed.navmesh(name).is_none());
    let problems = ed.open_project(&proj).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let entries = ed.project_entries();
    assert_eq!((entries.len(), entries[0].name.as_str(), entries[0].dirty), (1, "navmesh[312][333].ynv", false));
    assert_eq!(joined(&ed), 0);

    // Unblocked: the game's edges and flags again.
    let back = ed.unblock_polygons(&set).unwrap();
    assert_eq!(back, blocked);
    let nm = ed.navmesh(name).unwrap().root.clone();
    assert_eq!(nm.edges(), game.edges());
    assert_eq!(nm.polygons(), game.polygons());
    assert_eq!(nm.special_links_inds, game.special_links_inds);
    assert!(ed.has_unsaved());
}

/// Vertices of Valentine's navmesh moved: the polygons, links (the next
/// cells' too) and box follow, the cell's sides stay, nothing folds, and they
/// go back on the ground.
#[test]
fn navmesh_vertices_moved_and_dropped() {
    use rf_editor::navverts::{VertexRef, fixed_vertices};
    use rf_editor::{PolyRef, navgen::cell_of};
    use rf_formats::formats::ynv::{Navmesh, poly_flags};
    let Some(mut ed) = editor() else { return };
    settle(&mut ed, [-281.0, 793.0, 119.0]);
    let name = rf_formats::hash::joaat("navmesh[312][333]");
    let game = ed.open_navmesh(name).unwrap().root.clone();
    let corners = |nm: &Navmesh, i: usize| -> Vec<Vec3> {
        let (v, x, p) = (nm.vertex_positions().unwrap(), nm.indices().unwrap(), nm.polygons().unwrap());
        (0..p[i].index_count() as usize).map(|k| Vec3::from(p[i].vertex(k, &v, &x))).collect()
    };
    let old = game.vertex_positions().unwrap();
    let polys = game.polygons().unwrap();
    let stretch: Vec<PolyRef> = (0..polys.len())
        .filter(|&i| {
            let c = corners(&game, i);
            let m = c.iter().sum::<Vec3>() / c.len() as f32;
            c.len() >= 3 && (-286.0..=-276.0).contains(&m.x) && (786.0..=800.0).contains(&m.y)
        })
        .map(|i| PolyRef { navmesh: name, index: i as u32 })
        .collect();
    assert_eq!(stretch.len(), 126);

    // The sides' vertices stay, whatever's asked.
    let fixed = fixed_vertices(&game);
    let side = fixed.iter().position(|f| *f).unwrap() as u32;
    assert!((50..2000).contains(&fixed.iter().filter(|f| **f).count()));
    let r = VertexRef { navmesh: name, index: side };
    let done = ed.move_vertices("Move", &[(r, Vec3::from(old[side as usize]) + Vec3::Z)]).unwrap();
    assert_eq!((done.vertices, done.fixed), (0, 1));
    assert!(Arc::ptr_eq(&ed.navmesh(name).unwrap().root, &game) && ed.undo().is_none());

    // The special links' ends on this navmesh, its own and the next cells',
    // by the polygon they're on.
    let (cell, _) = cell_of(glam::Vec2::new(-281.0, 793.0));
    let around: Vec<u32> = (-1..=1)
        .flat_map(|x| (-1..=1).map(move |y| (x, y)))
        .map(|(x, y)| rf_formats::hash::joaat(&format!("navmesh[{}][{}]", (cell.0 + x) * 3, (cell.1 + y) * 3)))
        .collect();
    let ends = |ed: &mut Editor| -> Vec<(u32, u16, Vec3)> {
        let (area, min, size) = {
            let nm = &ed.navmesh(name).unwrap().root;
            (nm.area_id, nm.aabb_min, nm.extents3())
        };
        let mut out = Vec::new();
        for &n in &around {
            let Ok(doc) = ed.open_navmesh(n) else { continue };
            for l in doc.root.special_links.iter().flatten() {
                for (a, p, at) in [(l.area_id1, l.poly_id1, l.position1), (l.area_id2, l.poly_id2, l.position2)] {
                    if a as u32 == area {
                        out.push((n, p, Vec3::from(at.to_vec3(min, size))));
                    }
                }
            }
        }
        out
    };
    let links = ends(&mut ed);
    let foreign = links.iter().filter(|l| l.0 != name).count();
    assert!(foreign > 10 && links.len() > foreign + 500, "{foreign} of {}", links.len());

    // The stretch 60 m up, over the navmesh's box: its polygons and the links
    // on them go along, all the rest stays, on a finer check than a step of
    // the new box.
    let vertices = ed.navmesh_vertices_of(&stretch);
    assert_eq!(ed.navmesh_polygons_of(&vertices).iter().filter(|p| stretch.contains(p)).count(), 126);
    let up: Vec<(VertexRef, Vec3)> =
        vertices.iter().map(|v| (*v, Vec3::from(old[v.index as usize]) + Vec3::Z * 60.0)).collect();
    let start = Instant::now();
    let done = ed.move_vertices("Move", &up).unwrap();
    println!("{} vertices, {} links moved in {:?}", done.vertices, done.links, start.elapsed());
    assert_eq!((done.vertices, done.fixed, done.stopped), (vertices.len(), 0, false));
    let nm = ed.navmesh(name).unwrap().root.clone();
    assert!(nm.aabb_max[2] > game.aabb_max[2] && nm.aabb_min[2] == game.aabb_min[2]);
    assert_eq!((nm.indices(), nm.polygons().unwrap().len()), (game.indices(), polys.len()));
    let set: std::collections::HashSet<u32> = vertices.iter().map(|v| v.index).collect();
    for (i, (a, b)) in old.iter().zip(nm.vertex_positions().unwrap()).enumerate() {
        let want = Vec3::from(*a) + if set.contains(&(i as u32)) { Vec3::Z * 60.0 } else { Vec3::ZERO };
        assert!(want.distance(Vec3::from(b)) < 0.004, "{i}: {want} {b:?}");
    }
    let inside: std::collections::HashSet<u32> = stretch.iter().map(|p| p.index).collect();
    let now = ends(&mut ed);
    assert_eq!(now.len(), links.len());
    let touched = |i: u32| {
        let p = &polys[i as usize];
        let x = game.indices().unwrap();
        (p.index_id..p.index_id + p.index_count()).any(|k| set.contains(&(x[k as usize] as u32)))
    };
    let mut went = 0;
    for (a, b) in links.iter().zip(&now) {
        assert_eq!((a.0, a.1), (b.0, b.1));
        let by = b.2 - a.2;
        if inside.contains(&(a.1 as u32)) {
            assert!((by - Vec3::Z * 60.0).length() < 0.01, "{a:?} {b:?}");
            went += 1;
        } else if !touched(a.1 as u32) {
            assert!(by.length() < 0.004, "{a:?} {b:?}");
        }
    }
    assert!(went > 10, "{went}");
    // The attributes of the shape: the same for the ones moved whole.
    let mut recoded = 0;
    for (i, (a, b)) in polys.iter().zip(nm.polygons().unwrap()).enumerate() {
        if inside.contains(&(i as u32)) {
            assert_eq!(a.flags(), b.flags());
            // Small ones turn a little, quantised in the new box.
            recoded += (a.u30a() != b.u30a()) as usize;
            assert!((b.cell_aabb.min()[2] - a.cell_aabb.min()[2] - 60.0).abs() < 0.51);
        } else if !touched(i as u32) {
            assert_eq!(*a, b);
        }
    }
    assert!(recoded < 4, "{recoded}");
    // The ones around its rim stand up now.
    let steep =
        |nm: &Navmesh| nm.polygons().unwrap().iter().filter(|p| p.flags() & poly_flags::STEEP_SLOPE != 0).count();
    assert!(steep(&nm) > steep(&game) + 10);
    assert!(ed.undo().is_some());
    assert!(Arc::ptr_eq(&ed.navmesh(name).unwrap().root, &game));
    assert_eq!(ends(&mut ed), links);

    // One vertex of the street far to a side: it stops, and the polygons
    // around it are still convex.
    let one = *vertices
        .iter()
        .find(|v| {
            let p = Vec3::from(old[v.index as usize]);
            (-283.0..-279.0).contains(&p.x) && (791.0..795.0).contains(&p.y)
        })
        .unwrap();
    let from = Vec3::from(old[one.index as usize]);
    let done = ed.move_vertices("Move", &[(one, from + Vec3::new(30.0, 0.0, 0.0))]).unwrap();
    assert!(done.stopped);
    let nm = ed.navmesh(name).unwrap().root.clone();
    let (x, p) = (nm.indices().unwrap(), nm.polygons().unwrap());
    for (i, p) in p.iter().enumerate().filter(|(_, p)| p.index_count() >= 3) {
        if !(p.index_id..p.index_id + p.index_count()).any(|k| x[k as usize] as u32 == one.index) {
            continue;
        }
        let c: Vec<glam::Vec2> = corners(&nm, i).iter().map(|c| c.truncate()).collect();
        let n = c.len();
        for k in 0..n {
            let (a, b, d) = (c[(k + n - 1) % n], c[k], c[(k + 1) % n]);
            let out = (d - a).perp_dot(b - a) / (d - a).length();
            assert!(out < 0.06, "polygon {i} corner {k}: {out}");
        }
    }
    ed.undo();

    // A metre up, and back on the ground: near where the game has them.
    let up: Vec<(VertexRef, Vec3)> =
        vertices.iter().map(|v| (*v, Vec3::from(old[v.index as usize]) + Vec3::Z)).collect();
    ed.move_vertices("Move", &up).unwrap();
    let start = Instant::now();
    let (done, without) = ed.drop_vertices(&vertices).unwrap();
    println!("{} vertices dropped in {:?}, {without} without ground", done.vertices, start.elapsed());
    assert_eq!((done.vertices, without), (vertices.len(), 0));
    let start = Instant::now();
    ed.on_collision(&[from]);
    println!("one more on the collision in {:?}", start.elapsed());
    let nm = ed.navmesh(name).unwrap().root.clone();
    let mut off: Vec<f32> = vertices
        .iter()
        .map(|v| nm.vertex_positions().unwrap()[v.index as usize][2] - old[v.index as usize][2])
        .collect();
    off.sort_by(f32::total_cmp);
    println!(
        "heights against the game's: {:?}",
        [0, off.len() / 10, off.len() / 2, off.len() * 9 / 10, off.len() - 1].map(|i| off[i])
    );
    assert!(off[off.len() / 2].abs() < 0.01 && off[off.len() / 10] > -0.2 && off[off.len() * 9 / 10] < 0.01, "{off:?}");

    // Saved and read again, it's the same.
    let dir = tempfile::tempdir().unwrap();
    let proj = dir.path().join("nav.rfproj");
    ed.new_project(&proj).unwrap();
    assert!(ed.save_all().unwrap().is_empty());
    let bytes = std::fs::read(dir.path().join("navmesh[312][333].ynv")).unwrap();
    let read = rf_formats::formats::ynv::read(&bytes).unwrap();
    assert_eq!(read.vertices.unwrap().all_items(), nm.vertices.as_ref().unwrap().all_items());
    assert_eq!(read.polygons.unwrap().all_items(), nm.polygons());
    assert_eq!(read.special_links, nm.special_links);
    assert_eq!((read.aabb_min, read.aabb_max), (nm.aabb_min, nm.aabb_max));
}

/// What has to hold of any navmesh, as it does of the game's; its area, and
/// how many edges are joined.
fn check_navmesh(nm: &rf_formats::formats::ynv::Navmesh, what: &str) -> (f64, usize) {
    use rf_formats::formats::ynv::poly_flags;
    let (v, x, p, e) =
        (nm.vertex_positions().unwrap(), nm.indices().unwrap(), nm.polygons().unwrap(), nm.edges().unwrap());
    assert_eq!((x.len(), nm.polygons_count as usize).0, e.len(), "{what}");
    let n_areas = (nm.adj_area_ids_count as usize).min(32);
    let own = nm.adj_area_ids[..n_areas].iter().position(|a| *a == nm.area_id).unwrap() as u32;
    let border = |i: usize| p[i].flags() & poly_flags::ZERO_AREA_STITCH_POLY_DLC != 0;
    let corners = |i: usize| -> Vec<u16> { (0..p[i].index_count()).map(|k| x[(p[i].index_id + k) as usize]).collect() };
    let show = |polys: &[usize]| {
        for &i in polys {
            println!("polygon {i} {}", rf_formats::formats::ynv::format_poly_flags(p[i].flags()));
            for (k, c) in corners(i).iter().enumerate() {
                println!("   {c} {:?} -> {}", v[*c as usize], e[p[i].index_id as usize + k].poly_id1());
            }
        }
    };
    let mut open: std::collections::HashMap<(u16, u16), usize> = Default::default();
    let (mut area, mut joined, mut over) = (0.0f64, 0, 0);
    for i in 0..p.len() {
        let c = corners(i);
        let n = c.len();
        assert!(border(i) || (3..=10).contains(&n), "{what}: polygon {i} has {n} corners");
        let at = |k: usize| glam::DVec2::new(v[c[k % n] as usize][0] as f64, v[c[k % n] as usize][1] as f64);
        let size = (0..n).map(|k| (at(k) - at(0)).perp_dot(at(k + 1) - at(0))).sum::<f64>() * 0.5;
        if !border(i) {
            area += size;
        }
        for k in 0..n {
            assert!(c[k] != c[(k + 1) % n], "{what}: polygon {i} has corner {k} twice");
            let (a, b, d) = (at(k), at(k + 1), at(k + 2));
            if !border(i) && size > 0.0 && (b - a).perp_dot(d - b) < 0.0 {
                let off = (d - a).perp_dot(b - a).abs() / (d - a).length().max(1e-6);
                assert!(off < 0.11, "{what}: polygon {i} goes {off} m in at {b}");
            }
            if !border(i) && size <= 0.0 {
                // The game has a few that stand up or lie on their face.
                over += (k == 0) as usize;
            }
            let edge = &e[p[i].index_id as usize + k];
            let (from, to) = (c[k], c[(k + 1) % n]);
            if edge.area_id1() != own || edge.poly_id1() == 0x7FFF {
                if !border(i) && p[i].flags() & poly_flags::SWITCHED_OFF_FOR_PEDS == 0 {
                    open.insert((from, to), i);
                }
                continue;
            }
            joined += 1;
            let q = edge.poly_id1() as usize;
            assert!(q < p.len(), "{what}: polygon {i} leads to {q} of {}", p.len());
            let other = corners(q);
            let m = other.len();
            let same = |j: usize, a: u16, b: u16| other[j] == a && other[(j + 1) % m] == b;
            let shared: Vec<usize> =
                (0..m).filter(|&j| same(j, to, from) || ((border(i) || border(q)) && same(j, from, to))).collect();
            assert!(!shared.is_empty(), "{what}: {i} and {q} don't have the same corners");
            let back = shared.iter().any(|j| e[p[q].index_id as usize + j].poly_id1() as usize == i);
            if !back {
                show(&[i, q]);
            }
            assert!(back, "{what}: {q} doesn't lead back to {i}");
        }
    }
    assert!(over < 40, "{what}: {over} polygons upside down");
    for ((a, b), i) in &open {
        if let Some(j) = open.get(&(*b, *a)) {
            show(&[*i, *j]);
        }
        assert!(!open.contains_key(&(*b, *a)), "{what}: {i} and {} touch and aren't joined", open[&(*b, *a)]);
    }
    // Nor do two lie along each other for part of their length: a corner of
    // one missing in the other.
    let mut rows: std::collections::HashMap<i32, Vec<(u16, u16, usize)>> = Default::default();
    for ((a, b), i) in &open {
        let (y0, y1) = (v[*a as usize][1], v[*b as usize][1]);
        for row in (y0.min(y1) / 2.0).floor() as i32..=(y0.max(y1) / 2.0).floor() as i32 {
            rows.entry(row).or_default().push((*a, *b, *i));
        }
    }
    let mut apart: Vec<(usize, usize)> = Vec::new();
    for list in rows.values() {
        for &(a, b, i) in list {
            let (pa, pb) = (Vec3::from(v[a as usize]), Vec3::from(v[b as usize]));
            let (dir, len) = ((pb - pa).truncate().normalize_or_zero(), (pb - pa).truncate().length());
            for &(c, d, j) in list {
                let (pc, pd) = (Vec3::from(v[c as usize]), Vec3::from(v[d as usize]));
                let (tc, td) = ((pc - pa).truncate().dot(dir), (pd - pa).truncate().dot(dir));
                let off = |p: Vec3| dir.perp_dot((p - pa).truncate()).abs();
                let z = |t: f32| pa.z + (pb.z - pa.z) * t / len.max(1e-6);
                if i < j
                    && tc > td
                    && tc.min(len) - td.max(0.0) > 0.1
                    && off(pc) < 0.002
                    && off(pd) < 0.002
                    && (pc.z - z(tc)).abs() < 0.1
                    && (pd.z - z(td)).abs() < 0.1
                {
                    apart.push((i, j));
                }
            }
        }
    }
    apart.sort_unstable();
    apart.dedup();
    for (i, j) in apart.iter().take(2) {
        show(&[*i, *j]);
    }
    assert!(apart.is_empty(), "{what}: {:?} lie along each other and aren't joined", &apart[..apart.len().min(6)]);
    // Links: each one listed is at an end on that polygon.
    let mut stray = 0;
    let inds = nm.special_links_inds.clone().unwrap_or_default();
    let links = nm.special_links.clone().unwrap_or_default();
    for (i, q) in p.iter().enumerate().filter(|(_, q)| q.link_count() > 0) {
        for l in &inds[q.link_id() as usize..q.link_id() as usize + q.link_count() as usize] {
            let l = &links[*l as usize];
            let here = |a: u16, p: u16| a as u32 == nm.area_id && p as usize == i;
            stray += !(here(l.area_id1, l.poly_id1) || here(l.area_id2, l.poly_id2)) as usize;
        }
    }
    // The game lists a few links with other polygons too.
    assert!(stray * 20 <= inds.len(), "{what}: {stray} of {} links aren't their polygon's", inds.len());
    for l in &links {
        for (a, q) in [(l.area_id1, l.poly_id1), (l.area_id2, l.poly_id2)] {
            assert!(a as u32 != nm.area_id || (q as usize) < p.len(), "{what}: a link to polygon {q}");
        }
    }
    // The quadtree has every polygon, where it is.
    let tree = nm.quad_tree.as_ref().unwrap();
    let mut found: Vec<u16> =
        tree.nodes().iter().filter_map(|n| n.data.as_ref()?.polygon_ids.clone()).flatten().collect();
    found.sort_unstable();
    found.dedup();
    assert_eq!(found.len(), (0..p.len()).filter(|&i| !border(i) && p[i].index_count() >= 3).count(), "{what}");
    (area, joined)
}

/// Polygons of Valentine's navmesh deleted, put back, split, cut out (across
/// cells too), added over others and cut under objects: every navmesh holds
/// together as the game's do.
#[test]
fn navmesh_polygons_cut_split_added_and_deleted() {
    use glam::Vec2;
    use rf_editor::{PolyRef, navgen::cell_of};
    use rf_formats::formats::ynv::{Navmesh, poly_flags};
    let Some(mut ed) = editor() else { return };
    settle(&mut ed, [-281.0, 793.0, 119.0]);
    let name_at = |p: Vec2| rf_formats::hash::joaat(&cell_of(p).1);
    let name = name_at(Vec2::new(-281.0, 793.0));
    let west = name_at(Vec2::new(-301.0, 793.0));
    assert!(name != west);
    ed.open_navmesh(west).unwrap();
    let game = ed.open_navmesh(name).unwrap().root.clone();
    let start = check_navmesh(&game, "the game's");
    let start_west = check_navmesh(&ed.navmesh(west).unwrap().root.clone(), "the game's, west");
    let check_all = |ed: &Editor, what: &str| {
        // (The cell to the east has a few edges of its own that don't match.)
        for n in [name, west] {
            check_navmesh(&ed.navmesh(n).unwrap().root, what);
        }
        // The links into the cell from around it are on its polygons.
        let nm = ed.navmesh(name).unwrap().root.clone();
        let n = nm.polygons().unwrap().len();
        for d in ed.navmeshes() {
            for l in d.root.special_links.iter().flatten() {
                for (a, p) in [(l.area_id1, l.poly_id1), (l.area_id2, l.poly_id2)] {
                    assert!(a as u32 != nm.area_id || (p as usize) < n, "{what}: {} links to {p}", d.file_name);
                }
            }
        }
    };
    let corners = |nm: &Navmesh, i: u32| -> Vec<Vec3> {
        let (v, x, p) = (nm.vertex_positions().unwrap(), nm.indices().unwrap(), nm.polygons().unwrap());
        (0..p[i as usize].index_count() as usize).map(|k| Vec3::from(p[i as usize].vertex(k, &v, &x))).collect()
    };
    let under = |nm: &Navmesh, at: Vec3| -> Option<u32> {
        (0..nm.polygons().unwrap().len() as u32).find(|&i| {
            let c = corners(nm, i);
            let m = c.iter().sum::<Vec3>() / c.len() as f32;
            let on = (0..c.len()).all(|k| {
                let (a, b) = (c[k].truncate(), c[(k + 1) % c.len()].truncate());
                (b - a).perp_dot(at.truncate() - a) >= 0.0
            });
            c.len() >= 3 && on && (m.z - at.z).abs() < 1.0
        })
    };

    // A polygon of the street deleted, and drawn again: the same ground and
    // joins.
    let street = Vec3::new(-280.4, 794.0, 117.7);
    let i = under(&game, street).unwrap();
    let c = corners(&game, i);
    let polygon = PolyRef { navmesh: name, index: i };
    let size = c[1..].windows(2).map(|w| (w[0] - c[0]).truncate().perp_dot((w[1] - c[0]).truncate())).sum::<f32>()
        as f64
        * 0.5;
    let done = ed.delete_polygons(&[polygon]).unwrap();
    assert_eq!((done.removed, done.made.len(), done.drawn.len()), (1, 0, 0));
    check_all(&ed, "deleted");
    let (area, joined) = check_navmesh(&ed.navmesh(name).unwrap().root, "deleted");
    assert!((start.0 - area - size).abs() < 0.01);
    assert_eq!(joined, start.1 - 2 * c.len());
    assert_eq!(under(&ed.navmesh(name).unwrap().root, street), None);
    // The corners a few centimetres off, as drawn by hand.
    let by_hand: Vec<Vec3> = c.iter().rev().map(|c| *c + Vec3::new(0.02, -0.01, 0.1)).collect();
    let done = ed.add_polygon(&by_hand).unwrap();
    assert_eq!((done.removed, done.pieces, done.added), (0, 0, 1));
    let nm = ed.navmesh(name).unwrap().root.clone();
    let again = check_navmesh(&nm, "drawn again");
    assert!((again.0 - start.0).abs() < 0.01 && again.1 == start.1, "{again:?} {start:?}");
    let p = nm.polygons().unwrap()[done.drawn[0].index as usize];
    // Its flags are a neighbour's: the street's a road.
    assert!(p.flags() & (poly_flags::PAVEMENT | poly_flags::ROAD) != 0);
    check_all(&ed, "drawn again");
    ed.undo();
    ed.undo();
    assert!(Arc::ptr_eq(&ed.navmesh(name).unwrap().root, &game));

    // A line across the street and into the next cell: more polygons, the
    // same ground.
    let z = |nm: &Navmesh, x: f32, y: f32| {
        let i = under(nm, Vec3::new(x, y, 117.7)).unwrap();
        corners(nm, i).iter().map(|c| c.z).sum::<f32>() / corners(nm, i).len() as f32
    };
    let west_nm = ed.navmesh(west).unwrap().root.clone();
    let (a, b) =
        (Vec3::new(-306.0, 792.3, z(&west_nm, -306.0, 792.3)), Vec3::new(-282.0, 793.1, z(&game, -282.0, 793.1)));
    let clock = Instant::now();
    let done = ed.split_polygons(a, b, &[]).unwrap();
    println!("split: {} in {:?}, {:?}", done.removed, clock.elapsed(), done.navmeshes);
    assert_eq!(done.navmeshes.len(), 2);
    assert!(done.removed > 6 && done.pieces >= 2 * done.removed && done.links_dropped == 0);
    check_all(&ed, "split");
    let after = check_navmesh(&ed.navmesh(name).unwrap().root, "split");
    assert!((after.0 - start.0).abs() < 0.2 && after.1 > start.1, "{after:?}");
    ed.undo();

    // A hole across the two cells' side, drawn as an L.
    let l = [(-303.0, 789.0), (-296.0, 789.0), (-296.0, 791.0), (-301.0, 791.0), (-301.0, 795.0), (-303.0, 795.0)]
        .map(|(x, y)| Vec3::new(x, y, 117.8));
    let clock = Instant::now();
    let done = ed.cut_navmesh(&l).unwrap();
    println!("cut: {} to {} pieces in {:?}", done.removed, done.pieces, clock.elapsed());
    check_all(&ed, "cut");
    let (now, now_west) = (ed.navmesh(name).unwrap().root.clone(), ed.navmesh(west).unwrap().root.clone());
    for (x, y) in [(-302.0, 794.0), (-302.0, 790.0), (-299.0, 790.0)] {
        let nm = if x < -300.0 { &now_west } else { &now };
        assert_eq!(under(nm, Vec3::new(x, y, 117.7)), None, "{x} {y}");
    }
    let gone = start.0 + start_west.0 - check_navmesh(&now, "").0 - check_navmesh(&now_west, "").0;
    assert!((gone - 22.0).abs() < 1.5, "{gone}");
    // Filled again, with one drawn over its rim: all the ground is back, and
    // the street's joined across it.
    let done = ed
        .add_polygon(
            &[(-303.5, 788.5), (-295.5, 788.5), (-295.5, 795.5), (-303.5, 795.5)].map(|(x, y)| Vec3::new(x, y, 117.8)),
        )
        .unwrap();
    println!("added: {done:?}");
    check_all(&ed, "filled");
    let (now, now_west) = (ed.navmesh(name).unwrap().root.clone(), ed.navmesh(west).unwrap().root.clone());
    let all = check_navmesh(&now, "").0 + check_navmesh(&now_west, "").0;
    assert!(all > start.0 + start_west.0 - 0.5, "{all} {start:?} {start_west:?}");
    let reaches = |nm: &Navmesh, from: (f32, f32), to: (f32, f32)| {
        let (p, e) = (nm.polygons().unwrap(), nm.edges().unwrap());
        let at =
            |(x, y): (f32, f32)| under(nm, Vec3::new(x, y, 117.2)).unwrap_or_else(|| panic!("nothing at {x}, {y}"));
        let (mut seen, mut next) = (std::collections::HashSet::new(), vec![at(from)]);
        while let Some(i) = next.pop() {
            if seen.insert(i) {
                next.extend(rf_editor::navmesh::neighbours(nm, &p, &e, i));
            }
        }
        seen.contains(&at(to))
    };
    assert!(reaches(&now, (-299.0, 790.0), (-290.0, 793.0)) && reaches(&now, (-299.0, 790.0), (-299.0, 794.8)));
    assert!(reaches(&now_west, (-302.0, 794.0), (-310.0, 792.0)));
    ed.undo();
    ed.undo();

    // Under the crates by the street: a hole around each.
    let crates: Vec<EntityId> = ed
        .world
        .visible()
        .iter()
        .filter(|e| {
            let p = Vec3::new(e.transform[12], e.transform[13], e.transform[14]);
            p.distance(Vec3::new(-281.0, 793.0, 118.0)) < 25.0
                && ["p_crate012x", "p_barrel03x", "p_wagon01x"].contains(&ed.hashes().name(e.archetype).as_str())
        })
        .map(|e| e.id)
        .collect();
    assert!(crates.len() > 3);
    let mut cut = 0;
    for id in &crates {
        let at = position(&ed, *id);
        match ed.cut_navmesh_under(&[*id]) {
            Ok(done) => {
                cut += 1;
                println!(
                    "{}: {} polygons to {} pieces",
                    ed.hashes().name(ed.world.entity(*id).unwrap().archetype),
                    done.removed,
                    done.pieces
                );
                check_all(&ed, "under");
                let nm = ed.navmesh(name_at(at.truncate())).unwrap().root.clone();
                assert_eq!(under(&nm, at + Vec3::Z * 0.2), None);
            }
            Err(e) => assert!(e.contains("no navmesh"), "{e}"),
        }
    }
    println!("{cut} of {} cut", crates.len());
    assert!(cut > 1);

    // Saved and read again, it still holds together.
    let nm = ed.navmesh(name).unwrap().root.clone();
    let read = rf_formats::formats::ynv::read(&rf_formats::formats::ynv::write(&nm)).unwrap();
    assert_eq!(check_navmesh(&read, "read").1, check_navmesh(&nm, "written").1);
}

/// Cuts, splits, polygons added and deleted at random over Valentine's two
/// cells, one on the other: they hold together all along.
/// (`REDFORGE_FUZZ=<steps>` does more than the few of every run.)
#[test]
fn navmesh_polygons_changed_at_random() {
    use glam::Vec2;
    use rf_editor::{PolyRef, navgen::cell_of};
    let Some(mut ed) = editor() else { return };
    let steps: usize = std::env::var("REDFORGE_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(24);
    let mut seed = std::env::var("REDFORGE_FUZZ_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(7u64);
    let mut random = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as f32 / (1u64 << 31) as f32
    };
    let names = [(-290.0, 793.0), (-310.0, 793.0)].map(|(x, y)| rf_formats::hash::joaat(&cell_of(Vec2::new(x, y)).1));
    for n in names {
        ed.open_navmesh(n).unwrap();
    }
    let mut done = [0; 4];
    for step in 0..steps {
        // A polygon's middle, in 60 m across the cells' side.
        let (navmesh, at, index) = loop {
            let navmesh = names[(random() * 2.0) as usize % 2];
            let index = (random() * ed.navmesh_polygon_count(navmesh) as f32) as u32;
            let c = ed.navmesh_polygon_corners(PolyRef { navmesh, index }).unwrap();
            let m = c.iter().sum::<Vec3>() / c.len() as f32;
            // Not the thinnest: without one, what's on its sides touches.
            let n = c.len();
            let round: f32 = (0..n).map(|k| c[k].distance(c[(k + 1) % n])).sum();
            let wide = (1..n - 1).map(|k| (c[k] - c[0]).cross(c[k + 1] - c[0]).z).sum::<f32>() > 0.2 * round;
            if n >= 3 && wide && (-330.0..-270.0).contains(&m.x) && (770.0..820.0).contains(&m.y) {
                break (navmesh, m, index);
            }
        };
        let around = |random: &mut dyn FnMut() -> f32, far: f32| {
            let a = random() * std::f32::consts::TAU;
            at + (Vec2::from_angle(a) * far * (0.2 + random())).extend(0.0)
        };
        // On the navmesh there, as the mouse is.
        let on = |ed: &Editor, p: Vec3| -> Vec3 {
            let surface = names.iter().flat_map(|n| {
                (0..ed.navmesh_polygon_count(*n)).filter_map(|i| {
                    let c = ed.navmesh_polygon_corners(PolyRef { navmesh: *n, index: i as u32 })?;
                    let m = c.iter().sum::<Vec3>() / c.len() as f32;
                    let inside = (0..c.len()).all(|k| {
                        let (a, b) = (c[k].truncate(), c[(k + 1) % c.len()].truncate());
                        (b - a).perp_dot(p.truncate() - a) >= 0.0
                    });
                    let normal = (c[1] - c[0]).cross(c[c.len() - 1] - c[0]);
                    let z = c[0].z - (p - c[0]).truncate().dot(normal.truncate()) / normal.z;
                    (c.len() >= 3 && inside && m.truncate().distance(p.truncate()) < 20.0).then_some(z)
                })
            });
            let z =
                surface.filter(|z| (z - p.z).abs() < 1.5).min_by(|a, b| (a - p.z).abs().total_cmp(&(b - p.z).abs()));
            p.truncate().extend(z.unwrap_or(p.z))
        };
        let kind = (random() * 4.0) as usize % 4;
        let (what, result) = match kind {
            0 => ("delete", ed.delete_polygons(&[PolyRef { navmesh, index }])),
            1 => {
                let to = around(&mut random, 8.0);
                ("split", ed.split_polygons(at, on(&ed, to), &[]))
            }
            _ => {
                // A star around, seldom convex.
                let n = 3 + (random() * 6.0) as usize;
                let size = 0.5 + random() * 4.0;
                let outline: Vec<Vec3> = (0..n)
                    .map(|k| {
                        let a = (k as f32 + random() * 0.6) / n as f32 * std::f32::consts::TAU;
                        on(&ed, at + (Vec2::from_angle(a) * size * (0.4 + random())).extend(0.0))
                    })
                    .collect();
                if kind == 2 { ("cut", ed.cut_navmesh(&outline)) } else { ("add", ed.add_polygon(&outline)) }
            }
        };
        match result {
            Ok(_) => done[kind] += 1,
            Err(e) => println!("{step}: {what} at {at}: {e}"),
        }
        for n in names {
            check_navmesh(&ed.navmesh(n).unwrap().root, &format!("{step}: {what} at {at}"));
        }
    }
    println!("{done:?} done");
    assert!(steps < 20 || done.iter().all(|d| *d > 0));
}

/// A box of Valentine's main street made again from its collision: still
/// walkable across, joined both ways, about as much ground, and undone.
#[test]
fn navmesh_generated_in_a_box() {
    use rf_editor::navgen::{Settings, stitch::Region};
    use rf_formats::formats::ynv;
    let Some(mut ed) = editor() else { return };
    let at = [-275.0, 790.0, 118.0];
    settle(&mut ed, at);
    let name = rf_formats::hash::joaat("navmesh[312][333]");
    let old = ed.open_navmesh(name).unwrap().root.clone();
    let region =
        Region { min: glam::Vec2::new(-285.0, 780.0), max: glam::Vec2::new(-265.0, 800.0), z_min: 110.0, z_max: 135.0 };
    let started = Instant::now();
    let report = ed.generate_navmesh(region, &Settings::default()).unwrap();
    let s = &report.stitched;
    eprintln!(
        "{} triangles, {} removed, {} pieces, {} added, links {} moved {} dropped, next cells' links {} moved {} lost, in {:?}",
        report.triangles,
        s.removed,
        s.pieces,
        s.added,
        s.links_moved,
        s.links_dropped,
        report.neighbour_links,
        report.neighbour_links_lost,
        started.elapsed()
    );
    assert!(report.triangles > 1000);
    assert!(report.stitched.added > 20 && report.stitched.removed > 10);
    let nm = ed.navmesh(name).unwrap().root.clone();

    // Joined both ways, every index in range.
    let (p, e) = (nm.polygons().unwrap(), nm.edges().unwrap());
    for (i, poly) in p.iter().enumerate() {
        for k in 0..poly.index_count() as usize {
            let q = e[poly.index_id as usize + k].poly_id1();
            if q != 0x7FFF {
                let back = &p[q as usize];
                assert!(
                    (0..back.index_count() as usize).any(|j| e[back.index_id as usize + j].poly_id1() == i as u32),
                    "{i} -> {q} not back"
                );
            }
        }
    }
    // Across the box: from the street west of it to the street east of it.
    let (v, idx) = (nm.vertex_positions().unwrap(), nm.indices().unwrap());
    let centre = |i: usize| {
        let q = &p[i];
        (0..q.index_count() as usize).map(|k| Vec3::from(q.vertex(k, &v, &idx))).sum::<Vec3>() / q.index_count() as f32
    };
    let nearest = |at: Vec3| {
        (0..p.len())
            .filter(|&i| p[i].index_count() >= 3)
            .min_by(|&a, &b| centre(a).distance(at).total_cmp(&centre(b).distance(at)))
            .unwrap()
    };
    let (from, to) = (nearest(Vec3::new(-292.0, 793.0, 117.4)), nearest(Vec3::new(-258.0, 793.0, 117.4)));
    let mut seen = vec![false; p.len()];
    let mut stack = vec![from];
    while let Some(i) = stack.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        for k in 0..p[i].index_count() as usize {
            let q = e[p[i].index_id as usize + k].poly_id1();
            if q != 0x7FFF {
                stack.push(q as usize);
            }
        }
    }
    assert!(seen[to], "no way across the box");
    // About as much walkable ground in the box as the game's.
    let area_in = |nm: &ynv::Navmesh| {
        let (v, i, p) = (nm.vertex_positions().unwrap(), nm.indices().unwrap(), nm.polygons().unwrap());
        p.iter()
            .filter(|q| q.index_count() >= 3)
            .map(|q| (0..q.index_count() as usize).map(|k| Vec3::from(q.vertex(k, &v, &i))).collect::<Vec<_>>())
            .map(|c| rf_editor::navgen::stitch::inside_part(&c, &region))
            .filter(|c| c.len() >= 3)
            .map(|c| rf_editor::navgen::signed_area(&c))
            .sum::<f32>()
    };
    let (before, after) = (area_in(&old), area_in(&nm));
    eprintln!("walkable in the box: {before:.0} m² before, {after:.0} m² after");
    assert!(after > before * 0.75 && after < before * 1.3);
    // Written and read back.
    let again = ynv::read(&ynv::write(&nm)).unwrap();
    assert_eq!(again.polygons(), nm.polygons());
    // The next cell's links into this one point at polygons there.
    let west = rf_formats::hash::joaat("navmesh[309][333]");
    if let Some(w) = ed.navmesh(west) {
        for l in w.root.special_links.iter().flatten() {
            if l.area_id2 as u32 == nm.area_id {
                assert!((l.poly_id2 as usize) < p.len());
            }
        }
    }
    assert!(ed.undo().is_some());
    assert!(Arc::ptr_eq(&ed.navmesh(name).unwrap().root, &old));
}

/// A box across the border of Valentine's two cells (x = -300), shown first
/// and then applied: both cells change, their border polygons keep the
/// stretches the other cell's meet, and the street is still walkable from
/// one cell to the other through them.
#[test]
fn navmesh_made_across_cells() {
    use rf_editor::navgen::{Settings, stitch::Region};
    use rf_formats::formats::ynv::{self, poly_flags};
    use std::collections::{HashMap, HashSet};
    let Some(mut ed) = editor() else { return };
    let at = [-300.0, 790.0, 118.0];
    settle(&mut ed, at);
    let (west, east) = (rf_formats::hash::joaat("navmesh[309][333]"), rf_formats::hash::joaat("navmesh[312][333]"));
    let old_west = ed.open_navmesh(west).unwrap().root.clone();
    let old_east = ed.open_navmesh(east).unwrap().root.clone();
    let region =
        Region { min: glam::Vec2::new(-312.0, 780.0), max: glam::Vec2::new(-290.0, 800.0), z_min: 108.0, z_max: 135.0 };

    // Made, not applied: the documents are as they were.
    let made = ed.make_navmesh(region, &Settings::default()).unwrap();
    let g = &made.generated;
    eprintln!(
        "{:?}: {} triangles, {} added, {} removed, {} pieces, {} border polygons, links {} moved {} dropped, next cells' {} moved {} lost",
        g.navmeshes,
        g.triangles,
        g.stitched.added,
        g.stitched.removed,
        g.stitched.pieces,
        g.stitched.borders,
        g.stitched.links_moved,
        g.stitched.links_dropped,
        g.neighbour_links,
        g.neighbour_links_lost
    );
    assert_eq!(g.navmeshes.len(), 2);
    assert!(g.stitched.borders > 2);
    assert!(Arc::ptr_eq(&ed.navmesh(west).unwrap().root, &old_west));
    assert!(made.navmesh(west).is_some() && made.navmesh(east).is_some());
    ed.apply_made_navmesh(made).unwrap();
    let (new_west, new_east) = (ed.navmesh(west).unwrap().root.clone(), ed.navmesh(east).unwrap().root.clone());

    // A navmesh's polygons: corners and the polygon across each edge.
    struct Mesh {
        corners: Vec<Vec<Vec3>>,
        across: Vec<Vec<Option<usize>>>,
        border: Vec<bool>,
    }
    let mesh = |nm: &ynv::Navmesh| {
        let (v, i, p, e) =
            (nm.vertex_positions().unwrap(), nm.indices().unwrap(), nm.polygons().unwrap(), nm.edges().unwrap());
        let corners: Vec<Vec<Vec3>> = p
            .iter()
            .map(|q| (0..q.index_count() as usize).map(|k| Vec3::from(q.vertex(k, &v, &i))).collect())
            .collect();
        let across = p
            .iter()
            .map(|q| {
                (0..q.index_count() as usize)
                    .map(|k| {
                        let x = e[q.index_id as usize + k];
                        let own = nm.adj_area_ids.get(x.area_id1() as usize) == Some(&nm.area_id);
                        (own && x.poly_id1() != 0x7FFF).then(|| x.poly_id1() as usize)
                    })
                    .collect()
            })
            .collect();
        let border = p.iter().map(|q| q.flags() & poly_flags::ZERO_AREA_STITCH_POLY_DLC != 0).collect();
        Mesh { corners, across, border }
    };
    let key = |p: Vec3| ((p.x * 20.0).round() as i64, (p.y * 20.0).round() as i64);
    // The stretches the border polygons on x = -300 face out along, near the
    // box (from y0 to y1).
    type Stretch = ((i64, i64), (i64, i64));
    let stretches = |m: &Mesh, out: f32, y0: f32, y1: f32| -> HashSet<Stretch> {
        let mut s = HashSet::new();
        for (c, b) in m.corners.iter().zip(&m.border) {
            if !b || !c.iter().all(|p| (p.x + 300.0).abs() < 0.01) || c.iter().all(|p| p.y < y0 || p.y > y1) {
                continue;
            }
            for k in 0..c.len() {
                let (a, b) = (c[k], c[(k + 1) % c.len()]);
                // Left of the edge is out of the cell.
                if (b - a).truncate().perp().x * out > 0.0 {
                    let (ka, kb) = (key(a), key(b));
                    s.insert(if ka < kb { (ka, kb) } else { (kb, ka) });
                }
            }
        }
        s
    };
    let (mw0, me0, mw, me) = (mesh(&old_west), mesh(&old_east), mesh(&new_west), mesh(&new_east));
    assert_eq!(
        stretches(&mw, 1.0, 770.0, 810.0),
        stretches(&mw0, 1.0, 770.0, 810.0),
        "the west cell's stretches changed"
    );
    assert_eq!(
        stretches(&me, -1.0, 770.0, 810.0),
        stretches(&me0, -1.0, 770.0, 810.0),
        "the east cell's stretches changed"
    );
    // Where the box is, they meet (further on, the game's own don't always:
    // another level?).
    assert_eq!(
        stretches(&mw, 1.0, 781.0, 799.0),
        stretches(&me, -1.0, 781.0, 799.0),
        "the cells' stretches don't meet"
    );

    // Joined both ways in each cell.
    for m in [&mw, &me] {
        for (pi, a) in m.across.iter().enumerate() {
            for q in a.iter().flatten() {
                assert!(m.across[*q].contains(&Some(pi)), "{pi} -> {q} not back");
            }
        }
    }

    // From the street west of the box (in the west cell) to the street east
    // of it (in the east cell), crossing between the cells' border polygons
    // by the stretch they share, as the game does when it loads them.
    let nearest = |m: &Mesh, at: Vec3| {
        (0..m.corners.len())
            .filter(|&i| !m.border[i] && m.corners[i].len() >= 3)
            .min_by(|&a, &b| {
                let c = |i: usize| m.corners[i].iter().sum::<Vec3>() / m.corners[i].len() as f32;
                c(a).distance(at).total_cmp(&c(b).distance(at))
            })
            .unwrap()
    };
    let meshes = [&mw, &me];
    let mut by_stretch: HashMap<Stretch, Vec<(usize, usize)>> = HashMap::new();
    for (mi, (m, out)) in meshes.iter().zip([1.0f32, -1.0]).enumerate() {
        for (pi, (c, b)) in m.corners.iter().zip(&m.border).enumerate() {
            if !b || !c.iter().all(|p| (p.x + 300.0).abs() < 0.01) {
                continue;
            }
            for k in 0..c.len() {
                let (a, b) = (c[k], c[(k + 1) % c.len()]);
                if (b - a).truncate().perp().x * out > 0.0 {
                    let (ka, kb) = (key(a), key(b));
                    by_stretch.entry(if ka < kb { (ka, kb) } else { (kb, ka) }).or_default().push((mi, pi));
                }
            }
        }
    }
    let from = (0, nearest(&mw, Vec3::new(-318.0, 793.0, 117.0)));
    let to = (1, nearest(&me, Vec3::new(-284.0, 793.0, 117.4)));
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    let mut stack = vec![from];
    while let Some((mi, pi)) = stack.pop() {
        if !seen.insert((mi, pi)) {
            continue;
        }
        let m = meshes[mi];
        stack.extend(m.across[pi].iter().flatten().map(|q| (mi, *q)));
        if m.border[pi] {
            let c = &m.corners[pi];
            for k in 0..c.len() {
                let (ka, kb) = (key(c[k]), key(c[(k + 1) % c.len()]));
                if let Some(list) = by_stretch.get(&if ka < kb { (ka, kb) } else { (kb, ka) }) {
                    stack.extend(list.iter().filter(|(o, _)| *o != mi).copied());
                }
            }
        }
    }
    assert!(seen.contains(&to), "no way from the west cell to the east one through the box");

    // Written and read back; one undo brings both back.
    for nm in [&new_west, &new_east] {
        assert_eq!(ynv::read(&ynv::write(nm)).unwrap().polygons(), nm.polygons());
    }
    assert!(ed.undo().is_some());
    assert!(Arc::ptr_eq(&ed.navmesh(west).unwrap().root, &old_west));
    assert!(Arc::ptr_eq(&ed.navmesh(east).unwrap().root, &old_east));

    // Made, then the navmesh changed: not applied.
    let made = ed.make_navmesh(region, &Settings::default()).unwrap();
    let any = rf_editor::navmesh::PolyRef { navmesh: east, index: 0 };
    let had = ed.navmesh_polygon(any).unwrap().flags() & poly_flags::ISOLATED;
    ed.set_polygon_flags(&[any], poly_flags::ISOLATED ^ had, had).unwrap();
    assert!(!Arc::ptr_eq(&ed.navmesh(east).unwrap().root, &old_east));
    assert!(ed.apply_made_navmesh(made).is_err());
}

#[test]
fn move_and_paste_into_an_interior() {
    let Some(mut ed) = editor() else { return };
    let val = ed.world.places().into_iter().find(|(n, _)| n == "Valentine").unwrap().1;
    settle(&mut ed, val);

    // An interior of the game drawn around, and the ymap entity nearest to it
    // that can move (no LOD children, not an interior itself).
    let (instance, _, _) = ed.interiors_around(Vec3::from(val)).into_iter().next().expect("an interior around");
    let at = position(&ed, instance);
    let mut ids: Vec<EntityId> = ed
        .world
        .visible()
        .iter()
        .map(|e| e.id)
        .filter(|id| id.interior_entity == u32::MAX && *id != instance)
        .collect();
    ids.sort_by(|a, b| position(&ed, *a).distance(at).total_cmp(&position(&ed, *b).distance(at)));
    let id = ids
        .into_iter()
        .find(|id| {
            ed.select(vec![*id]);
            ed.is_editable(*id)
                && ed.entity_def(*id).is_some_and(|d| {
                    d.u32("numChildren") == 0 && !rf_editor::placement::is_mlo_instance(d) && d.u64("id") != 0
                })
        })
        .expect("an entity to move");
    let archetype = ed.entity_def(id).unwrap().hash("archetypeName");
    let guid = ed.entity_def(id).unwrap().u64("id");
    let before = position(&ed, id);
    let count = |ed: &Editor| lod::entities(&ed.map(id.node).unwrap().root).len();
    let entities = count(&ed);

    // Moved: out of its ymap, into the interior, where it was.
    assert_eq!(ed.move_into_interior(&[id], instance), Ok(1));
    let moved = ed.selection()[0];
    assert_ne!(moved.interior_entity, u32::MAX);
    assert_eq!(count(&ed), entities - 1);
    let holder = EntityId { interior_entity: u32::MAX, ..moved };
    assert!(rf_editor::placement::is_mlo_instance(ed.entity_def(holder).unwrap()), "the interior's own index followed");
    let def = ed.entity_def(moved).unwrap();
    assert_eq!((def.hash("archetypeName"), def.u64("id")), (archetype, guid));
    assert!((ed.placement(moved).unwrap().position - before).length() < 1e-2);
    ed.world.update(val, 12.0);
    assert!((position(&ed, moved) - before).length() < 1e-2, "the world shows it where it was");
    assert_eq!(ed.edited_types().len(), 1);
    // Already there: nothing to do.
    assert_eq!(ed.move_into_interior(&[moved], holder), Ok(0));
    // An interior can't go in one.
    assert!(ed.move_into_interior(&[holder], holder).is_err());
    // It came with the flags interior entities have.
    assert!(!rf_editor::interior::lacks_usual_flags(ed.entity_def(moved).unwrap()));
    // The game's interiors aren't checked for them, but can be given them.
    assert_eq!(ed.interior_flags(moved), None);
    let given = ed.add_interior_flags(holder).unwrap();
    assert_eq!(rf_editor::interior::lighting(ed.interior_archetype(holder).unwrap()).unflagged, 0);
    if given > 0 {
        ed.undo();
    }
    ed.undo();
    assert_eq!(count(&ed), entities);
    assert!(ed.edited_types().is_empty());

    // Pasted into the interior chosen to place in.
    ed.select(vec![id]);
    ed.copy();
    ed.place_interior = Some(instance);
    ed.paste().unwrap();
    let pasted = ed.selection()[0];
    assert_eq!((pasted.node, pasted.entity), (instance.node, instance.entity));
    assert_ne!(pasted.interior_entity, u32::MAX);
    assert!((ed.placement(pasted).unwrap().position - before).length() < 1e-2);
    assert_eq!(count(&ed), entities, "the copy isn't in the ymap");
    assert!(!rf_editor::interior::lacks_usual_flags(ed.entity_def(pasted).unwrap()));
    ed.undo();
    assert!(ed.edited_types().is_empty());
}

/// Valentine saloon's ambient mask volume zone, as the in-game test had it
/// (every item switched off), with an item deleted, one copied and moved:
/// undo, saving into a project with its textures, opening it again, and an
/// autosave put back.
#[test]
fn amv_zone_edit_save_and_reopen() {
    use rf_editor::AmvRef;
    use rf_formats::formats::ytd::TextureDictionary;
    let Some(mut ed) = editor() else { return };
    let game = ed.open_amv_zone(13).unwrap().root.clone();
    let n = ed.amv_zone(13).unwrap().len() as u32;
    assert_eq!(n, 29);
    let all: Vec<AmvRef> = (0..n).map(|index| AmvRef { zone: 13, index }).collect();
    let enabled = |ed: &Editor| all.iter().filter(|r| ed.amv_item(**r).is_some_and(|i| i.bool("enabled"))).count();
    let on = enabled(&ed);
    assert!(on > 20);

    assert!(ed.set_amv_enabled(&all, false).unwrap());
    assert_eq!(enabled(&ed), 0);
    // Nothing to change: no step.
    assert!(!ed.set_amv_enabled(&all, false).unwrap());
    ed.undo();
    assert!(Arc::ptr_eq(&ed.amv_zone(13).unwrap().root, &game));
    ed.redo();
    assert_eq!(enabled(&ed), 0);

    // The first deleted, the next copied and moved a metre.
    let first = AmvRef { zone: 13, index: 0 };
    let source_uuid = ed.amv_item(AmvRef { zone: 13, index: 1 }).unwrap().u64("uuid");
    assert_eq!(ed.delete_amv_items(&[first]).unwrap(), 1);
    assert_eq!(ed.amv_zone(13).unwrap().len(), 28);
    let copy = ed.duplicate_amv_items(&[first]).unwrap()[0];
    assert_eq!(copy, AmvRef { zone: 13, index: 28 });
    let copy_uuid = ed.amv_item(copy).unwrap().u64("uuid");
    assert_ne!(copy_uuid, source_uuid);
    assert!(!ed.amv_moved(first));
    let mut p = ed.amv_placement(copy).unwrap();
    p.position.x += 1.0;
    ed.set_amv_placements("Move", &[(copy, p)]).unwrap();
    assert!(ed.amv_moved(copy));

    // Saved with the project: the zone and its textures, the copy's among them.
    let dir = tempfile::tempdir().unwrap();
    let proj = dir.path().join("amv.rfproj");
    ed.new_project(&proj).unwrap();
    assert!(ed.save_all().unwrap().is_empty());
    let (ymt, ytd) = (dir.path().join("amv_zone_13.ymt"), dir.path().join("amv_zone_13.ytd"));
    assert!(ymt.exists() && ytd.exists());
    let dict = rf_formats::rsc8::read_resource(&std::fs::read(&ytd).unwrap(), |r, _| {
        TextureDictionary::read(r, &HashIndex::new())
    })
    .unwrap();
    let names: Vec<String> =
        dict.textures.unwrap().into_iter().flatten().filter_map(|t| t.name().map(str::to_owned)).collect();
    assert!(names.contains(&format!("{copy_uuid}_0")) && names.contains(&format!("{copy_uuid}_1")));
    assert!(names.contains(&format!("{source_uuid}_0")));

    // Opened again.
    ed.close_project();
    assert!(ed.amv_zone(13).is_none());
    let problems = ed.open_project(&proj).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let entries = ed.project_entries();
    let names: Vec<(&str, bool)> = entries.iter().map(|e| (e.name.as_str(), e.dirty)).collect();
    assert_eq!(names, [("amv_zone_13.ytd", false), ("amv_zone_13.ymt", false)]);
    assert_eq!(ed.amv_zone(13).unwrap().len(), 29);
    assert!(ed.amv_moved(copy));
    assert_eq!(ed.amv_item(copy).unwrap().u64("uuid"), copy_uuid);

    // A change autosaved, undone, and put back.
    ed.set_amv_enabled(&[first], true).unwrap();
    let saves = dir.path().join("autosave");
    assert_eq!(ed.autosave(&saves, Some(&proj)).unwrap(), 1);
    ed.undo();
    assert!(!ed.amv_item(first).unwrap().bool("enabled"));
    assert_eq!(ed.restore_autosave(&saves).unwrap(), 1);
    assert!(ed.amv_item(first).unwrap().bool("enabled"));
    assert!(ed.has_unsaved());
}

/// The five birches of the in-game test (#41) deleted from Valentine's
/// trees and an oak placed in a new ymap: the export's collision cuts the
/// birches out of the cell's prebaked collision, every piece of them, and
/// bakes the oak's.
#[test]
fn prop_collision_cut_and_baked() {
    use rf_editor::prebake;
    use rf_formats::formats::ybn;
    let Some(mut ed) = editor() else { return };
    let trees = rf_formats::hash::joaat("l_09__trees_3");
    assert!(ed.open_map(trees), "Valentine's trees");
    let root = ed.map(trees).unwrap().root.clone();
    let tall = |a: u32| ed.data().archetypes.get(&a).is_some_and(|x| x.bb_max[2] - x.bb_min[2] > 12.0);
    let felled: Vec<rf_editor::EntityId> = rf_world::batch::batch_list(&root, false)
        .into_iter()
        .flatten()
        .enumerate()
        .flat_map(|(b, batch)| {
            let batch = batch.as_ref()?;
            let a = batch.hash("archetypeName");
            let list = rf_world::batch::instance_list(batch)?;
            Some(
                list.iter()
                    .enumerate()
                    .filter_map(|(i, item)| {
                        let m = rf_world::batch::instance_transform(batch, false, item.as_ref()?);
                        let at = glam::Vec2::new(m[12], m[13]);
                        (at.distance(glam::Vec2::new(-253.0, 867.0)) < 9.0).then_some((a, b, i))
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .filter(|(a, _, _)| tall(*a))
        .map(|(_, b, i)| rf_editor::EntityId::instance(trees, false, b as u32, i as u32))
        .collect();
    assert_eq!(felled.len(), 5);
    ed.select(felled);
    ed.delete_selected().unwrap();

    ed.new_map("rf_test_props").unwrap();
    let oak = rf_formats::hash::joaat("p_tree_engoak_01");
    let at = Placement { position: Vec3::new(-300.0, 790.0, 116.8), ..Default::default() };
    ed.place(oak, at).unwrap();

    let c = ed.batch_collision().unwrap();
    let names: Vec<&str> = c.files.iter().map(|(n, _)| n.as_str()).collect();
    eprintln!("{names:?}: {} cut, {} baked, {} left", c.cut, c.baked, c.left);
    assert!(names.contains(&"l_09__static_instance_12.ybn") && names.contains(&"hi@l_09__static_instance_7.ybn"));
    assert_eq!(c.cut, 1122);
    assert_eq!((c.baked, c.left), (1, 0));
    let baked = |n: &str| {
        let bytes = &c.files.iter().find(|(f, _)| f == n).unwrap().1;
        prebake::pieces(&ybn::read(bytes).unwrap(), glam::Mat4::IDENTITY)
    };
    let (low, high) = (baked("rf_test_props_props_col.ybn"), baked("hi@rf_test_props_props_col.ybn"));
    assert!(!low.is_empty() && !high.is_empty());
    assert!(high.iter().all(|p| p.flags.type_flags == prebake::WEAPON));
    // Around where it was placed.
    assert!(low.iter().all(|p| p.shape.points()[0].truncate().distance(glam::Vec2::new(-300.0, 790.0)) < 20.0));
    // Undone, nothing's needed.
    ed.undo();
    ed.undo();
    ed.undo();
    let none = ed.batch_collision().unwrap();
    assert!(none.files.is_empty(), "{:?}", none.files.iter().map(|f| &f.0).collect::<Vec<_>>());
}

/// The grass brush near Valentine: erasing the disc of the in-game test
/// (#41) in a stroke, painting a street patch into a new ymap, filling up to
/// the density and no more, a patch further off growing the batch's box
/// with the first patch kept where it was, nothing on a boardwalk.
#[test]
fn grass_brush_erases_and_paints() {
    use rf_editor::grass::GrassBrush;
    use rf_world::batch::{batch_list, instance_list, instance_transform};
    let Some(mut ed) = editor() else { return };
    let started = Instant::now();
    let types = ed.grass_archetypes().to_vec();
    eprintln!("{} grass archetypes in {:?}", types.len(), started.elapsed());
    let med = rf_formats::hash::joaat("rdr_grass_med_aa");
    assert!(types.iter().any(|(h, _)| *h == med));

    // Erasing: everything in 7 m at full strength, in one step.
    let erase_at = Vec3::new(-414.0, 746.0, 113.4);
    settle(&mut ed, erase_at.to_array());
    let near = |ed: &Editor, at: Vec3, r: f32| {
        ed.world
            .visible_batches()
            .iter()
            .filter(|v| v.batch.grass)
            .map(|v| {
                (0..v.batch.len())
                    .filter(|&i| {
                        let m = v.batch.transform(i);
                        glam::Vec2::new(m[12], m[13]).distance(at.truncate()) < r
                    })
                    .count()
            })
            .sum::<usize>()
    };
    let before = near(&ed, erase_at, 6.5);
    assert!(before > 100, "{before}");
    let brush = GrassBrush { radius: 7.0, strength: 1.0, falloff: 0.0, ..Default::default() };
    let gone = ed.erase_grass(erase_at, &brush, 1).unwrap() + ed.erase_grass(erase_at, &brush, 2).unwrap();
    assert!(gone >= before, "{gone} < {before}");
    ed.end_stroke("Erase grass");
    ed.world.update(erase_at.to_array(), 12.0);
    assert_eq!(near(&ed, erase_at, 6.5), 0);
    assert_eq!(ed.undo_labels().last(), Some("Erase grass"));
    ed.undo();
    ed.world.update(erase_at.to_array(), 12.0);
    assert_eq!(near(&ed, erase_at, 6.5), before);

    // Painting on Valentine's main street, into a new ymap.
    let street = Vec3::new(-330.0, 790.0, 116.0);
    settle(&mut ed, street.to_array());
    ed.new_map("rf_test_grass").unwrap();
    let target = rf_formats::hash::joaat("rf_test_grass");
    let brush =
        GrassBrush { radius: 3.0, strength: 1.0, falloff: 0.0, density: 3.0, types: vec![med], terrain_only: true };
    let made = ed.paint_grass(street, &brush, 7).unwrap();
    ed.end_stroke("Paint grass");
    let wanted = (std::f32::consts::PI * 9.0 * 3.0) as usize;
    // Some points fall on the boardwalk's edge, and some of the game's grass is there.
    assert!(made > wanted / 2 && made <= wanted + 1, "{made} of {wanted}");
    let placed = |ed: &Editor| -> Vec<Vec3> {
        let root = &ed.map(target).unwrap().root;
        let batch = batch_list(root, true).unwrap()[0].as_ref().unwrap();
        instance_list(batch)
            .unwrap()
            .iter()
            .flatten()
            .map(|i| {
                let m = instance_transform(batch, true, i);
                Vec3::new(m[12], m[13], m[14])
            })
            .collect()
    };
    let first = placed(&ed);
    assert_eq!(first.len(), made);
    // The world draws it.
    ed.world.update(street.to_array(), 12.0);
    let shown: Vec<usize> = ed
        .world
        .visible_batches()
        .iter()
        .filter(|v| v.key.0 == target && v.batch.grass)
        .map(|v| v.batch.len())
        .collect();
    assert_eq!(shown, [made], "the painted batch in view");
    // Every instance in a cell of its grid: what's drawn is by cell.
    let v = ed.world.visible_batches().iter().find(|v| v.key.0 == target && v.batch.grass).unwrap();
    let in_cells: u32 = v.batch.cells.iter().map(|c| c.end - c.start).sum();
    eprintln!("{} cells, {in_cells} instances in them, box {:?}", v.batch.cells.len(), v.batch.bounds);
    assert_eq!(in_cells as usize, made, "instances in the grid's cells");
    // On the ground: the street is at about 116 m there.
    assert!(first.iter().all(|p| p.truncate().distance(street.truncate()) <= 3.01 && (p.z - 116.0).abs() < 1.5));
    // Filled up already: another dab adds next to nothing.
    let again = ed.paint_grass(street, &brush, 8).unwrap();
    ed.end_stroke("Paint grass");
    assert!(again < made / 10, "{again} more");
    // Further off: the batch's box grows, and the first patch stays put.
    let off = Vec3::new(-300.0, 789.0, 117.0);
    let more = ed.paint_grass(off, &brush, 9).unwrap();
    ed.end_stroke("Paint grass");
    assert!(more > 0);
    let now = placed(&ed);
    for (a, b) in first.iter().zip(&now) {
        assert!(a.distance(*b) < 0.01, "{a} moved to {b}");
    }
    // A boardwalk, with only the ground's materials: none.
    let boardwalk = ed.ground_at(glam::Vec2::new(-330.0, 801.0), 118.0).unwrap();
    eprintln!("at the boardwalk: {boardwalk:?}");
    if !boardwalk.terrain {
        let none = ed.paint_grass(boardwalk.position, &GrassBrush { radius: 0.5, ..brush.clone() }, 10).unwrap();
        assert_eq!(none, 0);
    }
    eprintln!("painted {made}, then {again}, then {more}; in {:?}", started.elapsed());
}

/// The tree and plant brush near Valentine: erasing the birches of #41's
/// test in a stroke (undone), painting oaks in a meadow into a new ymap, no
/// two nearer than the spacing nor near what's there, upright, in the scale
/// range, and no more on a second dab.
#[test]
fn prop_brush_erases_and_paints() {
    use rf_editor::props::PropBrush;
    let Some(mut ed) = editor() else { return };
    let oak = rf_formats::hash::joaat("p_tree_engoak_01");
    let props = ed.prop_archetypes().to_vec();
    eprintln!("{} prop archetypes", props.len());
    assert!(props.iter().any(|(h, _)| *h == oak));
    assert!(!props.iter().any(|(h, _)| *h == rf_formats::hash::joaat("rdr_grass_med_aa")));
    let in_view = |ed: &Editor, at: glam::Vec2, r: f32| -> Vec<(u32, glam::Mat4)> {
        ed.world
            .visible_batches()
            .iter()
            .filter(|v| !v.batch.grass)
            .flat_map(|v| {
                (0..v.batch.len()).map(|i| (v.batch.archetype, glam::Mat4::from_cols_array(&v.batch.transform(i))))
            })
            .filter(|(_, m)| m.w_axis.truncate().truncate().distance(at) < r)
            .collect()
    };

    // Erasing all of it around the felled birches.
    let fell = Vec3::new(-253.0, 867.0, 125.5);
    settle(&mut ed, fell.to_array());
    let before = in_view(&ed, fell.truncate(), 8.5).len();
    assert!(before >= 5, "{before}");
    let brush = PropBrush { radius: 9.0, strength: 1.0, falloff: 0.0, ..Default::default() };
    let gone = ed.erase_props(fell, &brush, 3).unwrap();
    ed.end_stroke("Erase trees and plants");
    ed.world.update(fell.to_array(), 12.0);
    assert_eq!(in_view(&ed, fell.truncate(), 8.5).len(), 0, "{gone} erased");
    ed.undo();
    ed.world.update(fell.to_array(), 12.0);
    assert_eq!(in_view(&ed, fell.truncate(), 8.5).len(), before);

    // Painting oaks in the meadow of #41's grass test, into a new ymap.
    let meadow = Vec3::new(-414.0, 746.0, 113.4);
    settle(&mut ed, meadow.to_array());
    ed.new_map("rf_test_oaks").unwrap();
    let brush = PropBrush {
        radius: 15.0,
        strength: 1.0,
        falloff: 0.0,
        spacing: 6.0,
        types: vec![(oak, 1.0)],
        scale: [0.9, 1.1],
        ..Default::default()
    };
    let there = in_view(&ed, meadow.truncate(), 21.0);
    let made = ed.paint_props(meadow, &brush, 11).unwrap();
    ed.end_stroke("Paint trees and plants");
    ed.world.update(meadow.to_array(), 12.0);
    let now = in_view(&ed, meadow.truncate(), 21.0);
    eprintln!("{made} oaks painted, {} props there before", there.len());
    assert!(made >= 5, "{made}");
    assert_eq!(now.len(), there.len() + made);
    let new: Vec<glam::Mat4> =
        now.iter().filter(|(a, m)| *a == oak && !there.iter().any(|(_, t)| t == m)).map(|(_, m)| *m).collect();
    assert_eq!(new.len(), made);
    for (k, m) in new.iter().enumerate() {
        let p = m.w_axis.truncate();
        assert!(p.truncate().distance(meadow.truncate()) <= 15.01);
        let s = m.x_axis.truncate().length();
        assert!((0.89..=1.11).contains(&s), "scale {s}");
        assert!(m.z_axis.truncate().normalize().z > 0.999, "upright");
        for (a, other) in now.iter() {
            let o = other.w_axis.truncate();
            if o != p {
                assert!(
                    o.truncate().distance(p.truncate()) >= 5.99,
                    "oak {k} {} m from a {}",
                    o.distance(p),
                    ed.hashes().name(*a)
                );
            }
        }
    }
    // Filled already: no room for more.
    let again = ed.paint_props(meadow, &brush, 12).unwrap();
    ed.end_stroke("Paint trees and plants");
    assert!(again <= made / 4, "{again} more");
}

#[test]
fn light_hours_set_and_undone() {
    use rf_editor::light_hours::ALWAYS;
    let Some(mut ed) = editor() else { return };
    let val = ed.world.places().into_iter().find(|(n, _)| n == "Valentine").unwrap().1;
    settle(&mut ed, val);
    // A lamp on by night only, in a ymap and in an interior: the archetype's lights come from the game's ytyp.
    let night = |ed: &Editor, id: &EntityId| {
        let archetype = ed.world.entity(*id).map(|e| e.archetype).unwrap_or_default();
        let lights = ed.data().archetypes.get(&archetype).and_then(|a| a.lights.clone());
        id.batch_instance().is_none()
            && ed.world.entity_lights(*id).is_none()
            && lights.is_some_and(|l| l.iter().all(|l| l.time_flags & ALWAYS != ALWAYS && l.id != 0))
    };
    let ids: Vec<EntityId> = ed.world.visible().iter().map(|e| e.id).collect();
    let outdoors = ids.iter().copied().find(|id| id.interior_entity == u32::MAX && night(&ed, id));
    let indoors = ids.iter().copied().find(|id| id.interior_entity != u32::MAX && night(&ed, id));
    assert!(outdoors.is_some() || indoors.is_some(), "no lamp on by night only in Valentine");
    for id in [outdoors, indoors].into_iter().flatten() {
        let archetype = ed.world.entity(id).unwrap().archetype;
        let of_archetype = ed.data().archetypes[&archetype].lights.clone().unwrap();
        ed.set_light_hours(&[id], Some(ALWAYS));
        let own = ed.world.entity_lights(id).expect("its own lights");
        assert_eq!(own.len(), of_archetype.len());
        assert!(own.iter().all(|l| l.time_flags == ALWAYS && of_archetype.iter().any(|a| a.id == l.overrides)));
        let shown = rf_game::lights::entity_lights(&of_archetype, &own);
        assert_eq!(shown.len(), of_archetype.len());
        assert!(shown.iter().all(|l| l.active_at(12)));
        // Noon only, then back to the archetype's, then all of it undone.
        ed.set_light_hours(&[id], Some(1 << 12));
        assert!(ed.world.entity_lights(id).unwrap().iter().all(|l| l.time_flags == 1 << 12));
        ed.set_light_hours(&[id], None);
        assert!(ed.world.entity_lights(id).is_none());
        ed.undo();
        assert!(ed.world.entity_lights(id).is_some());
        ed.undo();
        ed.undo();
        assert!(ed.world.entity_lights(id).is_none());
    }
}
