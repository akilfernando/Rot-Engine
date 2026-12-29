//! P5B-266: save data in editor Play. A Play at Save Version 1 saves; with
//! the version raised, the next Play upgrades that save once and says so,
//! and a save changed by hand between two Plays is noticed.
use super::loading_screen_play_tests::{completed, runtime, shown, Rig};
use super::*;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget};
use serde_json::json;

const SCRIPT: &str = r#"return {
  on_start = function(_, _, h)
    h.save.on_upgrade(function(slot, from)
      h.log("Upgraded " .. slot .. " from " .. from)
      h.save.set("coins", h.save.get("coins") * 100)
    end)
    h.save.set("coins", h.save.get("coins", 7))
    h.log("Coins " .. h.save.get("coins") .. " version " .. h.save.version())
  end,
  on_save_edited = function(slot, h) h.log("Edited " .. slot) end,
}"#;

fn scene() -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::demo()).unwrap())
            .unwrap();
    scene.script_files.insert(
        "save".into(),
        ScriptFile {
            asset_id: "save".into(),
            path: "Assets/Save.lua".into(),
            text: SCRIPT.into(),
        },
    );
    let owner = scene.objects[0].id.clone();
    scene.objects[0].components.push(ComponentInstance {
        id: "save-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(owner),
                source_id: "save".into(),
                enabled: true,
                properties: Default::default(),
                state_defaults: Default::default(),
                commands: Default::default(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene
}

fn console(editor: &ComponentWorkspace) -> Vec<String> {
    editor
        .console
        .entries()
        .map(|entry| entry.text.clone())
        .collect()
}

/// One Play of two ticks that logs `expected`; returns what it put in
/// the Console.
fn play(rig: &mut Rig, editor: &mut ComponentWorkspace, expected: &str) -> Vec<String> {
    editor.console.clear();
    let reset = runtime(editor, "behavior_runtime_reset", json!({}));
    rig.until(editor, |editor| {
        completed(editor, &reset) && shown(editor).is_some() && editor.runtime.in_play_mode()
    });
    for _ in 0..2 {
        let tick = shown(editor).unwrap().1;
        let step = runtime(editor, "behavior_runtime_step", json!({}));
        rig.until(editor, |editor| {
            completed(editor, &step) && shown(editor).is_some_and(|(_, at)| at == tick + 1)
        });
    }
    rig.until(editor, |editor| {
        console(editor).iter().any(|line| line.ends_with(expected))
    });
    let lines = console(editor);
    runtime(editor, "behavior_runtime_stop", json!({}));
    rig.until(editor, |editor| editor.runtime.play_save_data_idle());
    lines
}

/// A project with the scripted scene, open in an editor.
fn open() -> (tempfile::TempDir, Rig, ComponentWorkspace) {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let project = tempfile::Builder::new()
        .prefix("save-data-play-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let path = project.path().join("game.scene.json");
    scene().save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(crate::workspace::Workspace::at_for_test(
        project.path().join("editor.json"),
    ));
    let mut rig = Rig {
        ctx: egui::Context::default(),
        time: 0.0,
    };
    crate::editor_theme::configure(&rig.ctx);
    rig.until(&mut editor, |editor| !editor.assets_loading());
    (project, rig, editor)
}

/// Stop, and closing the editor in Play, end only when the queue is empty.
#[cfg(unix)]
#[test]
fn stopping_play_and_closing_the_editor_wait_for_the_last_write() {
    for close in [false, true] {
        let (project, mut rig, mut editor) = open();
        let folder = project.path().join(".rot-cache/play-saves");
        std::fs::create_dir_all(&folder).unwrap();
        // The lock every write takes, as a disk that does not answer.
        let held = std::fs::File::open(&folder).unwrap();
        held.lock().unwrap();
        let reset = runtime(&mut editor, "behavior_runtime_reset", json!({}));
        rig.until(&mut editor, |editor| {
            completed(editor, &reset) && shown(editor).is_some() && editor.runtime.in_play_mode()
        });
        let file = folder.join("default.json");
        assert!(!file.exists());
        if close {
            std::thread::scope(|scope| {
                scope.spawn(move || drop(held));
                drop(editor);
            });
        } else {
            runtime(&mut editor, "behavior_runtime_stop", json!({}));
            for _ in 0..20 {
                rig.frame(&mut editor);
            }
            assert!(!editor.runtime.play_save_data_idle());
            drop(held);
            rig.until(&mut editor, |editor| editor.runtime.play_save_data_idle());
        }
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            r#"{"format":"rot-save","version":1,"data":{"coins":7}}"#
        );
    }
}

#[test]
fn editor_play_upgrades_a_save_and_notices_one_changed_by_hand() {
    let (project, mut rig, mut editor) = open();
    let file = project.path().join(".rot-cache/play-saves/default.json");
    let has = |lines: &[String], text: &str| lines.iter().any(|line| line.ends_with(text));

    play(&mut rig, &mut editor, "Coins 7 version 1");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        r#"{"format":"rot-save","version":1,"data":{"coins":7}}"#
    );

    let settings = editor.startup_project.as_ref().unwrap().observe().unwrap();
    let mut player = settings.player_window().unwrap().clone();
    player.saves.version = 2;
    player.saves.notice_edits = true;
    settings.set_player_window(player).unwrap();
    editor.player_settings_changed();
    let second = play(&mut rig, &mut editor, "Coins 700 version 2");
    assert!(has(&second, "Upgraded default from 1"), "{second:?}");
    assert!(!has(&second, "Edited default"), "{second:?}");
    // Assigning or forking a Game ID does not change Play's local save check.
    editor
        .startup_project
        .as_ref()
        .unwrap()
        .observe()
        .unwrap()
        .set_game_identity(crate::scene_editor::project_startup::GameIdentity::fresh().unwrap())
        .unwrap();
    editor.player_settings_changed();
    let third = play(&mut rig, &mut editor, "Coins 700 version 2");
    assert!(!has(&third, "Edited default"), "{third:?}");
    assert!(!has(&third, "Upgraded default from 1"), "{third:?}");

    let written = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, written.replace("700", "999")).unwrap();
    let fourth = play(&mut rig, &mut editor, "Edited default");
    assert!(has(&fourth, "Coins 999 version 2"), "{fourth:?}");
    assert_eq!(
        fourth
            .iter()
            .filter(|line| line.ends_with("Edited default"))
            .count(),
        1,
        "{fourth:?}"
    );
}
