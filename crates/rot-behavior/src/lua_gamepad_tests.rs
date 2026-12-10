//! `host.gamepad_count()` and `host.gamepad(n)` through the real tick.
use std::collections::BTreeMap;

use rot_scene::component_scene::ComponentScene;
use rot_scene::input::{
    ActionFrame, GamepadAxis, GamepadButton, GamepadEvent, GamepadFrame, KeyEventAccumulator,
    PadSlotFrame,
};
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::play_check::PlayCheck;
use crate::{Engine, Limits, Runtime};

fn actions() -> serde_json::Value {
    json!({
        "move": {"kind":{"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"],"stick":"left"}},
        "jump": {"kind":{"type":"button","keys":["space"],"gamepad_buttons":["south"]}},
        "steer": {"kind":{"type":"axis1d","negative":[],"positive":[],"gamepad":"right_x"}}
    })
}

/// Two objects moved by pads 1 and 2; `body` runs first in on_update.
fn scene(body: &str) -> ComponentScene {
    let mut scene = empty_component_scene("players");
    scene.objects.push(simple_object("one", None));
    scene.objects.push(simple_object("two", None));
    scene.actions = serde_json::from_value(actions()).unwrap();
    attach_file_script(
        &mut scene,
        "one",
        "players",
        "players-source",
        "Assets/players.lua",
        &format!(
            r#"return {{on_update=function(_, _, _, h)
                {body}
                for n, id in ipairs({{"one", "two"}}) do
                    local pad = h.gamepad(n)
                    local object = h.find(id)
                    local pose = object.transform
                    local x, y = pad:axis2d("move")
                    pose.translation[1] = pose.translation[1] + x
                    pose.translation[2] = pose.translation[2] + y
                    if pad:button("jump").pressed then
                        pose.translation[3] = pose.translation[3] + 1
                    end
                    object:set_transform(pose)
                end
            end}}"#
        ),
        BTreeMap::new(),
    );
    scene
}

fn frame(value: serde_json::Value) -> ActionFrame {
    serde_json::from_value(value).unwrap()
}

fn run(scene: &ComponentScene, frames: &[ActionFrame]) -> Runtime {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    for (tick, frame) in frames.iter().enumerate() {
        engine
            .step_with_input(&mut runtime, frame)
            .unwrap_or_else(|error| panic!("tick {}: {error:?}", tick + 1));
    }
    runtime
}

#[test]
fn each_slot_reads_its_own_pad_and_the_existing_reads_do_not() {
    let check = r#"
        local f = h.frame()
        local one, two = h.gamepad(1), h.gamepad(2)
        assert(one.slot == 1 and two.slot == 2)
        if f == 1 then
            assert(h.gamepad_count() == 2, "count")
            assert(one.connected and two.connected and one.changed and two.changed)
            assert(not h.gamepad(3).connected and not h.gamepad(3).changed)
            assert(two:button("jump").pressed and two:button("jump").triggered)
            assert(not one:button("jump").held)
            assert(math.abs(two:axis("steer") + 0.5) < 1e-9)
            -- The existing reads keep the keyboard and the first pad only.
            assert(not h.button("jump").held and h.axis("steer") == 0)
            local x, y = h.axis2d("move")
            assert(x == 0 and y == 0)
        elseif f == 2 then
            assert(not one.changed and not two.changed)
        elseif f == 3 then
            assert(h.gamepad_count() == 1)
            assert(not two.connected and two.changed and not one.changed)
            assert(not two:button("jump").held and two:axis("steer") == 0)
        elseif f == 4 then
            assert(two.connected and two.changed)
        end
    "#;
    let one_right = json!({"connected":true,"actions":{"move":{"type":"axis2d","x":1,"y":0}}});
    let frames = [
        frame(
            json!({"$pads":{"type":"pads","1":one_right,"2":{"connected":true,"actions":{
            "jump":{"type":"button","held":true,"pressed":true,"released":false},
            "steer":{"type":"axis1d","value":-0.5}}}}}),
        ),
        frame(
            json!({"$pads":{"type":"pads","1":one_right,"2":{"connected":true,"actions":{
            "move":{"type":"axis2d","x":0,"y":1}}}}}),
        ),
        frame(json!({"$pads":{"type":"pads","1":one_right}})),
        frame(json!({"$pads":{"type":"pads","1":one_right,"2":{"connected":true}}})),
    ];
    let runtime = run(&scene(check), &frames);
    assert_eq!(runtime.object_translation("one").unwrap(), [4.0, 0.0, 0.0]);
    assert_eq!(runtime.object_translation("two").unwrap(), [0.0, 1.0, 1.0]);
}

#[test]
fn no_device_gives_no_pads_and_neutral_reads_and_a_bad_slot_names_the_range() {
    let check = r#"
        assert(h.gamepad_count() == 0)
        local pad = h.gamepad(4)
        assert(not pad.connected and not pad.changed)
        local b = pad:button("jump")
        assert(not b.held and not b.pressed and not b.released and not b.triggered)
        assert(b.progress == 0 and pad:axis("steer") == 0)
        local x, y = pad:axis2d("move")
        assert(x == 0 and y == 0)
    "#;
    let runtime = run(
        &scene(check),
        &[ActionFrame::default(), ActionFrame::default()],
    );
    assert_eq!(runtime.object_translation("one").unwrap(), [0.0; 3]);
    for (call, expected) in [
        (
            "h.gamepad(0)",
            "host.gamepad takes a slot number from 1 to 4",
        ),
        ("h.gamepad(5)", "from 1 to 4"),
        ("h.gamepad(1.5)", "from 1 to 4"),
        ("h.gamepad('1')", "from 1 to 4"),
        ("h.gamepad(1):button('nope')", "unknown input action 'nope'"),
        (
            "h.gamepad(2):axis('jump')",
            "action 'jump' is a button, not an axis1d",
        ),
        (
            "h.gamepad(3):axis2d('steer')",
            "is an axis1d, not an axis2d",
        ),
    ] {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene(call), 0).unwrap();
        let error = engine
            .step_with_input(&mut runtime, &ActionFrame::default())
            .unwrap_err();
        assert!(
            error.message.contains(expected),
            "{call}: {}",
            error.message
        );
    }
}

/// Record a two-pad native run, write it as a Play Check frame list, read
/// it back and replay it: the objects end in the same place.
#[test]
fn a_recording_with_pads_round_trips_and_replays_to_the_same_scene() {
    let scene = scene("");
    let mut input = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut live = engine.reset_component(&scene, 0).unwrap();
    let pads = |one: Vec<GamepadEvent>, two: Option<Vec<GamepadEvent>>| {
        let mut frame = GamepadFrame::default();
        frame.slots[0] = PadSlotFrame {
            connected: true,
            changed: false,
            events: one,
        };
        if let Some(events) = two {
            frame.slots[1] = PadSlotFrame {
                connected: true,
                changed: false,
                events,
            };
        }
        frame
    };
    let ticks = [
        pads(
            vec![GamepadEvent::Axis(GamepadAxis::LeftX, 0.6)],
            Some(vec![GamepadEvent::Button(GamepadButton::South, true)]),
        ),
        pads(
            vec![],
            Some(vec![GamepadEvent::Axis(GamepadAxis::LeftY, -1.0)]),
        ),
        pads(vec![GamepadEvent::Axis(GamepadAxis::LeftX, 0.0)], None),
        pads(vec![], Some(vec![])),
    ];
    let mut recorded = Vec::new();
    for tick in &ticks {
        input.gamepad_frame(tick);
        let frame = input.take_snapshot().into_frame();
        engine.step_with_input(&mut live, &frame).unwrap();
        recorded.push(frame);
    }
    let bytes = serde_json::to_vec(&recorded).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        text.contains(r#""$pads":{"type":"pads","1":{"connected":true"#),
        "{text}"
    );
    let replay: Vec<ActionFrame> = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(serde_json::to_vec(&replay).unwrap(), bytes);
    let replayed = run(&scene, &replay);
    let state = |runtime: &Runtime| format!("{:?}", runtime.component_transforms().unwrap());
    assert_eq!(state(&replayed), state(&live));
    assert_ne!(live.object_translation("two").unwrap(), [0.0; 3]);
}

#[test]
fn old_play_checks_and_key_recordings_load_unchanged() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/rot-platformer/level-1.scene.play-check.json"
    );
    let saved = std::fs::read(path).unwrap();
    let check = PlayCheck::decode(&saved).unwrap();
    let saved = String::from_utf8(saved).unwrap();
    assert_eq!(
        String::from_utf8(check.encode().unwrap()).unwrap(),
        saved.trim_end()
    );
    assert!(!saved.contains("$pads"));

    let keys = json!({
        "format":"rot-play-check","version":1,"name":"Keys",
        "identity":{"scene_sha256":"a".repeat(64),"action_map_sha256":"b".repeat(64),
            "resources_sha256":"c".repeat(64),"tick_nanos":16666667},
        "frames":[{"$keys":{"type":"keys","held":["w"],"pressed":["w"]},
            "jump":{"type":"button","held":true,"pressed":true,"released":false}},{}],
        "expectations":[{"select":{"type":"tick"},"comparison":{"type":"equals","expected":{"type":"number","value":2.0}}}]
    });
    let bytes = serde_json::to_vec(&keys).unwrap();
    let check = PlayCheck::decode(&bytes).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&check.encode().unwrap()).unwrap(),
        keys
    );
    let map = serde_json::from_value(actions()).unwrap();
    let first = check.frames[0].validate_against(&map).unwrap();
    assert!(first.pads().is_empty());
    assert!(!serde_json::to_string(&first).unwrap().contains("$pads"));
}

#[test]
fn a_malformed_pads_entry_is_refused_with_its_frame_and_slot() {
    let scene = scene("");
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let bad = frame(
        json!({"$pads":{"type":"pads","2":{"connected":true,"actions":{
        "steer":{"type":"axis1d","value":3}}}}}),
    );
    let error = engine.step_with_input(&mut runtime, &bad).unwrap_err();
    assert!(
        format!("{error:?}").contains("'$pads' slot 2 action 'steer'"),
        "{error:?}"
    );
    let unparsed = serde_json::from_value::<ActionFrame>(json!({"$pads":{"type":"pads","9":{}}}));
    assert!(unparsed
        .unwrap_err()
        .to_string()
        .contains("gamepad slot '9'"));
}

/// The same action with a Hold, then a Tap: one slot holding never
/// disturbs the other slot's presses, and the reverse.
#[test]
fn hold_and_tap_waits_run_per_slot() {
    fn per_slot(interaction: serde_json::Value, one: &str, two: &str) -> [f32; 3] {
        let mut scene = empty_component_scene("waits");
        scene.objects.push(simple_object("subject", None));
        scene.actions = serde_json::from_value(json!({"act":{
            "kind":{"type":"button","keys":["space"],"gamepad_buttons":["south"]},
            "interaction": interaction}}))
        .unwrap();
        attach_file_script(
            &mut scene,
            "subject",
            "waits",
            "waits-source",
            "Assets/waits.lua",
            r#"return {on_update=function(t, _, _, h)
                if h.gamepad(1):button("act").triggered then t.translation[1] = t.translation[1] + 1 end
                if h.gamepad(2):button("act").triggered then t.translation[2] = t.translation[2] + 1 end
                if h.button("act").triggered then t.translation[3] = t.translation[3] + 1 end
            end}"#,
            BTreeMap::new(),
        );
        let state = |c| {
            let (held, pressed, released) = match c {
                '.' => (false, false, false),
                'v' => (true, true, false),
                '-' => (true, false, false),
                '^' => (false, false, true),
                't' => (false, true, true),
                other => panic!("{other}"),
            };
            json!({"connected":true,"actions":{"act":
                {"type":"button","held":held,"pressed":pressed,"released":released}}})
        };
        let frames: Vec<ActionFrame> = one
            .chars()
            .zip(two.chars())
            .map(|(a, b)| frame(json!({"$pads":{"type":"pads","1":state(a),"2":state(b)}})))
            .collect();
        run(&scene, &frames).object_translation("subject").unwrap()
    }
    let hold = || json!({"type":"hold","seconds":0.1});
    let tap = || json!({"type":"tap","seconds":0.1});
    // 0.1 s is six ticks. Slot 1 holds; slot 2 taps throughout.
    assert_eq!(
        per_slot(hold(), "v-----------", "t.t.v^t.t.t."),
        [1.0, 0.0, 0.0]
    );
    // Slot 2 holds long enough while slot 1 taps.
    assert_eq!(
        per_slot(hold(), "t.t.v^t.t...", "v-----------"),
        [0.0, 1.0, 0.0]
    );
    // A Tap: slot 1 holds too long, slot 2 taps twice.
    assert_eq!(
        per_slot(tap(), "v---------^.", "v^..t......."),
        [0.0, 2.0, 0.0]
    );
}
