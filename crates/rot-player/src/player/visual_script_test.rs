//! The Visual Script sample runs in a player built from its project files.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::{fs, path::Path};

#[test]
fn visual_script_sample_opens_the_gate_turns_the_fan_and_switches_the_lantern() {
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/visual-script");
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
        ComponentScene::read_project_scene(&example.join("gate-and-fan.scene.json")).unwrap();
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
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(sources.len(), 4);
    scene.bake_script_assets(sources).unwrap();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Visual Script".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    let gate_start = runtime.app().object_translation("gate").unwrap();
    let mut logs = Vec::new();
    // Just over the Gate's one-second delay.
    let ticks = (1.1 / dt.as_secs_f64()).ceil() as usize;
    let step = |runtime: &mut rot_app::Runtime<PlayerApp>, logs: &mut Vec<String>| {
        runtime.step().unwrap();
        let game = runtime.app_mut().runtime.as_mut().unwrap();
        logs.extend(game.take_script_logs().into_iter().map(|log| log.message));
    };
    for _ in 0..ticks {
        step(&mut runtime, &mut logs);
    }
    let game = runtime.app().runtime.as_ref().unwrap();
    let gate = runtime.app().object_translation("gate").unwrap();
    assert!((gate[1] - gate_start[1] - 2.5).abs() < 1e-4, "{gate:?}");
    let updated = game.updated_component_scene().unwrap();
    let lamp = updated
        .objects
        .iter()
        .find(|object| object.id == "lamp")
        .unwrap();
    assert!(!lamp.enabled);
    assert!(logs.iter().any(|log| log == "Gate open"), "{logs:?}");
    // Scene order: camera, sun, ground, gate, lamp, fan.
    let fan = game.component_transforms().unwrap()[5].rotation[1];
    assert!(fan.abs() > 0.1, "the fan turned {fan} rad");

    // Lantern.vscript, after its 1.5 s delay: Set Component Property turns
    // the Lantern's Light off and fills the Level slider, and Component
    // Property reads both back on a later tick. Then Call Script Function runs
    // burn_oil in Lantern Oil.lua and keeps the oil that is left.
    assert!(!logs.iter().any(|log| log == "false"), "{logs:?}");
    let ticks = (0.6 / dt.as_secs_f64()).ceil() as usize;
    for _ in 0..ticks {
        step(&mut runtime, &mut logs);
    }
    let tail: Vec<&str> = logs
        .iter()
        .rev()
        .take(3)
        .rev()
        .map(String::as_str)
        .collect();
    assert_eq!(tail, ["false", "1", "90"], "{logs:?}");
    let game = runtime.app().runtime.as_ref().unwrap();
    // A Light's enabled write switches the component in the scene; the
    // slider's value is a UI override.
    let updated = game.updated_component_scene().unwrap();
    let light = updated
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find(|component| component.id == "lantern-light")
        .unwrap();
    assert!(!light.enabled);
    let overrides = game.visual_overrides_snapshot().unwrap();
    assert_eq!(overrides.ui["level-slider"].value, Some(1.0));
}
