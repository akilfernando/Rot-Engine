//! Navigation Areas in a running scene: routes, changes during Play and
//! Blocked ground.
use rot_scene::navigation::NavArea;

use super::*;
use crate::navigation::NavStatus;
use crate::Runtime;

/// A 20 by 20 floor with its top at height 0.
fn open_floor() -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [10.0, 0.5, 10.0],
        None,
    ));
    scene
}

/// An object holding only a Navigation Area.
fn place_area(scene: &mut ComponentScene, id: &str, at: [f32; 3], area: NavArea, enabled: bool) {
    let mut owner = box_object(id, at, [0.5; 3], None);
    owner.components = vec![ComponentInstance {
        id: format!("{id}-area"),
        enabled,
        kind: Component::NavArea(area),
    }];
    scene.objects.push(owner);
}

fn patch(cost: f32) -> NavArea {
    NavArea {
        size: [4.0, 1.0, 6.0],
        cost,
        ..NavArea::default()
    }
}

const GO_EAST: &str = r#"return {
    on_update = function(_, _, _, host)
        if host.frame() == 1 then
            host.self:component("NavAgent"):set_destination({6, 0, 0})
        end
    end,
}"#;

fn walker(scene: &mut ComponentScene, at: [f32; 3], script: &str) {
    let object = agent(scene, "walker", at, script);
    scene.objects.push(object);
}

fn state(runtime: &Runtime) -> &crate::navigation::NavAgentState {
    &runtime.component_world.as_ref().unwrap().nav.states["walker-nav"]
}

/// Step until the walker stops or `ticks` pass; every pose on the way.
fn walk(scene: &ComponentScene, ticks: usize) -> (Runtime, Vec<[f32; 3]>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut poses = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        poses.push(runtime.object_translation("walker").unwrap());
    }
    (runtime, poses)
}

fn inside_patch(point: &[f32; 3]) -> bool {
    point[0].abs() < 1.8 && point[2].abs() < 2.8
}

#[test]
fn a_walker_goes_round_a_slow_patch_and_through_a_cheap_one() {
    for (cost, around) in [(4.0, true), (1.2, false)] {
        let mut scene = open_floor();
        place_area(&mut scene, "patch", [0.0; 3], patch(cost), true);
        walker(&mut scene, [-6.0, 0.5, 0.0], GO_EAST);
        let (runtime, poses) = walk(&scene, 360);
        assert_eq!(state(&runtime).status, NavStatus::Arrived, "{cost}");
        let end = poses.last().unwrap();
        assert!((end[0] - 6.0).abs() < 0.2 && end[2].abs() < 0.2, "{end:?}");
        assert_eq!(poses.iter().any(inside_patch), !around, "{cost}");
    }
}

/// Existing scenes path as before: a disabled area, or one that costs 1,
/// leaves every pose exactly as without one.
#[test]
fn a_disabled_area_or_one_costing_one_changes_no_pose() {
    let run = |area: Option<(NavArea, bool)>| {
        let mut scene = open_floor();
        scene
            .objects
            .push(box_object("wall", [0.0, 1.5, 0.0], [0.5, 1.5, 3.0], None));
        if let Some((area, enabled)) = area {
            place_area(&mut scene, "patch", [0.0, 0.0, 4.0], area, enabled);
        }
        walker(&mut scene, [-6.0, 0.5, 0.0], GO_EAST);
        walk(&scene, 300).1
    };
    let plain = run(None);
    assert_eq!(run(Some((patch(5.0), false))), plain);
    assert_eq!(run(Some((patch(1.0), true))), plain);
    assert_ne!(run(Some((patch(5.0), true))), plain, "an area that applies");
}

/// A script raises the cost while the walker is on its way: it finds a
/// route round in the same tick. Moving the area onto the route later
/// re-routes it on the next tick.
#[test]
fn changes_during_play_reach_walking_agents() {
    let script = r#"return {
    on_update = function(_, _, _, host)
        local area = host.find("patch"):component("NavArea")
        if host.frame() == 1 then
            assert(area.cost == 1 and area.enabled and not area.blocked)
            host.self:component("NavAgent"):set_destination({6, 0, 0})
        elseif host.frame() == 20 then
            area:set_cost(6)
            assert(area.cost == 6, "a staged change reads back")
        end
    end,
}"#;
    let mut scene = open_floor();
    place_area(&mut scene, "patch", [0.0; 3], patch(1.0), true);
    walker(&mut scene, [-6.0, 0.5, 0.0], script);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let widest = |runtime: &Runtime| {
        state(runtime)
            .path
            .iter()
            .map(|point| point[2].abs())
            .fold(0.0, f64::max)
    };
    for _ in 0..19 {
        engine.step(&mut runtime).unwrap();
    }
    assert!(widest(&runtime) < 0.5, "straight through at cost 1");
    engine.step(&mut runtime).unwrap();
    assert!(
        widest(&runtime) > 2.9,
        "round the patch in the tick it changed"
    );
    let mut poses = Vec::new();
    for _ in 0..300 {
        engine.step(&mut runtime).unwrap();
        poses.push(runtime.object_translation("walker").unwrap());
    }
    assert!(!poses.iter().any(inside_patch));
    assert_eq!(state(&runtime).status, NavStatus::Arrived);

    // Moving an area: it starts beside the route and moves onto it.
    let script = r#"return {
    on_update = function(_, _, _, host)
        if host.frame() == 1 then
            host.self:component("NavAgent"):set_destination({6, 0, 0})
        elseif host.frame() == 20 then
            local patch = host.find("patch")
            local pose = patch.transform
            pose.translation = {0, 0, 0}
            patch:set_transform(pose)
        end
    end,
}"#;
    let mut scene = open_floor();
    place_area(&mut scene, "patch", [0.0, 0.0, 8.0], patch(6.0), true);
    walker(&mut scene, [-6.0, 0.5, 0.0], script);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..20 {
        engine.step(&mut runtime).unwrap();
    }
    assert!(
        widest(&runtime) < 0.5,
        "the move commits at the end of tick 20"
    );
    engine.step(&mut runtime).unwrap();
    assert!(widest(&runtime) > 2.9, "the next tick routes round it");
}

#[test]
fn blocked_ground_is_walked_out_of_or_reported_unreachable() {
    let blocked = |size: f32| NavArea {
        size: [size, 1.0, size],
        blocked: true,
        ..NavArea::default()
    };
    // Standing inside a small Blocked area: the walker steps out to the
    // nearest ground within 2 units and goes on.
    let mut scene = open_floor();
    place_area(&mut scene, "hole", [0.0; 3], blocked(2.0), true);
    walker(&mut scene, [0.0, 0.5, 0.0], GO_EAST);
    let (runtime, poses) = walk(&scene, 240);
    assert_eq!(state(&runtime).status, NavStatus::Arrived);
    assert!((poses.last().unwrap()[0] - 6.0).abs() < 0.2);

    // Deep inside a large one: no ground within 2 units, so it reports
    // unreachable and stays where it is.
    let mut scene = open_floor();
    place_area(&mut scene, "hole", [0.0; 3], blocked(9.0), true);
    walker(&mut scene, [0.0, 0.5, 0.0], GO_EAST);
    let (runtime, poses) = walk(&scene, 60);
    assert_eq!(state(&runtime).status, NavStatus::Unreachable);
    assert!(poses.iter().all(|pose| *pose == [0.0, 0.5, 0.0]));

    // A destination inside a large Blocked area is unreachable; inside a
    // small one, the walker stops at its edge.
    for (size, reached) in [(9.0, false), (2.0, true)] {
        let mut scene = open_floor();
        place_area(&mut scene, "hole", [6.0, 0.0, 0.0], blocked(size), true);
        walker(&mut scene, [-7.0, 0.5, 0.0], GO_EAST);
        let (runtime, poses) = walk(&scene, 300);
        let end = poses.last().unwrap();
        if reached {
            assert_eq!(state(&runtime).status, NavStatus::Arrived);
            // The box's half size 1 plus the radius 0.4, on whichever side
            // is nearest.
            let off = (end[0] - 6.0).hypot(end[2]);
            assert!((1.2..1.8).contains(&off), "{end:?}");
        } else {
            assert_eq!(state(&runtime).status, NavStatus::Unreachable);
            assert_eq!(*end, [-7.0, 0.5, 0.0]);
        }
    }
}

#[test]
fn area_paths_repeat_exactly_and_queries_see_areas() {
    let script = r#"return {
    on_update = function(_, _, _, host)
        if host.frame() == 1 then
            local path = host.nav.path({-6, 0, 0}, {6, 0, 0})
            host.log(path.status .. " " .. string.format("%.4f", path.length))
            host.self:component("NavAgent"):set_destination({6, 0, 0})
        end
    end,
}"#;
    let mut scene = open_floor();
    place_area(&mut scene, "patch", [0.0; 3], patch(4.0), true);
    walker(&mut scene, [-6.0, 0.5, 0.0], script);
    let run = || {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        let log = runtime.script_logs()[0].message.clone();
        let mut poses = Vec::new();
        for _ in 0..300 {
            engine.step(&mut runtime).unwrap();
            poses.push(runtime.object_translation("walker").unwrap());
        }
        (log, poses)
    };
    let (log, first) = run();
    assert_eq!(run(), (log.clone(), first), "a second run is identical");
    // The query goes round the patch too: longer than the straight 12.
    let length: f64 = log.split(' ').nth(1).unwrap().parse().unwrap();
    assert!(log.starts_with("complete") && length > 13.0, "{log}");
}

#[test]
fn the_nav_area_handle_refuses_a_cost_out_of_range() {
    let script = r#"return {
    on_update = function(_, _, _, host)
        host.find("patch"):component("NavArea"):set_cost(0.05)
    end,
}"#;
    let mut scene = open_floor();
    place_area(&mut scene, "patch", [0.0; 3], patch(1.0), true);
    walker(&mut scene, [-6.0, 0.5, 0.0], script);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error
            .message
            .contains("NavArea:set_cost requires a number from 0.1"),
        "{}",
        error.message
    );
}

/// Navigation Paths reads the walker's way ahead and the areas, only when
/// Physics Debug asks, and changes nothing the game sees.
#[test]
fn physics_debug_carries_paths_and_areas_without_changing_play() {
    let mut scene = open_floor();
    place_area(&mut scene, "patch", [0.0; 3], patch(4.0), true);
    walker(&mut scene, [-6.0, 0.5, 0.0], GO_EAST);
    let run = |debug: bool| {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        if debug {
            runtime.configure_physics_debug(1);
        }
        let mut poses = Vec::new();
        for _ in 0..3 {
            engine.step(&mut runtime).unwrap();
            poses.push(runtime.object_translation("walker").unwrap());
        }
        (runtime, poses)
    };
    let (plain, plain_poses) = run(false);
    assert!(plain.physics_debug().is_none());
    let (runtime, poses) = run(true);
    assert_eq!(poses, plain_poses);
    let sample = runtime.physics_debug().unwrap();
    let [path] = sample.nav_paths.as_slice() else {
        panic!("{:?}", sample.nav_paths);
    };
    assert_eq!((path.object.as_str(), path.status), ("walker", "moving"));
    assert_eq!(path.destination, Some([6.0, 0.0, 0.0]));
    let here = poses.last().unwrap().map(f64::from);
    assert_eq!(path.points[0], here);
    assert_eq!(path.points.last(), state(&runtime).path.last());
    assert!(
        path.points.iter().any(|point| point[2].abs() > 2.9),
        "round the patch"
    );
    let [area] = sample.nav_areas.as_slice() else {
        panic!("{:?}", sample.nav_areas);
    };
    assert_eq!(
        (area.object.as_str(), area.cost, area.blocked),
        ("patch", 4.0, false)
    );
    assert_eq!(area.corners[0], [-2.0, -0.5, -3.0]);
}
