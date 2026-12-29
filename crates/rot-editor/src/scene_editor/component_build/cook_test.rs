use super::tests::{built_scene, executable_fixture};
use super::*;
use rot_scene::{component_scene::ComponentScene, Scene, Session, Transform};

#[test]
fn prefab_only_script_and_mesh_survive_asset_move_build_and_play_check() {
    use super::super::project_startup::ProjectDirectory;
    use rot_scene::component_scene::{
        Component, ComponentInstance, Geometry, ObjectNode, PrefabSource, ScriptMovement,
        ScriptSourceKind,
    };
    use rot_scene::{BehaviorBinding, BindingTarget, ColliderRole, ColliderShape, PropertyValue};

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let assets_dir = root.join("Assets");
    fs::create_dir_all(assets_dir.join("Moved")).unwrap();
    for (file, id, body) in [
        (
            "Spawner.lua",
            "a-spawner",
            r#"return {
                properties = { prefab = "prefab", target = "object" },
                on_start = function(pose, props, host)
                    assert(props.target.name == "Renamed")
                    host.spawn(props.prefab, pose, props.target)
                end,
            }"#,
        ),
        (
            "Prefab Child.lua",
            "z-prefab-child",
            r#"return {
                properties = { root = "object" },
                on_start = function(_, props, host)
                    assert(props.root.id == host.self.parent.id)
                    assert(props.root.parent.name == "Renamed")
                    host.log("prefab only script ran")
                end,
            }"#,
        ),
        (
            "Shape.obj",
            "prefab-mesh",
            "v 0 0 0
v 1 0 0
v 0 1 0
vt 0 0
vt 1 0
vt 0 1
f 1/1 2/2 3/3
",
        ),
    ] {
        fs::write(assets_dir.join(file), body).unwrap();
        fs::write(
            assets_dir.join(format!("{file}.rotmeta")),
            format!(r#"{{"id":"{id}"}}"#),
        )
        .unwrap();
    }
    let empty = || {
        ComponentScene::from_legacy(&Session::new(Scene::empty("prefab-build")).unwrap()).unwrap()
    };
    let object = |id: &str, parent: Option<&str>, components| ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.to_owned(),
        name: id.to_owned(),
        parent: parent.map(str::to_owned),
        transform: Transform::default(),
        enabled: true,
        components,
    };
    let script = |owner: &str, id: &str, source: &str, properties| ComponentInstance {
        id: id.to_owned(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(owner.into()),
                source_id: source.to_owned(),
                enabled: true,
                properties,
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: Some(ScriptSourceKind::Asset),
            movement: ScriptMovement::Ordinary,
        },
    };
    let mut source_scene = empty();
    source_scene.objects.push(object("root", None, Vec::new()));
    source_scene.objects.push(object(
        "child",
        Some("root"),
        vec![
            script(
                "child",
                "child-script",
                "z-prefab-child",
                BTreeMap::from([("root".into(), PropertyValue::ObjectRef(Some("root".into())))]),
            ),
            ComponentInstance {
                id: "mesh".into(),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry: Geometry::Imported {
                        asset: "prefab-mesh".into(),
                    },
                    tint: [1.0; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            },
            ComponentInstance {
                id: "mesh-collider".into(),
                enabled: true,
                kind: Component::Collider {
                    shape: ColliderShape::Mesh { convex: false },
                    role: ColliderRole::Blocker,
                    offset: [0.0; 3],
                    friction: 0.5,
                    bounciness: 0.0,
                    one_way: None,
                    material: None,
                },
            },
        ],
    ));
    let source = PrefabSource::from_selection(&source_scene, "root").unwrap();
    rot_assets::publish_project_prefab(
        root,
        "Assets/Pair.prefab",
        "pair",
        None,
        Some(&source.bytes().unwrap()),
    )
    .unwrap();

    let mut scene = empty();
    scene.objects.push(object("target", None, Vec::new()));
    scene.objects.push(object(
        "spawner",
        None,
        vec![script(
            "spawner",
            "spawner-script",
            "a-spawner",
            BTreeMap::from([
                (
                    "prefab".into(),
                    PropertyValue::PrefabRef(Some("pair".into())),
                ),
                (
                    "target".into(),
                    PropertyValue::ObjectRef(Some("target".into())),
                ),
                (
                    "retired".into(),
                    PropertyValue::PrefabRef(Some("removed-prefab".into())),
                ),
            ]),
        )],
    ));
    let path = root.join("level.scene.json");
    scene.save_new(&path).unwrap();
    let mut session = ComponentSession::open(&path).unwrap();
    let mut target = session.scene().objects[0].clone();
    target.name = "Renamed".into();
    session.put_object(0, target).unwrap();
    session.save(&path).unwrap();
    drop(session);
    fs::rename(
        assets_dir.join("Pair.prefab"),
        assets_dir.join("Moved/Pair.prefab"),
    )
    .unwrap();
    fs::rename(
        assets_dir.join("Pair.prefab.rotmeta"),
        assets_dir.join("Moved/Pair.prefab.rotmeta"),
    )
    .unwrap();
    let session = ComponentSession::open(&path).unwrap();
    let (mut store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");

    let execute = |scene: &ComponentScene, meshes: rot_app::MeshMap| {
        assert_eq!(scene.runtime_prefabs.keys().collect::<Vec<_>>(), ["pair"]);
        let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
        engine.set_collision_meshes(Arc::new(meshes));
        let mut runtime = engine.reset_component(scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        assert!(runtime
            .script_logs()
            .iter()
            .any(|log| log.message == "prefab only script ran"));
        (
            runtime.tick(),
            runtime.component_transforms().unwrap().to_vec(),
        )
    };
    let preview_meshes = store.mesh_snapshots();
    let (preview, _) =
        super::super::script_assets::resolved_for_play(session.scene(), Some(&store)).unwrap();
    let expected_replay = execute(&preview.unwrap(), preview_meshes.clone());
    let super::super::play_checks::CheckResources {
        assets: check_assets,
        prefabs: check_prefabs,
        ..
    } = super::super::play_checks::component_check_assets(session.scene(), Some(&store)).unwrap();
    check_prefabs.verify().unwrap();
    let check_assets = check_assets.unwrap();
    let mut files = BTreeMap::new();
    check_assets
        .resource_identity_with_scripts(|id, text| {
            let path = check_assets.script_path(id).unwrap();
            files.insert(
                id.to_owned(),
                super::super::script_assets::source(id, path, text),
            );
        })
        .unwrap();
    let checked = super::super::play_checks::component_check_runtime(
        &session.saved_pin().unwrap(),
        files,
        &check_prefabs,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        execute(checked.scene(), preview_meshes.clone()),
        expected_replay
    );

    let executable = root.join("player");
    fs::write(&executable, b"test player").unwrap();
    executable_fixture(&executable, 0o755);
    let mut direct = source_scene;
    direct.id = "direct".into();
    direct.objects[1].components.remove(0);
    direct.save_new(root.join("direct.scene.json")).unwrap();

    let other_asset = "Assets/Independent.obj";
    fs::write(
        root.join(other_asset),
        b"v 0 0 0\nv 2 0 0\nv 0 2 0\nvn 0 0 1\nf 1//1 2//1 3//1\n",
    )
    .unwrap();
    store
        .import_mesh(
            "independent-mesh",
            other_asset,
            rot_assets::MeshNormalPolicy::AuthoredWhenComplete,
        )
        .unwrap();
    let mut independent = direct;
    independent.id = "independent".into();
    let Component::MeshRenderer { geometry, .. } = &mut independent.objects[1].components[0].kind
    else {
        panic!("expected mesh renderer");
    };
    *geometry = Geometry::Imported {
        asset: "independent-mesh".into(),
    };
    independent
        .save_new(root.join("independent.scene.json"))
        .unwrap();

    super::tests::keep_previous_saves(root, "Project");
    let project = ProjectDirectory::capture(root).unwrap();
    project
        .edit_build_scenes(vec![
            ("level.scene.json".into(), "prefab-build".into()),
            ("direct.scene.json".into(), "direct".into()),
            ("independent.scene.json".into(), "independent".into()),
        ])
        .unwrap();
    let observed = project.observe().unwrap();
    let scenes = observed.explicit_build_scenes().unwrap();
    let saved = observed.load_startup().unwrap();
    let ui = BuildUi {
        startup: Some(StartupSelection::Ready(Ok(Box::new(BuildStartup {
            observed,
            saved: Some(Box::new(saved)),
            transition: None,
            scenes,
        })))),
        ..Default::default()
    };
    let publish = |name, store: &AssetStore| {
        let destination = root.join(name);
        ui.capture_project_request(&session, Some(store))
            .unwrap()
            .publish(&destination, &executable, &AtomicBool::new(false))
            .map(|_| destination)
    };
    let check = |path: &Path, store: &AssetStore, id: &str| {
        let resources = rot_app::ResourceRoot::new(path).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        let mesh_path = &manifest.meshes[id];
        assert!(mesh_path.ends_with(".rotmesh"));
        let meshes = manifest.load_meshes(&resources).unwrap();
        assert_eq!(meshes[id].as_ref(), store.mesh(id).unwrap());
        let exported = store.export_snapshot(&[id.to_owned()].into()).unwrap();
        let pin = resources
            .mesh_pin(mesh_path, manifest.mesh_normal_policies[id])
            .unwrap();
        assert_eq!(
            rot_assets::resource_identity(&[(id.to_owned(), pin)].into()),
            exported.resource_identity().unwrap(),
        );
        (built_scene(path), meshes)
    };
    let outputs = |path: &Path| {
        ["", "scenes/1", "scenes/2"]
            .map(|relative| fs::read(path.join(relative).join(COOKED_SCENE_NAME)).unwrap())
    };
    let cache = root.join(".rot-cache/cook");
    let entries = || {
        fs::read_dir(&cache)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.path(), entry.metadata().unwrap().modified().unwrap())
            })
            .collect::<BTreeMap<_, _>>()
    };
    let cold = publish("cold", &store).unwrap();
    let cold_bytes = outputs(&cold);
    let (baked, meshes) = check(&cold, &store, "prefab-mesh");
    assert_eq!(execute(&baked, meshes), expected_replay);
    check(&cold.join("scenes/2"), &store, "independent-mesh");
    assert_eq!(entries().len(), 5);
    for path in entries().keys() {
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000))
            .unwrap();
    }
    let initial_entries = entries();
    let warm = publish("warm", &store).unwrap();
    assert_eq!(outputs(&warm), cold_bytes);
    assert_eq!(entries(), initial_entries);

    let original_mesh = fs::read_to_string(assets_dir.join("Shape.obj")).unwrap();
    fs::write(
        assets_dir.join("Shape.obj"),
        original_mesh.replace("v 1 0 0", "v 4 0 0"),
    )
    .unwrap();
    assert!(matches!(
        publish("stale", &store),
        Err(PublishError::Failed(_))
    ));
    assert!(!root.join("stale").exists());
    store.refresh("prefab-mesh").unwrap();
    let changed = publish("changed", &store).unwrap();
    let changed_bytes = outputs(&changed);
    assert_ne!(changed_bytes[0], cold_bytes[0]);
    assert_ne!(changed_bytes[1], cold_bytes[1]);
    assert_eq!(changed_bytes[2], cold_bytes[2]);
    assert_eq!(entries().len(), 8);
    for (path, modified) in &initial_entries {
        assert_eq!(entries()[path], *modified);
    }
    check(&changed, &store, "prefab-mesh");
    check(&changed.join("scenes/1"), &store, "prefab-mesh");

    let fresh_entries = entries();
    let mut new_scenes = fresh_entries.keys().filter(|path| {
        !initial_entries.contains_key(*path)
            && path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("v1-scene-")
    });
    let first = new_scenes.next().unwrap();
    let second = new_scenes.next().unwrap();
    fs::copy(first, second).unwrap();
    let mesh_entry = fresh_entries
        .keys()
        .find(|path| {
            !initial_entries.contains_key(*path)
                && path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("v1-mesh-")
        })
        .unwrap();
    fs::write(mesh_entry, b"truncated cache entry").unwrap();
    let recovered = publish("recovered", &store).unwrap();
    assert_eq!(outputs(&recovered), changed_bytes);
    check(&recovered, &store, "prefab-mesh");
    fs::remove_dir_all(&cache).unwrap();
    let rebuilt = publish("rebuilt", &store).unwrap();
    assert_eq!(outputs(&rebuilt), changed_bytes);

    let moved = root.join("relocated-game");
    fs::rename(rebuilt, &moved).unwrap();
    fs::remove_dir_all(&cache).unwrap();
    let (baked, meshes) = check(&moved, &store, "prefab-mesh");
    assert_eq!(execute(&baked, meshes), expected_replay);
    fs::write(moved.join(COOKED_SCENE_NAME), b"truncated package").unwrap();
    let resources = rot_app::ResourceRoot::new(&moved).unwrap();
    let manifest = CreationManifest::load(&resources).unwrap();
    assert!(
        matches!(manifest.load_runtime_scene(&resources), Err(error) if error.contains("cooked scene size"))
    );
}
