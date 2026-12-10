use super::*;

fn failure(json: &str) -> String {
    compile(json).unwrap_err().to_string()
}

/// A file with `show_presses(count)` and the given extra functions and
/// events.
fn script(functions: &str, events: &str) -> String {
    format!(
        r#"{{ "variables": [{{ "name": "total", "value": 0 }}],
             "functions": [{{ "name": "show_presses", "inputs": [{{ "name": "count", "type": "number" }}],
                              "actions": [{{ "do": "add", "var": "total", "value": {{ "input": "count" }} }}] }}{functions}],
             "events": [{events}] }}"#
    )
}

const TWO_FUNCTIONS: &str = r#"{
  "variables": [
    { "name": "total", "value": 0 }
  ],
  "functions": [
    {
      "name": "show_presses",
      "inputs": [{ "name": "count", "type": "number" }, { "name": "aim", "type": "vector" }, { "name": "on", "type": "boolean" }, { "name": "label", "type": "text" }],
      "actions": [
        { "do": "add", "var": "total", "value": { "input": "count" } },
        { "do": "log", "message": { "input": "label" } },
        {
          "do": "if",
          "condition": { "input": "on" },
          "then": [
            { "do": "move", "by": { "input": "aim" }, "per_second": false }
          ]
        }
      ]
    },
    {
      "name": "reset",
      "actions": [
        { "do": "set", "var": "total", "value": 0 },
        { "do": "run_function", "function": "show_presses", "inputs": [{ "name": "count", "value": 1 }, { "name": "aim", "value": [0, 1, 0] }, { "name": "on", "value": false }, { "name": "label", "value": "reset" }] }
      ]
    }
  ],
  "events": [
    {
      "on": "start",
      "actions": [
        { "do": "run_function", "function": "reset" }
      ]
    },
    {
      "on": "update",
      "actions": [
        { "do": "run_function", "function": "show_presses", "inputs": [{ "name": "count", "value": { "calc": "multiply", "args": [{ "var": "total" }, 2] } }, { "name": "aim", "value": [0, 0, 1] }, { "name": "on", "value": true }, { "name": "label", "value": "tick" }] }
      ]
    }
  ]
}
"#;

#[test]
fn a_file_with_functions_round_trips_and_writes_each_function_once() {
    let parsed = VisualScript::parse(TWO_FUNCTIONS).unwrap();
    assert_eq!(parsed.functions.len(), 2);
    assert_eq!(
        parsed.functions[0].inputs[1],
        FunctionInput {
            name: "aim".into(),
            ty: VariableType::Vector
        }
    );
    // The editor's own layout of this file is the file itself.
    assert_eq!(parsed.to_json(), TWO_FUNCTIONS);
    assert_eq!(VisualScript::parse(&parsed.to_json()).unwrap(), parsed);
    let lua = compile(TWO_FUNCTIONS).unwrap();
    assert_eq!(compile(TWO_FUNCTIONS).unwrap(), lua, "deterministic");
    for part in [
        "local fns = {}\n",
        "-- functions[0]: show_presses\nfns.show_presses = function(host, v, steps, in_count, in_aim, in_on, in_label)\n",
        "    v.total = v.total + in_count\n",
        "    host.log(text(in_label))\n",
        "    if in_on then\n",
        "        local d = in_aim\n",
        "fns.reset = function(host, v, steps)\n",
        "    steps = fns.show_presses(host, v, steps, 1.0, { 0.0, 1.0, 0.0 }, false, \"reset\")\n",
        "    return steps\nend\n",
        "        fns.reset(host, v, 0)\n",
        "        fns.show_presses(host, v, 0, ",
    ] {
        assert!(lua.contains(part), "{part}\n{lua}");
    }
    assert_eq!(lua.matches("fns.show_presses = function").count(), 1);
    // The definitions come before the callbacks that run them.
    assert!(lua.find("fns.reset = function").unwrap() < lua.find("on_start = function").unwrap());
    // An empty list is left out of the file.
    let mut without = parsed.clone();
    without.functions.clear();
    assert!(!without.to_json().contains("functions"));
    let mut no_inputs = parsed;
    no_inputs.functions[0].inputs.clear();
    assert!(no_inputs
        .to_json()
        .contains("      \"name\": \"show_presses\",\n      \"actions\": [\n"));
}

#[test]
fn waits_and_loops_in_a_function_reach_the_event_that_runs_it() {
    let lua = compile(&script(
        r#", { "name": "pause", "actions": [{ "do": "wait", "seconds": 1 }, { "do": "repeat", "times": 2, "actions": [] }] },
            { "name": "outer", "actions": [{ "do": "run_function", "function": "pause" }] }"#,
        r#"{ "on": "click", "actions": [{ "do": "run_function", "function": "outer" }] },
           { "on": "start", "actions": [{ "do": "run_function", "function": "show_presses", "inputs": [{ "name": "count", "value": 2 }] }] }"#,
    ))
    .unwrap();
    // Click runs a function that runs one that waits and loops: a coroutine
    // with a step count it passes on.
    assert!(
        lua.contains(
            "        host.start_coroutine(function()\n            local steps = 0\n            -- events[0].actions[0]\n            steps = fns.outer(host, v, steps)\n"
        ),
        "{lua}"
    );
    assert!(lua.contains("    host.wait(1.0)\n    steps = 0\n"));
    assert!(lua.contains("    steps = fns.pause(host, v, steps)\n"));
    // Start runs a plain function: no coroutine and no count.
    assert!(lua.contains("        fns.show_presses(host, v, 0, 2.0)\n"));
    // Only the first loop to reach the limit warns in a file with functions.
    assert!(lua.contains(
        "        if steps >= 10000 then\n            if steps == 10000 then\n                warn_once(host, \"functions[1].actions[1]\", \"Function pause › Repeat (functions[1].actions[1]): stopped after 10000 loop steps in one tick\")\n                steps = 10001\n            end\n            break\n"
    ), "{lua}");
}

#[test]
fn calls_and_inputs_are_refused_by_path() {
    let call = |function: &str, inputs: &str| {
        script(
            "",
            &format!(
                r#"{{ "on": "start", "actions": [{{ "do": "run_function", "function": "{function}", "inputs": [{inputs}] }}] }}"#
            ),
        )
    };
    let cases = [
        (
            call("missing", ""),
            "events[0].actions[0].function: no function named \"missing\"",
        ),
        (
            call("show_presses", ""),
            "events[0].actions[0].inputs: needs a value for the input \"count\"",
        ),
        (
            call(
                "show_presses",
                r#"{ "name": "count", "value": 1 }, { "name": "speed", "value": 2 }"#,
            ),
            "events[0].actions[0].inputs[1].name: \"show_presses\" has no input \"speed\"; expected count",
        ),
        (
            call(
                "show_presses",
                r#"{ "name": "count", "value": 1 }, { "name": "count", "value": 2 }"#,
            ),
            "events[0].actions[0].inputs[1].name: \"count\" is given twice",
        ),
        (
            call("show_presses", r#"{ "name": "count", "value": "three" }"#),
            "events[0].actions[0].inputs[0].value: expected a number, found text",
        ),
        (
            script(
                r#", { "name": "show_presses", "actions": [] }"#,
                "",
            ),
            "functions[1].name: \"show_presses\" is declared twice",
        ),
        (
            script(
                r#", { "name": "two", "inputs": [{ "name": "a", "type": "number" }, { "name": "a", "type": "text" }], "actions": [] }"#,
                "",
            ),
            "functions[1].inputs[1].name: \"a\" is declared twice",
        ),
        (
            script(r#", { "name": "end", "actions": [] }"#, ""),
            "functions[1].name: \"end\" is not a valid name",
        ),
        (
            script(
                "",
                r#"{ "on": "start", "actions": [{ "do": "log", "message": { "input": "count" } }] }"#,
            ),
            "events[0].actions[0].message: an input exists only inside its function",
        ),
        (
            script(
                r#", { "name": "other_one", "actions": [{ "do": "log", "message": { "input": "count" } }] }"#,
                "",
            ),
            "functions[1].actions[0].message.input: this function has no input \"count\"",
        ),
        (
            script(
                r#", { "name": "self_run", "actions": [{ "do": "if", "condition": true, "then": [{ "do": "run_function", "function": "self_run" }] }] }"#,
                "",
            ),
            "functions[1].actions[0].then[0].function: runs \"self_run\" again (self_run › self_run)",
        ),
        (
            r#"{ "functions": [{ "name": "a", "inputs": [{ "name": "thing", "type": "object" }], "actions": [] }], "events": [] }"#.to_owned(),
            "functions[0].inputs[0].type: expected \"number\", \"boolean\", \"text\" or \"vector\"",
        ),
        (
            r#"{ "functions": [{ "name": "a", "actions": [], "returns": 1 }], "events": [] }"#.to_owned(),
            "functions[0].returns: unknown key",
        ),
        (
            r#"{ "functions": [{ "name": "a" }], "events": [] }"#.to_owned(),
            "functions[0]: a function needs \"actions\"",
        ),
        (
            r#"{ "functions": [{ "name": "a", "actions": [] }], "events": [{ "on": "start", "actions": [{ "do": "run_function", "function": "a", "inputs": [{ "name": "x" }] }] }] }"#.to_owned(),
            "events[0].actions[0].inputs[0]: needs \"value\"",
        ),
    ];
    for (json, expected) in cases {
        let message = failure(&json);
        assert!(message.starts_with(expected), "{json}\n{message}");
    }
    // A function with no inputs says so when given one.
    let none = r#"{ "functions": [{ "name": "a", "actions": [] }], "events": [{ "on": "start", "actions": [{ "do": "run_function", "function": "a", "inputs": [{ "name": "x", "value": 1 }] }] }] }"#;
    assert_eq!(
        failure(none),
        "events[0].actions[0].inputs[0].name: \"a\" has no input \"x\"; it has no inputs"
    );
}

#[test]
fn a_cycle_through_two_functions_is_refused_at_the_call_that_closes_it() {
    let json = r#"{ "functions": [
        { "name": "ping", "actions": [{ "do": "run_function", "function": "pong" }] },
        { "name": "pong", "actions": [{ "do": "repeat", "times": 2, "actions": [{ "do": "run_function", "function": "ping" }] }] }
    ], "events": [] }"#;
    assert_eq!(
        failure(json),
        "functions[1].actions[0].actions[0].function: runs \"ping\" again (ping › pong › ping); a function cannot run itself, directly or through another"
    );
    // Two functions that run a third are not a cycle.
    let shared = r#"{ "functions": [
        { "name": "a", "actions": [{ "do": "run_function", "function": "c" }] },
        { "name": "b", "actions": [{ "do": "run_function", "function": "c" }, { "do": "run_function", "function": "a" }] },
        { "name": "c", "actions": [] }
    ], "events": [] }"#;
    assert!(compile(shared).is_ok(), "{}", failure(shared));
}

#[test]
fn a_file_has_at_most_32_functions_with_8_inputs_each() {
    let functions = |count: usize, inputs: usize| {
        let inputs = (0..inputs)
            .map(|index| format!(r#"{{ "name": "i{index}", "type": "number" }}"#))
            .collect::<Vec<_>>()
            .join(", ");
        let list = (0..count)
            .map(|index| {
                format!(r#"{{ "name": "f{index}", "inputs": [{inputs}], "actions": [] }}"#)
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!(r#"{{ "functions": [{list}], "events": [] }}"#)
    };
    assert!(compile(&functions(MAX_FUNCTIONS, MAX_INPUTS)).is_ok());
    assert_eq!(
        failure(&functions(MAX_FUNCTIONS + 1, 0)),
        "functions[32]: a file has at most 32 functions"
    );
    assert_eq!(
        failure(&functions(1, MAX_INPUTS + 1)),
        "functions[0].inputs[8]: a function has at most 8 inputs"
    );
}

#[test]
fn an_input_reads_out_by_name_in_a_calculation() {
    let expr = Expr::Calc(Box::new(Calc {
        op: CalcOp::Multiply,
        args: vec![Expr::Input("count".into()), Expr::Number(2.0)],
    }));
    assert_eq!(sentence(&expr), "count × 2");
}

#[test]
fn the_button_counter_runs_its_function_from_two_events() {
    let json = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/content/button-counter/Assets/Counter.vscript"
    ))
    .unwrap();
    let json = json.as_str();
    let script = VisualScript::parse(json).unwrap();
    // The sample is written in the editor's own layout.
    assert_eq!(script.to_json(), json);
    let lua = compile(json).unwrap();
    assert_eq!(lua.matches("fns.show_presses = function").count(), 1);
    assert_eq!(
        lua.matches("fns.show_presses(host, v, ").count(),
        2,
        "{lua}"
    );
}
