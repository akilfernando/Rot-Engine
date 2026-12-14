//! Game Variables: shared by every script, staged and committed with the
//! tick, carried across scene loads and back at their defaults in a new
//! session.
use std::collections::BTreeMap;

use rot_scene::component_scene::ComponentScene;
use rot_scene::game_variables::{GameValue, GameVariable, GameVariableType};
use rot_scene::input::{ActionFrame, InputKey, KeyEventAccumulator};
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::visual_script_flow_tests::attach_visual;
use crate::{Engine, Limits, Runtime, SceneRequest, SceneSession};

fn variables() -> Vec<GameVariable> {
    vec![
        GameVariable {
            name: "presses".into(),
            ty: GameVariableType::Number,
            default: GameValue::Number(0.0),
        },
        GameVariable {
            name: "door_open".into(),
            ty: GameVariableType::Boolean,
            default: GameValue::Boolean(false),
        },
        GameVariable {
            name: "player".into(),
            ty: GameVariableType::Text,
            default: GameValue::Text("Ana".into()),
        },
    ]
}

fn session(file: &str) -> SceneSession {
    SceneSession::new(
        vec![
            ("a.scene.json".into(), "room-a".into()),
            ("b.scene.json".into(), "room-b".into()),
        ],
        file.into(),
    )
    .with_game_variables(&variables())
}

fn scripted(id: &str, scripts: &[(&str, &str)]) -> ComponentScene {
    let mut scene = empty_component_scene(id);
    for (object, code) in scripts {
        scene.objects.push(simple_object(object, None));
        attach_file_script(
            &mut scene,
            object,
            &format!("{object}-script"),
            &format!("{object}-file"),
            &format!("Assets/{object}.lua"),
            code,
            BTreeMap::new(),
        );
    }
    scene
}

fn logs(runtime: &Runtime) -> Vec<String> {
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

#[test]
fn a_value_set_in_one_scene_is_read_in_the_next_and_a_new_session_starts_at_the_default() {
    let first = scripted(
        "room-a",
        &[(
            "driver",
            r#"return {
                on_start = function(_, _, host)
                    host.vars.set("presses", 3)
                    host.vars.set("door_open", true)
                    host.vars.set("player", "Bo")
                end,
                on_update = function(_, _, _, host)
                    host.vars.set("presses", host.vars.get("presses") + 1)
                    host.load_scene("room-b")
                end,
            }"#,
        )],
    );
    let second = scripted(
        "room-b",
        &[(
            "reader",
            r#"return {
                on_start = function(_, _, host)
                    host.log(tostring(host.vars.get("presses")) .. " "
                        .. tostring(host.vars.get("door_open")) .. " "
                        .. host.vars.get("player"))
                end,
            }"#,
        )],
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&first, 0, false, session("a.scene.json"))
        .unwrap();
    assert_eq!(
        runtime.game_variable("presses"),
        Some(&GameValue::Number(3.0))
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.take_scene_request(),
        Some(SceneRequest::Load("b.scene.json".into()))
    );
    let carried = runtime.scene_session_for("b.scene.json".into());
    assert_eq!(
        carried.game_variable("presses"),
        Some(&GameValue::Number(4.0))
    );
    let mut next_engine = Engine::new(Limits::default()).unwrap();
    let next = next_engine
        .reset_component_with_session(&second, 0, false, carried)
        .unwrap();
    assert_eq!(logs(&next), ["4 true Bo"]);

    // Play starts again: every variable is back at its default.
    let fresh = Engine::new(Limits::default())
        .unwrap()
        .reset_component_with_session(&second, 0, false, session("b.scene.json"))
        .unwrap();
    assert_eq!(logs(&fresh), ["0 false Ana"]);
    assert_eq!(
        fresh.game_variable("player"),
        Some(&GameValue::Text("Ana".into()))
    );
}

#[test]
fn the_later_script_wins_and_changed_reports_once_on_the_next_tick() {
    // Both setters run in the first tick only; the watcher logs every tick.
    let scene = scripted(
        "room-a",
        &[
            (
                "first",
                r#"return { on_update = function(_, _, _, host)
                    if host.frame() == 1 then host.vars.set("presses", 1) end
                end }"#,
            ),
            (
                "second",
                r#"return { on_update = function(_, _, _, host)
                    if host.frame() == 1 then
                        host.log("before " .. host.vars.get("presses"))
                        host.vars.set("presses", 2)
                    end
                end }"#,
            ),
            (
                "watcher",
                r#"return { on_update = function(_, _, _, host)
                    host.log(tostring(host.vars.changed("presses")) .. " "
                        .. tostring(host.vars.changed("player")))
                end }"#,
            ),
        ],
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session("a.scene.json"))
        .unwrap();
    let mut seen = Vec::new();
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
        seen.extend(logs(&runtime));
    }
    // The second script reads the first one's set in the same tick.
    assert_eq!(
        seen,
        ["before 1", "false false", "true false", "false false"]
    );
    assert_eq!(
        runtime.game_variable("presses"),
        Some(&GameValue::Number(2.0))
    );
}

#[test]
fn an_unknown_name_or_a_wrong_type_is_an_error_naming_the_variable() {
    for (call, expected) in [
        (
            r#"host.vars.get("score")"#,
            r#"Game Variable "score" does not exist"#,
        ),
        (
            r#"host.vars.set("score", 1)"#,
            r#"Game Variable "score" does not exist"#,
        ),
        (
            r#"host.vars.changed("score")"#,
            r#"Game Variable "score" does not exist"#,
        ),
        (
            r#"host.vars.set("presses", "three")"#,
            r#"Game Variable "presses" is a number, not text"#,
        ),
        (
            r#"host.vars.set("door_open", 1)"#,
            r#"Game Variable "door_open" is a Boolean, not a number"#,
        ),
        (
            r#"host.vars.set("player", {})"#,
            r#"Game Variable "player" holds a number, Boolean or text, not a table"#,
        ),
        (
            r#"host.vars.set("presses", 0/0)"#,
            r#"Game Variable "presses" needs a finite number"#,
        ),
        (
            r#"host.vars.get(1)"#,
            "host.vars.get takes a Game Variable name",
        ),
        (r#"host.vars.x = 1"#, "read-only"),
    ] {
        let scene = scripted(
            "room-a",
            &[(
                "driver",
                &format!("return {{ on_update = function(_, _, _, host) {call} end }}"),
            )],
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine
            .reset_component_with_session(&scene, 0, false, session("a.scene.json"))
            .unwrap();
        let failure = engine.step(&mut runtime).unwrap_err();
        assert!(failure.message.contains(expected), "{call}: {failure:?}");
    }

    // A tick that fails after a set keeps the committed value.
    let scene = scripted(
        "room-a",
        &[(
            "driver",
            r#"return { on_update = function(_, _, _, host)
                host.vars.set("presses", 9)
                error("stop")
            end }"#,
        )],
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session("a.scene.json"))
        .unwrap();
    assert!(engine.step(&mut runtime).is_err());
    assert_eq!(
        runtime.game_variable("presses"),
        Some(&GameValue::Number(0.0))
    );
}

/// A Visual Script counts presses of `jump` into the `presses` Game
/// Variable, and another object's script reacts to the change.
fn counter_scene() -> ComponentScene {
    let mut scene = empty_component_scene("room-a");
    scene.objects.push(simple_object("button", None));
    scene.objects.push(simple_object("display", None));
    scene.actions = serde_json::from_value(json!({
        "jump": {"kind":{"type":"button","keys":["space"]}}
    }))
    .unwrap();
    attach_visual(
        &mut scene,
        "button",
        r#"{ "events": [
            { "on": "button_pressed", "action": "jump", "actions": [
                { "do": "add_game_variable", "game": "presses", "value": 1 },
                { "do": "set_game_variable", "game": "door_open", "value": true }
            ] }
        ] }"#,
    );
    attach_visual(
        &mut scene,
        "display",
        r#"{ "events": [
            { "on": "game_variable_changed", "game": "presses", "actions": [
                { "do": "log", "message": { "game": "presses", "type": "number" } },
                { "do": "if", "condition": { "game": "door_open", "type": "boolean" },
                  "then": [{ "do": "move", "by": [1, 0, 0], "per_second": false }] }
            ] }
        ] }"#,
    );
    scene
}

fn run_counter(frames: &[ActionFrame]) -> (Vec<String>, Option<GameValue>, [f32; 3]) {
    let scene = counter_scene();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session("a.scene.json"))
        .unwrap();
    let mut seen = Vec::new();
    for frame in frames {
        engine.step_with_input(&mut runtime, frame).unwrap();
        seen.extend(logs(&runtime));
    }
    (
        seen,
        runtime.game_variable("presses").cloned(),
        runtime.object_translation("display").unwrap(),
    )
}

#[test]
fn visual_scripts_add_read_and_react_to_a_game_variable_and_a_replay_matches() {
    let scene = counter_scene();
    let mut input = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    let mut frames = Vec::new();
    // Press on ticks 1 and 4; hold in between.
    for tick in 1..=6 {
        match tick {
            1 | 4 => input.key_event(InputKey::Space, true),
            3 | 6 => input.key_event(InputKey::Space, false),
            _ => {}
        }
        frames.push(input.take_snapshot().into_frame());
    }
    let live = run_counter(&frames);
    // Each press changes the value once; the change event runs on the
    // following tick and reads the committed value.
    assert_eq!(live.0, ["1", "2"]);
    assert_eq!(live.1, Some(GameValue::Number(2.0)));
    assert_eq!(live.2, [2.0, 0.0, 0.0]);
    let text = serde_json::to_string(&frames).unwrap();
    let replayed: Vec<ActionFrame> = serde_json::from_str(&text).unwrap();
    assert_eq!(run_counter(&replayed), live);
}

#[test]
fn a_visual_script_reading_a_game_variable_as_another_type_stops_with_its_name() {
    let mut scene = empty_component_scene("room-a");
    scene.objects.push(simple_object("reader", None));
    attach_visual(
        &mut scene,
        "reader",
        r#"{ "events": [{ "on": "update", "actions": [
            { "do": "log", "message": { "game": "player", "type": "number" } }] }] }"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session("a.scene.json"))
        .unwrap();
    let failure = engine.step(&mut runtime).unwrap_err();
    assert!(
        failure
            .message
            .contains(r#"Game Variable "player" is text, not a number"#),
        "{failure:?}"
    );
    let mut missing = empty_component_scene("room-a");
    missing.objects.push(simple_object("reader", None));
    attach_visual(
        &mut missing,
        "reader",
        r#"{ "events": [{ "on": "update", "actions": [
            { "do": "set_game_variable", "game": "lives", "value": 3 }] }] }"#,
    );
    let mut runtime = engine
        .reset_component_with_session(&missing, 0, false, session("a.scene.json"))
        .unwrap();
    let failure = engine.step(&mut runtime).unwrap_err();
    assert!(
        failure
            .message
            .contains(r#"Game Variable "lives" does not exist"#),
        "{failure:?}"
    );
}

#[test]
fn variable_snapshots_share_storage_until_a_committed_write() {
    let scene = scripted(
        "room-a",
        &[(
            "counter",
            r#"return {on_update=function(_,_,_,h)
        h.vars.set("presses",h.vars.get("presses")+1) end}"#,
        )],
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session("a.scene.json"))
        .unwrap();
    let first = runtime.variable_snapshot();
    assert!(std::sync::Arc::ptr_eq(&first, &runtime.variable_snapshot()));
    engine.step(&mut runtime).unwrap();
    assert_eq!(first.value("presses"), Some(&GameValue::Number(0.0)));
    assert_eq!(
        runtime.variable_snapshot().value("presses"),
        Some(&GameValue::Number(1.0))
    );
}

#[test]
#[ignore = "manual cost probe for publishing worker frames"]
fn variable_frame_cost() {
    use std::{hint::black_box, sync::Arc, time::Instant};
    for count in [0, 3, 64] {
        let data: Vec<_> = (0..count)
            .map(|i| GameVariable {
                name: format!("counter_{i}"),
                ty: GameVariableType::Number,
                default: GameValue::Number(0.0),
            })
            .collect();
        let mut values = Arc::new(crate::GameVars::new(&data));
        let n = 100_000;
        let start = Instant::now();
        for _ in 0..n {
            black_box(Arc::make_mut(&mut values)).begin_tick();
        }
        let base = start.elapsed() / n;
        let start = Instant::now();
        for _ in 0..n {
            black_box(Arc::clone(&values));
        }
        let publish = start.elapsed() / n;
        let start = Instant::now();
        for _ in 0..n {
            let frame = Arc::clone(&values);
            black_box(Arc::make_mut(&mut values)).begin_tick();
            black_box(frame);
        }
        eprintln!(
            "{count} numbers, exclusive {base:?}, publish {publish:?}, retain and write {:?}",
            start.elapsed() / n
        );
    }
}
