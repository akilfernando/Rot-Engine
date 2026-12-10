//! 2D actions and control sets defined through MCP alone, on the editor's
//! shared history, saved to the project and reopened.
use super::super::ComponentWorkspace;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::input::ActionKind;
use rot_scene::{Scene, Session};
use serde_json::json;

fn open(directory: &tempfile::TempDir) -> (std::path::PathBuf, ComponentWorkspace) {
    let path = directory.path().join("input.scene");
    if !path.exists() {
        ComponentScene::from_legacy(&Session::new(Scene::empty("input")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
    }
    let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    (path, editor)
}

/// Input Actions are saved in the project's settings file (P5B-194).
fn project_file(scene: &std::path::Path) -> std::path::PathBuf {
    scene.with_file_name(rot_scene::input::PROJECT_SETTINGS_FILE)
}

#[test]
fn mcp_alone_defines_a_2d_action_that_saves_and_reopens() {
    let directory = tempfile::tempdir().unwrap();
    let (path, mut editor) = open(&directory);
    let definition = json!({"label":"Move","kind":{"type":"axis2d","up":["w","arrow_up"],
        "down":["s"],"left":["a"],"right":["d"],"stick":"left","mouse":true,"sensitivity":0.25}});
    let set = editor.ai_command(
        "session",
        "behavior_action_set",
        &json!({"expected_session_token":"session","expected_revision":"0",
            "action_id":"move","definition":definition}),
    );
    assert_eq!(set["result"]["revision"], "1", "{set}");
    let read = editor.ai_command(
        "session",
        "behavior_action",
        &json!({"expected_session_token":"session","expected_revision":"1","action_id":"move"}),
    );
    assert_eq!(read["result"]["definition"], definition);
    let overlap = editor.ai_command(
        "session",
        "behavior_action_set",
        &json!({"expected_session_token":"session","expected_revision":"1","action_id":"move",
            "definition":{"kind":{"type":"axis2d","up":["w"],"down":["w"],"left":[],"right":[]}}}),
    );
    assert_eq!(overlap["error"]["code"], "invalid_arguments", "{overlap}");
    assert!(editor.save());
    let (_, reopened) = open(&directory);
    assert!(matches!(
        reopened.input_action_map["move"].kind,
        ActionKind::Axis2d {
            mouse: true,
            stick: Some(rot_scene::input::GamepadStick::Left),
            ..
        }
    ));
    assert!(std::fs::read_to_string(project_file(&path))
        .unwrap()
        .contains("\"axis2d\""));
}

#[test]
fn mcp_alone_puts_actions_in_a_control_set_that_saves_and_reopens() {
    let directory = tempfile::tempdir().unwrap();
    let (path, mut editor) = open(&directory);
    let walk = json!({"set":"walk","kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"]}});
    let menu = json!({"set":"menu","kind":{"type":"button","keys":["enter"]}});
    for (revision, id, definition) in [("0", "move", &walk), ("1", "confirm", &menu)] {
        let set = editor.ai_command(
            "session",
            "behavior_action_set",
            &json!({"expected_session_token":"session","expected_revision":revision,
                "action_id":id,"definition":definition}),
        );
        assert!(set["result"]["revision"].is_string(), "{set}");
    }
    let read = editor.ai_command(
        "session",
        "behavior_action",
        &json!({"expected_session_token":"session","expected_revision":"2","action_id":"move"}),
    );
    assert_eq!(read["result"]["definition"], walk);
    let bad = editor.ai_command(
        "session",
        "behavior_action_set",
        &json!({"expected_session_token":"session","expected_revision":"2","action_id":"move",
            "definition":{"set":"two words","kind":walk["kind"]}}),
    );
    assert_eq!(bad["error"]["code"], "invalid_arguments", "{bad}");
    assert!(editor.save());
    let (_, reopened) = open(&directory);
    let actions = &reopened.input_action_map;
    assert_eq!(actions["move"].set.as_deref(), Some("walk"));
    assert_eq!(actions["confirm"].set.as_deref(), Some("menu"));
    assert!(std::fs::read_to_string(project_file(&path))
        .unwrap()
        .contains("\"set\""));
}

#[test]
fn mcp_alone_sets_a_hold_and_processors_that_save_reopen_and_undo() {
    let directory = tempfile::tempdir().unwrap();
    let (path, mut editor) = open(&directory);
    let charge = json!({"kind":{"type":"button","keys":["space"]},
        "interaction":{"type":"hold","seconds":0.5}});
    let look = json!({"kind":{"type":"axis2d","up":[],"down":[],"left":[],"right":[],"stick":"right"},
        "processors":{"invert_y":true,"scale":2.0,"dead_zone":0.25}});
    for (revision, id, definition) in [("0", "charge", &charge), ("1", "look", &look)] {
        let set = editor.ai_command(
            "session",
            "behavior_action_set",
            &json!({"expected_session_token":"session","expected_revision":revision,
                "action_id":id,"definition":definition}),
        );
        assert!(set["result"]["revision"].is_string(), "{set}");
    }
    for (id, definition) in [("charge", &charge), ("look", &look)] {
        let read = editor.ai_command(
            "session",
            "behavior_action",
            &json!({"expected_session_token":"session","expected_revision":"2","action_id":id}),
        );
        assert_eq!(&read["result"]["definition"], definition, "{read}");
    }
    // A wrong-kind combination is refused with its name.
    let bad = editor.ai_command(
        "session",
        "behavior_action_set",
        &json!({"expected_session_token":"session","expected_revision":"2","action_id":"look",
            "definition":{"kind":look["kind"],"interaction":{"type":"tap"}}}),
    );
    assert_eq!(bad["error"]["code"], "invalid_arguments", "{bad}");
    assert!(
        bad["error"]["message"]
            .as_str()
            .unwrap()
            .contains("interaction needs a button action"),
        "{bad}"
    );
    assert!(editor.save());
    let text = std::fs::read_to_string(project_file(&path)).unwrap();
    assert!(text.contains("\"interaction\"") && text.contains("\"processors\""));
    let (_, mut reopened) = open(&directory);
    let actions = &reopened.input_action_map;
    assert_eq!(
        actions["charge"].interaction.map(|value| value.seconds),
        Some(0.5)
    );
    assert!(actions["look"].processors.invert_y);
    // Undo removes the last action as one step.
    let undo = editor.ai_command(
        "session",
        "scene_undo",
        &json!({"expected_session_token":"session","expected_revision":"2"}),
    );
    assert_eq!(undo["ok"], true, "{undo}");
    assert!(!editor.input_action_map.contains_key("look"));
    assert!(editor.input_action_map["charge"].interaction.is_some());
    let _ = &mut reopened;
}
