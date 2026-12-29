//! The Force Volumes sample in the player's Runtime: the crate stays put
//! until F switches the fan on, then slides past the Mark; the updraft
//! holds its ball up off the floor; the slow patch slows a falling ball.
use super::{step_with_input, PlayerApp};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::input::ActionFrame;
use serde_json::json;
use std::{fs, path::Path};

fn start() -> rot_app::Runtime<PlayerApp> {
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/force-volumes");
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
        ComponentScene::read_project_scene(&example.join("fan-and-updraft.scene.json")).unwrap();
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
        "Force Volumes".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

fn step(runtime: &mut rot_app::Runtime<PlayerApp>, frame: serde_json::Value) {
    let frame: ActionFrame = serde_json::from_value(frame).unwrap();
    let tick = runtime.tick();
    step_with_input(runtime, tick, frame).unwrap();
}

fn at(runtime: &rot_app::Runtime<PlayerApp>, id: &str) -> [f32; 3] {
    runtime.app().object_translation(id).unwrap()
}

/// The Mark's X, from the scene.
const MARK: f32 = 0.5;

#[test]
fn force_volumes_sample_crate_passes_the_mark_only_with_the_fan_on() {
    let mut runtime = start();
    // Three seconds with the fan off: the crate stays where it was put.
    let mut drop = Vec::new();
    for _ in 0..180 {
        step(&mut runtime, json!({}));
        drop.push(at(&runtime, "drop-ball")[1]);
    }
    let crate_at = at(&runtime, "crate");
    assert!((crate_at[0] + 2.0).abs() < 0.01, "{crate_at:?}");
    // The updraft has lifted its ball off the floor and holds it there.
    let ball = at(&runtime, "ball");
    assert!(ball[1] > 2.0 && ball[1] < 6.0, "{ball:?}");
    // The drop ball, starting near the top of the slow patch, falls
    // through its lower half no faster than the patch's steady speed, and
    // leaves it. At 60 steps a second that is 9.81 (1 + 4 / 60) / 4, 2.62 m/s.
    assert!(drop.last().unwrap() < &1.0, "{:?}", drop.last());
    let fastest = drop
        .windows(2)
        .filter(|pair| (2.0..4.0).contains(&pair[1]))
        .map(|pair| (pair[0] - pair[1]) * 60.0)
        .fold(0.0_f32, f32::max);
    assert!(fastest > 2.0 && fastest <= 2.62, "fell at {fastest} m/s");

    // F switches the fan on; within three seconds the crate is past the Mark.
    step(
        &mut runtime,
        json!({"$keys":{"type":"keys","held":["f"],"pressed":["f"]}}),
    );
    step(
        &mut runtime,
        json!({"$keys":{"type":"keys","released":["f"]}}),
    );
    for _ in 0..180 {
        step(&mut runtime, json!({}));
    }
    let pushed = at(&runtime, "crate");
    assert!(pushed[0] > MARK, "the crate stopped at {pushed:?}");
    assert!(
        pushed[1] > 0.4 && pushed[1] < 0.6,
        "on the floor: {pushed:?}"
    );
    let ball = at(&runtime, "ball");
    assert!(ball[1] > 2.0 && ball[1] < 6.0, "still held up: {ball:?}");
}
