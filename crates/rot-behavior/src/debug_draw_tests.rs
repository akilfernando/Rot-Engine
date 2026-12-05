//! `host.debug`: what each call queues, durations on game time, the cap,
//! bad values, clearing, and that a run is the same with and without it.
use super::*;
use crate::play_check::{
    self, CheckIdentity, Comparison, Expectation, PlayCheck, Selection, Status,
};
use crate::SceneSession;
use rot_scene::debug_draw::{DebugShape, DebugShapeKind, MAX_SHAPES};
use rot_scene::input::{ActionFrame, ActionValue};
use rot_scene::StateValue;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn scene(code: &str) -> ComponentScene {
    scene_with(code, BTreeMap::new())
}

fn scene_with(code: &str, properties: BTreeMap<String, PropertyValue>) -> ComponentScene {
    let mut scene = empty_component_scene("probe");
    scene.objects.push(simple_object("probe", None));
    attach_file_script(
        &mut scene,
        "probe",
        "probe",
        "probe-file",
        "Assets/Probe.lua",
        code,
        properties,
    );
    scene
}

fn start_with(scene: &ComponentScene, debug_draw: bool) -> (Engine, crate::Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_debug_draw(debug_draw);
    let session = SceneSession::new(Vec::new(), "probe".into());
    let runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    (engine, runtime)
}

fn shapes(runtime: &crate::Runtime) -> Vec<DebugShape> {
    runtime
        .draw_frame()
        .debug_shapes()
        .map(|shapes| shapes.shapes.clone())
        .unwrap_or_default()
}

fn warnings(runtime: &crate::Runtime) -> Vec<String> {
    runtime
        .script_logs()
        .iter()
        .filter(|log| log.level == ScriptLogLevel::Warning)
        .map(|log| log.message.clone())
        .collect()
}

#[test]
fn each_call_queues_the_expected_shape() {
    let (_, runtime) = start_with(
        &scene(
            r#"return { on_start = function(_, _, host)
                host.debug.line({0, 1, 2}, {3, 4, 5})
                host.debug.ray({1, 0, 0}, {0, 2, 0}, { color = {1, 0, 0} })
                host.debug.box({0, 0, 0}, {1, 2, 3}, { depth_test = true, color = {0, 1, 0, 0.5} })
                host.debug.sphere({1, 1, 1}, 0.5, { duration = 2 })
                host.debug.text({0, 2, 0}, "hit", { color = {2, -1, 0.25} })
                host.debug.line({1, 2}, {3, 4})
                host.debug.text({0, 0, 0}, string.rep("é", 200))
            end }"#,
        ),
        true,
    );
    let white = [1.0; 4];
    let on_top = |kind, color| DebugShape {
        kind,
        color,
        depth_test: false,
    };
    let drawn = shapes(&runtime);
    assert_eq!(
        drawn[..6],
        [
            on_top(
                DebugShapeKind::Line {
                    from: [0.0, 1.0, 2.0],
                    to: [3.0, 4.0, 5.0],
                },
                white,
            ),
            on_top(
                DebugShapeKind::Ray {
                    origin: [1.0, 0.0, 0.0],
                    direction: [0.0, 2.0, 0.0],
                },
                [1.0, 0.0, 0.0, 1.0],
            ),
            DebugShape {
                kind: DebugShapeKind::Box {
                    center: [0.0; 3],
                    size: [1.0, 2.0, 3.0],
                },
                color: [0.0, 1.0, 0.0, 0.5],
                depth_test: true,
            },
            on_top(
                DebugShapeKind::Sphere {
                    center: [1.0; 3],
                    radius: 0.5,
                },
                white,
            ),
            // Colour channels are clamped to 0..1.
            on_top(
                DebugShapeKind::Text {
                    position: [0.0, 2.0, 0.0],
                    text: "hit".into(),
                },
                [1.0, 0.0, 0.25, 1.0],
            ),
            // Two numbers are a point on the 2D plane.
            on_top(
                DebugShapeKind::Line {
                    from: [1.0, 2.0, 0.0],
                    to: [3.0, 4.0, 0.0],
                },
                white,
            ),
        ]
    );
    // A long label is cut at a character boundary within 256 bytes.
    let DebugShapeKind::Text { text, .. } = &drawn[6].kind else {
        panic!("{:?}", drawn[6]);
    };
    assert_eq!(text.len(), 256);
    assert!(warnings(&runtime).is_empty(), "{:?}", warnings(&runtime));
}

#[test]
fn durations_count_game_time_and_expire_on_the_right_tick() {
    // One-tick shapes every tick; a one-second sphere at tick 1 only.
    let code = r#"return { on_update = function(_, _, _, host)
        host.debug.line({0, 0, 0}, {host.frame(), 0, 0})
        if host.frame() == 1 then
            host.debug.sphere({0, 0, 0}, 1, { duration = 1 })
        end
        if host.frame() == 70 then
            host.set_time_scale(0)
            host.debug.box({0, 0, 0}, {1, 1, 1}, { duration = 0.5 })
        end
    end }"#;
    let (mut engine, mut runtime) = start_with(&scene(code), true);
    assert!(runtime.draw_frame().debug_shapes().is_none());
    let sphere = |runtime: &crate::Runtime| {
        shapes(runtime)
            .iter()
            .any(|shape| matches!(shape.kind, DebugShapeKind::Sphere { .. }))
    };
    let mut shown = Vec::new();
    for _ in 0..62 {
        engine.step(&mut runtime).unwrap();
        // A one-tick line only from this tick.
        let lines: Vec<_> = shapes(&runtime)
            .into_iter()
            .filter(|shape| matches!(shape.kind, DebugShapeKind::Line { .. }))
            .collect();
        assert_eq!(lines.len(), 1, "tick {}", runtime.tick());
        let DebugShapeKind::Line { to, .. } = lines[0].kind else {
            unreachable!()
        };
        assert_eq!(to[0], runtime.tick() as f32);
        if sphere(&runtime) {
            shown.push(runtime.tick());
        }
    }
    // One second at 60 ticks a second: ticks 1 to 60.
    assert_eq!(shown, (1..=60).collect::<Vec<_>>());

    // Paused: nothing steps, so nothing expires.
    let held = shapes(&runtime);
    assert_eq!(held.len(), 1);
    assert_eq!(shapes(&runtime), held);

    // At time scale 0 game time stands still and updates stop: the timed
    // box stays while the last one-tick line goes at the next tick.
    for _ in 62..70 {
        engine.step(&mut runtime).unwrap();
    }
    for _ in 0..90 {
        engine.step(&mut runtime).unwrap();
        let kinds: Vec<_> = shapes(&runtime)
            .into_iter()
            .map(|shape| shape.kind)
            .collect();
        assert!(
            matches!(kinds[..], [DebugShapeKind::Box { .. }]),
            "tick {}: {kinds:?}",
            runtime.tick()
        );
    }
}

#[test]
fn the_cap_drops_further_shapes_with_one_warning() {
    let code = r#"return { on_update = function(_, _, _, host)
        for i = 1, 2100 do host.debug.line({0, 0, 0}, {i, 0, 0}) end
        host.log("still running")
    end }"#;
    let (mut engine, mut runtime) = start_with(&scene(code), true);
    let mut cap_warnings = Vec::new();
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(shapes(&runtime).len(), MAX_SHAPES);
        cap_warnings.extend(warnings(&runtime));
        assert!(runtime
            .script_logs()
            .iter()
            .any(|log| log.message == "still running"));
    }
    assert_eq!(cap_warnings.len(), 1, "{cap_warnings:?}");
    assert!(cap_warnings[0].contains("2048 shapes"), "{cap_warnings:?}");

    // Shapes that last count against the next frames too.
    let code = r#"return { on_update = function(_, _, _, host)
        for i = 1, 1500 do host.debug.line({0, 0, 0}, {i, 0, 0}, { duration = 10 }) end
    end }"#;
    let (mut engine, mut runtime) = start_with(&scene(code), true);
    engine.step(&mut runtime).unwrap();
    assert_eq!(shapes(&runtime).len(), 1500);
    engine.step(&mut runtime).unwrap();
    assert_eq!(shapes(&runtime).len(), MAX_SHAPES);
    assert_eq!(warnings(&runtime).len(), 1);
}

#[test]
fn bad_values_are_skipped_with_one_warning_naming_the_script() {
    let code = r#"return { on_update = function(_, _, _, host)
        host.debug.line({0, 0, 0}, {0/0, 0, 0})
        host.debug.line({1/0, 0, 0}, {0, 0, 0})
        host.debug.ray({0, 0, 0}, {2e6, 0, 0})
        host.debug.box({0, 0, 0}, {-1, 1, 1})
        host.debug.sphere({0, 0, 0}, -1)
        host.debug.sphere({0, 0, 0}, "big")
        host.debug.line("here", {0, 0, 0})
        host.debug.line({0, 0, 0, 0}, {0, 0, 0})
        host.debug.line({0, 0, 0}, {1, 1, 1}, { duration = -1 })
        host.debug.line({0, 0, 0}, {1, 1, 1}, { duration = 0/0 })
        host.debug.line({0, 0, 0}, {1, 1, 1}, { color = {0/0, 0, 0} })
        host.debug.line({0, 0, 0}, {1, 1, 1}, { depth_test = "yes" })
        host.debug.line({0, 0, 0}, {1, 1, 1}, 5)
        host.debug.text({0, 0, 0}, {})
        host.debug.line({0, 0, 0}, {1, 1, 1}, { duration = 1e9 })
        host.log("after")
    end }"#;
    let (mut engine, mut runtime) = start_with(&scene(code), true);
    engine.step(&mut runtime).unwrap();
    // Only the last line is good; its duration is shortened to 600 s.
    assert_eq!(shapes(&runtime).len(), 1);
    let warned = warnings(&runtime);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(
        warned[0].starts_with("host.debug.line: the end has a value that is not a finite number")
            && warned[0].contains("Assets/Probe.lua"),
        "{warned:?}"
    );
    let log = runtime
        .script_logs()
        .iter()
        .find(|log| log.level == ScriptLogLevel::Warning)
        .unwrap();
    assert_eq!(
        log.location
            .as_ref()
            .map(|(source, line)| (source.as_str(), *line)),
        Some(("probe-file", 2))
    );
    assert!(runtime
        .script_logs()
        .iter()
        .any(|log| log.message == "after"));
    engine.step(&mut runtime).unwrap();
    assert!(warnings(&runtime).is_empty());
    for _ in 0..599 * 60 {
        engine.step(&mut runtime).unwrap();
    }
    assert!(!shapes(&runtime).is_empty());
}

#[test]
fn shapes_clear_on_reset_on_a_scene_change_and_in_a_new_play() {
    let code = r#"return { on_start = function(_, _, host)
        host.debug.sphere({0, 0, 0}, 1, { duration = 100 })
        host.debug.line({0, 0, 0}, {0/0, 0, 0})
    end }"#;
    let first = scene(code);
    let (mut engine, mut runtime) = start_with(&first, true);
    engine.step(&mut runtime).unwrap();
    assert_eq!(shapes(&runtime).len(), 1);

    // A scene change starts without the old scene's shapes, and the
    // session's warning is not repeated.
    let next = scene("return { on_update = function(_, _, _, host) host.debug.line({0, 0, 0}, {0/0, 0, 0}) end }");
    let session = runtime.scene_session_for("next".into());
    let mut loaded = engine
        .reset_component_with_session(&next, 0, false, session)
        .unwrap();
    assert!(loaded.draw_frame().debug_shapes().is_none());
    engine.step(&mut loaded).unwrap();
    assert!(loaded.draw_frame().debug_shapes().is_none());
    assert!(warnings(&loaded).is_empty());

    // Stop ends the runtime; the next Play starts empty and warns again.
    let (entries, error) = engine.stop_components(&loaded);
    assert!(error.is_none(), "{entries:?}");
    let session = SceneSession::new(Vec::new(), "probe".into());
    let replay = engine
        .reset_component_with_session(&first, 0, false, session)
        .unwrap();
    assert_eq!(shapes(&replay).len(), 1);
    assert_eq!(warnings(&replay).len(), 1);
}

/// A game whose state depends on every tick: a mover, random numbers and
/// physics, with or without draw calls.
fn game(draw: bool) -> ComponentScene {
    let calls = if draw {
        r#"host.debug.ray(t.translation, {0, -1, 0}, { color = {1, 0, 0}, duration = 0.5 })
           host.debug.sphere(t.translation, 0.5, { depth_test = true })
           host.debug.text(t.translation, "x " .. t.translation[1])
           host.debug.line({0, 0, 0}, {0/0, 0, 0})
           for i = 1, 2100 do host.debug.box({0, 0, 0}, {i, i, i}) end"#
    } else {
        ""
    };
    let code = format!(
        r#"return {{ on_update = function(t, _, dt, host)
            t.translation[1] = t.translation[1] + host.axis("move") * dt + math.random() * 0.01
            {calls}
        end }}"#
    );
    let mut scene = scene(&code);
    scene.actions = serde_json::from_value(serde_json::json!({
        "move": {"kind":{"type":"axis1d","negative":["a"],"positive":["d"]}}
    }))
    .unwrap();
    scene
}

fn input(tick: u64) -> ActionFrame {
    ActionFrame(BTreeMap::from([(
        "move".into(),
        ActionValue::Axis1d {
            value: [1.0, -1.0, 0.0][tick as usize % 3],
        },
    )]))
}

#[test]
fn a_replay_is_the_same_with_and_without_draw_calls() {
    let run = |draw: bool, enabled: bool| {
        let (mut engine, mut runtime) = start_with(&game(draw), enabled);
        let mut poses = Vec::new();
        for tick in 0..120 {
            engine
                .step_with_pointer_input(&mut runtime, &input(tick), None)
                .unwrap();
            poses.push(runtime.component_transforms().unwrap().to_vec());
        }
        (poses, runtime.tick(), shapes(&runtime).len())
    };
    let plain = run(false, true);
    let drawing = run(true, true);
    let off = run(true, false);
    assert_eq!(drawing.0, plain.0);
    assert_eq!(off.0, plain.0);
    assert_eq!((plain.1, drawing.1, off.1), (120, 120, 120));
    assert_eq!(drawing.2, MAX_SHAPES);
    assert_eq!(off.2, 0);
}

#[test]
fn a_play_check_is_the_same_with_and_without_draw_calls() {
    let reports: Vec<_> = [false, true]
        .into_iter()
        .map(|draw| {
            let scene = game(draw);
            let identity = CheckIdentity::for_saved_scene(
                "a".repeat(64),
                &scene.actions,
                "b".repeat(64),
                16_666_667,
            )
            .unwrap();
            let case = PlayCheck {
                format: play_check::FORMAT.into(),
                version: play_check::VERSION,
                name: "Debug draw".into(),
                identity: identity.clone(),
                frames: (0..30).map(input).collect(),
                expectations: vec![Expectation {
                    select: Selection::Translation {
                        object_id: "probe".into(),
                    },
                    comparison: Comparison::Equals {
                        expected: StateValue::Vec3([0.0, 0.0, 0.0]),
                        tolerance: Some(1000.0),
                    },
                }],
                scene_load: None,
            };
            play_check::run_component(
                &scene,
                &case,
                identity,
                &Default::default(),
                Arc::new(AtomicBool::new(false)),
            )
        })
        .collect();
    assert_eq!(reports[0].status, Status::Passed, "{:?}", reports[0]);
    assert_eq!(
        serde_json::to_value(&reports[0]).unwrap(),
        serde_json::to_value(&reports[1]).unwrap()
    );
}

#[test]
fn with_debug_drawing_off_calls_queue_nothing_and_grow_no_memory() {
    // Each tick makes `calls` rounds of every call with values made once.
    let code = r#"local a, b, size, options = {0, 0, 0}, {1, 1, 1}, {1, 1, 1}, { color = {1, 0, 0}, duration = 1 }
        return { properties = { calls = 10 }, on_update = function(_, properties, _, host)
            for i = 1, properties.calls do
                host.debug.line(a, b, options)
                host.debug.ray(a, b)
                host.debug.box(a, size, options)
                host.debug.sphere(a, 1)
                host.debug.text(a, "label")
            end
        end }"#;
    // The Lua heap a tick grows by with collection stopped: every byte the
    // interpreter allocates for a call, its arguments and its frames.
    let growth = |calls: f64, enabled: bool| {
        let scene = scene_with(
            code,
            BTreeMap::from([("calls".into(), PropertyValue::Number(calls))]),
        );
        let (mut engine, mut runtime) = start_with(&scene, enabled);
        for _ in 0..3 {
            engine.step(&mut runtime).unwrap();
        }
        engine.lua.gc_collect().unwrap();
        engine.lua.gc_stop();
        let before = engine.lua.used_memory();
        engine.step(&mut runtime).unwrap();
        let grown = engine.lua.used_memory() as i64 - before as i64;
        engine.lua.gc_restart();
        (grown, shapes(&runtime).len())
    };
    let (few, few_shapes) = growth(10.0, false);
    let (many, many_shapes) = growth(10_000.0, false);
    assert_eq!((few_shapes, many_shapes), (0, 0));
    // 49,950 more calls grow the heap by nothing.
    assert_eq!(few, many, "10 rounds grew {few} bytes, 10,000 grew {many}");
    // With drawing on the same calls queue shapes.
    // Four ticks: 20 one-second shapes a tick last, 30 one-tick ones show.
    let (_, on) = growth(10.0, true);
    assert_eq!(on, 4 * 20 + 30);
}

#[test]
fn log_path_is_nil_until_the_player_sets_it() {
    let code = r#"return { on_start = function(_, _, host)
        host.log(tostring(host.log_path()))
    end }"#;
    let (_, runtime) = start_with(&scene(code), true);
    assert_eq!(runtime.script_logs()[0].message, "nil");
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_log_path(Some("/data/Yard/logs/player.log".into()));
    let session = SceneSession::new(Vec::new(), "probe".into());
    let runtime = engine
        .reset_component_with_session(&scene(code), 0, false, session)
        .unwrap();
    assert_eq!(
        runtime.script_logs()[0].message,
        "/data/Yard/logs/player.log"
    );
}
