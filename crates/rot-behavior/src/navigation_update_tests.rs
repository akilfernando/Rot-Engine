//! Ground a worker makes while the game goes on: when it takes effect, who
//! hears of it, what agents do then, and that a fast and a slow worker give
//! the same game.
use rot_scene::component_scene::ComponentInstance;
use rot_scene::navigation::{NavArea, NavLink, NavObstacle};
use rot_scene::timeline::{Timeline, TimelineActivation, TimelineKey, TimelineTrack};
use rot_support::save_data::SaveStore;

use super::*;
use crate::navigation::{take_replanned, NavStatus, Pace, PACE};
use crate::SceneSession;

const PACES: [Pace; 3] = [Pace::AsItComes, Pace::AtOnce, Pace::Late];

/// Run `game` with workers as fast as they come, done at once and as late
/// as can be, and return the one result all three give.
#[track_caller]
fn at_every_pace<T: std::fmt::Debug + PartialEq>(game: impl Fn() -> T) -> T {
    let [first, second, third] = PACES.map(|pace| {
        PACE.set(pace);
        let result = game();
        PACE.set(Pace::AsItComes);
        result
    });
    assert_eq!(first, second, "done at once");
    assert_eq!(first, third, "as late as can be");
    first
}

/// An object with only a script that runs `body` each tick, with `tick`,
/// `put(id, x, y, z)` and `log(...)` to help, and `heard` for
/// `on_nav_changed`.
fn stagehand(scene: &mut ComponentScene, body: &str, heard: &str) {
    let mut object = agent(
        scene,
        "stagehand",
        [0.0, 30.0, 0.0],
        &format!(
            r#"local done = false
            local function put(host, id, x, y, z)
                local object = host.find(id)
                local pose = object.transform
                pose.translation = {{x, y, z}}
                object:set_transform(pose)
            end
            return {{
                on_nav_changed = function(_, _, host)
                    local tick = host.frame()
                    {heard}
                end,
                on_update = function(_, _, _, host)
                    local tick = host.frame()
                    {body}
                end,
            }}"#
        ),
    );
    object.components.drain(..3);
    scene.objects.push(object);
}

fn part(scene: &mut ComponentScene, id: &str, at: [f32; 3], kind: Component) {
    let mut object = box_object(id, at, [0.5; 3], None);
    object.components = vec![ComponentInstance {
        id: format!("{id}-part"),
        enabled: true,
        kind,
    }];
    scene.objects.push(object);
}

/// A walker that asks once, on its first tick, for a way to `goal`.
fn walker(scene: &mut ComponentScene, id: &str, at: [f32; 3], goal: [f32; 3]) {
    let object = agent(
        scene,
        id,
        at,
        &format!(
            "return {{ on_start = function(_, _, host)
                host.self:component('NavAgent'):set_destination({{{}, {}, {}}})
            end }}",
            goal[0], goal[1], goal[2]
        ),
    );
    scene.objects.push(object);
}

fn status(runtime: &Runtime, id: &str) -> NavStatus {
    let world = runtime.component_world.as_ref().unwrap();
    let state = world.nav.states.get(&format!("{id}-nav"));
    state.map_or(NavStatus::Idle, |state| state.status)
}

struct Game {
    engine: Engine,
    runtime: Runtime,
}

impl Game {
    fn new(scene: &ComponentScene) -> Self {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let runtime = engine.reset_component(scene, 0).unwrap();
        Self { engine, runtime }
    }

    /// Step to `tick` and return the logs of the ticks on the way.
    #[track_caller]
    fn to(&mut self, tick: u64) -> Vec<String> {
        let mut logs = Vec::new();
        while self.runtime.tick() < tick {
            self.engine.step(&mut self.runtime).unwrap();
            logs.extend(
                self.runtime
                    .take_script_logs()
                    .into_iter()
                    .map(|log| log.message),
            );
        }
        logs
    }

    fn at(&self, id: &str) -> [f32; 3] {
        self.runtime.object_translation(id).unwrap()
    }
}

/// The ground of `scene` as it is when made that way.
fn made(mut scene: ComponentScene, edit: impl Fn(&str, &mut ObjectNode)) -> Vec<Arc<NavGrid>> {
    for object in &mut scene.objects {
        let id = object.id.clone();
        edit(&id, object);
    }
    let mut game = Game::new(&scene);
    game.to(2);
    ground(&game.runtime)
}

/// The wall leaves on tick 10. Scripts read the old ground up to tick 13
/// and the new from tick 14, whatever the worker does, and hear of it once.
#[test]
fn new_ground_takes_effect_a_fixed_number_of_ticks_after_the_change() {
    let mut scene = level();
    stagehand(
        &mut scene,
        r#"local path = host.nav.path({0, 0, -5}, {0, 0, 5})
        host.log(string.format("%d %s %.0f", tick, host.nav.up_to_date(), path.length))
        if tick == 10 then put(host, "wall", 0, -9, 0) end"#,
        r#"host.log(tick .. " heard")"#,
    );
    let logs = at_every_pace(|| Game::new(&scene).to(20));
    let expected: Vec<String> = (1..=20)
        .flat_map(|tick| {
            let old = tick < 14;
            let known = !(11..14).contains(&tick);
            let heard = (tick == 14).then(|| "14 heard".to_owned());
            let length = if old { 17 } else { 10 };
            heard
                .into_iter()
                .chain([format!("{tick} {known} {length}")])
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(logs, expected);
}

/// The Walkable Ground lines of a running game are those of the ground its
/// agents walk on, so they follow too.
#[test]
fn the_walkable_ground_view_follows_in_play() {
    let mut scene = level();
    stagehand(
        &mut scene,
        r#"host.nav.reachable({0, 0, -5}, {0, 0, 5})
        if tick == 10 then put(host, "wall", 0, -9, 0) end"#,
        "",
    );
    let mut game = Game::new(&scene);
    let shown = |game: &mut Game| {
        game.runtime.configure_physics_debug(1);
        game.to(game.runtime.tick() + 1);
        let snapshot = game.runtime.physics_debug().unwrap();
        assert!(!snapshot.truncated);
        let across = |edge: &&[[f64; 3]; 2]| {
            edge.iter()
                .all(|point| point[0].abs() < 5.0 && point[1] > -1.0 && point[2].abs() < 1.0)
        };
        snapshot.walkable.iter().filter(across).count()
    };
    game.to(5);
    assert!(shown(&mut game) > 40, "lines along the wall");
    game.to(13);
    assert_eq!(shown(&mut game), 0, "no lines where it stood");
}

/// Everything at once for ten seconds: walls that move, crates that spawn,
/// an obstacle, an area and a link that change, and agents that cross it
/// all. A game with slow workers is the game with fast ones.
#[test]
fn a_busy_level_is_the_same_game_however_slow_the_worker_is() {
    let mut scene = level();
    let mut spare = box_object("crate", [0.0, -5.0, 0.0], [0.4; 3], None);
    spare.components.truncate(2);
    scene.objects.push(spare);
    part(
        &mut scene,
        "mud",
        [-4.0, 0.0, -4.0],
        Component::NavArea(NavArea {
            cost: 4.0,
            size: [3.0; 3],
            ..NavArea::default()
        }),
    );
    part(
        &mut scene,
        "cart",
        [4.0, 0.5, -4.0],
        Component::NavObstacle(NavObstacle::default()),
    );
    part(
        &mut scene,
        "ladder",
        [0.0; 3],
        Component::NavLink(NavLink {
            start: [-1.0, 0.0, -1.5],
            end: [-1.0, 0.0, 1.5],
            bidirectional: true,
            arc_height: 1.0,
        }),
    );
    for index in 0..6 {
        let lane = index as f32 * 2.0 - 5.0;
        let object = agent(
            &mut scene,
            &format!("walker-{index}"),
            [lane, 0.5, -8.0],
            &format!(
                "return {{ on_update = function(_, _, _, host)
                    local nav = host.self:component('NavAgent')
                    if nav.status ~= 'moving' then
                        local far = host.self.transform.translation[3] < 0
                        nav:set_destination({{{lane}, 0, far and 8 or -8}})
                    end
                end }}"
            ),
        );
        scene.objects.push(object);
    }
    stagehand(
        &mut scene,
        r#"if tick % 50 == 0 then
            local down = tick % 100 == 0
            put(host, "wall", 0, down and 1.5 or -9, math.sin(tick) * 2)
        end
        if tick % 70 == 35 then
            host.spawn(host.find("crate"), {translation = {math.sin(tick) * 7, 0.4, math.cos(tick) * 7},
                rotation = {0, tick, 0}, scale = {1, 1, 2}})
        end
        put(host, "cart", 4, 0.5, math.sin(tick / 40) * 6)
        if tick % 90 == 0 then
            host.find("mud"):component("NavArea"):set_blocked(tick % 180 == 0)
        end
        if tick == 210 then put(host, "ladder", 2, 0, 0) end
        host.log(tostring(host.nav.up_to_date()))"#,
        r#"host.log(tick .. " heard")"#,
    );
    let (logs, places) = at_every_pace(|| {
        let mut game = Game::new(&scene);
        let mut logs = Vec::new();
        let mut places = Vec::new();
        for tick in 1..=600 {
            logs.extend(game.to(tick));
            places.extend((0..6).map(|index| game.at(&format!("walker-{index}"))));
        }
        (logs, places)
    });
    let count = |what: &str| logs.iter().filter(|log| log.ends_with(what)).count();
    assert!(
        count("heard") > 60 && count("false") > 40 && count("true") > 100,
        "{logs:?}"
    );
    let crossed = places
        .windows(7)
        .filter(|two| two[0][2] < 0.0 && two[6][2] >= 0.0);
    assert!(crossed.count() >= 6);
}

/// The game's clock stops in the middle of an update for a time, and the
/// ground takes effect the same number of ticks of play later.
#[test]
fn a_paused_game_does_not_get_new_ground() {
    let scene = |pause: &str| {
        let mut scene = level();
        stagehand(
            &mut scene,
            &format!(
                r#"if tick == 10 then put(host, "wall", 0, -9, 0) end
                {pause}
                host.nav.reachable({{0, 0, -5}}, {{0, 0, 5}})"#
            ),
            r#"host.log(tick .. " heard")"#,
        );
        scene
    };
    let paused = scene(
        r#"if tick == 11 then
            host.set_time_scale(0)
            host.start_coroutine(function()
                host.wait_unscaled(0.5)
                host.set_time_scale(1)
            end)
        end"#,
    );
    let heard = at_every_pace(|| {
        let mut game = Game::new(&paused);
        let mut logs = game.to(12);
        assert_eq!(game.runtime.time_scale(), 0.0);
        let before = ground(&game.runtime);
        logs.extend(game.to(30));
        assert_eq!(game.runtime.time_scale(), 0.0);
        assert!(Arc::ptr_eq(&before[0], &ground(&game.runtime)[0]));
        logs.extend(game.to(80));
        assert_eq!(game.runtime.time_scale(), 1.0);
        assert!(ground(&game.runtime)[0].ground(0.0, 0.0) == Some(0.0));
        logs
    });
    let still = Game::new(&scene("")).to(80);
    assert_eq!(still, ["14 heard"]);
    // Tick 11 found the change. The clock stood from 12 on, and tick 14's
    // place is taken by the third tick after it went on.
    let [heard] = &heard[..] else {
        panic!("{heard:?}");
    };
    let at: u64 = heard.split(' ').next().unwrap().parse().unwrap();
    let resumed = {
        let mut game = Game::new(&paused);
        game.to(12);
        while game.runtime.time_scale() == 0.0 {
            game.to(game.runtime.tick() + 1);
        }
        game.runtime.tick()
    };
    assert_eq!(at, resumed + 3);
}

/// A save in the middle of an update holds where things are, not the
/// ground, and a restore moves them: the ground follows as after any move,
/// also when the restore itself comes in the middle of an update.
#[test]
fn a_save_and_a_restore_in_the_middle_of_an_update_end_on_the_right_ground() {
    let mut scene = level();
    for object in &mut scene.objects {
        if object.id == "wall" {
            object.tags = vec!["level".into()];
        }
    }
    walker(&mut scene, "walker", [0.0, 0.5, -8.0], [0.0, 0.0, 8.0]);
    stagehand(
        &mut scene,
        r#"if tick == 10 then put(host, "wall", 0, 1.5, 3) end
        if tick == 12 then host.save.objects("mid", "level") end
        if tick == 60 then put(host, "wall", 3, 1.5, -6) end
        if tick == 100 then host.save.restore("mid") end
        if tick == 160 then put(host, "wall", 3, 1.5, -6) end
        if tick == 162 then host.save.restore("mid") end
        if tick == 200 then put(host, "wall", 0, 1.5, 0) end"#,
        r#"host.log(tick .. " heard")"#,
    );
    let placed = |x: f32, z: f32| {
        made(scene.clone(), |id, object| {
            if id == "wall" {
                object.transform.translation = [x, 1.5, z];
            }
        })
    };
    let (saved, away) = (placed(0.0, 3.0), placed(3.0, -6.0));
    let store = tempfile::tempdir().unwrap();
    let folder = store.path().canonicalize().unwrap();
    let (logs, places) = at_every_pace(|| {
        let store = SaveStore::for_game(&folder, "Ground").unwrap();
        let session = SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let runtime = engine
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        let mut game = Game { engine, runtime };
        let (mut logs, mut places) = (Vec::new(), Vec::new());
        for (tick, expected) in [(50, &saved), (90, &away), (150, &saved), (190, &saved)] {
            while game.runtime.tick() < tick {
                logs.extend(game.to(game.runtime.tick() + 1));
                places.push(game.at("walker"));
            }
            let now = ground(&game.runtime);
            assert!(now[0].same_ground(&expected[0]), "tick {tick}");
        }
        (logs, places)
    });
    assert_eq!(places.len(), 190);
    // Once for each move. The move at 160 and the restore after it are two.
    assert_eq!(logs.len(), 5, "{logs:?}");
}

/// A saved Play Check of a level that changes gives the same report on
/// every replay, with a fast worker and a slow one.
#[test]
fn a_play_check_replays_the_same_while_the_ground_changes() {
    use crate::play_check::{self, *};
    use rot_scene::StateValue;
    let mut scene = level();
    walker(&mut scene, "walker", [0.0, 0.5, -5.0], [0.0, 0.0, 5.0]);
    stagehand(
        &mut scene,
        r#"if tick % 40 == 20 then
            put(host, "wall", 0, tick % 80 == 20 and -9 or 1.5, 0)
        end"#,
        "",
    );
    // The tick of the check, in whole nanoseconds.
    let limits = Limits {
        fixed_dt: std::time::Duration::from_nanos(16_666_667).as_secs_f64(),
        ..Limits::default()
    };
    let mut engine = Engine::new(limits).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let mut game = Game { engine, runtime };
    game.to(200);
    let end = game.at("walker");
    let identity =
        CheckIdentity::for_saved_scene("a".repeat(64), &scene.actions, "b".repeat(64), 16_666_667)
            .unwrap();
    let case = PlayCheck {
        format: play_check::FORMAT.into(),
        version: play_check::VERSION,
        name: "A wall that comes and goes".into(),
        identity: identity.clone(),
        frames: vec![Default::default(); 200],
        expectations: vec![Expectation {
            select: Selection::Translation {
                object_id: "walker".into(),
            },
            comparison: Comparison::Equals {
                expected: StateValue::Vec3(end.map(f64::from)),
                tolerance: Some(0.0),
            },
        }],
        scene_load: None,
    };
    let report = at_every_pace(|| {
        let report = play_check::run_component(
            &scene,
            &case,
            identity.clone(),
            &Default::default(),
            Default::default(),
        );
        assert_eq!(report.status, Status::Passed, "{report:?}");
        serde_json::to_value(&report).unwrap()
    });
    assert!(report.is_object());
}

/// A door that shuts an agent in stops it, and one that opens lets it go
/// on. One that comes down on an agent does not hold it.
#[test]
fn a_door_that_closes_on_an_agent() {
    // The room round (7, 7) with its west wall away until tick 5.
    let mut scene = level();
    for object in &mut scene.objects {
        if object.id == "room-west" {
            object.transform.translation[1] = -9.0;
        }
    }
    walker(&mut scene, "walker", [7.0, 0.5, 7.0], [-7.0, 0.0, 7.0]);
    stagehand(
        &mut scene,
        r#"if tick == 5 then put(host, "room-west", 5.25, 1.5, 7) end
        if tick == 100 then put(host, "room-west", 5.25, -9, 7) end"#,
        "",
    );
    at_every_pace(|| {
        let mut game = Game::new(&scene);
        game.to(4);
        assert_eq!(status(&game.runtime, "walker"), NavStatus::Moving);
        game.to(8);
        assert_eq!(status(&game.runtime, "walker"), NavStatus::Unreachable);
        let held = game.at("walker");
        game.to(102);
        assert_eq!(game.at("walker"), held, "it waits");
        game.to(103);
        assert_eq!(status(&game.runtime, "walker"), NavStatus::Moving);
        game.to(400);
        assert_eq!(status(&game.runtime, "walker"), NavStatus::Arrived);
        held
    });
    // A wall comes down where an agent walks.
    let mut scene = level();
    for object in &mut scene.objects {
        if object.id == "wall" {
            object.transform.translation[1] = -9.0;
        }
    }
    walker(&mut scene, "walker", [0.0, 0.5, -3.0], [0.0, 0.0, 5.0]);
    stagehand(
        &mut scene,
        r#"if host.find("walker").transform.translation[3] > 0 and not done then
            done = true
            put(host, "wall", 0, 1.5, 0)
        end"#,
        "",
    );
    at_every_pace(|| {
        let mut game = Game::new(&scene);
        let mut places = Vec::new();
        for tick in 1..=400 {
            game.to(tick);
            places.push(game.at("walker"));
        }
        assert_eq!(status(&game.runtime, "walker"), NavStatus::Arrived);
        // It steps out of the wall and stays on the floor.
        assert!(places.iter().all(|at| (at[1] - 0.5).abs() < 1e-4));
        places
    });
}

/// Two banks 12 units apart with a plank between them.
fn plank() -> ComponentScene {
    let mut scene = base_scene();
    for (id, x, half) in [("west", -9.0, 3.0), ("plank", 0.0, 6.0), ("east", 9.0, 3.0)] {
        scene
            .objects
            .push(box_object(id, [x, -0.5, 0.0], [half, 0.5, 3.0], None));
    }
    scene
}

/// The floor under an agent goes: it stops where it is and does not walk
/// on air. When the floor is back it goes on by itself. On a floor that is
/// lowered or raised a little it rides along.
#[test]
fn a_floor_taken_away_under_an_agent() {
    let mut scene = plank();
    walker(&mut scene, "walker", [-8.0, 0.5, 0.0], [8.0, 0.0, 0.0]);
    stagehand(
        &mut scene,
        r#"if tick == 150 then put(host, "plank", 0, -40, 0) end
        -- Asked again, there still is no floor at its feet, only one far below.
        if tick == 200 then
            host.find("walker"):component("NavAgent"):set_destination({8, 0, 0})
        end
        if tick == 250 then put(host, "plank", 0, -0.5, 0) end"#,
        "",
    );
    at_every_pace(|| {
        let mut game = Game::new(&scene);
        game.to(152);
        assert_eq!(status(&game.runtime, "walker"), NavStatus::Moving);
        game.to(153);
        assert_eq!(status(&game.runtime, "walker"), NavStatus::Unreachable);
        let held = game.at("walker");
        assert!(held[0].abs() < 3.0, "{held:?}");
        game.to(252);
        assert_eq!(game.at("walker"), held);
        game.to(500);
        assert_eq!(status(&game.runtime, "walker"), NavStatus::Arrived);
        held
    });
    let mut scene = plank();
    walker(&mut scene, "walker", [-8.0, 0.5, 0.0], [8.0, 0.0, 0.0]);
    stagehand(
        &mut scene,
        r#"if tick == 150 then put(host, "plank", 0, -0.7, 0) end"#,
        "",
    );
    let mut game = Game::new(&scene);
    game.to(152);
    assert_eq!(game.at("walker")[1], 0.5);
    game.to(160);
    assert!((game.at("walker")[1] - 0.3).abs() < 1e-4);
    game.to(400);
    assert_eq!(status(&game.runtime, "walker"), NavStatus::Arrived);
    assert!((game.at("walker")[1] - 0.5).abs() < 1e-4);
}

/// The ground at the far end of a link goes while an agent is on its way
/// to it, and while it is crossing.
#[test]
fn a_link_whose_end_loses_its_ground() {
    let mut scene = base_scene();
    for (id, x) in [("west", -4.0), ("east", 4.0)] {
        scene
            .objects
            .push(box_object(id, [x, -0.5, 0.0], [3.0, 0.5, 3.0], None));
    }
    part(
        &mut scene,
        "jump",
        [0.0; 3],
        Component::NavLink(NavLink {
            start: [-2.0, 0.0, 0.0],
            end: [2.0, 0.0, 0.0],
            bidirectional: false,
            arc_height: 1.0,
        }),
    );
    walker(&mut scene, "walker", [-6.0, 0.5, 0.0], [6.0, 0.0, 0.0]);
    // Before it takes off (tick 69), and then in the middle of the arc.
    for (gone, stops_at) in [(30, -5.0..-2.0), (90, 2.0..2.01)] {
        let mut scene = scene.clone();
        stagehand(
            &mut scene,
            &format!(
                r#"if tick == {gone} then put(host, "east", 4, -40, 0) end
                if tick == 200 then put(host, "east", 4, -0.5, 0) end"#
            ),
            "",
        );
        at_every_pace(|| {
            let mut game = Game::new(&scene);
            game.to(190);
            assert_eq!(status(&game.runtime, "walker"), NavStatus::Unreachable);
            let held = game.at("walker");
            assert!(stops_at.contains(&held[0]), "{held:?}");
            game.to(500);
            assert_eq!(status(&game.runtime, "walker"), NavStatus::Arrived);
            held
        });
    }
}

/// A script moves a link to where its ends have ground, and an agent that
/// found no way takes it.
#[test]
fn a_link_a_script_moves_binds_where_it_is() {
    let mut scene = base_scene();
    for (id, x) in [("west", -4.0), ("east", 4.0)] {
        scene
            .objects
            .push(box_object(id, [x, -0.5, 0.0], [3.0, 0.5, 3.0], None));
    }
    part(
        &mut scene,
        "jump",
        [0.0, 0.0, 9.0],
        Component::NavLink(NavLink {
            start: [-2.0, 0.0, 0.0],
            end: [2.0, 0.0, 0.0],
            bidirectional: false,
            arc_height: 1.0,
        }),
    );
    walker(&mut scene, "walker", [-6.0, 0.5, 0.0], [6.0, 0.0, 0.0]);
    stagehand(
        &mut scene,
        r#"if tick == 20 then put(host, "jump", 0, 0, 1) end"#,
        r#"host.log(tick .. " heard")"#,
    );
    let mut game = Game::new(&scene);
    game.to(19);
    assert_eq!(status(&game.runtime, "walker"), NavStatus::Unreachable);
    // Links are put on ground that is there: no worker, no wait.
    assert_eq!(game.to(400), ["21 heard"]);
    assert_eq!(status(&game.runtime, "walker"), NavStatus::Arrived);
}

/// A Blocked area, a costly one and an obstacle over the wall that leaves,
/// all of them changing while the update is on its way, and one agent size
/// first asked for then: in the end the ground is that of a level made so.
#[test]
fn areas_and_obstacles_that_change_over_changed_cells() {
    let mut scene = level();
    let area = |cost: f32| {
        Component::NavArea(NavArea {
            size: [2.0; 3],
            cost,
            ..NavArea::default()
        })
    };
    part(&mut scene, "mud", [-3.0, 0.0, 0.0], area(4.0));
    part(&mut scene, "pit", [3.0, 0.0, 0.0], area(1.0));
    part(
        &mut scene,
        "cart",
        [0.0, 0.5, -2.0],
        Component::NavObstacle(NavObstacle::default()),
    );
    stagehand(
        &mut scene,
        r#"host.nav.reachable({-9, 0, -9}, {9, 0, 9})
        if tick >= 12 then
            host.nav.reachable({-9, 0, -9}, {9, 0, 9}, {radius = 0.8})
        end
        if tick == 10 then put(host, "wall", 0, -9, 0) end
        if tick == 11 then host.find("pit"):component("NavArea"):set_blocked(true) end
        if tick == 12 then
            put(host, "cart", 0, 0.5, 0)
            host.find("mud"):component("NavArea"):set_cost(2)
        end"#,
        "",
    );
    let whole = {
        let mut scene = scene.clone();
        scene.objects.pop();
        stagehand(
            &mut scene,
            r#"host.nav.reachable({-9, 0, -9}, {9, 0, 9})
            host.nav.reachable({-9, 0, -9}, {9, 0, 9}, {radius = 0.8})"#,
            "",
        );
        made(scene, |id, object| {
            match (id, &mut object.components[0].kind) {
                ("wall", _) => object.transform.translation[1] = -9.0,
                ("pit", Component::NavArea(area)) => area.blocked = true,
                ("mud", Component::NavArea(area)) => area.cost = 2.0,
                ("cart", _) => object.transform.translation = [0.0, 0.5, 0.0],
                _ => {}
            }
        })
    };
    at_every_pace(|| {
        let mut game = Game::new(&scene);
        game.to(9);
        assert!(!ground(&game.runtime)[0].same_ground(&whole[0]));
        game.to(20);
        let now = ground(&game.runtime);
        assert_eq!((now.len(), whole.len()), (2, 2));
        assert!(now
            .iter()
            .zip(&whole)
            .all(|(now, whole)| now.same_ground(whole)));
        assert!(now[0].ground(3.0, 0.0).is_none() && now[0].ground(0.0, 0.0).is_none());
    });
}

/// Sixteen agent sizes, the most queries can ask for, all follow.
#[test]
fn sixteen_agent_sizes_follow() {
    let mut scene = level();
    stagehand(
        &mut scene,
        r#"for size = 1, 16 do
            host.nav.reachable({-9, 0, -9}, {9, 0, 9}, {radius = size * 0.1})
        end
        if tick == 10 then put(host, "wall", 2, 1.5, 3) end"#,
        "",
    );
    let whole = made(scene.clone(), |id, object| {
        if id == "wall" {
            object.transform.translation = [2.0, 1.5, 3.0];
        }
    });
    at_every_pace(|| {
        let mut game = Game::new(&scene);
        game.to(10);
        assert!(!ground(&game.runtime)[3].same_ground(&whole[3]));
        game.to(50);
        let now = ground(&game.runtime);
        assert_eq!((now.len(), whole.len()), (16, 16));
        for (size, (now, whole)) in now.iter().zip(&whole).enumerate() {
            assert!(now.same_ground(whole), "size {size}");
        }
    });
}

/// Of three agents one had its way blocked, one can take a shorter way and
/// one walks elsewhere: only the first two look for a way again.
#[test]
fn only_agents_whose_way_changed_plan_again() {
    let mut scene = level();
    // Blocked: a crate comes to stand on its line at z -8.
    walker(&mut scene, "blocked", [-8.0, 0.5, -8.0], [8.0, 0.0, -8.0]);
    // Round the wall, which leaves.
    walker(&mut scene, "round", [0.0, 0.5, -5.0], [0.0, 0.0, 5.0]);
    // Along x -9, past nothing.
    walker(&mut scene, "elsewhere", [-9.0, 0.5, -4.0], [-9.0, 0.0, 9.0]);
    scene
        .objects
        .push(box_object("crate", [4.0, -9.0, -8.0], [0.7; 3], None));
    stagehand(
        &mut scene,
        r#"if tick == 10 then
            put(host, "wall", 0, -9, 0)
            put(host, "crate", 4, 0.7, -8)
        end"#,
        "",
    );
    let mut game = Game::new(&scene);
    game.to(9);
    take_replanned();
    game.to(300);
    assert_eq!(take_replanned(), ["blocked-nav", "round-nav"]);
    for id in ["blocked", "round", "elsewhere"] {
        assert_eq!(status(&game.runtime, id), NavStatus::Arrived, "{id}");
    }
}

/// No script moves anything here: a Timeline slides the wall for half a
/// second and then switches a side of the room off.
#[test]
fn what_a_timeline_moves_and_switches_off_is_followed() {
    let mut scene = level();
    stagehand(&mut scene, "host.nav.reachable({-9, 0, -9}, {9, 0, 9})", "");
    let whole = made(scene.clone(), |id, object| match id {
        "wall" => object.transform.translation = [0.0, 1.5, 3.0],
        "room-east" => object.enabled = false,
        _ => {}
    });
    let key = |time, z| TimelineKey {
        time,
        translation: [0.0, 1.5, z],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        ease: Default::default(),
        curve: None,
    };
    let timeline = Timeline {
        duration: 4.0,
        tracks: vec![TimelineTrack {
            target: "wall".into(),
            keys: vec![key(0.1, 0.0), key(0.6, 3.0)],
        }],
        activations: vec![TimelineActivation {
            target: "room-east".into(),
            start: 0.0,
            end: 0.8,
        }],
        ..Timeline::default()
    };
    part(
        &mut scene,
        "director",
        [0.0, 30.0, 0.0],
        Component::Timeline(timeline),
    );
    at_every_pace(|| {
        let mut game = Game::new(&scene);
        game.to(2);
        assert!(!ground(&game.runtime)[0].same_ground(&whole[0]));
        game.to(100);
        assert!(ground(&game.runtime)[0].same_ground(&whole[0]));
    });
}

/// What `host.nav.up_to_date` promises: it is about fixed colliders, and
/// false for as long as one keeps moving. An obstacle and a link that move
/// do not count, and the ground follows them all the same.
#[test]
fn up_to_date_is_about_colliders_and_waits_for_them_to_rest() {
    let play = |moves: &str| {
        let mut scene = level();
        part(
            &mut scene,
            "cart",
            [4.0, 0.5, -4.0],
            Component::NavObstacle(NavObstacle::default()),
        );
        part(
            &mut scene,
            "jump",
            [0.0; 3],
            Component::NavLink(NavLink {
                start: [-1.0, 0.0, -1.5],
                end: [-1.0, 0.0, 1.5],
                bidirectional: true,
                arc_height: 1.0,
            }),
        );
        stagehand(
            &mut scene,
            &format!(
                r#"host.nav.reachable({{0, 0, -5}}, {{0, 0, 5}})
                if not host.nav.up_to_date() then host.log(tick .. " behind") end
                if tick >= 10 and tick < 60 then {moves} end"#
            ),
            r#"host.log(tick .. " heard")"#,
        );
        let logs = at_every_pace(|| Game::new(&scene).to(100));
        let ticks = |what: &str| -> Vec<u64> {
            logs.iter()
                .filter_map(|log| log.strip_suffix(what)?.trim().parse().ok())
                .collect()
        };
        (ticks("behind"), ticks("heard"))
    };
    let (behind, heard) = play(r#"put(host, "wall", tick * 0.02, 1.5, 0)"#);
    let rested = *behind.last().unwrap();
    assert_eq!(behind, (11..=rested).collect::<Vec<_>>());
    assert!((61..70).contains(&rested), "{rested}");
    // Scripts still hear each time a cell changed: the wall goes one unit.
    assert!(heard.len() >= 5 && heard[0] < 20, "{heard:?}");
    let (behind, heard) = play(
        r#"put(host, "cart", 4, 0.5, tick * 0.1)
        put(host, "jump", tick * 0.02, 0, 0)"#,
    );
    assert!(behind.is_empty(), "{behind:?}");
    assert!(heard.len() >= 49, "{heard:?}");
}

/// Only fixed colliders may take effect later. An obstacle, an area or a
/// link that a script adds, moves, switches or removes on tick 10 is used by
/// everything on tick 11, which is also when scripts hear of it.
#[test]
fn obstacles_areas_and_links_are_used_by_the_next_tick() {
    let mut scene = level();
    part(
        &mut scene,
        "bare",
        [0.0, 0.0, -5.0],
        Component::NavLink(NavLink {
            start: [0.0, 0.0, 0.0],
            end: [0.0, 0.0, 0.1],
            bidirectional: false,
            arc_height: 0.0,
        }),
    );
    scene.objects.last_mut().unwrap().components.clear();
    let block = NavObstacle {
        size: [1.0, 2.0, 4.0],
        ..NavObstacle::default()
    };
    // One of each in the way, and one of each elsewhere.
    for (id, x) in [("cart", 0.0), ("spare-cart", 40.0)] {
        part(
            &mut scene,
            id,
            [x, 0.0, 3.0],
            Component::NavObstacle(block.clone()),
        );
    }
    for (id, x) in [("pit", 0.0), ("spare-pit", 40.0)] {
        let area = NavArea {
            size: [1.0, 2.0, 4.0],
            blocked: true,
            ..NavArea::default()
        };
        part(&mut scene, id, [x, 0.0, -9.0], Component::NavArea(area));
    }
    for (id, x) in [("jump", -3.0), ("spare-jump", 40.0)] {
        let link = NavLink {
            start: [0.0, 0.0, -1.5],
            end: [0.0, 0.0, 1.5],
            bidirectional: true,
            arc_height: 1.0,
        };
        part(&mut scene, id, [x, 0.0, 0.0], Component::NavLink(link));
    }
    let mut late = Vec::new();
    for change in [
        r#"host.find("bare"):add_component("NavObstacle", {size = {1, 2, 4}})"#,
        r#"put(host, "spare-cart", 0, 0, -5)"#,
        r#"host.destroy(host.find("cart"))"#,
        r#"host.find("cart"):set_enabled(false)"#,
        r#"host.find("cart"):remove_component("NavObstacle")"#,
        r#"host.spawn(host.find("spare-pit"), {translation = {0, 0, -5}, rotation = {0, 0, 0}, scale = {1, 1, 1}})"#,
        r#"put(host, "spare-pit", 0, 0, -5)"#,
        r#"host.destroy(host.find("pit"))"#,
        r#"host.find("pit"):component("NavArea"):set_blocked(false)"#,
        r#"host.spawn(host.find("spare-jump"), {translation = {1, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}})"#,
        r#"put(host, "spare-jump", 1, 0, 0)"#,
        r#"host.destroy(host.find("jump"))"#,
        r#"host.find("jump"):set_enabled(false)"#,
    ] {
        let mut scene = scene.clone();
        stagehand(
            &mut scene,
            &format!(
                r#"local long = {{}}
                for index, way in ipairs({{
                    {{{{-9, 0, -5}}, {{9, 0, -5}}}}, {{{{-4, 0, -8}}, {{4, 0, -8}}}},
                    {{{{-4, 0, 3}}, {{4, 0, 3}}}}, {{{{1, 0, -2}}, {{1, 0, 2}}}},
                }}) do
                    long[index] = string.format("%.2f", host.nav.path(way[1], way[2]).length)
                end
                host.log(tick .. " " .. table.concat(long, " "))
                if tick == 10 then {change} end"#
            ),
            r#"host.log(tick .. " heard")"#,
        );
        let logs = Game::new(&scene).to(20);
        let heard: Vec<&str> = logs
            .iter()
            .filter_map(|log| log.strip_suffix(" heard"))
            .collect();
        let ways: Vec<(&str, &str)> = logs
            .iter()
            .filter(|log| !log.ends_with("heard"))
            .map(|log| log.split_once(' ').unwrap())
            .collect();
        let changed: Vec<&str> = ways
            .windows(2)
            .filter(|two| two[0].1 != two[1].1)
            .map(|two| two[1].0)
            .collect();
        if (&heard[..], &changed[..]) != (&["11"][..], &["11"][..]) {
            late.push((
                change,
                heard.join(" "),
                changed.join(" "),
                ways[0].1.to_owned(),
            ));
        }
    }
    assert!(
        late.is_empty(),
        "(change, heard on, ways changed on) {late:#?}"
    );
}

#[path = "navigation_footing_tests.rs"]
mod footing_tests;
