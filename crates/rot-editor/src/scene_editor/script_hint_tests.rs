//! Script properties with a range or options: the Inspector's slider and
//! dropdown, saved values that no longer fit, and MCP.
use super::*;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::PropertyValue;
use serde_json::{json, Value};

const SCRIPT: &str = r#"return {
    properties = {
        speed = { 5, min = 0, max = 10 },
        mode = { "walk", options = { "walk", "run", "fly" } },
    },
    on_update = function() end,
}"#;

pub(super) struct Rig {
    _dir: tempfile::TempDir,
    pub(super) editor: ComponentWorkspace,
    pub(super) ctx: egui::Context,
    time: f64,
    pub(super) owner: String,
}

impl Rig {
    /// A scene whose first object has the script above with `saved` as its
    /// saved properties, selected in the Inspector.
    fn new(saved: Value) -> Self {
        Self::with_script(SCRIPT, saved, |_| {})
    }

    /// The same with another script, and a last change to the scene before
    /// it is saved and opened.
    pub(super) fn with_script(
        script: &str,
        saved: Value,
        change: impl FnOnce(&mut ComponentScene),
    ) -> Self {
        let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let dir = tempfile::Builder::new()
            .prefix("script-hints-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        std::fs::create_dir(dir.path().join("Assets")).unwrap();
        std::fs::write(dir.path().join("Assets/hinted.lua"), script).unwrap();
        let (assets, issues) = rot_assets::AssetStore::open_project(dir.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let script = assets.infos().next().unwrap().id.clone();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
        )
        .unwrap();
        let owner = scene.objects[0].id.clone();
        scene.objects[0].components.clear();
        scene.objects[0].components.push(
            serde_json::from_value(json!({
                "id":"hinted", "enabled":true, "type":"script", "source_kind":"asset",
                "binding":{"object_id":owner, "enabled":true, "source_id":script,
                    "properties":saved}
            }))
            .unwrap(),
        );
        change(&mut scene);
        scene.save_new(&path).unwrap();
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
        editor.assets = Some(assets);
        editor.select(Some(owner.clone()));
        let mut rig = Self {
            _dir: dir,
            editor,
            ctx,
            time: 0.0,
            owner,
        };
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    pub(super) fn frame(&mut self, events: Vec<egui::Event>) -> Vec<egui::epaint::ClippedShape> {
        self.time += 0.02;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1920.0, 1400.0),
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

    pub(super) fn key(&mut self, key: egui::Key) {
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

    pub(super) fn pointer(&mut self, pos: egui::Pos2, pressed: bool) {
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

    pub(super) fn rect(&self, field: Text) -> egui::Rect {
        let id = component_field::test_field(&self.ctx, field)
            .unwrap_or_else(|| panic!("Missing {}", field.plain()));
        self.ctx.read_response(id).unwrap().rect
    }

    pub(super) fn saved(&self) -> BTreeMap<String, PropertyValue> {
        let Component::Script { binding, .. } =
            &self.editor.session.scene().objects[0].components[0].kind
        else {
            panic!("script");
        };
        binding.properties.clone()
    }

    pub(super) fn mcp(&mut self, edit: Value) -> Value {
        let mut edit = edit;
        edit["object_id"] = json!(self.owner);
        edit["component_id"] = json!("hinted");
        let revision = self.editor.session.revision().to_string();
        self.editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":revision,
                "edits":[edit]
            }),
        )
    }

    pub(super) fn rows(&mut self) -> Vec<Value> {
        let owner = self.owner.clone();
        let detail = self.editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":owner, "component_id":"hinted"}),
        );
        assert_eq!(detail["ok"], true, "{detail}");
        detail["result"]["script_properties"]
            .as_array()
            .expect("declared rows")
            .clone()
    }
}

pub(super) fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
    shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some((
                text.galley.job.text.clone(),
                text.galley.rect.translate(text.pos.to_vec2()),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_ranged_number_shows_a_slider_and_a_drag_saves_one_edit() {
    let mut rig = Rig::new(json!({}));
    let before = rig.editor.session.scene().clone();
    let slider = rig.rect(Text::ScriptRangeSlider);
    let at = |fraction: f32| {
        egui::pos2(
            slider.lerp_inside(egui::vec2(fraction, 0.5)).x,
            slider.center().y,
        )
    };

    // A drag stores nothing until it ends, and Escape during it cancels.
    rig.pointer(at(0.5), true);
    rig.frame(vec![egui::Event::PointerMoved(at(0.8))]);
    rig.frame(vec![egui::Event::PointerMoved(at(0.9))]);
    assert_eq!(rig.editor.session.revision(), 0, "nothing during the drag");
    rig.key(egui::Key::Escape);
    rig.pointer(at(0.9), false);
    rig.frame(vec![]);
    assert_eq!(
        rig.editor.session.scene(),
        &before,
        "Escape cancels the drag"
    );
    assert_eq!(rig.editor.session.revision(), 0);

    rig.pointer(at(0.5), true);
    for fraction in [0.6, 0.7, 0.8, 0.9] {
        rig.frame(vec![egui::Event::PointerMoved(at(fraction))]);
    }
    assert_eq!(rig.editor.session.revision(), 0, "nothing during the drag");
    rig.pointer(at(0.9), false);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 1, "one edit per drag");
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::ScriptPropertyValue.plain())
    );
    let PropertyValue::Number(speed) = rig.saved()["speed"] else {
        panic!("a number");
    };
    assert!((8.0..=10.0).contains(&speed), "{speed}");
    let dragged = rig.editor.session.scene().clone();
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        &dragged
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    rig.editor.command(Action::Redo);
    assert_eq!(rig.editor.session.scene(), &dragged);
    rig.frame(vec![]);

    // The arrow keys step a focused slider, one edit per press, and the
    // value stays inside the range.
    let id = component_field::test_field(&rig.ctx, Text::ScriptRangeSlider).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    let revision = rig.editor.session.revision();
    rig.key(egui::Key::ArrowRight);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), revision + 1);
    let PropertyValue::Number(stepped) = rig.saved()["speed"] else {
        panic!("a number");
    };
    assert!(stepped > speed, "{stepped} > {speed}");
    for _ in 0..100 {
        rig.key(egui::Key::ArrowRight);
    }
    rig.frame(vec![]);
    assert_eq!(rig.saved()["speed"], PropertyValue::Number(10.0));
    assert!(rig.ctx.memory(|memory| memory.has_focus(id)), "focus stays");
}

#[test]
fn a_choice_shows_a_dropdown_and_a_stale_value_is_listed_under_unused() {
    let mut rig = Rig::new(json!({"mode":{"type":"text","value":"swim"}}));
    let before = rig.editor.session.scene().clone();
    let shapes = rig.frame(vec![]);
    let labels = texts(&shapes);
    let has = |text: &str| labels.iter().any(|(label, _)| label == text);
    assert!(has("walk"), "the dropdown shows the default");
    assert!(has(Text::ScriptUnused.plain()), "the stale text is unused");
    assert!(!has("run"), "the dropdown is closed");

    let combo = rig.rect(Text::ScriptChoice);
    rig.pointer(combo.center(), true);
    rig.pointer(combo.center(), false);
    let shapes = rig.frame(vec![]);
    let labels = texts(&shapes);
    for option in ["walk", "run", "fly"] {
        assert!(labels.iter().any(|(label, _)| label == option), "{option}");
    }
    let run = labels
        .iter()
        .find(|(label, _)| label == "run")
        .map(|(_, rect)| rect.center())
        .unwrap();
    rig.pointer(run, true);
    rig.pointer(run, false);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 1);
    assert_eq!(rig.saved()["mode"], PropertyValue::Text("run".into()));
    let shapes = rig.frame(vec![]);
    assert!(
        !texts(&shapes)
            .iter()
            .any(|(label, _)| label == Text::ScriptUnused.plain()),
        "a choice replaces the stale text"
    );
    // Focus goes back to the dropdown, as the Inspector's other dropdowns do.
    let id = component_field::test_field(&rig.ctx, Text::ScriptChoice).unwrap();
    assert!(rig.ctx.memory(|memory| memory.has_focus(id)));
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn out_of_range_values_save_unchanged_until_edited_and_mcp_reports_and_refuses() {
    let saved = json!({
        "speed":{"type":"number","value":25.0},
        "mode":{"type":"text","value":"swim"},
    });
    let mut rig = Rig::new(saved);
    let path = rig.editor.path.clone();
    let original = std::fs::read(&path).unwrap();
    for _ in 0..4 {
        rig.frame(vec![]);
    }
    assert_eq!(rig.editor.session.revision(), 0, "drawing does not edit");
    assert!(rig.editor.save());
    assert_eq!(std::fs::read(&path).unwrap(), original, "bytes equal");

    // MCP reports the range and options, and the values the script reads.
    let rows = rig.rows();
    let row = |name: &str| rows.iter().find(|row| row["name"] == name).unwrap().clone();
    assert_eq!(
        row("speed"),
        json!({"name":"speed","default":{"type":"number","value":5.0},
            "value":{"type":"number","value":10.0},"overridden":true,
            "range":{"min":0.0,"max":10.0}})
    );
    assert_eq!(
        row("mode"),
        json!({"name":"mode","default":{"type":"text","value":"walk"},
            "value":{"type":"text","value":"walk"},"overridden":false,
            "options":["walk","run","fly"]})
    );

    // Values outside the range or options are refused, naming them.
    let refused = rig.mcp(json!({"operation":"set_script_number","name":"speed","value":11}));
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(
        refused.to_string().contains("a number from 0 to 10"),
        "{refused}"
    );
    let refused = rig.mcp(json!({"operation":"set_script_text","name":"mode","value":"swim"}));
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(
        refused
            .to_string()
            .contains(r#"one of \"walk\", \"run\", \"fly\""#),
        "{refused}"
    );
    assert_eq!(rig.editor.session.revision(), 0);
    assert_eq!(std::fs::read(&path).unwrap(), original);

    // Values inside are set, and the edit replaces the saved value.
    let set = rig.mcp(json!({"operation":"set_script_number","name":"speed","value":7.5}));
    assert_eq!(set["ok"], true, "{set}");
    let set = rig.mcp(json!({"operation":"set_script_text","name":"mode","value":"fly"}));
    assert_eq!(set["ok"], true, "{set}");
    assert_eq!(rig.saved()["speed"], PropertyValue::Number(7.5));
    assert_eq!(rig.saved()["mode"], PropertyValue::Text("fly".into()));
    rig.editor.command(Action::Undo);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.saved()["speed"], PropertyValue::Number(25.0));
}
