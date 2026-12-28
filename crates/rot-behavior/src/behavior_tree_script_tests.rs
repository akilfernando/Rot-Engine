//! Script Task and Script Check nodes calling the guard's own Lua functions.
use rot_scene::behavior_tree::{BehaviorTree, BlackboardValue};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use serde_json::json;

use crate::navigation_tests::{agent, level};
use crate::{Engine, Limits, Runtime, ScriptLog, ScriptLogLevel};

/// A guard whose Script offers `functions` and whose tree is `tree`.
fn scene(functions: &str, tree: serde_json::Value) -> ComponentScene {
    let mut scene = level();
    let mut guard = agent(
        &mut scene,
        "guard",
        [0.0, 0.5, -4.0],
        &format!("return {{ functions = {{ {functions} }} }}"),
    );
    let tree: BehaviorTree = serde_json::from_value(tree).unwrap();
    tree.validate().unwrap();
    guard.components.push(ComponentInstance {
        id: "guard-tree".into(),
        enabled: true,
        kind: Component::BehaviorTree(tree),
    });
    scene.objects.push(guard);
    scene
}

/// Run `ticks` ticks; the running path after each and every log line.
fn run(scene: &ComponentScene, ticks: usize) -> (Runtime, Vec<Option<String>>, Vec<ScriptLog>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut paths = Vec::new();
    let mut logs = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        paths.push(
            runtime
                .behavior_tree_states()
                .remove("guard-tree")
                .unwrap()
                .running,
        );
        logs.extend(runtime.script_logs().iter().cloned());
    }
    (runtime, paths, logs)
}

fn value(runtime: &Runtime, key: &str) -> Option<BlackboardValue> {
    runtime.behavior_tree_states()["guard-tree"]
        .blackboard
        .iter()
        .find(|(name, _, _)| name == key)
        .and_then(|(_, _, value)| value.clone())
}

/// Exactly one warning from the tree, with this message.
fn logged_once(logs: &[ScriptLog], message: &str) {
    let tree: Vec<_> = logs
        .iter()
        .filter(|log| log.binding_id == "guard-tree")
        .collect();
    assert_eq!(tree.len(), 1, "{logs:?}");
    assert_eq!(tree[0].object_id, "guard");
    assert_eq!(tree[0].level, ScriptLogLevel::Warning);
    assert!(
        tree[0].message.starts_with(message),
        "{:?}",
        tree[0].message
    );
}

#[test]
fn behavior_tree_script_task_runs_for_several_ticks_then_succeeds() {
    let scene = scene(
        r#"look = function(p, host, seconds)
            local tree = host.self:component("BehaviorTree")
            tree:set("calls", (tree:get("calls") or 0) + 1)
            tree:set("seconds", seconds)
            if seconds >= 0.04 then return "success" end
            return "running"
        end"#,
        json!({
            "blackboard": [
                {"name": "calls", "type": "number"},
                {"name": "seconds", "type": "number"},
                {"name": "done", "type": "boolean", "value": false}
            ],
            "root": {"type": "sequence", "children": [
                {"type": "script_task", "function": "look"},
                {"type": "set_blackboard", "key": "done", "value": true},
                {"type": "wait", "seconds": 10.0}
            ]}
        }),
    );
    let (runtime, paths, logs) = run(&scene, 6);
    // 1/60 s ticks: seconds 0, 1/60, 2/60 run; 3/60 succeeds.
    let task = Some("root.children[0]".to_owned());
    assert_eq!(paths[..3], [task.clone(), task.clone(), task]);
    assert_eq!(paths[3].as_deref(), Some("root.children[2]"));
    assert_eq!(paths[5].as_deref(), Some("root.children[2]"));
    assert_eq!(value(&runtime, "calls"), Some(BlackboardValue::Number(4.0)));
    let Some(BlackboardValue::Number(seconds)) = value(&runtime, "seconds") else {
        panic!("no seconds");
    };
    assert!((seconds - 3.0 / 60.0).abs() < 1e-9, "{seconds}");
    assert_eq!(
        value(&runtime, "done"),
        Some(BlackboardValue::Boolean(true))
    );
    assert!(logs.is_empty(), "{logs:?}");
}

#[test]
fn behavior_tree_script_check_that_fails_or_answers_wrongly_fails_the_node() {
    let scene = scene(
        r#"closed = function() return false end,
           odd = function() return 7 end"#,
        json!({
            "root": {"type": "selector", "children": [
                {"type": "script_check", "function": "closed"},
                {"type": "script_check", "function": "odd"},
                {"type": "wait", "seconds": 10.0}
            ]}
        }),
    );
    let (_, paths, logs) = run(&scene, 5);
    assert!(paths
        .iter()
        .all(|path| path.as_deref() == Some("root.children[2]")));
    // A false check fails quietly; a wrong answer logs once.
    logged_once(
        &logs,
        "Behavior Tree root.children[1]: odd returned 7; return true or false.",
    );
}

#[test]
fn behavior_tree_script_task_with_a_missing_function_fails_and_logs_once() {
    let scene = scene(
        "other = function() return \"success\" end",
        json!({
            "root": {"type": "selector", "children": [
                {"type": "script_task", "function": "nowhere"},
                {"type": "wait", "seconds": 10.0}
            ]}
        }),
    );
    let (_, paths, logs) = run(&scene, 4);
    assert!(paths
        .iter()
        .all(|path| path.as_deref() == Some("root.children[1]")));
    logged_once(
        &logs,
        "Behavior Tree root.children[0]: No Script on this object offers nowhere.",
    );
}

#[test]
fn behavior_tree_script_task_that_raises_an_error_fails_and_logs_once() {
    let scene = scene(
        r#"blow = function() error("the fuse is wet") end"#,
        json!({
            "root": {"type": "sequence", "children": [
                {"type": "wait", "seconds": 0.0},
                {"type": "script_task", "function": "blow"}
            ]}
        }),
    );
    let (_, paths, logs) = run(&scene, 4);
    assert!(paths.iter().all(Option::is_none), "{paths:?}");
    logged_once(&logs, "Behavior Tree root.children[1]: blow failed: ");
    assert!(logs[0].message.contains("the fuse is wet"), "{logs:?}");
}

#[test]
fn behavior_tree_script_task_that_never_returns_is_stopped_by_the_budget() {
    let scene = scene(
        r#"spin = function() while true do end end,
           count = function(p, host)
               local tree = host.self:component("BehaviorTree")
               tree:set("after", (tree:get("after") or 0) + 1)
               return "success"
           end"#,
        json!({
            "blackboard": [{"name": "after", "type": "number"}],
            "root": {"type": "selector", "children": [
                {"type": "script_task", "function": "spin"},
                {"type": "script_task", "function": "count"}
            ]}
        }),
    );
    // Each tick the budget stops the loop, the node fails and the tick
    // goes on: the next branch runs.
    let (runtime, _, logs) = run(&scene, 3);
    logged_once(
        &logs,
        "Behavior Tree root.children[0]: spin stopped at the instruction limit.",
    );
    assert_eq!(value(&runtime, "after"), Some(BlackboardValue::Number(3.0)));
}
