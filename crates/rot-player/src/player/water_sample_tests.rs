//! The terrain sample's pond in the player: its scripted buoy rides the
//! waves and its crate floats on them.
use super::PlayerApp;
use rot_scene::component_scene::{Component, ComponentScene, ScriptFile};
use rot_scene::water::Water;
use rot_scene::Transform;
use std::{fs, path::Path};

/// The sample in a player runtime, reset, with its pond's transform and
/// Water.
fn terrain_sample() -> (rot_app::Runtime<PlayerApp>, Transform, Water) {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/terrain");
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
    let mut scene =
        ComponentScene::read_json(fs::File::open(example.join("hills.scene.json")).unwrap())
            .unwrap();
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
    // The pond is 0.35 deep over a bed at y 0; resting on the bed would
    // put the 0.4 crate's centre at 0.2.
    assert!(lowest > 0.23, "it never settles on the bed: {lowest}");
    let end = runtime.app().object_translation("crate").unwrap();
    let drift = ((end[0] + 20.0).abs()).max((end[2] - 20.0).abs());
    assert!(drift < 7.0, "still over the pond: {end:?}");
}
