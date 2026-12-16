//! The decals sample in the player: arrows on a ramp and a scorch mark
//! across a crate draw as blended boxes with their textures loaded.
use super::PlayerApp;
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::decal::Decal;
use std::{fs, path::Path};

#[test]
fn decals_sample_draws_its_arrows_and_scorch_with_their_textures() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/decals");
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
    let scene = ComponentScene::read_project_scene(&example.join("decals.scene.json")).unwrap();
    let decals: Vec<(String, Decal)> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::Decal(decal) => Some((component.id.clone(), decal.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(decals.len(), 3, "two arrows and a scorch mark");
    let textures = assets.texture_snapshots();
    for (_, decal) in &decals {
        assert!(textures.contains_key(decal.texture.as_deref().unwrap()));
    }
    let packaged = rot_app::creation::DrawDependencies::from_components(&scene).unwrap();
    for (_, decal) in &decals {
        assert!(packaged
            .texture_roles
            .contains_key(decal.texture.as_deref().unwrap()));
    }
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Decals".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        textures,
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    for _ in 0..30 {
        runtime.step().unwrap();
    }
    let game = runtime.app().runtime.as_ref().unwrap();
    let frame = game.draw_frame();
    for (id, decal) in &decals {
        let material = Decal::material_id(id);
        let drawn = &frame.scene().materials[&material];
        assert_eq!(drawn, &decal.material(), "{id}");
        assert!(
            frame
                .scene()
                .objects
                .iter()
                .any(|object| object.material.as_deref() == Some(material.as_str())),
            "{id} draws"
        );
    }
    // The higher arrow keeps its Sorting Order in Play.
    let order = frame
        .sprites()
        .and_then(|table| table.get(&Decal::material_id("arrow-high-decal")))
        .map(|draw| draw.sorting_order);
    assert_eq!(order, Some(1));
}

/// The crack-and-puddle scene: a dented crack whose Normal Map is a Linear
/// data texture, and a glossy wet patch, drawn in Play with their own
/// materials. Its pixels are read by `decal_sample_gpu_probe` in rot-render.
#[test]
fn decals_sample_crack_and_puddle_play_with_their_normal_map_and_shine() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/decals");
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
    let path = example.join("crack-and-puddle.scene.json");
    let source = fs::read(&path).unwrap();
    let scene = ComponentScene::read_project_scene(&path).unwrap();
    let mut saved = Vec::new();
    scene.write_json(&mut saved).unwrap();
    assert_eq!(
        String::from_utf8_lossy(saved.trim_ascii_end()),
        String::from_utf8_lossy(source.trim_ascii_end()),
        "the scene re-saves to the same bytes"
    );
    let decal = |id: &str| {
        scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find_map(|component| match &component.kind {
                Component::Decal(decal) if component.id == id => Some(decal.clone()),
                _ => None,
            })
            .unwrap()
    };
    let crack = decal("dented-crack-decal");
    let wet = decal("wet-patch-decal");
    let textures = assets.texture_snapshots();
    let normal = crack.normal_texture.clone().unwrap();
    assert_eq!(textures[&normal].role, rot_assets::TextureRole::Data);
    assert!(crack.normal_strength > 1.0);
    assert!(wet.roughness < 0.2 && wet.normal_texture.is_none());
    let packaged = rot_app::creation::DrawDependencies::from_components(&scene).unwrap();
    assert_eq!(
        packaged.texture_roles[&normal],
        rot_assets::TextureRole::Data
    );
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Crack and puddle".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        textures,
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    for _ in 0..30 {
        runtime.step().unwrap();
    }
    let game = runtime.app().runtime.as_ref().unwrap();
    let frame = game.draw_frame();
    let drawn = |id: &str| &frame.scene().materials[&Decal::material_id(id)];
    let crack_material = drawn("dented-crack-decal");
    assert_eq!(crack_material, &crack.material());
    assert_eq!(
        crack_material.surface_shader.as_deref(),
        Some(rot_scene::decal::decal_normal_shader())
    );
    assert_eq!(
        crack_material.shader_textures[1].texture.as_deref(),
        Some(normal.as_str())
    );
    assert!(crack_material.shader_textures[1].linear);
    let wet_material = drawn("wet-patch-decal");
    assert_eq!(wet_material, &wet.material());
    assert_eq!(wet_material.response.roughness(), Some(wet.roughness));
}
