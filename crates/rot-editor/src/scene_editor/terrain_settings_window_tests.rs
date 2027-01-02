//! Terrain Settings on a real project folder: what each button writes.
use super::super::component_terrain::tests::{create, editor, settle, wait};
use super::*;
use crate::workspace::Action;
use rot_assets::{TerrainNoise, TerrainShape};
use rot_scene::component_scene::{ComponentSession, MeshLodLevel};
use std::time::{Duration, Instant};

const FILE: &str = "Assets/Terrain.terrain";
const SECOND: &str = "Assets/Terrain 2.terrain";

/// An editor on a new terrain with the window open, and the terrain's object.
fn opened(root: &Path, ctx: &egui::Context) -> (ComponentWorkspace, String) {
    let mut editor = editor(root);
    create(&mut editor, ctx);
    let object = editor.selection.iter().next().unwrap().clone();
    open(&mut editor, &object);
    (editor, object)
}

fn open(editor: &mut ComponentWorkspace, object: &str) {
    editor.select(Some(object.into()));
    editor.refresh();
    editor.close_terrain_settings();
    editor.command(Action::TerrainSettings);
    assert_eq!(editor.error, None);
    editor.update_terrain_settings();
    assert!(window(editor).draft.is_some(), "{:?}", window(editor).error);
}

fn window(editor: &mut ComponentWorkspace) -> &mut Open {
    editor.terrain_settings.open.as_mut().expect("it is open")
}

/// Wait for the asset worker's answer to a button, and give its error.
fn answered(editor: &mut ComponentWorkspace, ctx: &egui::Context) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while editor.terrain_settings.busy() || editor.asset_import.is_some() {
        assert!(Instant::now() < deadline, "the asset worker never answered");
        editor.asset_import_frame(ctx, false);
        editor.poll_assets(ctx);
        std::thread::sleep(Duration::from_millis(2));
    }
    settle(editor, ctx);
    editor.update_terrain_settings();
    window(editor).error.clone()
}

/// The window says so as plain text: nothing went wrong, so there is no error
/// in it, in the status bar, in the Console or in the Sculpt Terrain bar.
fn check_meets_already(editor: &mut ComponentWorkspace, ctx: &egui::Context) {
    assert_eq!(answered(editor, ctx), None);
    assert_eq!(window(editor).note, Some(Text::TerrainMatchSame));
    assert_eq!(editor.asset_import_error, None);
    assert_eq!(editor.error, None);
}

fn bytes(root: &Path, file: &str) -> Vec<u8> {
    std::fs::read(root.join(file)).unwrap()
}

fn terrain(root: &Path, file: &str) -> Terrain {
    Terrain::parse(&bytes(root, file)).unwrap()
}

fn object(editor: &ComponentWorkspace, id: &str) -> ObjectNode {
    let mut objects = editor.session.scene().objects.iter();
    objects.find(|one| one.id == id).unwrap().clone()
}

fn put(editor: &mut ComponentWorkspace, object: ObjectNode) {
    let revision = editor.session.revision();
    editor.session.put_object(revision, object).unwrap();
    editor.refresh();
}

/// Cover the open window's terrain with hills and paint of its own.
fn shape(editor: &mut ComponentWorkspace, ctx: &egui::Context, seed: u32) {
    let source = window(editor).source.clone();
    let shape = TerrainShape::Noise {
        noise: TerrainNoise {
            seed,
            size: 30.0,
            ..TerrainNoise::DEFAULT
        },
        height: 3.0,
    };
    let edit = TerrainEdit::Shape {
        source,
        shape: Some(shape),
        paint: Some(rot_assets::TerrainPaintRules {
            ground: 1,
            steep: 2,
            steep_from: 12.0,
            high: 3,
            high_from: 3.5,
        }),
    };
    assert!(editor.submit_terrain_settings(Ok(edit)));
    assert_eq!(answered(editor, ctx), None);
}

/// Both files hold the same edge between them, and the ground goes on
/// through it with one slope.
fn check_joined(west: &Terrain, east: &Terrain) {
    let last = west.columns - 1;
    for row in 0..west.rows {
        let (here, there) = (row * west.columns, row * east.columns);
        assert_eq!(west.heights[here + last], east.heights[there], "{row}");
        let paint = |terrain: &Terrain, at: usize| terrain.weights.as_ref().unwrap()[at];
        assert_eq!(paint(west, here + last), paint(east, there), "{row}");
        let rise = |terrain: &Terrain, at: usize| {
            i32::from(terrain.heights[at + 1]) - i32::from(terrain.heights[at])
        };
        assert_eq!(rise(west, here + last - 1), rise(east, there), "{row}");
    }
}

#[test]
fn match_edges_joins_heights_slope_and_paint_in_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, first) = opened(dir.path(), &ctx);
    shape(&mut editor, &ctx, 1);
    editor.add_terrain_neighbor(TerrainSide::East);
    assert_eq!(answered(&mut editor, &ctx), None);
    let second = editor.selection.iter().next().unwrap().clone();
    assert_ne!(second, first);
    // The new terrain gets hills of its own, so the edges part.
    open(&mut editor, &second);
    shape(&mut editor, &ctx, 2);
    let (west, parted) = (bytes(dir.path(), FILE), bytes(dir.path(), SECOND));
    let edge = |terrain: Terrain| terrain.height_at(0, 60);
    assert_ne!(
        edge(terrain(dir.path(), SECOND)),
        terrain(dir.path(), FILE).height_at(128, 60)
    );

    let steps = editor.session.history_position().0;
    editor.match_open_terrain(None);
    assert_eq!(answered(&mut editor, &ctx), None);
    check_joined(&terrain(dir.path(), FILE), &terrain(dir.path(), SECOND));
    assert_eq!(
        bytes(dir.path(), FILE),
        west,
        "only the selected file changes"
    );
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert_eq!(editor.session.history_label(true), Some("Match Edges"));
    let matched = bytes(dir.path(), SECOND);

    // Once is enough.
    editor.match_open_terrain(None);
    check_meets_already(&mut editor, &ctx);
    assert_eq!(editor.session.history_position().0, steps + 1);

    editor.command(Action::Undo);
    assert_eq!(editor.error, None);
    assert_eq!(bytes(dir.path(), SECOND), parted);
    settle(&mut editor, &ctx);
    editor.command(Action::Redo);
    assert_eq!(editor.error, None);
    assert_eq!(bytes(dir.path(), SECOND), matched);
}

#[test]
fn the_long_valley_sample_opens_as_neighbors_that_meet_already() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/long-valley");
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    std::fs::create_dir(dir.path().join("Assets")).unwrap();
    for entry in std::fs::read_dir(sample.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        let to = dir.path().join("Assets").join(entry.file_name());
        std::fs::copy(entry.path(), to).unwrap();
    }
    let path = dir.path().join("long-valley.scene.json");
    std::fs::copy(sample.join("long-valley.scene.json"), &path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(crate::workspace::Workspace::at_for_test(
        dir.path().join("editor.json"),
    ));
    let ready = |editor: &ComponentWorkspace| editor.assets.is_some();
    wait(&mut editor, &ctx, "the project is read", &ready);
    settle(&mut editor, &ctx);
    let steps = editor.session.history_position();
    for (object, file) in [
        ("west", "Assets/West.terrain"),
        ("east", "Assets/East.terrain"),
    ] {
        let before = bytes(dir.path(), file);
        open(&mut editor, object);
        assert_eq!(&*window(&mut editor).source, file);
        editor.match_open_terrain(None);
        check_meets_already(&mut editor, &ctx);
        assert!(bytes(dir.path(), file) == before, "{file} is as it was");
    }
    assert_eq!(editor.session.history_position(), steps);
}

#[test]
fn one_side_is_matched_alone_when_neighbors_differ_at_a_corner() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, first) = opened(dir.path(), &ctx);
    for (side, seed) in [(TerrainSide::East, 1), (TerrainSide::South, 2)] {
        open(&mut editor, &first);
        editor.add_terrain_neighbor(side);
        assert_eq!(answered(&mut editor, &ctx), None);
        let made = editor.selection.iter().next().unwrap().clone();
        open(&mut editor, &made);
        shape(&mut editor, &ctx, seed);
    }
    open(&mut editor, &first);
    shape(&mut editor, &ctx, 3);
    let steps = editor.session.history_position().0;
    editor.match_open_terrain(None);
    let why = answered(&mut editor, &ctx).expect("the two differ");
    assert!(why.contains("Match one side"), "{why}");
    assert_eq!(editor.session.history_position().0, steps);

    let before = terrain(dir.path(), FILE);
    editor.match_open_terrain(Some(TerrainSide::East));
    assert_eq!(answered(&mut editor, &ctx), None);
    let made = terrain(dir.path(), FILE);
    check_joined(&made, &terrain(dir.path(), SECOND));
    let last = (made.rows - 1) * made.columns;
    let left = |terrain: &Terrain| terrain.heights[last..last + 60].to_vec();
    assert_eq!(left(&made), left(&before), "the +Z side stays as it was");
    assert_eq!(editor.session.history_position().0, steps + 1);

    // Nothing stands there.
    editor.match_open_terrain(Some(TerrainSide::West));
    let said = answered(&mut editor, &ctx);
    assert_eq!(said.as_deref(), Some(Text::TerrainMatchNone.plain()));
}

#[test]
fn a_terrain_of_a_scene_open_beside_counts_as_a_neighbor() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, first) = opened(dir.path(), &ctx);
    shape(&mut editor, &ctx, 1);
    editor.add_terrain_neighbor(TerrainSide::East);
    assert_eq!(answered(&mut editor, &ctx), None);
    let second = editor.selection.iter().next().unwrap().clone();
    // The first terrain moves to a scene of its own.
    let mut other = editor.session.scene().clone();
    other.id = "other".into();
    other.objects.retain(|object| object.id == first);
    let path = dir.path().join("other.scene.json");
    other.save_new(&path).unwrap();
    open(&mut editor, &second);
    shape(&mut editor, &ctx, 2);
    let revision = editor.session.revision();
    editor
        .session
        .remove_subtrees(revision, &[first.as_str()])
        .unwrap();
    editor.refresh();
    editor.match_open_terrain(None);
    let said = window(&mut editor).error.clone();
    assert_eq!(said.as_deref(), Some(Text::TerrainMatchNone.plain()));

    editor
        .open_beside(path.clone(), ComponentSession::open(&path).unwrap())
        .unwrap();
    editor.match_open_terrain(None);
    assert_eq!(answered(&mut editor, &ctx), None);
    check_joined(&terrain(dir.path(), FILE), &terrain(dir.path(), SECOND));
    // A side taken in another scene is taken.
    editor.add_terrain_neighbor(TerrainSide::West);
    let said = window(&mut editor).error.clone();
    assert_eq!(said.as_deref(), Some(Text::TerrainNeighborTaken.plain()));
    assert!(!editor.terrain_settings.busy() && editor.terrain_placement.is_none());
}

#[test]
fn apply_resamples_the_file_as_one_undo_step_and_the_window_stays() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, _) = opened(dir.path(), &ctx);
    shape(&mut editor, &ctx, 3);
    let before = bytes(dir.path(), FILE);
    let was = terrain(dir.path(), FILE);
    let steps = editor.session.history_position().0;
    // Nothing is changed yet, so there is nothing to apply.
    editor.apply_terrain_settings();
    assert!(!editor.terrain_settings.busy());

    window(&mut editor).draft = Some(Settings {
        size: [128.0, 64.0],
        height: 20.0,
        samples: [257, 257],
    });
    editor.apply_terrain_settings();
    assert_eq!(answered(&mut editor, &ctx), None);
    let is = terrain(dir.path(), FILE);
    assert_eq!((is.size, is.height), ([128.0, 64.0], 20.0));
    assert_eq!((is.columns, is.rows), (257, 257));
    for (column, row) in [(0, 0), (31, 77), (128, 128)] {
        let apart = is.height_at(column * 2, row * 2) - was.height_at(column, row);
        assert!(apart.abs() < 0.001, "{apart}");
    }
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert_eq!(editor.session.history_label(true), Some("Change Terrain"));
    let shown = window(&mut editor);
    assert_eq!(shown.file, shown.draft);

    // Too low for the ground: the reason is in the window and nothing is
    // written.
    let kept = bytes(dir.path(), FILE);
    window(&mut editor).draft.as_mut().unwrap().height = 0.5;
    editor.apply_terrain_settings();
    let said = answered(&mut editor, &ctx).expect("it is refused");
    assert!(said.contains("The ground reaches"), "{said}");
    assert_eq!(bytes(dir.path(), FILE), kept);

    editor.command(Action::Undo);
    assert_eq!(editor.error, None);
    assert_eq!(bytes(dir.path(), FILE), before);
    settle(&mut editor, &ctx);
    editor.update_terrain_settings();
    let shown = window(&mut editor).draft.unwrap();
    assert_eq!(shown, Settings::of(&was), "the rows follow the file");
}

/// Put `made` in the place of the open window's terrain file.
fn replace(editor: &mut ComponentWorkspace, ctx: &egui::Context, root: &Path, made: &Terrain) {
    let source = window(editor).source.clone();
    let edit = TerrainEdit::Replace {
        before: bytes(root, source.to_str().unwrap()).into(),
        after: made.to_bytes().unwrap().into(),
        label: Text::TerrainSculpt,
        source,
    };
    assert!(editor.submit_terrain_settings(Ok(edit)));
    assert_eq!(answered(editor, ctx), None);
}

#[test]
fn samples_that_would_lose_a_peak_are_refused_and_finer_ones_keep_it() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, _) = opened(dir.path(), &ctx);
    let mut peak = Terrain::flat([8.0; 2], 8.0, 3, 3).unwrap();
    peak.heights[4] = 60_000;
    replace(&mut editor, &ctx, dir.path(), &peak);
    let kept = bytes(dir.path(), FILE);
    let steps = editor.session.history_position();
    window(&mut editor).draft.as_mut().unwrap().samples = [4, 4];
    editor.apply_terrain_settings();
    let said = answered(&mut editor, &ctx).expect("it is refused");
    assert!(said.contains("3 by 3, 5 by 5, 7 by 7"), "{said}");
    assert!(bytes(dir.path(), FILE) == kept);
    assert_eq!(editor.session.history_position(), steps);

    window(&mut editor).draft.as_mut().unwrap().samples = [5, 5];
    editor.apply_terrain_settings();
    assert_eq!(answered(&mut editor, &ctx), None);
    let fine = terrain(dir.path(), FILE);
    assert_eq!((fine.columns, fine.rows), (5, 5));
    assert_eq!(fine.heights[2 * 5 + 2], 60_000);
    assert_eq!(editor.session.history_position().0, steps.0 + 1);
}

#[test]
fn a_join_past_what_the_ground_can_hold_makes_no_file_and_no_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, first) = opened(dir.path(), &ctx);
    editor.add_terrain_neighbor(TerrainSide::East);
    assert_eq!(answered(&mut editor, &ctx), None);
    let second = editor.selection.iter().next().unwrap().clone();
    // 5 units and then 7 at the edge: 9 would come next, of 8 at most.
    open(&mut editor, &first);
    let mut steep = terrain(dir.path(), FILE);
    let last = steep.columns - 1;
    for (index, height) in steep.heights.iter_mut().enumerate() {
        let units = if index % (last + 1) == last { 7.0 } else { 5.0 };
        *height = (units / steep.height * 65_535.0) as u16;
    }
    replace(&mut editor, &ctx, dir.path(), &steep);
    let files = |root: &Path| std::fs::read_dir(root.join("Assets")).unwrap().count();
    let now = |editor: &ComponentWorkspace| {
        (
            files(dir.path()),
            bytes(dir.path(), FILE),
            bytes(dir.path(), SECOND),
            editor.session.history_position(),
            editor.session.scene().objects.len(),
        )
    };
    let before = now(&editor);
    open(&mut editor, &second);
    editor.match_open_terrain(None);
    let said = answered(&mut editor, &ctx).expect("it is refused");
    assert!(said.contains("must reach 9.00"), "{said}");
    assert!(now(&editor) == before);

    // With nothing beside it, the first terrain cannot be carried on either.
    let mut moved = object(&editor, &second);
    moved.transform.translation[0] += 100.0;
    put(&mut editor, moved);
    let before = now(&editor);
    open(&mut editor, &first);
    editor.add_terrain_neighbor(TerrainSide::East);
    let said = answered(&mut editor, &ctx).expect("it is refused");
    assert!(said.contains("rises to 9.00"), "{said}");
    assert!(now(&editor) == before);
    assert!(editor.terrain_placement.is_none() && editor.terrain_beside.is_none());
}

#[test]
fn add_neighbor_stands_edge_to_edge_with_the_same_look_as_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, first) = opened(dir.path(), &ctx);
    let mut turned = object(&editor, &first);
    turned.transform.rotation = [0.0, 0.7, 0.0];
    turned.transform.scale = [2.0, 1.0, 0.5];
    turned.transform.translation = [30.0, -4.0, 9.0];
    turned.layer = 3;
    // A simpler mesh of this ground is none of the new one's.
    for part in &mut turned.components {
        if let Component::MeshRenderer { lod_levels, .. } = &mut part.kind {
            lod_levels.push(MeshLodLevel {
                geometry: Geometry::Cube,
                screen_height: 0.2,
            });
        }
    }
    put(&mut editor, turned.clone());
    open(&mut editor, &first);
    let count = editor.session.scene().objects.len();
    for (made, side) in TerrainSide::ALL.into_iter().enumerate() {
        open(&mut editor, &first);
        let steps = editor.session.history_position().0;
        editor.add_terrain_neighbor(side);
        assert_eq!(answered(&mut editor, &ctx), None);
        assert_eq!(editor.error, None);
        assert_eq!(editor.session.history_position().0, steps + 1);
        assert_eq!(editor.session.history_label(true), Some("Add Neighbor"));
        let new = object(&editor, editor.selection.iter().next().unwrap());
        assert_eq!(new.name, format!("Terrain {}", made + 2));
        assert_eq!((new.layer, new.components.len()), (3, 2));
        assert_eq!(new.transform.rotation, turned.transform.rotation);
        for part in &new.components {
            if let Component::MeshRenderer { lod_levels, .. } = &part.kind {
                assert_eq!(*lod_levels, [], "{side:?}");
            }
        }
        // It stands where Match Edges looks for it, and meets already.
        let beside = editor.terrains_beside(&first);
        let found = beside
            .iter()
            .find(|one| one.0 == side)
            .expect("it is there");
        assert!(found.1.is_ok(), "{found:?}");
        assert_eq!(beside.len(), made + 1);
    }
    assert_eq!(editor.session.scene().objects.len(), count + 4);
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().objects.len(), count + 3);
    assert!(dir.path().join("Assets/Terrain 5.terrain").exists());
}

#[test]
fn a_neighbor_that_cannot_be_joined_says_why() {
    let ours = Footprint {
        size: [64.0, 32.0],
        step: [0.5; 2],
    };
    let at = |x, y, z| DMat4::from_translation(DVec3::new(x, y, z));
    let stands = |place| stands_at(ours, ours, place, [1.0; 2]);
    use TerrainSide::*;
    for (place, side) in [
        (at(-64.0, 1.5, 0.0), West),
        (at(64.0, 1.5, 0.0), East),
        (at(0.0, 1.5, -32.0), North),
        (at(0.0, 1.5, 32.0), South),
    ] {
        assert_eq!(stands(place), Some((side, Ok(1.5))));
    }
    let apart = Some((East, Err(Text::TerrainMatchApart)));
    assert_eq!(stands(at(64.4, 0.0, 0.0)), apart);
    assert_eq!(stands(at(63.6, 0.0, 0.0)), apart);
    assert_eq!(stands(at(64.0, 0.0, 0.5)), apart);
    let turned = at(64.0, 0.0, 0.0) * DMat4::from_rotation_y(std::f64::consts::PI);
    assert_eq!(stands(turned), Some((East, Err(Text::TerrainMatchTurned))));
    let scaled = at(64.0, 0.0, 0.0) * DMat4::from_scale(DVec3::new(1.0, 2.0, 1.0));
    assert_eq!(stands(scaled), Some((East, Err(Text::TerrainMatchTurned))));
    // Only at a corner, on top, or far away is not beside.
    for place in [at(64.0, 0.0, 32.0), at(0.0, 5.0, 0.0), at(70.0, 0.0, 0.0)] {
        assert_eq!(stands(place), None);
    }
}

#[test]
fn flat_terrains_match_only_where_their_edges_touch() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, first) = opened(dir.path(), &ctx);
    // 512 metres a side with a sample every 128.
    let flat = Terrain::flat([512.0; 2], 8.0, 5, 5).unwrap();
    replace(&mut editor, &ctx, dir.path(), &flat);
    editor.add_terrain_neighbor(TerrainSide::East);
    assert_eq!(answered(&mut editor, &ctx), None);
    let second = editor.selection.iter().next().unwrap().clone();
    let edge_to_edge = object(&editor, &second);
    let files = || [FILE, SECOND].map(|file| bytes(dir.path(), file));
    let kept = files();
    // Two metres are little beside the samples, and still a gap to fall into.
    for along_x in [2.0, -2.0, 0.01] {
        let mut apart = edge_to_edge.clone();
        apart.transform.translation[0] += along_x;
        put(&mut editor, apart);
        open(&mut editor, &second);
        let steps = editor.session.history_position();
        for only in [None, Some(TerrainSide::West)] {
            editor.match_open_terrain(only);
            let said = answered(&mut editor, &ctx);
            let wanted = Text::TerrainMatchApart.plain().replace("{side}", "-X");
            assert_eq!(said, Some(wanted), "{along_x}");
            assert_eq!(window(&mut editor).note, None);
        }
        assert_eq!(editor.session.history_position(), steps);
        assert!(files() == kept);
        // It still stands there, so nothing else goes into its place.
        open(&mut editor, &first);
        editor.add_terrain_neighbor(TerrainSide::East);
        let said = answered(&mut editor, &ctx);
        assert_eq!(said.as_deref(), Some(Text::TerrainNeighborTaken.plain()));
    }
    put(&mut editor, edge_to_edge);
    open(&mut editor, &second);
    editor.match_open_terrain(None);
    check_meets_already(&mut editor, &ctx);
}

#[test]
fn a_gap_counts_in_the_world_and_not_in_samples() {
    use TerrainSide::*;
    let at = |x, z| DMat4::from_translation(DVec3::new(x, 0.0, z));
    let ours = Footprint {
        size: [512.0; 2],
        step: [512.0; 2],
    };
    let stands = |place| stands_at(ours, ours, place, [1.0; 2]);
    assert_eq!(stands(at(512.0, 0.0)), Some((East, Ok(0.0))));
    // What 32-bit positions round away is no gap.
    assert_eq!(stands(at(512.0005, 0.0005)), Some((East, Ok(0.0))));
    for place in [at(514.0, 0.0), at(510.0, 0.0), at(512.0, 2.0)] {
        assert_eq!(stands(place), Some((East, Err(Text::TerrainMatchApart))));
    }
    // Under a scale of 100 the same half a millimetre is 5 centimetres.
    for place in [at(512.0005, 0.0), at(512.0, 0.0005)] {
        let side = stands_at(ours, ours, place, [100.0; 2]);
        assert_eq!(side, Some((East, Err(Text::TerrainMatchApart))));
    }
    // Tilted by so little that the edge is 13 mm higher at its far end.
    let tilted = at(512.0, 0.0) * DMat4::from_rotation_x(5e-5);
    assert_eq!(stands(tilted), Some((East, Err(Text::TerrainMatchTurned))));
}

#[test]
fn a_neighbor_stands_at_the_nearest_side_within_that_sides_spacing() {
    use TerrainSide::*;
    let at = |x, z| DMat4::from_translation(DVec3::new(x, 0.0, z));
    // Samples 1 apart along X and 16 along Z.
    let ours = Footprint {
        size: [32.0, 512.0],
        step: [1.0, 16.0],
    };
    let stands = |other, place| stands_at(ours, other, place, [1.0; 2]).map(|one| one.0);
    // 20 samples away along X is not beside. 20 along Z is a little over one.
    for (place, side) in [
        (at(-52.0, 0.0), None),
        (at(52.0, 0.0), None),
        (at(-33.0, 0.0), Some(West)),
        (at(33.0, 0.0), Some(East)),
        (at(0.0, -532.0), Some(North)),
        (at(0.0, 532.0), Some(South)),
    ] {
        assert_eq!(stands(ours, place), side);
    }
    // A short one over most of the north edge, which it is 10 units past. Its
    // end is 20 units from the east edge, and no neighbor of that.
    let short = Footprint {
        size: [32.0, 16.0],
        step: [1.0, 16.0],
    };
    assert_eq!(stands(short, at(12.0, -254.0)), Some(North));
    // Near two sides of a terrain of a few samples, the nearest one counts.
    let few = Footprint {
        size: [2.0; 2],
        step: [1.0; 2],
    };
    for (x, z, side) in [
        (-0.9, -0.6, West),
        (-0.6, -0.9, North),
        (0.9, 0.6, East),
        (0.6, 0.9, South),
    ] {
        let found = stands_at(few, few, at(x, z), [1.0; 2]).map(|one| one.0);
        assert_eq!(found, Some(side), "{x} {z}");
    }
}

#[test]
fn a_disabled_terrain_is_no_neighbor_and_the_same_file_twice_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, first) = opened(dir.path(), &ctx);
    let mut copy = object(&editor, &first);
    copy.id = "copy".into();
    for part in &mut copy.components {
        part.id = format!("copy-{}", part.id);
    }
    copy.transform.translation[0] += 64.0;
    put(&mut editor, copy.clone());
    editor.match_open_terrain(None);
    let said = window(&mut editor).error.clone().expect("it is refused");
    assert_eq!(
        said,
        "The terrain on side +X shows the same file as this one."
    );
    copy.enabled = false;
    put(&mut editor, copy);
    editor.match_open_terrain(None);
    let said = window(&mut editor).error.clone();
    assert_eq!(said.as_deref(), Some(Text::TerrainMatchNone.plain()));
}

fn frame(editor: &mut ComponentWorkspace, ctx: &egui::Context, key: Option<Key>) {
    let events = key.map(|key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    });
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1024.0, 640.0),
        )),
        events: events.into_iter().collect(),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let ctx = ui.ctx().clone();
        editor.show_terrain_settings(&ctx);
    });
    output.textures_delta.clear();
}

#[test]
fn enter_applies_escape_closes_and_the_window_fits_a_small_screen() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    editor_theme::configure(&ctx);
    let (mut editor, _) = opened(dir.path(), &ctx);
    for _ in 0..3 {
        frame(&mut editor, &ctx, None);
    }
    let area = ctx
        .memory(|memory| memory.area_rect(egui::Id::unique("terrain_settings")))
        .expect("the window is drawn");
    assert!(area.width() < 360.0 && area.bottom() < 640.0, "{area:?}");
    window(&mut editor).draft.as_mut().unwrap().samples = [257, 257];
    frame(&mut editor, &ctx, Some(Key::Enter));
    assert!(editor.terrain_settings.busy(), "Enter applies");
    assert_eq!(answered(&mut editor, &ctx), None);
    assert_eq!(terrain(dir.path(), FILE).columns, 257);

    window(&mut editor).focus = true;
    window(&mut editor).draft.as_mut().unwrap().height = 99.0;
    let kept = bytes(dir.path(), FILE);
    for _ in 0..2 {
        frame(&mut editor, &ctx, None);
    }
    frame(&mut editor, &ctx, Some(Key::Escape));
    assert!(editor.terrain_settings.open.is_none(), "Escape closes");
    assert_eq!(bytes(dir.path(), FILE), kept);
}
