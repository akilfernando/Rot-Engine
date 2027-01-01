//! World Parts: scenes that come and go with distance.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use rot_scene::component_scene::{
    scene_part, scene_part_key, CameraView, Component, ComponentInstance, ComponentScene,
    ObjectNode,
};
use rot_scene::world_part::{WorldPart, ARRIVAL_TICKS};
use rot_scene::RigidBodyType;
use rot_support::save_data::SaveStore;

use crate::lua_component_tests::{attach_file_script, simple_object};
use crate::part_assets::{PartAssets, PartContent};
use crate::physics::joint_break::tests::{body, joint};
use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime, SceneSession, WorldPartState};

const FILE: &str = "yard.scene.json";

/// A yard: a floor, a lamp that logs what it sees when it starts, and a coin
/// that keeps a count and saves it.
fn yard() -> ComponentScene {
    let mut yard = base_scene();
    yard.id = "yard".into();
    yard.objects
        .push(box_object("floor", [0.0, -0.5, 0.0], [5.0, 0.5, 5.0], None));
    let mut coin = simple_object("coin", None);
    coin.tags = vec!["keep".into()];
    yard.objects.push(simple_object("lamp", None));
    yard.objects.push(coin);
    attach_file_script(
        &mut yard,
        "lamp",
        "lamp-script",
        "lamp-src",
        "Assets/Lamp.lua",
        r#"
        return {
            on_start = function(_, _, host)
                local names = {}
                for _, child in ipairs(host.self.parent:children()) do names[#names + 1] = child.name end
                table.sort(names)
                host.log(host.self.parent.parent.name .. " starts with " .. table.concat(names, ","))
            end,
            on_disable = function(_, _, host) host.log("off") end,
            on_destroy = function(_, _, host) host.log("gone") end,
        }
        "#,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut yard,
        "coin",
        "coin-script",
        "coin-src",
        "Assets/Coin.lua",
        r#"
        local count = 0
        return {
            on_start = function(_, _, host) host.log("coin starts") end,
            on_update = function(t) count = count + 1 t.translation[2] = count end,
            on_save = function() return { count = count } end,
            on_load = function(_, _, data, host) count = data.count host.log("coin has " .. count) end,
        }
        "#,
        BTreeMap::new(),
    );
    yard
}

fn world_part(id: &str, x: f32, from: Option<&str>) -> ObjectNode {
    let mut object = simple_object(id, None);
    object.transform.translation = [x, 0.0, 0.0];
    object.components.push(ComponentInstance {
        id: format!("{id}-part"),
        enabled: true,
        kind: Component::WorldPart(WorldPart {
            scene: Some(FILE.into()),
            size: [10.0; 3],
            load_distance: 10.0,
            unload_distance: 20.0,
            from: from.map(str::to_owned),
            ..WorldPart::default()
        }),
    });
    object
}

/// A world with a runner that `code`, a function of the frame, puts on the
/// x axis, and one part at 100 measured from it. `tick(host, f)` runs too.
fn world(code: &str) -> ComponentScene {
    let mut world = base_scene();
    world.id = "world".into();
    world.objects.push(simple_object("runner", None));
    world
        .objects
        .push(world_part("east", 100.0, Some("runner")));
    world
        .runtime_prefabs
        .insert(scene_part_key(FILE), scene_part(FILE, yard()).unwrap());
    attach_file_script(
        &mut world,
        "runner",
        "runner-script",
        "runner-src",
        "Assets/Runner.lua",
        &format!(
            "{code}
            return {{ on_update = function(t, _, _, host)
                t.translation[1] = place(host.frame())
                if tick then tick(host, host.frame()) end
            end }}"
        ),
        BTreeMap::new(),
    );
    world
}

struct Game {
    engine: Engine,
    run: Runtime,
}

impl Game {
    fn new(scene: &ComponentScene) -> Self {
        Self::with(scene, Duration::ZERO, None)
    }

    fn with(scene: &ComponentScene, delay: Duration, store: Option<&SaveStore>) -> Self {
        // As Play and builds carry it.
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        let scene = ComponentScene::read_json(bytes.as_slice()).unwrap();
        let mut engine = Engine::new(Limits::default()).unwrap();
        engine.part_delay = delay;
        let mut session = SceneSession::new(Vec::new(), scene.id.clone());
        if let Some(store) = store {
            session = session.with_save_store(store.clone());
        }
        let run = engine
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        Self { engine, run }
    }

    fn step(&mut self) -> Vec<String> {
        self.engine.step(&mut self.run).unwrap();
        self.logs()
    }

    fn steps(&mut self, count: u64) -> Vec<String> {
        (0..count).flat_map(|_| self.step()).collect()
    }

    fn logs(&mut self) -> Vec<String> {
        let logs = self.run.take_script_logs().into_iter();
        logs.map(|log| log.message).collect()
    }

    fn states(&self) -> Vec<WorldPartState> {
        let parts = self.run.world_parts().into_iter();
        parts.map(|(_, state)| state).collect()
    }

    fn names(&self, name: &str) -> Vec<String> {
        let scene = self.run.component_scene().unwrap();
        let named = scene.objects.iter().filter(|object| object.name == name);
        named.map(|object| object.id.clone()).collect()
    }
}

/// The ticks on which the number of objects changed, and what the scripts
/// said, over `ticks` ticks.
fn history(scene: &ComponentScene, delay: Duration, ticks: u64) -> Vec<(u64, usize, Vec<String>)> {
    let mut game = Game::with(scene, delay, None);
    let count = |game: &Game| game.run.component_scene().unwrap().objects.len();
    let mut seen = vec![(0, count(&game), game.logs())];
    for tick in 1..=ticks {
        let logs = game.step();
        let objects = count(&game);
        if objects != seen.last().unwrap().1 || !logs.is_empty() {
            seen.push((tick, objects, logs));
        }
    }
    seen
}

const WALK: &str = "function place(f) return 80 + f / 8 end";

#[test]
fn a_part_comes_whole_a_fixed_time_after_it_is_near_and_a_slow_disk_moves_nothing() {
    let scene = world(WALK);
    let quick = history(&scene, Duration::ZERO, 400);
    // On tick 40 the runner is 10 from the box; the next tick sees it.
    let arrives = 41 + ARRIVAL_TICKS;
    assert_eq!(quick[1].0, arrives);
    assert_eq!(quick[1].1, quick[0].1 + 4, "the root and three objects");
    assert_eq!(
        (quick[2].0, quick[2].2[0].as_str()),
        (arrives + 1, "east starts with coin,floor,lamp"),
        "scripts first run in a part that is all there"
    );
    assert_eq!(history(&scene, Duration::from_millis(300), 400), quick);
}

#[test]
fn a_part_leaves_beyond_the_longer_distance_only_and_says_so() {
    // Around the load distance, where one distance would flicker.
    let mut game = Game::new(&world(
        "function place(f) return f < 200 and 85 + (f % 2) * 4 - 2 or 60 end",
    ));
    let mut placed = Vec::new();
    for tick in 1..=200 {
        game.step();
        if game.states() == [WorldPartState::Placed] {
            placed.push(tick);
        }
    }
    assert_eq!(placed.len() as u64, 200 - placed[0] + 1, "it never left");
    let logs = game.steps(3);
    assert_eq!(logs, ["off", "gone"], "its scripts heard of it, once");
    assert_eq!(game.states(), [WorldPartState::Away]);
    assert!(game.names("floor").is_empty());
}

#[test]
fn a_teleport_places_the_part_at_once_and_a_passing_visit_places_nothing() {
    let mut game = Game::new(&world("function place(f) return f < 10 and 0 or 100 end"));
    game.steps(10);
    assert_eq!(game.states(), [WorldPartState::Away]);
    game.step();
    assert_eq!(game.states(), [WorldPartState::Placed]);

    // Near for 20 ticks only: too short to come.
    let mut game = Game::new(&world(
        "function place(f) return f > 10 and f <= 30 and 86 or 0 end",
    ));
    let before = game.run.component_scene().unwrap().objects.len();
    game.steps(12);
    let coming = WorldPartState::Coming {
        tick: 12 + ARRIVAL_TICKS,
    };
    assert_eq!(game.states(), [coming]);
    game.steps(90);
    assert_eq!(game.states(), [WorldPartState::Away]);
    assert_eq!(game.run.component_scene().unwrap().objects.len(), before);
}

#[test]
fn what_is_near_is_there_before_the_first_tick() {
    let mut scene = world("function place(f) return 100 end");
    scene.objects[0].transform.translation = [89.0, 0.0, 0.0];
    let mut game = Game::with(&scene, Duration::from_millis(50), None);
    assert_eq!(game.states(), [WorldPartState::Placed]);
    assert_eq!(game.names("floor").len(), 1);
    assert_eq!(
        game.step(),
        ["east starts with coin,floor,lamp", "coin starts"]
    );
}

#[test]
fn a_part_that_cannot_come_is_named_once_and_the_game_goes_on() {
    // One whose scene is not baked, one whose script does not compile.
    let mut broken = yard();
    for file in broken.script_files.values_mut() {
        if file.path.ends_with("Lamp.lua") {
            file.text = "return {{".into();
        }
    }
    let mut scene = world("function place(f) return f < 300 and 100 or 0 end");
    let mut west = world_part("west", 100.0, Some("runner"));
    if let Component::WorldPart(part) = &mut west.components[0].kind {
        part.scene = Some("nowhere.scene.json".into());
    }
    scene.objects.push(west);
    scene.objects.push(world_part("north", 100.0, None));
    scene
        .runtime_prefabs
        .insert(scene_part_key(FILE), scene_part(FILE, broken).unwrap());
    let mut game = Game::new(&scene);
    let logs = game.steps(200);
    assert_eq!(logs.len(), 2, "{logs:#?}");
    assert!(
        logs[0].contains("\"west\" left out nowhere.scene.json: the scene is not in this game"),
        "{logs:#?}"
    );
    assert!(logs[1].contains("\"east\" left out"), "{logs:#?}");
    assert_eq!(
        game.states(),
        [
            WorldPartState::Failed,
            WorldPartState::Failed,
            // Nothing to measure from without a camera.
            WorldPartState::Away
        ]
    );
    game.steps(102);
    assert_eq!(
        game.states()[0],
        WorldPartState::Away,
        "tried again next time"
    );
}

#[test]
fn two_parts_with_one_scene_have_their_own_objects_the_same_in_every_run() {
    let mut scene = world("function place(f) return 100 end");
    scene
        .objects
        .push(world_part("west", 104.0, Some("runner")));
    let ids = || {
        let mut game = Game::new(&scene);
        game.steps(3);
        assert_eq!(game.states(), [WorldPartState::Placed; 2]);
        game.names("coin")
    };
    let first = ids();
    assert_eq!(first.len(), 2);
    assert_ne!(first[0], first[1]);
    assert_eq!(first, ids());
}

#[test]
fn a_disabled_world_part_takes_its_scene_away_and_a_destroyed_one_for_good() {
    let mut game = Game::new(&world(
        "function place(f) return 100 end
         function tick(host, f)
            if f == 10 then host.find('east'):set_enabled(false) end
            if f == 20 then host.find('east'):set_enabled(true) end
            if f == 30 then host.destroy(host.find('east')) end
         end",
    ));
    game.steps(9);
    assert_eq!(game.names("floor").len(), 1);
    game.steps(3);
    assert!(game.names("floor").is_empty());
    game.steps(12);
    assert_eq!(game.names("floor").len(), 1);
    game.steps(10);
    assert!(game.names("floor").is_empty());
    assert!(game.states().is_empty());
}

#[test]
fn a_part_that_comes_and_goes_leaves_nothing_behind() {
    // In for 60 ticks, out for 60, by teleport.
    let mut game = Game::new(&world(
        "function place(f) return (f // 60) % 2 == 0 and 100 or 0 end
         function tick(host, f) end",
    ));
    let size = |game: &Game| {
        let world = game.run.component_world.as_ref().unwrap();
        let modules = world.modules().unwrap().borrow();
        (
            world.scene.objects.len(),
            world.scripts.len(),
            modules.instances.len(),
            modules.instances.iter().flatten().count(),
            modules.lookup.slots.len(),
            game.run.authoring.bindings.len(),
            world.scene.materials.len() + world.scene.sources.len(),
            world.runtime_rows(),
        )
    };
    game.steps(110);
    let away = size(&game);
    game.steps(60);
    let placed = size(&game);
    let mut logs = Vec::new();
    for _ in 0..20 {
        logs.extend(game.steps(60));
        assert_eq!(size(&game), away);
        logs.extend(game.steps(60));
        assert_eq!(size(&game), placed);
    }
    let count = |what: &str| logs.iter().filter(|log| *log == what).count();
    assert_eq!((count("coin starts"), count("gone")), (20, 20));
}

#[test]
fn what_a_script_keeps_stays_when_its_part_leaves_and_is_not_made_twice() {
    let mut game = Game::new(&world(
        "function place(f) return (f < 60 or f > 120) and 100 or 0 end
         function tick(host, f)
            if f == 5 then
                local coin = host.find('coin')
                host.keep(coin)
                host.log('kept ' .. coin.name)
            end
         end",
    ));
    assert!(game.steps(50).contains(&"kept coin".to_owned()));
    let coin = game.names("coin");
    let place = |game: &Game| {
        let world = game.run.component_world.as_ref().unwrap();
        let row = world.object_indices[&coin[0]];
        (
            world.hierarchy.parents[row].is_some(),
            world.world_matrices[row].w_axis.x,
        )
    };
    assert_eq!(place(&game), (true, 100.0));
    game.steps(40);
    assert_eq!(game.states(), [WorldPartState::Away]);
    assert!(game.names("floor").is_empty());
    assert_eq!(game.names("coin"), coin);
    assert_eq!(place(&game), (false, 100.0), "at the top, where it stood");
    game.steps(60);
    assert_eq!(game.states(), [WorldPartState::Placed]);
    assert_eq!(game.names("coin"), coin, "the part came without another");
    assert_eq!(game.names("lamp").len(), 1);
}

#[test]
fn an_object_moved_out_of_its_part_leaves_with_it() {
    let mut game = Game::new(&world(
        "function place(f) return f < 60 and 100 or 0 end
         function tick(host, f)
            if f == 5 then local floor = host.find('floor') local pose = floor.transform
                pose.translation = { -100, 0, 0 } floor:set_transform(pose) end
         end",
    ));
    game.steps(20);
    assert_eq!(game.names("floor").len(), 1);
    game.steps(50);
    assert!(game.names("floor").is_empty());
}

fn store() -> (tempfile::TempDir, SaveStore) {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Parts").unwrap();
    (temp, store)
}

#[test]
fn a_save_holds_the_objects_of_parts_and_waits_for_those_that_are_away() {
    let (_temp, store) = store();
    let mut scene = world(
        "function place(f) return 100 end
         function tick(host, f)
            if f == 5 then
                for _, coin in ipairs(host.find_all_with_tag('keep')) do
                    if coin.parent.parent.name == 'west' then host.destroy(coin) end
                end
            end
            if f == 8 then host.log('saved ' .. host.save.objects('level', 'keep')) end
         end",
    );
    scene
        .objects
        .push(world_part("west", 100.0, Some("runner")));
    let mut game = Game::with(&scene, Duration::ZERO, Some(&store));
    let logs = game.steps(10);
    assert!(logs.contains(&"saved 2".to_owned()), "{logs:?}");
    assert!(game.run.flush_saves().is_empty());
    let coins = game.names("coin");
    let saved = store.load("default").unwrap().data["level"].clone();
    assert_eq!(saved["version"], 2);
    let records = saved["objects"].as_array().unwrap();
    assert_eq!(records.len(), 2, "{saved:#}");
    let kept = records.iter().find(|r| r["id"] == *coins[0]).unwrap();
    assert_eq!(kept["part"], "east-part");
    assert!(records.iter().any(|record| record["destroyed"] == true));

    // Loaded far away, where both parts are out. A save there keeps what it
    // was given of them, and the walk back finds it.
    let mut scene = world(
        "function place(f) return f < 30 and 0 or 100 end
         function tick(host, f)
            if f == 3 then host.log('restored ' .. tostring(host.save.restore('level'))) end
            if f == 9 then host.log('saved ' .. host.save.objects('level', 'keep')) end
         end",
    );
    scene
        .objects
        .push(world_part("west", 100.0, Some("runner")));
    let mut game = Game::with(&scene, Duration::ZERO, Some(&store));
    let logs = game.steps(20);
    assert_eq!(logs, ["restored true", "saved 0"]);
    assert!(game.run.flush_saves().is_empty());
    let again = store.load("default").unwrap().data["level"].clone();
    let sorted = |saved: &serde_json::Value| {
        let mut records = saved["objects"].as_array().unwrap().clone();
        records.sort_by_key(|record| record["id"].to_string());
        records
    };
    assert_eq!(sorted(&again), sorted(&saved));
    game.steps(11);
    assert_eq!(game.states(), [WorldPartState::Placed; 2]);
    assert_eq!(game.names("coin"), coins, "the destroyed one stays away");
    let logs = game.step();
    let own: Vec<_> = logs.iter().filter(|log| log.starts_with("coin")).collect();
    assert_eq!(own, ["coin starts", "coin has 5"], "{logs:?}");
}

#[test]
fn a_part_comes_back_as_the_last_save_has_it_and_else_as_its_file() {
    let (_temp, store) = store();
    let scene = |save: &str| {
        world(&format!(
            "function place(f) return (f < 60 or f > 120) and 100 or 0 end
             function tick(host, f) {save} end"
        ))
    };
    let mut game = Game::with(
        &scene("if f == 40 then host.save.objects('level', { host.find('coin') }) end"),
        Duration::ZERO,
        Some(&store),
    );
    let logs = game.steps(130);
    assert!(logs.contains(&"coin has 37".to_owned()), "{logs:?}");
    let mut game = Game::with(&scene(""), Duration::ZERO, None);
    let logs = game.steps(130);
    assert!(
        !logs.iter().any(|log| log.starts_with("coin has")),
        "{logs:?}"
    );
}

#[test]
fn a_part_that_comes_starts_no_contact_again() {
    let mut scene = world("function place(f) return f < 60 and 0 or 100 end");
    scene.gravity = Some([0.0, -9.81, 0.0]);
    scene.objects.push(box_object(
        "ground",
        [0.0, -0.5, 50.0],
        [5.0, 0.5, 5.0],
        None,
    ));
    scene.objects.push(box_object(
        "crate",
        [0.0, 0.3, 50.0],
        [0.25; 3],
        Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
    ));
    attach_file_script(
        &mut scene,
        "crate",
        "crate-script",
        "crate-src",
        "Assets/Crate.lua",
        "return { on_collision_enter = function(_, _, other, host) host.log('hit ' .. other.name) end }",
        BTreeMap::new(),
    );
    let mut game = Game::new(&scene);
    let logs = game.steps(100);
    assert_eq!(game.states(), [WorldPartState::Placed]);
    let hits = logs.iter().filter(|log| *log == "hit ground").count();
    assert_eq!(hits, 1, "{logs:?}");
}

#[test]
fn play_ends_and_starts_again_while_a_part_is_made_ready() {
    let scene = world("function place(f) return f < 5 and 0 or 86 end");
    let mut game = Game::with(&scene, Duration::from_millis(200), None);
    game.steps(10);
    assert!(matches!(game.states()[..], [WorldPartState::Coming { .. }]));
    let (logs, error) = game.engine.stop_components(&game.run);
    assert!(logs.is_empty() && error.is_none());
    // The same engine starts anew while the thread is still at work.
    game.run = game.engine.reset_component(&scene, 0).unwrap();
    assert_eq!(game.states(), [WorldPartState::Away]);
    game.steps(80);
    assert_eq!(game.states(), [WorldPartState::Placed]);
}

/// Paused by a script after a part came near and before it is there: it
/// comes on its tick, and falls only when time goes on.
#[test]
fn a_paused_game_brings_its_parts_and_moves_nothing_in_them() {
    let mut yard = yard();
    yard.objects.push(box_object(
        "crate",
        [0.0, 50.0, 0.0],
        [0.25; 3],
        Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
    ));
    let mut scene = world(
        "function place(f) return f < 5 and 0 or 86 end
         function tick(host, f)
            if f == 20 then
                host.start_coroutine(function()
                    host.set_time_scale(0)
                    host.wait_unscaled(1.7)
                    host.set_time_scale(1)
                end)
            end
         end",
    );
    scene.gravity = Some([0.0, -9.81, 0.0]);
    scene
        .runtime_prefabs
        .insert(scene_part_key(FILE), scene_part(FILE, yard).unwrap());
    let mut game = Game::new(&scene);
    let height = |game: &Game| {
        let world = game.run.component_world.as_ref().unwrap();
        world.world_matrices[world.object_indices[&game.names("crate")[0]]]
            .w_axis
            .y
    };
    game.steps(30);
    assert!(matches!(game.states()[..], [WorldPartState::Coming { .. }]));
    game.steps(60);
    assert_eq!(game.states(), [WorldPartState::Placed]);
    assert_eq!(height(&game), 50.0);
    game.steps(25);
    assert_eq!(height(&game), 50.0);
    game.steps(35);
    assert!(height(&game) < 49.0, "{}", height(&game));
}

#[test]
fn what_a_restore_says_of_a_part_that_is_coming_is_there_when_it_comes() {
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
    // Restored while another thread makes the part ready from its file.
    let scene = world(
        "function place(f) return f < 5 and 0 or 86 end
         function tick(host, f)
            if f == 30 then host.save.restore('level') end
         end",
    );
    let logs = [Duration::ZERO, Duration::from_millis(600)].map(|delay| {
        let mut game = Game::with(&scene, delay, Some(&store));
        let mut logs = game.steps(40);
        assert!(matches!(game.states()[..], [WorldPartState::Coming { .. }]));
        assert!(logs.is_empty(), "{logs:?}");
        logs.extend(game.steps(40));
        assert_eq!(game.names("coin").len(), 1);
        logs
    });
    let own: Vec<_> = logs[0]
        .iter()
        .filter(|log| log.starts_with("coin"))
        .collect();
    assert_eq!(own, ["coin starts", "coin has 5"], "{logs:?}");
    assert_eq!(logs[0], logs[1]);
}

/// A walker who turns round in the middle of everything: at the box, between
/// the distances and beyond, with a disk that is quick and one that is slow.
#[test]
fn a_walk_back_and_forth_is_the_same_on_a_slow_disk() {
    let scene = world(
        "local at, by = 60, 1
         function place(f)
            at = at + by * 0.75
            if at > 101 or (at < 72 and by < 0) or f % 97 == 0 then by = -by end
            return at
         end",
    );
    let quick = history(&scene, Duration::ZERO, 900);
    let came = |seen: &Vec<(u64, usize, Vec<String>)>| {
        let counts = seen.windows(2).filter(|two| two[0].1 < two[1].1);
        counts.count()
    };
    assert!(came(&quick) >= 3, "{quick:?}");
    assert_eq!(history(&scene, Duration::from_millis(120), 900), quick);
}

/// What a part's scripts and sounds left running ends when the part leaves.
#[test]
fn the_waits_sounds_and_bodies_of_a_part_end_with_it() {
    use rot_scene::component_audio::{AudioSource, SourceAction};
    let mut yard = base_scene();
    yard.id = "yard".into();
    let mut bell = box_object(
        "bell",
        [0.0, 5.0, 0.0],
        [0.25; 3],
        Some(rb_component("bell-rb", RigidBodyType::Dynamic)),
    );
    bell.components.push(ComponentInstance {
        id: "hum".into(),
        enabled: true,
        kind: Component::AudioSource(AudioSource {
            clip: Some("hum".into()),
            looping: true,
            ..AudioSource::default()
        }),
    });
    yard.objects.push(bell);
    attach_file_script(
        &mut yard,
        "bell",
        "bell-script",
        "bell-src",
        "Assets/Bell.lua",
        "return { on_start = function(_, _, host)
            host.start_coroutine(function()
                while true do host.wait_frames(10) host.log('ding') end
            end)
        end }",
        BTreeMap::new(),
    );
    let mut scene = world("function place(f) return f < 60 and 100 or 0 end");
    scene
        .runtime_prefabs
        .insert(scene_part_key(FILE), scene_part(FILE, yard).unwrap());
    let mut game = Game::new(&scene);
    game.engine
        .set_sound_durations([("hum".to_owned(), 0.25)].into());
    game.run = game.engine.reset_component(&scene, 0).unwrap();
    let bodies = |game: &Game| {
        let world = game.run.component_world.as_ref().unwrap();
        (world.physics.as_ref()).map_or([0; 2], |physics| physics.borrow().held())
    };
    let mut commands = Vec::new();
    let mut run = |game: &mut Game, ticks| {
        let mut logs = Vec::new();
        for _ in 0..ticks {
            logs.extend(game.step());
            let batch = game.run.audio_batch();
            commands.extend(batch.into_iter().flat_map(|batch| {
                let commands = batch.commands.iter();
                commands.map(|command| (command.source_id.clone(), command.action))
            }));
        }
        logs
    };
    let logs = run(&mut game, 50);
    assert!(logs.iter().filter(|log| *log == "ding").count() >= 4);
    assert_eq!(bodies(&game), [1, 1]);
    run(&mut game, 20);
    assert_eq!(game.states(), [WorldPartState::Away]);
    assert!(run(&mut game, 60).is_empty(), "nothing rings on");
    assert_eq!(bodies(&game), [0, 0]);
    let source = &commands[0].0;
    let of: Vec<_> = commands.iter().filter(|(id, _)| id == source).collect();
    assert_eq!(of.last().unwrap().1, SourceAction::Stop, "{of:?}");
}

#[test]
fn the_active_camera_is_what_a_part_is_measured_from() {
    let mut scene = world("function place(f) return 0 end");
    if let Component::WorldPart(part) = &mut scene.objects[1].components[0].kind {
        part.from = None;
    }
    let mut eye = simple_object("eye", None);
    eye.components.push(ComponentInstance {
        id: "eye-camera".into(),
        enabled: true,
        kind: Component::Camera {
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
            view: CameraView::transform_perspective(60.0),
        },
    });
    scene.objects.push(eye);
    scene.gameplay_camera = Some("eye-camera".into());
    attach_file_script(
        &mut scene,
        "eye",
        "eye-script",
        "eye-src",
        "Assets/Eye.lua",
        "return { on_update = function(t, _, _, host) if host.frame() > 5 then t.translation[1] = 101 end end }",
        BTreeMap::new(),
    );
    let mut game = Game::new(&scene);
    game.steps(6);
    assert_eq!(game.states(), [WorldPartState::Away]);
    game.step();
    assert_eq!(game.states(), [WorldPartState::Placed]);

    // Play from a camera that stands near has the part from the start.
    let eye = scene.objects.last_mut().unwrap();
    eye.transform.translation = [88.0, 0.0, 0.0];
    assert_eq!(Game::new(&scene).states(), [WorldPartState::Placed]);

    // One that follows somebody goes by where that object stands.
    let eye = scene.objects.last_mut().unwrap();
    eye.transform.translation = [0.0; 3];
    eye.components.retain(|part| part.id == "eye-camera");
    let Component::Camera { view, .. } = &mut eye.components[0].kind else {
        unreachable!();
    };
    *view = serde_json::from_value(serde_json::json!({
        "type": "third_person_follow", "target": "runner", "pivot_height": 1.0,
        "arm_distance": 6.0, "elevation_degrees": 12.0, "vertical_fov_degrees": 55.0,
        "probe_radius": 0.25, "recovery_speed": 3.0
    }))
    .unwrap();
    assert_eq!(Game::new(&scene).states(), [WorldPartState::Away]);
    scene.objects[0].transform.translation = [100.0, 0.0, 0.0];
    assert_eq!(Game::new(&scene).states(), [WorldPartState::Placed]);
}

/// What the engine keeps of a component by its ID must not wait for the same
/// component of the part's next visit.
#[test]
fn a_part_that_comes_back_has_none_of_what_was_done_to_it() {
    use rot_scene::component_scene::JointKind;
    let mut yard = base_scene();
    yard.id = "yard".into();
    let mut sign = body("sign", [0.0, 5.0, 0.0], [0.5, 0.25, 0.05], 2.0);
    sign.components.push(joint(
        "sign",
        JointKind::Hinge,
        None,
        [0.0, 0.25, 0.0],
        [100.0, 5.25, 0.0],
        [Some(100.0), None],
    ));
    yard.objects.push(sign);
    let mut wind = simple_object("wind", None);
    wind.components.push(
        serde_json::from_value(serde_json::json!({
            "id": "wind-volume", "enabled": true, "type": "force_volume",
            "size": [1.0, 1.0, 1.0], "force": [0.0, 1.0, 0.0]
        }))
        .unwrap(),
    );
    yard.objects.push(wind);
    let mut scene = world(
        "function place(f) return (f < 60 or f > 120) and 100 or 0 end
         function tick(host, f)
            if f == 3 or f == 40 or f == 125 then
                local volume = host.find('wind'):component('ForceVolume')
                host.log(f .. ' force ' .. volume.force[2] .. ' '
                    .. tostring(host.find('sign'):component('Joint').broken))
                if f == 3 then
                    volume:set_force(0, 7, 0)
                    host.find('sign'):component('RigidBody'):set_velocity({ 0, -90, 0 })
                end
            end
         end",
    );
    scene.gravity = Some([0.0, -9.81, 0.0]);
    scene
        .runtime_prefabs
        .insert(scene_part_key(FILE), scene_part(FILE, yard).unwrap());
    let mut game = Game::new(&scene);
    let logs = game.steps(125);
    let seen = [
        "3 force 1.0 false",
        "40 force 7.0 true",
        "125 force 1.0 false",
    ];
    assert_eq!(logs, seen);
}

/// A project path longer than the 128 bytes a script's label keeps.
fn long_path() -> String {
    format!("Assets/{}/Coin.lua", "глубоко".repeat(12))
}

fn world_with_a_long_path() -> ComponentScene {
    let mut yard = yard();
    yard.script_files.get_mut("coin-src").unwrap().path = long_path();
    let mut scene = world("function place(f) return 88 end");
    scene
        .runtime_prefabs
        .insert(scene_part_key(FILE), scene_part(FILE, yard).unwrap());
    scene
}

/// A debugger names a script by its whole path, also in a part that comes in
/// long after the attach, and a breakpoint found by that path stops there.
#[test]
fn a_breakpoint_by_path_stops_in_a_part_that_came_in_later() {
    use crate::debug::{Breakpoint, DebugRunId, DebugSession, Resume};
    let scene = world_with_a_long_path();
    let mut game = Game::new(&scene);
    let mut scripts = crate::debug_scripts::RunningScripts::default();
    assert!(scripts.update(&game.engine, &game.run, &scene));
    let listed = scripts.list();
    let coin = listed.iter().find(|script| script.path == long_path());
    let coin = coin.unwrap_or_else(|| panic!("{listed:?}"));
    let yard = scene.runtime_prefabs[&scene_part_key(FILE)].scene();
    let mut files = yard.script_files.values();
    let text = &files.find(|file| file.path == long_path()).unwrap().text;
    let line = text.lines().position(|line| line.contains("on_update"));
    let point = Breakpoint {
        source_id: coin.id.clone(),
        source_hash: coin.hash.clone(),
        line: line.unwrap() as u32 + 1,
        binding_id: None,
    };
    let cancel = game.engine.cancellation();
    let (session, handle) =
        DebugSession::new(DebugRunId::new(1), cancel, vec![point], None).unwrap();
    game.engine.set_debugger(Some(session)).unwrap();
    let (send, stopped) = std::sync::mpsc::channel();
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ended = done.clone();
    // The game waits in its tick, so another thread lets it go on.
    let editor = std::thread::spawn(move || {
        while !ended.load(std::sync::atomic::Ordering::Acquire) {
            if let Some(stop) = handle.stop() {
                handle.set_breakpoints(Vec::new()).unwrap();
                handle.resume(stop.stop, Resume::Continue).unwrap();
                send.send(stop).unwrap();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        handle.detach();
    });
    game.steps(200);
    assert_eq!(game.states(), [WorldPartState::Placed]);
    done.store(true, std::sync::atomic::Ordering::Release);
    editor.join().unwrap();
    let stop = stopped.try_recv().expect("the coin's update stops");
    assert_eq!(stop.source_hash, coin.hash);
}

/// The scene a debugger asks about need not have every script that runs.
#[test]
fn a_script_only_the_live_scene_has_is_listed_by_its_whole_path() {
    let scene = world_with_a_long_path();
    let mut game = Game::new(&scene);
    game.steps(200);
    assert_eq!(game.states(), [WorldPartState::Placed]);
    let mut without = scene.clone();
    without.runtime_prefabs.clear();
    let mut scripts = crate::debug_scripts::RunningScripts::default();
    scripts.update(&game.engine, &game.run, &without);
    let paths: Vec<_> = scripts.list().into_iter().map(|s| s.path).collect();
    assert!(paths.contains(&long_path()), "{paths:?}");
}

/// Stands for a host: a new thing for each visit, and whether it is held.
#[derive(Default)]
struct Shelf {
    missing: bool,
    handed: std::sync::Mutex<Vec<std::sync::Weak<String>>>,
}

impl PartAssets for Shelf {
    fn load(&self, scene: &str) -> Result<Arc<PartContent>, String> {
        if self.missing {
            return Err("ground.png is missing".into());
        }
        let thing = Arc::new(scene.to_owned());
        self.handed.lock().unwrap().push(Arc::downgrade(&thing));
        Ok(Arc::new(PartContent {
            host: Some(thing),
            ..PartContent::default()
        }))
    }
}

#[test]
fn the_content_of_a_part_is_read_before_it_comes_and_let_go_when_it_leaves() {
    let walk = "function place(f) return f < 200 and 88 or 0 end";
    let shelf = Arc::new(Shelf::default());
    let mut game = Game::new(&world(walk));
    game.engine.set_part_assets(Some(shelf.clone()));
    let held = |game: &Game| {
        let content = game.run.world_part_content();
        let things = content.map(|content| content.host.as_ref().unwrap());
        let files = things.map(|thing| thing.downcast_ref::<String>().unwrap().clone());
        files.collect::<Vec<_>>()
    };
    game.steps(50);
    assert!(held(&game).is_empty(), "nothing is shown of a part to come");
    game.steps(50);
    assert_eq!(game.states(), [WorldPartState::Placed]);
    assert_eq!(held(&game), [FILE]);
    let handed = || shelf.handed.lock().unwrap().clone();
    assert_eq!(handed().len(), 1);
    assert!(handed()[0].upgrade().is_some());
    game.steps(110);
    assert_eq!(game.states(), [WorldPartState::Away]);
    assert!(held(&game).is_empty());
    assert!(handed()[0].upgrade().is_none(), "let go");
}

#[test]
fn a_part_whose_content_cannot_be_read_is_left_out() {
    let mut game = Game::new(&world("function place(f) return 88 end"));
    let shelf = Shelf {
        missing: true,
        ..Shelf::default()
    };
    game.engine.set_part_assets(Some(Arc::new(shelf)));
    assert_eq!(
        game.steps(200),
        ["World Part \"east\" left out yard.scene.json: ground.png is missing"]
    );
    assert_eq!(game.states(), [WorldPartState::Failed]);
}

/// Hands out a part's own mesh and clip, as a build does.
struct Models(PartContent);

impl PartAssets for Models {
    fn load(&self, _: &str) -> Result<Arc<PartContent>, String> {
        Ok(Arc::new(PartContent {
            meshes: self.0.meshes.clone(),
            clips: self.0.clips.clone(),
            ..PartContent::default()
        }))
    }
}

/// A sloping plate as an imported mesh, and a clip that lifts a node.
fn models() -> PartContent {
    let mut plate = rot_scene::builtin_cube().clone();
    for vertex in &mut plate.vertices {
        vertex.position[0] *= 8.0;
        vertex.position[1] = vertex.position[1] * 0.5 + vertex.position[0] * 0.2;
        vertex.position[2] *= 8.0;
    }
    let clip = serde_json::json!({
        "format": "rot-clip", "version": 1, "duration": 2.0,
        "tracks": [{"node": "Arm", "property": "translation", "interpolation": "linear",
            "times": [0.0, 2.0], "values": [[0.0, 0.0, 0.0], [0.0, 4.0, 0.0]]}]
    });
    let clip = rot_scene::Clip::decode(&serde_json::to_vec(&clip).unwrap()).unwrap();
    PartContent {
        meshes: BTreeMap::from([("plate".to_owned(), Arc::new(plate))]),
        clips: BTreeMap::from([("lift".to_owned(), Arc::new(clip))]),
        ..PartContent::default()
    }
}

/// A yard with a plate that is also its own collider, a crate above it and
/// an animated arm.
fn model_yard() -> ComponentScene {
    let mut yard = base_scene();
    yard.id = "yard".into();
    let mut plate = simple_object("plate", None);
    for component in [
        serde_json::json!({"id": "plate-mesh", "enabled": true, "type": "mesh_renderer",
            "geometry": {"type": "imported", "asset": "plate"}, "material": null, "tint": [1.0, 1.0, 1.0, 1.0]}),
        serde_json::json!({"id": "plate-collider", "enabled": true, "type": "collider",
            "role": "blocker", "offset": [0.0, 0.0, 0.0],
            "shape": {"type": "mesh", "convex": false}}),
    ] {
        plate
            .components
            .push(serde_json::from_value(component).unwrap());
    }
    yard.objects.push(plate);
    yard.objects.push(box_object(
        "crate",
        [0.0, 3.0, 0.0],
        [0.25; 3],
        Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
    ));
    let mut rig = simple_object("rig", None);
    rig.components.push(
        serde_json::from_value(serde_json::json!({
            "id": "arm-animator", "enabled": true, "type": "animator",
            "binding": {"clip": "lift", "looping": true, "targets": {"Arm": "arm"}},
            "start_playback": {"type": "on_play"}, "playback_speed": 1.0
        }))
        .unwrap(),
    );
    yard.objects.push(rig);
    yard.objects.push(simple_object("arm", Some("rig")));
    yard
}

fn model_world(code: &str) -> ComponentScene {
    let mut scene = world(code);
    scene.gravity = Some([0.0, -9.81, 0.0]);
    scene.runtime_prefabs.insert(
        scene_part_key(FILE),
        scene_part(FILE, model_yard()).unwrap(),
    );
    scene
}

/// `scene` with the models in the engine from the start, as editor Play has
/// them, or read when their part comes.
fn model_game(scene: &ComponentScene, at_all_times: bool, delay: Duration) -> Game {
    let mut game = Game::with(&world("function place(f) return 0 end"), delay, None);
    if at_all_times {
        let models = models();
        game.engine.set_collision_meshes(Arc::new(models.meshes));
        game.engine.set_clips(models.clips);
    } else {
        game.engine
            .set_part_assets(Some(Arc::new(Models(models()))));
    }
    game.run = game.engine.reset_component(scene, 0).unwrap();
    game
}

#[test]
fn a_part_plays_the_same_with_its_meshes_and_clips_read_when_it_comes() {
    let scene = model_world("function place(f) return (f // 150) % 2 == 0 and 88 or 0 end");
    let played = |at_all_times, delay| {
        let mut game = model_game(&scene, at_all_times, delay);
        let mut seen = Vec::new();
        for tick in 1..=460 {
            game.step();
            let world = game.run.component_world.as_ref().unwrap();
            for name in ["crate", "arm"] {
                for id in game.names(name) {
                    let place = world.world_matrices[world.object_indices[&id]].w_axis;
                    seen.push((tick, name, id, place.to_array()));
                }
            }
            if !at_all_times {
                let placed = game.states() == [WorldPartState::Placed];
                assert_eq!(game.run.meshes().unwrap().len(), usize::from(placed));
                assert_eq!(game.run.clips().unwrap().len(), usize::from(placed));
            }
        }
        seen
    };
    let whole = played(true, Duration::ZERO);
    let heights = |of: &str| {
        let of: Vec<_> = whole.iter().filter(|seen| seen.1 == of).collect();
        assert!(of.len() > 150, "{of:?}");
        of.into_iter().map(|seen| seen.3[1]).collect::<Vec<f64>>()
    };
    let lowest = heights("crate").into_iter().fold(f64::MAX, f64::min);
    assert!(lowest > -2.0, "the plate holds the crate: {lowest}");
    assert!(heights("arm").into_iter().fold(0.0, f64::max) > 1.0);
    assert_eq!(played(false, Duration::ZERO), whole);
    assert_eq!(played(false, Duration::from_millis(150)), whole);
}

#[test]
fn a_script_adds_the_mesh_of_a_part_while_the_part_is_there_and_keeps_it() {
    let scene = model_world(
        "function place(f) return f < 60 and 100 or 0 end
         function tick(host, f)
            if f == 5 or f == 80 then
                local added, message = pcall(function()
                    host.self:add_component('MeshRenderer',
                        { geometry = { type = 'imported', asset = 'plate' } })
                end)
                host.log(f .. ' ' .. tostring(added) .. ' ' .. tostring(message))
            end
         end",
    );
    // Play in the editor holds everything and says the same.
    for at_all_times in [true, false] {
        let mut game = model_game(&scene, at_all_times, Duration::ZERO);
        let logs = game.steps(100);
        assert_eq!(logs[0], "5 true nil", "{logs:?}");
        assert!(logs[1].starts_with("80 false"), "{logs:?}");
        assert!(
            logs[1].contains("it comes with a World Part that is not in the game now"),
            "{logs:?}"
        );
        assert_eq!(game.states(), [WorldPartState::Away]);
        let meshes = game.run.meshes().unwrap();
        assert!(meshes.contains_key("plate"), "the runner still draws it");
        assert_eq!(game.run.clips().unwrap().len(), usize::from(at_all_times));
    }
}

#[path = "world_part_fault_tests.rs"]
mod faults;
