//! The device in use through the real tick: `host.input_device`,
//! `on_input_device_changed` and what a recorded check replays.
use std::{collections::BTreeMap, sync::Arc};

use rot_scene::component_scene::ComponentScene;
use rot_scene::game_ui::UiInput;
use rot_scene::input::{
    ActionFrame, GamepadButton, GamepadEvent, GamepadFrame, GamepadLabels, InputDevice,
    InputDevices, InputKey, KeyEventAccumulator, PadSlotFrame,
};
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::play_check::{self, CheckIdentity, PlayCheck};
use crate::{Engine, Limits, Runtime, SceneSession};

/// One object: x counts switches to the gamepad, y switches back, and z
/// counts the ticks `host.input_device()` returned "gamepad".
fn scene(update: &str) -> ComponentScene {
    let mut scene = empty_component_scene("device");
    scene.objects.push(simple_object("player", None));
    scene.actions = serde_json::from_value(json!({
        "jump": {"kind":{"type":"button","keys":["space"],"gamepad_buttons":["south"]}}
    }))
    .unwrap();
    attach_file_script(
        &mut scene,
        "player",
        "device",
        "device-source",
        "Assets/device.lua",
        &format!(
            r#"return {{
  on_input_device_changed = function(pose, properties, device, h)
    assert(device == h.input_device(), "the callback and the read agree")
    local axis = device == "gamepad" and 1 or 2
    pose.translation[axis] = pose.translation[axis] + 1
  end,
  on_update = function(pose, properties, dt, h)
    {update}
    if h.input_device() == "gamepad" then
      pose.translation[3] = pose.translation[3] + 1
    end
  end,
}}"#
        ),
        BTreeMap::new(),
    );
    scene
}

fn frame(value: serde_json::Value) -> ActionFrame {
    serde_json::from_value(value).unwrap()
}

fn gamepad() -> ActionFrame {
    frame(json!({"$device":{"type":"device","device":"gamepad"}}))
}

fn start(scene: &ComponentScene) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(scene, 0).unwrap();
    (engine, runtime)
}

fn counts(runtime: &Runtime) -> [f32; 3] {
    runtime.object_translation("player").unwrap()
}

#[test]
fn a_script_hears_once_about_each_switch() {
    let (mut engine, mut runtime) = start(&scene(""));
    let mut step = |frame: &ActionFrame| {
        engine.step_with_input(&mut runtime, frame).unwrap();
        counts(&runtime)
    };
    assert_eq!(step(&ActionFrame::default()), [0.0, 0.0, 0.0]);
    assert_eq!(step(&gamepad()), [1.0, 0.0, 1.0]);
    assert_eq!(step(&gamepad()), [1.0, 0.0, 2.0], "still the same device");
    assert_eq!(step(&ActionFrame::default()), [1.0, 1.0, 2.0]);
    assert_eq!(step(&ActionFrame::default()), [1.0, 1.0, 2.0]);
    assert_eq!(step(&gamepad()), [2.0, 1.0, 3.0]);
    assert_eq!(runtime.input_device(), InputDevice::Gamepad);
}

#[test]
fn a_paused_game_hears_about_a_switch_and_a_click_does_not_make_one() {
    let (mut engine, mut runtime) = start(&scene(""));
    let device = |device| InputDevices {
        device,
        ..InputDevices::default()
    };
    let change = |engine: &mut Engine, runtime: &mut Runtime, to| {
        engine
            .dispatch_game_ui(runtime, &UiInput::DeviceChange, &device(to))
            .unwrap()
    };
    let pad = Some(InputDevice::Gamepad);
    assert!(change(&mut engine, &mut runtime, pad));
    assert_eq!((runtime.tick(), counts(&runtime)), (0, [1.0, 0.0, 0.0]));
    assert!(!change(&mut engine, &mut runtime, pad), "nothing changed");
    assert!(!change(&mut engine, &mut runtime, None));
    // Another Canvas event between ticks leaves the device alone.
    engine
        .dispatch_game_ui(
            &mut runtime,
            &UiInput::CancelCapture,
            &InputDevices::default(),
        )
        .unwrap();
    assert_eq!(runtime.input_device(), InputDevice::Gamepad);
    // The tick after it carries the same device, so nothing fires again.
    engine.step_with_input(&mut runtime, &gamepad()).unwrap();
    assert_eq!(counts(&runtime), [1.0, 0.0, 1.0]);
}

#[test]
fn the_next_scene_keeps_the_device_without_another_callback() {
    let scene = scene("");
    let (mut engine, mut runtime) = start(&scene);
    engine.step_with_input(&mut runtime, &gamepad()).unwrap();
    let session = runtime.scene_session_for("next".into());
    let mut next = Engine::new(Limits::default()).unwrap();
    let mut runtime = next
        .reset_component_with_session(&scene, 0, true, session)
        .unwrap();
    assert_eq!(runtime.input_device(), InputDevice::Gamepad);
    next.step_with_input(&mut runtime, &gamepad()).unwrap();
    assert_eq!(counts(&runtime), [0.0, 0.0, 1.0]);
    // A new Play session starts afresh.
    assert_eq!(start(&scene).1.input_device(), InputDevice::Keyboard);
}

/// What the accumulator records for a player who jumps with Space, then
/// South, then moves the mouse, and what a replay of it makes of that.
#[test]
fn a_recorded_check_replays_the_same_switches() {
    let scene = scene("");
    let mut keys = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    let pad = |events| GamepadFrame {
        connected: true,
        events,
        ..Default::default()
    };
    let south = |pressed| vec![GamepadEvent::Button(GamepadButton::South, pressed)];
    let mut frames = Vec::new();
    for tick in 0..40 {
        match tick {
            2 => keys.key_event(InputKey::Space, true),
            4 => keys.key_event(InputKey::Space, false),
            10 => keys.gamepad_frame(&pad(south(true))),
            12 => keys.gamepad_frame(&pad(south(false))),
            // A bumped desk, then a real movement.
            20 => keys.mouse_motion(6.0, 3.0),
            30..=32 => keys.mouse_motion(8.0, 0.0),
            _ => {}
        }
        frames.push(keys.take_snapshot().into_frame());
    }
    let carried: Vec<usize> = (0..40)
        .filter(|&tick| frames[tick].0.contains_key("$device"))
        .collect();
    assert_eq!(carried, (10..32).collect::<Vec<_>>());

    let live = {
        let (mut engine, mut runtime) = start(&scene);
        for frame in &frames {
            engine.step_with_input(&mut runtime, frame).unwrap();
        }
        counts(&runtime)
    };
    assert_eq!(live, [1.0, 1.0, 22.0]);
    // Written to a check file, read back and run, twice.
    let identity =
        CheckIdentity::for_saved_scene("a".repeat(64), &scene.actions, "c".repeat(64), 16_666_667)
            .unwrap();
    let check: PlayCheck = serde_json::from_value(json!({
        "format": "rot-play-check",
        "version": play_check::VERSION,
        "name": "Switches",
        "identity": identity,
        "frames": frames,
        "expectations": [{
            "select": {"type": "translation", "object_id": "player"},
            "comparison": {"type": "equals", "expected": {"type": "vec3", "value": live}}
        }]
    }))
    .unwrap();
    let saved = check.encode().unwrap();
    for _ in 0..2 {
        let read = PlayCheck::decode(&saved).unwrap();
        assert_eq!(read.frames, frames);
        let report = play_check::run_component(
            &scene,
            &read,
            identity.clone(),
            &Default::default(),
            Default::default(),
        );
        assert_eq!(report.status, play_check::Status::Passed, "{report:?}");
    }
}

#[test]
fn two_players_have_their_own_devices() {
    let check = r#"
      local tick = h.frame()
      if tick == 1 then
        assert(h.input_device() == "keyboard", "the main player has the keyboard")
        assert(h.input_device(2) == "gamepad", "player 2 has the second pad")
        assert(h.input_device(3) == nil, "nobody holds slot 3")
      elseif tick == 2 then
        assert(h.input_device() == "gamepad" and h.input_device(1) == "gamepad")
      end
      for _, bad in ipairs({0, 5, 1.5, "one"}) do
        local ok, why = pcall(h.input_device, bad)
        assert(not ok and tostring(why):find("1 to 4", 1, true), tostring(why))
      end"#;
    let scene = scene(check);
    let mut keys = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
    let (mut engine, mut runtime) = start(&scene);
    let south = GamepadEvent::Button(GamepadButton::South, true);
    let mut pads = GamepadFrame {
        connected: true,
        first_slot: Some(0),
        ..Default::default()
    };
    for slot in 0..2 {
        pads.slots[slot] = PadSlotFrame {
            connected: true,
            ..Default::default()
        };
    }
    // Player 1 types while player 2 presses South on the second pad.
    pads.slots[1].events.push(south);
    keys.key_event(InputKey::Space, true);
    keys.gamepad_frame(&pads);
    let input = keys.take_snapshot().into_frame();
    engine.step_with_input(&mut runtime, &input).unwrap();
    assert_eq!(counts(&runtime), [0.0; 3]);
    // The first pad is the main player's other device.
    pads.slots[1].events.clear();
    pads.events.push(south);
    keys.gamepad_frame(&pads);
    let input = keys.take_snapshot().into_frame();
    engine.step_with_input(&mut runtime, &input).unwrap();
    assert_eq!(counts(&runtime), [1.0, 0.0, 1.0]);
}

#[test]
fn a_script_reads_the_prompt_for_the_device_in_use() {
    let mut scene = scene(
        r#"
      if h.frame() == 1 then
        assert(h.binding_prompt("jump") == "Space")
        assert(h.binding_prompt("jump", 1) == "Cross", "a slot is a gamepad")
        assert(h.binding_prompt("steer") == "Links/D", "the project's own word")
        assert(h.binding_prompt("fire") == "Left Mouse")
      else
        assert(h.binding_prompt("jump") == "Cross")
        assert(h.binding_prompt("steer") == "Left Stick X")
        assert(h.binding_prompt("fire") == "Left Mouse", "it has no pad button")
      end
      assert(h.binding_prompt("none") == nil)
      local ok, why = pcall(h.binding_prompt, "jmup")
      assert(not ok and tostring(why):find("unknown input action 'jmup'", 1, true))
      ok, why = pcall(h.binding_prompt, "jump", 5)
      assert(not ok and tostring(why):find("host.binding_prompt takes", 1, true))"#,
    );
    let more = json!({
        "fire": {"kind":{"type":"button","keys":[],"mouse_buttons":["left"]}},
        "none": {"kind":{"type":"button","keys":[]}},
        "steer": {"kind":{"type":"axis1d","negative":["a"],"positive":["d"],"gamepad":"left_x"}}
    });
    let more: rot_scene::input::ActionMap = serde_json::from_value(more).unwrap();
    scene.actions.extend(more);
    let table = rot_scene::localization::StringTable::parse("key,en\ninput.key.a,Links\n").unwrap();
    let session = SceneSession::new(Vec::new(), "device".into())
        .with_string_table(Arc::new(table))
        .with_gamepad_labels(GamepadLabels::PlayStation);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, true, session)
        .unwrap();
    let idle = ActionFrame::default();
    engine.step_with_input(&mut runtime, &idle).unwrap();
    engine.step_with_input(&mut runtime, &gamepad()).unwrap();
}

/// A Canvas with one Text on `player`'s scene, and what it shows.
fn with_text(mut scene: ComponentScene, text: &str, key: &str) -> ComponentScene {
    let object = |id: &str, parent, components: serde_json::Value| {
        let mut object = simple_object(id, parent);
        object.components = serde_json::from_value(components).unwrap();
        object
    };
    scene.objects.push(object(
        "canvas",
        None,
        json!([{"id": "canvas-canvas", "enabled": true, "type": "ui_canvas"}]),
    ));
    scene.objects.push(object(
        "hint",
        Some("canvas"),
        json!([{"id": "hint-rect", "enabled": true, "type": "ui_rect"},
            {"id": "hint-text", "enabled": true, "type": "ui_text", "text": text, "key": key}]),
    ));
    scene
}

fn shown(runtime: &Runtime) -> String {
    use rot_scene::game_ui::UiElement;
    let ui = runtime.draw_frame().ui().unwrap();
    let mut elements = ui.plan.layers.iter().flat_map(|layer| &layer.rows);
    let element = elements.find_map(|row| row.elements.first()).unwrap();
    let UiElement::Text { id, value } = element else {
        panic!("a Text");
    };
    ui.text(id, value).into_owned()
}

#[test]
fn a_text_changes_its_prompt_in_the_frame_the_device_changes() {
    let scene = with_text(scene(""), "Press {action:jump} to jump", "");
    let (mut engine, mut runtime) = start(&scene);
    assert_eq!(shown(&runtime), "Press Space to jump", "before any tick");
    let mut step = |frame: &ActionFrame| {
        engine.step_with_input(&mut runtime, frame).unwrap();
        shown(&runtime)
    };
    assert_eq!(step(&ActionFrame::default()), "Press Space to jump");
    assert_eq!(step(&gamepad()), "Press South to jump");
    assert_eq!(step(&gamepad()), "Press South to jump");
    assert_eq!(step(&ActionFrame::default()), "Press Space to jump");
    // In a paused menu, with no tick.
    let pad = InputDevices {
        device: Some(InputDevice::Gamepad),
        ..InputDevices::default()
    };
    let tick = runtime.tick();
    engine
        .dispatch_game_ui(&mut runtime, &UiInput::DeviceChange, &pad)
        .unwrap();
    assert_eq!(shown(&runtime), "Press South to jump");
    assert_eq!(runtime.tick(), tick);
}

#[test]
fn a_text_shows_the_rebound_source() {
    use rot_scene::input::{BindingCommand, CaptureTarget};
    let scene = with_text(scene(""), "{action:jump}", "");
    let (mut engine, mut runtime) = start(&scene);
    let mut keys = KeyEventAccumulator::with_bindings(runtime.input_bindings()).unwrap();
    keys.binding_command(BindingCommand::Capture(CaptureTarget {
        action: "jump".into(),
        slot: 1,
    }));
    keys.key_event(InputKey::K, true);
    let input = keys.take_snapshot().into_frame();
    let devices = keys.take_devices();
    assert!(devices.binding_change.is_some());
    engine
        .step_with_device_input(&mut runtime, &input, None, &devices)
        .unwrap();
    assert_eq!(shown(&runtime), "K");
}

#[test]
fn a_localized_prompt_keeps_its_place_and_follows_the_language() {
    let update = r#"if h.frame() == 2 then h.locale.set("de") end"#;
    let scene = with_text(scene(update), "authored", "hint");
    let table = "key,en,de\nhint,Press {action:jump},{action:jump} dr\u{fc}cken\n\
        input.key.space,,Leertaste\n";
    let table = rot_scene::localization::StringTable::parse(table).unwrap();
    let session = SceneSession::new(Vec::new(), "device".into())
        .with_string_table(Arc::new(table))
        .with_gamepad_labels(GamepadLabels::Nintendo);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, true, session)
        .unwrap();
    let mut step = |frame: &ActionFrame| {
        engine.step_with_input(&mut runtime, frame).unwrap();
        shown(&runtime)
    };
    let idle = ActionFrame::default();
    assert_eq!(step(&idle), "Press Space");
    assert_eq!(
        step(&idle),
        "Leertaste dr\u{fc}cken",
        "the tick that sets it"
    );
    assert_eq!(step(&gamepad()), "B dr\u{fc}cken");
}

#[test]
fn a_formatted_string_passes_the_place_through() {
    let scene = scene(
        r#"h.locale.add("en", {hint = "{count} left: {action:jump}"})
      h.locale.set("en")
      assert(h.locale.format("hint", {count = 2}) == "2 left: {action:jump}")"#,
    );
    let (mut engine, mut runtime) = start(&scene);
    engine
        .step_with_input(&mut runtime, &ActionFrame::default())
        .unwrap();
    assert!(runtime.take_script_logs().is_empty(), "no problem reported");
}
