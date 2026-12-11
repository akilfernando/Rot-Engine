use super::*;
use crate::workspace::Action;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use serde_json::json;
use std::path::{Path, PathBuf};

fn save_scene(dir: &Path, file: &str, id: &str) -> PathBuf {
    let path = dir.join(file);
    ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::empty(id)).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    path
}

fn open(path: &Path) -> ComponentWorkspace {
    ComponentWorkspace::new(path.to_owned(), ComponentSession::open(path).unwrap())
}

fn jump(key: &str) -> ActionDefinition {
    serde_json::from_value(json!({"label":"Jump","kind":{"type":"button","keys":[key]}})).unwrap()
}

/// Two levels in one project share one map (P5B-194).
struct Project {
    dir: tempfile::TempDir,
    level_1: PathBuf,
    level_2: PathBuf,
}

impl Project {
    fn new(settings: Option<&str>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let level_1 = save_scene(dir.path(), "level-1.scene.json", "level-1");
        let level_2 = save_scene(dir.path(), "level-2.scene.json", "level-2");
        if let Some(text) = settings {
            std::fs::write(dir.path().join(".rot-project.json"), text).unwrap();
        }
        Self {
            dir,
            level_1,
            level_2,
        }
    }

    fn file(&self) -> Option<Vec<u8>> {
        std::fs::read(self.dir.path().join(".rot-project.json")).ok()
    }

    fn actions(&self) -> ActionMap {
        rot_scene::input::read_project_actions(self.dir.path()).unwrap()
    }
}

#[test]
fn a_binding_edited_in_one_scene_holds_in_the_other_and_undo_restores_the_file() {
    let project = Project::new(Some(r#"{"player":{"title":"Two Levels"}}"#));
    let original = project.file().unwrap();
    let level_1_bytes = std::fs::read(&project.level_1).unwrap();
    let mut editor = open(&project.level_1);
    let start = editor.session.revision();

    editor
        .set_input_action(start, "jump", Some(jump("space")))
        .unwrap();
    assert_eq!(editor.session.revision(), start + 1);
    assert!(!editor.session.is_dirty(), "the scene is not changed");
    assert_eq!(project.actions()["jump"], jump("space"));
    // Rebinding is one more step; the scene file never changes.
    editor
        .set_input_action(start + 1, "jump", Some(jump("w")))
        .unwrap();
    assert!(editor.save());
    assert_eq!(std::fs::read(&project.level_1).unwrap(), level_1_bytes);

    // Reopening either scene shows the project's binding.
    assert_eq!(open(&project.level_2).input_action_map["jump"], jump("w"));
    assert_eq!(open(&project.level_1).input_action_map["jump"], jump("w"));

    editor.command(Action::Undo);
    assert_eq!(project.actions()["jump"], jump("space"));
    assert_eq!(editor.input_action_map["jump"], jump("space"));
    editor.command(Action::Undo);
    assert_eq!(project.file().unwrap(), original, "Undo restores the bytes");
    assert!(editor.input_action_map.is_empty());
    editor.command(Action::Redo);
    assert_eq!(project.actions()["jump"], jump("space"));
}

#[test]
fn a_project_with_only_actions_writes_its_file_and_undo_removes_it() {
    let project = Project::new(None);
    let mut editor = open(&project.level_1);
    editor
        .set_input_action(editor.session.revision(), "jump", Some(jump("space")))
        .unwrap();
    let saved = String::from_utf8(project.file().unwrap()).unwrap();
    assert!(saved.contains(r#""actions":{"jump""#), "{saved}");
    editor.command(Action::Undo);
    assert_eq!(project.file(), None);
}

#[test]
fn behavior_action_set_is_one_undo_step_and_leaves_the_scene_clean() {
    let project = Project::new(None);
    let mut editor = open(&project.level_1);
    let revision = |editor: &ComponentWorkspace| editor.session.revision().to_string();
    let reply = editor.ai_command(
        "session",
        "behavior_action_set",
        &json!({"expected_session_token":"session","expected_revision":revision(&editor),
            "action_id":"jump","definition":{"label":"Jump","kind":{"type":"button","keys":["space"]}}}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["result"]["changed"], true);
    assert_eq!(reply["result"]["dirty"], false);
    assert_eq!(editor.session.history_position(), (1, 1));
    assert!(!editor.session.is_dirty());
    assert_eq!(project.actions()["jump"], jump("space"));

    let inspected = editor.ai_command("session", "behavior_inspect", &json!({"kind":"actions"}));
    assert_eq!(
        inspected["result"]["page"]["items"][0]["id"], "jump",
        "{inspected}"
    );
    let read = editor.ai_command(
        "session",
        "behavior_action",
        &json!({"expected_session_token":"session","expected_revision":revision(&editor),
            "action_id":"jump"}),
    );
    assert_eq!(read["result"]["definition"]["label"], "Jump", "{read}");

    let removed = editor.ai_command(
        "session",
        "behavior_action_remove",
        &json!({"expected_session_token":"session","expected_revision":revision(&editor),
            "action_id":"jump"}),
    );
    assert_eq!(removed["ok"], true, "{removed}");
    assert!(project.actions().is_empty());
    assert_eq!(editor.session.history_position(), (2, 2));
    editor.command(Action::Undo);
    assert_eq!(project.actions()["jump"], jump("space"));
    assert!(!editor.session.is_dirty());

    let stale = editor.ai_command(
        "session",
        "behavior_action_set",
        &json!({"expected_session_token":"session","expected_revision":"99",
            "action_id":"run","definition":{"kind":{"type":"button","keys":["r"]}}}),
    );
    assert_eq!(stale["error"]["code"], "stale_revision", "{stale}");
}

#[test]
fn a_scene_that_was_never_saved_has_no_project_actions() {
    let dir = tempfile::tempdir().unwrap();
    let scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("draft")).unwrap(),
    )
    .unwrap();
    let mut editor = ComponentWorkspace::new(
        dir.path().join("draft.scene.json"),
        ComponentSession::new(scene).unwrap(),
    );
    assert!(!editor.input_actions_available());
    let refused = editor
        .set_input_action(editor.session.revision(), "jump", Some(jump("space")))
        .unwrap_err();
    assert!(refused
        .to_string()
        .ends_with(Text::InputActionsNeedProject.plain()));
    assert!(!dir.path().join(".rot-project.json").exists());
}

#[test]
fn a_scene_file_that_still_holds_actions_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.scene.json");
    let mut scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("old")).unwrap(),
    )
    .unwrap();
    scene.actions.insert("jump".into(), jump("space"));
    scene.save_new(&path).unwrap();
    let error = ComponentSession::open(&path).err().unwrap();
    assert!(error
        .to_string()
        .ends_with(&rot_scene::input::scene_actions_refusal("old.scene.json")));
    assert!(error.to_string().contains("belong to the project"));
}
