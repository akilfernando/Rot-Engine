//! Script reads of 2D actions, raw keys, control sets and gamepad rumble.
use std::collections::BTreeMap;

use rot_scene::component_scene::ComponentScene;
use rot_scene::input::{ActionFrame, InputKey, KeyEventAccumulator};
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits};

fn scene(actions: serde_json::Value, code: &str) -> ComponentScene {
    let mut scene = empty_component_scene("input-host");
    scene.objects.push(simple_object("subject", None));
    scene.actions = serde_json::from_value(actions).unwrap();
    attach_file_script(
        &mut scene,
        "subject",
        "input-script",
        "input-source",
        "Assets/input.lua",
        code,
        BTreeMap::new(),
    );
    scene
}

fn frame(value: serde_json::Value) -> ActionFrame {
    serde_json::from_value(value).unwrap()
}

fn move_actions() -> serde_json::Value {
    json!({
        "move": {"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"],"stick":"left"}},
        "jump": {"kind":{"type":"button","keys":["space"]}}
    })
}

#[test]
fn a_script_reads_a_2d_action_and_the_keyboard_diagonal_has_length_one() {
    let scene = scene(
        move_actions(),
        r#"return {on_update=function(t, _, _, h)
            local x, y = h.axis2d("move")
            t.translation[1] = x
            t.translation[2] = y
            t.translation[3] = math.sqrt(x * x + y * y)
        end}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();

    // The native path: W and D held together.
    let mut keys = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    keys.key_event(InputKey::W, true);
    keys.key_event(InputKey::D, true);
    engine
        .step_with_input(&mut runtime, &keys.take_snapshot().into_frame())
        .unwrap();
    let [x, y, length] = runtime.object_translation("subject").unwrap();
    assert!((length - 1.0).abs() < 1e-6, "diagonal length {length}");
    assert!((x - y).abs() < 1e-6 && x > 0.0);

    // A supplied frame is read back as given.
    engine
        .step_with_input(
            &mut runtime,
            &frame(json!({"move":{"type":"axis2d","x":-0.6,"y":0.8}})),
        )
        .unwrap();
    let [x, y, length] = runtime.object_translation("subject").unwrap();
    assert!((x + 0.6).abs() < 1e-6 && (y - 0.8).abs() < 1e-6, "{x} {y}");
    assert!((length - 1.0).abs() < 1e-6);

    // Longer than 1 without a mouse is refused before the script runs.
    assert!(engine
        .step_with_input(
            &mut runtime,
            &frame(json!({"move":{"type":"axis2d","x":1,"y":1}})),
        )
        .is_err());
}

#[test]
fn reading_an_action_as_the_wrong_kind_is_a_named_error() {
    for (call, expected) in [
        ("h.axis('move')", "read it with host.axis2d"),
        ("h.button('move')", "read it with host.axis2d"),
        ("h.axis2d('jump')", "is a button, not an axis2d"),
        ("h.axis2d('missing')", "unknown input action 'missing'"),
    ] {
        let scene = scene(
            move_actions(),
            &format!("return {{on_update=function(t, _, _, h) {call} end}}"),
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(
            error.message.contains(expected),
            "{call}: {}",
            error.message
        );
    }
}

#[test]
fn raw_keys_replay_the_same_way_they_were_recorded() {
    // Q is bound to no action; the script reads it as a raw key.
    let scene = scene(
        move_actions(),
        r#"return {on_update=function(t, _, _, h)
            if h.key_pressed("q") then t.translation[1] = t.translation[1] + 1 end
            if h.key_down("q") then t.translation[2] = t.translation[2] + 1 end
            if h.key_released("q") then t.translation[3] = t.translation[3] + 1 end
        end}"#,
    );
    let mut keys = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    let mut recorded = Vec::new();
    for (tick, event) in [Some(true), None, None, Some(false), None]
        .into_iter()
        .enumerate()
    {
        if let Some(pressed) = event {
            keys.key_event(InputKey::Q, pressed);
        }
        if tick == 4 {
            // A tap inside one tick.
            keys.key_event(InputKey::Q, true);
            keys.key_event(InputKey::Q, false);
        }
        recorded.push(keys.take_snapshot().into_frame());
    }
    let text = serde_json::to_string(&recorded).unwrap();
    let run = |frames: &[ActionFrame]| {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for frame in frames {
            engine.step_with_input(&mut runtime, frame).unwrap();
        }
        runtime.object_translation("subject").unwrap()
    };
    let live = run(&recorded);
    assert_eq!(live, [2.0, 3.0, 2.0], "presses, ticks held, releases");
    let replayed: Vec<ActionFrame> = serde_json::from_str(&text).unwrap();
    assert_eq!(run(&replayed), live);
}

#[test]
fn a_script_switches_control_sets_mid_hold_without_a_false_press() {
    // Space is Jump while walking and Confirm in the menu. The menu is open
    // first; Confirm, still held, closes it and switches to walking.
    let actions = json!({
        "jump": {"set":"walk","kind":{"type":"button","keys":["space"]}},
        "confirm": {"set":"menu","kind":{"type":"button","keys":["space"]}}
    });
    let scene = scene(
        actions,
        r#"local started = false
        return {on_update=function(t, _, _, h)
            if not started then h.use_only_control_set("menu"); started = true end
            local jump, confirm = h.button("jump"), h.button("confirm")
            if jump.pressed then t.translation[1] = t.translation[1] + 1 end
            if jump.released then t.translation[2] = t.translation[2] + 1 end
            if confirm.pressed then
                t.translation[3] = t.translation[3] + 1
                h.use_only_control_set("walk")
            end
            assert(h.control_set_enabled("walk") ~= h.control_set_enabled("menu"))
        end}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut keys = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    let mut step = |keys: &mut KeyEventAccumulator| {
        engine
            .step_with_input(&mut runtime, &keys.take_snapshot().into_frame())
            .unwrap();
        runtime.object_translation("subject").unwrap()
    };
    assert_eq!(step(&mut keys), [0.0, 0.0, 0.0], "menu only now");
    keys.key_event(InputKey::Space, true);
    assert_eq!(step(&mut keys), [0.0, 0.0, 1.0], "Confirm pressed once");
    for _ in 0..3 {
        assert_eq!(step(&mut keys), [0.0, 0.0, 1.0], "held: no Jump press");
    }
    keys.key_event(InputKey::Space, false);
    assert_eq!(step(&mut keys), [0.0, 0.0, 1.0], "no Jump release either");
    keys.key_event(InputKey::Space, true);
    assert_eq!(step(&mut keys), [1.0, 0.0, 1.0], "a new press jumps");
}

#[test]
fn an_unknown_control_set_is_a_named_error() {
    let scene = scene(
        json!({"jump": {"set":"walk","kind":{"type":"button","keys":["space"]}}}),
        "return {on_update=function(t, _, _, h) h.disable_control_set('swim') end}",
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error
            .message
            .contains("unknown control set 'swim'; this scene has walk"),
        "{}",
        error.message
    );
}

#[test]
fn rumble_is_output_only_bounded_and_checked() {
    use rot_scene::input::{Rumble, RumbleCommand};
    let counting = scene(
        move_actions(),
        r#"local n = 0
        return {on_update=function(t, _, _, h)
            n = n + 1
            if n == 1 then h.gamepad_rumble(0.25, 1, 0.5) end
            if n == 3 then h.gamepad_rumble_stop() end
        end}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&counting, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.take_rumble_command(),
        Some(RumbleCommand::Start(Rumble::new(0.25, 1.0, 0.5).unwrap()))
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.take_rumble_command(), None, "taken once");
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.take_rumble_command(), Some(RumbleCommand::Stop));
    for (call, expected) in [
        (
            "h.gamepad_rumble(1.5, 0, 1)",
            "low strength must be from 0 to 1",
        ),
        (
            "h.gamepad_rumble(0, -0.1, 1)",
            "high strength must be from 0 to 1",
        ),
        ("h.gamepad_rumble(1, 1, 60)", "seconds must be from 0 to 5"),
        ("h.gamepad_rumble(1, 1, 0/0)", "seconds must be from 0 to 5"),
    ] {
        let scene = scene(
            move_actions(),
            &format!("return {{on_update=function(t, _, _, h) {call} end}}"),
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(
            error.message.contains(expected),
            "{call}: {}",
            error.message
        );
        assert_eq!(
            runtime.take_rumble_command(),
            None,
            "a failed tick asks nothing"
        );
    }
}

#[test]
fn an_unknown_key_name_is_a_named_error() {
    let scene = scene(
        move_actions(),
        "return {on_update=function(t, _, _, h) h.key_down('banana') end}",
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error.message.contains("unknown key 'banana'"),
        "{}",
        error.message
    );
}

#[test]
fn processors_shape_one_action_when_a_tick_takes_its_frame() {
    // A recorded value is the device's; the script reads it inverted and
    // scaled. The neighbour on the same keys is unchanged.
    let scene = scene(
        json!({
            "turn": {"kind":{"type":"axis1d","negative":["a"],"positive":["d"]},
                     "processors":{"invert":true,"scale":2.5}},
            "steer": {"kind":{"type":"axis1d","negative":["a"],"positive":["d"]}},
            "move": {"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"]},
                     "processors":{"invert_y":true}}
        }),
        r#"return {on_update=function(t, _, _, h)
            local _, y = h.axis2d("move")
            t.translation[1] = h.axis("turn")
            t.translation[2] = h.axis("steer")
            t.translation[3] = y
        end}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine
        .step_with_input(
            &mut runtime,
            &frame(json!({
                "turn":{"type":"axis1d","value":1},
                "steer":{"type":"axis1d","value":1},
                "move":{"type":"axis2d","x":0,"y":1}
            })),
        )
        .unwrap();
    assert_eq!(
        runtime.object_translation("subject").unwrap(),
        [-2.5, 1.0, -1.0]
    );
}

#[test]
fn binding_names_match_the_binding_slots() {
    let scene = scene(
        json!({
            "jump": {"kind":{"type":"button","keys":["space"],"mouse_buttons":["right"],"gamepad_buttons":["south"]}},
            "look": {"kind":{"type":"axis1d","negative":["left_shift"],"positive":[],"mouse":"x","gamepad":"right_x"}},
            "move": {"kind":{"type":"axis2d","up":["w"],"down":[],"left":[],"right":[],"stick":"left","mouse":true}}
        }),
        r#"return {on_update=function(t, _, _, h)
            local function same(action, expected)
                local ids, names = h.bindings(action), h.binding_names(action)
                assert(#ids == #names, action)
                assert(table.concat(names, "|") == expected, table.concat(names, "|"))
            end
            same("jump", "Space|Right Mouse|Gamepad South")
            same("look", "Left Shift|Mouse X|Right Stick X")
            same("move", "W|Mouse|Left Stick")
            t.translation[1] = 1
        end}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.object_translation("subject").unwrap()[0], 1.0);
    let unknown = self::scene(
        move_actions(),
        "return {on_update=function(t, _, _, h) h.binding_names('missing') end}",
    );
    let mut runtime = engine.reset_component(&unknown, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error.message.contains("unknown input action 'missing'"),
        "{}",
        error.message
    );
}
