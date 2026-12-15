//! The terrain sample's pond in the player: its scripted buoy rides the
//! waves, its crate floats on them and its raft rights itself.
use super::PlayerApp;
use rot_scene::component_scene::{Component, ComponentScene, ScriptFile};
use rot_scene::water::Water;
use rot_scene::Transform;
use std::{fs, path::Path};

/// The sample in a player runtime, reset, with its pond's transform and
/// Water.
fn terrain_sample() -> (rot_app::Runtime<PlayerApp>, Transform, Water) {
    let (scene, assets, pond, water) = baked_sample();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Terrain".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    (runtime, pond, water)
}

/// The sample scene with its scripts baked in, its assets, and its pond's
/// transform and Water.
fn baked_sample() -> (ComponentScene, rot_assets::AssetStore, Transform, Water) {
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/terrain")
        .canonicalize()
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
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
    let mut scene = ComponentScene::read_project_scene(&example.join("hills.scene.json")).unwrap();
    let (pond, water) = scene
        .objects
        .iter()
        .find_map(|object| {
            object
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::Water(water) => Some((object.transform.clone(), water.clone())),
                    _ => None,
                })
        })
        .expect("the sample has a pond");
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
    (scene, assets, pond, water)
}

/// How far an object's own up leans from the world's, in degrees, from
/// its world matrix in columns.
fn lean(matrix: &[[f64; 4]; 4]) -> f64 {
    let [x, y, z, _] = matrix[1];
    (y / (x * x + y * y + z * z).sqrt())
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

#[test]
fn terrain_sample_raft_settles_level_the_same_in_editor_play_and_the_player() {
    let (mut player, pond, water) = terrain_sample();
    // Editor Play's behaviour engine on the same scene and meshes.
    let (scene, assets, _, _) = baked_sample();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64(),
        ..rot_behavior::Limits::default()
    })
    .unwrap();
    engine.set_collision_meshes(std::sync::Arc::new(assets.mesh_snapshots()));
    let mut play = engine.reset_component(&scene, 0).unwrap();
    let raft = scene.objects.iter().position(|o| o.id == "raft").unwrap();
    let rest = f64::from(pond.translation[1]);
    let mut first = 0.0;
    let mut late = Vec::new();
    for tick in 0..900 {
        player.step().unwrap();
        engine.step(&mut play).unwrap();
        let shown = player.app().world_matrices_json().unwrap()["raft"].clone();
        let shown: [[f64; 4]; 4] = serde_json::from_value(shown).unwrap();
        assert_eq!(
            shown,
            play.world_matrices().unwrap()[raft].to_cols_array_2d(),
            "tick {tick}"
        );
        if tick == 0 {
            first = lean(&shown);
        }
        if tick >= 600 {
            late.push((lean(&shown), shown[3][1]));
        }
    }
    assert!(first > 20.0, "it starts tipped: {first}");
    // On the waves, whose slopes reach about 25 degrees, it leans with
    // them but no longer lies tipped.
    let average = late.iter().map(|(lean, _)| lean).sum::<f64>() / late.len() as f64;
    let most = late.iter().map(|(lean, _)| *lean).fold(0.0, f64::max);
    assert!(
        average < 8.0 && most < 16.0,
        "level on the waves: {average} on average, {most} at most"
    );
    let reach = f64::from(water.wave_height) + 0.1;
    let heights = late.iter().map(|(_, y)| *y);
    let (low, high) = heights.fold((f64::MAX, f64::MIN), |(lo, hi), y| (lo.min(y), hi.max(y)));
    assert!(
        low > rest - reach && high < rest + reach,
        "afloat at the surface: {low}..{high} around {rest}"
    );
}

#[test]
fn terrain_sample_buoy_rises_and_falls_on_the_pond_waves() {
    let (mut runtime, pond, water) = terrain_sample();
    // Its colour deepens over the hollow and its edge fades at the shore.
    assert_eq!((water.clarity, water.shore_fade), (1.5, 0.4));
    assert!(water.foam > 0.0, "a foam line at the bank and the crate");
    let rest = pond.translation[1];
    let (mut lowest, mut highest) = (f32::MAX, f32::MIN);
    for _ in 0..600 {
        runtime.step().unwrap();
        let buoy = runtime.app().object_translation("buoy").unwrap();
        lowest = lowest.min(buoy[1]);
        highest = highest.max(buoy[1]);
    }
    let reach = water.wave_height + 1e-4;
    assert!(
        lowest >= rest - reach && highest <= rest + reach,
        "the buoy stays on the surface: {lowest}..{highest} around {rest}"
    );
    assert!(
        highest - lowest > water.wave_height * 0.5,
        "it rises and falls: {lowest}..{highest}"
    );
}

#[test]
fn terrain_sample_crate_floats_on_the_pond() {
    let (mut runtime, pond, water) = terrain_sample();
    assert_eq!(water.buoyancy, 1.0);
    let rest = pond.translation[1];
    let start = runtime.app().object_translation("crate").unwrap();
    assert!(
        start[1] > rest + 1.0,
        "it starts above the water: {start:?}"
    );
    // Dropped from above, it settles in the first two seconds, then
    // stays with its centre near the surface, rising and falling.
    let (mut lowest, mut highest) = (f32::MAX, f32::MIN);
    for tick in 0..600 {
        runtime.step().unwrap();
        let at = runtime.app().object_translation("crate").unwrap();
        if tick >= 120 {
            lowest = lowest.min(at[1]);
            highest = highest.max(at[1]);
        }
    }
    let reach = water.wave_height + 0.15;
    assert!(
        lowest >= rest - reach && highest <= rest + reach,
        "the crate floats: {lowest}..{highest} around {rest}"
    );
    assert!(
        highest - lowest > water.wave_height * 0.3,
        "it bobs on the waves: {lowest}..{highest}"
    );
    // The pond is 0.5 deep over a bed at y 0; resting on the bed would
    // put the 0.4 crate's centre at 0.2.
    assert!(lowest > 0.23, "it never settles on the bed: {lowest}");
    let end = runtime.app().object_translation("crate").unwrap();
    let drift = ((end[0] + 20.0).abs()).max((end[2] - 20.0).abs());
    assert!(drift < 7.0, "still over the pond: {end:?}");
}

#[test]
fn terrain_sample_raft_settles_level_on_calm_water() {
    let (mut scene, assets, _, _) = baked_sample();
    for object in &mut scene.objects {
        for component in &mut object.components {
            if let Component::Water(water) = &mut component.kind {
                water.wave_height = 0.0;
            }
        }
    }
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64(),
        ..rot_behavior::Limits::default()
    })
    .unwrap();
    engine.set_collision_meshes(std::sync::Arc::new(assets.mesh_snapshots()));
    let mut play = engine.reset_component(&scene, 0).unwrap();
    let raft = scene.objects.iter().position(|o| o.id == "raft").unwrap();
    for _ in 0..900 {
        engine.step(&mut play).unwrap();
    }
    let settled = lean(&play.world_matrices().unwrap()[raft].to_cols_array_2d());
    assert!(settled < 3.0, "level within 3 degrees: {settled}");
}
