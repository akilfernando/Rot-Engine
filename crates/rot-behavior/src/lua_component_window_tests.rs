//! `host.window`: reading the window, the resolution list, changing it,
//! refusals and the saved choice.
use super::*;
use crate::SceneSession;
use rot_scene::window_settings::{WindowMode, WindowState};

fn scene(code: &str) -> ComponentScene {
    let mut scene = empty_component_scene("window");
    scene.objects.push(simple_object("menu", None));
    attach_file_script(
        &mut scene,
        "menu",
        "settings",
        "settings-file",
        "Assets/Settings.lua",
        code,
        BTreeMap::new(),
    );
    scene
}

fn session() -> SceneSession {
    SceneSession::new(Vec::new(), "window".into())
}

fn start(scene: &ComponentScene, session: SceneSession) -> (Engine, crate::Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    (engine, runtime)
}

#[test]
fn host_window_get_reads_the_fixed_headless_window_until_a_host_reports() {
    let scene = scene(
        r#"return { on_update = function(_, _, _, host)
            local w = host.window.get()
            local sizes = host.window.resolutions()
            local last = sizes[#sizes]
            host.log(string.format("%s %dx%d of %dx%d %s %s | %d sizes, last %dx%d",
                w.mode, w.width, w.height, w.display_width, w.display_height,
                tostring(w.refresh_rate), tostring(w.vsync), #sizes, last.width, last.height))
        end }"#,
    );
    let (mut engine, mut runtime) = start(&scene, session());
    assert_eq!(runtime.window_state(), WindowState::HEADLESS);
    engine.step(&mut runtime).unwrap();
    let seen = |runtime: &crate::Runtime| runtime.script_logs().last().unwrap().message.clone();
    assert_eq!(
        seen(&runtime),
        "Windowed 1280x720 of 1920x1080 nil true | 10 sizes, last 1920x1080"
    );
    // A host with a window reports it before the frame's ticks.
    runtime.set_window_state(WindowState {
        mode: WindowMode::Borderless,
        width: 1280,
        height: 720,
        display_width: 1280,
        display_height: 720,
        refresh_rate: Some(60.0),
        vsync: false,
    });
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        seen(&runtime),
        "Borderless 1280x720 of 1280x720 60.0 false | 3 sizes, last 1280x720"
    );
}

#[test]
fn the_window_table_is_read_only() {
    let code = "return { on_update = function(_, _, _, host) host.window.width = 1 end }";
    let (mut engine, mut runtime) = start(&scene(code), session());
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("read-only"), "{}", error.message);
}

#[test]
fn host_window_set_waits_for_the_host_and_the_last_call_wins() {
    use rot_scene::window_settings::{WindowChange, WindowRequest};
    let scene = scene(
        r#"return { on_update = function(_, _, _, host)
            host.window.set({ mode = "borderless", vsync = false })
            host.window.set({ mode = "Windowed", width = 960, height = 540 })
            host.window.set({ width = 1, height = 16384 })
            -- A request does not change what this run reads.
            assert(host.window.get().width == 1280 and host.window.get().vsync)
        end }"#,
    );
    let (mut engine, mut runtime) = start(&scene, session());
    assert_eq!(runtime.take_window_request(), None);
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    // Two ticks before the host looked: one merged request, the last
    // fields winning, the size kept within 800 x 540 and the display.
    assert_eq!(
        runtime.take_window_request(),
        Some(WindowRequest {
            reset: false,
            change: WindowChange {
                mode: Some(WindowMode::Windowed),
                size: Some([800, 1080]),
                vsync: Some(false),
            },
        })
    );
    assert_eq!(runtime.take_window_request(), None);
    assert_eq!(runtime.window_state(), WindowState::HEADLESS);
}

#[test]
fn host_window_refusals_are_named_errors_and_change_nothing() {
    for (call, message) in [
        (
            r#"host.window.set({ mode = "Fullscreen" })"#,
            r#"Unknown window mode "Fullscreen"; use Windowed or Borderless"#,
        ),
        (
            "host.window.set({ mode = 2 })",
            r#"host.window.set: mode must be "Windowed" or "Borderless""#,
        ),
        (
            "host.window.set({ width = 960.5, height = 540 })",
            "host.window.set: width must be a whole number from 1 to 16384",
        ),
        (
            "host.window.set({ width = 0/0, height = 540 })",
            "host.window.set: width must be a whole number from 1 to 16384",
        ),
        (
            "host.window.set({ width = 960, height = 1/0 })",
            "host.window.set: height must be a whole number from 1 to 16384",
        ),
        (
            "host.window.set({ width = 960, height = 0 })",
            "host.window.set: height must be a whole number from 1 to 16384",
        ),
        (
            "host.window.set({ width = 16385, height = 540 })",
            "host.window.set: width must be a whole number from 1 to 16384",
        ),
        (
            r#"host.window.set({ width = "960", height = 540 })"#,
            "host.window.set: width must be a whole number from 1 to 16384",
        ),
        (
            "host.window.set({ width = 960 })",
            "host.window.set: give width and height together",
        ),
        (
            r#"host.window.set({ vsync = "off" })"#,
            "host.window.set: vsync must be true or false",
        ),
        (
            "host.window.set({ fullscreen = true })",
            r#"host.window.set: unknown field "fullscreen"; use mode, width, height or vsync"#,
        ),
        (
            "host.window.set(\"Windowed\")",
            "host.window.set takes a table",
        ),
        ("host.window.set()", "host.window.set takes a table"),
    ] {
        let code = format!(
            "return {{ on_update = function(_, _, _, host) host.window.set({{ vsync = false }}) {call} end }}"
        );
        let (mut engine, mut runtime) = start(&scene(&code), session());
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
        // The tick is discarded, with the valid call before the refusal.
        assert_eq!(runtime.take_window_request(), None, "{call}");
    }
}

/// A game whose state depends on every tick: a mover driven by input and
/// random numbers, with or without window calls that also read the
/// window into the game's movement.
fn game(calls: bool) -> ComponentScene {
    let calls = if calls {
        r#"local w = host.window.get()
           local sizes = host.window.resolutions()
           t.translation[2] = t.translation[2] + (w.width - 1280) + (#sizes - 10)
           host.window.set({ mode = "Borderless", width = 960, height = 540, vsync = false })
           host.window.set({ mode = "Windowed" })"#
    } else {
        ""
    };
    let code = format!(
        r#"return {{ on_update = function(t, _, dt, host)
            t.translation[1] = t.translation[1] + host.axis("move") * dt + math.random() * 0.01
            {calls}
        end }}"#
    );
    let mut scene = scene(&code);
    scene.actions = serde_json::from_value(serde_json::json!({
        "move": {"kind":{"type":"axis1d","negative":["a"],"positive":["d"]}}
    }))
    .unwrap();
    scene
}

fn input(tick: u64) -> rot_scene::input::ActionFrame {
    rot_scene::input::ActionFrame(BTreeMap::from([(
        "move".into(),
        rot_scene::input::ActionValue::Axis1d {
            value: [1.0, -1.0, 0.0][tick as usize % 3],
        },
    )]))
}

#[test]
fn a_replay_is_the_same_with_and_without_window_calls() {
    let run = |calls: bool| {
        let (mut engine, mut runtime) = start(&game(calls), session());
        let mut poses = Vec::new();
        for tick in 0..120 {
            engine
                .step_with_pointer_input(&mut runtime, &input(tick), None)
                .unwrap();
            poses.push(runtime.component_transforms().unwrap().to_vec());
        }
        (
            poses,
            runtime.tick(),
            runtime.take_window_request().is_some(),
        )
    };
    let plain = run(false);
    let calling = run(true);
    assert_eq!(calling.0, plain.0);
    assert_eq!((plain.1, calling.1), (120, 120));
    assert!(!plain.2 && calling.2);
}

#[test]
fn a_play_check_is_the_same_with_and_without_window_calls() {
    use crate::play_check::{self, CheckIdentity, Comparison, Expectation, PlayCheck, Selection};
    let reports: Vec<_> = [false, true]
        .into_iter()
        .map(|calls| {
            let scene = game(calls);
            let identity = CheckIdentity::for_saved_scene(
                "a".repeat(64),
                &scene.actions,
                "b".repeat(64),
                16_666_667,
            )
            .unwrap();
            let case = PlayCheck {
                format: play_check::FORMAT.into(),
                version: play_check::VERSION,
                name: "Window calls".into(),
                identity: identity.clone(),
                frames: (0..30).map(input).collect(),
                expectations: vec![Expectation {
                    select: Selection::Translation {
                        object_id: "menu".into(),
                    },
                    comparison: Comparison::Equals {
                        expected: rot_scene::StateValue::Vec3([0.0, 0.0, 0.0]),
                        tolerance: Some(1000.0),
                    },
                }],
                scene_load: None,
            };
            play_check::run_component(
                &scene,
                &case,
                identity,
                &Default::default(),
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            )
        })
        .collect();
    assert_eq!(
        reports[0].status,
        play_check::Status::Passed,
        "{:?}",
        reports[0]
    );
    assert_eq!(
        serde_json::to_value(&reports[0]).unwrap(),
        serde_json::to_value(&reports[1]).unwrap()
    );
}

fn stored(store: &rot_support::save_data::SaveStore) -> SceneSession {
    session().with_save_store(store.clone())
}

fn saved(store: &rot_support::save_data::SaveStore) -> serde_json::Value {
    store
        .load("default")
        .map(|slot| serde_json::Value::Object(slot.data))
        .unwrap_or_default()
}

#[test]
fn the_window_choice_is_saved_only_as_asked_and_a_reset_clears_it() {
    use rot_scene::window_settings::WindowChange;
    let temp = tempfile::tempdir().unwrap();
    let store =
        rot_support::save_data::SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Window")
            .unwrap();
    // A game that never asks writes nothing at all.
    let (mut engine, mut runtime) = start(
        &scene("return { on_update = function() end }"),
        stored(&store),
    );
    engine.step(&mut runtime).unwrap();
    assert!(runtime.flush_saves().is_empty());
    assert_eq!(saved(&store), serde_json::json!({}));
    assert_eq!(crate::saved_window(&store), None);

    let (mut engine, mut runtime) = start(
        &scene(
            r#"return { on_update = function(_, _, _, host)
                host.window.set({ mode = "Windowed", width = 960, height = 540 })
            end }"#,
        ),
        stored(&store),
    );
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
    }
    assert!(runtime.flush_saves().is_empty());
    // Only the fields asked for; vertical sync stays the project's.
    assert_eq!(
        saved(&store)["rot.settings"]["window"],
        serde_json::json!({"mode": "windowed", "width": 960, "height": 540})
    );
    assert_eq!(
        crate::saved_window(&store),
        Some(WindowChange {
            mode: Some(WindowMode::Windowed),
            size: Some([960, 540]),
            vsync: None
        })
    );
    // A later choice keeps the earlier fields it does not name.
    let (mut engine, mut runtime) = start(
        &scene(
            r#"return { on_update = function(_, _, _, host)
                host.window.set({ vsync = false })
            end }"#,
        ),
        stored(&store),
    );
    engine.step(&mut runtime).unwrap();
    assert!(runtime.flush_saves().is_empty());
    assert_eq!(
        saved(&store)["rot.settings"]["window"],
        serde_json::json!({"mode": "windowed", "width": 960, "height": 540, "vsync": false})
    );
    // Reset clears the saved choice and asks the host for the project's.
    let (mut engine, mut runtime) = start(
        &scene(r#"return { on_update = function(_, _, _, host) host.window.reset() end }"#),
        stored(&store),
    );
    engine.step(&mut runtime).unwrap();
    assert!(runtime.flush_saves().is_empty());
    assert_eq!(
        saved(&store)
            .get("rot.settings")
            .and_then(|s| s.get("window")),
        None
    );
    assert_eq!(crate::saved_window(&store), None);
    assert_eq!(
        runtime.take_window_request(),
        Some(rot_scene::window_settings::WindowRequest {
            reset: true,
            change: WindowChange::default()
        })
    );
}

fn put(store: &rot_support::save_data::SaveStore, data: &serde_json::Value) {
    let revision = store.load("default").unwrap().revision;
    store
        .write("default", &revision, data.as_object().unwrap())
        .unwrap();
}

#[test]
fn saved_window_files_load_in_both_directions() {
    let temp = tempfile::tempdir().unwrap();
    let store =
        rot_support::save_data::SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Window")
            .unwrap();
    // A file from before this version, with quality and a binding only,
    // loads and has no window choice.
    let older = serde_json::json!({
        "rot.settings": {"quality": {"level": "Low"}, "language": "fr"},
        "progress": 3
    });
    put(&store, &older);
    assert_eq!(crate::saved_window(&store), None);
    // Saving a window choice keeps every other key as it was.
    let (mut engine, mut runtime) = start(
        &scene(
            r#"return { on_update = function(_, _, _, host) host.window.set({ mode = "borderless" }) end }"#,
        ),
        stored(&store),
    );
    engine.step(&mut runtime).unwrap();
    assert!(runtime.flush_saves().is_empty());
    let mut newer = older.clone();
    newer["rot.settings"]["window"] = serde_json::json!({"mode": "borderless"});
    assert_eq!(saved(&store), newer);
    // An older player reads only the keys it knows and, writing its own
    // settings, copies the settings map whole, so the window key it does
    // not know survives: `update_settings` edits a clone of the map.
    let (mut engine, mut runtime) = start(
        &scene(r#"return { on_update = function(_, _, _, host) host.quality.set("High") end }"#),
        stored(&store).with_quality(rot_scene::quality::QualitySettings::default()),
    );
    engine.step(&mut runtime).unwrap();
    assert!(runtime.flush_saves().is_empty());
    assert_eq!(
        saved(&store)["rot.settings"]["window"],
        serde_json::json!({"mode": "borderless"})
    );
    // Damaged fields are left out, not refused.
    put(
        &store,
        &serde_json::json!({"rot.settings": {"window": {
            "mode": "Exclusive", "width": 0, "height": 720, "vsync": "yes"
        }}}),
    );
    assert_eq!(crate::saved_window(&store), None);
}

#[test]
fn a_mode_chosen_with_f11_is_saved_without_asking_the_host_again() {
    use rot_scene::window_settings::WindowChange;
    let temp = tempfile::tempdir().unwrap();
    let store =
        rot_support::save_data::SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Window")
            .unwrap();
    let (_, mut runtime) = start(
        &scene("return { on_start = function() end }"),
        stored(&store),
    );
    runtime.remember_window(WindowChange {
        mode: Some(WindowMode::Borderless),
        ..Default::default()
    });
    assert!(runtime.flush_saves().is_empty());
    assert_eq!(runtime.take_window_request(), None);
    assert_eq!(
        crate::saved_window(&store).and_then(|change| change.mode),
        Some(WindowMode::Borderless)
    );
}
