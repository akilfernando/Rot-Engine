use super::*;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ScriptSourceKind};
use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session};
use std::process::Command;

#[test]
#[ignore = "set ROT_SCRIPT_REPLAY_PLAYER to the native rot-player executable"]
fn relocated_build_preserves_seeded_script_replay() {
    let player = PathBuf::from(std::env::var_os("ROT_SCRIPT_REPLAY_PLAYER").unwrap())
        .canonicalize()
        .unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let project = scratch.path().join("Authoring Project");
    let assets_dir = project.join("Assets");
    fs::create_dir_all(&assets_dir).unwrap();
    fs::write(
        assets_dir.join("controller.lua"),
        "return require('motion')",
    )
    .unwrap();
    fs::write(
        assets_dir.join("motion.lua"),
        r#"
local global = { seed = 123 }
return {
    on_start = function(t)
        math.randomseed(global.seed, 456)
        t.translation[1] = 0
    end,
    on_update = function(t)
        t.translation[1] = t.translation[1] * 10 + math.random(1, 9)
    end,
}
"#,
    )
    .unwrap();
    let mut assets = AssetStore::open(&project).unwrap();
    assets
        .import("controller", "Assets/controller.lua")
        .unwrap();
    assets.import("motion", "Assets/motion.lua").unwrap();

    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let object = &mut scene.objects[0];
    let object_id = object.id.clone();
    for (source_id, enabled) in [("controller", true), ("motion", false)] {
        object.components.push(ComponentInstance {
            id: format!("{source_id}-script"),
            enabled,
            kind: Component::Script {
                source_kind: Some(ScriptSourceKind::Asset),
                binding: BehaviorBinding {
                    target: BindingTarget::Object(object_id.clone()),
                    source_id: source_id.into(),
                    enabled,
                    properties: Default::default(),
                    state_defaults: Default::default(),
                    commands: Default::default(),
                },
                movement: Default::default(),
            },
        });
    }
    let authored = project.join("sandbox.scene.json");
    scene.save_new(&authored).unwrap();
    let session = ComponentSession::open(&authored).unwrap();
    let output = scratch.path().join("Original Build");
    let artifact = BuildRequest::capture(&session, Some(&assets))
        .unwrap()
        .publish_output(
            &output,
            &player,
            &AtomicBool::new(false),
            OutputFormat::Folder,
            |_| {},
        )
        .unwrap();
    drop(artifact);
    drop(assets);
    drop(session);

    fs::rename(project, scratch.path().join("Unavailable Source")).unwrap();
    let moved = scratch.path().join("Relocated Build");
    fs::rename(output, &moved).unwrap();
    let cwd = scratch.path().join("Other Working Directory");
    fs::create_dir(&cwd).unwrap();
    let play = || {
        let report = Command::new(moved.join(APPLICATION))
            .current_dir(&cwd)
            .env("XDG_DATA_HOME", &cwd)
            .env("APPDATA", &cwd)
            .args(["--headless", "--ticks", "4"])
            .output()
            .unwrap();
        assert!(
            report.status.success(),
            "{}",
            String::from_utf8_lossy(&report.stderr)
        );
        let result: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
        assert_eq!(result["tick"], "4");
        let scene = &result["runtime_scene"];
        let object = scene["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|object| object["id"] == object_id)
            .unwrap();
        // Golden from the prior bundled Lua 5.4.9 with the same seeds and range.
        assert_eq!(
            object["transform"]["translation"][0].as_f64(),
            Some(3_846.0)
        );
        scene.clone()
    };
    assert_eq!(play(), play());
}
