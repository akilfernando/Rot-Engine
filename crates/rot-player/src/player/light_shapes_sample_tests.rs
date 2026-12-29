//! The light shapes sample in the player: the room's window, lamp and panel
//! and the yard's sun reach the drawn frame with their pictures loaded.
use super::PlayerApp;
use rot_scene::component_scene::ComponentScene;
use rot_scene::{AreaShape, LightKind};
use std::{fs, path::Path};

#[test]
fn light_shapes_sample_plays_its_window_lamp_and_leafy_sun() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/light-shapes");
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
    let played = |file: &str| {
        let path = example.join(file);
        let source = fs::read(&path).unwrap();
        let scene = ComponentScene::read_project_scene(&path).unwrap();
        let mut saved = Vec::new();
        scene.write_json(&mut saved).unwrap();
        assert_eq!(
            String::from_utf8_lossy(saved.trim_ascii_end()),
            String::from_utf8_lossy(source.trim_ascii_end()),
            "{file} re-saves to the same bytes"
        );
        let packaged = rot_app::creation::DrawDependencies::from_components(&scene).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            file.into(),
            Box::new(scene),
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
        let lights: std::collections::BTreeMap<String, rot_scene::Light> = game
            .draw_frame()
            .scene()
            .lighting
            .lights()
            .map(|(id, light)| (id.to_owned(), light.clone()))
            .collect();
        for light in lights.values() {
            if let Some(cookie) = &light.cookie {
                assert!(assets.texture_snapshots().contains_key(&cookie.texture));
                assert!(packaged.texture_roles.contains_key(&cookie.texture));
            }
        }
        lights
    };
    let room = played("light-shapes.scene.json");
    assert_eq!(room.len(), 3);
    assert!(matches!(
        room["window-light-light"].kind,
        LightKind::Area {
            shape: AreaShape::Rectangle { width: 2.0, .. },
            ..
        }
    ));
    assert!(matches!(
        room["round-panel-light"].kind,
        LightKind::Area {
            shape: AreaShape::Disc { .. },
            ..
        }
    ));
    assert!(room["patterned-lamp-light"].cookie.is_some());
    let yard = played("leaf-shade.scene.json");
    assert_eq!(yard["sun-light"].cookie.as_ref().unwrap().size, 5.0);
}
