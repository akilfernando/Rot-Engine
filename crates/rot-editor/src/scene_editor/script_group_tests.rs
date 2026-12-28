//! Script group properties in the Inspector and through MCP: a foldout of
//! fields, one Undo step per edit, a dotted MCP path and dropped fields.
use super::script_hint_tests::{texts, Rig};
use super::*;
use rot_scene::PropertyValue;
use serde_json::{json, Value};

const SCRIPT: &str = r#"return {
    properties = {
        speed = 4,
        wave = { group = {
            count = { 3, min = 1, max = 10 },
            delay = 0.5,
            label = "first",
        } },
    },
    on_update = function() end,
}"#;

fn group(fields: &[(&str, PropertyValue)]) -> PropertyValue {
    PropertyValue::Group(
        fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    )
}

fn notes(rig: &Rig) -> Vec<String> {
    rig.editor
        .console
        .entries()
        .filter(|entry| entry.text.starts_with("Dropped "))
        .map(|entry| entry.text.clone())
        .collect()
}

#[test]
fn a_group_is_a_foldout_and_a_slider_step_is_one_undo_step() {
    // A saved group with a field the script no longer declares.
    let saved = json!({"wave":{"type":"group","value":{
        "delay":{"type":"number","value":2.0},
        "old":{"type":"bool","value":true},
    }}});
    let mut rig = Rig::with_script(SCRIPT, saved, |_| {});
    let before = rig.editor.session.scene().clone();
    let shapes = rig.frame(vec![]);
    let labels = texts(&shapes);
    let at = |text: &str| {
        labels
            .iter()
            .find(|(label, _)| label == text)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("{text} missing from {labels:?}"))
    };
    // The foldout heading, then its fields in declaration order.
    let (wave, count, delay, label) = (at("wave"), at("count"), at("delay"), at("label"));
    assert!(wave.top() < count.top() && count.top() < delay.top() && delay.top() < label.top());
    assert!(!labels.iter().any(|(text, _)| text == "old"), "not drawn");
    assert!(
        !labels
            .iter()
            .any(|(text, _)| text == Text::ScriptUnused.plain()),
        "a group with a stale field is not unused"
    );

    // The field's slider steps the group's count: one edit, one Undo step.
    let id = component_field::test_field(&rig.ctx, Text::ScriptRangeSlider).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::ArrowRight);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 1, "one edit");
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::ScriptPropertyValue.plain())
    );
    let PropertyValue::Group(fields) = &rig.saved()["wave"] else {
        panic!("a group");
    };
    let PropertyValue::Number(count) = fields["count"] else {
        panic!("a number");
    };
    assert!(count > 3.0 && count <= 10.0, "{count}");
    // The other fields keep their saved value or default, and the field
    // the script no longer declares is dropped with a Console note.
    assert_eq!(fields["delay"], PropertyValue::Number(2.0));
    assert_eq!(fields["label"], PropertyValue::Text("first".into()));
    assert!(!fields.contains_key("old"));
    assert_eq!(
        notes(&rig),
        [format!(
            "Dropped wave.old from {}: the script no longer declares them",
            rig.editor.session.scene().objects[0].name
        )]
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn mcp_lists_group_fields_and_sets_one_by_its_dotted_name() {
    let mut rig = Rig::with_script(SCRIPT, json!({}), |_| {});
    let rows = rig.rows();
    let wave = rows.iter().find(|row| row["name"] == "wave").unwrap();
    assert_eq!(wave["overridden"], false);
    assert!(wave.get("edit").is_none(), "{wave}");
    let fields: Vec<Value> = wave["fields"].as_array().unwrap().clone();
    assert_eq!(
        fields
            .iter()
            .map(|field| field["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["wave.count", "wave.delay", "wave.label"],
        "declaration order"
    );
    assert_eq!(
        fields[0],
        json!({"name":"wave.count","default":{"type":"number","value":3.0},
            "value":{"type":"number","value":3.0},
            "edit":{"operation":"set_script_number"},"range":{"min":1.0,"max":10.0}})
    );
    assert_eq!(fields[2]["edit"], json!({"operation":"set_script_text"}));

    // One field by its path; the group is saved with its other defaults.
    let set = rig.mcp(json!({"operation":"set_script_number","name":"wave.delay","value":1.5}));
    assert_eq!(set["ok"], true, "{set}");
    assert_eq!(
        rig.saved()["wave"],
        group(&[
            ("count", PropertyValue::Number(3.0)),
            ("delay", PropertyValue::Number(1.5)),
            ("label", PropertyValue::Text("first".into())),
        ])
    );
    assert_eq!(rig.editor.session.revision(), 1);
    // The field's range, kind and name are checked as for a property.
    for (edit, problem) in [
        (
            json!({"operation":"set_script_number","name":"wave.count","value":11}),
            "a number from 1 to 10",
        ),
        (
            json!({"operation":"set_script_bool","name":"wave.delay","value":true}),
            "different type",
        ),
        (
            json!({"operation":"set_script_number","name":"wave.missing","value":1}),
            "has no field",
        ),
        (
            json!({"operation":"set_script_number","name":"wave","value":1}),
            "different type",
        ),
    ] {
        let refused = rig.mcp(edit.clone());
        assert_eq!(refused["ok"], false, "{edit}: {refused}");
        assert!(refused.to_string().contains(problem), "{edit}: {refused}");
    }
    assert_eq!(rig.editor.session.revision(), 1);
    // Resetting the last changed field leaves the default group unsaved.
    let reset = rig.mcp(json!({"operation":"set_script_number","name":"wave.delay","value":null}));
    assert_eq!(reset["ok"], true, "{reset}");
    assert!(!rig.saved().contains_key("wave"));
    rig.editor.command(Action::Undo);
    assert_eq!(
        rig.saved()["wave"],
        group(&[
            ("count", PropertyValue::Number(3.0)),
            ("delay", PropertyValue::Number(1.5)),
            ("label", PropertyValue::Text("first".into())),
        ])
    );
}

#[test]
fn an_mcp_edit_drops_an_undeclared_saved_field_with_a_console_note() {
    let saved = json!({"wave":{"type":"group","value":{
        "old":{"type":"number","value":9.0},
    }}});
    let mut rig = Rig::with_script(SCRIPT, saved, |_| {});
    let set = rig.mcp(json!({"operation":"set_script_text","name":"wave.label","value":"second"}));
    assert_eq!(set["ok"], true, "{set}");
    let PropertyValue::Group(fields) = &rig.saved()["wave"] else {
        panic!("a group");
    };
    assert!(!fields.contains_key("old"));
    assert_eq!(fields["label"], PropertyValue::Text("second".into()));
    rig.frame(vec![]);
    assert_eq!(notes(&rig).len(), 1, "{:?}", notes(&rig));
    assert!(notes(&rig)[0].starts_with("Dropped wave.old from "));
}
