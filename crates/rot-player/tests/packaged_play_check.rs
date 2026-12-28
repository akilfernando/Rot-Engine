#![cfg(any(target_os = "linux", windows))]

use rot_app::creation::{
    component_play_check::{encode_stamp, STAMP_PATH},
    CreationManifest, DESCRIPTOR_NAME,
};
use rot_app::ResourceRoot;
use rot_behavior::play_check::{
    self, CheckIdentity, Comparison, Expectation, PlayCheck, Selection, PACKAGED_PATH,
};
use rot_scene::{component_scene::ComponentScene, cooked_scene, Scene, Session, Transform};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command, sync::atomic::AtomicBool};

#[test]
fn cooked_play_check_replays_and_keeps_lua_saves_isolated() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(tmp).unwrap();
    let directory = tempfile::tempdir_in(tmp).unwrap();
    let workspace = directory.path().canonicalize().unwrap();
    let package = workspace.join("application");
    fs::create_dir_all(package.join("resources")).unwrap();
    let data = workspace.join("data");
    let slot = data.join("Cooked Check/saves/default.json");
    let seed = br#"{"format":"rot-save","version":1,"data":{"counter":99}}"#;
    fs::create_dir_all(slot.parent().unwrap()).unwrap();
    fs::write(&slot, seed).unwrap();

    let scene = ComponentScene::from_legacy(&Session::new(Scene::empty("check")).unwrap()).unwrap();
    let mut scene = serde_json::to_value(scene).unwrap();
    scene["script_files"] = json!({"entry": {
        "asset_id": "entry", "path": "Assets/entry.lua",
        "text": r#"return {
            on_start = function(_, _, h)
                assert(h.save.get("counter") == nil)
                h.save.set("counter", 0)
            end,
            on_update = function(t, _, _, h)
                local next = h.save.get("counter") + 1
                h.save.set("counter", next)
                t.translation[1] = next
            end
        }"#
    }});
    scene["objects"] = json!([{
        "id": "actor", "name": "Actor", "enabled": true, "transform": Transform::default(),
        "components": [
            {"id": "actor-script", "enabled": true, "type": "script", "binding": {
                "object_id": "actor", "source_id": "entry", "enabled": true, "properties": {}
            }},
            {"id": "latch-source", "enabled": false, "type": "audio_source", "clip": "latch"}
        ]
    }]);
    let scene: ComponentScene = serde_json::from_value(scene).unwrap();
    let cooked = cooked_scene::encode(
        &scene,
        cooked_scene::Identity {
            source: [0; 32],
            settings: [1; 32],
            dependencies: [2; 32],
        },
    )
    .unwrap();
    let scene_file = package.join("scene.rotscene");
    fs::write(&scene_file, &cooked).unwrap();
    let sound = include_bytes!("../../../examples/rot-yard/Assets/Gate Latch.wav");
    let sound_file = package.join("resources/latch.wav");
    fs::write(&sound_file, sound).unwrap();
    let manifest_json = json!({
        "format": "rot-application", "version": 6, "title": "check",
        "game_name": "Cooked Check", "scene": "scene.rotscene", "development": true,
        "tick_nanos": 16_666_667, "meshes": {}, "texture_roles": {},
        "sounds": {"latch":"resources/latch.wav"}
    });
    let manifest_file = package.join(DESCRIPTOR_NAME);
    fs::write(&manifest_file, manifest_json.to_string()).unwrap();
    let root = ResourceRoot::new(&package).unwrap();
    let manifest = CreationManifest::load(&root).unwrap();
    let identity = CheckIdentity::for_saved_scene(
        "00".repeat(32),
        &scene.actions,
        "22".repeat(32),
        16_666_667,
    )
    .unwrap();
    let mut case = PlayCheck {
        format: play_check::FORMAT.into(),
        version: play_check::VERSION,
        name: "Isolated save".into(),
        identity,
        frames: vec![Default::default(); 2],
        expectations: vec![Expectation {
            select: Selection::Translation {
                object_id: "actor".into(),
            },
            comparison: Comparison::Equals {
                expected: rot_scene::StateValue::Vec3([2., 0., 0.]),
                tolerance: None,
            },
        }],
        scene_load: None,
    };
    let stage_case = |case: &PlayCheck| {
        let bytes = case.encode().unwrap();
        let stamp = encode_stamp(&root, &manifest, &bytes, &AtomicBool::new(false)).unwrap();
        fs::write(package.join(PACKAGED_PATH), bytes).unwrap();
        fs::write(package.join(STAMP_PATH), stamp).unwrap();
    };
    let run = |expected_code| {
        let run = Command::new(env!("CARGO_BIN_EXE_rot-player"))
            .args(["--play-check", "--creation"])
            .arg(package.join(DESCRIPTOR_NAME))
            .current_dir(&workspace)
            .env("XDG_DATA_HOME", &data)
            .env("APPDATA", &data)
            .output()
            .unwrap();
        assert_eq!(
            run.status.code(),
            Some(expected_code),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        let report: Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(fs::read(&slot).unwrap(), seed);
        report
    };

    let missing = run(2);
    assert_eq!(missing["status"], "invalid_case");
    assert!(missing["diagnostic"]
        .as_str()
        .unwrap()
        .contains(PACKAGED_PATH));

    stage_case(&case);
    // The descriptor's parsed meaning is bound independently of its whitespace.
    fs::write(
        &manifest_file,
        serde_json::to_vec_pretty(&manifest_json).unwrap(),
    )
    .unwrap();
    let passed = run(0);
    assert_eq!(passed["status"], "passed");
    assert_eq!(passed["completed_tick"], 2);
    assert_eq!(
        passed["results"][0]["actual"],
        json!({"type":"vec3","value":[2.,0.,0.]})
    );
    assert_eq!(passed["results"][0]["passed"], true);

    // A same-size sample change still decodes and would not affect this assertion.
    let original = manifest.load_sounds(&root).unwrap();
    let mut altered = sound.to_vec();
    *altered.last_mut().unwrap() ^= 1;
    fs::write(&sound_file, &altered).unwrap();
    let altered_metadata = manifest.load_sounds(&root).unwrap();
    assert_eq!(
        original["latch"].metadata(),
        altered_metadata["latch"].metadata()
    );
    let stale_resource = run(2);
    assert_eq!(stale_resource["status"], "stale");
    assert_eq!(stale_resource["completed_tick"], 0);
    assert_eq!(stale_resource["results"], json!([]));
    fs::write(&sound_file, sound).unwrap();

    case.expectations[0].comparison = Comparison::Equals {
        expected: rot_scene::StateValue::Vec3([3., 0., 0.]),
        tolerance: None,
    };
    stage_case(&case);
    let failed = run(2);
    assert_eq!(failed["status"], "assertion_failed");
    assert_eq!(failed["completed_tick"], 2);
    assert_eq!(
        failed["results"][0]["actual"],
        passed["results"][0]["actual"]
    );
    assert_eq!(failed["results"][0]["tick"], 2);
    assert_eq!(failed["results"][0]["passed"], false);

    let mut changed = cooked;
    *changed.last_mut().unwrap() ^= 1;
    fs::write(&scene_file, changed).unwrap();
    let stale = run(2);
    assert_eq!(stale["status"], "stale");
    assert_eq!(stale["name"], failed["name"]);
    assert_eq!(stale["identity"], failed["identity"]);
    assert_eq!(stale["case_sha256"], failed["case_sha256"]);
    assert_eq!(stale["completed_tick"], 0);
    assert_eq!(stale["results"], json!([]));
    assert!(stale["diagnostic"]
        .as_str()
        .unwrap()
        .contains("startup scene"));
}

/// A packaged check whose recording types a command: a Development Build
/// replays it, a normal build refuses the check with one message and runs
/// no handler, and a recording without commands runs the same in both.
#[test]
fn a_packaged_check_with_typed_commands_runs_only_in_a_development_build() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(tmp).unwrap();
    let directory = tempfile::tempdir_in(tmp).unwrap();
    let workspace = directory.path().canonicalize().unwrap();
    let package = workspace.join("application");
    fs::create_dir_all(package.join("resources")).unwrap();
    let data = workspace.join("data");

    let scene = ComponentScene::from_legacy(&Session::new(Scene::empty("check")).unwrap()).unwrap();
    let mut scene = serde_json::to_value(scene).unwrap();
    scene["script_files"] = json!({"entry": {
        "asset_id": "entry", "path": "Assets/entry.lua",
        "text": r#"local x = 0
        return {
            on_start = function(_, _, h)
                h.commands.add("move", "Move the actor", function(words)
                    x = tonumber(words[1]) or 0
                end)
            end,
            on_update = function(t) t.translation[1] = x end
        }"#
    }});
    scene["objects"] = json!([{
        "id": "actor", "name": "Actor", "enabled": true, "transform": Transform::default(),
        "components": [
            {"id": "actor-script", "enabled": true, "type": "script", "binding": {
                "object_id": "actor", "source_id": "entry", "enabled": true, "properties": {}
            }},
            {"id": "latch-source", "enabled": false, "type": "audio_source", "clip": "latch"}
        ]
    }]);
    let scene: ComponentScene = serde_json::from_value(scene).unwrap();
    let cooked = cooked_scene::encode(
        &scene,
        cooked_scene::Identity {
            source: [0; 32],
            settings: [1; 32],
            dependencies: [2; 32],
        },
    )
    .unwrap();
    fs::write(package.join("scene.rotscene"), &cooked).unwrap();
    // Packages carry the sounds their scene names, as the other check does.
    fs::write(
        package.join("resources/latch.wav"),
        include_bytes!("../../../examples/rot-yard/Assets/Gate Latch.wav"),
    )
    .unwrap();
    let identity = CheckIdentity::for_saved_scene(
        "00".repeat(32),
        &scene.actions,
        "22".repeat(32),
        16_666_667,
    )
    .unwrap();
    let case = |typed: bool, x: f64| {
        let mut frames: Vec<rot_scene::input::ActionFrame> = vec![Default::default(); 3];
        if typed {
            frames[1].0.insert(
                rot_scene::input::COMMANDS_ID.into(),
                rot_scene::input::ActionValue::Commands {
                    lines: vec!["move 5".into()],
                },
            );
        }
        PlayCheck {
            format: play_check::FORMAT.into(),
            version: play_check::VERSION,
            name: "Typed move".into(),
            identity: identity.clone(),
            frames,
            expectations: vec![Expectation {
                select: Selection::Translation {
                    object_id: "actor".into(),
                },
                comparison: Comparison::Equals {
                    expected: rot_scene::StateValue::Vec3([x, 0., 0.]),
                    tolerance: None,
                },
            }],
            scene_load: None,
        }
    };
    // Stamp the case as a Development Build does, then write the descriptor
    // as the build under test has it: a normal build is the same package
    // without the development flag.
    let stage = |development: bool, case: &PlayCheck| {
        let descriptor = |development: bool| {
            json!({
                "format": "rot-application", "version": 6, "title": "check",
                "game_name": "Typed Check", "scene": "scene.rotscene", "development": development,
                "tick_nanos": 16_666_667, "meshes": {}, "texture_roles": {},
                "sounds": {"latch": "resources/latch.wav"}
            })
        };
        fs::write(package.join(DESCRIPTOR_NAME), descriptor(true).to_string()).unwrap();
        let root = ResourceRoot::new(&package).unwrap();
        let manifest = CreationManifest::load(&root).unwrap();
        let bytes = case.encode().unwrap();
        let stamp = encode_stamp(&root, &manifest, &bytes, &AtomicBool::new(false)).unwrap();
        fs::write(package.join(PACKAGED_PATH), bytes).unwrap();
        fs::write(package.join(STAMP_PATH), stamp).unwrap();
        fs::write(
            package.join(DESCRIPTOR_NAME),
            descriptor(development).to_string(),
        )
        .unwrap();
    };
    let run = |expected_code| {
        let run = Command::new(env!("CARGO_BIN_EXE_rot-player"))
            .args(["--play-check", "--creation"])
            .arg(package.join(DESCRIPTOR_NAME))
            .current_dir(&workspace)
            .env("XDG_DATA_HOME", &data)
            .env("APPDATA", &data)
            .output()
            .unwrap();
        assert_eq!(
            run.status.code(),
            Some(expected_code),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        serde_json::from_slice::<Value>(&run.stdout).unwrap()
    };

    // A Development Build replays the typed line at its tick.
    stage(true, &case(true, 5.0));
    let replayed = run(0);
    assert_eq!(replayed["status"], "passed", "{replayed}");
    assert_eq!(
        replayed["results"][0]["actual"],
        json!({"type":"vec3","value":[5.,0.,0.]})
    );

    // A normal build refuses the whole check with one message: nothing runs.
    stage(false, &case(true, 5.0));
    let refused = run(2);
    assert_eq!(refused["status"], "invalid_case", "{refused}");
    assert_eq!(
        refused["diagnostic"],
        "The packaged Play Check's recording has typed commands; they run only in a Development Build. Rebuild as a Development Build or record the check without commands."
    );
    assert!(refused.get("results").is_none(), "{refused}");

    // A recording without commands is untouched: it passes in a
    // Development Build, and a normal build refuses it as it always has,
    // for not being a Development Build, not for commands.
    stage(true, &case(false, 0.0));
    let plain = run(0);
    assert_eq!(plain["status"], "passed", "{plain}");
    assert_eq!(plain["completed_tick"], 3);
    stage(false, &case(false, 0.0));
    let normal = run(2);
    let diagnostic = normal["diagnostic"].as_str().unwrap_or_default();
    assert!(diagnostic.contains("Development Build"), "{normal}");
    assert!(!diagnostic.contains("typed commands"), "{normal}");
}
