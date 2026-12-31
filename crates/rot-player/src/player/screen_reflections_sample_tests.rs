//! The screen reflections sample in the player: its cart rolls over the wet
//! floor, and its settings and probe are as its page says.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::path::Path;

/// The scene with its script baked in, as a build holds it.
fn sample() -> ComponentScene {
    let folder =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/screen-reflections");
    let folder = folder.canonicalize().unwrap();
    let file = folder.join("screen-reflections.scene.json");
    let mut scene = ComponentScene::read_project_scene(&file).unwrap();
    let path = "Assets/cart.lua";
    let file = ScriptFile {
        asset_id: "screen-reflections-cart-lua".into(),
        path: path.into(),
        text: std::fs::read_to_string(folder.join(path)).unwrap(),
    };
    scene
        .bake_script_assets([(file.asset_id.clone(), file)].into())
        .unwrap();
    scene
}

#[test]
fn screen_reflections_sample_rolls_its_cart_over_the_wet_floor() {
    let scene = sample();
    let look = scene.post_process.as_ref().unwrap().screen_reflections;
    assert!(look.enabled && look.distance == 12.0);
    assert_eq!(look.quality, rot_scene::ReflectionQuality::Medium);
    // The floor is smooth enough to mirror, and the walls are not.
    let rough = |id: &str| match scene.materials[id].response {
        rot_scene::MaterialResponse::Dielectric { roughness } => roughness,
        _ => panic!("{id} is lit"),
    };
    assert!(rough("wet") < 0.6 * look.roughness_limit);
    assert!(rough("plaster") > look.roughness_limit);
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let (none, no_textures) = (Default::default(), Default::default());
    let app = PlayerApp::from_component_scene(
        "Reflections".into(),
        Box::new(scene),
        none,
        no_textures,
        dt,
    )
    .unwrap();
    let mut player = rot_app::Runtime::new(app, dt).unwrap();
    player.reset().unwrap();
    let mut places = Vec::new();
    for _ in 0..480 {
        player.step().unwrap();
        let game = player.app().runtime.as_ref().unwrap();
        places.push(game.object_world_position("cart").unwrap()[0]);
    }
    let game = player.app().runtime.as_ref().unwrap();
    let frame = game.draw_frame();
    let probes = frame.hierarchy().unwrap().reflection_probes();
    assert_eq!(probes.len(), 1);
    assert_eq!(
        probes[0].probe.panorama.as_deref(),
        Some("screen-reflections-room-hdr")
    );
    // One turn of eight seconds: right, back, left and back.
    let (right, left, last) = (places[119], places[359], places[479]);
    assert!((right - 2.2).abs() < 0.01, "{right}");
    assert!((left + 2.2).abs() < 0.01, "{left}");
    assert!(last.abs() < 0.05, "{last}");
}
