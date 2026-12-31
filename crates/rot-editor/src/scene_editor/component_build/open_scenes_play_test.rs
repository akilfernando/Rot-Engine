//! Play with several scenes open runs what a built game runs whose first
//! scene loads the same scenes with `host.load_additive`.
use super::scene_part_test::{empty, floor_texture, object, project, script};
use super::tests::executable_fixture;
use super::*;
use crate::behavior_ui::OpenPart;
use crate::scene_editor::script_assets::resolved_with_open_scenes;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, ObjectNode,
};
use rot_scene::PropertyValue;
use std::sync::atomic::AtomicBool;

const LOADER: &str = r#"return {
    properties = { rooms = { "scene" } },
    on_start = function(_, props, host)
        for _, room in ipairs(props.rooms) do host.load_additive(room) end
    end,
}"#;

const WALKER: &str = r#"return {
    on_start = function(_, _, host) host.log("walker started") end,
    on_update = function(pose, _, _, host)
        if host.frame() == 2 then
            local floor = host.find("Room Floor")
            host.log("under " .. floor.parent.name)
        end
        pose.translation[1] = pose.translation[1] + 0.5
        return pose
    end,
}"#;

fn folder() -> tempfile::TempDir {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    tempfile::Builder::new()
        .prefix("open-scenes-play-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap()
}

fn lua(root: &Path, file: &str, id: &str, body: &str) {
    let path = root.join("Assets").join(file);
    fs::write(&path, body).unwrap();
    fs::write(
        path.with_file_name(format!("{file}.rotmeta")),
        format!(r#"{{"id":"{id}"}}"#),
    )
    .unwrap();
}

fn component(value: serde_json::Value) -> ComponentInstance {
    serde_json::from_value(value).unwrap()
}

/// A ball that falls, under a turned and scaled post. Its IDs are the same
/// in every scene that has one.
fn falling(objects: &mut Vec<ObjectNode>, x: f32) {
    let mut post = object("post", "Post", Vec::new());
    post.transform.translation = [x, 3.0, 0.0];
    post.transform.rotation = [0.0, 0.7, 0.0];
    let mut ball = object(
        "ball",
        "Ball",
        vec![
            component(
                serde_json::json!({"id":"ball-shape","enabled":true,"type":"collider",
                "shape":{"type":"sphere","radius":0.25},"role":"blocker","offset":[0.0,0.0,0.0]}),
            ),
            component(
                serde_json::json!({"id":"ball-body","enabled":true,"type":"rigid_body",
                "body_type":"dynamic"}),
            ),
        ],
    );
    ball.transform.translation = [0.0, 1.0, 0.0];
    objects.push(post);
    objects.push(ball);
}

fn town(with_loader: bool) -> ComponentScene {
    let mut town = empty("town");
    let mut walker = object(
        "walker",
        "Walker",
        vec![script("walker", "walker", BTreeMap::new())],
    );
    walker.transform.translation = [0.0, 0.0, 4.0];
    town.objects.push(walker);
    falling(&mut town.objects, -2.0);
    if with_loader {
        let rooms = ["park.scene.json", "room.scene.json"];
        let rooms = rooms.map(|file| Some(file.to_owned())).to_vec();
        town.objects.push(object(
            "loader",
            "Loader",
            vec![script(
                "loader",
                "loader",
                BTreeMap::from([("rooms".into(), PropertyValue::SceneList(rooms))]),
            )],
        ));
    }
    town
}

/// What a run holds and logs after each of `ticks` ticks.
fn run(scene: &ComponentScene, ticks: usize) -> Vec<(Vec<ObjectNode>, Vec<String>)> {
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let mut run = engine.reset_component(scene, 0).unwrap();
    let mut seen = Vec::new();
    for tick in 0..=ticks {
        if tick > 0 {
            engine.step(&mut run).unwrap();
        }
        let mut objects = run.component_scene().unwrap().objects.clone();
        // Where each is now, physics included.
        for (object, now) in objects.iter_mut().zip(run.component_transforms().unwrap()) {
            object.transform.clone_from(now);
        }
        objects.retain(|object| object.id != "loader");
        // A bake numbers its Script files: name each by its file.
        for part in objects.iter_mut().flat_map(|object| &mut object.components) {
            if let Component::Script { binding, .. } = &mut part.kind {
                let scene = run.component_scene().unwrap();
                if let Some(file) = scene.script_files.get(&binding.source_id) {
                    binding.source_id.clone_from(&file.path);
                }
            }
        }
        let logs = run.take_script_logs().into_iter().map(|log| log.message);
        seen.push((objects, logs.collect()));
    }
    seen
}

fn open_part(path: &Path) -> OpenPart {
    OpenPart {
        file: path.file_name().unwrap().to_str().unwrap().into(),
        version: (0, 0),
        scene: ComponentSession::open(path).unwrap().shared_scene(),
    }
}

/// The scene the built game starts with.
fn built(root: &Path, session: &ComponentSession, store: &AssetStore) -> ComponentScene {
    let player = root.join("player");
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let output = root.join("Game");
    BuildRequest::capture(session, Some(store))
        .unwrap()
        .publish_output(
            &output,
            &player,
            &AtomicBool::new(false),
            OutputFormat::Folder,
            |_| {},
        )
        .unwrap();
    let resources = rot_app::ResourceRoot::new(&output).unwrap();
    let scene = CreationManifest::load(&resources)
        .unwrap()
        .load_runtime_scene(&resources)
        .unwrap()
        .into_scene();
    *scene
}

#[test]
fn play_has_the_objects_of_a_game_that_loads_the_same_scenes() {
    let directory = folder();
    let root = directory.path();
    // The room has a Script that spawns a prefab, a mesh and a texture.
    drop(project(root));
    lua(root, "Loader.lua", "loader", LOADER);
    lua(root, "Walker.lua", "walker", WALKER);
    let mut park = empty("park");
    falling(&mut park.objects, 2.0);
    park.save_new(root.join("park.scene.json")).unwrap();
    town(true).save_new(root.join("game.scene.json")).unwrap();
    town(false).save_new(root.join("town.scene.json")).unwrap();
    let (store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");

    let game = ComponentSession::open(root.join("game.scene.json")).unwrap();
    let game = built(root, &game, &store);
    let active = ComponentSession::open(root.join("town.scene.json")).unwrap();
    let before = fs::read(root.join("town.scene.json")).unwrap();
    let open = ["park.scene.json", "room.scene.json"].map(|file| open_part(&root.join(file)));
    let (played, _) = resolved_with_open_scenes(active.scene(), &open, Some(&store)).unwrap();
    let played = played.unwrap();

    let expected = run(&game, 20);
    let seen = run(&played, 20);
    for (tick, (seen, expected)) in seen.iter().zip(&expected).enumerate() {
        assert_eq!(seen, expected, "tick {tick}");
    }
    let (objects, _) = &seen[20];
    let count = |name: &str| objects.iter().filter(|object| object.name == name).count();
    assert_eq!([count("Ball"), count("Post"), count("Coin")], [2, 2, 1]);
    assert_eq!([count("park"), count("room")], [1, 1]);
    let logs: Vec<_> = seen.iter().flat_map(|(_, logs)| logs.clone()).collect();
    assert_eq!(logs, ["walker started", "room door opened", "under room"]);
    let ball = objects.iter().find(|object| object.id == "ball").unwrap();
    assert!(ball.transform.translation[1] < 1.0, "the ball falls");

    // The list of open scenes is Play's alone.
    let mut bytes = Vec::new();
    played.write_json(&mut bytes).unwrap();
    assert!(!String::from_utf8(bytes).unwrap().contains("open_parts"));
    assert_eq!(fs::read(root.join("town.scene.json")).unwrap(), before);
}

#[test]
fn a_scene_without_scripts_or_assets_starts_the_scripts_of_the_others() {
    let directory = folder();
    let root = directory.path();
    let (_, store) = project(root);
    let mut plain = empty("plain");
    falling(&mut plain.objects, 0.0);
    let open = [open_part(&root.join("room.scene.json"))];
    let (played, _) = resolved_with_open_scenes(&plain, &open, Some(&store)).unwrap();
    let seen = run(&played.unwrap(), 3);
    assert!(seen[3].0.iter().any(|object| object.name == "Coin"));
    assert_eq!(seen[1].1, ["room door opened"]);

    // Nothing here needs the Assets folder.
    let mut park = empty("park");
    falling(&mut park.objects, 2.0);
    let open = [OpenPart {
        file: "park.scene.json".into(),
        version: (0, 0),
        scene: std::sync::Arc::new(park),
    }];
    let (played, _) = resolved_with_open_scenes(&plain, &open, None).unwrap();
    let seen = run(&played.unwrap(), 2);
    let balls = seen[2].0.iter().filter(|object| object.name == "Ball");
    assert_eq!(balls.count(), 2);
}

#[test]
fn unsaved_changes_play_and_what_an_additive_scene_cannot_have_is_refused() {
    let directory = folder();
    let root = directory.path();
    let (hub, store) = project(root);
    let mut room = open_part(&root.join("room.scene.json"));
    let mut changed = room.scene.as_ref().clone();
    changed.objects[0].name = "Unsaved Floor".into();
    room.scene = std::sync::Arc::new(changed.clone());
    // The hub's own Script loads the same scene: also as it is shown.
    let open = [room.clone()];
    let (played, _) = resolved_with_open_scenes(hub.scene(), &open, Some(&store)).unwrap();
    let seen = run(&played.unwrap(), 1);
    let floors = seen[1].0.iter().filter(|item| item.name == "Unsaved Floor");
    assert_eq!(floors.count(), 2, "once beside it, once by its Script");

    let sync = component(serde_json::json!({"id":"sync","enabled":true,"type":"net_sync"}));
    assert!(matches!(sync.kind, Component::NetSync(_)));
    changed.objects[0].components.push(sync);
    room.scene = std::sync::Arc::new(changed);
    let error = resolved_with_open_scenes(hub.scene(), &[room], Some(&store)).unwrap_err();
    assert!(
        error.contains("room.scene.json") && error.contains("Unsaved Floor has a Net Sync"),
        "{error}"
    );
}

/// A World Part's scene is packed with the scene that holds the part, comes
/// near its object and is not started as an open scene as well.
#[test]
fn a_world_part_plays_as_it_is_built_and_as_its_open_scene_is_shown() {
    let directory = folder();
    let root = directory.path();
    let (_, store) = project(root);
    let mut world = empty("world");
    let mut runner = object("runner", "Runner", Vec::new());
    runner.transform.translation = [1.0, 0.0, 0.0];
    world.objects.push(runner);
    for (id, x) in [("near", 0.0), ("far", 900.0)] {
        let mut holder = object(id, id, Vec::new());
        holder.transform.translation = [x, 0.0, 0.0];
        holder.components.push(component(serde_json::json!({
            "id": format!("{id}-part"), "enabled": true, "type": "world_part",
            "scene": "room.scene.json", "from": "runner"
        })));
        world.objects.push(holder);
    }
    world.save_new(root.join("world.scene.json")).unwrap();
    let session = ComponentSession::open(root.join("world.scene.json")).unwrap();
    let game = built(root, &session, &store);
    let (alone, _) = resolved_with_open_scenes(session.scene(), &[], Some(&store)).unwrap();
    let expected = run(&game, 3);
    assert_eq!(run(&alone.unwrap(), 3), expected);
    let count = |seen: &[(Vec<ObjectNode>, Vec<String>)], name: &str| {
        let (objects, _) = seen.last().unwrap();
        objects.iter().filter(|object| object.name == name).count()
    };
    assert_eq!(count(&expected, "Room Floor"), 1, "the near one alone");

    let mut open = open_part(&root.join("room.scene.json"));
    let mut shown = open.scene.as_ref().clone();
    shown.objects[0].name = "Unsaved Floor".into();
    open.scene = std::sync::Arc::new(shown);
    let (played, _) = resolved_with_open_scenes(session.scene(), &[open], Some(&store)).unwrap();
    let seen = run(&played.unwrap(), 3);
    assert_eq!(
        [count(&seen, "Unsaved Floor"), count(&seen, "Room Floor")],
        [1, 0]
    );
}

/// A scene that a closed World Part's scene brings is open beside: it comes
/// with that part, and is not started a second time.
#[test]
fn an_open_scene_that_a_closed_part_brings_starts_once() {
    let directory = folder();
    let root = directory.path();
    let (_, store) = project(root);
    let holder = |id: &str, file: &str, from: &str| {
        let mut holder = object(id, id, Vec::new());
        holder.components.push(component(serde_json::json!({
            "id": format!("{id}-part"), "enabled": true, "type": "world_part",
            "scene": file, "from": from
        })));
        holder
    };
    let mut yard = empty("yard");
    yard.objects.push(object("post", "Post", Vec::new()));
    yard.objects
        .push(holder("inner", "room.scene.json", "post"));
    yard.save_new(root.join("yard.scene.json")).unwrap();
    let mut world = empty("world");
    world.objects.push(object("runner", "Runner", Vec::new()));
    world
        .objects
        .push(holder("outer", "yard.scene.json", "runner"));
    let open = [open_part(&root.join("room.scene.json"))];
    let (played, _) = resolved_with_open_scenes(&world, &open, Some(&store)).unwrap();
    let seen = run(&played.unwrap(), 3);
    let (objects, _) = seen.last().unwrap();
    let floors = objects.iter().filter(|object| object.name == "Room Floor");
    assert_eq!(floors.count(), 1);

    // A build says what World Parts mean for a game with others in it.
    let warnings = |world: &ComponentScene, file: &str| {
        world.save_new(root.join(file)).unwrap();
        let session = ComponentSession::open(root.join(file)).unwrap();
        let request = BuildRequest::capture(&session, Some(&store)).unwrap();
        request.prefab_warnings()
    };
    assert!(warnings(&world, "alone.scene.json").is_empty());
    let sync = component(serde_json::json!({"id":"sync","enabled":true,"type":"net_sync"}));
    world.objects[0].components.push(sync);
    let said = warnings(&world, "session.scene.json");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("session.scene.json") && said[0].contains("World Parts"));
}

/// A built game reads the pictures of a World Part when the part comes. One
/// that a script may load too, or that the world uses, is there from the
/// start.
#[test]
fn a_built_game_reads_the_pictures_of_a_world_part_when_it_comes() {
    use rot_app::creation::PartMedia;
    use rot_behavior::part_assets::PartAssets;
    for named in [false, true] {
        let directory = folder();
        let root = directory.path();
        let (hub, store) = project(root);
        let mut world = if named {
            hub.scene().clone()
        } else {
            empty("world")
        };
        let mut holder = object("near", "near", Vec::new());
        holder.components.push(component(serde_json::json!({
            "id": "near-part", "enabled": true, "type": "world_part",
            "scene": "room.scene.json"
        })));
        world.objects.push(holder);
        world.save_new(root.join("world.scene.json")).unwrap();
        let session = ComponentSession::open(root.join("world.scene.json")).unwrap();
        let game = built(root, &session, &store);
        let resources = rot_app::ResourceRoot::new(root.join("Game")).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        let all = manifest.load_textures(&resources).unwrap();
        let floor = floor_texture(&store);
        assert!(all.contains_key(&floor));
        let parts = manifest.part_files(&resources, &game).unwrap();
        let own = parts.as_deref();
        let textures = manifest.load_textures_without(&resources, own).unwrap();
        if named {
            assert!(parts.is_none(), "the Script may load the room at any time");
            assert_eq!(textures, all);
            continue;
        }
        let parts = parts.unwrap();
        assert!(!textures.contains_key(&floor));
        assert!(parts.textures().iter().eq([&floor]));
        let first = parts.load("room.scene.json").unwrap();
        let second = parts.load("room.scene.json").unwrap();
        let picture = |content| Arc::clone(&PartMedia::of(content).unwrap().textures[&floor]);
        assert_eq!(picture(&first), all[&floor]);
        assert!(
            Arc::ptr_eq(&picture(&first), &picture(&second)),
            "two parts share one"
        );
        let watch = Arc::downgrade(&picture(&first));
        drop(first);
        assert!(watch.upgrade().is_some());
        drop(second);
        assert!(watch.upgrade().is_none(), "let go with the last of them");
        fs::remove_file(resources.resolve(&manifest.textures[&floor]).unwrap()).unwrap();
        assert!(parts.load("room.scene.json").is_err());
    }
}
