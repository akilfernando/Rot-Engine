//! The Breakables sample in the player's Runtime: a hard throw breaks
//! crates in the wall and goes on, and a light throw pulls the sign off its
//! joint. Left alone, both hold.
use super::{step_with_input, PlayerApp};
use rot_scene::component_scene::{ComponentScene, PrefabSource, RuntimePrefab, ScriptFile};
use rot_scene::input::ActionFrame;
use serde_json::json;
use std::{fs, path::Path};

fn start() -> rot_app::Runtime<PlayerApp> {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/breakables");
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
        ComponentScene::read_project_scene(&example.join("crates-and-sign.scene.json")).unwrap();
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
    let (prefabs, issues) = assets.read_project_prefabs();
    assert!(issues.is_empty(), "{issues:?}");
    for file in prefabs {
        let source = PrefabSource::read_json(&file.bytes).unwrap();
        let prefab = RuntimePrefab::new(&file.id, source.scene().clone()).unwrap();
        scene.runtime_prefabs.insert(file.id, prefab);
    }
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Breakables".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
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

fn crates(runtime: &rot_app::Runtime<PlayerApp>) -> usize {
    (1..=12)
        .filter(|n| {
            runtime
                .app()
                .object_translation(&format!("crate-{n}"))
                .is_some()
        })
        .count()
}

fn throw(runtime: &mut rot_app::Runtime<PlayerApp>, key: &str) {
    step(
        runtime,
        json!({"$keys":{"type":"keys","held":[key],"pressed":[key]}}),
    );
    step(runtime, json!({"$keys":{"type":"keys","released":[key]}}));
    for _ in 0..90 {
        step(runtime, json!({}));
    }
}

#[test]
fn breakables_sample_ball_breaks_crates_and_the_small_ball_drops_the_sign() {
    let mut runtime = start();
    for _ in 0..60 {
        step(&mut runtime, json!({}));
    }
    assert_eq!(crates(&runtime), 12, "the wall stands by itself");
    let sign = at(&runtime, "sign");
    assert!((sign[1] - 3.085).abs() < 0.05, "the sign hangs: {sign:?}");

    throw(&mut runtime, "f");
    let left = crates(&runtime);
    assert!((1..12).contains(&left), "{left} crates are left");
    let ball = at(&runtime, "ball");
    assert!(ball[2] < 0.0, "the ball went on: {ball:?}");
    assert!((at(&runtime, "sign")[1] - 3.085).abs() < 0.05);

    throw(&mut runtime, "g");
    let sign = at(&runtime, "sign");
    assert!(sign[1] < 1.0, "the sign fell: {sign:?}");
}
