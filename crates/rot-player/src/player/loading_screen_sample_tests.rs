//! The Loading Screen sample: its first scene loads the Level behind a
//! Canvas progress bar with `host.load_scene_async` and switches when
//! Continue is chosen. A headless run counts one stage per tick and gives
//! the same output twice; a windowed game prepares the Level on a thread
//! while the screen keeps ticking and taking clicks; a Play Check switches
//! six frames after the request.
use super::{step_with_input, PlayerApp};
use rot_app::creation::{BuildScene, SceneCatalog};
use rot_app::{Application, ResourceRoot};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::game_ui::UiInput;
use rot_scene::input::ActionFrame;
use serde_json::json;
use std::{fs, path::Path};

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;

fn example() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/loading-screen")
}

/// A scene of the sample with its scripts baked in, as a build has it.
fn baked(file: &str) -> ComponentScene {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let project = tempfile::Builder::new()
        .prefix("loading-screen-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    fs::create_dir(project.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example().join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            project.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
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
}

/// The two scenes laid out as a build lays them out. `windowed` prepares
/// the Level on a thread, as the windowed player does.
fn start(windowed: bool) -> (rot_app::Runtime<PlayerApp>, tempfile::TempDir) {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    let temp = tempfile::Builder::new()
        .prefix("loading-screen-build-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let root = temp.path().canonicalize().unwrap();
    let manifest = |title: &str| {
        serde_json::to_vec(&json!({
            "format": "rot-application", "version": 5, "title": title,
            "scene": "scene.json", "meshes": {}, "texture_roles": {},
            "tick_nanos": DT.as_nanos() as u64,
        }))
        .unwrap()
    };
    let loading = baked("loading.scene.json");
    loading.clone().save_new(root.join("scene.json")).unwrap();
    fs::write(root.join("app.json"), manifest("Loading Screen")).unwrap();
    let level_dir = root.join("scenes/1");
    fs::create_dir_all(&level_dir).unwrap();
    baked("level.scene.json")
        .save_new(level_dir.join("scene.json"))
        .unwrap();
    fs::write(level_dir.join("app.json"), manifest("Level")).unwrap();
    let catalog = SceneCatalog::new(vec![
        BuildScene {
            scene_id: "loading-screen".into(),
            file: "loading.scene.json".into(),
            manifest: "app.json".into(),
        },
        BuildScene {
            scene_id: "loading-screen-level".into(),
            file: "level.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        },
    ])
    .unwrap();
    let mut app = PlayerApp::from_component_scene(
        "Loading Screen".into(),
        Box::new(loading),
        Default::default(),
        Default::default(),
        DT,
    )
    .unwrap();
    app.set_catalog(ResourceRoot::new(&root).unwrap(), catalog);
    app.route_script_logs_to_stderr();
    if windowed {
        app.prepare_start_on_worker();
    }
    let mut runtime = rot_app::Runtime::new(app, DT).unwrap();
    runtime.reset().unwrap();
    (runtime, temp)
}

fn game(run: &rot_app::Runtime<PlayerApp>) -> &rot_behavior::Runtime {
    run.app().runtime.as_ref().unwrap()
}

/// The status text and the bar's fill now.
fn screen(run: &rot_app::Runtime<PlayerApp>) -> (String, f32) {
    let ui = game(run).draw_frame().ui().unwrap();
    let text = ui.overrides["status-ui_text"].text.clone().unwrap();
    let fill = ui.overrides["bar-ui_image"].fill.unwrap();
    (text.to_string(), fill)
}

type Played = (Vec<(String, f32)>, Vec<String>, String, u64);

/// Twenty ticks of the loading screen, a click on Continue and two more
/// ticks: what the screen showed each tick, the Console lines, the scene
/// at the end and the tick the switch came at.
fn play() -> Played {
    let (mut run, _temp) = start(false);
    let mut shown = Vec::new();
    let mut logs = Vec::new();
    let mut switched_at = 0;
    for tick in 1..=23 {
        if tick == 21 {
            run.app_mut()
                .dispatch_game_ui(UiInput::Click("continue".into()), Default::default())
                .unwrap();
        }
        step_with_input(&mut run, tick - 1, ActionFrame::default()).unwrap();
        if run.app().scene_id() == "loading-screen" {
            shown.push(screen(&run));
        } else if switched_at == 0 {
            switched_at = tick;
        }
        let runtime = run.app_mut().runtime.as_mut().unwrap();
        logs.extend(
            runtime
                .take_script_logs()
                .into_iter()
                .map(|log| log.message),
        );
    }
    (shown, logs, run.app().scene_id().to_owned(), switched_at)
}

#[test]
fn loading_screen_sample_fills_its_bar_waits_for_continue_and_plays_the_same_twice() {
    let (shown, logs, scene, switched_at) = play();
    let percent = ["17", "33", "50", "67", "83"];
    for (at, (text, fill)) in shown.iter().enumerate() {
        if at < 5 {
            assert_eq!(
                *text,
                format!("Loading {}%", percent[at]),
                "tick {}",
                at + 1
            );
            assert!((fill - (at as f32 + 1.0) / 6.0).abs() < 1e-6, "{fill}");
        } else {
            assert_eq!(text, "Ready", "tick {}", at + 1);
            assert_eq!(*fill, 1.0);
        }
    }
    // Ready from tick 6, Continue after tick 20, the Level at the end of 21.
    assert_eq!(shown.len(), 20);
    assert_eq!(switched_at, 21);
    assert_eq!(scene, "loading-screen-level");
    assert_eq!(logs, ["Loaded after 21 ticks"]);
    assert_eq!(play(), (shown, logs, scene, switched_at), "a second run");
}

#[test]
fn loading_screen_sample_keeps_ticking_and_taking_clicks_while_a_window_prepares_the_level() {
    let (mut run, _temp) = start(true);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut tick = 0;
    // The screen ticks while the Level is prepared on a thread, and the
    // runtime reads the thread's stage, not one per tick.
    loop {
        step_with_input(&mut run, tick, ActionFrame::default()).unwrap();
        tick += 1;
        assert_eq!(game(&run).tick(), tick, "the runtime tick rises");
        assert!(run.app().game_ui_session().is_some(), "Game UI stays live");
        assert!(!run.app().start_transition_pending());
        let load = game(&run).scene_load().expect("still loading").clone();
        assert!(load.host_reported, "the thread's stage is reported");
        if load.is_ready() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the Level was not prepared"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    step_with_input(&mut run, tick, ActionFrame::default()).unwrap();
    tick += 1;
    assert_eq!(screen(&run), ("Ready".to_owned(), 1.0));
    assert_eq!(run.app().scene_id(), "loading-screen");
    run.app_mut()
        .dispatch_game_ui(UiInput::Click("continue".into()), Default::default())
        .unwrap();
    step_with_input(&mut run, tick, ActionFrame::default()).unwrap();
    assert_eq!(run.app().scene_id(), "loading-screen-level");
    assert_eq!(game(&run).tick(), 0);
    let message = game(&run).draw_frame().ui().unwrap().overrides["message-ui_text"]
        .text
        .clone()
        .unwrap();
    assert_eq!(*message, format!("Loaded after {} ticks", tick + 1));
}

#[test]
fn loading_screen_sample_play_check_switches_six_frames_after_the_request() {
    use rot_behavior::play_check::{
        build_scene_list_sha256, run_component_with_scene_load, CheckIdentity, Comparison,
        Expectation, ExpectedSceneLoad, PlayCheck, SceneLoadTarget, Selection, Status, FORMAT,
        VERSION,
    };
    let loading = baked("loading.scene.json");
    let level = baked("level.scene.json");
    let entries = vec![
        ("loading.scene.json".to_owned(), loading.id.clone()),
        ("level.scene.json".to_owned(), level.id.clone()),
    ];
    let tick = DT.as_nanos() as u64;
    let identity = |scene: &ComponentScene, digit: char| {
        let digest: String = std::iter::repeat_n(digit, 64).collect();
        CheckIdentity::for_saved_scene(digest.clone(), &scene.actions, digest, tick).unwrap()
    };
    // Continue is pressed on the first frame, before the Level is ready;
    // the request was made at startup, so the switch is at frame 6.
    let press =
        json!({"continue": {"type": "button", "held": true, "pressed": true, "released": false}});
    let mut frames = vec![serde_json::from_value::<ActionFrame>(press).unwrap()];
    frames.extend(std::iter::repeat_n(ActionFrame::default(), 7));
    let case = PlayCheck {
        format: FORMAT.into(),
        version: VERSION,
        name: "Continue to the Level".into(),
        identity: identity(&loading, '1'),
        frames,
        expectations: vec![Expectation {
            select: Selection::ObjectEnabled {
                object_id: "message".into(),
            },
            comparison: Comparison::Equals {
                expected: rot_scene::StateValue::Bool(true),
                tolerance: None,
            },
        }],
        scene_load: Some(ExpectedSceneLoad {
            file: "level.scene.json".into(),
            scene_id: level.id.clone(),
            identity: identity(&level, '2'),
            build_scenes_sha256: build_scene_list_sha256(&entries),
        }),
    };
    let clips = Default::default();
    let report = run_component_with_scene_load(
        &loading,
        &case,
        case.identity.clone(),
        &clips,
        Default::default(),
        SceneLoadTarget {
            source_file: "loading.scene.json".into(),
            file: "level.scene.json".into(),
            entries,
            identity: identity(&level, '2'),
            scene: &level,
            clips: &clips,
            resources: Default::default(),
        },
        Default::default(),
    );
    assert_eq!(report.status, Status::Passed, "{report:?}");
    let load = report.scene_load.unwrap();
    assert_eq!(load.transition_frame, Some(6));
    assert_eq!(load.actual, load.expected);
}
