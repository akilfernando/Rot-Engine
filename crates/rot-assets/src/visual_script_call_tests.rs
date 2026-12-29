use super::*;

const VARIABLES: &str = r#"{ "name": "count", "value": 0 }, { "name": "on", "value": false },
    { "name": "label", "value": "" }, { "name": "aim", "value": [0, 0, 0] },
    { "name": "door", "type": "object" }, { "name": "coin", "type": "prefab" }, { "name": "hit", "type": "sound" }"#;

fn script(on: &str, keys: &str) -> String {
    format!(
        r#"{{ "variables": [{VARIABLES}], "events": [{{ "on": "{on}", "actions": [{{ "do": "call_script_function", {keys} }}] }}] }}"#
    )
}

fn lua(on: &str, keys: &str) -> String {
    compile(&script(on, keys)).unwrap()
}

fn failure(keys: &str) -> String {
    compile(&script("start", keys)).unwrap_err().to_string()
}

#[test]
fn a_call_is_one_guarded_line_for_each_target() {
    for (on, target, handle) in [
        ("start", "", "host.self"),
        ("start", r#""target": "self", "#, "host.self"),
        ("start", r#""target": "door", "#, "v.door"),
        ("trigger_enter", r#""target": "other", "#, "other"),
    ] {
        let title = event_spec(on).unwrap().title;
        let lua = lua(on, &format!(r#"{target}"function": "open""#));
        let line = format!(
            "        -- events[0].actions[0]\n        call_function(host, {handle}, \"open\", \"On {title} › Call Script Function (events[0].actions[0])\")\n    end,\n"
        );
        assert!(lua.contains(&line), "{lua}");
        assert!(lua.contains("local function call_function("));
        assert!(!lua.contains("local function call_result("), "{lua}");
    }
    let looped = compile(
        r#"{ "events": [{ "on": "start", "actions": [{ "do": "for_each_tagged", "tag": "gate", "actions": [
            { "do": "call_script_function", "target": "$current", "function": "open" }] }] }] }"#,
    )
    .unwrap();
    assert!(looped.contains("call_function(host, (current.id and current), \"open\", "));
    assert!(failure(r#""target": "other", "function": "open""#)
        .contains("events[0].actions[0].target: \"other\" exists only"));
}

#[test]
fn arguments_and_results_of_each_type_compile_and_round_trip() {
    let every = r#""target": "door", "function": "hit", "args": [1.5, true, "a", [1, 2, 3], { "var": "door" }, { "get": "dt" }, { "calc": "add", "args": [1, 2] }, { "var": "aim" }]"#;
    let json = script("start", every);
    let lua = compile(&json).unwrap();
    assert!(
        lua.contains(", 1.5, true, \"a\", { 1.0, 2.0, 3.0 }, v.door, host.dt(), "),
        "{lua}"
    );
    let parsed = VisualScript::parse(&json).unwrap();
    let saved = parsed.to_json();
    assert!(saved.contains(&format!(r#"{{ "do": "call_script_function", {every} }}"#)));
    assert_eq!(VisualScript::parse(&saved).unwrap(), parsed);
    assert_eq!(compile(&saved).unwrap(), lua);
    for (result, kind) in [
        ("count", "number"),
        ("on", "boolean"),
        ("label", "string"),
        ("aim", "vector"),
        ("door", "userdata"),
    ] {
        let lua = self::lua(
            "start",
            &format!(r#""function": "hit", "result": "{result}""#),
        );
        assert!(
            lua.contains(&format!(
                "        call_result(host, v, \"{result}\", \"{kind}\", \"On Start"
            )),
            "{lua}"
        );
        assert!(lua.contains("local function call_result("));
    }
}

#[test]
fn a_function_name_reaches_lua_only_as_an_escaped_string() {
    for (name, written) in [
        ("end", r#""end""#),
        ("while", r#""while""#),
        ("say \"hi\"", r#""say \"hi\"""#),
        ("]] error('x') --[[", r#""]] error('x') --[[""#),
        ("a\nb\\c", r#""a\010b\\c""#),
        ("a\", nil) os.exit() --", r#""a\", nil) os.exit() --""#),
    ] {
        let mut node = Node::new(action_spec("call_script_function").unwrap());
        node.args[1] = Some(Arg::Name(name.into()));
        node.args[2] = Some(Arg::Values(vec![Expr::Text(name.into())]));
        let mut event = Node::new(event_spec("start").unwrap());
        event.args[0] = Some(Arg::Actions(vec![node]));
        let script = VisualScript {
            events: vec![event],
            ..VisualScript::default()
        };
        let lua = script.compile().unwrap();
        let line = format!(
            "        call_function(host, host.self, {written}, \"On Start › Call Script Function (events[0].actions[0])\", {written})\n"
        );
        assert!(lua.contains(&line), "{lua}");
        assert_eq!(VisualScript::parse(&script.to_json()).unwrap(), script);
    }
}

#[test]
fn a_call_that_cannot_be_written_is_refused_by_path() {
    let long = "x".repeat(129);
    for (keys, message) in [
        (r#""args": []"#.to_owned(), r#"needs "function""#),
        (
            r#""function": """#.to_owned(),
            "function: names are 1 to 128 bytes",
        ),
        (
            format!(r#""function": "{long}""#),
            "function: names are 1 to 128 bytes",
        ),
        (
            r#""function": "a", "args": [1, 2, 3, 4, 5, 6, 7, 8, 9]"#.to_owned(),
            "args[8]: a call has at most 8 arguments",
        ),
        (
            r#""function": "a", "args": [1, { "var": "coin" }]"#.to_owned(),
            "args[1]: a prefab cannot be passed to a script function",
        ),
        (
            r#""function": "a", "args": [{ "var": "hit" }]"#.to_owned(),
            "args[0]: a sound cannot be passed to a script function",
        ),
        (
            r#""function": "a", "args": [{ "var": "nope" }]"#.to_owned(),
            "args[0].var: no variable named \"nope\"",
        ),
        (
            r#""function": "a", "args": 1"#.to_owned(),
            "args: expected a list",
        ),
        (
            r#""function": "a", "result": "hit""#.to_owned(),
            "result: \"hit\" is a sound; a result cannot be one",
        ),
        (
            r#""function": "a", "result": "nope""#.to_owned(),
            "result: no variable named \"nope\"",
        ),
    ] {
        let failure = failure(&keys);
        assert!(failure.contains(message), "{failure}");
        assert!(failure.contains("events[0].actions[0]"), "{failure}");
    }
    // Only the editor's model can hold these; JSON has no such numbers.
    for value in [
        Expr::Number(f64::INFINITY),
        Expr::vector([0.0, f64::NAN, 0.0]),
    ] {
        let mut script = VisualScript::parse(&script("start", r#""function": "a""#)).unwrap();
        let Some(Arg::Actions(actions)) = &mut script.events[0].args[0] else {
            panic!()
        };
        actions[0].args[2] = Some(Arg::Values(vec![value]));
        let failure = script.compile().unwrap_err().to_string();
        assert!(failure.contains("a number must be finite"), "{failure}");
    }
}

/// The Lua of every action and event that existed before Call Script
/// Function, as one hash: each table example, alone, and the samples.
#[test]
fn everything_older_compiles_to_the_same_bytes() {
    let mut all = String::new();
    for spec in EVENTS {
        all += &compile(&format!(
            r#"{{ "variables": {EXAMPLE_VARIABLES}, "events": [{}] }}"#,
            spec.example
        ))
        .unwrap();
    }
    for spec in ACTIONS
        .iter()
        .filter(|spec| spec.name != "call_script_function")
    {
        let function = r#"[{ "name": "show_presses", "inputs": [{ "name": "count", "type": "number" }], "actions": [
            { "do": "wait", "seconds": 1 }, { "do": "log", "message": { "input": "count" } }] }]"#;
        all += &compile(&format!(
            r#"{{ "variables": {EXAMPLE_VARIABLES}, "functions": {function},
                "events": [{{ "on": "trigger_enter", "actions": [{0}, {{ "do": "if", "condition": true, "then": [{0}], "else": [{0}] }}] }}] }}"#,
            spec.example
        ))
        .unwrap();
    }
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/content");
    for file in [
        "visual-script/Assets/Gate.vscript",
        "visual-script/Assets/Spinner.vscript",
        "button-counter/Assets/Counter.vscript",
        "shutter-puzzle/Assets/Shutters.vscript",
    ] {
        all += &compile(&std::fs::read_to_string(format!("{root}/{file}")).unwrap()).unwrap();
    }
    let hash = all.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    assert_eq!((all.len(), hash), (99_736, 11_032_241_381_439_781_948));
}
