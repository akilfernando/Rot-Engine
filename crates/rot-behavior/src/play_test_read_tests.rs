//! What a play test reads of its game, and what it checks.
use rot_assets::runtime_fields::RUNTIME_FIELDS;
use rot_scene::component_scene::ComponentScene;
use rot_scene::game_variables::{GameValue, GameVariable, GameVariableType};
use rot_scene::localization::StringTable;
use serde_json::{json, Value};

use super::tests::{message, run_at};
use super::*;
use crate::visual_script_runtime_fields_tests::{clip, scene as field_scene, CLIP};

fn object(id: &str, name: &str, parent: Option<&str>, at: [f32; 3], components: Value) -> Value {
    json!({"id": id, "name": name, "enabled": true, "parent": parent,
        "transform": {"translation": at, "rotation": [0, 0, 0], "scale": [1, 1, 1]},
        "components": components})
}

/// A room: the door opens at tick 5, when its lamp brightens, the sign
/// changes, the guard goes and a second one is switched off.
const ROOM: &str = r#"return {on_update = function(transform, _, _, host)
    if host.frame() ~= 5 then return end
    transform.translation[2] = 2
    host.find("lamp"):component("Light"):set_intensity(3)
    host.find("sign"):component("UiText"):set_text("Open")
    host.vars.set("doors", 1)
    host.destroy(host.find("guard"))
    host.find("dog"):set_enabled(false)
end}"#;

/// Adds one to its state each tick.
const COUNTER: &str = r#"return {update = function(transform, _, _, host)
    return {transform = transform, state = {count = host.state("count") + 1}}
end}"#;

fn room() -> PlayTestStart {
    let counter = |id: &str| {
        json!({"id": id, "enabled": true, "type": "script", "binding": {
            "source_id": "counter", "object_id": "clock",
            "enabled": true, "properties": {},
            "state_defaults": {"count": {"type": "number", "value": 4}}}})
    };
    let text = |id: &str, fields: Value| {
        let mut text = json!({"id": id, "enabled": true, "type": "ui_text"});
        text.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        json!([{"id": format!("{id}-rect"), "enabled": true, "type": "ui_rect"}, text])
    };
    let mut canvas = object(
        "canvas",
        "Canvas",
        None,
        [0.0; 3],
        json!([{"id": "canvas-c", "enabled": true, "type": "ui_canvas"}]),
    );
    // A Canvas that is off still says what its Texts hold.
    let mut off = canvas.clone();
    canvas["name"] = json!("Screen");
    off["id"] = json!("menu");
    off["enabled"] = json!(false);
    off["components"][0]["id"] = json!("menu-c");
    let objects = json!([
        object("house", "House", None, [10.0, 0.0, 0.0], json!([])),
        object("door", "Door", Some("house"), [1.0, 0.0, 0.0], json!([])),
        object(
            "lamp",
            "Lamp",
            None,
            [0.0; 3],
            json!([{"id": "lamp-c", "enabled": true,
            "type": "light", "color": [1, 0.5, 0], "intensity": 1,
            "kind": {"type": "point", "range": 5}}])
        ),
        object("guard", "Guard", None, [0.0; 3], json!([])),
        object("dog", "Dog", None, [0.0; 3], json!([])),
        object("coin-1", "Coin", None, [0.0; 3], json!([])),
        object("coin-2", "Coin", None, [7.0, 0.0, 0.0], json!([])),
        object(
            "clock",
            "Clock",
            None,
            [0.0; 3],
            json!([counter("clock-c")])
        ),
        canvas,
        object(
            "sign",
            "Sign",
            Some("canvas"),
            [0.0; 3],
            text("sign-c", json!({"text": "Shut"}))
        ),
        object(
            "play",
            "Play",
            Some("canvas"),
            [0.0; 3],
            text("play-c", json!({"text": "Go", "key": "menu.play"}))
        ),
        off,
        object(
            "quit",
            "Quit",
            Some("menu"),
            [0.0; 3],
            text("quit-c", json!({"text": "Go", "key": "menu.quit"}))
        ),
    ]);
    let file = json!({"format": "rot-scene", "format_version": 23, "scene": {
        "id": "room", "objects": objects,
        "sources": {"counter": {"language_id": "lua54", "host_api_version": 4, "text": COUNTER}}}});
    let mut scene = ComponentScene::read_json(file.to_string().as_bytes()).unwrap();
    crate::lua_component_tests::attach_file_script(
        &mut scene,
        "door",
        "door-c",
        "door-file",
        "Assets/Door.lua",
        ROOM,
        Default::default(),
    );
    let strings = StringTable::parse("key,English\nmenu.play,Play now\nmenu.quit,Leave\n").unwrap();
    let variable = |name: &str, ty, default| GameVariable {
        name: name.into(),
        ty,
        default,
    };
    PlayTestStart {
        scene: Arc::new(scene),
        assets: PlayTestAssets::default(),
        session: SceneSession::new(
            vec![("room.scene.json".into(), "room".into())],
            "room.scene.json".into(),
        )
        .with_string_table(Arc::new(strings))
        .with_game_variables(&[
            variable("doors", GameVariableType::Number, GameValue::Number(0.0)),
            variable(
                "hero",
                GameVariableType::Text,
                GameValue::Text("Ada".into()),
            ),
        ]),
        addressed: None,
        start_button: None,
        tick_nanos: 16_666_667,
    }
}

#[test]
fn a_test_reads_the_game_before_and_after_it_changes() {
    let report = run_at(
        &room(),
        r#"
        local door, lamp, sign = t:object("Door"), t:object("Lamp"), t:object("Sign")
        t:expect_equal(door.id, "door")
        t:expect_equal(door.name, "Door")
        t:expect_near(door.position, {11, 0, 0}, 1e-6, "in the world, not in the house")
        t:expect_equal(lamp:get("Light", "intensity"), 1)
        t:expect_equal(lamp:get("Light", "kind.range"), 5)
        t:expect_near(lamp:get("Light", "color"), {1, 0.5, 0}, 0.001)
        t:expect_equal(lamp:get("Light", "width"), nil, "a point light has none")
        t:expect_equal(door:get("Light", "intensity"), nil)
        t:expect_equal(sign.text, "Shut")
        t:expect_equal(t:object("Play").text, "Play now", "the language's own text")
        t:expect_equal(t:object("Quit").text, "Leave", "on a Canvas that is off")
        t:expect_equal(door.text, nil)
        t:expect(t:object("Dog").enabled)
        t:expect_equal(t:count("Guard"), 1)
        t:expect_equal(t:count("Coin"), 2)
        t:expect_equal(t:count("Cat"), 0)
        t:expect_equal(t:object("Cat"), nil)
        t:expect_equal(t:object_by_id("coin-2").position[1], 7)
        t:expect_equal(t:object_by_id("Coin"), nil)
        t:expect_equal(t:variable("doors"), 0)
        t:expect_equal(t:variable("hero"), "Ada")
        t:expect_equal(t:scene(), "room.scene.json")
        t:expect_equal(t:object("Clock"):state("count"), 4)

        t:expect_equal(t:wait_until(function() return door.position[2] > 1 and t:tick() end, 1), 5)
        t:expect_near(door.position, {11, 2, 0}, 1e-6)
        t:expect_equal(lamp:get("Light", "intensity"), 3)
        t:expect_equal(sign.text, "Open")
        t:expect_equal(t:variable("doors"), 1)
        t:expect_equal(t:object("Clock"):state("count"), 9)
        t:expect_equal(t:object("Guard"), nil)
        t:expect_equal(t:count("Guard"), 0)
        t:expect_equal(t:object("Dog").enabled, false)
        t:expect(door == t:object("Door") and door ~= lamp)
        t:expect_equal(door, t:object_by_id("door"))
        "#,
    );
    assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");
    assert_eq!(report.tick, 5);
}

/// Reading must not change what the game does: a run that reads everything
/// each tick ends as one that reads nothing.
#[test]
fn reading_leaves_the_game_alone() {
    let start = room();
    let silent = run_at(
        &start,
        "t:wait_ticks(20)\nprint(t:object('Clock'):state('count'), t:object('Door').position[2])",
    );
    let reading = run_at(
        &start,
        "for _ = 1, 20 do
            local _ = t:object('Lamp'):get('Light', 'color'), t:object('Sign').text, t:count('Coin')
            t:wait_ticks(1)
        end
        print(t:object('Clock'):state('count'), t:object('Door').position[2])",
    );
    assert_eq!(silent.status, PlayTestStatus::Passed, "{silent:?}");
    assert_eq!(reading, silent);
}

#[test]
fn reads_that_cannot_be_right_name_the_line_and_what_there_is() {
    let start = room();
    for (body, expected) in [
        (
            "t:object('Coin')",
            "2 objects are named \"Coin\"; pick one with t:object_by_id: \"coin-1\", \"coin-2\"",
        ),
        ("t:object(3)", "t:object needs the name of an object"),
        ("t.count('Coin')", "write t:count(...) with a colon"),
        (
            "t:variable('gold')",
            "Game Variable \"gold\" does not exist",
        ),
        (
            "t:object('Lamp'):get('Lamp', 'intensity')",
            "cannot read a component \"Lamp\"; it can read Light, LensFlare",
        ),
        (
            "t:object('Lamp'):get('Light', 'shine')",
            "Light has no field \"shine\" a test can read; it has color, enabled, intensity",
        ),
        (
            "t:object('Lamp'):get('Light')",
            "object:get needs a component and a field",
        ),
        (
            "t:object('Clock'):state('hour')",
            "no state field \"hour\"; this object has count",
        ),
        (
            "t:object('Lamp'):state('hour')",
            "no script on this object has state fields",
        ),
        (
            "local _ = t:object('Lamp').postion",
            "an object has no postion; it has id, name, position",
        ),
        (
            "t:object('Lamp').enabled = false",
            "cannot change an object",
        ),
        (
            "t:expect_equal(1)",
            "needs the actual and the expected value",
        ),
        ("t:expect()", "t:expect needs a value"),
        ("t:expect_near(1, 1)", "and a tolerance"),
        ("t:expect_near(1, 1, -1)", "a tolerance of 0 or more"),
        (
            "t:expect_near(1, 'one', 1)",
            "compares numbers or lists of numbers",
        ),
        ("t:expect(true, 5)", "takes a text as its last value"),
    ] {
        let report = run_at(&start, &format!("\n{body}"));
        assert_eq!(
            report.status,
            PlayTestStatus::ScriptError,
            "{body}: {report:?}"
        );
        assert_eq!(report.line, Some(3), "{body}: {report:?}");
        assert!(message(&report).contains(expected), "{body}: {report:?}");
    }
}

#[test]
fn an_object_removed_while_held_says_so() {
    let report = run_at(
        &room(),
        "local guard = t:object('Guard')\nt:wait_ticks(4)\nt:expect(guard.enabled)\nt:wait_ticks(1)\nt:expect(guard.enabled)",
    );
    assert_eq!((report.tick, report.line), (5, Some(6)), "{report:?}");
    assert_eq!(message(&report), "\"Guard\" is no longer in the scene");
}

#[test]
fn a_check_that_is_not_true_names_both_values_and_ends_only_its_test() {
    let start = room();
    for (body, expected, actual) in [
        ("t:expect(false, 'why')", "true", "false"),
        ("t:expect(nil, 'why')", "true", "nil"),
        ("t:expect_equal(2, 3, 'why')", "3", "2"),
        ("t:expect_equal('2', 2, 'why')", "2", "\"2\""),
        ("t:expect_equal(0/0, 1, 'why')", "1", "NaN"),
        (
            "t:expect_equal({1, a = {2}}, {1, a = {3}}, 'why')",
            "{1, a = {3}}",
            "{1, a = {2}}",
        ),
        ("t:expect_equal({1}, {1, 2}, 'why')", "{1, 2}", "{1}"),
        ("t:expect_equal({1, 2}, {1}, 'why')", "{1}", "{1, 2}"),
        (
            "t:expect_equal(t:object('Dog'), t:object('Door'), 'why')",
            "object \"Door\"",
            "object \"Dog\"",
        ),
        ("t:expect_near(1.5, 1, 0.25, 'why')", "1 within 0.25", "1.5"),
        ("t:expect_near(nil, 1, 0.25, 'why')", "1 within 0.25", "nil"),
        ("t:expect_near(0/0, 1, 0.25, 'why')", "1 within 0.25", "NaN"),
        (
            "t:expect_near({1, 2}, {1, 3}, 0.5, 'why')",
            "{1, 3} within 0.5",
            "{1, 2}",
        ),
        ("t:expect_near({1}, 1, 0.5, 'why')", "1 within 0.5", "{1}"),
        (
            "t:expect_near({1}, {1, 2}, 0.5, 'why')",
            "{1, 2} within 0.5",
            "{1}",
        ),
    ] {
        let report = run_at(
            &start,
            &format!("t:wait_ticks(2)\n{body}\nerror('went on')"),
        );
        assert_eq!(report.status, PlayTestStatus::Failed, "{body}: {report:?}");
        assert_eq!((report.tick, report.line), (2, Some(3)), "{body}");
        assert_eq!(report.expected.as_deref(), Some(expected), "{body}");
        assert_eq!(report.actual.as_deref(), Some(actual), "{body}");
        assert_eq!(
            message(&report),
            format!("why: expected {expected}, got {actual}")
        );
    }
    for body in [
        "t:expect(0) t:expect('')",
        "t:expect_equal(1, 1.0)",
        "t:expect_equal(9007199254740992, 9007199254740992.0)",
        "t:expect_equal({1, {b = 2}}, {1, {b = 2}})",
        "t:expect_equal({}, {})",
        "t:expect_near(1.25, 1, 0.25)",
        "t:expect_near({1, 2}, {1.1, 2}, 0.2)",
    ] {
        let report = run_at(&start, body);
        assert_eq!(report.status, PlayTestStatus::Passed, "{body}: {report:?}");
    }
    // Neighbours that are the same number once they are rounded to a float.
    let (a, b) = ("9007199254740992", "9007199254740993");
    for body in [
        format!("t:expect_equal({a}, {b})"),
        format!("t:expect_equal({{x = {a}}}, {{x = {b}}})"),
        format!("t:expect_equal({b}, {a}.0)"),
    ] {
        let report = run_at(&start, &body);
        assert_eq!(report.status, PlayTestStatus::Failed, "{body}: {report:?}");
    }
    // Without a text the values stand alone, and pcall holds nothing back.
    let report = run_at(
        &start,
        "pcall(function() t:expect_equal(1, 2) end)\nt:wait_ticks(1)",
    );
    assert_eq!((message(&report), report.tick), ("expected 2, got 1", 0));
    // A table that holds itself ends the comparison, not the editor.
    let report = run_at(
        &start,
        "local a, b = {}, {}\nfor i = 1, 9 do a[i] = a b[i] = b end\nt:expect_equal(a, b)",
    );
    assert!(
        message(&report).contains("this large or deep"),
        "{report:?}"
    );
}

#[test]
fn a_message_shows_tables_that_hold_themselves_and_very_wide_ones() {
    let start = room();
    for (table, shown) in [
        ("local a = {}\na[a] = 1", "{[{...}] = 1}"),
        (
            "local a = {}\na[a] = a",
            "{[{...}] = {[{...}] = {[{...}] = {...}}}}",
        ),
        ("local a = {}\na.b = a", "{b = {b = {b = {...}}}}"),
        ("local a = {[true] = 2, x = {1}}", "{[true] = 2, x = {1}}"),
    ] {
        let report = run_at(&start, &format!("{table}\nt:expect_equal(a, 5)"));
        assert_eq!(report.status, PlayTestStatus::Failed, "{report:?}");
        assert_eq!(report.actual.as_deref(), Some(shown), "{table}");
    }
    // Thousands of paths lead through this one; the text is cut off early.
    let wide =
        "local a = {}\nfor i = 1, 1000 do a['k' .. i] = a a[{}] = a end\nt:expect_equal(a, 5)";
    let shown = run_at(&start, wide).actual.unwrap();
    assert!(shown.starts_with("{") && shown.len() < 300, "{shown}");
}

#[test]
fn a_test_reads_every_field_a_game_can() {
    let mut problems = Vec::new();
    for entry in RUNTIME_FIELDS {
        let mut start = room();
        start.scene = Arc::new(field_scene(entry));
        start.assets.clips = [(CLIP.to_owned(), clip())].into();
        for (component, field) in [
            (entry.lua_kind, entry.read),
            (entry.component_title, entry.field),
        ] {
            let body = format!(
                "t:wait_ticks(1) print(type(t:object('subject'):get('{component}', '{field}')))"
            );
            let report = run_at(&start, &body);
            use rot_assets::runtime_fields::ValueKind;
            let expected = match entry.kind {
                ValueKind::Number | ValueKind::Whole => "number",
                ValueKind::Toggle => "boolean",
                ValueKind::Color => "table",
                ValueKind::Text => "string",
            };
            if report.output != [expected] {
                problems.push(format!("{component} {field}: {report:?}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
