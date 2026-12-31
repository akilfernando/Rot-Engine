//! The ribbons sample in editor Play and in a build.
use super::addressed_play_test::build;
use super::*;
use crate::scene_editor::script_assets;
use rot_behavior::{Engine, Limits};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::particles::ParticleFrame;

const PULSE: &str = "asset-9b24d7e10c6a583f7de1b05a";

/// What each of the first ticks draws.
fn play(scene: &ComponentScene) -> Vec<Arc<ParticleFrame>> {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut run = engine.reset_component(scene, 0).unwrap();
    let step = |_| {
        engine.step(&mut run).unwrap();
        Arc::clone(run.draw_frame().particles().unwrap())
    };
    (0..90).map(step).collect()
}

#[test]
fn the_ribbons_sample_draws_the_same_in_editor_play_and_in_its_build() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ribbons");
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("Ribbons");
    crate::scene_editor::copy_canopy_sample(&sample, &root).unwrap();
    // The scene that a project without build settings builds.
    fs::rename(root.join("ribbons.scene.json"), root.join("scene.json")).unwrap();
    let (store, issues) = AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert!(store.texture(PULSE).is_some());
    let session = ComponentSession::open(root.join("scene.json")).unwrap();
    let (scene, _) =
        script_assets::resolved_with_open_scenes(session.scene(), &[], Some(&store)).unwrap();
    let editor = play(&scene.unwrap());

    let folder = build(&root);
    let resources = rot_app::ResourceRoot::new(&folder).unwrap();
    let manifest = CreationManifest::load(&resources).unwrap();
    let textures = manifest.load_textures(&resources).unwrap();
    assert!(textures.contains_key(PULSE), "the build holds the picture");
    let game = play(
        &manifest
            .load_runtime_scene(&resources)
            .unwrap()
            .into_scene(),
    );

    for (tick, (editor, game)) in editor.iter().zip(&game).enumerate() {
        assert_eq!(editor.systems.len(), 3, "tick {tick}");
        assert_eq!(editor.trail_points, game.trail_points, "tick {tick}");
        assert_eq!(editor.trail_alongs, game.trail_alongs, "tick {tick}");
        for (editor, game) in editor.systems.iter().zip(&game.systems) {
            assert_eq!(editor.trail, game.trail);
            assert_eq!(editor.texture, game.texture);
            assert_eq!(editor.trail_picture, game.trail_picture);
        }
    }
    let first = |frame: &ParticleFrame| frame.trail_alongs[0];
    assert_ne!(first(&editor[0]), first(&editor[89]), "it scrolls");
}
