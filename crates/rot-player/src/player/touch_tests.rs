//! Fingers in a player: a pause takes them away, and the next ones are new.
use super::PlayerApp;
use rot_app::Application;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::game_ui::UiInput;
use rot_scene::input::{MousePosition, NativeInputFrame, TouchEvent, TouchPhase};
use serde_json::json;

fn start(script: &str) -> rot_app::Runtime<PlayerApp> {
    let text = json!({"format": "rot-scene", "format_version": 23, "scene": {
        "id": "touch", "objects": [{
            "id": "player", "name": "Player", "enabled": true, "parent": null,
            "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                "scale": [1.0, 1.0, 1.0]},
            "components": [{"id": "script", "enabled": true, "type": "script",
                "binding": {"object_id": "player", "source_id": "touch-script",
                    "enabled": true, "properties": {}},
                "source_kind": "asset"}]
        }]
    }});
    let mut scene = ComponentScene::read_json(text.to_string().as_bytes()).unwrap();
    scene
        .bake_script_assets(
            [(
                "touch-script".to_owned(),
                ScriptFile {
                    asset_id: "touch-script".into(),
                    path: "Assets/touch.lua".into(),
                    text: script.into(),
                },
            )]
            .into(),
        )
        .unwrap();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Touch".into(),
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

fn finger(finger: u64, phase: TouchPhase) -> NativeInputFrame {
    NativeInputFrame {
        touches: vec![TouchEvent {
            finger,
            phase,
            position: MousePosition {
                pixels: [40.0, 60.0],
                normalized: [0.4, 0.6],
            },
            ui: false,
            mouse: false,
        }],
        ..Default::default()
    }
}

#[test]
fn a_pause_cancels_a_finger_that_stays_on_the_screen() {
    let mut runtime = start(
        r#"return {
          on_start = function(_, _, host)
            host.ui.enable_menu(true)
            host.on("ui_menu", function() host.ui.pause(false) end)
          end,
          on_update = function(_, _, _, host)
            for _, touch in ipairs(host.touches()) do
              host.log(host.frame() .. " " .. touch.id .. " " .. touch.phase)
            end
            if host.frame() == 2 then host.ui.pause(true) end
          end,
        }"#,
    );
    let mut heard = Vec::new();
    let mut step = |runtime: &mut rot_app::Runtime<PlayerApp>| {
        runtime.step().unwrap();
        let engine = runtime.app().runtime.as_ref().unwrap();
        heard.extend(engine.script_logs().iter().map(|log| log.message.clone()));
    };
    let send = |runtime: &mut rot_app::Runtime<PlayerApp>, frame: NativeInputFrame| {
        runtime.app_mut().action_native_frame(&frame).unwrap();
    };
    send(&mut runtime, finger(1, TouchPhase::Began));
    step(&mut runtime);
    step(&mut runtime);
    assert!(runtime.app().game_ui_session().unwrap().paused);
    // The finger moves on in the paused menu, which goes away under it.
    send(&mut runtime, finger(1, TouchPhase::Moved));
    runtime
        .app_mut()
        .dispatch_game_ui(UiInput::Menu, Default::default())
        .unwrap();
    assert!(!runtime.app().game_ui_session().unwrap().paused);
    step(&mut runtime);
    send(&mut runtime, finger(1, TouchPhase::Moved));
    step(&mut runtime);
    send(&mut runtime, finger(1, TouchPhase::Ended));
    send(&mut runtime, finger(2, TouchPhase::Began));
    step(&mut runtime);
    assert_eq!(
        heard,
        ["1 1 began", "2 1 moved", "3 1 cancelled", "5 1 began"]
    );
}
