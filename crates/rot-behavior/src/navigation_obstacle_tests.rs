//! Navigation Obstacles in a running scene: routes round them, moves and
//! switches during Play, and which agents find a new route.
use rot_scene::navigation::{NavObstacle, ObstacleShape};

use super::*;
use crate::navigation::{take_replanned, NavStatus};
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

/// A gate 1 wide and 6 long across the walker's line at X 0.
fn gate() -> NavObstacle {
    NavObstacle {
        size: [1.0, 2.0, 6.0],
        center: [0.0, 1.0, 0.0],
        ..NavObstacle::default()
    }
}

/// An object holding only a Navigation Obstacle.
fn place(scene: &mut ComponentScene, id: &str, at: [f32; 3], obstacle: NavObstacle) {
    let mut owner = box_object(id, at, [0.5; 3], None);
    owner.components = vec![ComponentInstance {
        id: format!("{id}-obstacle"),
        enabled: true,
        kind: Component::NavObstacle(obstacle),
    }];
    scene.objects.push(owner);
}

/// A walker at (-6, 0) that heads for (6, 0) on its first update and then
/// runs `then` each update with `gate` bound to the gate object.
fn walker_script(then: &str) -> String {
    format!(
        r#"return {{
    on_update = function(_, _, _, host)
        local frame = host.frame()
        if frame == 1 then
            host.self:component("NavAgent"):set_destination({{6, 0, 0}})
        end
        local gate = host.find("gate")
        local function move(x, z)
            local pose = gate.transform
            pose.translation = {{x, 0, z}}
            gate:set_transform(pose)
        end
        {then}
    end,
}}"#
    )
}

fn walker(scene: &mut ComponentScene, script: &str) {
    let object = agent(scene, "walker", [-6.0, 0.5, 0.0], script);
    scene.objects.push(object);
}

/// A second agent far from the gate, walking its own line at Z -8.
const BYSTANDER: &str = r#"return {
    on_update = function(_, _, _, host)
        if host.frame() == 1 then
            host.self:component("NavAgent"):set_destination({6, 0, -8})
        end
    end,
}"#;

fn world(runtime: &Runtime) -> &crate::component_runtime::ComponentWorld {
    runtime.component_world.as_ref().unwrap()
}

fn state<'a>(runtime: &'a Runtime, id: &str) -> &'a crate::navigation::NavAgentState {
    &world(runtime).nav.states[id]
}

/// How far from the walker's straight line its way ahead strays.
fn widest(runtime: &Runtime) -> f64 {
    state(runtime, "walker-nav")
        .path
        .iter()
        .map(|point| point[2].abs())
        .fold(0.0, f64::max)
}

fn run(scene: &ComponentScene, ticks: usize) -> (Runtime, Vec<[f32; 3]>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut poses = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        poses.push(runtime.object_translation("walker").unwrap());
    }
    (runtime, poses)
}

fn crosses_gate(pose: &[f32; 3]) -> bool {
    pose[0].abs() < 0.9 && pose[2].abs() < 3.4
}

/// Nearer the gate at the origin than an agent's radius, less the
/// diagonal of half a cell for the grid's steps.
fn near_gate(pose: &[f32; 3]) -> bool {
    let (dx, dz) = (
        (pose[0].abs() - 0.5).max(0.0),
        (pose[2].abs() - 3.0).max(0.0),
    );
    dx.hypot(dz) < 0.25
}

#[test]
fn a_walker_goes_round_a_box_and_a_cylinder() {
    let cylinder = NavObstacle {
        shape: ObstacleShape::Cylinder,
        radius: 2.0,
        height: 2.0,
        center: [0.0, 1.0, 0.0],
        ..NavObstacle::default()
    };
    for (obstacle, inside) in [
        (gate(), near_gate as fn(&[f32; 3]) -> bool),
        (cylinder, |pose: &[f32; 3]| pose[0].hypot(pose[2]) < 2.25),
    ] {
        let mut scene = open_floor();
        place(&mut scene, "gate", [0.0; 3], obstacle);
        walker(&mut scene, &walker_script(""));
        let (runtime, poses) = run(&scene, 360);
        assert_eq!(state(&runtime, "walker-nav").status, NavStatus::Arrived);
        let end = poses.last().unwrap();
        assert!((end[0] - 6.0).abs() < 0.2 && end[2].abs() < 0.2, "{end:?}");
        assert!(!poses.iter().any(inside), "{poses:?}");
        assert!(poses.iter().any(|pose| pose[2].abs() > 1.5), "went round");
    }
    // Turned off in the scene, it changes no pose.
    let mut scene = open_floor();
    walker(&mut scene, &walker_script(""));
    let mut plain = scene.clone();
    plain
        .objects
        .push(box_object("gate", [0.0, 0.0, 9.0], [0.5; 3], None));
    plain.objects.last_mut().unwrap().components.clear();
    place(&mut scene, "gate", [0.0; 3], gate());
    scene.objects.last_mut().unwrap().components[0].enabled = false;
    assert_eq!(run(&scene, 240).1, run(&plain, 240).1);
}

/// The gate slides onto the walker's line at tick 20 and is turned off at
/// tick 40. The move reaches the route on the next tick, the switch in its
/// own; the bystander,
/// whose line neither touches, is never re-planned and walks exactly as
/// without the gate.
#[test]
fn a_gate_moved_onto_the_route_reroutes_and_turned_off_restores_it() {
    let script = walker_script(
        r#"if frame == 20 then
            move(0, 0)
        elseif frame == 40 then
            gate:component("NavObstacle"):set_enabled(false)
            assert(not gate:component("NavObstacle").enabled, "a staged change reads back")
        end"#,
    );
    let mut scene = open_floor();
    place(&mut scene, "gate", [0.0, 0.0, 8.5], gate());
    walker(&mut scene, &script);
    let bystander = agent(&mut scene, "bystander", [-6.0, 0.5, -8.0], BYSTANDER);
    scene.objects.push(bystander);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut bystander_poses = Vec::new();
    let mut step = |runtime: &mut Runtime| {
        engine.step(runtime).unwrap();
        bystander_poses.push(runtime.object_translation("bystander").unwrap());
    };
    for _ in 0..20 {
        step(&mut runtime);
    }
    take_replanned();
    assert!(
        widest(&runtime) < 0.5,
        "the move commits at the end of tick 20"
    );
    step(&mut runtime);
    assert!(widest(&runtime) > 3.0, "the next tick goes round the gate");
    assert_eq!(take_replanned(), ["walker-nav"]);
    for _ in 0..18 {
        step(&mut runtime);
    }
    assert!(widest(&runtime) > 3.0);
    // A script's switch reaches the ground in its own tick, as a Navigation
    // Area's does.
    step(&mut runtime);
    assert!(widest(&runtime) < 0.5, "turned off, the straight way again");
    assert_eq!(take_replanned(), ["walker-nav"]);
    for _ in 0..300 {
        step(&mut runtime);
    }
    assert_eq!(state(&runtime, "walker-nav").status, NavStatus::Arrived);
    assert_eq!(state(&runtime, "bystander-nav").status, NavStatus::Arrived);

    // Without the gate the bystander takes exactly the same steps.
    let mut plain = scene.clone();
    plain
        .objects
        .retain(|object| object.id != "gate" && object.id != "walker");
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&plain, 0).unwrap();
    let mut alone = Vec::new();
    for _ in 0..bystander_poses.len() {
        engine.step(&mut runtime).unwrap();
        alone.push(runtime.object_translation("bystander").unwrap());
    }
    assert_eq!(bystander_poses, alone);
}

/// A move within the gate's Move Threshold leaves the ground and the
/// route as they were; past it the ground is updated.
#[test]
fn a_move_under_the_threshold_changes_nothing() {
    let script = walker_script(
        r#"if frame == 20 then
            move(0.09, 0)
        elseif frame == 30 then
            move(0.2, 0)
        end"#,
    );
    let mut scene = open_floor();
    place(&mut scene, "gate", [0.0; 3], gate());
    walker(&mut scene, &script);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..20 {
        engine.step(&mut runtime).unwrap();
    }
    let epoch = world(&runtime).nav.epoch;
    let applied = world(&runtime).nav.areas.clone();
    take_replanned();
    for _ in 0..9 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(world(&runtime).nav.epoch, epoch, "no ground update");
    assert_eq!(world(&runtime).nav.areas, applied);
    assert!(take_replanned().is_empty());
    for _ in 0..2 {
        engine.step(&mut runtime).unwrap();
    }
    assert_ne!(world(&runtime).nav.epoch, epoch, "past the threshold");
    let moved = world(&runtime).nav.areas[0].to_world.w_axis.x;
    assert!((moved - 0.2).abs() < 1e-6, "{moved}");
}

/// A gate across the whole floor leaves the walker no route; when the gate
/// slides away the walker, still holding its destination, walks there.
#[test]
fn a_walled_in_agent_walks_again_when_the_obstacle_leaves() {
    let script = walker_script(
        r#"if frame == 30 then
            move(0, 30)
        end"#,
    );
    let mut scene = open_floor();
    place(
        &mut scene,
        "gate",
        [0.0; 3],
        NavObstacle {
            size: [1.0, 2.0, 24.0],
            ..gate()
        },
    );
    walker(&mut scene, &script);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(state(&runtime, "walker-nav").status, NavStatus::Unreachable);
    assert_eq!(
        runtime.object_translation("walker").unwrap(),
        [-6.0, 0.5, 0.0]
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(state(&runtime, "walker-nav").status, NavStatus::Moving);
    for _ in 0..240 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(state(&runtime, "walker-nav").status, NavStatus::Arrived);
    let end = runtime.object_translation("walker").unwrap();
    assert!((end[0] - 6.0).abs() < 0.2 && end[2].abs() < 0.2, "{end:?}");
}

/// The gate's own fixed collider is not baked as a wall: once the gate
/// slides away, the walker crosses where it stood.
#[test]
fn the_obstacles_own_collider_leaves_no_hole_where_it_started() {
    let script = walker_script(
        r#"if frame == 2 then
            move(0, 9)
        end"#,
    );
    let mut scene = open_floor();
    let mut owner = box_object("gate", [0.0, 1.0, 0.0], [0.5, 1.0, 3.0], None);
    owner.components.push(ComponentInstance {
        id: "gate-obstacle".into(),
        enabled: true,
        kind: Component::NavObstacle(NavObstacle {
            size: [1.0, 2.0, 6.0],
            ..NavObstacle::default()
        }),
    });
    scene.objects.push(owner);
    walker(&mut scene, &script);
    let (runtime, poses) = run(&scene, 300);
    assert_eq!(state(&runtime, "walker-nav").status, NavStatus::Arrived);
    assert!(poses.iter().any(crosses_gate), "straight through");
    assert!(poses.iter().all(|pose| pose[2].abs() < 0.5), "{poses:?}");
}

#[test]
fn obstacle_routes_repeat_exactly() {
    let script = walker_script(
        r#"if frame >= 10 and frame <= 60 then
            move(0, 8 - (frame - 10) * 0.16)
        end"#,
    );
    let mut scene = open_floor();
    place(&mut scene, "gate", [0.0, 0.0, 8.0], gate());
    walker(&mut scene, &script);
    let first = run(&scene, 300).1;
    assert_eq!(run(&scene, 300).1, first, "a second run is identical");
    assert!(!first.iter().any(near_gate));
}

#[test]
fn more_than_32_obstacles_warn_once_and_the_rest_are_left_out() {
    let mut scene = open_floor();
    for index in 0..33 {
        place(
            &mut scene,
            &format!("post-{index:02}"),
            [
                -9.0 + (index % 11) as f32 * 0.5,
                0.0,
                9.0 - (index / 11) as f32,
            ],
            NavObstacle {
                size: [0.2, 1.0, 0.2],
                ..NavObstacle::default()
            },
        );
    }
    walker(&mut scene, &walker_script(""));
    scene
        .objects
        .push(box_object("gate", [0.0, 0.0, 9.5], [0.1; 3], None));
    scene.objects.last_mut().unwrap().components.clear();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let warnings = |runtime: &Runtime| {
        runtime
            .script_logs()
            .iter()
            .filter(|log| log.message.contains("Navigation Obstacles"))
            .count()
    };
    engine.step(&mut runtime).unwrap();
    assert_eq!(warnings(&runtime), 1);
    assert_eq!(world(&runtime).nav.areas.len(), 32);
    engine.step(&mut runtime).unwrap();
    assert_eq!(warnings(&runtime), 0, "once a Play");
}

/// The 100-agent benchmark level with 8 obstacles sliding across the lanes
/// the agents walk, each moving past its threshold every few ticks.
#[test]
#[ignore = "release performance benchmark: 100 agents and 8 moving obstacles"]
fn bench_100_nav_agents_8_moving_obstacles() {
    use std::time::Instant;
    let mut scene = super::bench_level();
    let walk = r#"local far = false
return {
    on_update = function(o, props, dt, host)
        local agent = host.self:component("NavAgent")
        if agent.status ~= "moving" then
            far = not far
            agent:set_destination({far and 23 or -23, 0, props.lane})
        end
    end,
}"#;
    let slide = r#"return {
    on_update = function(o, props, dt, host)
        local pose = host.self.transform
        pose.translation = {props.x, 0, props.z + 3 * math.sin(host.frame() * 0.02 + props.x)}
        host.self:set_transform(pose)
    end,
}"#;
    let property = |object: &mut ObjectNode, name: &str, value: f32| {
        for component in &mut object.components {
            if let Component::Script { binding, .. } = &mut component.kind {
                binding
                    .properties
                    .insert(name.into(), rot_scene::PropertyValue::Number(value.into()));
            }
        }
    };
    for index in 0..100 {
        let id = format!("agent-{index:03}");
        let lane = (index % 50) as f32 * 0.9 - 22.0;
        let mut object = agent(
            &mut scene,
            &id,
            [if index < 50 { -23.0 } else { 23.0 }, 0.5, lane],
            walk,
        );
        property(&mut object, "lane", lane);
        scene.objects.push(object);
    }
    for index in 0..8 {
        let id = format!("crate-{index}");
        let (x, z) = (
            if index % 2 == 0 { -9.0 } else { 9.0 },
            -13.5 + (index / 2) as f32 * 9.0,
        );
        let mut object = agent(&mut scene, &id, [x, 0.0, z], slide);
        object
            .components
            .retain(|part| !matches!(part.kind, Component::NavAgent(_)));
        object.components.push(ComponentInstance {
            id: format!("{id}-obstacle"),
            enabled: true,
            kind: Component::NavObstacle(NavObstacle {
                size: [2.0, 2.0, 1.0],
                center: [0.0, 1.0, 0.0],
                ..NavObstacle::default()
            }),
        });
        property(&mut object, "x", x);
        property(&mut object, "z", z);
        scene.objects.push(object);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let start = Instant::now();
    engine.step(&mut runtime).unwrap();
    let first_ms = start.elapsed().as_secs_f64() * 1_000.0;
    let epoch = world(&runtime).nav.epoch;
    take_replanned();
    let mut samples = Vec::with_capacity(600);
    for _ in 0..600 {
        let start = Instant::now();
        engine.step(&mut runtime).unwrap();
        samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    let updates = world(&runtime).nav.epoch.wrapping_sub(epoch);
    let replanned = take_replanned().len();
    samples.sort_by(f64::total_cmp);
    let median = samples[samples.len() / 2];
    let p99 = samples[samples.len() * 99 / 100];
    let worst = samples[samples.len() - 1];
    println!(
        "nav obstacle bench: bake + 100 paths {first_ms:.2} ms; 600 ticks with 8 sliding obstacles: \
         {updates} ground updates, {replanned} re-plans; whole tick median {median:.3} ms, \
         p99 {p99:.3} ms, worst {worst:.3} ms"
    );
    assert!(
        updates > 100,
        "the obstacles moved the ground {updates} times"
    );
}
