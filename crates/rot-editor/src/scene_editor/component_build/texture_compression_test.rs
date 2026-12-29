//! A texture's Compression in a build: None ships the source and the player
//! loads it uncompressed; the manifest's texture settings do not change.
use super::tests::executable_fixture;
use super::*;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, Geometry};
use rot_scene::{OpaqueMaterial, Scene, Session};

fn png(size: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size, size);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let pixels: Vec<u8> = (0..size * size * 3).map(|i| (i * 37 % 251) as u8).collect();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
    bytes
}

/// Build a project whose one material uses `Assets/tile.png` with this
/// sidecar, and return the packaged folder.
fn build(folder: &Path, name: &str, sidecar: &str) -> PathBuf {
    let root = folder.join(name);
    fs::create_dir_all(root.join("Assets")).unwrap();
    fs::write(root.join("Assets/tile.png"), png(64)).unwrap();
    fs::write(root.join("Assets/tile.png.rotmeta"), sidecar).unwrap();
    let player = root.join("player");
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let (assets, issues) = AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");

    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.materials.insert(
        "tiles".into(),
        OpaqueMaterial {
            base_color_texture: Some("tile".into()),
            ..OpaqueMaterial::default()
        },
    );
    scene.objects[0].components = vec![ComponentInstance {
        id: "tile-mesh".into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry: Geometry::Cube,
            tint: [1.0; 4],
            material: Some("tiles".into()),
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows: Default::default(),
            is_static: false,
        },
    }];
    let path = root.join("scene.json");
    scene.save_new(&path).unwrap();
    let session = ComponentSession::open(&path).unwrap();
    let destination = folder.join(format!("{name}-build"));
    BuildRequest::capture(&session, Some(&assets))
        .unwrap()
        .publish(&destination, &player, &AtomicBool::new(false))
        .unwrap();
    destination
}

#[test]
fn compression_none_ships_the_source_and_the_player_loads_it_uncompressed() {
    let folder = tempfile::tempdir().unwrap();
    let automatic = build(
        folder.path(),
        "automatic",
        r#"{"id":"tile","texture_max_size":32,"texture_filter":"pixel"}"#,
    );
    let none = build(
        folder.path(),
        "none",
        r#"{"id":"tile","texture_max_size":32,"texture_filter":"pixel","texture_compression":"none"}"#,
    );
    let load = |built: &Path| {
        let resources = rot_app::ResourceRoot::new(built).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        let textures = manifest.load_textures(&resources).unwrap();
        let text = fs::read_to_string(built.join(rot_app::creation::DESCRIPTOR_NAME)).unwrap();
        (manifest, textures, text)
    };
    let (auto_manifest, auto_textures, auto_text) = load(&automatic);
    let (none_manifest, none_textures, none_text) = load(&none);

    // Automatic still cooks BC1 for an opaque Base Color.
    assert!(auto_manifest.textures["tile"].ends_with(".rottex"));
    assert_eq!(
        auto_textures["tile"].format,
        rot_assets::TextureFormat::Bc1Srgb
    );
    // None ships the source file byte for byte and loads uncompressed; the
    // player applies Max Size to the full-size source at load.
    let shipped = &none_manifest.textures["tile"];
    assert!(shipped.ends_with(".png"), "{shipped}");
    assert_eq!(fs::read(none.join(shipped)).unwrap(), png(64));
    let loaded = &none_textures["tile"];
    assert_eq!(loaded.format, rot_assets::TextureFormat::Rgba8Srgb);
    assert_eq!((loaded.width, loaded.height), (32, 32));
    assert_eq!(
        (auto_textures["tile"].width, auto_textures["tile"].height),
        (32, 32)
    );

    // The texture settings a player reads are the same with and without
    // the setting, and the manifest never names it.
    assert_eq!(
        auto_manifest.texture_settings,
        none_manifest.texture_settings
    );
    assert_eq!(
        none_manifest.texture_settings["tile"].filter,
        rot_assets::TextureFilterMode::Pixel
    );
    let settings = |text: &str| {
        serde_json::from_str::<serde_json::Value>(text).unwrap()["texture_settings"].clone()
    };
    assert_eq!(settings(&auto_text), settings(&none_text));
    assert!(!none_text.contains("compression"), "{none_text}");
}
