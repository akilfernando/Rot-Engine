use super::*;
use crate::scene_editor::project_settings::ProjectPage;
use crate::workspace::Action;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use serde_json::json;

struct Rig {
    dir: tempfile::TempDir,
    editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
}

impl Rig {
    fn new(project_file: Option<&str>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let scene = ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::empty("level")).unwrap(),
        )
        .unwrap();
        scene.save_new(&path).unwrap();
        if let Some(text) = project_file {
            std::fs::write(dir.path().join(".rot-project.json"), text).unwrap();
        }
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
        let mut rig = Self {
            dir,
            editor,
            ctx,
            time: 0.0,
        };
        rig.editor.project_settings = Some(ProjectPage::GameVariables);
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    fn file(&self) -> Option<Vec<u8>> {
        std::fs::read(self.dir.path().join(".rot-project.json")).ok()
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.02;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1920.0, 1080.0),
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
    }

    fn key(&mut self, key: egui::Key) {
        self.frame(
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect(),
        );
    }

    fn activate(&mut self, label: Text) {
        let id = component_field::test_field(&self.ctx, label).unwrap();
        self.ctx.memory_mut(|memory| memory.request_focus(id));
        self.frame(vec![]);
        self.key(egui::Key::Enter);
        self.frame(vec![]);
    }

    fn type_in(&mut self, label: Text, value: &str) {
        let id = component_field::test_field(&self.ctx, label).unwrap();
        self.ctx.memory_mut(|memory| memory.request_focus(id));
        self.frame(vec![]);
        let modifiers = egui::Modifiers::COMMAND;
        self.frame(vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            egui::Event::Text(value.into()),
        ]);
        self.key(egui::Key::Enter);
        self.frame(vec![]);
    }

    fn list(&self) -> Vec<GameVariable> {
        self.editor
            .startup_project
            .as_ref()
            .unwrap()
            .observe()
            .unwrap()
            .game_variables()
            .unwrap()
    }
}

#[test]
fn page_changes_name_type_default_add_and_remove() {
    let number = |name: &str, value| GameVariable {
        name: name.into(),
        ty: GameVariableType::Number,
        default: GameValue::Number(value),
    };
    let added = changed(&[], Change::Add);
    assert_eq!(added, [number("variable1", 0.0)]);
    let two = changed(&added, Change::Add);
    assert_eq!(two[1].name, "variable2");
    let renamed = changed(&two, Change::Rename(0, " presses ".into()));
    assert_eq!(renamed[0].name, "presses");
    let typed = changed(&renamed, Change::Type(1, GameVariableType::Text));
    assert_eq!(typed[1].default, GameValue::Text(String::new()));
    let defaulted = changed(&typed, Change::Default(0, GameValue::Number(3.0)));
    assert_eq!(defaulted[0], number("presses", 3.0));
    assert_eq!(
        changed(&defaulted, Change::Remove(1)),
        [number("presses", 3.0)]
    );
    // A duplicate or a bad name is refused by the shared check.
    assert!(rot_scene::game_variables::validate(&changed(
        &defaulted,
        Change::Rename(1, "presses".into())
    ))
    .is_err());
    assert!(rot_scene::game_variables::validate(&changed(
        &defaulted,
        Change::Rename(1, "2nd".into())
    ))
    .is_err());
}

#[test]
fn page_edits_are_one_undo_step_each_and_undo_restores_the_file_bytes() {
    // A project file the editor wrote, without the key.
    let mut rig = Rig::new(None);
    rig.editor
        .startup_project
        .as_ref()
        .unwrap()
        .observe()
        .unwrap()
        .set_player_window(rot_app::creation::PlayerWindow {
            title: Some("Counter".into()),
            ..Default::default()
        })
        .unwrap();
    let original = rig.file().unwrap();
    assert!(!String::from_utf8_lossy(&original).contains("variables"));
    let start = rig.editor.session.revision();

    rig.activate(Text::GameVariablesAdd);
    assert_eq!(rig.list().len(), 1);
    assert_eq!(rig.editor.session.revision(), start + 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::GameVariablesPage.plain())
    );
    rig.type_in(Text::VisualScriptName, "presses");
    assert_eq!(rig.list()[0].name, "presses");
    assert_eq!(rig.editor.session.revision(), start + 2);
    // A bad name is refused on the page and leaves the file alone.
    let before_bad = rig.file();
    rig.type_in(Text::VisualScriptName, "2 presses");
    assert_eq!(rig.file(), before_bad);
    assert_eq!(rig.editor.session.revision(), start + 2);
    assert!(rig.editor.game_variables.error.is_some());

    rig.editor.command(Action::Undo);
    assert_eq!(rig.list()[0].name, "variable1");
    assert_eq!(rig.editor.game_variables.list, rig.list());
    rig.editor.command(Action::Undo);
    assert_eq!(rig.file().unwrap(), original);
    assert!(rig.editor.game_variables.list.is_empty());
    rig.editor.command(Action::Redo);
    assert_eq!(rig.list().len(), 1);
}

#[test]
fn no_project_file_stays_absent_after_add_and_undo() {
    let mut rig = Rig::new(None);
    assert_eq!(rig.file(), None);
    rig.activate(Text::GameVariablesAdd);
    let saved = String::from_utf8(rig.file().unwrap()).unwrap();
    assert!(
        saved.contains(r#""variables":[{"name":"variable1","type":"number","default":0}]"#),
        "{saved}"
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.file(), None);
}

#[test]
fn a_project_file_without_the_key_saves_unchanged() {
    let text = r#"{"player":{"title":"Kept"}}"#;
    let mut rig = Rig::new(Some(text));
    assert!(rig.list().is_empty());
    // Saving the scene and setting an equal (empty) list leave it alone.
    assert!(rig.editor.save());
    rig.editor.set_game_variables(Vec::new()).unwrap();
    assert_eq!(rig.file().unwrap(), text.as_bytes());
    rig.frame(vec![]);
    assert_eq!(rig.file().unwrap(), text.as_bytes());
}

#[test]
fn mcp_sets_the_list_reads_it_back_and_undoes() {
    let mut rig = Rig::new(None);
    let editor = &mut rig.editor;
    let inspected = editor.ai_command("session", "scene_inspect", &json!({}));
    assert_eq!(inspected["result"]["project_game_variables"], json!([]));
    let set = |editor: &mut ComponentWorkspace, variables| {
        editor.ai_command(
            "session",
            "project_game_variables_set",
            &json!({"expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "variables":variables}),
        )
    };
    let list = json!([{"name":"presses","type":"number","default":0},
        {"name":"door_open","type":"boolean","default":false},
        {"name":"greeting","type":"text","default":"Hello"}]);
    let reply = set(editor, list.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["result"]["game_variables"], list);
    let inspected = editor.ai_command("session", "scene_inspect", &json!({}));
    assert_eq!(inspected["result"]["project_game_variables"], list);
    assert_eq!(editor.game_variables.list.len(), 3);
    for bad in [
        json!([{"name":"a","type":"number","default":true}]),
        json!([{"name":"a","type":"number","default":0},{"name":"a","type":"text","default":""}]),
        json!([{"name":"1a","type":"number","default":0}]),
    ] {
        let refused = set(editor, bad);
        assert_eq!(
            refused["error"]["code"], "invalid_game_variables",
            "{refused}"
        );
    }
    let stale = editor.ai_command(
        "session",
        "project_game_variables_set",
        &json!({"expected_session_token":"session","expected_revision":"99","variables":[]}),
    );
    assert_eq!(stale["error"]["code"], "stale_revision", "{stale}");
    editor.command(Action::Undo);
    let inspected = editor.ai_command("session", "scene_inspect", &json!({}));
    assert_eq!(inspected["result"]["project_game_variables"], json!([]));
    assert_eq!(rig.file(), None);
}
