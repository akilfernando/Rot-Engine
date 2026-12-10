//! The Timeline Files sample in a player built from its project files: one
//! Timeline file, Gate, played by two scenes that bind its Door slot to
//! different objects, matching the same scenes run as in editor Play.
use super::PlayerApp;
use rot_scene::component_scene::ComponentScene;
use rot_scene::Transform;
use std::{fs, path::Path};

/// A scene of the sample with its Timeline files baked in, as a build
/// cooks it.
fn baked(scene: &str) -> (rot_assets::AssetStore, ComponentScene) {
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/timeline-files");
    let (assets, issues) = rot_assets::AssetStore::open_project(&example).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_json(fs::File::open(example.join(scene)).unwrap()).unwrap();
    let (files, issues) = assets.read_project_timeline_files();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(files.len(), 1, "Gate");
    for file in files {
        let sequence =
            rot_scene::timeline_sequence::TimelineSequence::read_json(&file.bytes).unwrap();
        scene.timeline_sequences.insert(file.id, sequence);
    }
    scene.validate().unwrap();
    (assets, scene)
}

/// The pose of `id` in a built game and in editor Play at each of `ticks`.
fn run(scene: &str, id: &str, ticks: &[usize]) -> Vec<(Transform, Transform)> {
    let (assets, scene) = baked(scene);
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Timeline Files".into(),
        Box::new(scene.clone()),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    let mut built = rot_app::Runtime::new(app, dt).unwrap();
    built.reset().unwrap();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let mut play = engine.reset_component(&scene, 0).unwrap();
    let index = scene
        .objects
        .iter()
        .position(|object| object.id == id)
        .unwrap();
    let last = *ticks.iter().max().unwrap();
    let mut out = Vec::new();
    for tick in 1..=last {
        built.step().unwrap();
        engine.step(&mut play).unwrap();
        if ticks.contains(&tick) {
            let game = built.app().runtime.as_ref().unwrap();
            out.push((
                game.component_transforms().unwrap()[index].clone(),
                play.component_transforms().unwrap()[index].clone(),
            ));
        }
    }
    out
}

#[test]
fn timeline_files_sample_two_scenes_bind_one_file_and_both_move() {
    let ticks = [1, 45, 90, 120, 180, 239];
    for (scene, id) in [("yard.scene.json", "gate"), ("dock.scene.json", "hatch")] {
        let poses = run(scene, id, &ticks);
        for ((built, play), tick) in poses.iter().zip(ticks) {
            for axis in 0..3 {
                assert!(
                    (built.translation[axis] - play.translation[axis]).abs() < 1e-4,
                    "{scene} tick {tick}: {built:?} vs {play:?}"
                );
            }
        }
        let height = |at: usize| {
            poses[ticks.iter().position(|t| *t == at).unwrap()]
                .0
                .translation[1]
        };
        assert!(height(1) < 1.6, "{scene} starts closed: {}", height(1));
        assert!(
            (height(120) - 4.4).abs() < 1e-3,
            "{scene} is open at 2 s: {}",
            height(120)
        );
        assert!(height(239) < height(180), "{scene} closes again");
        // A second run of the same scene matches the first.
        assert_eq!(run(scene, id, &ticks), poses, "{scene} runs the same twice");
    }
}
