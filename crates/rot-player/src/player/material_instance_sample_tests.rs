//! The material instances sample in the player: one painted-metal parent
//! drawn as red, blue and worn instances from the scene's flat copies.
use super::PlayerApp;
use rot_scene::component_scene::ComponentScene;
use std::{fs, path::Path};

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn material_instances_sample_draws_the_resolved_copies_of_its_instance_files() {
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/material-instances");
    let temp = tempfile::tempdir().unwrap();
    copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let (files, issues) = assets.read_project_materials();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(files.len(), 4, "a parent and three instances");
    let mut library = rot_scene::MaterialLibrary::default();
    for file in &files {
        library.insert(&file.id, &file.source, &file.bytes, Some(&file.hash));
    }
    let scene =
        ComponentScene::read_json(fs::File::open(example.join("instances.scene.json")).unwrap())
            .unwrap();
    // The scene's copies are the instance files resolved onto their parents.
    assert_eq!(scene.materials.len(), 3);
    for (id, copy) in &scene.materials {
        let resolved = library.resolve(id).unwrap();
        assert_eq!(&resolved.material, copy, "{id} matches its files");
        assert!(resolved.inherits_from("material-painted-metal"), "{id}");
    }
    let worn = library.resolve("material-worn-red").unwrap();
    assert_eq!(
        worn.ancestors,
        ["material-red-paint", "material-painted-metal"]
    );
    assert_eq!(
        worn.material.tint,
        scene.materials["material-red-paint"].tint
    );
    assert_eq!(worn.material.shader_parameters["wear"][0], 0.35);
    let shaders: Vec<_> = scene
        .materials
        .values()
        .map(|material| material.surface_shader.clone())
        .collect();
    assert!(shaders[0].is_some() && shaders.iter().all(|shader| *shader == shaders[0]));

    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Material Instances".into(),
        Box::new(scene.clone()),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    for _ in 0..10 {
        runtime.step().unwrap();
    }
    let game = runtime.app().runtime.as_ref().unwrap();
    let frame = game.draw_frame();
    for (object, material) in [
        ("red-crate", "material-red-paint"),
        ("blue-crate", "material-blue-paint"),
        ("worn-crate", "material-worn-red"),
    ] {
        assert_eq!(
            &frame.scene().materials[material],
            &scene.materials[material]
        );
        assert!(
            frame
                .scene()
                .objects
                .iter()
                .any(|drawn| drawn.id.starts_with(object)
                    && drawn.material.as_deref() == Some(material)),
            "{object} draws {material}"
        );
    }
}
