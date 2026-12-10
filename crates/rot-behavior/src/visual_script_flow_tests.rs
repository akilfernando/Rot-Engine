//! Visual Script button events, loops, calculations and Game Variables run
//! through the same component runtime and recorded input as Lua.
use std::collections::BTreeMap;

use rot_assets::visual_script::compile;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::input::PhysicalInput;
use rot_scene::input::{ActionFrame, GamepadButton, InputKey, KeyEventAccumulator, MouseButton};
use rot_scene::{BehaviorBinding, BindingTarget};
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits};

pub(super) fn attach_visual(scene: &mut ComponentScene, object: &str, json: &str) {
    let source = format!("{object}-vscript");
    scene.script_files.insert(
        source.clone(),
        ScriptFile {
            asset_id: source.clone(),
            path: format!("Assets/{object}.vscript"),
            text: compile(json).unwrap_or_else(|failure| panic!("{json}\n{failure}")),
        },
    );
    let node = scene
        .objects
        .iter_mut()
        .find(|node| node.id == object)
        .unwrap();
    node.components.push(ComponentInstance {
        id: format!("{object}-visual"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(object.into()),
                source_id: source,
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
}

fn button_scene(actions: serde_json::Value) -> ComponentScene {
    let mut scene = empty_component_scene("buttons");
    scene.objects.push(simple_object("subject", None));
    scene.actions = serde_json::from_value(actions).unwrap();
    attach_visual(
        &mut scene,
        "subject",
        r#"{ "events": [
            { "on": "button_pressed", "action": "jump", "actions": [{ "do": "move", "by": [1, 0, 0], "per_second": false }] },
            { "on": "button_released", "action": "jump", "actions": [{ "do": "move", "by": [0, 1, 0], "per_second": false }] }
        ] }"#,
    );
    scene
}

fn run(scene: &ComponentScene, frames: &[ActionFrame]) -> [f32; 3] {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    for frame in frames {
        engine.step_with_input(&mut runtime, frame).unwrap();
    }
    runtime.object_translation("subject").unwrap()
}

#[test]
fn button_events_fire_once_per_press_and_release_from_every_device_and_replay() {
    let scene = button_scene(json!({
        "jump": {"kind":{"type":"button","keys":["space"],
            "mouse_buttons":["left"],"gamepad_buttons":["south"]}}
    }));
    let mut input = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    let key = PhysicalInput::Key(InputKey::Space);
    let mouse = PhysicalInput::Mouse(MouseButton::Left);
    let pad = PhysicalInput::Gamepad(GamepadButton::South);
    // Down, held, up for each device in turn, then a tap inside one tick.
    let schedule: [&[(PhysicalInput, bool)]; 11] = [
        &[(key, true)],
        &[],
        &[(key, false)],
        &[(mouse, true)],
        &[],
        &[(mouse, false)],
        &[(pad, true)],
        &[],
        &[(pad, false)],
        &[(key, true), (key, false)],
        &[],
    ];
    let mut recorded = Vec::new();
    for events in schedule {
        for (source, pressed) in events {
            input.physical_event(*source, *pressed);
        }
        recorded.push(input.take_snapshot().into_frame());
    }
    let live = run(&scene, &recorded);
    assert_eq!(live, [4.0, 4.0, 0.0], "one press and one release each");
    // The recorded input replays to the same result, as Lua's does.
    let text = serde_json::to_string(&recorded).unwrap();
    let replayed: Vec<ActionFrame> = serde_json::from_str(&text).unwrap();
    assert_eq!(run(&scene, &replayed), live);
}

#[test]
fn button_triggered_fires_once_when_a_hold_completes() {
    let mut scene = empty_component_scene("hold");
    scene.objects.push(simple_object("subject", None));
    scene.actions = serde_json::from_value(json!({
        "charge": {"kind":{"type":"button","keys":["space"]},
                   "interaction":{"type":"hold","seconds":0.1}}
    }))
    .unwrap();
    attach_visual(
        &mut scene,
        "subject",
        r#"{ "events": [
            { "on": "button_triggered", "action": "charge", "actions": [{ "do": "move", "by": [1, 0, 0], "per_second": false }] }
        ] }"#,
    );
    let mut input = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    let mut frames = Vec::new();
    let mut positions = Vec::new();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for tick in 1..=20 {
        if tick == 1 {
            input.key_event(InputKey::Space, true);
        }
        let frame = input.take_snapshot().into_frame();
        engine.step_with_input(&mut runtime, &frame).unwrap();
        frames.push(frame);
        positions.push(runtime.object_translation("subject").unwrap()[0]);
    }
    // Six ticks of 1/60 s after the press: once, at tick 7, while held.
    assert_eq!(positions[5], 0.0);
    assert_eq!(positions[6], 1.0);
    assert_eq!(positions[19], 1.0);
    assert_eq!(run(&scene, &frames), [1.0, 0.0, 0.0]);
}

#[test]
fn button_events_respect_control_sets() {
    let mut scene = button_scene(json!({
        "jump": {"set":"walk","kind":{"type":"button","keys":["space"]}}
    }));
    scene.objects.push(simple_object("menu", None));
    attach_file_script(
        &mut scene,
        "menu",
        "menu-script",
        "menu-source",
        "Assets/menu.lua",
        r#"local ticks = 0
        return {on_update=function(t, _, _, h)
            ticks = ticks + 1
            if ticks == 1 then h.disable_control_set("walk") end
            if ticks == 4 then h.enable_control_set("walk") end
        end}"#,
        BTreeMap::new(),
    );
    let mut input = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    let mut frames = Vec::new();
    // Off from tick 2: a press and release there do nothing. On again from
    // tick 5: the next press moves.
    for (tick, event) in [None, None, Some(true), Some(false), None, Some(true)]
        .into_iter()
        .enumerate()
    {
        if let Some(pressed) = event {
            input.key_event(InputKey::Space, pressed);
        }
        let _ = tick;
        frames.push(input.take_snapshot().into_frame());
    }
    assert_eq!(run(&scene, &frames), [1.0, 0.0, 0.0]);
}

#[test]
fn an_unknown_button_action_is_a_named_error() {
    let scene = button_scene(json!({"fire": {"kind":{"type":"button","keys":["space"]}}}));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error.message.contains("unknown input action 'jump'"),
        "{}",
        error.message
    );
}

fn take_logs(runtime: &mut crate::Runtime, into: &mut Vec<String>) {
    into.extend(
        runtime
            .take_script_logs()
            .into_iter()
            .map(|log| format!("{:?} {}", log.level, log.message)),
    );
}

pub(crate) fn run_logged(scene: &ComponentScene, ticks: usize) -> ([f32; 3], Vec<String>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut logs = Vec::new();
    take_logs(&mut runtime, &mut logs);
    for _ in 0..ticks {
        engine
            .step_with_input(&mut runtime, &ActionFrame::default())
            .unwrap();
        take_logs(&mut runtime, &mut logs);
    }
    (runtime.object_translation("subject").unwrap(), logs)
}

pub(crate) fn subject_with(json: &str) -> ComponentScene {
    let mut scene = empty_component_scene("loops");
    scene.objects.push(simple_object("subject", None));
    attach_visual(&mut scene, "subject", json);
    scene
}

#[test]
fn repeat_runs_its_count_with_index_from_one() {
    // 1 + 2 + 3, then 1 + 2 for 2.5 times, then nothing for 0 and -1 times.
    let scene = subject_with(
        r#"{ "events": [{ "on": "start", "actions": [
            { "do": "repeat", "times": 3, "actions": [{ "do": "move", "by": [{ "get": "index" }, 0, 0], "per_second": false }] },
            { "do": "repeat", "times": 2.5, "actions": [{ "do": "move", "by": [0, { "get": "index" }, 0], "per_second": false }] },
            { "do": "repeat", "times": 0, "actions": [{ "do": "move", "by": [0, 0, 1], "per_second": false }] },
            { "do": "repeat", "times": -1, "actions": [{ "do": "move", "by": [0, 0, 1], "per_second": false }] }
        ] }] }"#,
    );
    let (position, logs) = run_logged(&scene, 1);
    assert_eq!(position, [6.0, 3.0, 0.0]);
    assert!(logs.is_empty(), "{logs:?}");
}

#[test]
fn a_loop_that_never_ends_stops_at_the_step_limit_with_one_warning() {
    let scene = subject_with(
        r#"{ "variables": [{ "name": "count", "value": 0 }], "events": [{ "on": "update", "actions": [
            { "do": "set", "var": "count", "value": 0 },
            { "do": "while", "condition": true, "actions": [{ "do": "add", "var": "count", "value": 1 }] },
            { "do": "set_position", "value": [{ "var": "count" }, 0, 0] }
        ] }] }"#,
    );
    let (position, logs) = run_logged(&scene, 3);
    // The event goes on after the loop, every tick, and warns once.
    assert_eq!(position, [10_000.0, 0.0, 0.0]);
    assert_eq!(
        logs,
        ["Warning On Update › While (events[0].actions[1]): stopped after 10000 loop steps in one tick"]
    );
}

#[test]
fn a_wait_inside_a_loop_starts_the_step_count_again() {
    // 3 × 6000 steps is over the limit in one go, but each Wait starts a new
    // count. Each step adds 0.5, so the position stays inside the scene limits.
    let scene = subject_with(
        r#"{ "variables": [{ "name": "count", "value": 0 }], "events": [{ "on": "start", "actions": [
            { "do": "repeat", "times": 3, "actions": [
                { "do": "repeat", "times": 6000, "actions": [{ "do": "add", "var": "count", "value": 0.5 }] },
                { "do": "wait", "seconds": 0 }
            ] },
            { "do": "set_position", "value": [{ "var": "count" }, 0, 0] }
        ] }] }"#,
    );
    let (position, logs) = run_logged(&scene, 8);
    assert_eq!(position, [9_000.0, 0.0, 0.0]);
    assert!(logs.is_empty(), "{logs:?}");
}

fn logs_of(json: &str, ticks: usize) -> Vec<String> {
    run_logged(&subject_with(json), ticks).1
}

#[test]
fn calculations_follow_the_stated_rules() {
    let calcs = [
        (r#"{ "calc": "add", "args": [1, 2] }"#, "3"),
        (r#"{ "calc": "subtract", "args": [5, 7] }"#, "-2"),
        (
            r#"{ "calc": "multiply", "args": [{ "var": "speed" }, 2] }"#,
            "5",
        ),
        (r#"{ "calc": "divide", "args": [7, 2] }"#, "3.5"),
        (r#"{ "calc": "remainder", "args": [-7, 3] }"#, "2"),
        (r#"{ "calc": "min", "args": [4, -1] }"#, "-1"),
        (r#"{ "calc": "max", "args": [4, -1] }"#, "4"),
        (r#"{ "calc": "abs", "args": [-4] }"#, "4"),
        (r#"{ "calc": "round", "args": [2.5] }"#, "3"),
        (r#"{ "calc": "round", "args": [-2.5] }"#, "-3"),
        (r#"{ "calc": "floor", "args": [-1.5] }"#, "-2"),
        (r#"{ "calc": "ceil", "args": [1.2] }"#, "2"),
        (r#"{ "calc": "clamp", "args": [15, 0, 10] }"#, "10"),
        (r#"{ "calc": "clamp", "args": [5, 10, 0] }"#, "10"),
        (r#"{ "calc": "length", "args": [[3, 4, 0]] }"#, "5"),
        (
            r#"{ "calc": "distance", "args": [[1, 1, 1], [4, 5, 1]] }"#,
            "5",
        ),
        (r#"{ "calc": "dot", "args": [[1, 2, 3], [4, 5, 6]] }"#, "32"),
        (r#"{ "calc": "normalize", "args": [[0, 3, 0]] }"#, "0, 1, 0"),
        (r#"{ "calc": "scale", "args": [[1, 2, 3], 2] }"#, "2, 4, 6"),
        (
            r#"{ "calc": "add", "args": [[1, 2, 3], [1, 1, 1]] }"#,
            "2, 3, 4",
        ),
        (
            r#"{ "calc": "subtract", "args": [[1, 2, 3], [1, 1, 1]] }"#,
            "0, 1, 2",
        ),
        (
            r#"{ "calc": "add", "args": [{ "calc": "multiply", "args": [{ "var": "speed" }, 2] }, 1] }"#,
            "6",
        ),
    ];
    let actions = calcs
        .iter()
        .map(|(calc, _)| format!(r#"{{ "do": "log", "message": {calc} }}"#))
        .collect::<Vec<_>>()
        .join(", ");
    let logs = logs_of(
        &format!(
            r#"{{ "variables": [{{ "name": "speed", "value": 2.5 }}],
                "events": [{{ "on": "start", "actions": [{actions}] }}] }}"#
        ),
        1,
    );
    let expected: Vec<String> = calcs
        .iter()
        .map(|(_, text)| format!("Info {text}"))
        .collect();
    assert_eq!(logs, expected);
}

#[test]
fn division_by_zero_and_non_finite_results_give_zero_with_one_warning() {
    let logs = logs_of(
        r#"{ "variables": [{ "name": "zero", "value": 0 }], "events": [{ "on": "update", "actions": [
            { "do": "log", "message": { "calc": "divide", "args": [1, { "var": "zero" }] } },
            { "do": "log", "message": { "calc": "remainder", "args": [1, { "var": "zero" }] } },
            { "do": "log", "message": { "calc": "multiply", "args": [1e308, 10] } },
            { "do": "log", "message": { "calc": "normalize", "args": [[0, 0, 0]] } }
        ] }] }"#,
        2,
    );
    let tick = ["Info 0", "Info 0", "Info 0", "Info 0, 0, 0"];
    let warnings = [
        "Warning On Update › Log (events[0].actions[0].message): division by zero; using 0",
        "Warning On Update › Log (events[0].actions[1].message): remainder by zero; using 0",
        "Warning On Update › Log (events[0].actions[2].message): the result is not a finite number; using 0",
        "Warning On Update › Log (events[0].actions[3].message): cannot normalize a zero vector; using [0, 0, 0]",
    ];
    // The first tick warns once per place; the second only logs.
    let mut first: Vec<&str> = Vec::new();
    for (value, warning) in tick.iter().zip(warnings) {
        first.push(warning);
        first.push(value);
    }
    let expected: Vec<&str> = first.into_iter().chain(tick).collect();
    assert_eq!(logs, expected);
}

#[test]
fn random_comes_from_the_seeded_random_and_replays_the_same() {
    let json = r#"{ "events": [{ "on": "start", "actions": [
        { "do": "repeat", "times": 5, "actions": [
            { "do": "log", "message": { "calc": "random", "args": [0, 10] } }] }
    ] }] }"#;
    let first = logs_of(json, 1);
    assert_eq!(first.len(), 5);
    for log in &first {
        let value: f64 = log.strip_prefix("Info ").unwrap().parse().unwrap();
        assert!((0.0..10.0).contains(&value), "{log}");
    }
    assert_ne!(first[0], first[1]);
    assert_eq!(logs_of(json, 1), first);
}
