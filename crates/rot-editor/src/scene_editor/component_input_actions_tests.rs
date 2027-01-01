use super::*;
use crate::workspace::Action;
use eframe::egui;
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

#[test]
fn capture_in_project_settings_waits_for_a_key_when_its_prompt_is_out_of_view() {
    fn find(shape: &egui::Shape, clip: egui::Rect, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                clip.contains_rect(rect).then_some(rect.center())
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, clip, label)),
            _ => None,
        }
    }
    struct Window {
        editor: ComponentWorkspace,
        ctx: egui::Context,
        time: f64,
    }
    impl Window {
        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<egui::epaint::ClippedShape> {
            self.time += 0.02;
            let mut output = self.ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1600.0, 1000.0),
                    )),
                    time: Some(self.time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    self.editor.show_workspace(ui, false);
                },
            );
            output.textures_delta.clear();
            output.shapes
        }

        fn click(&mut self, label: &str) {
            let mut shapes = Vec::new();
            for _ in 0..30 {
                shapes = self.frame(vec![]);
            }
            let pos = shapes
                .iter()
                .find_map(|shape| find(&shape.shape, shape.clip_rect, label))
                .unwrap_or_else(|| panic!("{label} is not in view"));
            for pressed in [true, false] {
                self.frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
        }
    }

    let project = Project::new(None);
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut window = Window {
        editor: open(&project.level_1),
        ctx,
        time: 0.0,
    };
    window.editor.project_settings =
        Some(crate::scene_editor::project_settings::ProjectPage::InputActions);
    window.click("Add Button");
    window.click("Add Key");
    window.click("Capture");
    for _ in 0..30 {
        window.frame(vec![]);
    }
    assert!(
        window.editor.input_actions.capturing(),
        "Capture still waits for a key once the list has scrolled to its prompt"
    );
    window.frame(
        [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key: egui::Key::K,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect(),
    );
    assert!(!window.editor.input_actions.capturing());
    let draft = serde_json::to_value(window.editor.input_actions.drafts()).unwrap();
    assert!(
        draft.to_string().contains(r#""keys":["k"]"#),
        "the pressed key is the action's key: {draft}"
    );
}
