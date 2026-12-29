//! Which generated lines each action became.
use super::*;

/// Each action's path with the text of the line it stops on.
fn stops(json: &str) -> Vec<(String, String)> {
    let script = VisualScript::parse(json).unwrap();
    let (text, lines) = script.compile_with_lines().unwrap();
    assert_eq!(
        text,
        script.compile().unwrap(),
        "the map is beside the text"
    );
    let text: Vec<&str> = text.lines().collect();
    lines
        .iter()
        .map(|action| {
            assert!(action.first <= action.stop && action.stop <= action.last);
            assert!(!matches!(
                text[action.stop as usize - 1].trim(),
                "do" | "end" | "while true do" | "if true then"
            ));
            (
                action.path.clone(),
                text[action.stop as usize - 1].trim().to_owned(),
            )
        })
        .collect()
}

#[test]
fn actions_are_found_in_functions_listeners_and_a_shared_callback() {
    let found = stops(
        r#"{ "variables": [{ "name": "aim", "value": [0, 0, 0] }],
        "functions": [
            { "name": "one", "inputs": [], "actions": [{ "do": "log", "message": "f0" }] },
            { "name": "two", "inputs": [], "actions": [{ "do": "log", "message": "f1" }] }],
        "events": [
            { "on": "start", "actions": [{ "do": "log", "message": "e0" }] },
            { "on": "update", "actions": [{ "do": "set", "var": "aim", "value": [1, 2, 3] }] },
            { "on": "event", "name": "go", "actions": [{ "do": "log", "message": "e2" }] },
            { "on": "button_pressed", "action": "jump", "actions": [
                { "do": "wait", "seconds": 1 }, { "do": "log", "message": "e3" }] },
            { "on": "event", "name": "stop", "actions": [{ "do": "log", "message": "e4" }] },
            { "on": "start", "actions": [{ "do": "log", "message": "e5" }] }] }"#,
    );
    let mut found: Vec<(&str, &str)> = found
        .iter()
        .map(|(path, line)| (path.as_str(), line.as_str()))
        .collect();
    found.sort_unstable();
    assert_eq!(
        found,
        [
            ("events[0].actions[0]", "host.log(text(\"e0\"))"),
            ("events[1].actions[0]", "local d = { 1.0, 2.0, 3.0 }"),
            ("events[2].actions[0]", "host.log(text(\"e2\"))"),
            ("events[3].actions[0]", "host.wait(1.0)"),
            ("events[3].actions[1]", "host.log(text(\"e3\"))"),
            ("events[4].actions[0]", "host.log(text(\"e4\"))"),
            ("events[5].actions[0]", "host.log(text(\"e5\"))"),
            ("functions[0].actions[0]", "host.log(text(\"f0\"))"),
            ("functions[1].actions[0]", "host.log(text(\"f1\"))"),
        ]
    );
}

#[test]
fn a_line_belongs_to_the_innermost_action() {
    let json = r#"{ "events": [{ "on": "start", "actions": [
        { "do": "if", "condition": true, "then": [
            { "do": "while", "condition": true, "actions": [{ "do": "log", "message": "in" }] }],
          "else": [{ "do": "destroy" }] },
        { "do": "log", "message": "after" }] }] }"#;
    let (text, lines) = VisualScript::parse(json)
        .unwrap()
        .compile_with_lines()
        .unwrap();
    let at = |needle: &str| {
        let line = text.lines().position(|line| line.contains(needle)).unwrap() as u32 + 1;
        lines.at_line(line).map(|action| action.path.as_str())
    };
    assert_eq!(at("while true do"), Some("events[0].actions[0].then[0]"));
    assert_eq!(
        at("text(\"in\")"),
        Some("events[0].actions[0].then[0].actions[0]")
    );
    assert_eq!(at("host.destroy(o)"), Some("events[0].actions[0].else[0]"));
    assert_eq!(at("text(\"after\")"), Some("events[0].actions[1]"));
    assert_eq!(at("local v = state(properties)"), None);
    // Neither an If nor a While that is always true has a line of its own.
    let stop = |path: &str| lines.path(path).unwrap().stop;
    assert_eq!(
        stop("events[0].actions[0]"),
        stop("events[0].actions[0].then[0]")
    );
    assert_eq!(
        lines.stops().len(),
        lines.iter().count() - 1,
        "a shared line is listed once"
    );
    assert!(lines.path("events[9].actions[0]").is_none());
}

/// Every action's example, alone and inside a branch, has a line to stop on.
#[test]
fn every_action_has_a_line_to_stop_on() {
    for spec in ACTIONS {
        let node = spec.example;
        let condition = r#"{ "left": 1, "op": "<", "right": 2 }"#;
        let json = format!(
            r#"{{ "variables": {EXAMPLE_VARIABLES},
            "functions": [{{ "name": "show_presses", "inputs": [{{ "name": "count", "type": "number" }}], "actions": [] }}],
            "events": [{{ "on": "trigger_enter", "actions": [
                {{ "do": "if", "condition": {condition}, "then": [{node}] }}, {node}] }}] }}"#
        );
        let found = stops(&json);
        assert!(found.len() >= 3, "{json}");
    }
}
