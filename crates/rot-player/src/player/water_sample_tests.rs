//! The terrain sample's pond in the player: its buoy rides the waves.
use super::PlayerApp;
use rot_scene::component_scene::{Component, ComponentScene, ScriptFile};
use std::{fs, path::Path};

#[test]
fn terrain_sample_buoy_rises_and_falls_on_the_pond_waves() {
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
    // Its colour deepens over the hollow and its edge fades at the shore.
    assert_eq!((water.clarity, water.shore_fade), (1.5, 0.4));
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
