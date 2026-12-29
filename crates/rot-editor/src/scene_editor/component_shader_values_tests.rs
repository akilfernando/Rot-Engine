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
        rig.editor.project_settings = Some(ProjectPage::ShaderValues);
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

    fn list(&self) -> Vec<ShaderValue> {
        self.editor
            .startup_project
            .as_ref()
            .unwrap()
            .observe()
            .unwrap()
            .shader_values()
            .unwrap()
    }
}

#[test]
fn page_changes_name_type_default_add_and_remove() {
    let number = |name: &str, value| ShaderValue {
        name: name.into(),
        kind: ShaderValueKind::Number,
        default: [value, 0.0, 0.0, 0.0],
    };
    let added = changed(&[], Change::Add);
    assert_eq!(added, [number("value1", 0.0)]);
    let two = changed(&added, Change::Add);
    assert_eq!(two[1].name, "value2");
    let renamed = changed(&two, Change::Rename(0, " wetness ".into()));
    assert_eq!(renamed[0].name, "wetness");
    let wide = changed(&renamed, Change::Kind(0, ShaderValueKind::Vector3));
    let set = changed(&wide, Change::Default(0, [1.0, 2.0, 3.0, 0.0]));
    let narrow = changed(&set, Change::Kind(0, ShaderValueKind::Number));
    assert_eq!(narrow[0], number("wetness", 1.0), "the shared numbers stay");
    assert_eq!(
        changed(&narrow, Change::Remove(1)),
        [number("wetness", 1.0)]
    );
    for bad in ["wetness", "2nd", "var", "surface"] {
        let list = changed(&narrow, Change::Rename(1, bad.into()));
        assert!(shader_values::validate(&list).is_err(), "{bad}");
    }
}

#[test]
fn page_edits_are_one_undo_step_each_and_reach_the_edit_views() {
    let mut rig = Rig::new(None);
    assert_eq!(rig.file(), None);
    assert!(rig.editor.shader_values.shown().is_none());
    let start = rig.editor.session.revision();
    rig.activate(Text::ShaderValuesAdd);
    assert_eq!(rig.list().len(), 1);
    assert_eq!(rig.editor.session.revision(), start + 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::ShaderValuesPage.plain())
    );
    let saved = String::from_utf8(rig.file().unwrap()).unwrap();
    assert!(
        saved.contains(r#""shader_values":[{"name":"value1","type":"number","default":0.0}]"#),
        "{saved}"
    );
    rig.type_in(Text::VisualScriptName, "wetness");
    assert_eq!(rig.list()[0].name, "wetness");
    let shown = rig.editor.shader_values.shown().unwrap();
    assert_eq!(shown.declared()[0].name, "wetness");
    // A bad name is refused on the page and leaves the file alone.
    let before_bad = rig.file();
    rig.type_in(Text::VisualScriptName, "2 wet");
    assert_eq!(rig.file(), before_bad);
    assert!(rig.editor.shader_values.error.is_some());

    rig.editor.command(Action::Undo);
    assert_eq!(rig.list()[0].name, "value1");
    assert_eq!(rig.editor.shader_values.list, rig.list());
    rig.editor.command(Action::Undo);
    assert_eq!(rig.file(), None);
    assert!(rig.editor.shader_values.shown().is_none());
    rig.editor.command(Action::Redo);
    assert_eq!(rig.list().len(), 1);
    // Clearing the Startup Scene keeps the list.
    let project = rig.editor.startup_project.as_ref().unwrap();
    project.observe().unwrap().reset().unwrap();
    assert_eq!(rig.list().len(), 1);
}

#[test]
fn a_project_file_without_the_key_saves_unchanged() {
    let text = r#"{"player":{"title":"Kept"}}"#;
    let mut rig = Rig::new(Some(text));
    assert!(rig.list().is_empty());
    assert!(rig.editor.save());
    rig.editor.set_shader_values(Vec::new()).unwrap();
    rig.frame(vec![]);
    assert_eq!(rig.file().unwrap(), text.as_bytes());
}

#[test]
fn mcp_sets_the_list_checks_a_shader_against_it_and_undoes() {
    let mut rig = Rig::new(None);
    let editor = &mut rig.editor;
    let set = |editor: &mut ComponentWorkspace, values| {
        editor.ai_command(
            "session",
            "project_shader_values_set",
            &json!({"expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "values":values}),
        )
    };
    let list = json!([{"name":"wetness","type":"number","default":0.5},
        {"name":"flow","type":"vector2","default":[1.0, 0.0]}]);
    let reply = set(editor, list.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["result"]["shader_values"], list);
    let inspected = editor.ai_command("session", "scene_inspect", &json!({}));
    assert_eq!(inspected["result"]["project_shader_values"], list);
    for bad in [
        json!([{"name":"a","type":"number","default":true}]),
        json!([{"name":"a","type":"color","default":[0, 1]}]),
        json!([{"name":"a","type":"number","default":0},{"name":"a","type":"number","default":0}]),
        json!([{"name":"fn","type":"number","default":0}]),
    ] {
        let refused = set(editor, bad);
        assert_eq!(
            refused["error"]["code"], "invalid_shader_values",
            "{refused}"
        );
    }
    editor.command(Action::Undo);
    let inspected = editor.ai_command("session", "scene_inspect", &json!({}));
    assert_eq!(inspected["result"]["project_shader_values"], json!([]));
    assert_eq!(rig.file(), None);
}
