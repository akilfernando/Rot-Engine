//! The material instances sample in the player: one painted-metal parent
//! drawn as red, blue and worn instances from the scene's flat copies, a
//! crate that flashes through per-object values, and one that swaps
//! between two materials.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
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

const INSTANCES: [&str; 3] = [
    "material-red-paint",
    "material-blue-paint",
    "material-worn-red",
];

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
    let mut scene =
        ComponentScene::read_json(fs::File::open(example.join("instances.scene.json")).unwrap())
            .unwrap();
    // The scene's copies are the material files resolved onto their
    // parents. The parent is kept because a script property names it.
    assert_eq!(scene.materials.len(), 4);
    for (id, copy) in &scene.materials {
        let resolved = library.resolve(id).unwrap();
        assert_eq!(&resolved.material, copy, "{id} matches its files");
        if INSTANCES.contains(&id.as_str()) {
            assert!(resolved.inherits_from("material-painted-metal"), "{id}");
        }
    }
    let scripted: Vec<_> = rot_scene::material_script::script_materials(&scene)
        .into_iter()
        .cloned()
        .collect();
    assert_eq!(
        scripted,
        [
            scene.materials["material-blue-paint"].clone(),
            scene.materials["material-painted-metal"].clone()
        ]
    );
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

    let sources = scene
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
    scene.bake_script_assets(sources).unwrap();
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
    let drawn = |runtime: &rot_app::Runtime<PlayerApp>, object: &str| {
        let game = runtime.app().runtime.as_ref().unwrap();
        let frame = game.draw_frame();
        let id = frame
            .scene()
            .objects
            .iter()
            .find(|drawn| drawn.id.starts_with(object))
            .and_then(|drawn| drawn.material.clone())
            .unwrap();
        let material = frame.scene().materials[&id].clone();
        (id, material)
    };
    // Each flash lasts a quarter of a one-second period; the swap comes
    // after a second and a half.
    let mut flashes = 0;
    let mut swapped_at = None;
    for tick in 1..=100 {
        runtime.step().unwrap();
        for (object, material) in [
            ("red-crate", "material-red-paint"),
            ("blue-crate", "material-blue-paint"),
            ("worn-crate", "material-worn-red"),
        ] {
            assert_eq!(
                drawn(&runtime, object),
                (material.to_owned(), scene.materials[material].clone()),
                "{object} at tick {tick}"
            );
        }
        let (flash, values) = drawn(&runtime, "flash-crate");
        if flash == "script.flash-crate-mesh" {
            flashes += 1;
            let mut expected = scene.materials["material-red-paint"].clone();
            expected.emission_color = [1.0, 0.9, 0.7];
            expected.emission_intensity = 3.0;
            assert_eq!(values, expected, "tick {tick}");
        } else {
            assert_eq!(flash, "material-red-paint", "tick {tick}");
        }
        let (swap, _) = drawn(&runtime, "swap-crate");
        if swap == "material-painted-metal" {
            swapped_at.get_or_insert(tick);
        } else {
            assert!(swapped_at.is_none(), "tick {tick}");
            assert_eq!(swap, "material-blue-paint", "tick {tick}");
        }
    }
    // Ticks 1-15 and 61-75 are lit (a quarter of 60 ticks each).
    assert!((28..=32).contains(&flashes), "{flashes}");
    assert!(
        swapped_at.is_some_and(|tick| (89..=91).contains(&tick)),
        "{swapped_at:?}"
    );
}
