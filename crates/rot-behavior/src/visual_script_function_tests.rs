//! Visual Script functions run inline in the event that runs them, with
//! their own inputs, through the same component runtime as Lua.
use crate::visual_script_flow_tests::{run_logged, subject_with};

fn logs(json: &str, ticks: usize) -> Vec<String> {
    run_logged(&subject_with(json), ticks).1
}

#[test]
fn one_function_run_from_two_events_acts_twice() {
    let (position, logs) = run_logged(
        &subject_with(
            r#"{ "functions": [{ "name": "bump", "inputs": [{ "name": "by", "type": "number" }], "actions": [
                { "do": "move", "by": [{ "input": "by" }, 0, 0], "per_second": false },
                { "do": "log", "message": { "input": "by" } }
            ] }],
            "events": [
                { "on": "start", "actions": [{ "do": "run_function", "function": "bump", "inputs": [{ "name": "by", "value": 1 }] }] },
                { "on": "event", "name": "go", "actions": [{ "do": "run_function", "function": "bump", "inputs": [{ "name": "by", "value": 10 }] }] },
                { "on": "start", "actions": [{ "do": "emit", "event": "go" }] }
            ] }"#,
        ),
        3,
    );
    assert_eq!(position, [11.0, 0.0, 0.0]);
    assert_eq!(logs, ["Info 1", "Info 10"]);
}

#[test]
fn a_function_that_waits_resumes_the_event_that_ran_it() {
    let logs = logs(
        r#"{ "functions": [{ "name": "pause", "actions": [
                { "do": "log", "message": "function before" },
                { "do": "wait", "seconds": 0.1 },
                { "do": "log", "message": "function after" }
            ] }],
            "events": [{ "on": "start", "actions": [
                { "do": "log", "message": "event before" },
                { "do": "run_function", "function": "pause" },
                { "do": "log", "message": "event after" }
            ] }] }"#,
        30,
    );
    assert_eq!(
        logs,
        [
            "Info event before",
            "Info function before",
            "Info function after",
            "Info event after"
        ]
    );
}

#[test]
fn two_overlapping_runs_keep_their_own_inputs() {
    // The first run waits longer, so the second ends first; each logs the
    // inputs it was given.
    let logs = logs(
        r#"{ "functions": [{ "name": "later", "inputs": [{ "name": "tag", "type": "text" }, { "name": "seconds", "type": "number" }], "actions": [
                { "do": "log", "message": { "input": "tag" } },
                { "do": "wait", "seconds": { "input": "seconds" } },
                { "do": "log", "message": { "input": "tag" } }
            ] }],
            "events": [
                { "on": "start", "actions": [{ "do": "run_function", "function": "later", "inputs": [{ "name": "tag", "value": "long" }, { "name": "seconds", "value": 0.3 }] }] },
                { "on": "event", "name": "go", "actions": [{ "do": "run_function", "function": "later", "inputs": [{ "name": "tag", "value": "short" }, { "name": "seconds", "value": 0.1 }] }] },
                { "on": "start", "actions": [{ "do": "emit", "event": "go" }] }
            ] }"#,
        60,
    );
    assert_eq!(logs, ["Info long", "Info short", "Info short", "Info long"]);
}

#[test]
fn a_looping_function_run_in_a_loop_stops_at_the_step_limit_with_one_warning() {
    let (position, logs) = run_logged(
        &subject_with(
            r#"{ "variables": [{ "name": "count", "value": 0 }],
            "functions": [{ "name": "spin", "actions": [
                { "do": "while", "condition": true, "actions": [{ "do": "add", "var": "count", "value": 1 }] }
            ] }],
            "events": [{ "on": "update", "actions": [
                { "do": "set", "var": "count", "value": 0 },
                { "do": "repeat", "times": 5, "actions": [{ "do": "run_function", "function": "spin" }] },
                { "do": "set_position", "value": [{ "var": "count" }, 0, 0] }
            ] }] }"#,
        ),
        3,
    );
    // The Repeat's first step and the While's 9,999 share the 10,000; the
    // event goes on after the loop every tick.
    assert_eq!(position, [9_999.0, 0.0, 0.0]);
    assert_eq!(
        logs,
        ["Warning Function spin › While (functions[0].actions[0]): stopped after 10000 loop steps in one tick"]
    );
}
