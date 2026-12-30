//! The light shafts sample in the player: its door slides across the sun,
//! and its fog and lamps are as its page says.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::path::Path;

/// The scene with its script baked in, as a build holds it.
fn sample() -> ComponentScene {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/light-shafts");
    let folder = folder.canonicalize().unwrap();
    let file = folder.join("light-shafts.scene.json");
    let mut scene = ComponentScene::read_project_scene(&file).unwrap();
    let path = "Assets/door.lua";
    let file = ScriptFile {
        asset_id: "light-shafts-door-lua".into(),
        path: path.into(),
        text: std::fs::read_to_string(folder.join(path)).unwrap(),
    };
    scene
        .bake_script_assets([(file.asset_id.clone(), file)].into())
        .unwrap();
    scene
}

#[test]
fn light_shafts_sample_slides_its_door_across_the_sun() {
    let scene = sample();
    assert!(scene.fog.unwrap().light_shafts.enabled);
    // Saved again, it holds the same: nothing at its default was written.
    let text = serde_json::to_string(&scene.fog).unwrap();
    assert!(text.contains(r#""light_shafts":{"enabled":true,"strength":1.5}"#));
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let (none, no_textures) = (Default::default(), Default::default());
    let app =
        PlayerApp::from_component_scene("Shafts".into(), Box::new(scene), none, no_textures, dt)
            .unwrap();
    let mut player = rot_app::Runtime::new(app, dt).unwrap();
    player.reset().unwrap();
    let mut places = Vec::new();
    for _ in 0..720 {
        player.step().unwrap();
        let game = player.app().runtime.as_ref().unwrap();
        let door = game.object_world_position("door").unwrap();
        places.push(door[2]);
    }
    let game = player.app().runtime.as_ref().unwrap();
    let frame = game.draw_frame();
    let glowing: Vec<_> = (frame.scene().lighting.lights())
        .filter(|(_, light)| light.light_shafts)
        .map(|(id, _)| id.to_owned())
        .collect();
    assert_eq!(glowing, ["lamp-light", "torch-light"]);
    // One turn of twelve seconds: shut, open in the middle, and shut again.
    let (first, middle, last) = (places[0], places[360], places[719]);
    assert!((first - 0.2).abs() < 0.01 && (last - 0.2).abs() < 0.01);
    assert!((middle - 1.9).abs() < 0.01, "{middle}");
}
