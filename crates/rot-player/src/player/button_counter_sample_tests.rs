//! The Button Counter sample runs in a player built from its project files.
//! Recorded presses of its Press action count up; the third opens the door.
//! The same frames give the same result twice.
use super::{step_with_input, PlayerApp};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::input::ActionFrame;
use serde_json::json;
use std::{fs, path::Path};

fn example() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/button-counter")
}

fn start() -> rot_app::Runtime<PlayerApp> {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example().join("Assets")).unwrap() {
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
        ComponentScene::read_json(fs::File::open(example().join("counter.scene.json")).unwrap())
            .unwrap();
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
        "Button Counter".into(),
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

/// Three presses of Press, each a tick down and a tick up, then a second
/// for the door to rise.
fn frames() -> Vec<ActionFrame> {
    let button = |held: bool, pressed: bool, released: bool| json!({"press":{"type":"button","held":held,"pressed":pressed,"released":released}});
    let mut frames = vec![json!({})];
    for _ in 0..3 {
        frames.push(button(true, true, false));
        frames.push(button(false, false, true));
        frames.extend(std::iter::repeat_n(json!({}), 10));
    }
    frames.extend(std::iter::repeat_n(json!({}), 60));
    frames
        .into_iter()
        .map(|frame| serde_json::from_value(frame).unwrap())
        .collect()
}

/// The door's height and the Console lines.
fn play() -> (f32, Vec<String>) {
    let mut runtime = start();
    let door = runtime.app().object_translation("door").unwrap()[1];
    let mut logs = Vec::new();
    for frame in frames() {
        let tick = runtime.tick();
        step_with_input(&mut runtime, tick, frame).unwrap();
        let game = runtime.app_mut().runtime.as_mut().unwrap();
        logs.extend(game.take_script_logs().into_iter().map(|log| log.message));
    }
    (
        runtime.app().object_translation("door").unwrap()[1] - door,
        logs,
    )
}

#[test]
fn button_counter_sample_counts_three_presses_and_opens_the_door() {
    let (rise, logs) = play();
    assert_eq!(logs, ["1", "2", "3", "Door open"]);
    assert!((rise - 2.5).abs() < 1e-4, "the door rose {rise}");
    assert_eq!(play(), (rise, logs), "a second run is the same");
    // The file is in the editor's own layout, so saving it changes nothing.
    let text = fs::read_to_string(example().join("Assets/Counter.vscript")).unwrap();
    let script = rot_assets::visual_script::VisualScript::parse(&text).unwrap();
    assert_eq!(script.to_json(), text);
}
