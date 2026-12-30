//! The surface layers sample in the player: its height map and coats reach
//! the drawn frame with every picture loaded, and the camera walks.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::{fs, path::Path};

#[test]
fn surface_layers_sample_walks_past_its_wall_and_coats() {
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/surface-layers");
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            temp.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let path = example.join("layers.scene.json");
    let source = fs::read(&path).unwrap();
    let mut scene = ComponentScene::read_project_scene(&path).unwrap();
    let mut saved = Vec::new();
    scene.write_json(&mut saved).unwrap();
    assert_eq!(
        String::from_utf8_lossy(saved.trim_ascii_end()),
        String::from_utf8_lossy(source.trim_ascii_end()),
        "the scene re-saves to the same bytes"
    );
    let scripts = scene
        .script_asset_ids()
        .into_iter()
        .map(|id| {
            let (info, text) = assets.verify_script(id).unwrap();
            let file = ScriptFile {
                asset_id: id.to_owned(),
                path: info.source.clone(),
                text: text.to_string(),
            };
            (id.to_owned(), file)
        })
        .collect();
    scene.bake_script_assets(scripts).unwrap();
    let packaged = rot_app::creation::DrawDependencies::from_components(&scene).unwrap();
    let textures = assets.texture_snapshots();
    for (id, role) in &packaged.texture_roles {
        assert_eq!(textures[id].role, *role, "{id}");
    }
    for material in scene.materials.values() {
        for id in [
            &material.height_texture,
            &material.coat_texture,
            &material.coat_roughness_texture,
        ]
        .into_iter()
        .flatten()
        {
            assert_eq!(
                packaged.texture_roles.get(id),
                Some(&rot_assets::TextureRole::Data),
                "{id} goes into a build"
            );
        }
    }
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "layers.scene.json".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        textures,
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    for _ in 0..90 {
        runtime.step().unwrap();
    }
    let game = runtime.app().runtime.as_ref().unwrap();
    let frame = game.draw_frame();
    let scene = frame.scene();
    let drawn = |object: &str| {
        let object = scene
            .objects
            .iter()
            .find(|candidate| candidate.id.starts_with(object))
            .unwrap_or_else(|| panic!("{object} is drawn"));
        &scene.materials[object.material.as_ref().unwrap()]
    };
    assert_eq!(drawn("left-wall").height, 0.03);
    assert!(drawn("left-wall").has_height() && !drawn("right-wall").has_height());
    assert!(drawn("left-car-body").has_coat() && !drawn("right-car-body").has_coat());
    assert!(drawn("left-table-top").has_coat_map());
    let eye = frame.camera_pose().expect("the sample has a camera").eye;
    assert!(eye[0] > 1.0, "the camera walked: {eye:?}");
}
