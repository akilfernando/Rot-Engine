//! 2D actions and control sets defined through MCP alone, on the editor's
//! shared history, saved to the project and reopened.
use super::super::component_inspector_commit_tests::Rig;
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

/// Where `text` is drawn, once it is; at most 60 frames.
fn drawn_at(rig: &mut Rig, text: &str) -> eframe::egui::Pos2 {
    for _ in 0..60 {
        for shape in rig.frame(vec![]) {
            if let eframe::egui::Shape::Text(drawn) = &shape.shape {
                if drawn.galley.job.text == text {
                    return drawn.visual_bounding_rect().center();
                }
            }
        }
    }
    panic!("{text} was never drawn");
}

#[test]
fn gamepad_labels_are_a_project_setting_with_undo_steps_of_their_own() {
    use crate::scene_editor::component_field;
    use crate::scene_editor::project_settings::ProjectPage;
    use crate::strings::Text;
    use crate::workspace::Action;
    use eframe::egui;
    use rot_scene::input::GamepadLabels;

    let mut rig = Rig::new(|_| {});
    rig.editor.project_settings = Some(ProjectPage::InputActions);
    rig.frame(vec![]);
    rig.frame(vec![]);
    let settings = |rig: &Rig| {
        let project = rig.editor.startup_project.as_ref().unwrap();
        let settings = project.observe().unwrap().input_settings().unwrap();
        // Play and the page read the same value.
        assert_eq!(rig.editor.runtime.input_settings(), settings);
        settings
    };
    assert_eq!(settings(&rig).gamepad_labels, GamepadLabels::Neutral);
    let id = component_field::test_field(&rig.ctx, Text::GamepadLabels).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Enter);
    let pos = drawn_at(&mut rig, "PlayStation");
    for pressed in [true, false] {
        rig.frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    rig.frame(vec![]);
    assert_eq!(settings(&rig).gamepad_labels, GamepadLabels::PlayStation);
    assert_eq!(settings(&rig).gamepad_dead_zone, 0.15);
    assert_eq!(rig.editor.session.revision(), 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some("Gamepad Labels")
    );
    let file = std::fs::read_to_string(project_file(&rig.editor.path)).unwrap();
    assert!(file.contains(r#""gamepad_labels":"playstation""#), "{file}");

    // The dead zone keeps the labels, and is the next step.
    rig.type_in(Text::GamepadDeadZone, "0.25");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let both = settings(&rig);
    assert_eq!(both.gamepad_dead_zone, 0.25);
    assert_eq!(both.gamepad_labels, GamepadLabels::PlayStation);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some("Gamepad Dead Zone")
    );
    rig.editor.command(Action::Undo);
    rig.editor.command(Action::Undo);
    assert_eq!(settings(&rig), Default::default());
    rig.editor.command(Action::Redo);
    assert_eq!(settings(&rig).gamepad_labels, GamepadLabels::PlayStation);

    // Touch as Mouse starts on and unwritten, and is a step of its own.
    assert!(settings(&rig).touch_as_mouse);
    let file = std::fs::read_to_string(project_file(&rig.editor.path)).unwrap();
    assert!(!file.contains("touch_as_mouse"), "{file}");
    let id = component_field::test_field(&rig.ctx, Text::TouchAsMouse).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Space);
    rig.frame(vec![]);
    assert!(!settings(&rig).touch_as_mouse);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some("Touch as Mouse")
    );
    let file = std::fs::read_to_string(project_file(&rig.editor.path)).unwrap();
    assert!(file.contains(r#""touch_as_mouse":false"#), "{file}");
    rig.editor.command(Action::Undo);
    assert!(settings(&rig).touch_as_mouse);
}
