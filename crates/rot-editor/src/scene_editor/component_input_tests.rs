//! 2D actions and control sets defined through MCP alone, on the editor's
//! shared history, saved and reopened.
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
        reopened.session.scene().actions["move"].kind,
        ActionKind::Axis2d {
            mouse: true,
            stick: Some(rot_scene::input::GamepadStick::Left),
            ..
        }
    ));
    assert!(std::fs::read_to_string(path)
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
    let actions = &reopened.session.scene().actions;
    assert_eq!(actions["move"].set.as_deref(), Some("walk"));
    assert_eq!(actions["confirm"].set.as_deref(), Some("menu"));
    assert!(std::fs::read_to_string(path).unwrap().contains("\"set\""));
}
