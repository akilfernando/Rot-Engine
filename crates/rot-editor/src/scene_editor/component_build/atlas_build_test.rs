//! Builds of the Torch Cellar sample with and without its Sprite Atlas.
use super::tests::{built_scene, executable_fixture};
use super::*;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ComponentSession};
use std::sync::atomic::AtomicBool;

struct Project {
    directory: tempfile::TempDir,
    scene: &'static str,
}

impl Project {
    fn new() -> Self {
        Self::of("torch-cellar", "cellar.scene.json")
    }

    /// A copy of a sample folder and one scene of it.
    fn of(sample: &str, scene: &'static str) -> Self {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content")
            .join(sample)
            .canonicalize()
            .unwrap();
        let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&tmp).unwrap();
        let directory = tempfile::Builder::new()
            .prefix("sprite-atlas-build-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        let root = directory.path();
        fs::create_dir(root.join("Assets")).unwrap();
        for entry in fs::read_dir(sample.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), root.join("Assets").join(entry.file_name())).unwrap();
        }
        fs::copy(sample.join(scene), root.join(scene)).unwrap();
        let player = root.join("player");
        fs::write(&player, b"test player").unwrap();
        executable_fixture(&player, 0o755);
        Self { directory, scene }
    }

    /// Build to a folder and return its asset files with their manifest.
    fn build(&self, name: &str) -> (Vec<(String, Vec<u8>)>, CreationManifest) {
        let root = self.directory.path();
        let (store, issues) = AssetStore::open_project(root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let session = ComponentSession::open(root.join(self.scene)).unwrap();
        let built = root.join(name);
        BuildRequest::capture(&session, Some(&store))
            .unwrap()
            .publish_output(
                &built,
                &root.join("player"),
                &AtomicBool::new(false),
                OutputFormat::Folder,
                |_| {},
            )
            .unwrap();
        built_scene(&built);
        let resources = rot_app::ResourceRoot::new(&built).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        let textures = manifest.load_textures(&resources).unwrap();
        let atlases = manifest.load_atlases(&resources, &textures).unwrap();
        assert_eq!(atlases.is_some(), !manifest.atlas_pages.is_empty());
        let mut files: Vec<_> = fs::read_dir(built.join("assets"))
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                (name, fs::read(entry.path()).unwrap())
            })
            .collect();
        files.sort();
        (files, manifest)
    }
}

const PICTURES: [&str; 7] = [
    "cellar-barrel",
    "cellar-crate",
    "cellar-keeper",
    "cellar-key",
    "cellar-mushroom",
    "cellar-tiles",
    "cellar-torch",
];

#[test]
fn a_build_holds_the_page_in_place_of_the_pictures_it_packs() {
    let project = Project::new();
    let atlas = project.directory.path().join("Assets/Cellar.atlas");
    let (packed, manifest) = project.build("Packed");
    let names: Vec<_> = packed.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names.len(), 1, "{names:?}");
    assert!(names[0].starts_with("atlas-page-") && names[0].ends_with(".png"));
    assert!(manifest.textures.is_empty(), "{:?}", manifest.textures);
    let page = manifest.atlas_pages.values().next().unwrap();
    assert!(page.sprites.keys().eq(PICTURES.iter()), "{page:?}");
    // Again, and the same bytes.
    assert_eq!(project.build("Packed Again").0, packed);

    // The Game UI reads a picture itself, so that one is there as well.
    let path = project.directory.path().join("cellar.scene.json");
    let original = fs::read(&path).unwrap();
    let mut scene = ComponentScene::read_json(&original[..]).unwrap();
    let mut add = |id: &str, parent: Option<&str>, parts: Vec<Component>| {
        let mut object = scene.objects[0].clone();
        object.id = id.into();
        object.name = id.into();
        object.parent = parent.map(str::to_owned);
        object.components = (parts.into_iter().enumerate())
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect();
        scene.objects.push(object);
    };
    add("hud", None, vec![Component::UiCanvas(Default::default())]);
    let image = rot_scene::game_ui::UiImage {
        texture: Some("cellar-key".into()),
        ..Default::default()
    };
    let parts = vec![
        Component::UiRect(Default::default()),
        Component::UiImage(image),
    ];
    add("held", Some("hud"), parts);
    let mut changed = Vec::new();
    scene.write_json(&mut changed).unwrap();
    fs::write(&path, changed).unwrap();
    let (files, manifest) = project.build("With Game UI");
    assert_eq!(files.len(), 2);
    assert!(manifest.textures.keys().eq(["cellar-key"]));
    assert!(manifest.atlas_pages.values().next() == Some(page));
    fs::write(&path, original).unwrap();

    // So is every one a script could put on a component of its own.
    let script = project.directory.path().join("Assets/keeper.lua");
    let lua = fs::read_to_string(&script).unwrap();
    fs::write(&script, format!("{lua}-- host.self:add_component\n")).unwrap();
    let (files, manifest) = project.build("Scripted");
    assert_eq!(files.len(), 8);
    assert!(manifest.textures.keys().eq(PICTURES.iter()));
    fs::write(&script, lua).unwrap();

    // Without the atlas a build has the pictures and no page.
    fs::remove_file(&atlas).unwrap();
    fs::remove_file(atlas.with_extension("atlas.rotmeta")).unwrap();
    let (files, manifest) = project.build("Apart");
    assert!(manifest.atlas_pages.is_empty());
    assert_eq!(files.len(), 7);
    let descriptor = fs::read_to_string(
        project
            .directory
            .path()
            .join("Apart")
            .join(rot_app::creation::DESCRIPTOR_NAME),
    )
    .unwrap();
    assert!(!descriptor.contains("atlas_pages"));
}

/// A 2D rig and the clips that move its bones are named by a sprite and an
/// Animator alone; a build holds both.
#[test]
fn a_build_holds_a_sprites_rig_and_the_clips_of_its_bones() {
    let project = Project::of("paper-scout", "scout.scene.json");
    let (files, manifest) = project.build("Scout");
    let root = project.directory.path();
    let (rig, _) = rot_assets::read_project_rig2d(root, "Assets/scout.rig2d").unwrap();
    let resources = rot_app::ResourceRoot::new(root.join("Scout")).unwrap();
    let meshes = manifest.load_meshes(&resources).unwrap();
    assert_eq!(meshes["scout-rig"].vertices.len(), rig.points.len());
    assert_eq!(meshes.len(), 1);
    assert_eq!(manifest.animations.as_ref().unwrap().len(), 2);
    assert_eq!(manifest.textures.len(), 3, "{files:?}");
}
