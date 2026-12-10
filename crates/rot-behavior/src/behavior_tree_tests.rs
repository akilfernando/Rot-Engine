//! Behavior Trees over real physics, Lua, and the Play transaction.
use std::time::Instant;

use rot_scene::behavior_tree::{BehaviorTree, BlackboardType, BlackboardValue};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::navigation::NavAgent;
use serde_json::json;

use crate::navigation_tests::{agent, bench_level, level};
use crate::physics::tests::box_object;
use crate::{BehaviorTreeSnapshot, Engine, Limits, Runtime};

fn component(id: impl Into<String>, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

fn marker(id: &str, tag: &str, position: [f32; 3]) -> ObjectNode {
    let mut object = box_object(id, position, [0.1; 3], None);
    object
        .components
        .retain(|part| !matches!(part.kind, Component::Collider { .. }));
    object.tags.push(tag.into());
    object
}

fn tree(value: serde_json::Value) -> BehaviorTree {
    let tree: BehaviorTree = serde_json::from_value(value).unwrap();
    tree.validate().unwrap();
    tree
}

/// A guard with a Nav Agent and a tree, and no script.
fn guard(id: &str, at: [f32; 3], tree: BehaviorTree) -> ObjectNode {
    let mut object = box_object(id, at, [0.3, 0.5, 0.3], None);
    object.components.extend([
        component(
            format!("{id}-nav"),
            Component::NavAgent(NavAgent::default()),
        ),
        component(format!("{id}-tree"), Component::BehaviorTree(tree)),
    ]);
    object
}

fn state(runtime: &Runtime, id: &str) -> BehaviorTreeSnapshot {
    runtime.behavior_tree_states().remove(id).unwrap()
}

fn running(runtime: &Runtime, id: &str) -> Option<String> {
    state(runtime, id).running
}

fn value(runtime: &Runtime, id: &str, key: &str) -> Option<BlackboardValue> {
    state(runtime, id)
        .blackboard
        .into_iter()
        .find(|(name, _, _)| name == key)
        .and_then(|(_, _, value)| value)
}

/// Patrol two posts south of the wall; chase a visitor it can see.
fn patrol_tree() -> BehaviorTree {
    tree(json!({
        "blackboard": [{"name": "target", "type": "object"}],
        "root": {"type": "selector", "children": [
            {"type": "sequence", "children": [
                {"type": "can_see", "tag": "visitor", "distance": 30.0, "store": "target"},
                {"type": "move_to", "key": "target"}
            ]},
            {"type": "sequence", "children": [
                {"type": "move_to_tag", "tag": "west-post"},
                {"type": "wait", "seconds": 0.25},
                {"type": "move_to_tag", "tag": "east-post"},
                {"type": "wait", "seconds": 0.25}
            ]}
        ]}
    }))
}

const CHASE: &str = "root.children[0].children[1]";

/// The visitor starts out of sight in the sealed room, steps out south of
/// the wall at frame 120 and hides north of it at frame 360.
fn patrol_scene() -> ComponentScene {
    let mut scene = level();
    let mut visitor = agent(
        &mut scene,
        "visitor",
        [7.0, 0.5, 7.0],
        r#"
        return {
            on_update = function(transform, p, dt, host)
                if host.frame() == 120 then transform.translation = {0, 0.5, -8} end
                if host.frame() == 360 then transform.translation = {0, 0.5, 3} end
            end,
        }
    "#,
    );
    visitor.components.retain(|part| {
        !matches!(
            part.kind,
            Component::Collider { .. } | Component::NavAgent(_)
        )
    });
    visitor.tags.push("visitor".into());
    scene.objects.extend([
        marker("west", "west-post", [-3.0, 0.0, -4.0]),
        marker("east", "east-post", [3.0, 0.0, -4.0]),
        visitor,
        guard("guard", [-3.0, 0.5, -4.0], patrol_tree()),
    ]);
    scene
}

#[test]
fn behavior_tree_chase_pre_empts_patrol() {
    let scene = patrol_scene();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert!(!runtime.is_static_component());
    let mut patrolled = false;
    for _ in 0..119 {
        engine.step(&mut runtime).unwrap();
        let path = running(&runtime, "guard-tree").unwrap();
        assert!(path.starts_with("root.children[1]"), "{path}");
        patrolled |= runtime.object_translation("guard").unwrap()[0] > 2.5;
    }
    assert!(patrolled, "the guard reached the east post");
    assert_eq!(value(&runtime, "guard-tree", "target"), None);
    // The visitor appears at frame 120: the chase branch wins that tick.
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(running(&runtime, "guard-tree").as_deref(), Some(CHASE));
    assert_eq!(
        value(&runtime, "guard-tree", "target"),
        Some(BlackboardValue::Text("visitor".into()))
    );
    let route = &runtime.component_world.as_ref().unwrap().nav.states["guard-nav"];
    assert_eq!(route.destination, Some([0.0, 0.5, -8.0]));
    for _ in 0..200 {
        engine.step(&mut runtime).unwrap();
    }
    let [x, _, z] = runtime.object_translation("guard").unwrap();
    assert!(x.abs() < 1.0 && (z + 8.0).abs() < 1.0, "{x},{z}");
}

#[test]
fn behavior_tree_wall_hides_the_target_and_the_guard_returns_to_its_posts() {
    let scene = patrol_scene();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..359 {
        engine.step(&mut runtime).unwrap();
    }
    // Beside the visitor the chase arrives and starts again each tick.
    let path = running(&runtime, "guard-tree");
    assert!(path.is_none() || path.as_deref() == Some(CHASE), "{path:?}");
    let [x, _, z] = runtime.object_translation("guard").unwrap();
    assert!(x.abs() < 1.0 && (z + 8.0).abs() < 1.0, "{x},{z}");
    let mut posts = 0;
    let mut previous = String::new();
    for _ in 0..400 {
        engine.step(&mut runtime).unwrap();
        // No node runs on the tick a whole patrol lap finishes.
        let path = running(&runtime, "guard-tree").unwrap_or_default();
        assert!(
            path.is_empty() || path.starts_with("root.children[1]"),
            "still chasing: {path}"
        );
        let [_, _, z] = runtime.object_translation("guard").unwrap();
        assert!(z < -0.5, "the guard went north of the wall at z {z}");
        let waiting =
            path == "root.children[1].children[1]" || path == "root.children[1].children[3]";
        if waiting && path != previous {
            posts += 1;
        }
        previous = path;
    }
    assert!(posts >= 2, "waited at {posts} posts");
}

#[test]
fn behavior_tree_wait_and_sequence_resume_across_ticks() {
    let mut scene = level();
    scene.objects.push(guard(
        "guard",
        [0.0, 0.5, -4.0],
        tree(json!({
            "blackboard": [{"name": "done", "type": "boolean", "value": false}],
            "root": {"type": "sequence", "children": [
                {"type": "wait", "seconds": 0.1},
                {"type": "set_blackboard", "key": "done", "value": true},
                {"type": "wait", "seconds": 0.1},
                {"type": "set_blackboard", "key": "done", "value": false}
            ]}
        })),
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut seen = Vec::new();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
        let done = value(&runtime, "guard-tree", "done") == Some(BlackboardValue::Boolean(true));
        // No node runs on the tick the whole sequence succeeds.
        let path = running(&runtime, "guard-tree").unwrap_or_default();
        seen.push((path, done));
    }
    // Six ticks of 1/60 s make 0.1 s; each Wait resumes rather than restarts.
    let first = seen
        .iter()
        .position(|(path, _)| path == "root.children[2]")
        .unwrap();
    assert!((5..=7).contains(&first), "{seen:?}");
    assert!(seen[..first]
        .iter()
        .all(|(path, done)| path == "root.children[0]" && !done));
    assert!(seen[first].1, "Set Blackboard ran before the second Wait");
    let again = first
        + seen[first..]
            .iter()
            .position(|(path, _)| path == "root.children[0]")
            .unwrap();
    assert!((first + 5..=first + 7).contains(&again), "{seen:?}");
    assert!(!seen[again].1, "the sequence finished and started again");
}

#[test]
fn behavior_tree_a_failed_tick_leaves_the_tree_and_blackboard() {
    let mut scene = level();
    let mut object = agent(
        &mut scene,
        "guard",
        [0.0, 0.5, -4.0],
        r#"
        return {
            on_update = function(o, p, dt, host)
                local tree = host.self:component("BehaviorTree")
                if host.frame() == 3 then
                    tree:set("count", 5)
                    host.globals.invalid = function() end
                end
            end,
        }
    "#,
    );
    object.components.push(component(
        "guard-tree",
        Component::BehaviorTree(tree(json!({
            "blackboard": [
                {"name": "count", "type": "number", "value": 1},
                {"name": "post", "type": "vector", "value": [4.0, 0.0, -4.0]}
            ],
            "root": {"type": "sequence", "children": [
                {"type": "wait", "seconds": 0.03},
                {"type": "move_to", "key": "post"}
            ]}
        }))),
    ));
    scene.objects.push(object);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    let before = runtime.behavior_tree_states();
    assert_eq!(
        before["guard-tree"].running.as_deref(),
        Some("root.children[0]")
    );
    let at = runtime.object_translation("guard").unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("host.globals"), "{error:?}");
    assert_eq!(runtime.behavior_tree_states(), before);
    assert_eq!(runtime.object_translation("guard").unwrap(), at);
    let route = &runtime.component_world.as_ref().unwrap().nav.states;
    assert!(route
        .get("guard-nav")
        .is_none_or(|route| route.destination.is_none()));
}

#[test]
fn behavior_tree_reads_a_lua_set_in_the_same_tick() {
    let mut scene = level();
    let mut object = agent(
        &mut scene,
        "guard",
        [0.0, 0.5, -4.0],
        r#"
        return {
            on_update = function(o, p, dt, host)
                local tree = host.self:component("BehaviorTree")
                if host.frame() == 2 then
                    assert(tree:get("go") == false)
                    tree:set("go", true)
                    assert(tree:get("go") == true)
                    tree:set("goal", host.find("post"))
                    assert(tree:get("goal").id == "post")
                    tree:set("label", "seen")
                    tree:set("spot", {1, 2, 3})
                    assert(tree:get("spot")[3] == 3)
                end
                if host.frame() == 3 then
                    assert(tree:get("label") == "seen")
                    tree:set("label", nil)
                end
            end,
        }
    "#,
    );
    object.components.push(component(
        "guard-tree",
        Component::BehaviorTree(tree(json!({
            "blackboard": [
                {"name": "go", "type": "boolean", "value": false},
                {"name": "goal", "type": "object"},
                {"name": "label", "type": "text"},
                {"name": "spot", "type": "vector"}
            ],
            "root": {"type": "selector", "children": [
                {"type": "sequence", "children": [
                    {"type": "blackboard_is_set", "key": "goal"},
                    {"type": "move_to", "key": "goal"}
                ]},
                {"type": "wait", "seconds": 10.0}
            ]}
        }))),
    ));
    scene
        .objects
        .extend([object, marker("post", "post", [4.0, 0.0, -4.0])]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        running(&runtime, "guard-tree").as_deref(),
        Some("root.children[1]")
    );
    engine.step(&mut runtime).unwrap();
    // The tree read the goal the script set earlier in this tick.
    assert_eq!(
        running(&runtime, "guard-tree").as_deref(),
        Some("root.children[0].children[1]")
    );
    let route = &runtime.component_world.as_ref().unwrap().nav.states["guard-nav"];
    assert_eq!(route.destination, Some([4.0, 0.0, -4.0]));
    let snapshot = state(&runtime, "guard-tree");
    assert_eq!(
        snapshot.blackboard,
        vec![
            (
                "go".into(),
                BlackboardType::Boolean,
                Some(BlackboardValue::Boolean(true))
            ),
            (
                "goal".into(),
                BlackboardType::Object,
                Some(BlackboardValue::Text("post".into()))
            ),
            (
                "label".into(),
                BlackboardType::Text,
                Some(BlackboardValue::Text("seen".into()))
            ),
            (
                "spot".into(),
                BlackboardType::Vector,
                Some(BlackboardValue::Vector([1.0, 2.0, 3.0]))
            ),
        ]
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(value(&runtime, "guard-tree", "label"), None);
}

#[test]
fn behavior_tree_two_runs_give_the_same_positions() {
    let run = || {
        let scene = patrol_scene();
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut path = Vec::new();
        for _ in 0..600 {
            engine.step(&mut runtime).unwrap();
            path.push((
                runtime.object_translation("guard").unwrap(),
                running(&runtime, "guard-tree"),
            ));
        }
        path
    };
    let first = run();
    assert_eq!(run(), first);
}

#[test]
fn behavior_tree_lua_refuses_a_wrong_type_or_an_unknown_key() {
    for (call, expected) in [
        (
            r#"tree:set("go", 1)"#,
            "key go needs a boolean value or nil",
        ),
        (
            r#"tree:set("missing", 1)"#,
            "the blackboard has no key missing",
        ),
        (
            r#"tree:get("missing")"#,
            "the blackboard has no key missing",
        ),
    ] {
        let mut scene = level();
        let mut object = agent(
            &mut scene,
            "guard",
            [0.0, 0.5, -4.0],
            &format!(
                r#"return {{ on_update = function(o, p, dt, host)
                    local tree = host.self:component("BehaviorTree")
                    {call}
                end }}"#
            ),
        );
        object.components.push(component(
            "guard-tree",
            Component::BehaviorTree(tree(json!({
                "blackboard": [{"name": "go", "type": "boolean"}]
            }))),
        ));
        scene.objects.push(object);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(expected), "{error:?}");
    }
}

#[test]
#[ignore = "release performance benchmark: bake and 100 Behavior Trees"]
fn bench_100_behavior_trees() {
    let mut scene = bench_level();
    for index in 0..50 {
        let lane = index as f32 * 0.9 - 22.0;
        let west = format!("west-{index:02}");
        let east = format!("east-{index:02}");
        scene.objects.extend([
            marker(&west, &west, [-23.0, 0.0, lane]),
            marker(&east, &east, [23.0, 0.0, lane]),
        ]);
        for (side, x) in [("west", -23.0), ("east", 23.0)] {
            let id = format!("agent-{side}-{index:02}");
            scene.objects.push(guard(
                &id,
                [x, 0.5, lane],
                tree(json!({
                    "blackboard": [{"name": "target", "type": "object"}],
                    "root": {"type": "selector", "children": [
                        {"type": "sequence", "children": [
                            {"type": "can_see", "tag": "visitor", "distance": 6.0, "store": "target"},
                            {"type": "move_to", "key": "target"}
                        ]},
                        {"type": "sequence", "children": [
                            {"type": "move_to_tag", "tag": east},
                            {"type": "move_to_tag", "tag": west}
                        ]}
                    ]}
                })),
            ));
        }
    }
    scene
        .objects
        .push(marker("visitor", "visitor", [0.0, 0.0, 30.0]));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let start = Instant::now();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let prep_ms = start.elapsed().as_secs_f64() * 1_000.0;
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
    println!(
        "Behavior Tree bench: prepare {prep_ms:.2} ms; bake + 100 paths {first_ms:.2} ms; 600 ticks median {median:.3} ms, p99 {p99:.3} ms"
    );
    assert_eq!(runtime.behavior_tree_states().len(), 100);
    assert!(median <= 0.5, "median tick {median:.3} ms");
}
