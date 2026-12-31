//! What goes wrong around World Parts: one bad part among good ones, parts
//! inside parts, saves and restores at awkward moments, spawns below a
//! part's objects, and spawns of another game.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use rot_scene::component_scene::{
    scene_part, scene_part_key, Component, ComponentInstance, ComponentScene, ObjectNode,
    RuntimePrefab,
};
use rot_scene::{PropertyValue, Transform};
use serde_json::json;

use super::{store, world, world_part, yard, Game, Models, Shelf, FILE};
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::net::{NetEvent, NetStatus};
use crate::part_assets::PartContent;
use crate::physics::tests::base_scene;
use crate::WorldPartState::{Away, Failed, Placed};

fn component(value: serde_json::Value) -> ComponentInstance {
    serde_json::from_value(value).unwrap()
}

fn bring(scene: &mut ComponentScene, file: &str, part: ComponentScene) {
    let part = scene_part(file, part).unwrap();
    scene.runtime_prefabs.insert(scene_part_key(file), part);
}

fn set_part(object: &mut ObjectNode, file: &str, from: Option<&str>) {
    let Component::WorldPart(part) = &mut object.components[0].kind else {
        unreachable!();
    };
    part.scene = Some(file.into());
    part.from = from.map(str::to_owned);
}

/// Four parts that come together: one whose script does not compile and one
/// whose ball cannot be stretched, among two good ones.
#[test]
fn a_bad_part_among_those_of_a_tick_is_left_out_alone() {
    let four = |place: &str| {
        let mut scene = world(place);
        for (id, file) in [
            ("typo", "typo.scene.json"),
            ("stretched", "ball.scene.json"),
            ("west", FILE),
        ] {
            let mut part = world_part(id, 100.0, Some("runner"));
            set_part(&mut part, file, Some("runner"));
            if id == "stretched" {
                part.transform.scale = [1.0, 2.0, 1.0];
            }
            scene.objects.push(part);
        }
        let mut typo = yard();
        for file in typo.script_files.values_mut() {
            file.text = "return {{".into();
        }
        bring(&mut scene, "typo.scene.json", typo);
        let mut ball = base_scene();
        ball.id = "ball".into();
        let mut round = simple_object("round", None);
        round.components.push(component(json!({
            "id": "round-shape", "enabled": true, "type": "collider", "role": "blocker",
            "offset": [0.0, 0.0, 0.0], "shape": {"type": "sphere", "radius": 0.5}
        })));
        ball.objects.push(round);
        bring(&mut scene, "ball.scene.json", ball);
        scene
    };
    let mut at_start = four("function place(f) return 100 end");
    at_start.objects[0].transform.translation = [100.0, 0.0, 0.0];
    let teleport = four("function place(f) return f < 5 and 0 or 100 end");
    for (scene, before) in [(at_start, 0), (teleport, 6)] {
        let mut game = Game::new(&scene);
        let mut logs = game.logs();
        logs.extend(game.steps(before));
        logs.retain(|log| log.starts_with("World Part"));
        assert_eq!(game.states(), [Placed, Failed, Failed, Placed], "{logs:#?}");
        assert_eq!(logs.len(), 2, "{logs:#?}");
        assert!(
            logs[0].starts_with("World Part \"typo\" left out typo.scene.json")
                && logs[1].starts_with("World Part \"stretched\" left out ball.scene.json"),
            "{logs:#?}"
        );
        assert_ne!(
            logs[0].split(": ").nth(1),
            logs[1].split(": ").nth(1),
            "each has its own reason"
        );
        assert_eq!(game.names("floor").len(), 2, "the ground is there");
        let logs = game.steps(3);
        let starts = logs.iter().filter(|log| *log == "coin starts").count();
        assert_eq!(starts, 2, "{logs:?}");
    }
}

/// A road of the world over a terrain that only a part has: drawn on it as
/// its collider lies, whether the terrain was there from the start or read
/// with its part, and along its own path when the part is away.
#[test]
fn a_road_lies_on_the_terrain_of_a_part_while_the_part_is_there() {
    let mut terrain = rot_assets::Terrain::flat([32.0, 32.0], 8.0, 65, 65).unwrap();
    terrain.heights.fill(16384);
    let ground = f64::from(terrain.height_at(0, 0));
    let mesh = Arc::new(terrain.to_mesh().unwrap());
    let mut hills = base_scene();
    hills.id = "yard".into();
    let mut land = simple_object("land", None);
    land.components.push(component(json!({
        "id": "land-mesh", "enabled": true, "type": "mesh_renderer",
        "geometry": {"type": "imported", "asset": "hills"}, "tint": [1.0, 1.0, 1.0, 1.0]
    })));
    hills.objects.push(land);
    let mut scene = world("function place(f) return f < 30 and 100 or 0 end");
    bring(&mut scene, FILE, hills);
    let mut road = simple_object("road", None);
    road.components = vec![
        component(json!({"id": "road-path", "enabled": true, "type": "path"})),
        component(
            json!({"id": "road-mesh", "enabled": true, "type": "path_mesh",
            "width": 4.0, "follow_ground": true, "height_offset": 0.25}),
        ),
        component(
            json!({"id": "road-renderer", "enabled": true, "type": "mesh_renderer",
            "geometry": {"type": "cube"}, "tint": [1.0, 1.0, 1.0, 1.0]}),
        ),
    ];
    scene.objects.push(road);
    for (id, z) in [("start", -10.0), ("end", 10.0)] {
        let mut point = simple_object(id, Some("road"));
        point.transform.translation = [100.0, 9.0, z];
        scene.objects.push(point);
    }
    let meshes = || BTreeMap::from([("hills".to_owned(), Arc::clone(&mesh))]);
    let top = |game: &Game| {
        let drawn = game.run.draw_frame().generated_meshes();
        let road = drawn.get("path-mesh.road-mesh").expect("drawn");
        let heights = road.vertices.iter().map(|at| f64::from(at.position[1]));
        heights.fold(f64::NEG_INFINITY, f64::max)
    };
    for at_all_times in [true, false] {
        let mut game = Game::new(&world("function place(f) return 0 end"));
        if at_all_times {
            game.engine.set_collision_meshes(Arc::new(meshes()));
        } else {
            game.engine
                .set_part_assets(Some(Arc::new(Models(PartContent {
                    meshes: meshes(),
                    ..PartContent::default()
                }))));
        }
        game.run = game.engine.reset_component(&scene, 0).unwrap();
        game.steps(10);
        assert_eq!(game.states(), [Placed]);
        let on_land = top(&game);
        assert!(
            (on_land - ground - 0.25).abs() < 0.01,
            "{on_land} over {ground}, held from the start: {at_all_times}"
        );
        game.steps(30);
        assert_eq!(game.states(), [Away]);
        let alone = top(&game);
        assert!((alone - 9.25).abs() < 0.3, "{alone}");
    }
}

/// How much the session knows of placed parts: parts and objects.
fn known(game: &Game) -> [usize; 2] {
    let world = game.run.component_world.as_ref().unwrap();
    let modules = world.modules().unwrap().borrow();
    modules.lookup.session.parts.known()
}

/// A yard with a shed in it: a part of a part, near an object of the yard.
fn with_shed(scene: &mut ComponentScene) {
    let mut outer = yard();
    let mut shed = world_part("shed", 2.0, None);
    set_part(&mut shed, "shed.scene.json", Some("lamp"));
    outer.objects.push(shed);
    bring(scene, FILE, outer);
    bring(scene, "shed.scene.json", yard());
}

/// Saved while the outer part is away, the objects of the inner one are not
/// taken for destroyed.
#[test]
fn a_part_of_a_part_that_left_is_away_and_not_destroyed() {
    let (_temp, store) = store();
    let mut scene = world(
        "function place(f) return (f < 60 or f > 120) and 100 or 0 end
         function tick(host, f)
            if f == 40 or f == 90 then host.log('saved ' .. host.save.objects('level', 'keep')) end
         end",
    );
    with_shed(&mut scene);
    let mut game = Game::with(&scene, Duration::ZERO, Some(&store));
    game.steps(20);
    assert_eq!(game.states(), [Placed, Placed]);
    let coins = game.names("coin");
    assert_eq!(coins.len(), 2);
    let logs = game.steps(80);
    let saved: Vec<_> = logs.iter().filter(|log| log.starts_with("saved")).collect();
    assert_eq!(saved, ["saved 2", "saved 0"], "{logs:?}");
    assert_eq!(known(&game), [0, 0]);
    assert!(game.run.flush_saves().is_empty());
    let level = store.load("default").unwrap().data["level"].clone();
    let records = level["objects"].as_array().unwrap();
    assert_eq!(records.len(), 2, "{level:#}");
    assert!(
        records.iter().all(|record| record["destroyed"].is_null()),
        "{level:#}"
    );
    game.steps(30);
    assert_eq!(game.names("coin"), coins);
}

/// A script that destroys a World Part's own object, or a scene it loaded
/// with one in it, ends the part and not what a save has of its objects.
#[test]
fn a_part_whose_world_part_is_destroyed_is_forgotten() {
    let (_temp, store) = store();
    let scene = |tick: &str| {
        world(&format!(
            "function place(f) return 100 end function tick(host, f) {tick} end"
        ))
    };
    let first = scene(
        "if f == 20 then host.destroy(host.find('east')) end
         if f == 30 then host.log('saved ' .. host.save.objects('level', 'keep')) end",
    );
    let mut game = Game::with(&first, Duration::ZERO, Some(&store));
    game.steps(10);
    assert_eq!(known(&game), [1, 4], "the root and three objects");
    let logs = game.steps(25);
    assert!(logs.contains(&"saved 0".to_owned()), "{logs:?}");
    assert_eq!(known(&game), [0, 0]);
    assert!(game.run.flush_saves().is_empty());
    let again = scene("if f == 5 then host.save.restore('level') end");
    let mut game = Game::with(&again, Duration::ZERO, Some(&store));
    game.steps(10);
    assert_eq!(game.names("coin").len(), 1);

    let mut scene = world("function place(f) return 0 end");
    let mut room = base_scene();
    room.id = "room".into();
    let mut holder = world_part("holder", 0.0, None);
    set_part(&mut holder, FILE, Some("eye"));
    room.objects.push(holder);
    room.objects.push(simple_object("eye", None));
    bring(&mut scene, "room.scene.json", room);
    scene.objects.push(simple_object("door", None));
    attach_file_script(
        &mut scene,
        "door",
        "door-script",
        "door-src",
        "Assets/Door.lua",
        "local root
         return { on_update = function(_, props, _, host)
            local f = host.frame() % 20
            if f == 1 then root = host.load_additive(props.room) end
            if f == 11 then host.destroy(root) end
         end }",
        BTreeMap::from([(
            "room".into(),
            PropertyValue::SceneRef(Some("room.scene.json".into())),
        )]),
    );
    let mut game = Game::new(&scene);
    game.steps(8);
    assert_eq!(game.states(), [Away, Placed]);
    assert_eq!(known(&game), [1, 4]);
    game.steps(20 * 5);
    assert_eq!(known(&game), [1, 4], "nothing piles up");
    game.steps(8);
    assert_eq!(known(&game), [0, 0]);
}

/// A restore in the very tick that places a part, and in those around it.
#[test]
fn a_restore_in_the_tick_that_places_a_part_reaches_its_objects() {
    let (_temp, store) = store();
    let mut game = Game::with(
        &world(
            "function place(f) return 100 end
             function tick(host, f)
                if f == 8 then host.save.objects('level', 'keep') end
             end",
        ),
        Duration::ZERO,
        Some(&store),
    );
    game.steps(10);
    assert!(game.run.flush_saves().is_empty());
    for at in 8..=13 {
        let scene = world(&format!(
            "function place(f) return f < 10 and 0 or 100 end
             function tick(host, f)
                if f == {at} then assert(host.save.restore('level')) end
             end"
        ));
        let mut game = Game::with(&scene, Duration::ZERO, Some(&store));
        let logs = game.steps(20);
        assert_eq!(game.states(), [Placed]);
        assert!(
            logs.contains(&"coin has 5".to_owned()),
            "restored on {at}: {logs:?}"
        );
    }
}

/// A prefab a script spawns below an object of a part, with its own data.
fn with_marker(scene: &mut ComponentScene, act: &str) {
    let mut marker = empty_component_scene("marker");
    let mut root = simple_object("marker", None);
    root.tags = vec!["keep".into()];
    marker.objects.push(root);
    attach_file_script(
        &mut marker,
        "marker",
        "marker-script",
        "marker-src",
        "Assets/Marker.lua",
        "local mark = 0
         return {
            on_update = function() mark = mark + 1 end,
            on_save = function() return { mark = mark } end,
            on_load = function(_, _, data, host) mark = data.mark host.log('mark ' .. mark) end,
         }",
        BTreeMap::new(),
    );
    let marker = RuntimePrefab::new("marker", marker).unwrap();
    scene.runtime_prefabs.insert("marker".into(), marker);
    scene.objects.push(simple_object("maker", None));
    attach_file_script(
        scene,
        "maker",
        "maker-script",
        "maker-src",
        "Assets/Maker.lua",
        &format!(
            "local pose = {{ translation = {{ 0, 3, 0 }}, rotation = {{ 0, 0, 0 }}, scale = {{ 1, 1, 1 }} }}
             return {{ on_update = function(_, props, _, host)
                local f = host.frame()
                {act}
             end }}"
        ),
        BTreeMap::from([(
            "marker".into(),
            PropertyValue::PrefabRef(Some("marker".into())),
        )]),
    );
}

#[test]
fn a_spawn_below_an_object_of_a_part_is_saved_and_comes_back_with_the_part() {
    let (_temp, store) = store();
    let mut scene = world("function place(f) return (f // 60) % 2 == 0 and 100 or 0 end");
    with_marker(
        &mut scene,
        "if f == 5 then host.spawn(props.marker, pose, host.find('floor')) end
         if f == 10 then
            host.log('saved ' .. host.save.objects('level', 'keep'))
            host.save.objects('auto', 'keep')
         end
         if f == 140 or f == 252 then host.save.objects('auto', 'keep') end
         if f == 250 then host.destroy(host.find('marker')) end",
    );
    let mut game = Game::with(&scene, Duration::ZERO, Some(&store));
    let logs = game.steps(50);
    assert!(logs.contains(&"saved 2".to_owned()), "{logs:?}");
    let heights = |game: &Game| {
        let world = game.run.component_world.as_ref().unwrap();
        let mut found = Vec::new();
        for id in game.names("marker") {
            let row = world.object_indices[&id];
            let parent =
                world.hierarchy.parents[row].map(|row| world.scene.objects[row].name.clone());
            found.push((parent, world.local_transforms[row].translation[1]));
        }
        found
    };
    let one = [(Some("floor".to_owned()), 3.0)];
    assert_eq!(heights(&game), one);
    game.steps(50);
    assert_eq!(game.states(), [Away]);
    assert!(heights(&game).is_empty());
    let logs = game.steps(30);
    assert_eq!(heights(&game), one, "one, though two saves hold it");
    assert!(logs.contains(&"mark 4".to_owned()), "{logs:?}");
    // With a new ID, saved again: still one.
    game.steps(115);
    assert_eq!(heights(&game), one);
    assert!(game.run.flush_saves().is_empty());
    let level = store.load("default").unwrap().data["level"].clone();
    // Destroyed before the last save.
    game.steps(130);
    assert_eq!(game.states(), [Placed]);
    assert!(heights(&game).is_empty(), "{:?}", heights(&game));
    assert_eq!(level["version"], 2);

    // Restored where the part is away it waits, and where it is it comes.
    for near in [false, true] {
        let place = if near {
            "function place(f) return 100 end"
        } else {
            "function place(f) return f < 20 and 0 or 100 end"
        };
        let mut scene = world(place);
        with_marker(&mut scene, "if f == 5 then host.save.restore('level') end");
        let mut game = Game::with(&scene, Duration::ZERO, Some(&store));
        let logs = game.steps(40);
        assert_eq!(heights(&game), one, "near: {near}, {logs:?}");
        assert!(logs.contains(&"mark 4".to_owned()), "{logs:?}");
        assert!(
            !logs.iter().any(|log| log.contains("host.save")),
            "{logs:?}"
        );
    }
}

/// Another game's spawn that cannot stand does not cost the part of its tick
/// what the host holds for it, nor its way out.
#[test]
fn a_bad_network_spawn_does_not_touch_the_part_of_its_tick() {
    let mut scene = world("function place(f) return f >= 10 and f < 40 and 100 or 0 end");
    let mut ball = empty_component_scene("ball");
    let mut round = simple_object("ball", None);
    round.components.push(component(json!({
        "id": "ball-shape", "enabled": true, "type": "collider", "role": "blocker",
        "offset": [0.0, 0.0, 0.0], "shape": {"type": "sphere", "radius": 0.5}
    })));
    ball.objects.push(round);
    scene
        .runtime_prefabs
        .insert("ball".into(), RuntimePrefab::new("ball", ball).unwrap());
    for at in 9..=12 {
        let mut game = Game::new(&scene);
        game.engine
            .set_part_assets(Some(Arc::new(Shelf::default())));
        let mut inbox = vec![
            NetEvent::Status {
                status: NetStatus::Connected,
                id: Some(2),
                error: None,
            },
            NetEvent::PeerJoined(1),
        ];
        let mut logs = Vec::new();
        for tick in 1..=20 {
            if tick == at {
                inbox.push(NetEvent::Spawn {
                    from: 1,
                    object: "rot-net-1-1".into(),
                    asset: "ball".into(),
                    pose: Transform {
                        scale: [1.0, 2.0, 1.0],
                        ..Transform::default()
                    },
                });
            }
            game.run.set_net_inbox(std::mem::take(&mut inbox));
            logs.extend(game.step());
        }
        assert!(game.names("ball").is_empty());
        assert!(logs.iter().any(|log| log.contains("\"ball\"")), "{logs:?}");
        assert!(!logs.iter().any(|log| log.contains("left out")), "{logs:?}");
        assert_eq!(game.states(), [Placed], "spawned on {at}");
        assert_eq!(game.run.world_part_content().count(), 1, "spawned on {at}");
        game.steps(30);
        assert_eq!(game.states(), [Away], "spawned on {at}");
        assert!(game.names("floor").is_empty());
    }
}
