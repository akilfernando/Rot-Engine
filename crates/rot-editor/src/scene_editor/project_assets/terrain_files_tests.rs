//! New terrain files and strokes through the project worker, as the editor
//! queues them. Hosted Windows runs these by name.
use super::super::{ProjectAssets, Snapshot};
use super::{
    TerrainEdit, TerrainSettings, NEW_TERRAIN_HEIGHT, NEW_TERRAIN_SAMPLES, NEW_TERRAIN_SIZE,
};
use eframe::egui::Context;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

#[test]
fn sculpting_a_terrain_changes_its_file_and_mesh_and_reports_both_bytes() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    fs::create_dir(root.join("Assets")).unwrap();
    let flat = rot_assets::Terrain {
        size: [16.0, 16.0],
        height: 10.0,
        columns: 9,
        rows: 9,
        heights: vec![0; 81],
        weights: None,
        holes: None,
    };
    let file = root.join("Assets/Field.terrain");
    let first = flat.to_bytes().unwrap();
    fs::write(&file, &first).unwrap();
    let ctx = Context::default();
    let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
    let next = || {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(update) = worker.take_update() {
                break update.unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let mut snapshot = next();
    let run = |snapshot: &Snapshot, action: TerrainEdit| {
        worker
            .edit_terrain(action, snapshot.store.state_identity())
            .unwrap()
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
    };
    let brush = |center: [f32; 2]| rot_assets::TerrainBrush {
        mode: rot_assets::TerrainBrushMode::Raise,
        center,
        radius: 5.0,
        strength: 4.0,
        height: 0.0,
    };
    let top = |snapshot: &Snapshot| {
        let info = snapshot
            .store
            .infos()
            .find(|info| info.source == "Assets/Field.terrain")
            .expect("the terrain is an asset");
        // The middle sample of a 9 by 9 grid.
        snapshot.store.mesh_snapshots()[&info.id].vertices[40].position[1]
    };
    assert_eq!(top(&snapshot), 0.0);
    let stamp = |center| TerrainEdit::Sculpt {
        source: "Assets/Field.terrain".into(),
        brushes: vec![brush(center)],
        picture: None,
    };

    let sculpted = run(&snapshot, stamp([0.0, 0.0]));
    assert!(sculpted.errors.is_empty(), "{:?}", sculpted.errors);
    snapshot = next();
    let second = fs::read(&file).unwrap();
    assert_ne!(second, first);
    assert!((top(&snapshot) - 4.0).abs() < 1e-3, "{}", top(&snapshot));
    // The editor gets both versions of the file for its Undo history.
    let stroke = sculpted.terrain_stroke.expect("the stroke is reported");
    assert_eq!(stroke.source, Path::new("Assets/Field.terrain"));
    assert_eq!((&*stroke.before, &*stroke.after), (&*first, &*second));
    assert_eq!(stroke.label, crate::strings::Text::TerrainSculpt);

    // A stamp that reaches nothing says so and changes nothing.
    let missed = run(&snapshot, stamp([100.0, 0.0]));
    assert_eq!(
        missed.errors,
        [crate::strings::Text::TerrainSculptNothing.plain()],
        "{:?}",
        missed.errors
    );
    assert_eq!(fs::read(&file).unwrap(), second);
    assert!(missed.terrain_stroke.is_none());

    let again = run(&snapshot, stamp([0.0, 0.0]));
    assert!(again.errors.is_empty(), "{:?}", again.errors);
    snapshot = next();
    assert!((top(&snapshot) - 8.0).abs() < 1e-3, "{}", top(&snapshot));
    let stroke = again.terrain_stroke.expect("the stroke is reported");
    assert_eq!(&*stroke.before, &*second);
    assert_eq!(&*stroke.after, &*fs::read(&file).unwrap());

    // A stroke that only paints says so, for its history name.
    let painted = run(
        &snapshot,
        TerrainEdit::Sculpt {
            source: "Assets/Field.terrain".into(),
            brushes: vec![rot_assets::TerrainBrush {
                mode: rot_assets::TerrainBrushMode::Paint { layer: 1 },
                strength: 1.0,
                ..brush([0.0, 0.0])
            }],
            picture: None,
        },
    );
    assert!(painted.errors.is_empty(), "{:?}", painted.errors);
    assert_eq!(
        painted.terrain_stroke.expect("reported").label,
        crate::strings::Text::HistoryPaintTerrain
    );
}

#[test]
fn a_stroke_of_stamps_publishes_once_and_reports_one_stroke() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    fs::create_dir(root.join("Assets")).unwrap();
    let flat = rot_assets::Terrain {
        size: [16.0, 16.0],
        height: 10.0,
        columns: 9,
        rows: 9,
        heights: vec![0; 81],
        weights: None,
        holes: None,
    };
    let file = root.join("Assets/Field.terrain");
    let first = flat.to_bytes().unwrap();
    fs::write(&file, &first).unwrap();
    let ctx = Context::default();
    let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
    let next = || {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(update) = worker.take_update() {
                break update.unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let snapshot = next();
    let run = |snapshot: &Snapshot, action: TerrainEdit| {
        worker
            .edit_terrain(action, snapshot.store.state_identity())
            .unwrap()
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
    };
    let brush = |x: f32| rot_assets::TerrainBrush {
        mode: rot_assets::TerrainBrushMode::Raise,
        center: [x, 0.0],
        radius: 3.0,
        strength: 2.0,
        height: 0.0,
    };
    let stroke = |brushes: Vec<rot_assets::TerrainBrush>| TerrainEdit::Sculpt {
        source: "Assets/Field.terrain".into(),
        brushes,
        picture: None,
    };

    // An empty stroke and one over the cap are refused and write nothing.
    for brushes in [
        Vec::new(),
        vec![brush(0.0); rot_assets::MAX_TERRAIN_STROKE + 1],
    ] {
        let refused = run(&snapshot, stroke(brushes));
        assert_eq!(refused.errors.len(), 1, "{:?}", refused.errors);
        assert!(
            refused.errors[0].contains("1 to 256"),
            "{:?}",
            refused.errors
        );
        assert_eq!(fs::read(&file).unwrap(), first);
    }

    // Three stamps land in order in one write.
    let brushes = vec![brush(-4.0), brush(0.0), brush(4.0)];
    let sculpted = run(&snapshot, stroke(brushes.clone()));
    assert!(sculpted.errors.is_empty(), "{:?}", sculpted.errors);
    next();
    let mut expected = flat.clone();
    for brush in &brushes {
        expected.sculpt(brush).unwrap();
    }
    let written = rot_assets::Terrain::parse(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(written, expected);
    assert!(written.height_at(2, 4) > 0.0 && written.height_at(6, 4) > 0.0);

    // The whole stroke is one before and one after, for one Undo step.
    let stroke = sculpted.terrain_stroke.expect("the stroke is reported");
    assert_eq!(&*stroke.before, &*first);
    assert_eq!(&*stroke.after, &*fs::read(&file).unwrap());
}

#[test]
fn create_terrain_writes_a_height_file_beside_the_image_and_imports_it() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    fs::create_dir(root.join("Assets")).unwrap();
    // A 3 by 2 gray image: black on the left, white on the right.
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 3, 2);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[0, 128, 255, 0, 128, 255])
            .unwrap();
    }
    fs::write(root.join("Assets/Hills.png"), &png).unwrap();
    let ctx = Context::default();
    let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
    let next = || {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(update) = worker.take_update() {
                break update.unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let mut snapshot = next();
    let run = |snapshot: &Snapshot| {
        worker
            .edit_terrain(
                TerrainEdit::Create {
                    image: Some("Assets/Hills.png".into()),
                    settings: TerrainSettings::default(),
                },
                snapshot.store.state_identity(),
            )
            .unwrap()
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
    };
    let created = run(&snapshot);
    assert!(created.errors.is_empty(), "{:?}", created.errors);
    snapshot = next();
    let file = root.join("Assets/Hills.terrain");
    let terrain = rot_assets::Terrain::parse(&fs::read(&file).unwrap()).unwrap();
    assert_eq!((terrain.columns, terrain.rows), (3, 2));
    assert_eq!(
        (terrain.size, terrain.height),
        (NEW_TERRAIN_SIZE, NEW_TERRAIN_HEIGHT)
    );
    assert_eq!(terrain.heights[..3], [0, 32896, 65535]);
    let info = snapshot
        .store
        .infos()
        .find(|info| info.source == "Assets/Hills.terrain")
        .expect("the terrain is an asset");
    assert_eq!(info.kind, rot_assets::AssetKind::Mesh);
    let mesh = &snapshot.store.mesh_snapshots()[&info.id];
    assert_eq!((mesh.vertices.len(), mesh.indices.len()), (6, 12));
    assert_eq!(mesh.vertices[2].position, [32.0, 8.0, -32.0]);

    // A second run refuses to overwrite the file.
    let again = run(&snapshot);
    assert_eq!(again.errors.len(), 1, "{:?}", again.errors);
    assert!(
        again.errors[0].contains("already exists"),
        "{:?}",
        again.errors
    );
    assert_eq!(
        rot_assets::Terrain::parse(&fs::read(&file).unwrap()).unwrap(),
        terrain
    );
}

#[test]
fn create_terrain_without_an_image_writes_a_flat_terrain_and_numbers_the_next() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let ctx = Context::default();
    let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
    let next = || {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(update) = worker.take_update() {
                break update.unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let mut snapshot = next();
    let run = |snapshot: &Snapshot, settings| {
        worker
            .edit_terrain(
                TerrainEdit::Create {
                    image: None,
                    settings,
                },
                snapshot.store.state_identity(),
            )
            .unwrap()
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
    };
    // No Assets folder yet: the first terrain makes it.
    let created = run(&snapshot, TerrainSettings::default());
    assert!(created.errors.is_empty(), "{:?}", created.errors);
    snapshot = next();
    let (id, source) = created.created_terrain.expect("the mesh imported");
    assert_eq!(source, Path::new("Assets/Terrain.terrain"));
    let terrain = rot_assets::Terrain::parse(&fs::read(root.join(&source)).unwrap()).unwrap();
    assert_eq!(
        terrain,
        rot_assets::Terrain::flat(
            NEW_TERRAIN_SIZE,
            NEW_TERRAIN_HEIGHT,
            NEW_TERRAIN_SAMPLES,
            NEW_TERRAIN_SAMPLES
        )
        .unwrap()
    );
    assert_eq!((terrain.columns, terrain.rows), (129, 129));
    let mesh = &snapshot.store.mesh_snapshots()[&id];
    assert_eq!(mesh.vertices.len(), 129 * 129);
    assert!(mesh
        .vertices
        .iter()
        .all(|vertex| (vertex.position[1] - 2.0).abs() < 1e-3));

    // The next one takes the next free name, and honours its settings.
    let small = TerrainSettings {
        size: Some([8.0, 4.0]),
        height: Some(2.0),
        columns: Some(3),
        rows: Some(5),
    };
    let second = run(&snapshot, small);
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let (_, source) = second.created_terrain.unwrap();
    assert_eq!(source, Path::new("Assets/Terrain 2.terrain"));
    let terrain = rot_assets::Terrain::parse(&fs::read(root.join(&source)).unwrap()).unwrap();
    assert_eq!(
        (terrain.size, terrain.height, terrain.columns, terrain.rows),
        ([8.0, 4.0], 2.0, 3, 5)
    );
    assert_eq!(
        fs::read(root.join("Assets/Terrain.terrain")).unwrap(),
        rot_assets::Terrain::flat(
            NEW_TERRAIN_SIZE,
            NEW_TERRAIN_HEIGHT,
            NEW_TERRAIN_SAMPLES,
            NEW_TERRAIN_SAMPLES
        )
        .unwrap()
        .to_bytes()
        .unwrap(),
        "the first file is untouched"
    );
}
