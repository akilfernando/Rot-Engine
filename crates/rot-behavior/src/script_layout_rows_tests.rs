//! The layout rows that are not one editable property: notes, labels,
//! read-only properties and properties side by side.
use std::collections::BTreeMap;

use rot_scene::component_scene::ScriptFile;
use rot_scene::PropertyValue;

use super::{inspect_script_properties, LayoutItem, ScriptProperties, ShowIf};

const PROPERTIES: &str = r#"properties = {
    speed = { 5, min = 0, max = 10 },
    mode = { "walk", options = { "walk", "run", "fly" } },
    width = 2,
    height = 3,
    depth = 4,
    label = "Walker",
}"#;

fn inspect(layout: &str) -> ScriptProperties {
    let file = ScriptFile {
        asset_id: "walker".into(),
        path: "Assets/walker.lua".into(),
        text: format!("return {{ {PROPERTIES}, layout = {layout}, on_start = function() end }}"),
    };
    inspect_script_properties(&file, BTreeMap::new())
        .unwrap()
        .unwrap()
}

/// Each item as text: `note:...`, `label:...` or the field names joined.
fn items(declared: &ScriptProperties) -> Vec<String> {
    declared
        .layout
        .as_ref()
        .unwrap()
        .items()
        .into_iter()
        .map(|item| match item {
            LayoutItem::Text(text) if text.note => format!("note:{}", text.text),
            LayoutItem::Text(text) => format!("label:{}", text.text),
            LayoutItem::Fields(rows) => rows
                .iter()
                .map(|row| declared.fields[row.field].0.as_str())
                .collect::<Vec<_>>()
                .join("+"),
        })
        .collect()
}

#[test]
fn notes_labels_read_only_rows_and_side_by_side_rows_parse_in_list_order() {
    let declared = inspect(
        r#"{
            { label = "Size" },
            { row = { "width", { "height", tip = "Up.", read_only = true }, "depth" } },
            { note = "Metres, measured from the centre." },
            { group = "Motion" },
            { note = "Only when flying.", show_if = { mode = "fly" } },
            { "speed", read_only = true },
            { row = { "mode", "label" }, show_if = { speed = 5 } },
        }"#,
    );
    assert_eq!(declared.layout_warning, None);
    assert_eq!(
        items(&declared),
        [
            "label:Size",
            "width+height+depth",
            "note:Metres, measured from the centre.",
            "note:Only when flying.",
            "speed",
            "mode+label",
        ]
    );
    let field = |name: &str| {
        declared
            .fields
            .iter()
            .position(|(field, _)| field == name)
            .unwrap()
    };
    assert!(declared.read_only(field("height")) && declared.read_only(field("speed")));
    assert!(!declared.read_only(field("width")) && !declared.read_only(field("mode")));
    let layout = declared.layout.as_ref().unwrap();
    // The tip of a side-by-side property is its own.
    let height = layout.rows.iter().find(|row| row.field == field("height"));
    assert_eq!(height.unwrap().tip.as_deref(), Some("Up."));
    // A row's condition is each of its properties' condition.
    let mode = layout.rows.iter().find(|row| row.field == field("mode"));
    assert_eq!(
        mode.unwrap().show_if,
        Some(ShowIf {
            property: "speed".into(),
            value: PropertyValue::Number(5.0),
        })
    );
    let fast = BTreeMap::from([("speed".to_owned(), PropertyValue::Number(8.0))]);
    assert!(declared.shown(mode.unwrap(), &BTreeMap::new()));
    assert!(!declared.shown(mode.unwrap(), &fast));

    // A note's condition reads the value the script would read, and it
    // belongs to the group above it.
    let flying = &layout.texts[2];
    assert_eq!(flying.group, Some(0));
    assert!(!declared.text_shown(flying, &BTreeMap::new()));
    let fly = BTreeMap::from([("mode".to_owned(), PropertyValue::Text("fly".into()))]);
    assert!(declared.text_shown(flying, &fly));
    assert!(declared.text_shown(&layout.texts[0], &BTreeMap::new()));

    // Properties the list leaves out follow at the end, after a last note.
    let declared = inspect(r#"{ "speed", { note = "The rest:" } }"#);
    assert_eq!(
        items(&declared),
        [
            "speed",
            "note:The rest:",
            "mode",
            "width",
            "height",
            "depth",
            "label"
        ]
    );
}

#[test]
fn a_bad_new_row_keeps_every_property_with_a_warning_naming_its_row() {
    let long = format!("{{ {{ note = \"{}\" }} }}", "x".repeat(257));
    for (layout, warning) in [
        ("{ { note = \"\" } }", "layout row 1 needs a note of 1 to 256 bytes"),
        (&long, "layout row 1 needs a note of 1 to 256 bytes"),
        ("{ { label = \"a\\nb\" } }", "layout row 1 needs a label of 1 to 256"),
        ("{ { label = 3 } }", "layout row 1 needs a label of 1 to 256"),
        ("{ { note = \"a\", label = \"b\" } }", "layout row 1 has both note and label"),
        ("{ { note = \"a\", tip = \"b\" } }", "layout row 1 has an unknown key \"tip\" for a note"),
        (
            "{ { note = \"a\", show_if = { gait = 1 } } }",
            "layout row 1 names no declared property \"gait\" in show_if",
        ),
        (
            "{ { group = \"G\", show_if = { mode = \"fly\" } }, { note = \"a\", show_if = { speed = 5 } } }",
            "layout row 2 gives a note a show_if inside a group that has one",
        ),
        ("{ { \"speed\", read_only = 1 } }", "layout row 1 needs true or false for read_only"),
        ("{ { row = { \"width\" } } }", "layout row 1 needs a list of 2 to 3 properties"),
        (
            "{ { row = { \"width\", \"height\", \"depth\", \"speed\" } } }",
            "layout row 1 needs a list of 2 to 3 properties",
        ),
        ("{ { row = \"width\" } }", "layout row 1 needs a list of 2 to 3 properties"),
        ("{ { row = { \"width\", \"wide\" } } }", "layout row 1 names no declared property \"wide\""),
        ("{ \"width\", { row = { \"width\", \"height\" } } }", "layout row 2 lists \"width\" twice"),
        (
            "{ { row = { \"width\", { \"height\", show_if = { speed = 5 } } } } }",
            "layout row 1 entry 2 of row has an unknown key \"show_if\"",
        ),
        ("{ { row = { \"width\", \"height\" }, tip = \"t\" } }", "layout row 1 has an unknown key \"tip\" for a row"),
        ("{ { \"speed\", row = { \"width\", \"height\" } } }", "layout row 1 has a list entry beside row"),
        (
            "{ { row = { \"mode\", \"speed\" }, show_if = { mode = \"fly\" } } }",
            "layout row 1 makes \"mode\" depend on itself",
        ),
    ] {
        let declared = inspect(layout);
        let message = declared.layout_warning.as_deref().unwrap_or("");
        assert!(message.starts_with(warning), "{layout}: {message}");
        assert!(!message.contains('\n'), "one line: {message}");
        assert_eq!(declared.layout, None, "{layout}");
        assert_eq!(declared.rows().len(), 6, "{layout}: every property");
    }
}

#[test]
fn a_row_condition_hides_only_that_row_not_its_group() {
    // In a group without a condition, the first row's own condition
    // applies to that row alone.
    let declared =
        inspect(r#"{ { group = "Look" }, { "label", show_if = { mode = "fly" } }, "width" }"#);
    assert_eq!(declared.layout_warning, None);
    assert!(declared.group_shown(0, &BTreeMap::new()));
    let declared =
        inspect(r#"{ { group = "Fly", show_if = { mode = "fly" } }, "label", { note = "n" } }"#);
    assert!(!declared.group_shown(0, &BTreeMap::new()));
    let layout = declared.layout.as_ref().unwrap();
    assert!(!declared.text_shown(&layout.texts[0], &BTreeMap::new()));
}
