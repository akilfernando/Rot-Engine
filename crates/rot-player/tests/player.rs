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
fn headless_output_ignores_the_development_build_flag() {
    let run = |development: bool| {
        let directory = tempfile::tempdir().unwrap();
        write_empty_package(directory.path(), "dev-check");
        if development {
            let path = directory.path().join("app.json");
            let mut descriptor: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            descriptor["development"] = json!(true);
            fs::write(&path, serde_json::to_vec(&descriptor).unwrap()).unwrap();
        }
        let output = Command::new(env!("CARGO_BIN_EXE_rot-player"))
            .arg("--creation")
            .arg(directory.path().join("app.json"))
            .args(["--headless", "--ticks", "3"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    let normal = run(false);
    assert!(!normal.is_empty());
    assert_eq!(normal, run(true));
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
            set: None,
            interaction: None,
            processors: Default::default(),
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
        scene_load: None,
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

fn write_scene_script(root: &Path, text: &str) {
    let path = root.join("scene.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    document["scene"]["script_files"] = json!({"flow": {
        "asset_id": "flow", "path": "flow.lua", "text": text
    }});
    document["scene"]["objects"] = json!([{
        "id":"controller", "name":"Controller", "enabled":true, "transform": Transform::default(),
        "components":[{"id":"script","enabled":true,"type":"script","binding":{
            "object_id":"controller","source_id":"flow","enabled":true,"properties":{}
        }}]
    }]);
    fs::write(path, serde_json::to_vec(&document).unwrap()).unwrap();
}

#[test]
fn packaged_script_load_reload_and_quit_keep_committed_session() {
    use rot_app::creation::{BuildScene, SceneCatalog, SCENE_CATALOG_NAME};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let target = root.join("scenes/1");
    fs::create_dir_all(&target).unwrap();
    write_empty_package(root, "source");
    write_empty_package(&target, "destination");
    write_scene_script(
        root,
        r#"return {on_update=function(o,p,dt,h)
        h.globals.score = {value=7}
        h.load_scene("level-two")
        h.globals.score.value = 8
        h.set_time_scale(0.5)
    end}"#,
    );
    write_scene_script(
        &target,
        r#"return {on_start=function(o,p,h)
        assert(h.globals.score.value == 8 and h.time_scale() == 0.5)
        if h.globals.reloaded then h.log("reloaded"); h.quit()
        else h.globals.reloaded=true; h.reload_scene() end
    end}"#,
    );
    let catalog = SceneCatalog::new(vec![
        BuildScene {
            scene_id: "source".into(),
            file: "title.scene.json".into(),
            manifest: "app.json".into(),
        },
        BuildScene {
            scene_id: "destination".into(),
            file: "level-two.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        },
    ])
    .unwrap();
    fs::write(
        root.join(SCENE_CATALOG_NAME),
        serde_json::to_vec(&catalog).unwrap(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation")
        .arg(root.join("app.json"))
        .args(["--headless", "--ticks", "20"])
        .output()
        .unwrap();
    let logs = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{logs}");
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["scene_id"], "destination");
    assert_eq!(result["host_tick"], "2");
    assert_eq!(result["tick"], "0");
    assert_eq!(logs.matches("[Script][controller] reloaded").count(), 1);
}

#[test]
fn a_built_two_scene_run_carries_a_kept_object() {
    use rot_app::creation::{BuildScene, SceneCatalog, SCENE_CATALOG_NAME};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let target = root.join("scenes/1");
    fs::create_dir_all(&target).unwrap();
    write_empty_package(root, "source");
    write_empty_package(&target, "destination");
    write_scene_script(
        root,
        r#"local ticks = 0
        return {on_update=function(o,p,dt,h)
            ticks = ticks + 1
            if ticks == 1 then
                h.keep(h.find("badge"))
                local badge = h.find("badge")
                local pose = badge.transform
                pose.translation = {4,5,6}
                badge:set_transform(pose)
            else
                h.load_scene("level-two")
            end
        end}"#,
    );
    let path = root.join("scene.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    document["scene"]["objects"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id":"badge", "name":"Badge", "enabled":true, "transform": Transform::default(),
            "components":[]
        }));
    fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
    write_scene_script(
        &target,
        r#"return {on_start=function(o,p,h)
            local badge = h.find("badge")
            h.log(string.format("badge %s kept %s at %g",
                tostring(badge ~= nil), tostring(badge and h.is_kept(badge)),
                badge and badge.transform.translation[2] or -1))
            h.quit()
        end}"#,
    );
    let catalog = SceneCatalog::new(vec![
        BuildScene {
            scene_id: "source".into(),
            file: "title.scene.json".into(),
            manifest: "app.json".into(),
        },
        BuildScene {
            scene_id: "destination".into(),
            file: "level-two.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        },
    ])
    .unwrap();
    fs::write(
        root.join(SCENE_CATALOG_NAME),
        serde_json::to_vec(&catalog).unwrap(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rot-player"))
        .arg("--creation")
        .arg(root.join("app.json"))
        .args(["--headless", "--ticks", "20"])
        .output()
        .unwrap();
    let logs = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{logs}");
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["scene_id"], "destination");
    assert_eq!(
        logs.matches("[Script][controller] badge true kept true at 5")
            .count(),
        1,
        "{logs}"
    );
}

#[test]
fn a_headless_replay_that_outlasts_the_game_still_reports() {
    // The game reaches its goal on its third tick and then pauses in its
    // Game UI or quits; the replay supplies frames past that point.
    for (stop, ended, tick) in [
        ("h.ui.pause(true)", "paused", "3"),
        ("h.quit()", "quit", "3"),
        ("", "ticks", "8"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        write_empty_package(root, "goal");
        write_scene_script(
            root,
            &format!(
                "local ticks = 0
                return {{on_update=function(o,p,dt,h)
                    ticks = ticks + 1
                    if ticks == 3 then {stop} end
                end}}"
            ),
        );
        let frames = root.join("frames.json");
        fs::write(&frames, serde_json::to_vec(&vec![json!({}); 6]).unwrap()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rot-player"))
            .arg("--creation")
            .arg(root.join("app.json"))
            .args(["--headless", "--ticks", "8", "--input-frames"])
            .arg(&frames)
            .output()
            .unwrap();
        let logs = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{ended}: {logs}");
        let result: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{ended}: no report ({error}); {logs}"));
        assert_eq!(result["tick"], tick, "{ended}");
        assert_eq!(result["input"]["ended"], ended, "{result:#}");
        let used = if ended == "ticks" { 6 } else { 3 };
        assert_eq!(result["input"]["supplied_frames"], used, "{ended}");
        assert_eq!(result["input"]["unused_frames"], 6 - used, "{ended}");
    }
}

#[test]
#[ignore = "release timing; run on an idle machine with --release --ignored --nocapture"]
fn measure_scripted_load_of_5000_renderers() {
    use rot_app::{
        creation::{BuildScene, CreationManifest, SceneCatalog},
        Application, ResourceRoot, Runtime,
    };
    use rot_player::player::PlayerApp;
    use rot_scene::component_scene::{Component, ComponentInstance, Geometry, ObjectNode};
    use std::time::{Duration, Instant};

    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("scenes/1");
    fs::create_dir_all(&target).unwrap();
    write_empty_package(tmp.path(), "source");
    write_scene_script(
        tmp.path(),
        "return {on_update=function(o,p,dt,h) h.load_scene('destination') end}",
    );
    write_empty_package(&target, "destination");
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("destination")).unwrap()).unwrap();
    scene.objects = (0..5000)
        .map(|i| ObjectNode {
            id: format!("cube-{i}"),
            name: format!("Cube {i}"),
            enabled: true,
            parent: None,
            tags: vec![],
            layer: 0,
            layer_generation: 0,
            transform: Default::default(),
            components: vec![ComponentInstance {
                id: format!("mesh-{i}"),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry: Geometry::Cube,
                    tint: [1.; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            }],
        })
        .collect();
    fs::remove_file(target.join("scene.json")).unwrap();
    scene.save_new(target.join("scene.json")).unwrap();
    let catalog = SceneCatalog::new(vec![
        BuildScene {
            scene_id: "source".into(),
            file: "source.scene.json".into(),
            manifest: "app.json".into(),
        },
        BuildScene {
            scene_id: "destination".into(),
            file: "destination.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        },
    ])
    .unwrap();
    let root = ResourceRoot::new(tmp.path()).unwrap();
    let manifest = CreationManifest::load(&root).unwrap();
    let dt = manifest.tick_duration();
    for trial in 1..=5 {
        let scene = manifest.load_runtime_scene(&root).unwrap().into_scene();
        let mut app = PlayerApp::from_component_scene(
            "Source".into(),
            scene,
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        app.set_catalog(root.clone(), catalog.clone());
        app.prepare_start_on_worker();
        let mut runtime = Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        runtime.set_running(true);
        let started = Instant::now();
        runtime.advance(dt).unwrap();
        let mut worst = started.elapsed();
        assert!(runtime.app().start_transition_pending());
        while runtime.app().start_transition_pending() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
            let frame = Instant::now();
            runtime.advance(dt).unwrap();
            worst = worst.max(frame.elapsed());
        }
        assert_eq!(runtime.app().content().scene().id, "destination");
        assert_eq!(runtime.app().runtime_tick(), Some(0));
        println!(
            "trial {trial}, 5000 cube renderers, worst host advance {worst:?}, wall {:?}",
            started.elapsed()
        );
        assert!(
            worst < Duration::from_millis(16),
            "trial {trial}: {worst:?}"
        );
    }
}

#[test]
#[ignore = "set ROT_CANOPY_BUILD to the moved native File → Build output"]
fn canopy_walks_to_the_flag_and_loads_fern_ravine() {
    use rot_app::{
        creation::{CreationManifest, SceneCatalog},
        egui, Application, ResourceRoot, Runtime,
    };
    use rot_player::player::PlayerApp;
    use rot_scene::{
        game_ui::UiInput,
        input::{GamepadButton, GamepadEvent, GamepadFrame, InputKey},
    };
    let root =
        ResourceRoot::new(std::env::var_os("ROT_CANOPY_BUILD").expect("ROT_CANOPY_BUILD")).unwrap();
    let startup_manifest = CreationManifest::load(&root).unwrap();
    let startup = startup_manifest.load_runtime_scene(&root).unwrap();
    let catalog = SceneCatalog::load(&root, &startup.scene().id)
        .unwrap()
        .unwrap();
    let level = catalog
        .scenes
        .iter()
        .find(|s| s.file == "level-1.scene.json")
        .unwrap();
    let (resources, manifest, scene) = level.load_destination(&root).unwrap();
    assert!(
        !manifest.physics.is_default(),
        "Canopy must export its collision settings"
    );
    assert_eq!(manifest.physics, startup_manifest.physics);
    let next_level = catalog
        .scenes
        .iter()
        .find(|s| s.file == "level-2.scene.json")
        .unwrap();
    let (_, next_manifest, _) = next_level.load_destination(&root).unwrap();
    assert_eq!(manifest.physics, next_manifest.physics);
    let dt = manifest.tick_duration();
    let mut app = PlayerApp::from_component_scene(
        manifest.title.clone(),
        scene.into_scene(),
        manifest.load_meshes(&resources).unwrap(),
        manifest.load_textures(&resources).unwrap(),
        dt,
    )
    .unwrap();
    app.set_sounds(manifest.load_sounds(&resources).unwrap());
    app.set_clips(
        manifest
            .load_clips(&resources, &Default::default())
            .unwrap(),
    );
    app.set_input_settings(manifest.input);
    app.set_physics_settings(manifest.physics);
    app.set_catalog(root, catalog);
    let mut game = Runtime::new(app, dt).unwrap();
    game.reset().unwrap();
    game.app_mut()
        .action_input(true, &[(InputKey::W, true)])
        .unwrap();
    let mut jumps = [-1.8, -7.4, -13.0].into_iter().peekable();
    let mut prior = (false, false, false, false);
    let context = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(430.0, 620.0));
    for _ in 0..600 {
        let [x, _, z] = game.app().object_translation("player").unwrap();
        let target_x = if z > -7.5 {
            0.
        } else if z > -12.7 {
            1.25
        } else {
            -0.55
        };
        let current = (
            x < target_x - 0.10,
            x > target_x + 0.10,
            jumps.next_if(|threshold| z <= *threshold).is_some(),
            z < -18.6,
        );
        for (key, next, prev) in [
            (InputKey::D, current.0, prior.0),
            (InputKey::A, current.1, prior.1),
            (InputKey::Space, current.2, prior.2),
            (InputKey::W, !current.3, !prior.3),
        ] {
            if next != prev {
                game.app_mut().action_input(true, &[(key, next)]).unwrap();
            }
        }
        prior = current;
        game.step().unwrap();
        if game
            .app()
            .content()
            .draw_frame()
            .ui()
            .is_some_and(|ui| ui.button("complete-continue").is_some())
        {
            assert!(jumps.peek().is_none());
            for _ in 0..90 {
                game.step().unwrap();
            }
            assert_eq!(game.app().scene_id(), "canopy-crossing");
            assert!(game.app().game_ui_session().unwrap().paused);
            let tick = game.app().runtime_tick();
            game.step().unwrap();
            assert_eq!(game.app().runtime_tick(), tick);
            let mut pad = GamepadFrame {
                connected: true,
                events: vec![GamepadEvent::Button(GamepadButton::South, true)],
                ..Default::default()
            };
            let mut frame = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    let input = game
                        .app_mut()
                        .viewport_game_ui(ui, screen, true, true, Some(&mut pad))
                        .unwrap();
                    assert_eq!(input.events, [UiInput::Click("complete-continue".into())]);
                },
            );
            frame.textures_delta.clear();
            assert!(pad.events.is_empty());
            game.step().unwrap();
            assert_eq!(game.app().scene_id(), "fern-ravine");
            assert_eq!(game.app().runtime_tick(), Some(0));
            let hud = game.app().content().draw_frame().ui().unwrap();
            assert_eq!(
                hud.overrides["hud-coins-ui_text"].text.as_deref(),
                Some("Coins: 10 / 30")
            );
            return;
        }
    }
    panic!(
        "Flag did not show the Level Complete menu, last position {:?}",
        game.app().object_translation("player")
    );
}

#[test]
fn packaged_save_survives_player_restart_using_project_identity() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let package = root.join("Package");
    let data = root.join("data");
    fs::create_dir(&package).unwrap();
    write_empty_package(&package, "save-level");
    let manifest_path = package.join("app.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["game_name"] = json!("My Trail 世界");
    fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let scene_path = package.join("scene.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&scene_path).unwrap()).unwrap();
    document["scene"]["script_files"] = json!({"entry": {
        "asset_id": "entry", "path": "Assets/entry.lua",
        "text": r#"return {
            on_start = function(_, _, h)
                local history = h.save.slot("Campaign")
                local visits = history.get("visits", 0)
                if visits == 0 then
                    assert(h.audio.bus_volume("Music") == 1)
                    h.audio.set_bus_volume("Music", .125)
                else
                    assert(h.audio.bus_volume("Music") == .125)
                    assert(h.save.get("closed") == true)
                end
                h.log("Visits " .. visits)
                history.set("visits", visits + 1)
            end,
            on_destroy = function(_, _, h) h.save.set("closed", true) end,
        }"#
    }});
    document["scene"]["objects"] = json!([{
        "id": "test-object", "name": "Test Object", "enabled": true, "transform": Transform::default(),
        "components": [{"id": "test-script", "enabled": true, "type": "script",
            "binding": {"object_id": "test-object", "source_id": "entry", "enabled": true, "properties": {}}}]
    }]);
    fs::write(&scene_path, serde_json::to_vec(&document).unwrap()).unwrap();

    for visit in [0, 1] {
        let run = Command::new(env!("CARGO_BIN_EXE_rot-player"))
            .arg("--creation")
            .arg(&manifest_path)
            .args(["--headless", "--ticks", "1"])
            .env("XDG_DATA_HOME", &data)
            .env("APPDATA", &data)
            .env("HOME", &root)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{stderr}");
        assert!(stderr.contains(&format!("Visits {visit}")), "{stderr}");
    }
    let data = if cfg!(target_os = "macos") {
        root.join("Library/Application Support")
    } else {
        data
    };
    let store = rot_support::save_data::SaveStore::for_game(&data, "My Trail 世界").unwrap();
    assert_eq!(store.load("campaign").unwrap().data["visits"], json!(2));
    assert_eq!(store.load("default").unwrap().data["closed"], json!(true));
    assert!(!data.join("save-level").exists());
}

/// Release 1 of a packaged game saves; release 2, with a higher Save
/// Version, upgrades that save once and notices one changed by hand.
#[test]
fn a_packaged_games_next_release_upgrades_the_save_once_and_notices_an_edit() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let data = root.join("data");
    let run = |release: u32, saves: Value, script: &str| {
        let package = root.join(format!("Release {release}"));
        if !package.exists() {
            fs::create_dir(&package).unwrap();
            write_empty_package(&package, "upgrade-level");
            let manifest_path = package.join("app.json");
            let mut manifest: Value =
                serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
            manifest["game_name"] = json!("Upgraded Game");
            manifest["player"] = json!({ "saves": saves });
            fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
            let scene_path = package.join("scene.json");
            let mut document: Value =
                serde_json::from_slice(&fs::read(&scene_path).unwrap()).unwrap();
            document["scene"]["script_files"] = json!({"entry": {
                "asset_id": "entry", "path": "Assets/entry.lua", "text": script}});
            document["scene"]["objects"] = json!([{
                "id": "test-object", "name": "Test Object", "enabled": true,
                "transform": Transform::default(),
                "components": [{"id": "test-script", "enabled": true, "type": "script",
                    "binding": {"object_id": "test-object", "source_id": "entry",
                        "enabled": true, "properties": {}}}]
            }]);
            fs::write(&scene_path, serde_json::to_vec(&document).unwrap()).unwrap();
        }
        let run = Command::new(env!("CARGO_BIN_EXE_rot-player"))
            .arg("--creation")
            .arg(package.join("app.json"))
            .args(["--headless", "--ticks", "2"])
            .env("XDG_DATA_HOME", &data)
            .env("APPDATA", &data)
            .env("HOME", &root)
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&run.stderr).into_owned();
        assert!(run.status.success(), "{output}");
        output
    };
    run(
        1,
        json!({}),
        r#"return { on_start = function(_, _, h) h.save.set("best_time", 61.5) end }"#,
    );
    let next = r#"return {
        on_start = function(_, _, h)
            h.save.on_upgrade(function(slot, from)
                h.log("Upgrade " .. slot .. " from " .. from)
                local save = h.save.slot(slot)
                save.set("best_ms", save.get("best_time") * 1000)
                save.delete("best_time")
            end)
            h.log("Best " .. h.save.get("best_ms") .. " at version " .. h.save.version())
        end,
        on_save_edited = function(slot, h) h.log("Edited " .. slot) end,
    }"#;
    let saves = json!({"version": 4, "notice_edits": true, "key": "blue door"});
    let first = run(2, saves.clone(), next);
    assert!(first.contains("Upgrade default from 1"), "{first}");
    assert!(first.contains("Best 61500.0 at version 4"), "{first}");
    assert!(!first.contains("Edited default"), "{first}");
    let second = run(2, saves.clone(), next);
    assert!(!second.contains("Upgrade default"), "{second}");
    assert!(!second.contains("Edited default"), "{second}");
    assert!(second.contains("Best 61500.0 at version 4"), "{second}");

    let data = if cfg!(target_os = "macos") {
        root.join("Library/Application Support")
    } else {
        data.clone()
    };
    let file = data.join("Upgraded Game/saves/default.json");
    let written = fs::read_to_string(&file).unwrap();
    fs::write(&file, written.replace("61500", "10")).unwrap();
    let third = run(2, saves, next);
    assert!(third.contains("Best 10.0 at version 4"), "{third}");
    assert!(third.contains("Edited default"), "{third}");
}

fn clip_json(end: f32) -> String {
    format!(
        r#"{{"format":"rot-clip","version":1,"duration":2.0,"tracks":[{{"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,2.0],"values":[[0.0,0.0,0.0],[{end},0.0,0.0]]}}]}}"#
    )
}

/// One animated scene package: "owner" plays `clip_id` on "arm". `script`
/// adds a controller object running that Lua source.
fn write_animated_package(root: &Path, id: &str, clip_id: &str, clip: &str, script: Option<&str>) {
    use rot_scene::{AnimationBinding, Group, Object};
    let mut scene = Scene::empty(id);
    scene.objects.push(Object::cube("arm", None));
    scene.hierarchy.groups.insert(
        "owner".into(),
        Group {
            name: None,
            transform: Transform::default(),
        },
    );
    scene.hierarchy.parents.insert("arm".into(), "owner".into());
    let mut session = Session::new(scene).unwrap();
    let binding = AnimationBinding {
        clip: clip_id.into(),
        looping: true,
        targets: [("Rig/Arm".to_owned(), "arm".to_owned())].into(),
    };
    session.set_animation(0, "owner", Some(binding)).unwrap();
    let scene = ComponentScene::from_legacy(&session).unwrap();
    scene.save_new(root.join("scene.json")).unwrap();
    if let Some(text) = script {
        let path = root.join("scene.json");
        let mut document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        document["scene"]["script_files"] = json!({"flow": {
            "asset_id": "flow", "path": "flow.lua", "text": text
        }});
        document["scene"]["objects"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id":"controller", "name":"Controller", "enabled":true,
                "transform": Transform::default(),
                "components":[{"id":"script","enabled":true,"type":"script","binding":{
                    "object_id":"controller","source_id":"flow","enabled":true,"properties":{}
                }}]
            }));
        fs::write(path, serde_json::to_vec(&document).unwrap()).unwrap();
    }
    fs::create_dir_all(root.join("animations")).unwrap();
    fs::write(root.join("animations/0000.json"), clip).unwrap();
    fs::write(
        root.join("app.json"),
        serde_json::to_vec(&json!({
            "format": rot_app::creation::FORMAT,
            "version": rot_app::creation::VERSION,
            "title": id,
            "scene": "scene.json",
            "tick_nanos": 16_666_667_u64,
            "meshes": {},
            "texture_roles": {},
            "animations": {clip_id: "animations/0000.json"}
        }))
        .unwrap(),
    )
    .unwrap();
}

/// Starts the package at `root`; with a catalog it is the source of a switch.
fn start_animated(
    root: &Path,
    catalog: Option<rot_app::creation::SceneCatalog>,
) -> rot_app::Runtime<rot_player::player::PlayerApp> {
    use rot_app::{creation::CreationManifest, ResourceRoot, Runtime};
    let resources = ResourceRoot::new(root).unwrap();
    let manifest = CreationManifest::load(&resources).unwrap();
    let dt = manifest.tick_duration();
    let scene = manifest
        .load_runtime_scene(&resources)
        .unwrap()
        .into_scene();
    let mut app = rot_player::player::PlayerApp::from_component_scene(
        manifest.title.clone(),
        scene,
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    app.set_clips(
        manifest
            .load_clips(&resources, &Default::default())
            .unwrap(),
    );
    if let Some(catalog) = catalog {
        app.set_catalog(resources, catalog);
    }
    let mut runtime = Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime.set_running(true);
    runtime
}

// Unique risk: a scene switch decodes clips the running scene already holds,
// keeps a stale clip whose bytes changed under the same ID, or a bad
// destination replaces the running scene's clips.
#[test]
fn scene_switch_decodes_only_new_or_changed_clips_and_keeps_poses() {
    use rot_app::creation::{BuildScene, SceneCatalog};
    use rot_scene::Clip;
    let catalog = SceneCatalog::new(vec![
        BuildScene {
            scene_id: "source".into(),
            file: "title.scene.json".into(),
            manifest: "app.json".into(),
        },
        BuildScene {
            scene_id: "destination".into(),
            file: "level-two.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        },
    ])
    .unwrap();
    let switch = r#"return {on_update=function(o,p,dt,h) h.load_scene("level-two") end}"#;
    const TICKS: usize = 30;
    // Destination clip ID and bytes, then the decodes and reuses the switch makes.
    let cases = [
        ("swing", clip_json(2.0), 0, 1),
        ("wave", clip_json(2.0), 1, 0),
        ("swing", clip_json(4.0), 1, 0),
    ];
    let mut poses = Vec::new();
    for (clip_id, bytes, decodes, reused) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("scenes/1");
        fs::create_dir_all(&target).unwrap();
        write_animated_package(tmp.path(), "source", "swing", &clip_json(2.0), Some(switch));
        write_animated_package(&target, "destination", clip_id, &bytes, None);

        // Reference: the destination started directly, decoded fresh.
        let mut direct = start_animated(&target, None);
        for _ in 0..TICKS {
            direct.step().unwrap();
        }
        let expected = direct.app().object_translation("arm").unwrap();

        let mut game = start_animated(tmp.path(), Some(catalog.clone()));
        let source_clip = game.app().loaded_clips().get("swing").unwrap().clone();
        let before = Clip::decodes_on_this_thread();
        game.step().unwrap();
        assert_eq!(game.app().scene_id(), "destination", "{clip_id}");
        assert_eq!(
            Clip::decodes_on_this_thread() - before,
            decodes,
            "{clip_id}"
        );
        let cost = game.app().loaded_clips().cost();
        assert_eq!((cost.decoded, cost.reused), (decodes as usize, reused));
        assert_eq!(cost.encoded_bytes, bytes.len() as u64);
        let shared = std::sync::Arc::ptr_eq(
            game.app().loaded_clips().get(clip_id).unwrap(),
            &source_clip,
        );
        assert_eq!(shared, reused == 1, "{clip_id}");
        for _ in 0..TICKS {
            game.step().unwrap();
        }
        let pose = game.app().object_translation("arm").unwrap();
        assert_eq!(pose, expected, "{clip_id}");
        poses.push(pose);
    }
    // The changed payload under the same ID moves the arm further.
    assert_eq!(poses[0], poses[1]);
    assert!(poses[2][0] > poses[0][0] + 0.1, "{poses:?}");

    // A bad destination clip fails the switch; the source keeps its clips.
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("scenes/1");
    fs::create_dir_all(&target).unwrap();
    write_animated_package(tmp.path(), "source", "swing", &clip_json(2.0), Some(switch));
    write_animated_package(&target, "destination", "wave", &clip_json(2.0), None);
    fs::write(
        target.join("animations/0000.json"),
        r#"{"format":"rot-clip","version":1,"duration":2.0,"tracks":[]}"#,
    )
    .unwrap();
    let mut game = start_animated(tmp.path(), Some(catalog));
    let source_clip = game.app().loaded_clips().get("swing").unwrap().clone();
    let source_cost = game.app().loaded_clips().cost();
    let result = game.step();
    assert_eq!(game.app().scene_id(), "source", "{:?}", result.err());
    assert_eq!(game.app().loaded_clips().cost(), source_cost);
    assert!(std::sync::Arc::ptr_eq(
        game.app().loaded_clips().get("swing").unwrap(),
        &source_clip
    ));
    assert!(game.app().loaded_clips().get("wave").is_none());
}

// P5B-242: only --play-player/--play-players make a headless run network,
// tick in real time and report net_owners. An ordinary --headless run stays
// unpaced and its report has no net_owners; the play run is the control.
#[test]
fn only_a_play_player_paces_a_headless_run_and_reports_net_owners() {
    let directory = tempfile::tempdir().unwrap();
    write_empty_package(directory.path(), "pace-check");
    let run = |extra: &[&str]| {
        let started = std::time::Instant::now();
        let output = Command::new(env!("CARGO_BIN_EXE_rot-player"))
            .arg("--creation")
            .arg(directory.path().join("app.json"))
            .args(["--headless", "--ticks", "300"])
            .args(extra)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        (started.elapsed(), report)
    };
    // 300 ticks of 1/60 s: five seconds when paced. The plain run is judged
    // against the paced one, not a fixed limit, so a loaded machine that
    // starts both slowly does not fail it.
    let (plain, report) = run(&[]);
    assert!(report.get("net_owners").is_none(), "{report}");
    let (paced, report) = run(&["--play-player", "2", "--play-players", "2", "--mute"]);
    assert!(paced >= std::time::Duration::from_millis(4900), "{paced:?}");
    assert!(
        paced > plain + std::time::Duration::from_secs(2),
        "plain {plain:?}, paced {paced:?}"
    );
    assert!(report.get("net_owners").is_some(), "{report}");
}
