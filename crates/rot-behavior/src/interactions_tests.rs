//! Hold, Tap and Double Tap through the real tick and Lua `host.button`.
use std::collections::BTreeMap;

use rot_scene::component_scene::ComponentScene;
use rot_scene::input::{ActionFrame, InputDevices, InputKey, KeyEventAccumulator};
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime};

/// Counts triggers in x, keeps the last progress in y and the frame of the
/// last trigger in z. `before` runs at the top of on_update.
fn scene(interaction: serde_json::Value, before: &str) -> ComponentScene {
    let mut action = json!({"set":"walk","kind":{"type":"button","keys":["space"]}});
    if !interaction.is_null() {
        action["interaction"] = interaction;
    }
    let mut scene = empty_component_scene("interactions");
    scene.objects.push(simple_object("subject", None));
    scene.actions = serde_json::from_value(json!({ "act": action })).unwrap();
    attach_file_script(
        &mut scene,
        "subject",
        "input-script",
        "input-source",
        "Assets/input.lua",
        &format!(
            r#"return {{on_update=function(t, _, _, h)
                {before}
                local b = h.button("act")
                if b.triggered then
                    t.translation[1] = t.translation[1] + 1
                    t.translation[3] = h.frame()
                end
                t.translation[2] = b.progress
            end}}"#
        ),
        BTreeMap::new(),
    );
    scene
}

/// One button state per tick: `.` at rest, `v` pressed, `-` held, `^`
/// released, `t` a tap inside one tick, `x` held dropped with no release.
fn frames(script: &str) -> Vec<ActionFrame> {
    script
        .chars()
        .map(|c| {
            let (held, pressed, released) = match c {
                '.' | 'x' => (false, false, false),
                'v' => (true, true, false),
                '-' => (true, false, false),
                '^' => (false, false, true),
                't' => (false, true, true),
                other => panic!("{other}"),
            };
            serde_json::from_value(
                json!({"act":{"type":"button","held":held,"pressed":pressed,"released":released}}),
            )
            .unwrap()
        })
        .collect()
}

fn run_frames(scene: &ComponentScene, frames: &[ActionFrame]) -> (Runtime, Engine) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    for frame in frames {
        engine.step_with_input(&mut runtime, frame).unwrap();
    }
    (runtime, engine)
}

fn run(interaction: serde_json::Value, script: &str) -> [f32; 3] {
    let (runtime, _) = run_frames(&scene(interaction, ""), &frames(script));
    runtime.object_translation("subject").unwrap()
}

const HOLD: fn() -> serde_json::Value = || json!({"type":"hold","seconds":0.1});
const TAP: fn() -> serde_json::Value = || json!({"type":"tap","seconds":0.1});
const DOUBLE: fn() -> serde_json::Value = || json!({"type":"double_tap","seconds":0.1});

#[test]
fn a_hold_triggers_once_after_its_time_with_progress() {
    // 0.1 s is six ticks: pressed at frame 1, triggered at frame 7.
    let [count, progress, at] = run(HOLD(), "v-----------------");
    assert_eq!((count, progress, at), (1.0, 1.0, 7.0));
    let [count, progress, _] = run(HOLD(), "v--");
    assert_eq!(count, 0.0);
    assert!((progress - 2.0 / 6.0).abs() < 1e-6, "{progress}");
    // Released early: no trigger, progress back to 0.
    assert_eq!(run(HOLD(), "v---^......."), [0.0, 0.0, 0.0]);
    // Two long holds trigger twice.
    assert_eq!(run(HOLD(), "v-------^v-------^")[0], 2.0);
}

#[test]
fn a_tap_triggers_at_a_quick_release_only() {
    assert_eq!(run(TAP(), "v--^..."), [1.0, 0.0, 4.0]);
    assert_eq!(
        run(TAP(), "..t..."),
        [1.0, 0.0, 3.0],
        "a tap inside one tick"
    );
    assert_eq!(run(TAP(), "v----------^.")[0], 0.0, "held too long");
    // A dropped hold never taps, even when released quickly after.
    assert_eq!(run(TAP(), "v-x^..")[0], 0.0);
    assert_eq!(run(TAP(), "v-x...")[0], 0.0);
}

#[test]
fn a_double_tap_triggers_at_the_second_quick_press() {
    assert_eq!(run(DOUBLE(), "v^.v^...."), [1.0, 0.0, 4.0]);
    assert_eq!(run(DOUBLE(), "tt......")[0], 1.0);
    assert_eq!(run(DOUBLE(), "v^.....v^...")[0], 0.0, "too slow");
    // A third press starts again rather than triggering twice.
    assert_eq!(run(DOUBLE(), "ttt....")[0], 1.0);
    assert_eq!(run(DOUBLE(), "tttt....")[0], 2.0);
    // A dropped press in between cancels.
    assert_eq!(run(DOUBLE(), "vx.t....")[0], 0.0);
}

#[test]
fn a_plain_button_triggers_at_its_press() {
    assert_eq!(run(serde_json::Value::Null, "v--^.t."), [2.0, 0.0, 6.0]);
}

#[test]
fn held_pressed_and_released_are_unchanged_and_replay_the_same() {
    let reader = |interaction| {
        let mut scene = scene(interaction, "");
        scene.objects.push(simple_object("edges", None));
        attach_file_script(
            &mut scene,
            "edges",
            "edges-script",
            "edges-source",
            "Assets/edges.lua",
            r#"return {on_update=function(t, _, _, h)
                local b = h.button("act")
                if b.held then t.translation[1] = t.translation[1] + 1 end
                if b.pressed then t.translation[2] = t.translation[2] + 1 end
                if b.released then t.translation[3] = t.translation[3] + 1 end
            end}"#,
            BTreeMap::new(),
        );
        scene
    };
    // Native input, a cancel included, recorded and replayed.
    let mut keys = KeyEventAccumulator::new(reader(HOLD()).actions.clone()).unwrap();
    let mut recorded = Vec::new();
    for tick in 0..30 {
        match tick {
            1 | 20 => keys.key_event(InputKey::Space, true),
            12 => keys.key_event(InputKey::Space, false),
            24 => keys.cancel(),
            _ => {}
        }
        recorded.push(keys.take_snapshot().into_frame());
    }
    let text = serde_json::to_string(&recorded).unwrap();
    let replayed: Vec<ActionFrame> = serde_json::from_str(&text).unwrap();
    let result = |scene: &ComponentScene, frames: &[ActionFrame]| {
        let (runtime, _) = run_frames(scene, frames);
        (
            runtime.object_translation("subject").unwrap(),
            runtime.object_translation("edges").unwrap(),
        )
    };
    let live = result(&reader(HOLD()), &recorded);
    assert_eq!(
        live.0[0], 1.0,
        "the first hold triggers; the cancelled one not"
    );
    assert_eq!(result(&reader(HOLD()), &replayed), live);
    let plain = result(&reader(serde_json::Value::Null), &recorded);
    assert_eq!(plain.1, live.1, "held, pressed and released as before");
}

#[test]
fn a_hold_completes_at_time_scale_zero() {
    // Updates stop at time scale 0; a coroutine on unscaled time reads it.
    let mut scene = empty_component_scene("interactions-paused");
    scene.objects.push(simple_object("subject", None));
    scene.actions = serde_json::from_value(json!({
        "act": {"kind":{"type":"button","keys":["space"]},"interaction":{"type":"hold","seconds":0.1}}
    }))
    .unwrap();
    attach_file_script(
        &mut scene,
        "subject",
        "input-script",
        "input-source",
        "Assets/input.lua",
        r#"return {on_start=function(t, _, h)
            h.set_time_scale(0)
            h.start_coroutine(function()
                while true do
                    if h.button("act").triggered then h.log("held at " .. h.frame()) end
                    h.wait_unscaled(1 / 60)
                end
            end)
        end}"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut logs = Vec::new();
    for frame in frames("v------------") {
        engine.step_with_input(&mut runtime, &frame).unwrap();
        logs.extend(runtime.script_logs().iter().map(|log| log.message.clone()));
    }
    assert_eq!(logs, ["held at 7"]);
}

#[test]
fn a_canvas_event_step_or_a_set_turned_off_neither_advances_nor_triggers() {
    let scene_plain = scene(HOLD(), "");
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene_plain, 0).unwrap();
    let ticks = frames("v------");
    for frame in &ticks[..6] {
        engine.step_with_input(&mut runtime, frame).unwrap();
    }
    // Canvas-event steps carry a neutral frame and do not advance time.
    for _ in 0..10 {
        assert!(engine
            .dispatch_game_ui(
                &mut runtime,
                &rot_scene::game_ui::UiInput::CancelCapture,
                &InputDevices::default(),
            )
            .unwrap());
    }
    assert_eq!(runtime.object_translation("subject").unwrap()[0], 0.0);
    engine.step_with_input(&mut runtime, &ticks[6]).unwrap();
    let [count, progress, at] = runtime.object_translation("subject").unwrap();
    assert_eq!((count, progress, at), (1.0, 1.0, 7.0), "still six ticks");

    // The set is off from the first tick: the hold never runs.
    let off = scene(
        HOLD(),
        r#"if h.frame() == 1 then h.disable_control_set("walk") end"#,
    );
    let (runtime, _) = run_frames(&off, &frames("v------------------"));
    assert_eq!(runtime.object_translation("subject").unwrap(), [0.0; 3]);
}
