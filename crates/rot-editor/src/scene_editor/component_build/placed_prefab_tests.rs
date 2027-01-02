use super::*;
use crate::scene_editor::project_startup::ProjectDirectory;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, PrefabSource, ScriptMovement, ScriptSourceKind,
};
use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session, Transform};

#[test]
fn changed_prefab_invalidates_each_scene_cook_and_preserves_saved_scene_files() {
    const PREFAB: &str = "riverside";
    const SOURCE: &str = "Assets/Riverside.prefab";
    let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary_root).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("prefab-build-")
        .tempdir_in(temporary_root.canonicalize().unwrap())
        .unwrap();
    let origin = folder.path().join("Original Project");
    fs::create_dir(&origin).unwrap();
    super::tests::keep_previous_saves(&origin, "Project");
    let runtime = Session::new(Scene::demo()).unwrap();
    let mut scene = ComponentScene::from_legacy(&runtime).unwrap();
    scene.objects[0].transform.scale = [2.0, 0.5, 3.0];
    let source_root = &scene.objects[0].id;
    let prefab = PrefabSource::from_selection(&scene, source_root).unwrap();
    let initial = prefab.bytes().unwrap();
    rot_assets::publish_project_prefab(&origin, SOURCE, PREFAB, None, Some(&initial)).unwrap();
    for id in ["first", "second"] {
        let mut session = ComponentSession::new(
            ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap()).unwrap(),
        )
        .unwrap();
        session
            .place_prefab(
                0,
                PREFAB.into(),
                prefab.content_hash().unwrap(),
                &prefab,
                "cottage",
                prefab.default_placement(),
                None,
            )
            .unwrap();
        // The first copy keeps the prefab's own size.
        if id == "second" {
            let mut placed = session.scene().objects[0].clone();
            placed.transform.scale[0] = 1.5;
            session.put_object(1, placed).unwrap();
        }
        session
            .save(origin.join(format!("{id}.scene.json")))
            .unwrap();
    }
    fs::write(origin.join("Assets/Marker.lua"), "return {}").unwrap();
    let mut assets = AssetStore::open(&origin).unwrap();
    assets.import("marker-script", "Assets/Marker.lua").unwrap();
    drop(assets);
    let project = ProjectDirectory::capture(&origin).unwrap();
    project
        .edit_build_scenes(vec![
            ("first.scene.json".into(), "first".into()),
            ("second.scene.json".into(), "second".into()),
        ])
        .unwrap();
    let root = folder.path().join("Relocated Project");
    fs::rename(origin, &root).unwrap();
    let assets = AssetStore::open(&root).unwrap();
    let active = ComponentSession::open(root.join("first.scene.json")).unwrap();
    let project = ProjectDirectory::capture(&root).unwrap();
    let capture = || {
        let observed = project.observe().unwrap();
        let scenes = observed.explicit_build_scenes().unwrap();
        let saved = observed.load_startup().unwrap();
        BuildUi {
            startup: Some(StartupSelection::Ready(Ok(Box::new(BuildStartup {
                observed,
                saved: Some(Box::new(saved)),
                transition: None,
                scenes,
            })))),
            ..Default::default()
        }
        .capture_project_request(&active, Some(&assets))
        .unwrap()
    };
    let player = folder.path().join(PLAYER);
    fs::write(&player, b"test player").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&player, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let cancel = AtomicBool::new(false);
    let build = |name| {
        let output = folder.path().join(name);
        capture().publish(&output, &player, &cancel).unwrap();
        output
    };
    let first_file = fs::read(root.join("first.scene.json")).unwrap();
    let second_file = fs::read(root.join("second.scene.json")).unwrap();
    let before = build("Initial Cook");
    let mut child = prefab.scene().objects[0].clone();
    child.id = "marker".into();
    child.name = "Prefab Marker".into();
    child.parent = Some(source_root.clone());
    child.transform.translation[1] = 3.0;
    for component in &mut child.components {
        component.id = format!("marker-{}", component.id);
    }
    child.components.push(ComponentInstance {
        id: "marker-lua".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(child.id.clone()),
                source_id: "marker-script".into(),
                enabled: true,
                properties: Default::default(),
                commands: Default::default(),
                state_defaults: Default::default(),
            },
            source_kind: Some(ScriptSourceKind::Asset),
            movement: ScriptMovement::Ordinary,
        },
    });
    let mut host = active.clone();
    let mut draft = ComponentSession::prefab_draft(prefab);
    draft.put_object(0, child).unwrap();
    host.publish_prefab_draft(
        &mut draft,
        PREFAB.into(),
        SOURCE.into(),
        initial.into(),
        |edit| {
            rot_assets::publish_project_prefab(
                &root,
                &edit.path_hint,
                &edit.asset,
                edit.before.as_deref(),
                edit.after.as_deref(),
            )
            .map_err(|error| rot_scene::SceneError::Invalid(error.to_string()))
        },
    )
    .unwrap();
    let updated = build("Warm Cook");
    let repeated = build("Cached Cook");
    for (relative, scale) in [("", [2.0, 0.5, 3.0]), ("scenes/1", [1.5, 0.5, 3.0])] {
        let previous = fs::read(before.join(relative).join(COOKED_SCENE_NAME)).unwrap();
        let cooked = fs::read(updated.join(relative).join(COOKED_SCENE_NAME)).unwrap();
        assert_ne!(previous, cooked);
        assert_eq!(
            fs::read(repeated.join(relative).join(COOKED_SCENE_NAME)).unwrap(),
            cooked
        );
        let resources = rot_app::ResourceRoot::new(updated.join(relative)).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        let built = manifest.load_runtime_scene(&resources).unwrap();
        assert!(built.scene().prefabs.is_empty());
        assert_eq!(built.scene().objects.len(), 2);
        assert_eq!(built.scene().objects[0].transform.scale, scale);
        assert_eq!(built.scene().objects[1].name, "Prefab Marker");
        assert_eq!(built.scene().objects[1].parent.as_deref(), Some("cottage"));
        let Component::Script {
            binding,
            source_kind,
            ..
        } = &built.scene().objects[1].components.last().unwrap().kind
        else {
            panic!("The added child's Script component was not cooked");
        };
        assert!(source_kind.is_none());
        assert_eq!(
            built.scene().script_files[&binding.source_id].asset_id,
            "marker-script"
        );
    }
    assert_eq!(fs::read(root.join("first.scene.json")).unwrap(), first_file);
    assert_eq!(
        fs::read(root.join("second.scene.json")).unwrap(),
        second_file
    );

    let refusing = folder.path().join("Stale Build");
    let result =
        capture().publish_output(&refusing, &player, &cancel, OutputFormat::Folder, |stage| {
            if matches!(stage, BuildStage::Finishing) {
                let mut bytes = fs::read(root.join(SOURCE)).unwrap();
                bytes.push(b'\n');
                fs::write(root.join(SOURCE), bytes).unwrap();
            }
        });
    assert!(
        matches!(result, Err(PublishError::Failed(error)) if error.diagnostic.contains(SOURCE))
    );
    assert!(!refusing.exists());
}

/// A house prefab holds a door prefab. The door changes on disk after the
/// scene was saved; the built scene has the current door inside the house.
#[test]
fn a_built_scene_contains_the_current_inner_prefab() {
    use crate::scene_editor::script_prefab_assets::tests::{grown_panels, nested_prefabs};
    let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary_root).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("nested-prefab-build-")
        .tempdir_in(temporary_root.canonicalize().unwrap())
        .unwrap();
    let root = folder.path().join("Project");
    fs::create_dir(&root).unwrap();
    super::tests::keep_previous_saves(&root, "Project");
    // The scene is saved with the house as it was; then the door grows.
    let (hash, house) = nested_prefabs(&root);
    let mut session = ComponentSession::new(
        ComponentScene::from_legacy(&Session::new(Scene::empty("street")).unwrap()).unwrap(),
    )
    .unwrap();
    session
        .place_prefab(
            0,
            "house".into(),
            hash,
            &house,
            "home",
            Transform::default(),
            None,
        )
        .unwrap();
    assert_eq!(grown_panels(session.scene()), 0);
    session.save(root.join("street.scene.json")).unwrap();
    ProjectDirectory::capture(&root)
        .unwrap()
        .edit_build_scenes(vec![("street.scene.json".into(), "street".into())])
        .unwrap();

    let assets = AssetStore::open(&root).unwrap();
    let active = ComponentSession::open(root.join("street.scene.json")).unwrap();
    let project = ProjectDirectory::capture(&root).unwrap();
    let observed = project.observe().unwrap();
    let scenes = observed.explicit_build_scenes().unwrap();
    let saved = observed.load_startup().unwrap();
    let request = BuildUi {
        startup: Some(StartupSelection::Ready(Ok(Box::new(BuildStartup {
            observed,
            saved: Some(Box::new(saved)),
            transition: None,
            scenes,
        })))),
        ..Default::default()
    }
    .capture_project_request(&active, Some(&assets))
    .unwrap();
    let player = folder.path().join(PLAYER);
    fs::write(&player, b"test player").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&player, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let output = folder.path().join("Build");
    request
        .publish(&output, &player, &AtomicBool::new(false))
        .unwrap();
    let resources = rot_app::ResourceRoot::new(&output).unwrap();
    let built = CreationManifest::load(&resources)
        .unwrap()
        .load_runtime_scene(&resources)
        .unwrap();
    let scene = built.scene();
    assert!(scene.prefabs.is_empty());
    assert_eq!(scene.objects.len(), 3, "house, door and panel");
    assert_eq!(
        grown_panels(scene),
        1,
        "the built house holds the current door"
    );
}

/// A Prefab Variant placed in a saved scene; its base changes on disk
/// afterwards. The built scene holds the current base and the variant's red.
#[test]
fn a_built_scene_contains_a_prefab_variant_with_the_current_base() {
    use crate::scene_editor::script_prefab_assets::tests::{
        grown_panels, red_objects, variant_prefabs,
    };
    let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary_root).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("variant-build-")
        .tempdir_in(temporary_root.canonicalize().unwrap())
        .unwrap();
    let root = folder.path().join("Project");
    fs::create_dir(&root).unwrap();
    super::tests::keep_previous_saves(&root, "Project");
    let (hash, red_door) = variant_prefabs(&root);
    let mut session = ComponentSession::new(
        ComponentScene::from_legacy(&Session::new(Scene::empty("street")).unwrap()).unwrap(),
    )
    .unwrap();
    session
        .place_prefab(
            0,
            "red-door".into(),
            hash,
            &red_door,
            "front",
            Transform::default(),
            None,
        )
        .unwrap();
    assert_eq!(grown_panels(session.scene()), 0);
    session.save(root.join("scene.json")).unwrap();
    let player = folder.path().join(PLAYER);
    fs::write(&player, b"test player").unwrap();
    super::tests::executable_fixture(&player, 0o755);
    let output = folder.path().join("Build");
    let built = build_project(
        &root,
        &output,
        false,
        &player,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert!(built.warnings().is_empty(), "{:?}", built.warnings());
    let scene = super::tests::built_scene(&output);
    assert!(scene.prefabs.is_empty());
    assert_eq!(scene.objects.len(), 2, "red door and panel");
    assert_eq!(grown_panels(&scene), 1, "the base as it is now");
    assert_eq!(red_objects(&scene), 1, "the variant's own red");
}

/// A Prefab Variant whose base lost an object the variant overrides, outside
/// the editor: the build keeps the saved objects and names both files.
#[test]
fn a_build_names_a_variant_that_no_longer_follows_its_base() {
    use crate::scene_editor::script_prefab_assets::tests::variant_prefabs;
    let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary_root).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("variant-broken-build-")
        .tempdir_in(temporary_root.canonicalize().unwrap())
        .unwrap();
    let root = folder.path().join("Project");
    fs::create_dir(&root).unwrap();
    super::tests::keep_previous_saves(&root, "Project");
    let (hash, red_door) = variant_prefabs(&root);
    let mut session = ComponentSession::new(
        ComponentScene::from_legacy(&Session::new(Scene::empty("street")).unwrap()).unwrap(),
    )
    .unwrap();
    session
        .place_prefab(
            0,
            "red-door".into(),
            hash,
            &red_door,
            "front",
            Transform::default(),
            None,
        )
        .unwrap();
    session.save(root.join("scene.json")).unwrap();
    // The door loses its root renderer, which the variant tints red.
    let door = root.join("Assets/Door.prefab");
    let before = fs::read(&door).unwrap();
    let mut scene = rot_scene::component_scene::PrefabSource::read_json(&before)
        .unwrap()
        .scene()
        .clone();
    scene.objects[0].components.clear();
    let mut after = Vec::new();
    scene.write_json(&mut after).unwrap();
    rot_assets::publish_project_prefab(
        &root,
        "Assets/Door.prefab",
        "door",
        Some(&before),
        Some(&after),
    )
    .unwrap();
    let player = folder.path().join(PLAYER);
    fs::write(&player, b"test player").unwrap();
    super::tests::executable_fixture(&player, 0o755);
    let output = folder.path().join("Build");
    let built = build_project(
        &root,
        &output,
        false,
        &player,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let warnings = built.warnings();
    let warning = warnings
        .iter()
        .find(|warning| warning.contains("no longer follows"))
        .unwrap_or_else(|| panic!("no variant warning in {warnings:?}"));
    assert!(warning.contains("Red Door.prefab"), "{warning}");
    assert!(warning.contains("Door.prefab"), "{warning}");
    let scene = super::tests::built_scene(&output);
    assert_eq!(scene.objects.len(), 2, "the variant's saved objects");
}

/// The house's door prefab is deleted after the scene was saved. The build
/// goes ahead with the saved objects and warns, naming the prefab and the
/// scene (P5B-125).
#[test]
fn a_build_warns_about_a_missing_inner_prefab_and_keeps_the_saved_objects() {
    use crate::scene_editor::script_prefab_assets::tests::nested_prefabs;
    let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary_root).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("missing-inner-prefab-build-")
        .tempdir_in(temporary_root.canonicalize().unwrap())
        .unwrap();
    let root = folder.path().join("Project");
    fs::create_dir(&root).unwrap();
    super::tests::keep_previous_saves(&root, "Project");
    let (hash, house) = nested_prefabs(&root);
    let mut session = ComponentSession::new(
        ComponentScene::from_legacy(&Session::new(Scene::empty("street")).unwrap()).unwrap(),
    )
    .unwrap();
    session
        .place_prefab(
            0,
            "house".into(),
            hash,
            &house,
            "home",
            Transform::default(),
            None,
        )
        .unwrap();
    session.save(root.join("scene.json")).unwrap();
    for entry in fs::read_dir(root.join("Assets")).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("Door.prefab"))
        {
            fs::remove_file(path).unwrap();
        }
    }
    let player = folder.path().join(PLAYER);
    fs::write(&player, b"test player").unwrap();
    super::tests::executable_fixture(&player, 0o755);
    let output = folder.path().join("Build");
    let built = build_project(
        &root,
        &output,
        false,
        &player,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let warnings = built.warnings();
    let warning = warnings
        .iter()
        .find(|warning| warning.contains("missing prefab"))
        .unwrap_or_else(|| panic!("no missing-prefab warning in {warnings:?}"));
    assert!(warning.contains("door"), "{warning}");
    assert!(warning.contains("House.prefab"), "{warning}");
    assert!(warning.contains("scene.json"), "{warning}");
    let scene = super::tests::built_scene(&output);
    assert_eq!(scene.objects.len(), 3, "house, door and panel as saved");
}

/// The nested-prefabs sample built as a game: the Fire Brazier variant
/// arrives with its changed Light range, its added Particle System and
/// without the base's flame Mesh Renderer; the plain Brazier keeps them.
#[test]
fn the_built_sample_contains_the_fire_brazier_variant_changes() {
    let sample =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/nested-prefabs");
    let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary_root).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("fire-brazier-build-")
        .tempdir_in(temporary_root.canonicalize().unwrap())
        .unwrap();
    let root = folder.path().join("Project");
    fs::create_dir_all(root.join("Assets")).unwrap();
    super::tests::keep_previous_saves(&root, "Project");
    for entry in fs::read_dir(sample.join("Assets")).unwrap() {
        let path = entry.unwrap().path();
        fs::copy(&path, root.join("Assets").join(path.file_name().unwrap())).unwrap();
    }
    fs::copy(
        sample.join("market.scene.json"),
        root.join("scene.json"), // the scene a project without build settings builds
    )
    .unwrap();
    let player = folder.path().join(PLAYER);
    fs::write(&player, b"test player").unwrap();
    super::tests::executable_fixture(&player, 0o755);
    let output = folder.path().join("Build");
    let built = build_project(
        &root,
        &output,
        false,
        &player,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert!(built.warnings().is_empty(), "{:?}", built.warnings());
    let scene = super::tests::built_scene(&output);
    assert!(scene.prefabs.is_empty());
    let fire_of = |root: &str| {
        let fire = scene
            .objects
            .iter()
            .find(|object| object.parent.as_deref() == Some(root) && object.name == "Fire")
            .unwrap_or_else(|| panic!("{root} has a Fire"));
        let range = fire.components.iter().find_map(|c| match &c.kind {
            Component::Light {
                kind: rot_scene::LightKind::Point { range, .. },
                ..
            } => Some(*range),
            _ => None,
        });
        let kinds = |matches: fn(&Component) -> bool| {
            fire.components.iter().filter(|c| matches(&c.kind)).count()
        };
        (
            range,
            kinds(|c| matches!(c, Component::MeshRenderer { .. })),
            kinds(|c| matches!(c, Component::ParticleSystem(_))),
        )
    };
    assert_eq!(fire_of("square-brazier"), (Some(3.0), 1, 0), "the base");
    assert_eq!(fire_of("fire-brazier"), (Some(8.0), 0, 1), "the variant");
}

/// The same sample with a Lantern part removed from one stall and an object
/// hung on a Brazier, saved, and then built after the Brazier prefab changed.
#[test]
fn the_built_sample_has_added_children_and_not_removed_parts() {
    let sample =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/nested-prefabs");
    let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary_root).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("prefab-children-build-")
        .tempdir_in(temporary_root.canonicalize().unwrap())
        .unwrap();
    let root = folder.path().join("Project");
    fs::create_dir_all(root.join("Assets")).unwrap();
    super::tests::keep_previous_saves(&root, "Project");
    for entry in fs::read_dir(sample.join("Assets")).unwrap() {
        let path = entry.unwrap().path();
        fs::copy(&path, root.join("Assets").join(path.file_name().unwrap())).unwrap();
    }
    let mut session = ComponentSession::open(sample.join("market.scene.json")).unwrap();
    let child = |scene: &ComponentScene, parent: &str, name: &str| {
        scene
            .objects
            .iter()
            .find(|object| object.parent.as_deref() == Some(parent) && object.name == name)
            .map(|object| object.id.clone())
    };
    let bowl = child(session.scene(), "square-brazier", "Bowl").unwrap();
    let fire = child(session.scene(), "square-brazier", "Fire").unwrap();
    let mut sign = session.scene().objects[0].clone();
    sign.id = "sign".into();
    sign.name = "Sign".into();
    sign.parent = Some(bowl);
    sign.components.clear();
    session.put_object(session.revision(), sign).unwrap();
    session.remove_subtree(session.revision(), &fire).unwrap();
    session.save(root.join("scene.json")).unwrap();
    let brazier = root.join("Assets/Brazier.prefab");
    let mut file: serde_json::Value = serde_json::from_slice(&fs::read(&brazier).unwrap()).unwrap();
    let objects = file["scene"]["objects"].as_array_mut().unwrap();
    let object = objects.iter_mut().find(|o| o["name"] == "Bowl").unwrap();
    object["transform"]["scale"][1] = 2.0.into();
    let changed = PrefabSource::read_json(&serde_json::to_vec(&file).unwrap()).unwrap();
    fs::write(&brazier, changed.bytes().unwrap()).unwrap();

    let player = folder.path().join(PLAYER);
    fs::write(&player, b"test player").unwrap();
    super::tests::executable_fixture(&player, 0o755);
    let output = folder.path().join("Build");
    let built = build_project(
        &root,
        &output,
        false,
        &player,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert!(built.warnings().is_empty(), "{:?}", built.warnings());
    let scene = super::tests::built_scene(&output);
    assert!(scene.prefabs.is_empty());
    let bowl = child(&scene, "square-brazier", "Bowl").unwrap();
    assert_eq!(child(&scene, &bowl, "Sign").as_deref(), Some("sign"));
    assert_eq!(child(&scene, "square-brazier", "Fire"), None);
    assert!(
        child(&scene, "fire-brazier", "Fire").is_some(),
        "the other keeps its own"
    );
    let bowl = scene
        .objects
        .iter()
        .find(|object| object.id == bowl)
        .unwrap();
    assert_eq!(
        bowl.transform.scale[1], 2.0,
        "the prefab's later change arrived"
    );
}
