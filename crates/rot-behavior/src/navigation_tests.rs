//! Nav Agents in a running scene: scripts, physics and the tick together.
use std::collections::BTreeMap;
use std::time::Instant;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::navigation::NavAgent;
use rot_scene::{BehaviorBinding, BindingTarget};

use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits};

/// A 20 by 20 floor with its top at height 0, a wall across X from -6 to 6 at
/// Z 0, and a sealed room around (7, 7).
pub(crate) fn level() -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [10.0, 0.5, 10.0],
        None,
    ));
    scene
        .objects
        .push(box_object("wall", [0.0, 1.5, 0.0], [6.0, 1.5, 0.5], None));
    for (id, at, half) in [
        ("room-west", [5.25, 1.5, 7.0], [0.25, 1.5, 2.0]),
        ("room-east", [8.75, 1.5, 7.0], [0.25, 1.5, 2.0]),
        ("room-south", [7.0, 1.5, 5.25], [2.0, 1.5, 0.25]),
        ("room-north", [7.0, 1.5, 8.75], [2.0, 1.5, 0.25]),
    ] {
        scene.objects.push(box_object(id, at, half, None));
    }
    scene
}

/// An object with a Nav Agent, its own collider, and a script.
pub(crate) fn agent(
    scene: &mut ComponentScene,
    id: &str,
    at: [f32; 3],
    script: &str,
) -> ObjectNode {
    let mut object = box_object(id, at, [0.3, 0.5, 0.3], None);
    object.components.push(ComponentInstance {
        id: format!("{id}-nav"),
        enabled: true,
        kind: Component::NavAgent(NavAgent::default()),
    });
    let source = format!("{id}-src");
    scene.script_files.insert(
        source.clone(),
        ScriptFile {
            asset_id: source.clone(),
            path: format!("Scripts/{id}.lua"),
            text: script.into(),
        },
    );
    object.components.push(ComponentInstance {
        id: format!("{id}-script"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(id.into()),
                source_id: source,
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    object
}

fn last_log(runtime: &crate::Runtime) -> String {
    runtime
        .script_logs()
        .last()
        .map(|log| log.message.clone())
        .unwrap_or_default()
}

const WALKER: &str = r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local agent = host.self:component("NavAgent")
        if ticks == 1 then
            assert(agent.status == "idle" and agent.destination == nil)
            assert(agent.speed == 3.5 and agent.remaining_distance == 0)
            agent:set_destination({0, 0, 5})
        end
        local goal = agent.destination
        host.log(agent.status .. " " .. (goal and goal[3] or "none"))
    end,
}"#;

#[test]
fn an_agent_walks_around_a_wall_to_its_destination() {
    let mut scene = level();
    let walker = agent(&mut scene, "walker", [0.0, 0.5, -5.0], WALKER);
    scene.objects.push(walker);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let dt = engine.limits.fixed_dt as f32;

    let mut previous = runtime.object_translation("walker").unwrap();
    assert_eq!(previous, [0.0, 0.5, -5.0]);
    engine.step(&mut runtime).unwrap();
    // The agent sets off in the tick that asked; the script sees the new
    // status when it next runs.
    assert_eq!(last_log(&runtime), "idle none");
    let first = runtime.object_translation("walker").unwrap();
    let mut travelled = (first[0] - previous[0]).hypot(first[2] - previous[2]);
    assert!((travelled - 3.5 * dt).abs() < 1e-4, "{travelled}");
    previous = first;
    let mut ticks = 1;
    let mut turned = false;
    while last_log(&runtime) != "arrived 5.0" {
        engine.step(&mut runtime).unwrap();
        ticks += 1;
        assert!(ticks < 600, "still {} after 10 s", last_log(&runtime));
        let at = runtime.object_translation("walker").unwrap();
        let step = (at[0] - previous[0]).hypot(at[2] - previous[2]);
        assert!(step <= 3.5 * dt + 1e-4, "{step} in one tick");
        travelled += step;
        previous = at;
        assert_eq!(at[1], 0.5, "the origin keeps its height above the floor");
        // The agent's centre stays out of the wall grown by its radius, less
        // the one grid cell the bake can be out by.
        assert!(
            !(at[0].abs() < 6.2 && at[2].abs() < 0.7),
            "{at:?} is inside the wall's clearance"
        );
        turned |= runtime.component_transforms().unwrap()[runtime
            .scene()
            .objects
            .iter()
            .position(|object| object.id == "walker")
            .unwrap()]
        .rotation[1]
            != 0.0;
    }
    let at = runtime.object_translation("walker").unwrap();
    assert!(
        (at[0]).hypot(at[2] - 5.0) <= 0.1 + 1e-3,
        "{at:?} is not within the stopping distance"
    );
    // Around the end of the wall: between a tidy detour and a wasteful one.
    assert!((16.0..20.0).contains(&travelled), "{travelled}");
    assert!(turned, "the agent faces its motion");
    // At 3.5 units a second the walk takes its length over its speed.
    let expected = (travelled / (3.5 * dt)).ceil() as i32;
    assert!(
        (ticks - expected).abs() <= 3,
        "{ticks} ticks for {expected}"
    );

    // Arrived agents stay put.
    for _ in 0..10 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(runtime.object_translation("walker").unwrap(), at);
}

#[test]
fn diagnostics_show_the_walkable_ground_once_an_agent_has_asked_for_a_path() {
    let mut scene = level();
    let walker = agent(
        &mut scene,
        "walker",
        [0.0, 0.5, -5.0],
        r#"return { on_update = function(_, _, _, host)
            if host.frame() == 4 then
                host.self:component("NavAgent"):set_destination({4, 0, -5})
            end
        end }"#,
    );
    scene.objects.push(walker);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(runtime.physics_debug().is_none(), "diagnostics are off");
    runtime.configure_physics_debug(1);
    engine.step(&mut runtime).unwrap();
    let before = runtime.physics_debug().unwrap().clone();
    assert!(before.walkable.is_empty(), "nothing is baked yet");
    // The destination is asked for on this tick and the ground baked for it.
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
    }
    let after = runtime.physics_debug().unwrap();
    assert!(after.walkable.len() > 100, "{}", after.walkable.len());
    assert!(!after.truncated);
    // The floor's top is at 0: its outline is just above it and inside it.
    let floor: Vec<_> = after
        .walkable
        .iter()
        .filter(|[from, _]| from[1] < 1.0)
        .collect();
    assert!(!floor.is_empty());
    for [from, to] in floor {
        assert!((from[1] - 0.03).abs() < 1e-3, "{from:?}");
        for end in [from, to] {
            assert!(end[0].abs() <= 10.0 && end[2].abs() <= 10.0, "{end:?}");
        }
    }
}

#[test]
fn unreachable_goals_stop_and_speed_are_reported_to_scripts() {
    let mut scene = level();
    let script = r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local agent = host.self:component("NavAgent")
        if ticks == 1 then
            agent:set_destination({7, 0, 7})
        elseif ticks == 3 then
            agent:set_destination({40, 0, 0})
        elseif ticks == 5 then
            agent:set_speed(1)
            agent:set_destination({4, 0, -5})
        elseif ticks == 30 then
            agent:stop()
        end
        host.log(agent.status .. " " .. agent.speed .. " " .. string.format("%.2f", agent.remaining_distance))
    end,
}"#;
    let walker = agent(&mut scene, "walker", [0.0, 0.5, -5.0], script);
    scene.objects.push(walker);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut step = |runtime: &mut crate::Runtime| {
        engine.step(runtime).unwrap();
        last_log(runtime)
    };
    assert_eq!(step(&mut runtime), "idle 3.5 0.00");
    assert_eq!(step(&mut runtime), "unreachable 3.5 0.00", "a sealed room");
    step(&mut runtime);
    assert_eq!(step(&mut runtime), "unreachable 3.5 0.00", "off the floor");
    assert_eq!(runtime.object_translation("walker").unwrap()[0], 0.0);
    step(&mut runtime);
    // One tick at one unit a second has been walked when the script next looks.
    assert_eq!(step(&mut runtime), "moving 1.0 3.98");
    for _ in 6..30 {
        step(&mut runtime);
    }
    let stopped_at = runtime.object_translation("walker").unwrap();
    assert!((stopped_at[0] - 25.0 / 60.0).abs() < 1e-3, "{stopped_at:?}");
    assert_eq!(
        step(&mut runtime),
        "idle 1.0 0.00",
        "stop() clears the path"
    );
    for _ in 31..45 {
        step(&mut runtime);
    }
    let after = runtime.object_translation("walker").unwrap();
    assert!((after[0] - stopped_at[0]).abs() < 1e-6, "{after:?}");
}

#[test]
fn invalid_requests_fail_the_callback_with_a_reason() {
    for (call, reason) in [
        (
            "agent:set_speed(-1)",
            "set_speed requires a number in 0..=1000",
        ),
        (
            "agent:set_speed(1001)",
            "set_speed requires a number in 0..=1000",
        ),
        (
            "agent:set_destination({0, 0})",
            "set_destination requires 3 finite numbers",
        ),
        (
            "agent:set_destination({0, 0 / 0, 0})",
            "set_destination must be finite",
        ),
    ] {
        let mut scene = level();
        let script = format!(
            "return {{ on_update = function(o, props, dt, host)\n\
             local agent = host.self:component(\"NavAgent\")\n{call}\nend }}"
        );
        let walker = agent(&mut scene, "walker", [0.0, 0.5, -5.0], &script);
        scene.objects.push(walker);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(reason), "{call}: {}", error.message);
    }
}

#[test]
fn a_failed_tick_discards_the_destination() {
    let mut scene = level();
    let script = r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local agent = host.self:component("NavAgent")
        if ticks == 1 then
            agent:set_destination({4, 0, -5})
            error("boom")
        end
        host.log(agent.status)
    end,
}"#;
    let walker = agent(&mut scene, "walker", [0.0, 0.5, -5.0], script);
    scene.objects.push(walker);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert!(engine.step(&mut runtime).is_err());
    for _ in 0..5 {
        // A script that failed may be retried or disabled; either way the
        // request it made before failing must not move the agent.
        let _ = engine.step(&mut runtime);
    }
    assert_eq!(
        runtime.object_translation("walker").unwrap(),
        [0.0, 0.5, -5.0]
    );
}

#[test]
fn a_destination_set_in_on_start_is_followed() {
    let mut scene = level();
    let script = r#"return {
    on_start = function(o, props, host)
        host.self:component("NavAgent"):set_destination({4, 0, -5})
    end,
    on_update = function(o, props, dt, host) end,
}"#;
    let walker = agent(&mut scene, "walker", [0.0, 0.5, -5.0], script);
    scene.objects.push(walker);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..120 {
        engine.step(&mut runtime).unwrap();
    }
    let at = runtime.object_translation("walker").unwrap();
    assert!((at[0] - 3.9).abs() < 0.01 && at[2] == -5.0, "{at:?}");
}

pub(crate) fn bench_level() -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [25.0, 0.5, 25.0],
        None,
    ));
    for index in 0..40 {
        let x = (index % 8) as f32 * 6.0 - 21.0;
        let z = (index / 8) as f32 * 9.0 - 18.0;
        scene.objects.push(box_object(
            &format!("box-{index:02}"),
            [x, 1.0, z],
            [1.0, 1.0, 1.0],
            None,
        ));
    }
    scene
}

#[test]
#[ignore = "release performance benchmark: bake and 100 agents <= 0.5 ms per tick"]
fn bench_100_nav_agents() {
    let mut scene = bench_level();
    let script = r#"local far = false
return {
    on_update = function(o, props, dt, host)
        local agent = host.self:component("NavAgent")
        if agent.status ~= "moving" then
            far = not far
            agent:set_destination({far and 23 or -23, 0, props.lane})
        end
    end,
}"#;
    for index in 0..100 {
        let id = format!("agent-{index:03}");
        let lane = (index % 50) as f32 * 0.9 - 22.0;
        let mut object = agent(
            &mut scene,
            &id,
            [if index < 50 { -23.0 } else { 23.0 }, 0.5, lane],
            script,
        );
        for component in &mut object.components {
            if let Component::Script { binding, .. } = &mut component.kind {
                binding
                    .properties
                    .insert("lane".into(), rot_scene::PropertyValue::Number(lane.into()));
            }
        }
        scene.objects.push(object);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    crate::navigation::take_binding_attempts();
    let start = Instant::now();
    engine.step(&mut runtime).unwrap();
    let first_ms = start.elapsed().as_secs_f64() * 1_000.0;
    let start = Instant::now();
    engine.step(&mut runtime).unwrap();
    let second_ms = start.elapsed().as_secs_f64() * 1_000.0;

    let mut samples = Vec::with_capacity(600);
    for _ in 0..600 {
        let start = Instant::now();
        engine.step(&mut runtime).unwrap();
        samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    samples.sort_by(f64::total_cmp);
    let median = samples[samples.len() / 2];
    let p99 = samples[samples.len() * 99 / 100];
    let worst = samples[samples.len() - 1];
    println!(
        "nav bench: bake + 100 paths {first_ms:.2} ms, next tick {second_ms:.3} ms; whole tick with 100 scripted agents \
         median {median:.3} ms, p99 {p99:.3} ms, worst {worst:.3} ms"
    );
    assert_eq!(crate::navigation::take_binding_attempts(), 0);
    assert!(median <= 0.5, "median tick {median:.3} ms");
}

/// Height of the test terrain: a gentle hill 2 high around (-8, 0) and a
/// steep-sided spire 6 high around (8, 0).
fn hills(x: f32, z: f32) -> f32 {
    let hill = (x + 8.0).hypot(z);
    let spire = (x - 8.0).hypot(z);
    if hill < 7.0 {
        1.0 + (std::f32::consts::PI * hill / 7.0).cos()
    } else if spire < 2.0 {
        6.0
    } else if spire < 4.0 {
        6.0 * (4.0 - spire) / 2.0
    } else {
        0.0
    }
}

/// A 32 by 32 terrain imported from a height file, as a Mesh collider.
fn terrain_level() -> (ComponentScene, crate::CollisionMeshes) {
    use rot_scene::component_scene::Geometry;
    let side = 65;
    let terrain = rot_assets::Terrain {
        size: [32.0, 32.0],
        height: 6.0,
        columns: side,
        rows: side,
        heights: (0..side * side)
            .map(|index| {
                let x = (index % side) as f32 * 0.5 - 16.0;
                let z = (index / side) as f32 * 0.5 - 16.0;
                (hills(x, z) / 6.0 * f32::from(u16::MAX)).round() as u16
            })
            .collect(),
        weights: None,
        holes: None,
    };
    // Through the file, as a project would have it.
    let mesh = rot_assets::Terrain::parse(&terrain.to_bytes().unwrap())
        .unwrap()
        .to_mesh()
        .unwrap();
    let mut scene = base_scene();
    let mut ground = box_object("terrain", [0.0; 3], [0.5; 3], None);
    for component in &mut ground.components {
        match &mut component.kind {
            Component::MeshRenderer { geometry, .. } => {
                *geometry = Geometry::Imported {
                    asset: "hills".into(),
                }
            }
            Component::Collider { shape, .. } => {
                *shape = rot_scene::ColliderShape::Mesh { convex: false }
            }
            _ => {}
        }
    }
    scene.objects.push(ground);
    let meshes = std::sync::Arc::new(BTreeMap::from([(
        "hills".to_owned(),
        std::sync::Arc::new(mesh),
    )]));
    (scene, meshes)
}

#[test]
fn bodies_rest_on_an_imported_terrain() {
    let (mut scene, meshes) = terrain_level();
    for (id, at) in [
        ("on-flat", [0.0, 3.0, -10.0]),
        ("on-hill", [-8.0, 5.0, 0.0]),
        ("on-spire", [8.0, 9.0, 0.5]),
    ] {
        let mut ball = box_object(
            id,
            at,
            [0.5; 3],
            Some(crate::physics::tests::rb_component(
                &format!("{id}-rb"),
                rot_scene::RigidBodyType::Dynamic,
            )),
        );
        for component in &mut ball.components {
            if let Component::Collider { shape, .. } = &mut component.kind {
                *shape = rot_scene::ColliderShape::Sphere { radius: 0.5 };
            }
        }
        scene.objects.push(ball);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_collision_meshes(meshes);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..180 {
        engine.step(&mut runtime).unwrap();
    }
    for id in ["on-flat", "on-hill", "on-spire"] {
        let at = runtime.object_translation(id).unwrap();
        let ground = hills(at[0], at[2]);
        // The centre of a ball of radius 0.5 sits half a unit above the
        // surface, a little less on a slope between samples.
        assert!(
            (at[1] - ground - 0.5).abs() < 0.15,
            "{id} at {at:?} over ground {ground}"
        );
    }
    let top = runtime.object_translation("on-spire").unwrap();
    assert!(top[1] > 6.3, "the spire's flat top holds a ball: {top:?}");
}

#[test]
fn an_agent_crosses_a_gentle_hill_and_cannot_climb_a_steep_one() {
    let (mut scene, meshes) = terrain_level();
    let script = r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local agent = host.self:component("NavAgent")
        if ticks == 1 then
            agent:set_destination({-2, 0, 0})
        elseif ticks == 400 then
            agent:set_destination({8, 0, 0})
        end
        host.log(agent.status)
    end,
}"#;
    let walker = agent(&mut scene, "walker", [-15.2, 0.5, 0.0], script);
    scene.objects.push(walker);
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_collision_meshes(meshes);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut highest: f32 = 0.0;
    for _ in 0..399 {
        engine.step(&mut runtime).unwrap();
        let at = runtime.object_translation("walker").unwrap();
        highest = highest.max(at[1]);
        // The origin rides half a unit above the ground the whole way.
        assert!(
            (at[1] - hills(at[0], at[2]) - 0.5).abs() < 0.12,
            "{at:?} over {}",
            hills(at[0], at[2])
        );
    }
    assert_eq!(last_log(&runtime), "arrived");
    let at = runtime.object_translation("walker").unwrap();
    assert!((at[0] + 2.0).hypot(at[2]) < 0.15, "{at:?}");
    assert!(
        highest > 2.3,
        "it went over the hill, not round it: {highest}"
    );
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(last_log(&runtime), "unreachable", "the spire's top");
    assert_eq!(runtime.object_translation("walker").unwrap(), at);
}

#[test]
#[ignore = "release timing: cook the largest terrain as a Mesh collider"]
fn bench_largest_terrain_collider() {
    use rot_scene::component_scene::Geometry;
    let side = rot_assets::MAX_TERRAIN_SAMPLES;
    let mesh = rot_assets::Terrain {
        size: [512.0, 512.0],
        height: 40.0,
        columns: side,
        rows: side,
        heights: (0..side * side)
            .map(|index| {
                let (x, z) = ((index % side) as f32, (index / side) as f32);
                (((x * 0.05).sin() * (z * 0.07).cos() * 0.5 + 0.5) * 65_535.0) as u16
            })
            .collect(),
        weights: None,
        holes: None,
    }
    .to_mesh()
    .unwrap();
    let mut scene = base_scene();
    let mut ground = box_object("terrain", [0.0; 3], [0.5; 3], None);
    for component in &mut ground.components {
        match &mut component.kind {
            Component::MeshRenderer { geometry, .. } => {
                *geometry = Geometry::Imported {
                    asset: "hills".into(),
                }
            }
            Component::Collider { shape, .. } => {
                *shape = rot_scene::ColliderShape::Mesh { convex: false }
            }
            _ => {}
        }
    }
    scene.objects.push(ground);
    let walker = agent(
        &mut scene,
        "walker",
        [0.0, 60.0, 0.0],
        r#"return { on_start = function(o, props, host)
            host.self:component("NavAgent"):set_destination({40, 0, 40})
        end, on_update = function() end }"#,
    );
    scene.objects.push(walker);
    let mesh = std::sync::Arc::new(mesh);
    let (mut starts, mut bakes, mut samples) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..5 {
        let mut engine = Engine::new(Limits::default()).unwrap();
        // A mesh of its own, so that no start finds the last one's work.
        let mesh = std::sync::Arc::new(rot_assets::Mesh::clone(&mesh));
        engine.set_collision_meshes(std::sync::Arc::new(BTreeMap::from([(
            "hills".to_owned(),
            mesh,
        )])));
        let start = Instant::now();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        starts.push(start.elapsed().as_secs_f64() * 1_000.0);
        let start = Instant::now();
        engine.step(&mut runtime).unwrap();
        bakes.push(start.elapsed().as_secs_f64() * 1_000.0);
        for _ in 0..60 {
            let start = Instant::now();
            engine.step(&mut runtime).unwrap();
            samples.push(start.elapsed().as_secs_f64() * 1_000.0);
        }
    }
    for times in [&mut starts, &mut bakes, &mut samples] {
        times.sort_by(f64::total_cmp);
    }
    println!(
        "terrain collider: Play start with a Mesh collider of {side} by {side} samples median {:.1} ms, worst {:.1} ms; \
         first tick with a 512 by 512 navigation bake median {:.1} ms, worst {:.1} ms; later ticks median {:.3} ms",
        starts[2], starts[4], bakes[2], bakes[4], samples[150]
    );
}

/// Open ground 40 by 40 with agents that each walk to a goal; `None` stands.
fn crowd(agents: &[([f32; 2], Option<[f32; 2]>)], avoidance: bool) -> (Engine, crate::Runtime) {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [20.0, 0.5, 20.0],
        None,
    ));
    for (index, (start, goal)) in agents.iter().enumerate() {
        let script = match goal {
            Some([x, z]) => format!(
                "return {{ on_start = function(o, props, host)\n\
                 host.self:component(\"NavAgent\"):set_destination({{{x}, 0, {z}}})\n\
                 end, on_update = function() end }}"
            ),
            None => "return { on_update = function() end }".to_owned(),
        };
        let mut object = agent(
            &mut scene,
            &format!("agent-{index:02}"),
            [start[0], 0.5, start[1]],
            &script,
        );
        for component in &mut object.components {
            if let Component::NavAgent(agent) = &mut component.kind {
                agent.avoidance = avoidance;
            }
        }
        scene.objects.push(object);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    (engine, runtime)
}

fn places(runtime: &crate::Runtime, count: usize) -> Vec<[f32; 3]> {
    (0..count)
        .map(|index| {
            runtime
                .object_translation(&format!("agent-{index:02}"))
                .unwrap()
        })
        .collect()
}

fn closest(places: &[[f32; 3]]) -> f32 {
    let mut least = f32::MAX;
    for (index, a) in places.iter().enumerate() {
        for b in &places[index + 1..] {
            least = least.min((a[0] - b[0]).hypot(a[2] - b[2]));
        }
    }
    least
}

fn status(runtime: &crate::Runtime, index: usize) -> crate::navigation::NavStatus {
    runtime
        .component_world
        .as_ref()
        .unwrap()
        .nav
        .states
        .get(&format!("agent-{index:02}-nav"))
        .map_or(crate::navigation::NavStatus::Idle, |state| state.status)
}

/// Two default agents' radii: the distance at which they touch.
const TOUCH: f32 = 0.8;

#[test]
fn two_agents_swapping_places_pass_each_other() {
    let (mut engine, mut runtime) = crowd(
        &[
            ([-5.0, 0.0], Some([5.0, 0.0])),
            ([5.0, 0.0], Some([-5.0, 0.0])),
        ],
        true,
    );
    let mut least = f32::MAX;
    for _ in 0..600 {
        engine.step(&mut runtime).unwrap();
        least = least.min(closest(&places(&runtime, 2)));
    }
    assert!(least >= TOUCH * 0.75, "they came within {least}");
    let ended = places(&runtime, 2);
    assert!(
        (ended[0][0] - 5.0).abs() < 0.2 && ended[0][2].abs() < 0.2,
        "{ended:?}"
    );
    assert!(
        (ended[1][0] + 5.0).abs() < 0.2 && ended[1][2].abs() < 0.2,
        "{ended:?}"
    );
    for index in 0..2 {
        assert_eq!(
            status(&runtime, index),
            crate::navigation::NavStatus::Arrived
        );
    }
}

#[test]
fn a_crowd_sent_to_one_point_gathers_round_it_and_stops() {
    let agents: Vec<_> = (0..12)
        .map(|index| {
            let angle = index as f32 / 12.0 * std::f32::consts::TAU;
            ([angle.cos() * 8.0, angle.sin() * 8.0], Some([0.0, 0.0]))
        })
        .collect();
    let (mut engine, mut runtime) = crowd(&agents, true);
    for _ in 0..900 {
        engine.step(&mut runtime).unwrap();
    }
    let ended = places(&runtime, 12);
    for (index, at) in ended.iter().enumerate() {
        assert_eq!(
            status(&runtime, index),
            crate::navigation::NavStatus::Arrived,
            "agent {index} at {at:?}"
        );
        assert!(at[0].hypot(at[2]) < 3.0, "agent {index} stopped at {at:?}");
        assert_eq!(at[1], 0.5, "agent {index} is on the floor");
    }
    let least = closest(&ended);
    assert!(least >= TOUCH * 0.7, "two ended {least} apart: {ended:?}");
    // They are still: nothing moves in the next second.
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(places(&runtime, 12), ended);
}

#[test]
fn a_moving_agent_walks_round_a_standing_one() {
    let (mut engine, mut runtime) =
        crowd(&[([-5.0, 0.0], Some([5.0, 0.0])), ([0.0, 0.0], None)], true);
    let mut least = f32::MAX;
    for _ in 0..600 {
        engine.step(&mut runtime).unwrap();
        least = least.min(closest(&places(&runtime, 2)));
    }
    assert!(least >= TOUCH * 0.75, "it came within {least}");
    let ended = places(&runtime, 2);
    assert!((ended[0][0] - 5.0).abs() < 0.2, "{ended:?}");
    assert_eq!(
        ended[1],
        [0.0, 0.5, 0.0],
        "the standing agent is not pushed"
    );
}

#[test]
fn agents_with_avoidance_off_cross_through_each_other() {
    let (mut engine, mut runtime) = crowd(
        &[
            ([-5.0, 0.0], Some([5.0, 0.0])),
            ([5.0, 0.0], Some([-5.0, 0.0])),
        ],
        false,
    );
    let mut least = f32::MAX;
    let mut off_line: f32 = 0.0;
    for _ in 0..600 {
        engine.step(&mut runtime).unwrap();
        let now = places(&runtime, 2);
        least = least.min(closest(&now));
        off_line = off_line.max(now[0][2].abs()).max(now[1][2].abs());
    }
    assert!(least < 0.2, "they kept {least} apart");
    assert_eq!(off_line, 0.0, "neither left its straight line");
}

#[path = "ai_controller_tests.rs"]
mod ai_controller_tests;

#[path = "navigation_link_tests.rs"]
mod link_tests;

#[path = "navigation_query_tests.rs"]
mod query_tests;

#[path = "navigation_area_tests.rs"]
mod area_tests;

#[path = "navigation_obstacle_tests.rs"]
mod obstacle_tests;

#[path = "navigation_ground_tests.rs"]
mod ground_tests;

#[path = "navigation_layer_tests.rs"]
mod layer_tests;

#[path = "terrain_hole_tests.rs"]
mod terrain_hole_tests;
