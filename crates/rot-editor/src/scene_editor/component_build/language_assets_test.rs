//! Pictures and sounds by language in a build.
use super::cli_build_test::{headless, player_fixture, tree};
use super::*;
use rot_app::creation::CreationManifest;
use rot_app::language_textures::shown;
use rot_scene::component_audio::AudioSource;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, Geometry};
use rot_scene::localization::assets::LanguageAssets;
use rot_scene::{OpaqueMaterial, Scene, Session};

const TONE: &[u8] = include_bytes!("../../../../rot-assets/tests/fixtures/audio/tone.ogg");
const TABLE: &str = "asset,en,fr\nsign,,sign-fr\nvoice,,voice-fr\nspare,,spare-fr\n";

fn png(size: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size, size);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&vec![90; (size * size * 3) as usize])
        .unwrap();
    writer.finish().unwrap();
    bytes
}

/// A project whose one scene shows `sign` and plays `voice`. `spare` and its
/// French picture are in no scene.
fn project(scratch: &Path, name: &str) -> PathBuf {
    let root = scratch.join(name);
    fs::create_dir_all(root.join("Assets")).unwrap();
    super::tests::keep_previous_saves(&root, name);
    for (id, size) in [
        ("sign", 16),
        ("sign-fr", 32),
        ("spare", 16),
        ("spare-fr", 24),
    ] {
        fs::write(root.join(format!("Assets/{id}.png")), png(size)).unwrap();
        fs::write(
            root.join(format!("Assets/{id}.png.rotmeta")),
            format!(r#"{{"id":"{id}"}}"#),
        )
        .unwrap();
    }
    for id in ["voice", "voice-fr"] {
        fs::write(root.join(format!("Assets/{id}.ogg")), TONE).unwrap();
        fs::write(
            root.join(format!("Assets/{id}.ogg.rotmeta")),
            format!(r#"{{"id":"{id}"}}"#),
        )
        .unwrap();
    }
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.materials.insert(
        "painted".into(),
        OpaqueMaterial {
            base_color_texture: Some("sign".into()),
            ..OpaqueMaterial::default()
        },
    );
    let part = |id: &str, kind| ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    };
    scene.objects[0].components = vec![
        part(
            "sign-mesh",
            Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: Some("painted".into()),
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        ),
        part(
            "voice-source",
            Component::AudioSource(AudioSource {
                clip: Some("voice".into()),
                ..Default::default()
            }),
        ),
    ];
    scene.save_new(root.join("scene.json")).unwrap();
    fs::write(root.join("strings.csv"), "key,en,fr\nplay,Play,Jouer\n").unwrap();
    root
}

fn manifest(built: &Path) -> (rot_app::ResourceRoot, CreationManifest) {
    let root = rot_app::ResourceRoot::new(built).unwrap();
    let manifest = CreationManifest::load(&root).unwrap();
    (root, manifest)
}

#[test]
fn a_built_game_carries_both_languages_and_only_for_what_it_uses() {
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let project = project(scratch.path(), "Signs");
    fs::write(project.join("localized-assets.csv"), TABLE).unwrap();
    let out = scratch.path().join("built");
    let built = headless(&project, &out, false, &player).unwrap();
    assert!(built.warnings().is_empty(), "{:?}", built.warnings());

    let (root, manifest) = manifest(&out);
    let names: Vec<&String> = manifest.language_assets.iter().collect();
    assert_eq!(names, ["sign-fr", "voice-fr"], "spare is in no scene");
    assert!(!manifest.textures.contains_key("spare-fr"));
    // The scene still names the originals.
    let scene = super::tests::built_scene(&out);
    assert_eq!(
        scene.materials["painted"].base_color_texture.as_deref(),
        Some("sign")
    );

    // What the player loads draws the French picture under the original's
    // name, at its own size.
    let table =
        LanguageAssets::parse_bytes(&fs::read(out.join("localized-assets.csv")).unwrap()).unwrap();
    let textures = manifest.load_textures(&root).unwrap();
    assert_eq!(textures["sign"].width, 16);
    let french = shown(&textures, &table.choices("fr", None)).unwrap();
    assert_eq!(french["sign"].width, 32);
    assert!(shown(&textures, &table.choices("en", None)).is_none());
    let sounds = manifest.load_sounds(&root).unwrap();
    assert!(sounds.contains_key("voice") && sounds.contains_key("voice-fr"));

    // Their files are apart, so the report can say what they add.
    let files = tree(&out);
    let added: Vec<u64> = files
        .iter()
        .filter(|(path, _)| path.starts_with("assets/languages"))
        .map(|(_, (bytes, _))| bytes.len() as u64)
        .collect();
    assert_eq!(added.len(), 2, "{:?}", files.keys());
    let report = crate::build_size::SizeReport::read(&out, false).unwrap();
    assert_eq!(report.languages, (2, added.iter().sum()));
}

#[test]
fn a_build_without_the_table_holds_the_same_files() {
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let project = project(scratch.path(), "Signs");
    let plain = scratch.path().join("plain");
    headless(&project, &plain, false, &player).unwrap();
    let text = fs::read_to_string(plain.join(rot_app::creation::DESCRIPTOR_NAME)).unwrap();
    assert!(!text.contains("language_assets"), "{text}");
    let files = tree(&plain);
    assert!(
        !files
            .keys()
            .any(|path| path.starts_with("assets/languages")
                || path.ends_with("localized-assets.csv"))
    );
    // A table that says nothing for this scene adds only itself.
    fs::write(
        project.join("localized-assets.csv"),
        "asset,en,fr\nspare,,spare-fr\n",
    )
    .unwrap();
    let idle = scratch.path().join("idle");
    headless(&project, &idle, false, &player).unwrap();
    let mut idle = tree(&idle);
    assert!(idle.remove(Path::new("localized-assets.csv")).is_some());
    assert!(idle == files, "{:?}", idle.keys());
}

#[test]
fn a_removed_or_different_asset_is_a_build_warning_and_the_original_ships() {
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let project = project(scratch.path(), "Signs");
    fs::write(
        project.join("localized-assets.csv"),
        "asset,en,fr\nsign,voice,gone\nvoice,,voice-fr\n",
    )
    .unwrap();
    let out = scratch.path().join("built");
    let built = headless(&project, &out, false, &player).unwrap();
    assert_eq!(built.warnings().len(), 2, "{:?}", built.warnings());
    assert!(built.warnings()[0].contains("(en)") && built.warnings()[1].contains("gone"));
    let (root, manifest) = manifest(&out);
    let table =
        LanguageAssets::parse_bytes(&fs::read(out.join("localized-assets.csv")).unwrap()).unwrap();
    let textures = manifest.load_textures(&root).unwrap();
    assert!(shown(&textures, &table.choices("fr", Some("en"))).is_none());
}

#[test]
fn a_broken_table_stops_the_build_with_its_line() {
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let project = project(scratch.path(), "Signs");
    fs::write(
        project.join("localized-assets.csv"),
        "asset,en,fr\nsign,a,b,c\n",
    )
    .unwrap();
    let out = scratch.path().join("built");
    let error = headless(&project, &out, false, &player).unwrap_err();
    let error = format!("{error:?}");
    assert!(
        error.contains("localized-assets.csv") && error.contains('2'),
        "{error}"
    );
    assert!(!out.exists());
}

/// What only an address brings has its other languages with it, in the build
/// and in Play, and both say what they pass over.
#[test]
fn an_addressed_asset_brings_its_other_languages() {
    use crate::scene_editor::PlayAddressed;
    use rot_app::creation::{AddressedGame, PartMedia};
    use rot_behavior::{Engine, Limits};
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let project = project(scratch.path(), "Signs");
    let assets = project.join("Assets");
    for id in ["bark", "bark-fr"] {
        fs::write(assets.join(format!("{id}.ogg")), TONE).unwrap();
        let sidecar = assets.join(format!("{id}.ogg.rotmeta"));
        fs::write(sidecar, format!(r#"{{"id":"{id}"}}"#)).unwrap();
    }
    for (file, address) in [("spare.png", "signs/spare"), ("bark.ogg", "sounds/bark")] {
        super::addressed_test::set_address(&project, file, address);
    }
    let table = "asset,en,fr\nspare,,spare-fr\nbark,gone,bark-fr\n";
    fs::write(project.join("localized-assets.csv"), table).unwrap();
    let out = scratch.path().join("built");
    let built = headless(&project, &out, false, &player).unwrap();
    assert_eq!(built.warnings().len(), 1, "{:?}", built.warnings());
    assert!(built.warnings()[0].contains("gone"));
    let own: Vec<_> = tree(&out).into_keys().collect();
    for id in ["spare", "spare-fr", "bark", "bark-fr"] {
        let there = |path: &PathBuf| {
            path.starts_with("addressed") && path.file_stem().is_some_and(|stem| stem == id)
        };
        assert!(own.iter().any(there), "{id} in {own:?}");
    }

    // A script loads both, lets both go and has objects use them.
    let scene = super::addressed_same_test::scripted(
        "stage",
        "host.assets.load('signs/spare', function(asset)
            host.self:add_component('Decal', { texture = asset.id })
            asset:release()
        end, { ticks = 1 })
        host.assets.load('sounds/bark', function(asset)
            host.self:add_component('AudioSource', { clip = asset.id })
            asset:release()
        end, { ticks = 1 })",
    );
    let (store, _) = AssetStore::open_project(&project).unwrap();
    let play = PlayAddressed::capture(&store).unwrap().unwrap().assets;
    let root = rot_app::ResourceRoot::new(&out).unwrap();
    let game = AddressedGame::load(&root).unwrap().unwrap();
    let table = LanguageAssets::parse_bytes(table.as_bytes()).unwrap();
    for (place, all) in [
        ("the editor", play),
        ("the build", game.for_scene(Default::default())),
    ] {
        let mut engine = Engine::new(Limits::default()).unwrap();
        engine.set_addressed(Some(all));
        let mut run = engine.reset_component(&scene, 0).unwrap();
        (0..40).for_each(|_| engine.step(&mut run).unwrap());
        let content: Vec<_> = run.loaded_content().collect();
        let media: Vec<_> = content.iter().filter_map(|c| PartMedia::of(c)).collect();
        let textures: rot_app::TextureMap = (media.iter())
            .flat_map(|media| media.textures.clone())
            .collect();
        let french = shown(&textures, &table.choices("fr", None)).unwrap();
        assert_eq!(
            (textures["spare"].width, french["spare"].width),
            (16, 24),
            "{place}"
        );
        let sounds: BTreeSet<_> = media.iter().flat_map(|media| media.sounds.keys()).collect();
        assert_eq!(sounds.len(), 2, "{place}: {sounds:?}");
    }
}
