//! The snow storm sample in the player and in editor Play, neither with a
//! graphics device: its script fills the air, and both count the same.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::path::Path;

/// The scene with its script baked in, as a build holds it.
fn sample() -> ComponentScene {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/snow-storm");
    let folder = folder.canonicalize().unwrap();
    let mut scene = ComponentScene::read_project_scene(&folder.join("storm.scene.json")).unwrap();
    let path = "Assets/storm.lua";
    let file = ScriptFile {
        asset_id: "snow-storm-lua".into(),
        path: path.into(),
        text: std::fs::read_to_string(folder.join(path)).unwrap(),
    };
    scene
        .bake_script_assets([(file.asset_id.clone(), file)].into())
        .unwrap();
    scene
}

/// The numbers of the flakes held, and the steps kept to work them out.
fn storm(game: &rot_behavior::Runtime) -> (u64, u64, u64) {
    let frame = game.draw_frame();
    let particles = frame.particles().expect("a particle frame");
    assert!(particles.particles.is_empty(), "none is on the CPU");
    let [storm] = &particles.gpu[..] else {
        panic!("one system that Simulates on GPU")
    };
    let steps = storm.steps.range();
    (storm.tail, storm.head, steps.end - steps.start)
}

#[test]
fn snow_storm_sample_fills_the_air_the_same_in_editor_play() {
    assert!(rot_scene::particles::gpu::gpu_warnings(&sample()).is_empty());
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let (none, no_textures) = (Default::default(), Default::default());
    let app =
        PlayerApp::from_component_scene("Storm".into(), Box::new(sample()), none, no_textures, dt)
            .unwrap();
    let mut player = rot_app::Runtime::new(app, dt).unwrap();
    player.reset().unwrap();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: dt.as_secs_f64(),
        ..Default::default()
    })
    .unwrap();
    let mut editor = engine.reset_component(&sample(), 0).unwrap();
    let mut most = 0;
    for tick in 1..=900_u64 {
        player.step().unwrap();
        engine.step(&mut editor).unwrap();
        let (tail, head, steps) = storm(player.app().runtime.as_ref().unwrap());
        assert_eq!(
            (tail, head, steps),
            storm(&editor),
            "editor Play tick {tick}"
        );
        assert_eq!(head, tick * 750, "no flake was held back");
        assert!(steps <= 480 + 64, "{steps}");
        most = most.max(head - tail);
    }
    assert!((359_000..=361_000).contains(&most), "{most}");
}
