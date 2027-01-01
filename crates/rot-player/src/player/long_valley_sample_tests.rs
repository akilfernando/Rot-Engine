//! `examples/content/long-valley`: two terrains of 513 by 257 that meet, and
//! a walker who follows the painted path over both.
use super::PlayerApp;
use rot_assets::{Terrain, TerrainNeighbor, TerrainSide};
use rot_scene::component_scene::{Component, ComponentScene, ScriptFile};
use std::{fs, path::Path, path::PathBuf};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/long-valley")
}

fn terrain(name: &str) -> Terrain {
    Terrain::parse(&fs::read(example().join("Assets").join(name)).unwrap()).unwrap()
}

/// The sample in the player's Runtime, with the walker at `speed`.
fn start(speed: f64) -> rot_app::Runtime<PlayerApp> {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example().join("Assets")).unwrap() {
        let entry = entry.unwrap();
        let to = temp.path().join("Assets").join(entry.file_name());
        fs::copy(entry.path(), to).unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_project_scene(&example().join("long-valley.scene.json")).unwrap();
    let sources = (scene.script_asset_ids().into_iter())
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
    let components = scene.objects.iter_mut().flat_map(|one| &mut one.components);
    for component in components {
        if let Component::Script { binding, .. } = &mut component.kind {
            let speed = rot_scene::PropertyValue::Number(speed);
            binding.properties.insert("speed".into(), speed);
        }
    }
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Long Valley".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

#[test]
fn long_valley_sample_has_two_terrains_that_meet() {
    let (west, east) = (terrain("West.terrain"), terrain("East.terrain"));
    for one in [&west, &east] {
        assert_eq!((one.columns, one.rows), (513, 257));
    }
    let scene = ComponentScene::open(example().join("long-valley.scene.json")).unwrap();
    let at = |id: &str| {
        let object = scene.objects.iter().find(|one| one.id == id).unwrap();
        object.transform.translation
    };
    assert_eq!(at("west"), [-west.size[0] / 2.0, 0.0, 0.0]);
    assert_eq!(at("east"), [east.size[0] / 2.0, 0.0, 0.0]);
    // Match Edges would change neither of them.
    for (one, other, side) in [
        (&west, &east, TerrainSide::East),
        (&east, &west, TerrainSide::West),
    ] {
        let beside = TerrainNeighbor {
            side,
            terrain: other,
            rise: 0.0,
        };
        assert!(one.matched(&[beside]).unwrap().is_none(), "{side:?}");
    }
}

#[test]
fn long_valley_sample_walker_keeps_to_the_path_over_both_terrains_and_back() {
    let (west, east) = (terrain("West.terrain"), terrain("East.terrain"));
    let mut runtime = start(24.0);
    let (mut furthest, mut nearest) = (f32::MIN, f32::MAX);
    let mut ticks = 0;
    while nearest > -480.0 {
        runtime.step().unwrap();
        ticks += 1;
        assert!(ticks < 6000, "from {nearest} to {furthest}");
        let [x, y, z] = runtime.app().object_translation("walker").unwrap();
        let (ground, x) = if x < 0.0 {
            (&west, x + 256.0)
        } else {
            (&east, x - 256.0)
        };
        let level = ground.mesh_height_at_point(x, z).unwrap();
        assert!((y - level).abs() < 0.3, "tick {ticks}: {y} on {level}");
        let [column, row] = [x + 256.0, z + 128.0].map(|at| at.round() as usize);
        let paint = ground.weights.as_ref().unwrap()[row * ground.columns + column];
        assert!(paint[1] > 200, "tick {ticks}: off the path on {paint:?}");
        let world = runtime.app().object_translation("walker").unwrap()[0];
        furthest = furthest.max(world);
        if furthest > 480.0 {
            nearest = nearest.min(world);
        }
    }
}
