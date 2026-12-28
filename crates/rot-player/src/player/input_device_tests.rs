//! The device in use in a player: native input frames switch it, in the game
//! and in its paused menu.
use super::PlayerApp;
use rot_app::Application;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::input::{
    GamepadButton, GamepadEvent, GamepadFrame, InputDevice, InputKey, MenuInput, NativeInputFrame,
    PhysicalInput,
};
use serde_json::json;

/// One object that counts switches on x and pauses the game from tick 4.
fn start() -> rot_app::Runtime<PlayerApp> {
    let text = json!({"format": "rot-scene", "format_version": 23, "scene": {
        "id": "device", "objects": [{
            "id": "player", "name": "Player", "enabled": true, "parent": null,
            "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                "scale": [1.0, 1.0, 1.0]},
            "components": [{"id": "script", "enabled": true, "type": "script",
                "binding": {"object_id": "player", "source_id": "device-script",
                    "enabled": true, "properties": {}},
                "source_kind": "asset"}]
        }]
    }});
    let mut scene = ComponentScene::read_json(text.to_string().as_bytes()).unwrap();
    let script = r#"return {
      on_input_device_changed = function(pose, _, device, host)
        pose.translation[1] = pose.translation[1] + 1
      end,
      on_update = function(_, _, _, host)
        if host.frame() == 4 then host.ui.pause(true) end
      end,
    }"#;
    scene
        .bake_script_assets(
            [(
                "device-script".to_owned(),
                ScriptFile {
                    asset_id: "device-script".into(),
                    path: "Assets/device.lua".into(),
                    text: script.into(),
                },
            )]
            .into(),
        )
        .unwrap();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Device".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

fn pad(events: Vec<GamepadEvent>) -> NativeInputFrame {
    NativeInputFrame {
        gamepad: Some(GamepadFrame {
            connected: true,
            events,
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn native_input_switches_the_device_in_the_game_and_in_a_paused_menu() {
    let mut runtime = start();
    let send = |runtime: &mut rot_app::Runtime<PlayerApp>, frame: &NativeInputFrame| {
        runtime.app_mut().action_native_frame(frame).unwrap();
    };
    let state = |runtime: &rot_app::Runtime<PlayerApp>| {
        let app = runtime.app();
        (
            app.runtime.as_ref().unwrap().input_device(),
            app.object_translation("player").unwrap()[0],
        )
    };
    runtime.step().unwrap();
    assert_eq!(state(&runtime), (InputDevice::Keyboard, 0.0));
    send(
        &mut runtime,
        &pad(vec![GamepadEvent::Button(GamepadButton::South, true)]),
    );
    assert_eq!(
        state(&runtime),
        (InputDevice::Keyboard, 0.0),
        "a running game changes on its tick"
    );
    runtime.step().unwrap();
    assert_eq!(state(&runtime), (InputDevice::Gamepad, 1.0));
    runtime.step().unwrap();
    runtime.step().unwrap();
    assert!(runtime.app().game_ui_session().unwrap().paused);

    // The menu takes the key, and no tick runs.
    let tick = runtime.app().runtime_tick();
    let menu = NativeInputFrame {
        menu: MenuInput {
            keyboard: true,
            ..Default::default()
        },
        ..Default::default()
    };
    send(&mut runtime, &menu);
    assert_eq!(state(&runtime), (InputDevice::Keyboard, 2.0));
    send(&mut runtime, &menu);
    assert_eq!(state(&runtime), (InputDevice::Keyboard, 2.0));
    send(
        &mut runtime,
        &pad(vec![GamepadEvent::Button(GamepadButton::East, true)]),
    );
    assert_eq!(state(&runtime), (InputDevice::Gamepad, 3.0));
    let key = NativeInputFrame {
        transitions: vec![(PhysicalInput::Key(InputKey::Enter), true)],
        ..Default::default()
    };
    send(&mut runtime, &key);
    assert_eq!(state(&runtime), (InputDevice::Keyboard, 4.0));
    assert_eq!(runtime.app().runtime_tick(), tick);
}
