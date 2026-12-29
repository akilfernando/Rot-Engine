//! A build of the Hill Road sample makes the same road as the Scene view and
//! editor Play, over the same terrain with the same hole.
use super::tests::{built_scene, executable_fixture};
use super::*;
use rot_scene::component_scene::ComponentSession;
use std::sync::atomic::AtomicBool;

#[test]
fn hill_road_builds_with_the_road_and_the_hole_the_editor_shows() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/hill-road")
        .canonicalize()
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::create_dir(root.join("Assets")).unwrap();
    fs::copy(
        sample.join("hill-road.scene.json"),
        root.join("hill-road.scene.json"),
    )
    .unwrap();
    for entry in fs::read_dir(sample.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), root.join("Assets").join(entry.file_name())).unwrap();
    }
    let (store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let session = ComponentSession::open(root.join("hill-road.scene.json")).unwrap();
    let player = root.join("player");
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let built = root.join("Hill Road Build");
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

    // The Scene view's road, laid on the project's terrain.
    let meshes = store.mesh_snapshots();
    let mut preview = rot_render::component_preview::project(session.scene()).unwrap();
    preview.set_ground(session.scene(), &meshes).unwrap();
    let road = session
        .scene()
        .objects
        .iter()
        .position(|object| object.id == "road")
        .unwrap();
    let shown = preview.path_mesh(road).unwrap();
    assert!(shown.on_ground && !shown.coarse && shown.length > 100.0);

    // The first frame of the built game, from what the build carries.
    let resources = rot_app::ResourceRoot::new(&built).unwrap();
    let manifest = CreationManifest::load(&resources).unwrap();
    let packed = manifest.load_meshes(&resources).unwrap();
    let terrain = "asset-277a40ad0c0de0f000000001";
    assert_eq!(
        packed[terrain], meshes[terrain],
        "the terrain with its hole"
    );
    let cut = 64 * 64 * 6 - packed[terrain].indices.len();
    assert_eq!(cut, 32 * 6, "32 squares are cut out");
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    engine.set_collision_meshes(std::sync::Arc::new(packed));
    let runtime = engine.reset_component(&built_scene(&built), 0).unwrap();
    let played = runtime.draw_frame().generated_meshes();
    let played = played.get("path-mesh.road-path-mesh").unwrap();
    assert_eq!(*played, shown.mesh, "the same road, bit for bit");
}
