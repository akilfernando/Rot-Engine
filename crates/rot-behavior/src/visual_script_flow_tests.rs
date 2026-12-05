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
