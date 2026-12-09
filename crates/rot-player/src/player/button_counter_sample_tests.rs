//! The Button Counter sample runs in a player built from its project files.
//! Recorded presses of its Press action count up the `presses` Game
//! Variable; the third opens the door and then loads the Tally scene, which
//! reads the count. The same frames give the same result twice.
use super::{step_with_input, PlayerApp};
use rot_app::creation::{BuildScene, CreationManifest, SceneCatalog};
use rot_app::ResourceRoot;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::input::ActionFrame;
use serde_json::json;
use std::{fs, path::Path};

fn example() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/button-counter")
}

/// The sample's two scenes laid out as a build lays them out, with the Game
/// Variables from its `.rot-project.json` in the startup scene's manifest.
fn start() -> (rot_app::Runtime<PlayerApp>, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let project = root.join("project");
    fs::create_dir_all(project.join("Assets")).unwrap();
    for entry in fs::read_dir(example().join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), project.join("Assets").join(entry.file_name())).unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(&project).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let baked = |file: &str| {
        let mut scene =
            ComponentScene::read_json(fs::File::open(example().join(file)).unwrap()).unwrap();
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
        scene
    };
    let settings: serde_json::Value =
        serde_json::from_slice(&fs::read(example().join(".rot-project.json")).unwrap()).unwrap();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let manifest = |title: &str| {
        serde_json::to_vec(&json!({
            "format": "rot-application", "version": 5, "title": title,
            "scene": "scene.json", "meshes": {}, "texture_roles": {},
            "tick_nanos": dt.as_nanos() as u64,
            "game_variables": settings["variables"],
        }))
        .unwrap()
    };
    let counter = baked("counter.scene.json");
    counter.clone().save_new(root.join("scene.json")).unwrap();
    fs::write(root.join("app.json"), manifest("Button Counter")).unwrap();
    let tally_dir = root.join("scenes/1");
    fs::create_dir_all(&tally_dir).unwrap();
    baked("tally.scene.json")
        .save_new(tally_dir.join("scene.json"))
        .unwrap();
    fs::write(tally_dir.join("app.json"), manifest("Tally")).unwrap();
    let resources = ResourceRoot::new(&root).unwrap();
    let loaded = CreationManifest::load(&resources).unwrap();
    let catalog = SceneCatalog::new(vec![
        BuildScene {
            scene_id: "button-counter".into(),
            file: "counter.scene.json".into(),
            manifest: "app.json".into(),
        },
        BuildScene {
            scene_id: "button-counter-tally".into(),
            file: "tally.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        },
    ])
    .unwrap();
    let mut app = PlayerApp::from_component_scene(
        "Button Counter".into(),
        Box::new(counter),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    app.set_catalog(resources, catalog);
    // As the player's main does with the startup scene's manifest.
    app.set_game_variables(loaded.game_variables.clone());
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    (runtime, temp)
}

/// Three presses of Press, each a tick down and a tick up, then two
/// seconds: the door rises, and a second later Tally loads.
fn frames() -> Vec<ActionFrame> {
    let button = |held: bool, pressed: bool, released: bool| json!({"press":{"type":"button","held":held,"pressed":pressed,"released":released}});
    let mut frames = vec![json!({})];
    for _ in 0..3 {
        frames.push(button(true, true, false));
        frames.push(button(false, false, true));
        frames.extend(std::iter::repeat_n(json!({}), 10));
    }
    frames.extend(std::iter::repeat_n(json!({}), 150));
    frames
        .into_iter()
        .map(|frame| serde_json::from_value(frame).unwrap())
        .collect()
}

/// The counter's drawn tint and the Sun's drawn intensity.
fn looks(game: &rot_behavior::Runtime) -> Option<([f32; 4], f32)> {
    let frame = game.draw_frame();
    let tint = frame
        .scene()
        .objects
        .iter()
        .find(|object| object.id.starts_with("counter"))?
        .color;
    let sun = frame.hierarchy()?.lighting().light("sun-light")?.intensity;
    Some((tint, sun))
}

/// What a run gives: the door's rise before Tally loads, the counter's
/// tint and the Sun's intensity after each press, and the Console lines.
struct Run {
    runtime: rot_app::Runtime<PlayerApp>,
    temp: tempfile::TempDir,
    rise: f32,
    looks: Vec<([f32; 4], f32)>,
    logs: Vec<String>,
}

/// Play the recorded frames.
fn run() -> Run {
    let (mut runtime, temp) = start();
    let door = runtime.app().object_translation("door").unwrap()[1];
    let mut rise = 0.0;
    let mut seen = vec![looks(runtime.app().runtime.as_ref().unwrap()).unwrap()];
    let mut logs = Vec::new();
    for frame in frames() {
        let tick = runtime.tick();
        step_with_input(&mut runtime, tick, frame).unwrap();
        if let Some(height) = runtime.app().object_translation("door") {
            rise = height[1] - door;
        }
        let game = runtime.app_mut().runtime.as_mut().unwrap();
        if game
            .component_scene()
            .is_some_and(|scene| scene.id == "button-counter")
        {
            if let Some(now) = looks(game) {
                if seen.last() != Some(&now) {
                    seen.push(now);
                }
            }
        }
        logs.extend(game.take_script_logs().into_iter().map(|log| log.message));
    }
    Run {
        runtime,
        temp,
        rise,
        looks: seen,
        logs,
    }
}

fn start_and_play() -> (rot_app::Runtime<PlayerApp>, tempfile::TempDir) {
    let Run { runtime, temp, .. } = run();
    (runtime, temp)
}

type Played = (f32, Vec<([f32; 4], f32)>, String, Option<f64>, Vec<String>);

/// The door's rise before Tally loads, the counter's looks, the scene at
/// the end, the count there and the Console lines.
fn play() -> Played {
    let Run {
        runtime,
        rise,
        looks,
        logs,
        ..
    } = run();
    let game = runtime.app().runtime.as_ref().unwrap();
    let count = match game.game_variable("presses") {
        Some(rot_scene::game_variables::GameValue::Number(count)) => Some(*count),
        _ => None,
    };
    (
        rise,
        looks,
        runtime.app().scene_id().to_owned(),
        count,
        logs,
    )
}

#[test]
fn button_counter_sample_counts_three_presses_opens_the_door_and_carries_the_count() {
    let (rise, looks, scene, count, logs) = play();
    // Each press makes the counter greener (its alpha kept) and the Sun
    // brighter: presses × 0.15 + 0.55 and presses × 0.25 + 0.85.
    assert_eq!(looks.len(), 4, "{looks:?}");
    for (presses, (tint, sun)) in looks.iter().enumerate() {
        let presses = presses as f32;
        let green = if presses == 0.0 {
            0.55
        } else {
            presses * 0.15 + 0.55
        };
        let bright = if presses == 0.0 {
            0.85
        } else {
            presses * 0.25 + 0.85
        };
        assert!((tint[1] - green).abs() < 1e-5, "{presses}: {tint:?}");
        assert_eq!([tint[0], tint[2], tint[3]], [0.25, 0.85, 1.0], "{presses}");
        assert!((sun - bright).abs() < 1e-5, "{presses}: {sun}");
    }
    assert_eq!(
        logs,
        [
            "1",
            "2",
            "3",
            "Door open",
            "Marker kept at 2.00",
            "Presses carried over",
            "3",
        ]
    );
    // The kept Marker sits in Tally beside Tally's own objects, at the
    // height its three presses gave it.
    let (runtime, _temp) = start_and_play();
    let ids: Vec<_> = runtime
        .app()
        .runtime
        .as_ref()
        .unwrap()
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .map(|object| object.id.clone())
        .collect();
    assert_eq!(ids, ["camera", "sun", "ground", "tally", "marker"]);
    assert_eq!(runtime.app().object_translation("marker").unwrap()[1], 2.0);
    assert!((rise - 2.5).abs() < 1e-4, "the door rose {rise}");
    assert_eq!(scene, "button-counter-tally");
    assert_eq!(count, Some(3.0));
    assert_eq!(
        play(),
        (rise, looks, scene, count, logs),
        "a second run is the same"
    );
    // A new run starts from the default.
    let (runtime, _temp) = start();
    let game = runtime.app().runtime.as_ref().unwrap();
    assert_eq!(
        game.game_variable("presses"),
        Some(&rot_scene::game_variables::GameValue::Number(0.0))
    );
    // The files are in the editor's own layout, so saving them changes nothing.
    for file in ["Counter.vscript", "Tally.vscript"] {
        let text = fs::read_to_string(example().join("Assets").join(file)).unwrap();
        let script = rot_assets::visual_script::VisualScript::parse(&text).unwrap();
        assert_eq!(script.to_json(), text, "{file}");
    }
}
