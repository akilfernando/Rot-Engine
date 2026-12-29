use super::tests::executable_fixture;
use super::*;
use rot_scene::component_scene::Component;
use rot_scene::ShapeWeights;

/// Three seconds of the sample's weights by renderer, one entry a tick.
fn play(
    scene: &rot_scene::component_scene::ComponentScene,
    clips: rot_behavior::Clips,
    meshes: rot_app::MeshMap,
) -> Vec<Vec<ShapeWeights>> {
    let faces = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter(|part| matches!(part.kind, Component::MeshRenderer { .. }))
        .count();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    engine.set_clips(clips);
    engine.set_collision_meshes(std::sync::Arc::new(meshes));
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    (0..180)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            let frame = runtime.draw_frame();
            let rows = frame.hierarchy().unwrap().shape_rows();
            (0..faces)
                .map(|row| rows.row(row).cloned().unwrap_or_default())
                .collect()
        })
        .collect()
}

/// A build carries a mesh's shapes and a clip's weights: the packaged Blend
/// Shapes sample plays the weights the project does.
#[test]
fn a_built_game_plays_the_faces_as_the_project_does() {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/blend-shapes")
        .canonicalize()
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("project");
    super::timeline_clip_build_test::copy_dir(&example, &root);
    let (assets, errors) = AssetStore::open_project(&root).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let model = assets.model("blend-shapes-face").unwrap();
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
    let session = ComponentSession::open(root.join("blend-shapes.scene.json")).unwrap();
    let player = directory.path().join(PLAYER);
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let build = directory.path().join("build");
    BuildRequest::capture(&session, Some(&assets))
        .unwrap()
        .publish(&build, &player, &AtomicBool::new(false))
        .unwrap();

    let packaged = rot_app::ResourceRoot::new(&build).unwrap();
    let manifest = CreationManifest::load(&packaged).unwrap();
    let scene = manifest.load_runtime_scene(&packaged).unwrap();
    let meshes = manifest.load_meshes(&packaged).unwrap();
    let clips = manifest
        .load_clips(&packaged, &Default::default())
        .unwrap()
        .clips();
    let project_meshes = assets.mesh_snapshots();
    assert_eq!(meshes, project_meshes);
    let built = play(scene.scene(), clips, meshes);
    let project_clips = rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap();
    assert_eq!(built, play(scene.scene(), project_clips, project_meshes));
    // The clip's face, then the script's: a blink at 0.5 s and at 0.1 s.
    assert_eq!(built[29][0].get("Blink"), 1.0);
    assert!((built[5][1].get("Blink") - 1.0).abs() < 1e-4);
    assert!(built[179][1].get("Smile") > 0.999);
}
