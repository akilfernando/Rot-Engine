use super::tests::executable_fixture;
use super::*;
use rot_scene::{component_scene::ComponentScene, Scene, Session};

/// An FBX model imported from Assets builds, and the package still loads its
/// mesh after both the package and the project have moved.
#[test]
fn relocated_build_contains_an_fbx_model() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("project");
    fs::create_dir_all(root.join("Assets")).unwrap();
    fs::write(
        root.join("Assets/Crate.fbx"),
        include_bytes!("../../../../rot-assets/tests/fixtures/fbx/textured_cube.fbx"),
    )
    .unwrap();
    let (assets, errors) = AssetStore::open_project(&root).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let model = assets
        .models()
        .find(|model| model.source == "Assets/Crate.fbx")
        .unwrap()
        .clone();
    let crate_node = &model.nodes["Crate"];
    let mesh = crate_node.mesh_id.clone().unwrap();
    let mut scene = Scene::demo();
    scene.objects[0].mesh = Some(mesh.clone());
    let path = root.join("scene.json");
    ComponentScene::from_legacy(&Session::new(scene).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let session = ComponentSession::open(&path).unwrap();
    let player = directory.path().join(PLAYER);
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let build = directory.path().join("build");
    BuildRequest::capture(&session, Some(&assets))
        .unwrap()
        .publish(&build, &player, &AtomicBool::new(false))
        .unwrap();
    let relocated = directory.path().join("relocated");
    fs::rename(&build, &relocated).unwrap();
    fs::rename(&root, directory.path().join("offline-source")).unwrap();
    let packaged = rot_app::ResourceRoot::new(&relocated).unwrap();
    let manifest = CreationManifest::load(&packaged).unwrap();
    let meshes = manifest.load_meshes(&packaged).unwrap();
    assert_eq!(meshes[&mesh].as_ref(), assets.mesh(&mesh).unwrap());
    assert_eq!(meshes[&mesh].indices.len(), 36);
    assert!(manifest.meshes.contains_key(&mesh));
}
