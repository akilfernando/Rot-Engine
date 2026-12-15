//! A build of the Debug Draw sample, whose two balls share a Physics
//! Material file, carries the file and bounces as editor Play does.
use super::tests::{built_scene, executable_fixture};
use super::*;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::physics_material::PhysicsMaterial;
use std::sync::atomic::AtomicBool;

const ID: &str = "physmat-debug-draw-bouncy";

/// Each ball's height every tick for four seconds.
fn heights(scene: &ComponentScene) -> Vec<[f32; 2]> {
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    (0..240)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            ["ball-a", "ball-b"].map(|id| runtime.object_translation(id).unwrap()[1])
        })
        .collect()
}

#[test]
fn debug_draw_builds_with_its_physics_material_and_bounces_as_editor_play() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/debug-draw")
        .canonicalize()
        .unwrap();
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("physics-material-build-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let root = directory.path();
    fs::create_dir(root.join("Assets")).unwrap();
    fs::copy(
        sample.join("scanner.scene.json"),
        root.join("scanner.scene.json"),
    )
    .unwrap();
    for entry in fs::read_dir(sample.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), root.join("Assets").join(entry.file_name())).unwrap();
    }
    let (store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let session = ComponentSession::open(root.join("scanner.scene.json")).unwrap();
    let player = root.join("player");
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let built = root.join("Debug Draw Build");
    BuildRequest::capture(&session, Some(&store))
        .unwrap()
        .publish_output(
            &built,
            &player,
            &AtomicBool::new(false),
            OutputFormat::Folder,
            |_| {},
        )
        .unwrap();
    let scene = built_scene(&built);
    let file = fs::read(root.join("Assets/Bouncy.physmat.json")).unwrap();
    assert_eq!(
        scene.physics_materials,
        [(ID.to_owned(), PhysicsMaterial::read_json(&file).unwrap())].into()
    );

    // Editor Play bakes the same file into its copy of the scene.
    let (play, _) =
        super::super::script_assets::resolved_for_play(session.scene(), Some(&store)).unwrap();
    let play = play.unwrap();
    assert_eq!(play.physics_materials, scene.physics_materials);
    let built_heights = heights(&scene);
    assert_eq!(built_heights, heights(&play));
    // Both balls bounce: each rises again after first reaching the floor.
    for ball in 0..2 {
        let landed = built_heights
            .iter()
            .position(|tick| tick[ball] < 0.0)
            .unwrap();
        let rebound = built_heights[landed..]
            .iter()
            .map(|tick| tick[ball])
            .fold(f32::MIN, f32::max);
        assert!(rebound > 1.0, "ball {ball} rose to {rebound}");
    }
}
