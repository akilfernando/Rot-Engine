//! The Debug Draw sample: a turning scanner casts a ray each tick and draws
//! it, a sphere where it hits, the distance and a trail, and lists what is
//! inside a box in the corner with `host.overlap_all`, where two balls that
//! share a Physics Material file bounce. In a built game the shapes appear
//! only with debug drawing on, and the scanner finds the same objects at
//! the same ticks either way.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::debug_draw::{DebugShape, DebugShapeKind};
use rot_scene::physics_material::PhysicsMaterial;
use std::{fs, path::Path};

fn start(debug_draw: bool) -> rot_app::Runtime<PlayerApp> {
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/debug-draw")
        .canonicalize()
        .unwrap();
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let temp = tempfile::Builder::new()
        .prefix("debug-draw-sample-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            temp.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_project_scene(&example.join("scanner.scene.json")).unwrap();
    let sources = scene
        .script_asset_ids()
        .into_iter()
        .map(|id| {
            let (info, text) = assets.verify_script(id).unwrap();
            let file = ScriptFile {
                asset_id: id.to_owned(),
                path: info.source.clone(),
                text: text.to_string(),
            };
            (id.to_owned(), file)
        })
        .collect();
    scene.bake_script_assets(sources).unwrap();
    // The two balls' shared Bouncy file, baked in as Play and builds do.
    let (materials, issues) = assets.read_project_physics_materials();
    assert!(issues.is_empty(), "{issues:?}");
    for file in materials {
        let material = PhysicsMaterial::read_json(&file.bytes).unwrap();
        scene.physics_materials.insert(file.id, material);
    }
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let mut app = PlayerApp::from_component_scene(
        "Debug Draw".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    app.set_debug_draw(debug_draw);
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime.set_running(true);
    runtime
}

fn shapes(runtime: &rot_app::Runtime<PlayerApp>) -> Vec<DebugShape> {
    runtime
        .app()
        .runtime
        .as_ref()
        .unwrap()
        .draw_frame()
        .debug_shapes()
        .map(|shapes| shapes.shapes.clone())
        .unwrap_or_default()
}

/// What the scanner reported, tick by tick.
fn sightings(runtime: &rot_app::Runtime<PlayerApp>) -> Vec<String> {
    runtime
        .app()
        .runtime
        .as_ref()
        .unwrap()
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

#[test]
fn debug_draw_sample_draws_the_ray_and_its_hit_point_only_when_asked() {
    let mut drawn = start(true);
    let mut plain = start(false);
    let mut seen = Vec::new();
    let mut hits = 0;
    let mut misses = 0;
    // About 10.5 seconds: the scanner turns once and a bit.
    for tick in 1..=630 {
        drawn.step().unwrap();
        plain.step().unwrap();
        let log = sightings(&drawn);
        assert_eq!(log, sightings(&plain), "tick {tick}");
        for line in log {
            seen.push((tick, line));
        }
        // The same scanner pose with and without drawing.
        assert_eq!(
            drawn.app().object_translation("scanner"),
            plain.app().object_translation("scanner")
        );
        assert!(shapes(&plain).is_empty(), "drawn without debug drawing");
        let shapes = shapes(&drawn);
        let line = shapes.iter().find_map(|shape| match shape.kind {
            DebugShapeKind::Line { from, to } => Some((from, to)),
            _ => None,
        });
        if let Some((from, to)) = line {
            // A hit: the line ends at the sphere, and the label names it.
            hits += 1;
            assert_eq!(from, [0.0, 0.5, 0.0]);
            assert!(shapes.iter().any(|shape| matches!(
                shape.kind,
                DebugShapeKind::Sphere { center, .. } if center == to
            )));
            assert!(shapes
                .iter()
                .any(|shape| matches!(&shape.kind, DebugShapeKind::Text { .. })));
        } else {
            misses += 1;
            assert!(shapes.iter().any(|shape| matches!(
                shape.kind,
                DebugShapeKind::Ray { direction, .. }
                    if ((direction[0].powi(2) + direction[2].powi(2)).sqrt() - 8.0).abs() < 1e-3
            )));
        }
    }
    assert!(hits > 60 && misses > 60, "{hits} hits, {misses} misses");
    let names: Vec<_> = seen.iter().map(|(_, line)| line.as_str()).collect();
    for name in ["Near Crate", "Pillar", "Wall", "Far Crate"] {
        assert!(
            names.contains(&format!("Scanner now sees {name}").as_str()),
            "{name} not seen: {seen:?}"
        );
    }
    assert!(names.contains(&"Scanner now sees nothing"), "{seen:?}");
    // The box in the far corner, listed in Hierarchy order with
    // host.overlap_all: the crate at once, then each falling ball, then a
    // ball bounces out above the box and falls back in.
    let boxed: Vec<_> = names
        .iter()
        .filter(|line| line.starts_with("Box holds"))
        .copied()
        .collect();
    let both = "Box holds Far Crate, Bouncy Ball A, Bouncy Ball B";
    assert_eq!(
        boxed[..3],
        [
            "Box holds Far Crate",
            "Box holds Far Crate, Bouncy Ball A",
            both
        ]
    );
    assert!(boxed.len() > 4 && boxed.last() == Some(&both), "{boxed:?}");
    // Each object inside has a white outline the size of the object.
    let outlines = shapes(&drawn)
        .into_iter()
        .filter(|shape| shape.color == [1.0; 4] && matches!(shape.kind, DebugShapeKind::Box { .. }))
        .count();
    assert_eq!(outlines, 3);
}
