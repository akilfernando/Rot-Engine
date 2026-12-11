//! The `layout` list beside a script's properties: row forms, refusals that
//! name their row, the fallback for a bad layout, and Play ignoring it.
use std::collections::BTreeMap;

use rot_scene::component_scene::ScriptFile;
use rot_scene::PropertyValue;

use super::{inspect_script_properties, LayoutGroup, LayoutRow, ScriptProperties, ShowIf};
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits};

const PROPERTIES: &str = r#"properties = {
    speed = { 5, min = 0, max = 10 },
    mode = { "walk", options = { "walk", "run", "fly" } },
    fly_height = 4,
    hover = false,
    label = "Walker",
}"#;

fn inspect_layout(layout: &str) -> ScriptProperties {
    let file = ScriptFile {
        asset_id: "walker".into(),
        path: "Assets/walker.lua".into(),
        text: format!("return {{ {PROPERTIES}, layout = {layout}, on_start = function() end }}"),
    };
    inspect_script_properties(&file, BTreeMap::new())
        .unwrap()
        .unwrap()
}

/// The field names in drawing order.
fn order(declared: &ScriptProperties) -> Vec<&str> {
    declared
        .rows()
        .into_iter()
        .map(|(field, _)| declared.fields[field].0.as_str())
        .collect()
}

fn row(field: usize, group: Option<usize>) -> LayoutRow {
    LayoutRow {
        field,
        group,
        tip: None,
        show_if: None,
    }
}

#[test]
fn each_row_form_parses_in_list_order() {
    let declared = inspect_layout(
        r#"{
            { group = "Movement" },
            "speed",
            { "mode", tip = "How the walker travels." },
            { group = "Flying", open = false, show_if = { mode = "fly" } },
            "fly_height",
            { group = "Look" },
            { "label", show_if = { hover = true } },
        }"#,
    );
    assert_eq!(declared.layout_warning, None);
    let layout = declared.layout.as_ref().unwrap();
    assert_eq!(
        layout.groups,
        [
            LayoutGroup {
                heading: "Movement".into(),
                open: true,
                show_if: None,
            },
            LayoutGroup {
                heading: "Flying".into(),
                open: false,
                show_if: Some(ShowIf {
                    property: "mode".into(),
                    value: PropertyValue::Text("fly".into()),
                }),
            },
            LayoutGroup {
                heading: "Look".into(),
                open: true,
                show_if: None,
            },
        ]
    );
    // Fields in declaration order: speed, mode, fly_height, hover, label.
    let mut mode = row(1, Some(0));
    mode.tip = Some("How the walker travels.".into());
    let mut label = row(4, Some(2));
    label.show_if = Some(ShowIf {
        property: "hover".into(),
        value: PropertyValue::Bool(true),
    });
    assert_eq!(
        layout.rows,
        [
            row(0, Some(0)),
            mode,
            row(2, Some(1)),
            label,
            // Not listed: after the listed rows, outside any group.
            row(3, None),
        ]
    );
    assert_eq!(
        order(&declared),
        ["speed", "mode", "fly_height", "label", "hover"]
    );

    // A condition reads the value the script would read.
    let saved = |mode: &str| BTreeMap::from([("mode".into(), PropertyValue::Text(mode.into()))]);
    let flying = &layout.rows[2];
    assert!(!declared.shown(flying, &BTreeMap::new()), "default walk");
    assert!(declared.shown(flying, &saved("fly")));
    assert!(
        !declared.shown(flying, &saved("swim")),
        "stale text reads walk"
    );
    assert!(
        declared.shown(&layout.rows[0], &BTreeMap::new()),
        "no condition"
    );

    // A number condition, and a row in a group without a condition.
    let declared = inspect_layout(r#"{ { "fly_height", show_if = { speed = 5 } } }"#);
    assert_eq!(declared.layout_warning, None);
    assert_eq!(
        order(&declared),
        ["fly_height", "speed", "mode", "hover", "label"]
    );
    let flying = &declared.layout.as_ref().unwrap().rows[0];
    assert!(declared.shown(flying, &BTreeMap::new()));
    let fast = BTreeMap::from([("speed".into(), PropertyValue::Number(7.0))]);
    assert!(!declared.shown(flying, &fast));

    // An empty layout keeps declaration order.
    let declared = inspect_layout("{}");
    assert_eq!(declared.layout_warning, None);
    assert_eq!(
        order(&declared),
        ["speed", "mode", "fly_height", "hover", "label"]
    );
}

#[test]
fn a_bad_layout_keeps_every_property_with_a_warning_naming_its_row() {
    let long_heading = format!("{{ {{ group = \"{}\" }} }}", "x".repeat(41));
    let long_tip = format!("{{ {{ \"speed\", tip = \"{}\" }} }}", "x".repeat(257));
    for (layout, warning) in [
        ("{ \"speed\", \"spd\" }", "layout row 2 names no declared property \"spd\""),
        ("{ \"speed\", \"speed\" }", "layout row 2 lists \"speed\" twice"),
        (
            "{ { group = \"A\" }, { group = \"A\" } }",
            "layout row 2 repeats the heading \"A\"",
        ),
        ("{ { group = \"\" } }", "layout row 1 needs a heading of 1 to 40"),
        (&long_heading, "layout row 1 needs a heading of 1 to 40"),
        ("{ { group = \"A\\tB\" } }", "layout row 1 needs a heading"),
        ("{ { \"speed\", tip = \"\" } }", "layout row 1 needs a tip of 1 to 256"),
        (&long_tip, "layout row 1 needs a tip of 1 to 256"),
        ("{ { \"speed\", tip = \"a\\nb\" } }", "layout row 1 needs a tip"),
        ("{ { \"speed\", tip = 3 } }", "layout row 1 needs a text for tip"),
        ("{ { \"speed\", label = \"S\" } }", "layout row 1 has an unknown key \"label\""),
        (
            "{ { group = \"A\", tip = \"t\" } }",
            "layout row 1 has an unknown key \"tip\" for a group",
        ),
        ("{ { group = \"A\", \"speed\" } }", "layout row 1 has a list entry beside group"),
        ("{ { group = \"A\", open = 1 } }", "layout row 1 needs true or false for open"),
        ("{ { tip = \"t\" } }", "layout row 1 needs one property name first"),
        ("{ { \"speed\", \"mode\" } }", "layout row 1 needs one property name first"),
        ("{ 3 }", "layout row 1 needs a property name or a table"),
        (
            "{ \"speed\", { \"fly_height\", show_if = { mode = \"fly\", hover = true } } }",
            "layout row 2 needs one property and value in show_if",
        ),
        (
            "{ { \"fly_height\", show_if = { } } }",
            "layout row 1 needs one property and value in show_if",
        ),
        (
            "{ { \"fly_height\", show_if = { gait = \"fly\" } } }",
            "layout row 1 names no declared property \"gait\" in show_if",
        ),
        (
            "{ { \"fly_height\", show_if = { mode = true } } }",
            "layout row 1 needs a value of the same kind as \"mode\"",
        ),
        (
            "{ { \"fly_height\", show_if = { mode = \"swim\" } } }",
            "layout row 1 never shows: \"mode\" cannot be \"swim\"",
        ),
        (
            "{ { \"fly_height\", show_if = { speed = 11 } } }",
            "layout row 1 never shows: \"speed\" cannot be 11",
        ),
        (
            "{ { \"fly_height\", show_if = { fly_height = 4 } } }",
            "layout row 1 makes \"fly_height\" depend on itself",
        ),
        (
            "{ { group = \"F\", show_if = { mode = \"fly\" } }, { \"fly_height\", show_if = { hover = true } } }",
            "layout row 2 gives \"fly_height\" a show_if inside a group that has one",
        ),
        (
            "{ \"speed\", { group = \"F\", show_if = { mode = \"fly\" } }, \"fly_height\", \"mode\" }",
            "layout row 2 hides its own show_if property \"mode\"",
        ),
        ("\"speed\"", "layout needs a list"),
        ("{ [1] = \"speed\", [3] = \"mode\" }", "layout needs a list"),
        ("{ \"speed\", extra = 1 }", "layout needs a list"),
    ] {
        let declared = inspect_layout(layout);
        let message = declared.layout_warning.as_deref().unwrap_or("");
        assert!(message.starts_with(warning), "{layout}: {message}");
        assert!(!message.contains('\n'), "one line: {message}");
        assert_eq!(declared.layout, None, "{layout}");
        assert_eq!(
            order(&declared),
            ["speed", "mode", "fly_height", "hover", "label"],
            "{layout}: every property in declaration order"
        );
    }
    // Lists longer than the row limit are refused before their rows are read.
    let many = format!("{{ {} }}", "\"speed\", ".repeat(super::MAX_LAYOUT_ROWS + 1));
    assert_eq!(
        inspect_layout(&many).layout_warning.as_deref(),
        Some("layout has more than 128 rows")
    );
    // Limits are inclusive.
    let edge = format!(
        "{{ {{ group = \"{}\" }}, {{ \"speed\", tip = \"{}\" }} }}",
        "é".repeat(40),
        "x".repeat(256)
    );
    assert_eq!(inspect_layout(&edge).layout_warning, None);
}

const PLAY: &str = r#"return {
    properties = {
        speed = { 5, min = 0, max = 10 },
        mode = { "walk", options = { "walk", "fly" } },
        fly_height = 4,
    },
    LAYOUT
    on_start = function(_, props, host)
        host.log(string.format("%s %s %s", props.speed, props.mode, props.fly_height))
    end,
    on_update = function(_, props, _, host)
        host.log(string.format("tick %s %s", props.mode, props.fly_height))
    end,
}"#;

fn play(script: &str, saved: BTreeMap<String, PropertyValue>) -> Vec<String> {
    let mut scene = empty_component_scene("layout");
    scene.objects.push(simple_object("owner", None));
    attach_file_script(
        &mut scene,
        "owner",
        "walker",
        "walker-file",
        "Assets/Walker.lua",
        script,
        saved,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    // Each step's logs replace the last; keep them all.
    let mut logs = Vec::new();
    for step in 0..3 {
        if step > 0 {
            engine.step(&mut runtime).unwrap();
        }
        logs.extend(runtime.script_logs().iter().map(|log| log.message.clone()));
    }
    logs
}

#[test]
fn a_script_with_a_layout_plays_exactly_as_without_one() {
    let plain = PLAY.replace("LAYOUT", "");
    let laid_out = PLAY.replace(
        "LAYOUT",
        r#"layout = { { group = "Flying", open = false, show_if = { mode = "fly" } },
            { "fly_height", tip = "Height above the ground." }, "speed" },"#,
    );
    // A bad layout plays too: only the Inspector reads it.
    let bad = PLAY.replace("LAYOUT", r#"layout = { "missing", 3 },"#);
    for saved in [
        BTreeMap::new(),
        // Hidden by the layout's condition, still read by the script.
        BTreeMap::from([("fly_height".to_owned(), PropertyValue::Number(9.0))]),
    ] {
        let expected = play(&plain, saved.clone());
        assert!(expected.len() >= 2, "{expected:?}");
        assert_eq!(play(&laid_out, saved.clone()), expected);
        assert_eq!(play(&bad, saved), expected);
    }
}
