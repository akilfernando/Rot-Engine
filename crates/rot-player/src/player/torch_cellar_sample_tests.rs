//! The Torch Cellar sample in the player, with its pictures in atlas pages
//! only: the keeper walks, turns and turns the lamp with it.
use super::{step_with_input, PlayerApp};
use rot_app::creation::{BuildScene, SceneCatalog};
use rot_app::ResourceRoot;
use rot_assets::atlas::{pack, Member};
use rot_assets::{AssetStore, AtlasMap, SpriteAtlas, TextureCompression};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::input::{ActionFrame, ActionValue};
use std::{path::Path, sync::Arc};

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;

/// The scene with its script baked in, the project's assets and the pages
/// a build makes of its pictures.
fn sample() -> (ComponentScene, AssetStore, Arc<AtlasMap>, tempfile::TempDir) {
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/torch-cellar")
        .canonicalize()
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in std::fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        let to = temp.path().join("Assets").join(entry.file_name());
        std::fs::copy(entry.path(), to).unwrap();
    }
    let (assets, issues) = AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let (files, issues) = assets.read_project_sprite_atlases();
    assert!(issues.is_empty(), "{issues:?}");
    let atlas = SpriteAtlas::read_json(&files[0].bytes).unwrap();
    assert!(atlas.folder);
    let textures = assets.texture_snapshots();
    let members: Vec<_> = (textures.iter())
        .map(|(id, texture)| Member {
            id,
            texture,
            compression: TextureCompression::None,
        })
        .collect();
    let mut map = AtlasMap::default();
    for page in pack(&atlas, &members).unwrap() {
        map.insert(&Arc::new(page), &Default::default());
    }
    assert_eq!(map.pages().count(), 1);

    let mut scene = ComponentScene::read_project_scene(&example.join("cellar.scene.json")).unwrap();
    let sources = (scene.script_asset_ids().into_iter())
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
    (scene, assets, Arc::new(map), temp)
}

#[test]
fn torch_cellar_sample_plays_from_its_atlas_and_the_lamp_turns() {
    let (scene, assets, map, _temp) = sample();
    let start = |atlases| {
        PlayerApp::from_packed_scene(
            "Torch Cellar".into(),
            Box::new(scene.clone()),
            assets.mesh_snapshots(),
            Default::default(),
            atlases,
            DT,
        )
    };
    let refused = start(None).err().expect("no picture and no page");
    assert!(refused.contains("cellar-"), "{refused}");
    let mut runtime = rot_app::Runtime::new(start(Some(map)).unwrap(), DT).unwrap();
    runtime.reset().unwrap();
    let mut walk = |move_x: f64| {
        for _ in 0..30 {
            let mut frame = ActionFrame::default();
            let value = ActionValue::Axis1d { value: move_x };
            frame.0.insert("move_x".into(), value);
            let tick = runtime.tick();
            step_with_input(&mut runtime, tick, frame).unwrap();
        }
        let game = runtime.app().runtime.as_ref().unwrap();
        let place = scene.objects.iter().position(|object| object.id == "lamp");
        let lamp = game.component_transforms().unwrap()[place.unwrap()].rotation[2];
        (runtime.app().object_translation("keeper").unwrap()[0], lamp)
    };
    let (right, facing_right) = walk(1.0);
    let (left, facing_left) = walk(-1.0);
    assert!(left < right - 1.0, "{left} {right}");
    let quarter = std::f32::consts::FRAC_PI_2;
    assert!((facing_right + quarter).abs() < 1e-3, "{facing_right}");
    assert!((facing_left - quarter).abs() < 1e-3, "{facing_left}");
}

/// An object kept into a scene whose package lacks its picture brings the
/// page that holds it.
#[test]
fn a_kept_sprite_brings_its_atlas_page_into_the_next_scene() {
    let (mut scene, _assets, map, _temp) = sample();
    for file in scene.script_files.values_mut() {
        file.text = r#"
            return {
                on_update = function(transform, properties, dt, host)
                    host.keep(host.find("key"))
                    host.load_scene("empty-room")
                end,
            }"#
        .into();
    }
    let mut empty = scene.clone();
    empty.id = "empty-room".into();
    empty.objects.retain(|object| object.id == "camera");
    empty.script_files.clear();
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    let manifest = serde_json::json!({
        "format": "rot-application", "version": 5, "title": "Empty Room",
        "scene": "scene.json", "meshes": {}, "texture_roles": {},
        "tick_nanos": DT.as_nanos() as u64,
    });
    let folder = root.join("scenes/1");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("app.json"), manifest.to_string()).unwrap();
    empty.save_new(folder.join("scene.json")).unwrap();
    let built = |scene_id: &str, manifest: &str| BuildScene {
        scene_id: scene_id.into(),
        file: format!("{scene_id}.scene.json"),
        manifest: manifest.into(),
    };
    let catalog = SceneCatalog::new(vec![
        built("torch-cellar", "app.json"),
        built("empty-room", "scenes/1/app.json"),
    ])
    .unwrap();
    let mut app = PlayerApp::from_packed_scene(
        "Torch Cellar".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        Some(map),
        DT,
    )
    .unwrap();
    app.set_catalog(ResourceRoot::new(&root).unwrap(), catalog);
    let mut runtime = rot_app::Runtime::new(app, DT).unwrap();
    runtime.reset().unwrap();
    for _ in 0..4 {
        runtime.step().unwrap();
    }
    let app = runtime.app();
    assert!(
        app.object_translation("keeper").is_none(),
        "still in the cellar"
    );
    assert!(app.object_translation("key").is_some());
    let atlases = app.content.atlases().unwrap();
    assert!(atlases.holds("cellar-key") && !atlases.holds("cellar-crate"));
}
