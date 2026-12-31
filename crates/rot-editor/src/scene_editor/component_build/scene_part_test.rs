//! Scene parts: a scene a Script names with a `SceneRef` is baked into the
//! referring scene for Play, Play Checks and builds, with its own assets.
use super::tests::executable_fixture;
use super::*;
use rot_scene::component_scene::{
    scene_part_key, Component, ComponentInstance, ComponentScene, ComponentSession, Geometry,
    ObjectNode, PrefabSource, ScriptMovement, ScriptSourceKind,
};
use rot_scene::{BehaviorBinding, BindingTarget, PropertyValue, Scene, Session, Transform};
use std::sync::atomic::AtomicBool;

pub(super) fn object(id: &str, name: &str, components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.to_owned(),
        name: name.to_owned(),
        parent: None,
        transform: Transform::default(),
        enabled: true,
        components,
    }
}

pub(super) fn script(
    owner: &str,
    source: &str,
    properties: BTreeMap<String, PropertyValue>,
) -> ComponentInstance {
    ComponentInstance {
        id: format!("{owner}-script"),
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
    }
}

pub(super) fn empty(id: &str) -> ComponentScene {
    ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap()).unwrap()
}

const HUB: &str = r#"return {
    properties = { room = "scene" },
    on_update = function(_, props, _, host)
        if host.frame() == 1 then
            host.load_additive(props.room, {
                translation = {0, 0, -6}, rotation = {0, 0, 0}, scale = {1, 1, 1},
            })
        elseif host.frame() == 3 then
            local room = host.find("room")
            host.log("loaded " .. room.name .. " with " .. #room:children() .. " objects")
            host.destroy(room)
        end
    end,
}"#;

const ROOM: &str = r#"return {
    properties = { coin = "prefab" },
    on_start = function(pose, props, host)
        host.spawn(props.coin, pose, host.self)
        host.log("room door opened")
    end,
    on_destroy = function(_, _, host) host.log("room door closed") end,
}"#;

/// A project with a hub scene whose Script loads `room.scene.json`; the
/// room's own Script spawns a coin prefab, and its floor uses a mesh and a
/// texture the hub does not use. Returns the open hub session and store.
pub(super) fn project(root: &Path) -> (ComponentSession, AssetStore) {
    let assets = root.join("Assets");
    fs::create_dir_all(&assets).unwrap();
    for (file, id, body) in [
        ("Hub.lua", "a-hub", HUB),
        ("Room.lua", "b-room", ROOM),
        (
            "Floor.obj",
            "room-mesh",
            "v 0 0 0\nv 1 0 0\nv 0 0 1\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        ),
    ] {
        fs::write(assets.join(file), body).unwrap();
        fs::write(
            assets.join(format!("{file}.rotmeta")),
            format!(r#"{{"id":"{id}"}}"#),
        )
        .unwrap();
    }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[200, 120, 40, 255])
        .unwrap();
    fs::write(assets.join("Floor.png"), png).unwrap();

    let (store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let texture = floor_texture(&store);
    assert_eq!(
        store.texture(&texture).unwrap().role,
        rot_assets::TextureRole::BaseColor
    );
    drop(store);

    let mut coin = empty("coin");
    coin.objects.push(object("coin", "Coin", Vec::new()));
    rot_assets::publish_project_prefab(
        root,
        "Assets/Coin.prefab",
        "coin",
        None,
        Some(
            &PrefabSource::from_selection(&coin, "coin")
                .unwrap()
                .bytes()
                .unwrap(),
        ),
    )
    .unwrap();

    let mut room = empty("room");
    room.materials.insert(
        "floor-material".into(),
        rot_scene::OpaqueMaterial {
            base_color_texture: Some(texture.clone()),
            ..Default::default()
        },
    );
    room.objects.push(object(
        "floor",
        "Room Floor",
        vec![ComponentInstance {
            id: "floor-mesh".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Imported {
                    asset: "room-mesh".into(),
                },
                tint: [1.0; 4],
                material: Some("floor-material".into()),
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        }],
    ));
    room.objects.push(object(
        "door",
        "Door",
        vec![script(
            "door",
            "b-room",
            BTreeMap::from([("coin".into(), PropertyValue::PrefabRef(Some("coin".into())))]),
        )],
    ));
    room.save_new(root.join("room.scene.json")).unwrap();

    let mut hub = empty("hub");
    hub.objects.push(object(
        "loader",
        "Loader",
        vec![script(
            "loader",
            "a-hub",
            BTreeMap::from([(
                "room".into(),
                PropertyValue::SceneRef(Some("room.scene.json".into())),
            )]),
        )],
    ));
    let path = root.join("hub.scene.json");
    hub.save_new(&path).unwrap();
    let (store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    (ComponentSession::open(&path).unwrap(), store)
}

pub(super) fn floor_texture(store: &AssetStore) -> String {
    store
        .infos()
        .find(|info| info.source == "Assets/Floor.png")
        .unwrap()
        .id
        .clone()
}

/// Load the room, see its door spawn the coin, unload it.
fn play(scene: &ComponentScene) -> Vec<String> {
    assert!(scene
        .runtime_prefabs
        .contains_key(&scene_part_key("room.scene.json")));
    assert!(
        scene.runtime_prefabs.contains_key("coin"),
        "a prefab the part's own Script names is baked beside it"
    );
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let mut run = engine.reset_component(scene, 0).unwrap();
    let authored = run.component_scene().unwrap().objects.len();
    let mut logs = Vec::new();
    for _ in 0..4 {
        engine.step(&mut run).unwrap();
        let step: Vec<_> = run
            .take_script_logs()
            .into_iter()
            .map(|log| log.message)
            .collect();
        if step.iter().any(|log| log == "room door opened") {
            let names: Vec<_> = run
                .component_scene()
                .unwrap()
                .objects
                .iter()
                .map(|object| object.name.as_str())
                .collect();
            assert!(
                names.contains(&"Coin") && names.contains(&"Room Floor"),
                "{names:?}"
            );
        }
        logs.extend(step);
    }
    assert_eq!(run.component_scene().unwrap().objects.len(), authored);
    logs
}

#[test]
fn a_scene_part_with_its_own_assets_plays_checks_and_builds() {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("scene-part-build-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let root = directory.path();
    let (session, store) = project(root);
    let expected = [
        "room door opened",
        "loaded room with 2 objects",
        "room door closed",
    ];

    // Play: the room is read from its saved file and baked with its Lua.
    let (played, _) =
        super::super::script_assets::resolved_for_play(session.scene(), Some(&store)).unwrap();
    assert_eq!(play(&played.unwrap()), expected);

    // Play Check: the part's Lua is pinned with the other resources.
    let resources =
        super::super::play_checks::component_check_assets(session.scene(), Some(&store)).unwrap();
    resources.prefabs.verify().unwrap();
    let check_assets = resources.assets.unwrap();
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
    assert!(files.contains_key("b-room"), "the room's Lua is pinned");
    let checked = super::super::play_checks::component_check_runtime(
        &session.saved_pin().unwrap(),
        files,
        &resources.prefabs,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(play(checked.scene()), expected);

    // Build, move the folder, and run what the player loads.
    let player = root.join("player");
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let built = root.join("Hub Build");
    BuildRequest::capture(&session, Some(&store))
        .unwrap()
        .publish_output(
            &built,
            &player,
            &AtomicBool::new(false),
            OutputFormat::Folder,
            |_| {},
        )
        .unwrap();
    let moved = root.join("Moved Hub");
    fs::rename(&built, &moved).unwrap();
    let resources = rot_app::ResourceRoot::new(&moved).unwrap();
    let manifest = CreationManifest::load(&resources).unwrap();
    assert!(
        manifest.meshes.contains_key("room-mesh"),
        "{:?}",
        manifest.meshes
    );
    let meshes = manifest.load_meshes(&resources).unwrap();
    assert_eq!(
        meshes["room-mesh"].as_ref(),
        store.mesh("room-mesh").unwrap()
    );
    let textures = manifest.load_textures(&resources).unwrap();
    assert!(
        textures.contains_key(&floor_texture(&store)),
        "the room's texture is packed"
    );
    let scene = manifest
        .load_runtime_scene(&resources)
        .unwrap()
        .into_scene();
    assert_eq!(play(&scene), expected);

    // A changed part changes what the build cooks.
    let first = fs::read(moved.join(COOKED_SCENE_NAME)).unwrap();
    let mut room = ComponentScene::open(root.join("room.scene.json")).unwrap();
    room.objects[0].name = "Wide Floor".into();
    fs::remove_file(root.join("room.scene.json")).unwrap();
    room.save_new(root.join("room.scene.json")).unwrap();
    let rebuilt = root.join("Hub Build 2");
    BuildRequest::capture(&session, Some(&store))
        .unwrap()
        .publish_output(
            &rebuilt,
            &player,
            &AtomicBool::new(false),
            OutputFormat::Folder,
            |_| {},
        )
        .unwrap();
    assert_ne!(fs::read(rebuilt.join(COOKED_SCENE_NAME)).unwrap(), first);
}

/// Give the saved room a canvas with a label and a Timeline that moves its
/// floor from x 1 to x 2 over one second (the floor is authored at x 0).
fn add_canvas_and_timeline(root: &Path) {
    use rot_scene::game_ui::{UiCanvas, UiRect, UiText};
    use rot_scene::timeline::{Timeline, TimelineKey, TimelineTrack};
    let part = |id: &str, kind| ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    };
    let mut room = ComponentScene::open(root.join("room.scene.json")).unwrap();
    room.objects.push(object(
        "prompt",
        "Prompt",
        vec![part(
            "prompt-canvas",
            Component::UiCanvas(UiCanvas::default()),
        )],
    ));
    let mut label = object(
        "prompt-label",
        "Prompt Label",
        vec![
            part("prompt-rect", Component::UiRect(UiRect::default())),
            part(
                "prompt-text",
                Component::UiText(UiText {
                    text: "Room".into(),
                    ..UiText::default()
                }),
            ),
        ],
    );
    label.parent = Some("prompt".into());
    room.objects.push(label);
    let moved = Transform {
        translation: [2.0, 0.0, 0.0],
        ..Transform::default()
    };
    room.objects.push(object(
        "director",
        "Director",
        vec![part(
            "director-timeline",
            Component::Timeline(Timeline {
                duration: 1.0,
                tracks: vec![TimelineTrack {
                    target: "floor".into(),
                    keys: vec![
                        TimelineKey::at(
                            0.0,
                            &Transform {
                                translation: [1.0, 0.0, 0.0],
                                ..Transform::default()
                            },
                        ),
                        TimelineKey::at(1.0, &moved),
                    ],
                }],
                ..Timeline::default()
            }),
        )],
    ));
    fs::remove_file(root.join("room.scene.json")).unwrap();
    room.save_new(root.join("room.scene.json")).unwrap();
}

/// Load the room: while it is in, its canvas is drawn and its Timeline
/// moves its floor; once it is unloaded, no UI is left.
fn play_canvas_and_timeline(scene: &ComponentScene) {
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let mut run = engine.reset_component(scene, 0).unwrap();
    assert!(run.draw_frame().ui().is_none());
    // The hub loads the room on frame 1 and unloads it on frame 3.
    while run.tick() < 2 {
        engine.step(&mut run).unwrap();
    }
    let ui = run.draw_frame().ui().expect("the room's canvas is drawn");
    assert_eq!(ui.plan.layers.len(), 1);
    let floor = run
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .find(|object| object.name == "Room Floor")
        .unwrap()
        .id
        .clone();
    let x = run.object_translation(&floor).unwrap()[0];
    assert!((1.0..2.0).contains(&x), "the Timeline poses the floor: {x}");
    engine.step(&mut run).unwrap();
    assert!(run.draw_frame().ui().is_none(), "unloaded with the room");
}

/// P5B-157: a part holding a canvas and a Timeline plays, runs as a Play
/// Check and builds.
#[test]
fn a_scene_part_with_a_canvas_and_a_timeline_plays_checks_and_builds() {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("scene-part-ui-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let root = directory.path();
    let (session, store) = project(root);
    add_canvas_and_timeline(root);
    let expected = [
        "room door opened",
        "loaded room with 4 objects",
        "room door closed",
    ];

    let (played, _) =
        super::super::script_assets::resolved_for_play(session.scene(), Some(&store)).unwrap();
    let played = played.unwrap();
    assert_eq!(play(&played), expected);
    play_canvas_and_timeline(&played);

    let resources =
        super::super::play_checks::component_check_assets(session.scene(), Some(&store)).unwrap();
    resources.prefabs.verify().unwrap();
    let check_assets = resources.assets.unwrap();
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
        &resources.prefabs,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(play(checked.scene()), expected);
    play_canvas_and_timeline(checked.scene());

    let player = root.join("player");
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let built = root.join("Hub Build");
    BuildRequest::capture(&session, Some(&store))
        .unwrap()
        .publish_output(
            &built,
            &player,
            &AtomicBool::new(false),
            OutputFormat::Folder,
            |_| {},
        )
        .unwrap();
    let resources = rot_app::ResourceRoot::new(&built).unwrap();
    let scene = CreationManifest::load(&resources)
        .unwrap()
        .load_runtime_scene(&resources)
        .unwrap()
        .into_scene();
    assert_eq!(play(&scene), expected);
    play_canvas_and_timeline(&scene);
}

#[test]
fn a_part_that_loads_the_scene_it_belongs_to_is_refused() {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("scene-part-cycle-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let root = directory.path();
    let (session, store) = project(root);
    let mut room = ComponentScene::open(root.join("room.scene.json")).unwrap();
    room.objects.push(object(
        "back",
        "Back Door",
        vec![script(
            "back",
            "a-hub",
            BTreeMap::from([(
                "room".into(),
                PropertyValue::SceneRef(Some("hub.scene.json".into())),
            )]),
        )],
    ));
    fs::remove_file(root.join("room.scene.json")).unwrap();
    room.save_new(root.join("room.scene.json")).unwrap();
    let error =
        super::super::script_assets::resolved_for_play(session.scene(), Some(&store)).unwrap_err();
    assert!(
        error.contains("hub → room.scene.json → hub.scene.json"),
        "{error}"
    );
}

#[test]
fn an_ai_app_sets_and_reads_a_scene_reference() {
    use serde_json::json;
    type Workspace = super::super::component_workspace::ComponentWorkspace;
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("scene-part-mcp-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let root = directory.path();
    let (session, store) = project(root);
    let mut editor = Workspace::new(root.join("hub.scene.json"), session);
    *editor.test_parts().1 = Some(store);
    let set = |editor: &mut Workspace, revision: u64, value: serde_json::Value| {
        editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session", "expected_revision":revision.to_string(),
                "edits":[{"operation":"set_script_reference", "object_id":"loader",
                    "component_id":"loader-script", "name":"room",
                    "reference_kind":"scene", "value":value}]
            }),
        )
    };
    let cleared = set(&mut editor, 0, serde_json::Value::Null);
    assert_eq!(cleared["ok"], true, "{cleared}");
    let missing = set(&mut editor, 1, json!("gone.scene.json"));
    assert_eq!(missing["ok"], false, "{missing}");
    assert!(
        missing.to_string().contains("reference_unavailable"),
        "{missing}"
    );
    let chosen = set(&mut editor, 1, json!("room.scene.json"));
    assert_eq!(chosen["ok"], true, "{chosen}");
    let page = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":"loader","component_id":"loader-script"}),
    );
    assert_eq!(
        page["result"]["component"]["binding"]["properties"]["room"],
        json!({"type":"scene_ref","value":"room.scene.json"}),
        "{page}"
    );
}

/// A Console line from the part's Script names `Assets/Room.lua`, and its
/// link opens that asset, as a line from the hub's own Script does.
#[test]
fn a_scene_part_script_log_names_its_project_file() {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("scene-part-console-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let (session, store) = project(directory.path());
    let (played, sources) =
        super::super::script_assets::resolved_for_play(session.scene(), Some(&store)).unwrap();
    let played = played.unwrap();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let mut run = engine.reset_component(&played, 0).unwrap();
    let mut logs = Vec::new();
    for _ in 0..4 {
        engine.step(&mut run).unwrap();
        logs.extend(run.take_script_logs());
    }
    for (message, file, asset) in [
        ("room door opened", "Assets/Room.lua", "b-room"),
        ("loaded room with 2 objects", "Assets/Hub.lua", "a-hub"),
    ] {
        let log = logs.iter().find(|log| log.message == message).unwrap();
        let (source, line) = log.location.clone().unwrap();
        assert!(line > 0, "{message}");
        let named = sources
            .get(&source)
            .unwrap_or_else(|| panic!("{message}: no project file for {source}"));
        assert_eq!(
            (named.source.as_str(), named.asset_id.as_str()),
            (file, asset)
        );
    }
}

/// The project's Input Actions reach a scene part loaded with
/// `host.load_additive` in a moved build: the room's Lua reads the project's
/// button (P5B-194).
#[test]
fn a_scene_part_reads_the_projects_input_actions_in_a_moved_build() {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("scene-part-actions-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let root = directory.path();
    let (session, _) = project(root);
    fs::write(
        root.join("Assets/Room.lua"),
        r#"return {
            on_update = function(_, _, _, host)
                if host.button("open").pressed then host.log("room heard open") end
            end,
        }"#,
    )
    .unwrap();
    let actions: rot_scene::input::ActionMap = serde_json::from_value(serde_json::json!({
        "open": {"kind": {"type": "button", "keys": ["e"]}}
    }))
    .unwrap();
    rot_scene::input::write_project_actions(root, &actions).unwrap();
    let (store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");

    let player = root.join("player");
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let built = root.join("Hub Build");
    BuildRequest::capture(&session, Some(&store))
        .unwrap()
        .publish_output(
            &built,
            &player,
            &AtomicBool::new(false),
            OutputFormat::Folder,
            |_| {},
        )
        .unwrap();
    let moved = root.join("Moved Hub");
    fs::rename(&built, &moved).unwrap();
    let resources = rot_app::ResourceRoot::new(&moved).unwrap();
    let scene = CreationManifest::load(&resources)
        .unwrap()
        .load_runtime_scene(&resources)
        .unwrap()
        .into_scene();
    assert_eq!(scene.actions, actions);

    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let mut run = engine.reset_component(&scene, 0).unwrap();
    let open: rot_scene::input::ActionFrame = serde_json::from_value(serde_json::json!({
        "open": {"type": "button", "held": true, "pressed": true, "released": false}
    }))
    .unwrap();
    let mut logs = Vec::new();
    for _ in 0..3 {
        engine.step_with_input(&mut run, &open).unwrap();
        logs.extend(run.take_script_logs().into_iter().map(|log| log.message));
    }
    assert!(logs.iter().any(|log| log == "room heard open"), "{logs:?}");
}
