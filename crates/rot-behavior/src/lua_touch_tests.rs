//! `host.touches()` through the real tick.
use std::collections::BTreeMap;

use rot_scene::component_scene::ComponentScene;
use rot_scene::input::{
    ActionFrame, KeyEventAccumulator, MousePosition, NativeInputFrame, TouchEvent, TouchPhase,
};
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::play_check::PlayCheck;
use crate::{Engine, Limits, Runtime};

fn scene(body: &str) -> ComponentScene {
    let mut scene = empty_component_scene("fingers");
    scene.objects.push(simple_object("one", None));
    attach_file_script(
        &mut scene,
        "one",
        "fingers",
        "fingers-source",
        "Assets/fingers.lua",
        &format!("return {{on_update=function(transform, _, _, h) {body} end}}"),
        BTreeMap::new(),
    );
    scene
}

/// Adds each finger's movement to the object, and counts beginnings and
/// ends on Z.
const SUM: &str = r#"
    for _, touch in ipairs(h.touches()) do
        transform.translation[1] = transform.translation[1] + touch.dx
        transform.translation[2] = transform.translation[2] + touch.dy
        if touch.phase == "began" then
            transform.translation[3] = transform.translation[3] + 1
        elseif touch.phase ~= "moved" then
            transform.translation[3] = transform.translation[3] + 100
        end
    end
"#;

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

fn touches(list: serde_json::Value) -> ActionFrame {
    serde_json::from_value(json!({"$touches":{"type":"touches","touches":list}})).unwrap()
}

#[test]
fn a_script_reads_two_fingers_at_once() {
    let scene = scene(
        r#"
        local list = h.touches()
        if h.frame() == 1 then
            assert(#list == 2, "two fingers")
            local a, b = list[1], list[2]
            assert(a.id == 1 and a.phase == "began" and a.x == 40 and a.y == 60)
            assert(a.nx == 0.25 and a.ny == 0.5 and a.dx == 0 and a.dy == 0)
            assert(a.mouse and not a.ui and b.ui and not b.mouse)
            assert(b.id == 4 and b.phase == "began")
        elseif h.frame() == 2 then
            assert(list[1].phase == "moved" and list[1].dx == 5)
            assert(list[2].phase == "ended")
            assert(h.input_device() == "touch")
        elseif h.frame() == 3 then
            assert(#list == 1 and list[1].phase == "ended")
        else
            assert(#list == 0, "gone, and said so")
        end
        "#,
    );
    let first = json!({"id":1,"phase":"began","x":40,"y":60,"nx":0.25,"ny":0.5,"mouse":true});
    let second = json!({"id":4,"phase":"began","x":90,"y":60,"nx":0.5,"ny":0.5,"ui":true});
    let next = serde_json::from_value(json!({
        "$device":{"type":"device","device":"touch"},
        "$touches":{"type":"touches","touches":[
            {"id":1,"phase":"moved","x":45,"y":60,"nx":0.3,"ny":0.5,"dx":5},
            {"id":4,"phase":"ended","x":90,"y":60,"nx":0.5,"ny":0.5}
        ]}
    }))
    .unwrap();
    let last = touches(json!([
        {"id":1,"phase":"ended","x":45,"y":60,"nx":0.3,"ny":0.5}
    ]));
    run(
        &scene,
        &[
            touches(json!([first, second])),
            next,
            last,
            ActionFrame::default(),
        ],
    );
}

#[test]
fn frames_made_by_hand_never_break_a_fingers_promises() {
    let scene = scene(SUM);
    let runtime = run(
        &scene,
        &[
            // Never began: neither is told.
            touches(json!([
                {"id":1,"phase":"moved","x":9,"y":0,"nx":0,"ny":0,"dx":9},
                {"id":2,"phase":"ended","x":9,"y":0,"nx":0,"ny":0,"dx":9}
            ])),
            touches(json!([{"id":1,"phase":"began","x":0,"y":0,"nx":0,"ny":0}])),
            touches(json!([{"id":1,"phase":"moved","x":3,"y":0,"nx":0,"ny":0,"dx":3}])),
            // Missing without an end: cancelled, once.
            ActionFrame::default(),
            ActionFrame::default(),
        ],
    );
    assert_eq!(
        runtime.object_translation("one").unwrap(),
        [3.0, 0.0, 101.0]
    );
}

#[test]
fn a_recording_of_two_fingers_replays_the_same() {
    let scene = scene(SUM);
    let event = |finger, phase, x: f32, y: f32| TouchEvent {
        finger,
        phase,
        position: MousePosition {
            pixels: [x, y],
            normalized: [x / 640.0, y / 360.0],
        },
        ui: false,
        mouse: finger == 1,
    };
    use TouchPhase::{Began, Ended, Moved};
    let passes = [
        vec![event(1, Began, 100.1, 20.0), event(2, Began, 300.0, 40.0)],
        vec![event(1, Moved, 117.3, 20.0), event(2, Moved, 290.0, 61.7)],
        vec![event(1, Ended, 700.0, 20.0)],
        vec![event(2, Moved, 280.0, 70.0)],
    ];
    let mut input = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut live = engine.reset_component(&scene, 0).unwrap();
    let mut recorded = Vec::new();
    for touches in passes {
        input.native_frame(&NativeInputFrame {
            touches,
            ..Default::default()
        });
        for _ in 0..2 {
            let frame = input.take_snapshot().into_frame();
            engine.step_with_input(&mut live, &frame).unwrap();
            recorded.push(frame);
        }
    }
    // Finger 2 is still down when the recording stops.
    let bytes = serde_json::to_vec(&recorded).unwrap();
    let replay: Vec<ActionFrame> = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(serde_json::to_vec(&replay).unwrap(), bytes);
    let replayed = run(&scene, &replay);
    let place = live.object_translation("one").unwrap();
    assert_eq!(replayed.object_translation("one").unwrap(), place);
    assert_eq!(place[2], 102.0, "two began and one ended");
    assert!((place[0] - (600.0 - 100.1 + 100.0 - 20.0)).abs() < 1e-3);
}

#[test]
fn a_play_check_saves_back_unchanged_with_and_without_touches() {
    let check = |frames: serde_json::Value| {
        json!({
            "format":"rot-play-check","version":1,"name":"Fingers",
            "identity":{"scene_sha256":"a".repeat(64),"action_map_sha256":"b".repeat(64),
                "resources_sha256":"c".repeat(64),"tick_nanos":16666667},
            "frames":frames,
            "expectations":[{"select":{"type":"tick"},"comparison":{"type":"equals","expected":{"type":"number","value":1.0}}}]
        })
    };
    let old = check(json!([{"$keys":{"type":"keys","held":["w"]}}]));
    let new = check(json!([{"$touches":{"type":"touches","touches":[
        {"id":1,"phase":"began","x":40.5,"y":60.0,"nx":0.25,"ny":0.5}]}}]));
    for value in [old, new] {
        let read = PlayCheck::decode(&serde_json::to_vec(&value).unwrap()).unwrap();
        let saved = read.encode().unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&saved).unwrap(),
            value
        );
    }
}
