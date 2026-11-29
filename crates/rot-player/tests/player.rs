use std::fs;
use std::path::Path;
use std::process::Command;

use rot_scene::component_scene::ComponentScene;
use rot_scene::{Scene, Session, Transform};
use serde_json::{json, Value};

fn write_empty_package(root: &std::path::Path, id: &str) {
    let scene = ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap()).unwrap();
    scene.save_new(root.join("scene.json")).unwrap();
    fs::write(
        root.join("app.json"),
        serde_json::to_vec(&json!({
            "format": "rot-application",
            "version": 5,
            "title": id,
            "scene": "scene.json",
            "tick_nanos": 16_666_667_u64,
            "meshes": {},
            "texture_roles": {}
        }))
        .unwrap(),
    )
    .unwrap();
}

#[test]
fn creation_info_reports_runtime_profile() {
    let output = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation-info")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let info: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(info["format"], "rot-runtime");
    assert_eq!(info["version"], 1);
    assert_eq!(info["descriptor_format"], rot_app::creation::FORMAT);
    assert_eq!(info["descriptor_version"], rot_app::creation::VERSION);
}

#[test]
fn packaged_application_runs_sibling_app_json_from_unrelated_cwd() {
    let tmp_root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(tmp_root).unwrap();
    let directory = tempfile::tempdir_in(tmp_root).unwrap();
    let game = directory.path().join("game");
    let unrelated_cwd = directory.path().join("elsewhere");
    fs::create_dir(&game).unwrap();
    fs::create_dir(&unrelated_cwd).unwrap();

    let exe = game.join("application");
    fs::copy(env!("CARGO_BIN_EXE_rot-player"), &exe).unwrap();

    let mut session = Session::new(Scene::demo()).unwrap();
    let revision = session.scene().revision;
    session
        .create_behavior(
            revision,
            "step",
            rot_scene::BehaviorSource {
                label: None,
                language_id: "lua54".into(),
                host_api_version: 5,
                text: "return {update=function(o,p,dt) o.translation[1]=o.translation[1]+dt*2; return {transform=o} end}"
                    .into(),
            },
            "left",
            rot_scene::BehaviorBinding {
                target: rot_scene::BindingTarget::Object("left".into()),
                source_id: "step".into(),
                enabled: true,
                properties: Default::default(),
                state_defaults: Default::default(),
                commands: Default::default(),
            },
        )
        .unwrap();
    let component_scene = ComponentScene::from_legacy(&session).unwrap();
    component_scene.save_new(game.join("scene.json")).unwrap();
    fs::write(
        game.join("app.json"),
        serde_json::to_vec(&json!({
            "format": "rot-application",
            "version": 5,
            "title": "Packaged Game",
            "scene": "scene.json",
            "tick_nanos": 100_000_000_u64,
            "meshes": {},
            "texture_roles": {}
        }))
        .unwrap(),
    )
    .unwrap();

    let run = Command::new(&exe)
        .current_dir(&unrelated_cwd)
        .args(["--headless", "--ticks", "5"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let result: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(result["mode"], "creation");
    assert_eq!(result["tick"], "5");
    let x = result["runtime_scene"]["objects"][0]["transform"]["translation"][0]
        .as_f64()
        .unwrap();
    assert!((x - (-1.0)).abs() < 1e-5, "expected x ~= -1.0, got {x}");
}

#[test]
fn explicit_creation_supports_empty_scene_and_start_transition() {
    let directory = tempfile::tempdir().unwrap();
    let empty_dir = directory.path().join("empty");
    fs::create_dir(&empty_dir).unwrap();
    write_empty_package(&empty_dir, "empty");

    let run = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation")
        .arg(empty_dir.join("app.json"))
        .args(["--headless", "--ticks", "4"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let result: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(result["mode"], "creation");
    assert_eq!(result["scene_id"], "empty");
    assert_eq!(result["tick"], "4");

    // Start transition package
    let start_dir = directory.path().join("start");
    let target_dir = start_dir.join(rot_app::creation::STARTUP_TARGET_DIRECTORY);
    fs::create_dir_all(&target_dir).unwrap();
    write_empty_package(&target_dir, "level1");
    // A destination that logs during reset and tick must still produce a single JSON report.
    let scene_path = target_dir.join("scene.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&scene_path).unwrap()).unwrap();
    document["scene"]["script_files"] = json!({"logger": {
        "asset_id": "logger", "path": "logger.lua",
        "text": "return {on_start=function(o,p,h) h.log('started') end, on_update=function(o,p,dt,h) h.log('stepped') end}"
    }});
    document["scene"]["objects"] = json!([{
        "id": "logger-object", "name": "Logger", "enabled": true, "transform": Transform::default(),
        "components": [{"id": "logger-script", "enabled": true, "type": "script",
            "binding": {"object_id": "logger-object", "source_id": "logger", "enabled": true, "properties": {}}}]
    }]);
    fs::write(&scene_path, serde_json::to_vec(&document).unwrap()).unwrap();

    let mut title =
        ComponentScene::from_legacy(&Session::new(Scene::empty("title")).unwrap()).unwrap();
    title.actions.insert(
        "start".into(),
        rot_scene::input::ActionDefinition {
            label: None,
            kind: rot_scene::input::ActionKind::Button {
                keys: vec![rot_scene::input::InputKey::Enter],
                mouse_buttons: vec![],
                gamepad_buttons: vec![],
            },
        },
    );
    title.hud = rot_scene::hud::Hud {
        enabled: true,
        panels: vec![rot_scene::hud::HudPanel {
            elements: vec![rot_scene::hud::HudLabel {
                id: "start-game".into(),
                enabled_when: None,
                source: rot_scene::hud::HudSource::ActionButton {
                    caption: "Start".into(),
                    action_id: "start".into(),
                },
            }],
            ..Default::default()
        }],
    };
    title.save_new(start_dir.join("scene.json")).unwrap();
    fs::write(
        start_dir.join("app.json"),
        serde_json::to_vec(&json!({
            "format": "rot-application",
            "version": 5,
            "title": "title",
            "scene": "scene.json",
            "tick_nanos": 16_666_667_u64,
            "meshes": {},
            "texture_roles": {}
        }))
        .unwrap(),
    )
    .unwrap();
    let route =
        rot_app::creation::StartupTransition::new("title".into(), "start".into(), "level1".into());
    fs::write(
        start_dir.join(rot_app::creation::STARTUP_TRANSITION_NAME),
        serde_json::to_vec(&route).unwrap(),
    )
    .unwrap();
    let input_path = directory.path().join("input.json");
    fs::write(
        &input_path,
        serde_json::to_vec(&json!([{
            "start": {"type": "button", "held": true, "pressed": true, "released": false}
        }]))
        .unwrap(),
    )
    .unwrap();

    let hud_path = directory.path().join("hud.json");
    fs::write(
        &hud_path,
        br#"[{"after_tick":"0","button_id":"start-game"}]"#,
    )
    .unwrap();

    for (flag, path) in [
        ("--input-frames", &input_path),
        ("--hud-activations", &hud_path),
    ] {
        let transition_run = Command::new(env!("CARGO_BIN_EXE_rot-player"))
            .arg("--creation")
            .arg(start_dir.join("app.json"))
            .args(["--headless", "--ticks", "4", flag])
            .arg(path)
            .output()
            .unwrap();
        assert!(
            transition_run.status.success(),
            "{}",
            String::from_utf8_lossy(&transition_run.stderr)
        );
        let transition_json: Value = serde_json::from_slice(&transition_run.stdout).unwrap();
        assert_eq!(transition_json["transition_phase"], "destination");
        assert_eq!(transition_json["scene_id"], "level1");
        let logs = String::from_utf8_lossy(&transition_run.stderr);
        assert!(logs.contains("[Script][logger-object] started"), "{logs}");
        assert!(logs.contains("[Script][logger-object] stepped"), "{logs}");
    }
}

#[test]
fn missing_corrupt_symlink_and_play_check_failures_exit_with_code_two() {
    let directory = tempfile::tempdir().unwrap();
    let missing = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation")
        .arg(directory.path().join("app.json"))
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));

    let corrupt_dir = directory.path().join("corrupt");
    fs::create_dir(&corrupt_dir).unwrap();
    fs::write(corrupt_dir.join("app.json"), b"{not valid json").unwrap();
    let corrupt = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation")
        .arg(corrupt_dir.join("app.json"))
        .args(["--headless", "--ticks", "1"])
        .output()
        .unwrap();
    assert_eq!(corrupt.status.code(), Some(2));

    #[cfg(unix)]
    {
        let link_dir = directory.path().join("linked");
        let real_dir = directory.path().join("real");
        fs::create_dir(&link_dir).unwrap();
        fs::create_dir(&real_dir).unwrap();
        write_empty_package(&real_dir, "real");
        std::os::unix::fs::symlink(real_dir.join("app.json"), link_dir.join("app.json")).unwrap();
        let symlinked = Command::new(env!("CARGO_BIN_EXE_rot-player"))
            .arg("--creation")
            .arg(link_dir.join("app.json"))
            .args(["--headless", "--ticks", "1"])
            .output()
            .unwrap();
        assert_eq!(symlinked.status.code(), Some(2));
    }

    // Play-check failure and success on a packaged flat scene
    let check_dir = directory.path().join("check");
    fs::create_dir_all(check_dir.join("resources")).unwrap();
    let mut session = Session::new(Scene::demo()).unwrap();
    let scene_bytes = session.snapshot_bytes().unwrap();
    fs::write(check_dir.join("resources/scene.json"), &scene_bytes).unwrap();
    let tick_nanos = 100_000_000_u64;
    fs::write(
        check_dir.join("app.json"),
        serde_json::to_vec(&json!({
            "format": "rot-application",
            "version": 5,
            "title": "PlayCheck",
            "scene": "resources/scene.json",
            "tick_nanos": tick_nanos,
            "meshes": {},
            "texture_roles": {}
        }))
        .unwrap(),
    )
    .unwrap();
    let pins = std::collections::BTreeMap::new();
    let identity = rot_behavior::play_check::CheckIdentity::capture(
        &session,
        rot_assets::resource_identity(&pins),
        tick_nanos,
    )
    .unwrap();
    let pass_case = rot_behavior::play_check::PlayCheck {
        format: rot_behavior::play_check::FORMAT.into(),
        version: rot_behavior::play_check::VERSION,
        name: "pass".into(),
        identity,
        frames: vec![Default::default(); 2],
        expectations: vec![rot_behavior::play_check::Expectation {
            select: rot_behavior::play_check::Selection::Translation {
                object_id: "left".into(),
            },
            comparison: rot_behavior::play_check::Comparison::Equals {
                expected: rot_scene::StateValue::Vec3([-2.0, 0.0, 0.0]),
                tolerance: Some(1e-4),
            },
        }],
    };
    fs::write(
        check_dir.join(rot_behavior::play_check::PACKAGED_PATH),
        pass_case.encode().unwrap(),
    )
    .unwrap();
    let passed = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation")
        .arg(check_dir.join("app.json"))
        .arg("--play-check")
        .output()
        .unwrap();
    assert!(
        passed.status.success(),
        "{}",
        String::from_utf8_lossy(&passed.stderr)
    );
    let report: Value = serde_json::from_slice(&passed.stdout).unwrap();
    assert_eq!(report["status"], "passed");

    // Mutate scene after capturing identity -> stale -> exit 2
    session
        .edit_transforms(
            session.scene().revision,
            &[(
                "left".into(),
                Transform {
                    translation: [9.0, 0.0, 0.0],
                    ..Transform::default()
                },
            )],
        )
        .unwrap();
    fs::write(
        check_dir.join("resources/scene.json"),
        session.snapshot_bytes().unwrap(),
    )
    .unwrap();
    let failed = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation")
        .arg(check_dir.join("app.json"))
        .arg("--play-check")
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(2));
}

#[test]
fn packaged_player_requires_lua_module_and_runs_destroy_when_it_exits() {
    let directory = tempfile::tempdir().unwrap();
    write_empty_package(directory.path(), "module-test");
    let scene_path = directory.path().join("scene.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&scene_path).unwrap()).unwrap();
    document["scene"]["script_files"] = json!({"entry": {
        "asset_id": "entry", "path": "Assets/entry.lua",
        "text": r#"local helper = require("Scripts/helper")
            return {on_update = function(t) t.translation[1] = helper.position end,
                on_destroy = function(t, p, h) h.log("destroyed at frame " .. h.frame()) end}"#
    }});
    document["scene"]["script_modules"] = json!({"Assets/Scripts/helper.lua": {
        "asset_id": "helper", "path": "Assets/Scripts/helper.lua",
        "text": "return {position = 37}"
    }});
    document["scene"]["objects"] = json!([{
        "id": "test-object", "name": "Test Object", "enabled": true, "transform": Transform::default(),
        "components": [{"id": "test-script", "enabled": true, "type": "script",
            "binding": {"object_id": "test-object", "source_id": "entry", "enabled": true, "properties": {}}}]
    }]);
    fs::write(&scene_path, serde_json::to_vec(&document).unwrap()).unwrap();

    let run = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation")
        .arg(directory.path().join("app.json"))
        .args(["--headless", "--ticks", "4"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{stderr}");
    let result: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(
        result["runtime_scene"]["objects"][0]["transform"]["translation"][0],
        37.0
    );
    assert_eq!(
        stderr.matches("destroyed at frame 4").count(),
        1,
        "{stderr}"
    );
}

#[test]
fn packaged_player_replays_sixty_fractional_mouse_ticks_into_camera_yaw() {
    let directory = tempfile::tempdir().unwrap();
    write_empty_package(directory.path(), "mouse-orbit");
    let scene_path = directory.path().join("scene.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&scene_path).unwrap()).unwrap();
    document["scene"]["actions"] = json!({
        "yaw": {"kind":{"type":"axis1d","negative":[],"positive":[],"mouse":"x"}}
    });
    document["scene"]["objects"] = json!([{
        "id":"camera", "name":"Game Camera", "enabled":true, "transform":Transform::default(),
        "components": [
            {"id":"game-camera","enabled":true,"type":"camera","view":{
                "type":"transform_perspective","vertical_fov_degrees":46.0,
                "clip":{"near":0.08,"far":230.0}
            }},
            {"id":"orbit-script","enabled":true,"type":"script","binding":{
                "object_id":"camera","source_id":"orbit","enabled":true,"properties":{}
            }}
        ]
    }]);
    document["scene"]["gameplay_camera"] = "game-camera".into();
    document["scene"]["script_files"] = json!({"orbit":{
        "asset_id":"orbit","path":"Assets/orbit.lua",
        "text":"return {on_update=function(t, _, _, h) t.rotation[2]=t.rotation[2]+h.axis('yaw') end}"
    }});
    fs::write(&scene_path, serde_json::to_vec(&document).unwrap()).unwrap();

    let frames_path = directory.path().join("frames.json");
    let frame = json!({"yaw":{"type":"axis1d","value":0.03125}});
    fs::write(&frames_path, serde_json::to_vec(&vec![frame; 60]).unwrap()).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation")
        .arg(directory.path().join("app.json"))
        .args(["--headless", "--ticks", "60", "--input-frames"])
        .arg(&frames_path)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let result: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(result["tick"], "60");
    let yaw = result["runtime_scene"]["objects"][0]["transform"]["rotation"][1]
        .as_f64()
        .unwrap();
    assert!((yaw - 1.875).abs() < 1e-6, "expected yaw 1.875, got {yaw}");
}

#[test]
fn packaged_player_switches_camera_from_lua_and_keeps_saved_priorities() {
    let directory = tempfile::tempdir().unwrap();
    write_empty_package(directory.path(), "camera-switch");
    let scene_path = directory.path().join("scene.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&scene_path).unwrap()).unwrap();
    let camera = |id: &str, fov, priority| {
        json!({"id":id,"enabled":true,"type":"camera","priority":priority,"view":{
            "type":"transform_perspective","vertical_fov_degrees":fov
        }})
    };
    document["scene"]["objects"] = json!([
        {"id":"follow","name":"Follow Camera","enabled":true,"transform":Transform::default(),
         "components":[camera("follow-lens", 45, 3),{
            "id":"director","enabled":true,"type":"script",
            "binding":{"object_id":"follow","source_id":"director","enabled":true,"properties":{}}
         }]},
        {"id":"overlook","name":"Goal Camera","enabled":true,
         "transform":Transform { translation: [5.0, 4.0, -3.0], ..Default::default() },
         "components":[camera("goal-lens", 70, -12)]}
    ]);
    document["scene"]["gameplay_camera"] = json!("follow-lens");
    document["scene"]["script_files"] = json!({"director":{
        "asset_id":"director","path":"Assets/director.lua","text":r#"return {
            on_start = function(_, _, h) assert(h.active_camera().priority == 3) end,
            on_update = function(_, _, _, h)
                if h.frame() == 1 then
                    local goal = h.find("overlook"):component("Camera")
                    assert(goal.priority == -12)
                    h.set_active_camera(goal, {blend = 1})
                else
                    assert(h.active_camera().priority == 4 and h.active_camera().fov == 70)
                end
            end
        }"#
    }});
    fs::write(&scene_path, serde_json::to_vec(&document).unwrap()).unwrap();

    let run = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation")
        .arg(directory.path().join("app.json"))
        .args(["--headless", "--ticks", "2"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let result: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(
        result["runtime_scene"]["objects"][1]["components"][0]["priority"],
        4
    );
    assert_eq!(result["player_view"]["eye"], json!([5.0, 4.0, -3.0]));
    let files: Value = serde_json::from_slice(&fs::read(&scene_path).unwrap()).unwrap();
    assert_eq!(
        files["scene"]["objects"][1]["components"][0]["priority"],
        -12
    );
}

#[test]
fn legacy_initial_framing_can_coexist_with_an_undesignated_camera() {
    let directory = tempfile::tempdir().unwrap();
    write_empty_package(directory.path(), "undesignated-camera");
    let manifest_path = directory.path().join("app.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["initial_camera"] = json!({
        "target":[0.0,0.0,0.0], "yaw":0.25, "pitch":0.5, "distance":8.0, "orthographic":false
    });
    fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let scene_path = directory.path().join("scene.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&scene_path).unwrap()).unwrap();
    document["scene"]["objects"] = json!([{
        "id":"camera","name":"Camera","enabled":true,
        "transform":Transform {translation:[1.0,2.0,3.0], ..Default::default()},
        "components":[{"id":"lens","enabled":true,"type":"camera","view":{
            "type":"transform_perspective","vertical_fov_degrees":45
        }}]
    }]);
    let play = |document: &Value| {
        fs::write(&scene_path, serde_json::to_vec(document).unwrap()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_rot-player"))
            .arg("--creation")
            .arg(&manifest_path)
            .args(["--headless", "--ticks", "1"])
            .output()
            .unwrap()
    };
    let run = play(&document);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let report: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(report["player_view"]["eye"], json!([1.0, 2.0, 3.0]));
    assert_eq!(report["initial_camera"], manifest["initial_camera"]);

    document["scene"]["gameplay_camera"] = json!("lens");
    let rejected = play(&document);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("Remove legacy initial camera framing")
    );
}
