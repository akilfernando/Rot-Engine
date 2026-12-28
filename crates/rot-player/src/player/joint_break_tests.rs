//! A joint breaks in the same tick however often the game draws.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use serde_json::json;
use std::time::Duration;

/// A 2 kg sign on a 60 N joint, a 1 kg ball falling onto it, and a marker
/// the sign's script moves to the time it heard the break.
fn scene() -> ComponentScene {
    let body = |id: &str, y: f32, half: [f32; 3], mass: f32| {
        json!({
            "id": id, "name": id, "enabled": true, "parent": null,
            "transform": {"translation": [0.0, y, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
            "components": [
                {"id": format!("{id}-body"), "enabled": true, "type": "rigid_body", "body_type": "dynamic", "mass": mass},
                {"id": format!("{id}-collider"), "enabled": true, "type": "collider", "role": "blocker",
                 "offset": [0.0, 0.0, 0.0], "shape": {"type": "box", "half_extents": half}},
            ],
        })
    };
    let mut sign = body("sign", 5.0, [0.5, 0.25, 0.25], 2.0);
    let components = sign["components"].as_array_mut().unwrap();
    components.push(json!({
        "id": "sign-joint", "enabled": true, "type": "joint", "kind": "ball",
        "anchor": [0.0, 0.25, 0.0], "connected_anchor": [0.0, 5.25, 0.0], "break_force": 60.0,
    }));
    components.push(json!({
        "id": "sign-script", "enabled": true, "type": "script",
        "binding": {"object_id": "sign", "source_id": "sign-source", "enabled": true, "properties": {}},
        "source_kind": "asset",
    }));
    let marker = json!({
        "id": "marker", "name": "marker", "enabled": true, "parent": null,
        "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": [],
    });
    let mut scene: ComponentScene = ComponentScene::read_json(
        json!({
            "format": "rot-scene", "format_version": 23,
            "scene": {"id": "break", "objects": [sign, body("ball", 7.0, [0.1; 3], 1.0), marker]},
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let file = ScriptFile {
        asset_id: "sign-source".into(),
        path: "Assets/sign.lua".into(),
        text: r#"return {
          on_joint_break = function(transform, properties, info, host)
            host.find("marker"):set_transform({
              translation = { host.time(), 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } })
          end,
        }"#
        .into(),
    };
    scene
        .bake_script_assets([("sign-source".to_owned(), file)].into())
        .unwrap();
    scene
}

#[test]
fn a_joint_breaks_in_the_same_tick_at_two_frame_rates() {
    let run = |frame: Duration| {
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Break".into(),
            Box::new(scene()),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        runtime.set_running(true);
        while runtime.tick() < 120 {
            // The last frame may hold two ticks: stop both runs at one tick.
            let due = dt * (120 - runtime.tick()) as u32;
            runtime.advance(frame.min(due)).unwrap();
        }
        assert_eq!(runtime.tick(), 120);
        ["marker", "sign", "ball"].map(|id| runtime.app().object_translation(id).unwrap())
    };
    let slow = run(Duration::from_secs_f64(1.0 / 30.0));
    let fast = run(Duration::from_secs_f64(1.0 / 144.0));
    assert!(
        slow[0][0] > 0.3 && slow[0][0] < 1.5,
        "heard at {}",
        slow[0][0]
    );
    assert!(slow[1][1] < 4.0, "the sign fell: {:?}", slow[1]);
    assert_eq!(slow, fast);
}
