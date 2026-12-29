//! Shader Values in the player: a script's set reaches the drawn frame,
//! and a restarted game is back at the project's defaults.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::shader_values::{ShaderValue, ShaderValueKind};
use serde_json::json;

#[test]
fn a_set_reaches_the_drawn_frame_and_a_new_run_starts_at_the_default() {
    let text = json!({"format": "rot-scene", "format_version": 23, "scene": {
        "id": "rain", "objects": [{
            "id": "weather", "name": "Weather", "enabled": true, "parent": null,
            "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                "scale": [1.0, 1.0, 1.0]},
            "components": [{"id": "script", "enabled": true, "type": "script",
                "binding": {"object_id": "weather", "source_id": "weather-script",
                    "enabled": true, "properties": {}},
                "source_kind": "asset"}]
        }]
    }});
    let mut scene = ComponentScene::read_json(text.to_string().as_bytes()).unwrap();
    let script = r#"return { on_update = function(_, _, _, host)
        host.shader.set("wetness", host.shader.get("wetness") + 0.25)
    end }"#;
    let file = ScriptFile {
        asset_id: "weather-script".into(),
        path: "Assets/weather.lua".into(),
        text: script.into(),
    };
    scene
        .bake_script_assets([("weather-script".to_owned(), file)].into())
        .unwrap();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let mut app = PlayerApp::from_component_scene(
        "Rain".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    app.set_shader_values(vec![ShaderValue {
        name: "wetness".into(),
        kind: ShaderValueKind::Number,
        default: [0.25, 0.0, 0.0, 0.0],
    }]);
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    let wetness = |runtime: &rot_app::Runtime<PlayerApp>| {
        let game = runtime.app().runtime.as_ref().unwrap();
        game.draw_frame().shader_values().unwrap().rows()[0][0]
    };
    for _ in 0..2 {
        runtime.reset().unwrap();
        assert_eq!(wetness(&runtime), 0.25);
        runtime.step().unwrap();
        runtime.step().unwrap();
        assert_eq!(wetness(&runtime), 0.75);
    }
}
