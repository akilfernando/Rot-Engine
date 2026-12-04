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

fn skin_of(scene: &ComponentScene) -> (Vec<String>, Vec<[f32; 16]>) {
    use rot_scene::component_scene::Component;
    let skins: Vec<_> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::Skin {
                joints,
                inverse_bind_matrices,
            } => Some((joints.clone(), inverse_bind_matrices.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(skins.len(), 1, "one Skin component");
    skins[0].clone()
}

/// The 16 doubles of the first uncompressed array record named `name`.
fn matrix_at(bytes: &[u8], name: &[u8]) -> (usize, glam::DMat4) {
    // Name length, name, then type `d`, count 16, encoding 0, 128 bytes.
    let mut key = vec![name.len() as u8];
    key.extend(name);
    key.push(b'd');
    let at = bytes.windows(key.len()).position(|w| w == key).unwrap() + key.len();
    assert_eq!(&bytes[at..at + 12], [16, 0, 0, 0, 0, 0, 0, 0, 128, 0, 0, 0]);
    let start = at + 12;
    let values: Vec<f64> = bytes[start..start + 128]
        .chunks(8)
        .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
        .collect();
    (start, glam::DMat4::from_cols_slice(&values))
}

/// Rebind the first cluster's bone 0.1 further along its own Y axis, as
/// re-skinning in the source tool would; nodes and materials stay the same.
fn rebind_first_bone(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let (transform_at, transform) = matrix_at(bytes, b"Transform");
    let (link_at, link) = matrix_at(bytes, b"TransformLink");
    let shift = glam::DMat4::from_translation(glam::DVec3::new(0., 0.1, 0.));
    for (at, matrix) in [
        (link_at, link * shift),
        (transform_at, shift.inverse() * transform),
    ] {
        for (index, value) in matrix.to_cols_array().iter().enumerate() {
            out[at + index * 8..at + index * 8 + 8].copy_from_slice(&value.to_le_bytes());
        }
    }
    out
}

/// A skinned FBX keeps its skin through a Refresh after re-skinning,
/// reopening the project, placement, Save and a build that has moved with
/// its project gone.
#[test]
fn skinned_fbx_keeps_its_skin_through_refresh_reopen_and_a_relocated_build() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("project");
    fs::create_dir_all(root.join("Assets")).unwrap();
    let source = root.join("Assets/Arm.fbx");
    fs::write(
        &source,
        include_bytes!("../../../../rot-assets/tests/fixtures/fbx/skinned_arm.fbx"),
    )
    .unwrap();
    let (mut assets, errors) = AssetStore::open_project(&root).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let model = assets
        .models()
        .find(|model| model.source == "Assets/Arm.fbx")
        .unwrap()
        .clone();
    assert_eq!(model.skins.len(), 1);
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
    let mesh = model.nodes["ArmSkin"].mesh_id.clone().unwrap();
    assert!(assets.mesh(&mesh).unwrap().has_complete_skinning());

    // Refresh after the first bone was rebound: same structure, new skin.
    let original = fs::read(&source).unwrap();
    fs::write(&source, rebind_first_bone(&original)).unwrap();
    let refreshed = assets.refresh_glb_at(assets.revision(), &model.id).unwrap();
    assert_ne!(refreshed.hash, model.hash);
    assert_eq!(refreshed.skins.len(), 1);
    assert_eq!(refreshed.skins[0].joints, model.skins[0].joints);
    let moved = |a: &[f32; 16], b: &[f32; 16]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0., f32::max)
    };
    let (before, after) = (&model.skins[0], &refreshed.skins[0]);
    // Upper's bind matrix moved by 0.1; the other two did not.
    let upper = moved(
        &after.inverse_bind_matrices[0],
        &before.inverse_bind_matrices[0],
    );
    assert!((upper - 0.1).abs() < 1e-4, "{upper}");
    for joint in [1, 2] {
        let other = moved(
            &after.inverse_bind_matrices[joint],
            &before.inverse_bind_matrices[joint],
        );
        assert!(other < 1e-6, "{other}");
    }
    assert!(assets.mesh(&mesh).unwrap().has_complete_skinning());
    drop(assets);
    let (assets, errors) = AssetStore::open_project(&root).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(assets.model(&model.id), Some(&refreshed));
    assert!(assets.mesh(&mesh).unwrap().has_complete_skinning());

    // Place it through the editor command, save the scene and build.
    let path = root.join("scene.json");
    let empty = ComponentScene::from_legacy(&Session::new(Scene::empty("stage")).unwrap()).unwrap();
    let mut workspace = crate::scene_editor::component_workspace::ComponentWorkspace::new(
        path.clone(),
        ComponentSession::new(empty).unwrap(),
    );
    let asset_revision = assets.revision().to_string();
    *workspace.test_parts().1 = Some(assets);
    workspace.test_adopt_meshes();
    let revision = workspace.test_parts().0.revision().to_string();
    let reply = workspace.ai_command(
        "session",
        "scene_model_place",
        &serde_json::json!({
            "asset_id": model.id,
            "expected_session_token": "session",
            "expected_revision": revision,
            "expected_asset_revision": asset_revision,
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let placed = workspace.test_parts().0.scene().clone();
    let (joints, matrices) = skin_of(&placed);
    let names: Vec<&str> = joints
        .iter()
        .map(|id| {
            placed
                .objects
                .iter()
                .find(|object| &object.id == id)
                .unwrap()
                .name
                .as_str()
        })
        .collect();
    assert_eq!(names, ["Upper", "Fore", "Hand"]);
    assert_eq!(matrices, refreshed.skins[0].inverse_bind_matrices);
    placed.save_new(&path).unwrap();
    let assets = workspace.test_parts().1.take().unwrap();
    let session = ComponentSession::open(&path).unwrap();
    assert_eq!(skin_of(session.scene()), (joints.clone(), matrices.clone()));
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
    assert!(meshes[&mesh].has_complete_skinning());
    let scene = manifest.load_runtime_scene(&packaged).unwrap();
    assert_eq!(skin_of(scene.scene()), (joints, matrices));
}
