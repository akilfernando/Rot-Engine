use super::*;

/// The function the `run_function` example runs.
const EXAMPLE_FUNCTIONS: &str = r#"[{ "name": "show_presses", "inputs": [{ "name": "count", "type": "number" }],
    "actions": [{ "do": "log", "message": { "input": "count" } }] }]"#;

fn with_example_variables(events: &str) -> String {
    format!(
        r#"{{ "variables": {EXAMPLE_VARIABLES}, "functions": {EXAMPLE_FUNCTIONS}, "events": [{events}] }}"#
    )
}

fn failure(json: &str) -> String {
    compile(json).unwrap_err().to_string()
}

#[test]
fn spinner_compiles_to_the_documented_lua_shape() {
    let lua = compile(
        r#"{ "variables": [{ "name": "speed", "value": 90 }, { "name": "offset", "value": [0, 1, 0] }],
             "events": [{ "on": "update", "actions": [{ "do": "rotate", "by": [0, { "var": "speed" }, 0] }] }] }"#,
    )
    .unwrap();
    assert!(lua.starts_with("-- Generated from a .vscript file. Edit the .vscript file.\n"));
    assert!(lua.contains(
        "    properties = {\n        speed = 90.0,\n        offset = { 0.0, 1.0, 0.0 },\n    },\n"
    ));
    assert!(lua.contains("        vars.offset = { properties.offset[1], properties.offset[2], properties.offset[3] }\n"));
    assert!(lua.contains("    on_update = function(transform, properties, dt, host)\n"));
    assert!(lua.contains("        -- events[0].actions[0]\n"));
    assert!(lua.contains("local d = { 0.0, v.speed, 0.0 }"));
    assert!(lua
        .contains("t.rotation[2] = wrap(t.rotation[2] + d[2] * 0.017453292519943295 * host.dt())"));
    assert!(!lua.contains("on_start"));
}

#[test]
fn compile_is_deterministic_and_escapes_text() {
    let json = r#"{ "events": [{ "on": "start", "actions": [{ "do": "log", "message": "a \"quoted\"\nline\\ -- not a comment" }, { "do": "move", "by": [-1, 0, 0], "per_second": false }] }] }"#;
    let first = compile(json).unwrap();
    assert_eq!(first, compile(json).unwrap());
    assert!(first.contains(r#"host.log(text("a \"quoted\"\010line\\ -- not a comment"))"#));
    assert!(first.contains("local d = { (-1.0), 0.0, 0.0 }"));
    assert!(first.contains("t.translation[1] = t.translation[1] + d[1]\n"));
}

#[test]
fn waits_run_as_a_coroutine_with_object_handles() {
    let lua = compile(
        r#"{ "events": [{ "on": "start", "actions": [
            { "do": "wait", "seconds": 0.5 },
            { "do": "if", "condition": true, "then": [{ "do": "move", "by": [1, 0, 0] }] }
        ] }] }"#,
    )
    .unwrap();
    assert!(lua.contains("        host.start_coroutine(function()\n"));
    assert!(lua.contains("host.wait(0.5)"));
    assert!(lua.contains("local o = host.self"));
    assert!(lua.contains("place(o, host, t)"));
}

#[test]
fn tagged_actions_are_scoped_and_discover_waits_in_nested_bodies() {
    let source = r#"{ "events": [{ "on": "start", "actions": [
        { "do": "for_each_tagged", "tag": "gate", "actions": [
            { "do": "if", "condition": true, "then": [
                { "do": "wait", "seconds": 0.25 },
                { "do": "destroy", "target": "$current" }
            ] }
        ] }
    ] }] }"#;
    let lua = compile(source).unwrap();
    assert_eq!(lua.matches("host.find_all_with_tag").count(), 1);
    assert!(lua.contains("host.start_coroutine"));
    assert!(lua.contains("(current.id and current)"));
    let wrong_type = source.replace(r#""tag": "gate""#, r#""tag": 123"#);
    assert!(failure(&wrong_type).starts_with("events[0].actions[0].tag:"));
    let out_of_scope = r#"{ "events": [{ "on": "start", "actions": [
        { "do": "for_each_tagged", "tag": "gate", "actions": [] },
        { "do": "destroy", "target": "$current" }
    ] }] }"#;
    assert!(failure(out_of_scope).starts_with("events[0].actions[1].target:"));
    let reserved = r#"{ "variables": [{ "name": "$current", "type": "object" }], "events": [] }"#;
    assert!(failure(reserved).starts_with("variables[0].name:"));
}

#[test]
fn listeners_register_before_start_actions() {
    let lua = compile(
        r#"{ "events": [
            { "on": "start", "actions": [{ "do": "emit", "event": "open" }] },
            { "on": "event", "name": "open", "actions": [{ "do": "log", "message": 1 }] },
            { "on": "animation_event", "name": "step", "actions": [{ "do": "log", "message": 2 }] }
        ] }"#,
    )
    .unwrap();
    let listen = lua
        .find("host.on(\"open\", function(payload, host)")
        .unwrap();
    let emit = lua.find("host.emit(\"open\")").unwrap();
    assert!(listen < emit);
    assert!(lua.contains("if event_name == \"step\" then"));
}

#[test]
fn malformed_files_name_the_key() {
    let cases = [
        (
            r#"{ "events": [{ "on": "update", "actions": [{ "do": "move", "byy": [1, 0, 0] }] }] }"#,
            "events[0].actions[0].byy: unknown key",
        ),
        (r#"{ "events": [], "extra": 1 }"#, "file.extra: unknown key"),
        (
            r#"{ "events": [{ "on": "tick", "actions": [] }] }"#,
            "events[0].on: unknown event \"tick\"",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "fly" }] }] }"#,
            "events[0].actions[0].do: unknown action \"fly\"",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "move" }] }] }"#,
            "events[0].actions[0]: do \"move\" needs \"by\"",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "add", "var": "missing", "value": 1 }] }] }"#,
            "events[0].actions[0].var: no variable named \"missing\"",
        ),
        (
            r#"{ "variables": [{ "name": "on", "value": true }], "events": [{ "on": "start", "actions": [{ "do": "add", "var": "on", "value": 1 }] }] }"#,
            "events[0].actions[0].var: \"on\" is a Boolean",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "destroy", "target": "other" }] }] }"#,
            "events[0].actions[0].target: \"other\" exists only",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "if", "condition": { "left": 1, "op": "<", "right": "a" }, "then": [] }] }] }"#,
            "events[0].actions[0].condition: compares a number with text",
        ),
        (
            r#"{ "variables": [{ "name": "end", "value": 1 }], "events": [] }"#,
            "variables[0].name: \"end\" is not a valid name",
        ),
        (
            r#"{ "variables": [{ "name": "a", "value": "object" }], "events": [] }"#,
            "variables[0].value: the text \"object\" is reserved",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "wait", "seconds": [1, 2] }] }] }"#,
            "events[0].actions[0].seconds: a vector is [x, y, z]",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "if", "condition": true, "then": [{ "do": "log" }] }] }] }"#,
            "events[0].actions[0].then[0]: do \"log\" needs \"message\"",
        ),
        ("{ not json", "not valid JSON"),
        (r#"{ "variables": [] }"#, "file: needs an \"events\" list"),
    ];
    for (json, expected) in cases {
        let message = failure(json);
        assert!(message.starts_with(expected), "{json}\n{message}");
    }
    assert_eq!(
        script_text("Assets/Door.vscript", br#"{ "events": [], "x": 0 }"#)
            .unwrap_err()
            .to_string(),
        failure(r#"{ "events": [], "x": 0 }"#)
    );
    assert!(script_text("Assets/a.vscript", &[0xff]).is_err());
}

#[test]
fn script_text_is_the_file_for_lua_and_the_compiled_lua_for_visual_scripts() {
    assert_eq!(
        script_text("Assets/a.lua", b"return {}").unwrap(),
        "return {}"
    );
    let json = br#"{ "events": [] }"#;
    let compiled = script_text("Assets/a.vscript", json).unwrap();
    assert_eq!(compiled, compile(r#"{ "events": [] }"#).unwrap());
    // A file with no events still returns a callback, as a Script requires.
    assert!(compiled.contains("on_start = function"));
}

#[test]
fn every_table_entry_compiles_and_is_documented_with_all_its_keys() {
    let reference = reference_markdown();
    for spec in EVENTS {
        let lua = compile(&with_example_variables(spec.example))
            .unwrap_or_else(|failure| panic!("{}: {failure}", spec.name));
        assert!(lua.contains("local v = state(properties)"));
        for field in spec.fields {
            assert!(
                spec.example.contains(&format!("\"{}\"", field.key)),
                "{} {}",
                spec.name,
                field.key
            );
        }
        assert!(reference.contains(spec.example));
    }
    for spec in ACTIONS {
        let event = if spec.example.contains("\"other\"") {
            "trigger_enter"
        } else {
            "start"
        };
        let events = format!(r#"{{ "on": "{event}", "actions": [{}] }}"#, spec.example);
        compile(&with_example_variables(&events))
            .unwrap_or_else(|failure| panic!("{}: {failure}", spec.name));
        for field in spec.fields {
            assert!(
                spec.example.contains(&format!("\"{}\"", field.key)),
                "{} {}",
                spec.name,
                field.key
            );
        }
        assert!(reference.contains(&format!("`do: {}`", spec.name)));
        assert!(reference.contains(spec.example));
    }
}

/// `to_json(parse(x))` compiles to the same Lua as `x`, parses to the same
/// model, and writing it again gives the same text.
fn assert_round_trip(json: &str) {
    let script = VisualScript::parse(json).unwrap_or_else(|failure| panic!("{json}\n{failure}"));
    let written = script.to_json();
    assert_eq!(
        compile(&written).unwrap(),
        compile(json).unwrap(),
        "{json}\n{written}"
    );
    let again = VisualScript::parse(&written).unwrap();
    assert_eq!(again, script, "{written}");
    assert_eq!(again.to_json(), written);
    assert_eq!(script.compile().unwrap(), compile(json).unwrap());
}

#[test]
fn every_table_example_and_sample_round_trips_through_the_model() {
    for spec in EVENTS {
        assert_round_trip(&with_example_variables(spec.example));
    }
    for spec in ACTIONS {
        let event = if spec.example.contains("\"other\"") {
            "trigger_enter"
        } else {
            "start"
        };
        assert_round_trip(&with_example_variables(&format!(
            r#"{{ "on": "{event}", "actions": [{}] }}"#,
            spec.example
        )));
    }
    let samples = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/content/visual-script/Assets"
    );
    for name in ["Gate.vscript", "Spinner.vscript"] {
        let json = std::fs::read_to_string(format!("{samples}/{name}")).unwrap();
        assert_round_trip(&json);
    }
    assert_round_trip(include_str!(
        "../../../examples/content/shutter-puzzle/Assets/Shutters.vscript"
    ));
    // Values of every shape, nesting, and numbers that are not whole.
    assert_round_trip(
        r#"{ "variables": [{ "name": "on", "value": true }, { "name": "label", "value": "a \"b\"\n" },
              { "name": "lift", "value": [0, -2.5, 1e-3] }],
             "events": [{ "on": "update", "actions": [
               { "do": "if", "condition": { "get": "button", "name": "Jump" },
                 "then": [{ "do": "if", "condition": { "left": { "get": "axis", "name": "Move" }, "op": "!=", "right": 0.25 },
                            "then": [{ "do": "move", "by": [{ "get": "dt" }, { "get": "time" }, 0], "per_second": { "var": "on" } }] }],
                 "else": [{ "do": "log", "message": { "var": "label" } }] }
             ] }] }"#,
    );
}

#[test]
fn to_json_is_stable_readable_text() {
    let json = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/content/visual-script/Assets/Gate.vscript"
    ))
    .unwrap();
    let written = VisualScript::parse(&json).unwrap().to_json();
    assert_eq!(
        written,
        r#"{
  "variables": [
    { "name": "delay", "value": 1 },
    { "name": "lift", "value": [0, 2.5, 0] },
    { "name": "lamp", "type": "object" }
  ],
  "events": [
    {
      "on": "start",
      "actions": [
        { "do": "log", "message": "The gate opens soon" },
        { "do": "wait", "seconds": { "var": "delay" } },
        { "do": "move", "by": { "var": "lift" }, "per_second": false },
        { "do": "set_enabled", "value": false, "target": "lamp" },
        { "do": "emit", "event": "gate_open" }
      ]
    },
    {
      "on": "event",
      "name": "gate_open",
      "actions": [
        { "do": "log", "message": "Gate open" }
      ]
    }
  ]
}
"#
    );
    // A nested list opens over several lines; an empty one stays `[]`.
    let mut script = VisualScript::default();
    let mut start = Node::new(event_spec("start").unwrap());
    let branch = Node::new(action_spec("if").unwrap());
    start.args[0] = Some(Arg::Actions(vec![branch]));
    script.events.push(start);
    assert_eq!(
        script.to_json(),
        r#"{
  "events": [
    {
      "on": "start",
      "actions": [
        {
          "do": "if",
          "condition": { "left": 0, "op": "==", "right": 0 },
          "then": []
        }
      ]
    }
  ]
}
"#
    );
    assert!(script.compile().is_ok());
}

#[test]
fn new_nodes_fill_required_keys_and_name_what_is_missing() {
    for spec in EVENTS.iter().chain(ACTIONS) {
        let node = Node::new(spec);
        for (field, arg) in spec.fields.iter().zip(&node.args) {
            assert_eq!(arg.is_some(), field.required, "{} {}", spec.name, field.key);
        }
    }
    // A new Set Variable names no variable yet; the compiler says so.
    let mut script = VisualScript::default();
    let mut start = Node::new(event_spec("start").unwrap());
    start.args[0] = Some(Arg::Actions(vec![Node::new(action_spec("set").unwrap())]));
    script.events.push(start);
    let message = script.compile().unwrap_err().to_string();
    assert!(
        message.starts_with("events[0].actions[0].var: no variable named \"\""),
        "{message}"
    );
    // A Boolean variable may decide whether a move is per second.
    let lua = compile(
        r#"{ "variables": [{ "name": "smooth", "value": true }],
             "events": [{ "on": "update", "actions": [{ "do": "move", "by": [1, 0, 0], "per_second": { "var": "smooth" } }] }] }"#,
    )
    .unwrap();
    assert!(
        lua.contains("t.translation[1] = t.translation[1] + d[1] * (v.smooth and host.dt() or 1)")
    );
    assert!(failure(
        r#"{ "events": [{ "on": "update", "actions": [{ "do": "move", "by": [1, 0, 0], "per_second": 1 }] }] }"#
    )
    .starts_with("events[0].actions[0].per_second: expected a Boolean, found a number"));
}

#[test]
fn guarded_source_save_preserves_another_editors_bytes() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir(root.join("Assets")).unwrap();
    let source = "Assets/Door.vscript";
    let first = "{\r\n  \"events\": []\r\n}\r\n";
    let second = r#"{"events":[]}"#;
    std::fs::write(root.join(source), first).unwrap();
    let first_digest = source_digest(first);
    replace_project_visual_script(root, source, &first_digest, second).unwrap();
    // Formatting alone is a real edit. A draft based on the first bytes must survive a conflict.
    let stale = replace_project_visual_script(root, source, &first_digest, first).unwrap_err();
    assert_eq!(stale.to_string(), SOURCE_CHANGED);
    assert_eq!(read_project_visual_script(root, source).unwrap(), second);
    assert!(replace_project_visual_script(root, source, &source_digest(second), "{").is_err());
    assert_eq!(read_project_visual_script(root, source).unwrap(), second);
}

#[test]
fn project_visual_script_writes_only_text_that_compiles() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir(root.join("Assets")).unwrap();
    let source = "Assets/Door.vscript";
    std::fs::write(root.join(source), r#"{ "events": [] }"#).unwrap();
    assert_eq!(
        read_project_visual_script(root, source).unwrap(),
        r#"{ "events": [] }"#
    );
    let text = r#"{ "events": [{ "on": "start", "actions": [] }] }"#;
    write_project_visual_script(root, source, text).unwrap();
    assert_eq!(std::fs::read_to_string(root.join(source)).unwrap(), text);
    assert!(write_project_visual_script(root, source, r#"{ "events": 1 }"#).is_err());
    assert_eq!(std::fs::read_to_string(root.join(source)).unwrap(), text);
    for outside in [
        "Door.vscript",
        "Assets/Door.lua",
        "Assets/.hidden/Door.vscript",
    ] {
        assert!(
            write_project_visual_script(root, outside, text).is_err(),
            "{outside}"
        );
    }
}

#[test]
fn reference_document_matches_the_table() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/VISUAL-SCRIPT.md");
    let expected = reference_markdown();
    if std::env::var_os("ROT_BLESS").is_some() {
        std::fs::write(path, &expected).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        expected,
        "docs/VISUAL-SCRIPT.md is generated; run with ROT_BLESS=1 to update it"
    ); // The creator guide lists the same fields between its markers.
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/guide/visual-scripts.md"
    );
    let guide = std::fs::read_to_string(path).unwrap();
    let start = "<!-- runtime fields: generated by reference_document_matches_the_table -->\n";
    let end = "<!-- end runtime fields -->";
    let (before, rest) = guide.split_once(start).expect("the guide's start marker");
    let (_, after) = rest.split_once(end).expect("the guide's end marker");
    let expected = format!("{before}{start}\n{}\n{end}{after}", guide_fields_markdown());
    if std::env::var_os("ROT_BLESS").is_some() {
        std::fs::write(path, &expected).unwrap();
    }
    assert_eq!(
        guide, expected,
        "the field table in docs/guide/visual-scripts.md is generated; run with ROT_BLESS=1"
    );
}

#[test]
fn project_visual_script_is_a_script_whose_text_is_the_compiled_lua() {
    use crate::{AssetKind, AssetStatus, AssetStore};
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir(root.join("Assets")).unwrap();
    let door = root.join("Assets/Door.vscript");
    let json =
        r#"{ "events": [{ "on": "update", "actions": [{ "do": "rotate", "by": [0, 90, 0] }] }] }"#;
    std::fs::write(&door, json).unwrap();
    assert!(crate::watched_project_source("Door.vscript").is_some());
    let (store, errors) = AssetStore::open_project(root).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let info = store
        .infos()
        .find(|info| info.source == "Assets/Door.vscript")
        .unwrap()
        .clone();
    assert_eq!(
        (info.kind, info.status.clone()),
        (AssetKind::Script, AssetStatus::Ready)
    );
    assert_eq!(store.script(&info.id).unwrap(), compile(json).unwrap());
    assert_eq!(
        store.verify_script(&info.id).unwrap().1.as_ref(),
        compile(json).unwrap()
    );

    // The cache holds the file bytes; reopening restores the compiled text.
    drop(store);
    let mut store = AssetStore::open(root).unwrap();
    assert_eq!(store.script(&info.id).unwrap(), compile(json).unwrap());
    assert!(store.verify_script(&info.id).is_ok());

    // An edit that is not yet accepted fails verification, then Refresh accepts it.
    let edited = json.replace("90", "45");
    std::fs::write(&door, &edited).unwrap();
    assert!(store.verify_script(&info.id).is_err());
    assert!(store
        .update_project_files(&["Assets/Door.vscript".into()].into(), || true)
        .is_empty());
    assert_eq!(store.script(&info.id).unwrap(), compile(&edited).unwrap());

    // A malformed file is one issue naming the key; the asset is Invalid.
    std::fs::write(
        &door,
        r#"{ "events": [{ "on": "update", "actions": [{ "do": "rotate", "byy": [0, 1, 0] }] }] }"#,
    )
    .unwrap();
    let issues = store.update_project_files(&["Assets/Door.vscript".into()].into(), || true);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(
        issues[0].contains("events[0].actions[0].byy: unknown key"),
        "{issues:?}"
    );
    let info = store.asset_info(&info.id).unwrap();
    assert_eq!(info.status, AssetStatus::Invalid);
    assert!(store.ready_script(&info.id).is_none());
}

/// FNV-1a, to pin the bytes the samples compiled to before P5B-144.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
fn existing_files_save_and_compile_byte_for_byte() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/content");
    // The Lua each compiled to, and the text the editor saved for each,
    // before button events, loops, calculations and Game Variables. The
    // files are written by hand, so the editor's saved text is its own
    // layout of the same script; that saved text reloads to itself.
    for (file, lua_pin, saved_pin) in [
        (
            "visual-script/Assets/Gate.vscript",
            (2606, 0xd3ec_4b3c_7bcb_e386),
            (666, 0x6ec3_4e73_0d40_c088),
        ),
        (
            "visual-script/Assets/Spinner.vscript",
            (1906, 0xbfe4_be19_dd6c_c389),
            (203, 0x1fc6_d412_9eed_44e7),
        ),
        (
            "shutter-puzzle/Assets/Shutters.vscript",
            (2443, 0xa741_81a7_74d3_8971),
            (717, 0xc35b_d8e9_9f14_fb98),
        ),
    ] {
        let json = std::fs::read_to_string(format!("{root}/{file}")).unwrap();
        let lua = compile(&json).unwrap();
        assert_eq!((lua.len(), fnv(lua.as_bytes())), lua_pin, "{file}");
        let saved = VisualScript::parse(&json).unwrap().to_json();
        assert_eq!((saved.len(), fnv(saved.as_bytes())), saved_pin, "{file}");
        assert_eq!(VisualScript::parse(&saved).unwrap().to_json(), saved);
        assert_eq!(compile(&saved).unwrap(), lua, "{file}");
    }
}

#[test]
fn button_events_run_in_on_update_from_the_ticks_input() {
    let lua = compile(
        r#"{ "events": [
            { "on": "update", "actions": [{ "do": "log", "message": "tick" }] },
            { "on": "button_pressed", "action": "jump", "actions": [{ "do": "log", "message": "down" }] },
            { "on": "button_released", "action": "jump", "actions": [
                { "do": "wait", "seconds": 1 }, { "do": "log", "message": "up" }] }
        ] }"#,
    )
    .unwrap();
    assert_eq!(lua.matches("on_update = function").count(), 1);
    let pressed = lua
        .find(
            "        if host.button(\"jump\").pressed then\n            -- events[1].actions[0]\n",
        )
        .unwrap();
    assert!(lua.find("host.log(text(\"tick\"))").unwrap() < pressed);
    assert!(lua.contains(
        "        if host.button(\"jump\").released then\n            host.start_coroutine(function()\n"
    ));
    for (json, expected) in [
        (
            r#"{ "events": [{ "on": "button_pressed", "action": "", "actions": [] }] }"#,
            "events[0].action: names are 1 to 128 bytes",
        ),
        (
            r#"{ "events": [{ "on": "button_released", "actions": [] }] }"#,
            "events[0]: on \"button_released\" needs \"action\"",
        ),
        (
            r#"{ "events": [{ "on": "button_pressed", "action": 3, "actions": [] }] }"#,
            "events[0].action: expected a name in quotes",
        ),
    ] {
        let message = failure(json);
        assert!(message.starts_with(expected), "{json}\n{message}");
    }
}

#[test]
fn loops_count_index_share_a_step_limit_and_check_their_depth() {
    let lua = compile(
        r#"{ "events": [{ "on": "start", "actions": [
            { "do": "repeat", "times": 3, "actions": [
                { "do": "repeat", "times": 2, "actions": [{ "do": "log", "message": { "get": "index" } }] },
                { "do": "log", "message": { "get": "index" } }
            ] },
            { "do": "while", "condition": false, "actions": [{ "do": "wait", "seconds": 1 }] }
        ] }] }"#,
    )
    .unwrap();
    for part in [
        "local warned = {}\n",
        "            local steps = 0\n",
        "for index1 = 1, 3.0 do\n",
        "for index2 = 1, 2.0 do\n",
        "host.log(text(index2))\n",
        "host.log(text(index1))\n",
        "while false do\n",
        "if steps >= 10000 then\n",
        "warn_once(host, \"events[0].actions[1]\", \"On Start › While (events[0].actions[1]): stopped after 10000 loop steps in one tick\")\n",
        "host.wait(1.0)\n                steps = 0\n",
    ] {
        assert!(lua.contains(part), "{part}\n{lua}");
    }
    let refused = |json: &str| compile(json).unwrap_err().to_string();
    assert_eq!(
        refused(
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "log", "message": { "get": "index" } }] }] }"#
        ),
        "events[0].actions[0].message: Index exists only inside Repeat actions"
    );
    assert_eq!(
        refused(
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "while", "condition": true, "actions": [{ "do": "log", "message": { "get": "index" } }] }] }] }"#
        ),
        "events[0].actions[0].actions[0].message: Index exists only inside Repeat actions"
    );
    assert!(refused(r#"{ "events": [{ "on": "start", "actions": [{ "do": "repeat", "times": true, "actions": [] }] }] }"#)
        .starts_with("events[0].actions[0].times: expected a number"));
    // Eight loops inside one another compile; a ninth is refused by its path.
    let nested = |depth: usize| {
        let mut action = r#"{ "do": "log", "message": "deep" }"#.to_owned();
        for _ in 0..depth {
            action = format!(r#"{{ "do": "repeat", "times": 1, "actions": [{action}] }}"#);
        }
        format!(r#"{{ "events": [{{ "on": "start", "actions": [{action}] }}] }}"#)
    };
    assert!(compile(&nested(8)).is_ok());
    assert_eq!(
        refused(&nested(9)),
        format!(
            "events[0].actions[0]{}: loops are inside one another more than 8 deep",
            ".actions[0]".repeat(8)
        )
    );
    // A file without loops has no step counting.
    let plain = compile(
        r#"{ "events": [{ "on": "start", "actions": [{ "do": "wait", "seconds": 1 }] }] }"#,
    )
    .unwrap();
    assert!(
        !plain.contains("steps") && !plain.contains("warn_once"),
        "{plain}"
    );
}

fn with_calc(value: &str) -> String {
    format!(
        r#"{{ "variables": [{{ "name": "speed", "value": 2 }}, {{ "name": "aim", "value": [1, 0, 0] }},
            {{ "name": "label", "value": "x" }}],
            "events": [{{ "on": "start", "actions": [{{ "do": "log", "message": {value} }}] }}] }}"#
    )
}

#[test]
fn calculations_save_read_out_and_compile_for_every_operation() {
    for op in CalcOp::ALL {
        let example = calc_example(op);
        let json = with_calc(&example);
        let script = VisualScript::parse(&json).unwrap();
        assert!(script.to_json().contains(&example), "{example}");
        let lua = script
            .compile()
            .unwrap_or_else(|failure| panic!("{example}: {failure}"));
        assert!(
            lua.contains("local function finite(host, n, at)"),
            "{example}"
        );
    }
    let value = |json: &str| {
        let script = VisualScript::parse(&with_calc(json)).unwrap();
        let Some(Arg::Actions(actions)) = script.events[0].arg("actions") else {
            panic!("actions");
        };
        let Some(Arg::Value(expr)) = actions[0].arg("message") else {
            panic!("message");
        };
        expr.clone()
    };
    for (json, words) in [
        (
            r#"{ "calc": "add", "args": [{ "calc": "multiply", "args": [{ "var": "speed" }, 2] }, 1] }"#,
            "speed × 2 + 1",
        ),
        (
            r#"{ "calc": "multiply", "args": [{ "calc": "add", "args": [{ "var": "speed" }, 1] }, 2] }"#,
            "(speed + 1) × 2",
        ),
        (
            r#"{ "calc": "subtract", "args": [10, { "calc": "subtract", "args": [{ "var": "speed" }, 1] }] }"#,
            "10 − (speed − 1)",
        ),
        (
            r#"{ "calc": "clamp", "args": [{ "var": "speed" }, 0, 10] }"#,
            "clamp(speed, 0, 10)",
        ),
        (
            r#"{ "calc": "scale", "args": [{ "var": "aim" }, 0.5] }"#,
            "aim × 0.5",
        ),
    ] {
        assert_eq!(sentence(&value(json)), words);
    }
}

#[test]
fn calculations_check_types_arity_and_depth_by_path() {
    for (json, expected) in [
        (
            r#"{ "calc": "add", "args": [1, { "var": "aim" }] }"#,
            "events[0].actions[0].message.args[1]: Add takes a number here, found an [x, y, z] vector",
        ),
        (
            r#"{ "calc": "scale", "args": [{ "var": "aim" }, { "var": "aim" }] }"#,
            "events[0].actions[0].message.args[1]: Scale takes a number here, found an [x, y, z] vector",
        ),
        (
            r#"{ "calc": "length", "args": [3] }"#,
            "events[0].actions[0].message.args[0]: Length takes an [x, y, z] vector here, found a number",
        ),
        (
            r#"{ "calc": "abs", "args": [{ "var": "label" }] }"#,
            "events[0].actions[0].message.args[0]: expected a number or an [x, y, z] vector, found text",
        ),
        (
            r#"{ "calc": "divide", "args": [1] }"#,
            "events[0].actions[0].message.args: \"divide\" takes 2 values",
        ),
        (
            r#"{ "calc": "power", "args": [1, 2] }"#,
            "events[0].actions[0].message.calc: expected one of add, subtract,",
        ),
        (
            r#"{ "calc": "add", "args": [1, 2], "by": 3 }"#,
            "events[0].actions[0].message.by: unknown key",
        ),
    ] {
        let message = failure(&with_calc(json));
        assert!(message.starts_with(expected), "{json}\n{message}");
    }
    // A number field refuses a vector result, by the action's key.
    assert!(failure(
        r#"{ "variables": [{ "name": "aim", "value": [1, 0, 0] }], "events": [{ "on": "start", "actions": [
            { "do": "wait", "seconds": { "calc": "normalize", "args": [{ "var": "aim" }] } }] }] }"#
    )
    .starts_with("events[0].actions[0].seconds: expected a number, found an [x, y, z] vector"));
    let nested = |depth: usize| {
        let mut value = "1".to_owned();
        for _ in 0..depth {
            value = format!(r#"{{ "calc": "abs", "args": [{value}] }}"#);
        }
        with_calc(&value)
    };
    assert!(compile(&nested(8)).is_ok());
    assert_eq!(
        failure(&nested(9)),
        format!(
            "events[0].actions[0].message{}: calculations are inside one another more than 8 deep",
            ".args[0]".repeat(8)
        )
    );
}

#[test]
fn game_variables_read_set_add_and_poll_by_name_without_the_project() {
    let json = r#"{
  "events": [
    {
      "on": "start",
      "actions": [
        { "do": "set_game_variable", "game": "door_open", "value": true },
        { "do": "add_game_variable", "game": "presses", "value": { "calc": "add", "args": [{ "game": "presses", "type": "number" }, 1] } },
        { "do": "if", "condition": { "left": { "game": "player", "type": "text" }, "op": "==", "right": "Ana" }, "then": [{ "do": "log", "message": { "game": "door_open", "type": "boolean" } }] }
      ]
    },
    {
      "on": "game_variable_changed",
      "game": "presses",
      "actions": [
        { "do": "log", "message": "changed" }
      ]
    }
  ]
}
"#;
    // The file saves to the same script, and that text to itself.
    let saved = VisualScript::parse(json).unwrap().to_json();
    assert_eq!(VisualScript::parse(&saved).unwrap().to_json(), saved);
    assert!(saved.contains(r#""message": { "game": "door_open", "type": "boolean" }"#));
    let lua = compile(json).unwrap();
    assert_eq!(compile(&saved).unwrap(), lua);
    assert_eq!(compile(json).unwrap(), lua, "deterministic");
    assert!(lua.contains("local function game(host, name, kind)"));
    assert!(lua.contains("host.vars.set(\"door_open\", true)"));
    assert!(lua.contains("host.vars.set(\"presses\", game(host, \"presses\", \"number\") + "));
    assert!(lua.contains("(game(host, \"player\", \"string\") == \"Ana\")"));
    assert!(lua.contains("host.log(text(game(host, \"door_open\", \"boolean\")))"));
    // The change event polls in on_update, like the button events.
    assert_eq!(lua.matches("on_update = function").count(), 1);
    assert!(lua.contains("        if host.vars.changed(\"presses\") then\n"));
    // A script without Game Variables has no helper.
    assert!(!compile(r#"{ "events": [] }"#)
        .unwrap()
        .contains("local function game("));
    // Its type is checked where it is used, like a variable's.
    for (json, expected) in [
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "wait", "seconds": { "game": "name", "type": "text" } }] }] }"#,
            "events[0].actions[0].seconds: expected a number, found text",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "set_game_variable", "game": "aim", "value": [1, 2, 3] }] }] }"#,
            "events[0].actions[0].value: a Game Variable holds a number, a Boolean or text, found an [x, y, z] vector",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "add_game_variable", "game": "name", "value": "a" }] }] }"#,
            "events[0].actions[0].value: expected a number, found text",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "set_game_variable", "game": "2x", "value": 1 }] }] }"#,
            "events[0].actions[0].game: \"2x\" is not a valid name",
        ),
        (
            r#"{ "events": [{ "on": "game_variable_changed", "game": "", "actions": [] }] }"#,
            "events[0].game: \"\" is not a valid name",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "log", "message": { "game": "a", "type": "vector" } }] }] }"#,
            "events[0].actions[0].message.type: expected \"number\", \"boolean\" or \"text\"",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "log", "message": { "game": "a" } }] }] }"#,
            "events[0].actions[0].message.type: expected \"number\", \"boolean\" or \"text\"",
        ),
        (
            r#"{ "events": [{ "on": "start", "actions": [{ "do": "log", "message": { "game": "a", "type": "number", "var": "b" } }] }] }"#,
            "events[0].actions[0].message.game: unknown key",
        ),
    ] {
        let message = failure(json);
        assert!(message.starts_with(expected), "{json}\n{message}");
    }
}

#[test]
fn canvas_positions_round_trip_without_changing_spawn_or_compiled_lua() {
    let source = r#"{
        "variables": [{"name": "coin", "type": "prefab"}],
        "functions": [{"name": "drop_coin", "actions": [
            {"do": "spawn", "prefab": "coin", "position": [1, 2, 3]}
        ]}],
        "events": [{"on": "start", "actions": [
            {"do": "if", "condition": true, "then": [{"do": "run_function", "function": "drop_coin"}]}
        ]}]
    }"#;
    let mut script = VisualScript::parse(source).unwrap();
    let original = script.to_json();
    let lua = compile(source).unwrap();
    assert!(!original.contains("canvas_position"));
    assert_eq!(Node::new(event_spec("start").unwrap()).position, None);
    assert_eq!(Node::new(action_spec("spawn").unwrap()).position, None);

    script.events[0].position = Some([-12.5, 0.0]);
    script.functions[0].position = Some([44.25, -8.5]);
    script.functions[0].actions[0].position = Some([0.0, 0.0]);
    let saved = script.to_json();
    assert_eq!(saved.matches("\"canvas_position\"").count(), 3);
    assert!(saved.contains(r#""position": [1, 2, 3]"#));
    let round_trip = VisualScript::parse(&saved).unwrap();
    assert_eq!(round_trip, script);
    assert_eq!(round_trip.to_json(), saved);
    assert_eq!(
        script_text("Assets/Coin.vscript", saved.as_bytes()).unwrap(),
        lua
    );

    script.events[0].position = None;
    script.functions[0].position = None;
    script.functions[0].actions[0].position = None;
    assert_eq!(script.to_json(), original);
}

#[test]
fn nested_actions_accept_only_a_finite_canvas_pair() {
    let source = |position: &str| {
        r#"{"events":[{"on":"start","actions":[
        {"do":"repeat","times":2,"actions":[{"do":"log","message":"ok","canvas_position":PAIR}]}
    ]}]}"#
            .replace("PAIR", position)
    };
    let script = VisualScript::parse(&source("[42.25, -8]")).unwrap();
    let body = script.events[0].actions("actions").unwrap()[0]
        .actions("actions")
        .unwrap();
    assert_eq!(body[0].position, Some([42.25, -8.0]));
    assert_eq!(VisualScript::parse(&script.to_json()).unwrap(), script);
    for bad in [
        "null",
        "{}",
        "[1]",
        "[1,2,3]",
        "[1,true]",
        r#"["1",2]"#,
        "[1,1e100]",
    ] {
        let error = failure(&source(bad));
        assert!(
            error.contains("events[0].actions[0].actions[0].canvas_position"),
            "{bad}: {error}"
        );
    }
}

#[test]
fn moving_a_node_survives_catalog_replacement_and_stales_the_old_source_digest() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let path = "Assets/Turn.vscript";
    let original = r#"{"events":[{"on":"update","actions":[{"do":"rotate","by":[0,90,0]}]}]}"#;
    let mut script = VisualScript::parse(original).unwrap();
    let before = script.to_json();
    std::fs::create_dir(root.join("Assets")).unwrap();
    std::fs::write(root.join(path), &before).unwrap();
    let (mut store, issues) = crate::AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let id = store
        .infos()
        .find(|info| info.source == path)
        .unwrap()
        .id
        .clone();

    script.events[0].position = Some([8.0, -32.0]);
    let moved = script.to_json();
    let digest = source_digest(&before);
    replace_catalog_visual_script(&store, path, &digest, &moved, || true).unwrap();
    assert!(store
        .update_project_files(&[path.into()].into(), || true)
        .is_empty());
    drop(store);

    let reopened = crate::AssetStore::open(root).unwrap();
    assert_eq!(
        reopened.verify_script(&id).unwrap().1.as_ref(),
        compile(&before).unwrap()
    );
    let stale =
        replace_catalog_visual_script(&reopened, path, &digest, &before, || true).unwrap_err();
    assert!(stale.to_string().contains(SOURCE_CHANGED), "{stale}");
    assert_eq!(read_project_visual_script(root, path).unwrap(), moved);
}
