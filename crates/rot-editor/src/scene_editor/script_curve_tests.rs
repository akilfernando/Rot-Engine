//! A curve Script property in the Inspector: the row opens an editor, a key
//! drag is one edit, Escape cancels it, a preset is one edit, and keys are
//! added and deleted.
use super::script_curve_field::Bounds;
use super::*;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Curve, CurveEase, CurveKey, CurvePreset, PropertyValue};
use serde_json::{json, Value};

const SCRIPT: &str = r#"return {
    properties = { jump = { curve = "ease_out" } },
    on_update = function() end,
}"#;

struct Rig {
    _dir: tempfile::TempDir,
    editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
}

impl Rig {
    fn new(saved: Value) -> Self {
        let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let dir = tempfile::Builder::new()
            .prefix("script-curve-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        std::fs::create_dir(dir.path().join("Assets")).unwrap();
        std::fs::write(dir.path().join("Assets/jump.lua"), SCRIPT).unwrap();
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
                "id":"curved", "enabled":true, "type":"script", "source_kind":"asset",
                "binding":{"object_id":owner, "enabled":true, "source_id":script,
                    "properties":saved}
            }))
            .unwrap(),
        );
        scene.save_new(&path).unwrap();
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
        editor.assets = Some(assets);
        editor.select(Some(owner));
        let mut rig = Self {
            _dir: dir,
            editor,
            ctx,
            time: 0.0,
        };
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Vec<egui::epaint::ClippedShape> {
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

    fn pointer(&mut self, pos: egui::Pos2, pressed: bool) {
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

    fn click(&mut self, pos: egui::Pos2) {
        self.pointer(pos, true);
        self.pointer(pos, false);
        self.frame(vec![]);
    }

    fn rect(&self, field: Text) -> Option<egui::Rect> {
        let id = component_field::test_field(&self.ctx, field)?;
        Some(self.ctx.read_response(id)?.rect)
    }

    fn saved(&self) -> Option<PropertyValue> {
        let Component::Script { binding, .. } =
            &self.editor.session.scene().objects[0].components[0].kind
        else {
            panic!("script");
        };
        binding.properties.get("jump").cloned()
    }

    fn curve(&self) -> Curve {
        match self.saved() {
            Some(PropertyValue::Curve(curve)) => curve,
            None => CurvePreset::EaseOut.curve(),
            other => panic!("{other:?}"),
        }
    }

    /// Open the editor under the row.
    fn open(&mut self) {
        let strip = self.rect(Text::ScriptCurve).expect("the curve row");
        assert!(
            self.rect(Text::ScriptCurveKeys).is_none(),
            "closed at first"
        );
        self.click(strip.center());
        assert!(
            self.rect(Text::ScriptCurveKeys).is_some(),
            "the editor opens"
        );
    }

    /// Where key `index` of the current curve is drawn.
    fn key_at(&self, index: usize) -> egui::Pos2 {
        let graph = self.rect(Text::ScriptCurveKeys).unwrap();
        let curve = self.curve();
        let key = curve.keys[index];
        Bounds::of(&curve).point(graph, key.time, key.value)
    }

    fn texts(&mut self) -> Vec<String> {
        self.frame(vec![])
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn a_key_drag_is_one_undo_step_escape_cancels_it_and_the_curve_saves() {
    let mut rig = Rig::new(json!({}));
    let before = rig.editor.session.scene().clone();
    rig.open();
    assert_eq!(rig.editor.session.revision(), 0, "opening edits nothing");
    let last = rig.key_at(1);
    let first = rig.key_at(0);

    // A drag stores nothing until it ends, and Escape during it cancels.
    rig.pointer(last, true);
    rig.frame(vec![egui::Event::PointerMoved(
        last + egui::vec2(-20.0, 10.0),
    )]);
    rig.frame(vec![egui::Event::PointerMoved(
        last + egui::vec2(-40.0, 20.0),
    )]);
    assert_eq!(rig.editor.session.revision(), 0, "nothing during the drag");
    rig.key(egui::Key::Escape);
    rig.pointer(last + egui::vec2(-40.0, 20.0), false);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene(), &before, "Escape cancels");
    assert_eq!(rig.editor.session.revision(), 0);
    assert!(
        rig.rect(Text::ScriptCurveKeys).is_some(),
        "the editor stays open"
    );

    // A drag far to the left is held after the first key.
    let target = egui::pos2(first.x - 200.0, (first.y + last.y) / 2.0);
    rig.pointer(last, true);
    for step in 1..=4 {
        let pos = last + (target - last) * step as f32 / 4.0;
        rig.frame(vec![egui::Event::PointerMoved(pos)]);
    }
    assert_eq!(rig.editor.session.revision(), 0, "nothing during the drag");
    rig.pointer(target, false);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 1, "one edit per drag");
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::ScriptPropertyValue.plain())
    );
    let dragged = rig.curve();
    assert_eq!(dragged.keys.len(), 2);
    assert_eq!(dragged.keys[0], CurveKey::new(0.0, 0.0, CurveEase::EaseOut));
    assert!(
        (dragged.keys[1].time - 0.001).abs() < 1e-9,
        "held after the first key: {:?}",
        dragged.keys[1]
    );
    assert!(
        (0.3..=0.7).contains(&dragged.keys[1].value),
        "{:?}",
        dragged.keys[1]
    );
    dragged.validate().unwrap();

    // Save and reopen give an equal curve.
    let scene = rig.editor.session.scene().clone();
    assert!(rig.editor.save());
    let reopened = ComponentSession::open(&rig.editor.path).unwrap();
    assert_eq!(reopened.scene(), &scene);

    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    rig.editor.command(Action::Redo);
    assert_eq!(rig.editor.session.scene(), &scene);
}

#[test]
fn a_preset_is_one_step_and_keys_are_added_and_deleted() {
    let mut rig = Rig::new(json!({}));
    let before = rig.editor.session.scene().clone();
    rig.open();
    let texts = rig.texts();
    for label in [
        Text::ScriptCurveAddKey,
        Text::ScriptCurveDeleteKey,
        Text::ScriptCurvePreset,
        Text::ScriptCurveTime,
        Text::ScriptCurveValue,
        Text::ScriptCurveEase,
    ] {
        assert!(texts.iter().any(|text| text == label.plain()), "{label:?}");
    }
    assert!(texts.iter().any(|text| text == Text::CurveEaseOut.plain()));

    // The Preset menu replaces the curve in one step.
    let preset = rig.rect(Text::ScriptCurvePreset).unwrap();
    rig.click(preset.center());
    let shapes = rig.frame(vec![]);
    let ease_in = shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text)
                if text.galley.job.text == Text::CurveEaseIn.plain()
                    && text.pos.y > preset.bottom() =>
            {
                Some(text.galley.rect.translate(text.pos.to_vec2()).center())
            }
            _ => None,
        })
        .expect("the preset list");
    rig.click(ease_in);
    assert_eq!(rig.editor.session.revision(), 1, "one step");
    assert_eq!(rig.curve(), CurvePreset::EaseIn.curve());
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    rig.frame(vec![]);

    // Add Key puts a key halfway to the next; Delete Key removes it.
    let revision = rig.editor.session.revision();
    let add = rig.rect_of_text(Text::ScriptCurveAddKey);
    rig.click(add);
    assert_eq!(rig.editor.session.revision(), revision + 1, "one step");
    let added = rig.curve();
    assert_eq!(added.keys.len(), 3);
    assert_eq!(added.keys[1].time, 0.5);
    assert_eq!(
        added.keys[1].value,
        CurvePreset::EaseOut.curve().evaluate(0.5)
    );
    let delete = rig.rect_of_text(Text::ScriptCurveDeleteKey);
    rig.click(delete);
    assert_eq!(rig.editor.session.revision(), revision + 2, "one step");
    assert_eq!(rig.saved(), None, "back to the default");

    // A double-click on the box adds a key there.
    let graph = rig.rect(Text::ScriptCurveKeys).unwrap();
    let spot = graph.lerp_inside(egui::vec2(0.25, 0.25));
    // Well after the last click, so the two clicks pair with each other.
    rig.time += 1.0;
    rig.frame(vec![egui::Event::PointerMoved(spot)]);
    rig.pointer(spot, true);
    rig.pointer(spot, false);
    rig.pointer(spot, true);
    rig.pointer(spot, false);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), revision + 3, "one step");
    let clicked = rig.curve();
    assert_eq!(clicked.keys.len(), 3);
    clicked.validate().unwrap();
    assert!((0.1..0.4).contains(&clicked.keys[1].time), "{clicked:?}");
}

#[test]
fn the_row_and_the_editor_are_reached_by_keyboard() {
    let mut rig = Rig::new(json!({}));
    let strip = component_field::test_field(&rig.ctx, Text::ScriptCurve).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(strip));
    rig.frame(vec![]);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert!(rig.rect(Text::ScriptCurveKeys).is_some(), "Enter opens it");
    // Tab moves from the row into the editor's controls.
    let mut reached = Vec::new();
    for _ in 0..8 {
        rig.key(egui::Key::Tab);
        if let Some(id) = rig.ctx.memory(|memory| memory.focused()) {
            reached.push(id);
        }
    }
    for field in [
        Text::ScriptCurveKeys,
        Text::ScriptCurvePreset,
        Text::ScriptCurveTime,
        Text::ScriptCurveValue,
        Text::ScriptCurveEase,
    ] {
        let id = component_field::test_field(&rig.ctx, field).unwrap();
        assert!(reached.contains(&id), "{field:?} by Tab");
    }
    // Escape on the row closes the editor.
    rig.ctx.memory_mut(|memory| memory.request_focus(strip));
    rig.frame(vec![]);
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert!(
        rig.rect(Text::ScriptCurveKeys).is_none(),
        "Escape closes it"
    );
    assert_eq!(rig.editor.session.revision(), 0);
}

#[test]
fn a_saved_curve_of_another_kind_shows_the_default_and_unused() {
    let mut rig = Rig::new(json!({"jump":{"type":"number","value":3.0}}));
    let texts = rig.texts();
    assert!(texts.iter().any(|text| text == Text::ScriptUnused.plain()));
    rig.open();
    // The editor shows the declared default's keys.
    assert!(rig
        .texts()
        .iter()
        .any(|text| text == Text::CurveEaseOut.plain()));
}

impl Rig {
    fn rect_of_text(&mut self, label: Text) -> egui::Pos2 {
        self.frame(vec![])
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == label.plain() => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{}", label.plain()))
    }

    fn owner(&self) -> String {
        self.editor.session.scene().objects[0].id.clone()
    }

    fn mcp(&mut self, value: Value) -> Value {
        let owner = self.owner();
        let revision = self.editor.session.revision().to_string();
        self.editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":revision,
                "edits":[{"operation":"set_script_curve", "object_id":owner,
                    "component_id":"curved", "name":"jump", "value":value}]
            }),
        )
    }

    fn row(&mut self) -> (Value, Value) {
        let owner = self.owner();
        let detail = self.editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":owner, "component_id":"curved"}),
        );
        assert_eq!(detail["ok"], true, "{detail}");
        let result = &detail["result"];
        let row = result["script_properties"]
            .as_array()
            .expect("declared rows")
            .iter()
            .find(|row| row["name"] == "jump")
            .expect("the jump row")
            .clone();
        (row, result["curve_property_guidance"].clone())
    }
}

#[test]
fn mcp_reads_and_sets_a_curve_with_one_undo_step_and_refuses_bad_keys() {
    let mut rig = Rig::new(json!({}));
    let before = rig.editor.session.scene().clone();
    let (row, guidance) = rig.row();
    let ease_out = json!({"type":"curve","value":{"keys":[
        {"time":0.0,"value":0.0,"ease":"ease_out"},{"time":1.0,"value":1.0}]}});
    assert_eq!(row["default"], ease_out);
    assert_eq!(row["value"], ease_out);
    assert_eq!(row["overridden"], false);
    assert_eq!(row["edit"], json!({"operation":"set_script_curve"}));
    assert!(guidance.as_str().unwrap().contains("set_script_curve"));

    let keys = json!({"keys":[{"time":0,"value":1},{"time":0.5,"value":3,"ease":"step"},
        {"time":2,"value":0}]});
    let set = rig.mcp(keys);
    assert_eq!(set["ok"], true, "{set}");
    assert_eq!(rig.editor.session.revision(), 1);
    let expected = Curve {
        keys: vec![
            CurveKey::new(0.0, 1.0, CurveEase::Linear),
            CurveKey::new(0.5, 3.0, CurveEase::Step),
            CurveKey::new(2.0, 0.0, CurveEase::Linear),
        ],
    };
    assert_eq!(rig.curve(), expected);
    let (row, _) = rig.row();
    assert_eq!(row["overridden"], true);
    assert_eq!(row["value"], json!(PropertyValue::Curve(expected.clone())));
    // The Inspector shows what the agent set: three keys inside the box.
    rig.frame(vec![]);
    rig.open();
    let graph = rig.rect(Text::ScriptCurveKeys).unwrap();
    for index in 0..3 {
        assert!(graph.contains(rig.key_at(index)), "key {index}");
    }

    let over: Vec<Value> = (0..65).map(|i| json!({"time":i,"value":0})).collect();
    for (bad, problem) in [
        (json!({ "keys": over }), "1 to 64 keys"),
        (
            json!({"keys":[{"time":1,"value":0},{"time":0,"value":1}]}),
            "must rise",
        ),
        (
            json!({"keys":[{"time":1,"value":0},{"time":1,"value":1}]}),
            "must rise",
        ),
        (json!({"keys":[]}), "1 to 64 keys"),
        (json!({"keys":[{"time":0,"value":0,"ease":"bounce"}]}), ""),
        (json!([[0, 0]]), ""),
        (json!(2), ""),
    ] {
        let refused = rig.mcp(bad.clone());
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
        assert!(refused.to_string().contains(problem), "{bad}: {refused}");
    }
    // A curve is not a number.
    let owner = rig.owner();
    let revision = rig.editor.session.revision().to_string();
    let wrong = rig.editor.ai_command(
        "session",
        "scene_components_edit",
        &json!({"expected_session_token":"session","expected_revision":revision,
            "edits":[{"operation":"set_script_number","object_id":owner,
                "component_id":"curved","name":"jump","value":1}]}),
    );
    assert_eq!(wrong["ok"], false, "{wrong}");
    assert_eq!(rig.editor.session.revision(), 1, "refusals change nothing");

    // null resets to the declaration.
    let reset = rig.mcp(Value::Null);
    assert_eq!(reset["ok"], true, "{reset}");
    assert_eq!(rig.saved(), None);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.curve(), expected);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before, "one Undo step each");
}
