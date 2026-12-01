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
fn level() -> ComponentScene {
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
fn agent(scene: &mut ComponentScene, id: &str, at: [f32; 3], script: &str) -> ObjectNode {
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

#[test]
#[ignore = "release performance benchmark: bake and 100 agents <= 0.5 ms per tick"]
fn bench_100_nav_agents() {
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
    // The first tick stages every destination; the second bakes and paths.
    engine.step(&mut runtime).unwrap();
    let start = Instant::now();
    engine.step(&mut runtime).unwrap();
    let first_ms = start.elapsed().as_secs_f64() * 1_000.0;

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
        "nav bench: bake + 100 paths {first_ms:.2} ms; whole tick with 100 scripted agents \
         median {median:.3} ms, p99 {p99:.3} ms, worst {worst:.3} ms"
    );
    assert!(median <= 0.5, "median tick {median:.3} ms");
}
