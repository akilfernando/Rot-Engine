//! Find Spot and `host.nav.sample`: which points are looked at, how they are
//! scored, how often, and what the search does without budget.
use std::sync::Arc;

use rot_scene::behavior_tree::{BehaviorTree, BlackboardValue};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::navigation::NavAgent;
use serde_json::{json, Value};

use crate::behavior_tree::SpotReport;
use crate::navigation_tests::{agent, level};
use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, Runtime};

/// An agent whose whole tree is one Find Spot, 0.5 above the ground.
fn seeker(id: &str, [x, z]: [f32; 2], node: Value) -> ObjectNode {
    let mut spot = json!({"type": "find_spot", "store": "at", "radius": 8.0, "interval": 600.0});
    for (key, value) in node.as_object().unwrap() {
        spot[key] = value.clone();
    }
    let tree: BehaviorTree = serde_json::from_value(json!({
        "blackboard": [{"name": "at", "type": "vector"}],
        "root": spot
    }))
    .unwrap();
    tree.validate().unwrap();
    let mut object = box_object(id, [x, 0.5, z], [0.3, 0.5, 0.3], None);
    for (kind, name) in [
        (Component::NavAgent(NavAgent::default()), "nav"),
        (Component::BehaviorTree(tree), "tree"),
    ] {
        object.components.push(ComponentInstance {
            id: format!("{id}-{name}"),
            enabled: true,
            kind,
        });
    }
    object
}

/// A tagged object without a collider, 0.5 above the ground.
fn tagged(tag: &str, [x, z]: [f32; 2]) -> ObjectNode {
    let mut object = box_object(tag, [x, 0.5, z], [0.1; 3], None);
    object
        .components
        .retain(|part| !matches!(part.kind, Component::Collider { .. }));
    object.tags.push(tag.into());
    object
}

fn with(mut scene: ComponentScene, objects: Vec<ObjectNode>) -> ComponentScene {
    scene.objects.extend(objects);
    scene
}

fn start(scene: &ComponentScene) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(scene, 0).unwrap();
    (engine, runtime)
}

fn report(runtime: &Runtime, id: &str) -> Option<Arc<SpotReport>> {
    let state = runtime
        .behavior_tree_states()
        .remove(&format!("{id}-tree"))
        .unwrap();
    let (path, report) = state.spots.into_iter().next()?;
    assert_eq!(path, "root");
    Some(report)
}

fn stored(runtime: &Runtime, id: &str) -> Option<[f64; 3]> {
    match &runtime.behavior_tree_states()[&format!("{id}-tree")].blackboard[0].2 {
        Some(BlackboardValue::Vector(at)) => Some(*at),
        None => None,
        other => panic!("{other:?}"),
    }
}

/// What the seeker finds in the first tick, and what it stored.
fn find(scene: &ComponentScene) -> (Arc<SpotReport>, Option<[f64; 3]>) {
    let (mut engine, mut runtime) = start(scene);
    engine.step(&mut runtime).unwrap();
    let report = report(&runtime, "seeker").expect("it looked");
    let chosen = report.best.map(|best| report.candidates[best].position);
    assert_eq!(chosen, stored(&runtime, "seeker"));
    (report, chosen)
}

#[test]
fn find_spot_takes_a_hidden_place_behind_the_wall_over_a_nearer_open_one() {
    // The guard and the seeker are both south of the wall along z = 0.
    let place = |rules: Value| {
        with(
            level(),
            vec![
                tagged("guard", [0.0, -8.0]),
                seeker("seeker", [0.0, -3.0], json!({ "rules": rules })),
            ],
        )
    };
    let near = json!({"type": "agent_distance", "prefer": "near"});
    let (_, open) = find(&place(json!([near])));
    assert_eq!(open, Some([0.0, 0.0, -3.0]), "its own place is nearest");
    let (report, hidden) = find(&place(json!([
        near,
        {"type": "hidden_from", "tag": "guard"}
    ])));
    let hidden = hidden.unwrap();
    assert!(hidden[2] > 0.5, "behind the wall: {hidden:?}");
    // Only points the wall hides from the guard passed.
    let passed: Vec<_> = report
        .candidates
        .iter()
        .filter(|point| point.score.is_some())
        .collect();
    assert!(!passed.is_empty() && passed.len() < report.candidates.len());
    assert!(passed.iter().all(|point| point.position[2] > 0.5));
    // And of those, none is nearer the seeker.
    let away = |[x, _, z]: [f64; 3]| x.hypot(z + 3.0);
    assert!(passed
        .iter()
        .all(|point| away(point.position) >= away(hidden) - 1e-9));
}

#[test]
fn find_spot_fails_when_no_point_passes() {
    // Nothing on the open floor hides anything.
    let mut open = base_scene();
    open.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [10.0, 0.5, 10.0],
        None,
    ));
    let (report, spot) = find(&with(
        open,
        vec![
            tagged("guard", [0.0, 5.0]),
            seeker(
                "seeker",
                [0.0, 0.0],
                json!({"rules": [{"type": "hidden_from", "tag": "guard"}]}),
            ),
        ],
    ));
    assert_eq!(spot, None);
    assert_eq!(report.candidates.len(), 61);
    // No object has the tag: nothing sees a spot, and every spot is hidden.
    let alone = |kind: &str| {
        find(&with(
            level(),
            vec![seeker(
                "seeker",
                [0.0, -3.0],
                json!({"rules": [{"type": kind, "tag": "nobody"}]}),
            )],
        ))
        .1
    };
    assert_eq!(alone("visible_to"), None);
    assert_eq!(alone("hidden_from"), Some([0.0, 0.0, -3.0]));
}

#[test]
fn find_spot_leaves_out_points_it_cannot_reach() {
    // The lamp is in a closed room; the only points it sees are in there.
    let scene = with(
        level(),
        vec![
            tagged("lamp", [7.0, 7.0]),
            seeker(
                "seeker",
                [3.0, 7.0],
                json!({"radius": 6.0, "count": 256, "rules": [
                    {"type": "tag_distance", "tag": "lamp"},
                    {"type": "visible_to", "tag": "lamp"}
                ]}),
            ),
        ],
    );
    let (report, spot) = find(&scene);
    assert_eq!(spot, None);
    assert!(report.candidates.len() > 100);
    for point in &report.candidates {
        let [x, y, z] = point.position;
        assert!(
            !((5.0..=9.0).contains(&x) && (5.0..=9.0).contains(&z)),
            "{point:?} is in the room or on its walls"
        );
        assert!(y.abs() < 1e-6, "{point:?} is not on the floor");
    }
}

#[test]
fn find_spot_scores_by_weight_and_a_tie_goes_to_the_first_point() {
    let scene = |rules: Value| {
        with(
            level(),
            vec![
                tagged("post", [3.0, -5.0]),
                seeker(
                    "seeker",
                    [0.0, -5.0],
                    json!({"radius": 2.0, "count": 5, "rules": rules}),
                ),
            ],
        )
    };
    // The point under the agent, then south, west, east and north of it.
    let (report, spot) = find(&scene(json!([{"type": "agent_distance", "prefer": "far"}])));
    let points: Vec<_> = report.candidates.iter().map(|c| c.position).collect();
    assert_eq!(
        points,
        [
            [0.0, 0.0, -5.0],
            [0.0, 0.0, -7.0],
            [-2.0, 0.0, -5.0],
            [2.0, 0.0, -5.0],
            [0.0, 0.0, -3.0]
        ]
    );
    let scores: Vec<_> = report.candidates.iter().map(|c| c.score.unwrap()).collect();
    assert_eq!(scores, [0.0, 1.0, 1.0, 1.0, 1.0]);
    assert_eq!(spot, Some([0.0, 0.0, -7.0]));
    // Distance to the post: 1 at the nearest point, 0 at the farthest.
    let near = json!({"type": "tag_distance", "tag": "post"});
    let far = json!({"type": "tag_distance", "tag": "post", "prefer": "far", "weight": 3.0});
    assert_eq!(find(&scene(json!([near]))).1, Some([2.0, 0.0, -5.0]));
    let (report, spot) = find(&scene(json!([near, far])));
    assert_eq!(spot, Some([-2.0, 0.0, -5.0]), "the heavier rule wins");
    assert_eq!(report.candidates[2].score, Some(3.0));
    assert_eq!(report.candidates[3].score, Some(1.0));
    // Rules that are not required only add to the score.
    let (report, _) = find(&scene(json!([
        {"type": "hidden_from", "tag": "post", "required": false, "weight": 2.0},
        {"type": "visible_to", "tag": "post", "required": false, "weight": 0.5}
    ])));
    assert!(report.candidates.iter().all(|c| c.score == Some(0.5)));
}

#[test]
fn find_spot_keeps_its_answer_for_the_interval() {
    let mut scene = level();
    // The post walks away; the answer follows it only at each interval.
    let mut post = agent(
        &mut scene,
        "post",
        [-3.0, 0.5, -5.0],
        "return { on_update = function(o) \
         o.translation = {o.translation[1] + 0.1, 0.5, -5} end }",
    );
    post.tags.push("post".into());
    let node = json!({"radius": 4.0, "interval": 0.5,
        "rules": [{"type": "tag_distance", "tag": "post"}]});
    let scene = with(scene, vec![post, seeker("seeker", [0.0, -5.0], node)]);
    let (mut engine, mut runtime) = start(&scene);
    let mut searches: Vec<(usize, Arc<SpotReport>)> = Vec::new();
    for tick in 1..=90 {
        engine.step(&mut runtime).unwrap();
        let now = report(&runtime, "seeker").unwrap();
        if searches
            .last()
            .is_none_or(|(_, last)| !Arc::ptr_eq(last, &now))
        {
            searches.push((tick, now));
        }
        assert_eq!(
            stored(&runtime, "seeker"),
            searches.last().map(|(_, last)| {
                last.candidates[last.best.expect("a point is nearest")].position
            })
        );
    }
    let ticks: Vec<_> = searches.iter().map(|(tick, _)| *tick).collect();
    assert_eq!(ticks, [1, 31, 61], "once every half second");
}

#[test]
fn find_spot_waits_for_budget_and_looks_when_there_is_some() {
    let mut scene = level();
    let greedy = agent(
        &mut scene,
        "greedy",
        [8.0, 0.5, -8.0],
        "return { on_update = function(_, _, _, host) if host.frame() <= 3 then \
         for _ = 1, 30 do host.nav.nearest({900, 0, 900}, 50) end end end }",
    );
    let scene = with(
        scene,
        vec![
            greedy,
            seeker(
                "seeker",
                [0.0, -5.0],
                json!({"rules": [{"type": "agent_distance"}]}),
            ),
        ],
    );
    let (mut engine, mut runtime) = start(&scene);
    for tick in 1..=4 {
        engine.step(&mut runtime).unwrap();
        let running = runtime.behavior_tree_states()["seeker-tree"]
            .running
            .clone();
        if tick <= 3 {
            assert_eq!(running.as_deref(), Some("root"), "tick {tick}: it waits");
            assert!(report(&runtime, "seeker").is_none(), "nothing half done");
            assert_eq!(stored(&runtime, "seeker"), None);
        } else {
            assert_eq!(running, None);
            assert_eq!(stored(&runtime, "seeker"), Some([0.0, 0.0, -5.0]));
        }
    }
}

/// With one sight rule each, 32 agents look in the same tick. With two they
/// need more than a tick's budget, and those left look in the next. The time
/// is printed, not judged.
#[test]
fn find_spot_for_32_agents_shares_the_ticks_budget() {
    let hidden = json!({"type": "hidden_from", "tag": "guard"});
    let visible = json!({"type": "visible_to", "tag": "guard", "required": false});
    let agents = |rules: Option<Value>| {
        let mut scene = with(level(), vec![tagged("guard", [0.0, -8.0])]);
        for index in 0..32 {
            let at = [
                (index % 8) as f32 * 2.0 - 7.0,
                (index / 8) as f32 * 1.5 - 8.0,
            ];
            let used = rules.clone();
            let used = used.unwrap_or_else(|| json!([{"type": "agent_distance"}]));
            let mut object = seeker(
                &format!("agent-{index}"),
                at,
                json!({"rules": used, "interval": 1.0}),
            );
            if rules.is_none() {
                for part in &mut object.components {
                    if let Component::BehaviorTree(tree) = &mut part.kind {
                        *tree = BehaviorTree::default();
                    }
                }
            }
            scene.objects.push(object);
        }
        scene
    };
    // How many agents have looked after each of three ticks, and the time.
    let play = |rules: Option<Value>| {
        let (mut engine, mut runtime) = start(&agents(rules));
        let mut step = || {
            let begun = std::time::Instant::now();
            engine.step(&mut runtime).unwrap();
            let time = begun.elapsed();
            let looked = (0..32)
                .filter(|index| report(&runtime, &format!("agent-{index}")).is_some())
                .count();
            (looked, time)
        };
        let first = [step(), step(), step()];
        // They look again a second on, when the ground is already read.
        for _ in 3..60 {
            step();
        }
        let again = [step(), step(), step()].map(|(_, time)| time);
        println!("  ticks 1 to 3 {first:?}, ticks 61 to 63 {again:?}");
        first
    };
    println!("Find Spot, 32 agents, 61 points; agents that have looked and time, by tick:");
    println!("  without a tree, then with one sight rule, then with two");
    play(None);
    let one = play(Some(json!([{"type": "agent_distance"}, hidden])));
    let two = play(Some(json!([{"type": "agent_distance"}, hidden, visible])));
    assert_eq!(one[0].0, 32, "one sight rule fits a tick");
    assert!((1..32).contains(&two[0].0), "two do not: {}", two[0].0);
    assert_eq!(two[1].0, 32, "the rest look in the next");
}

#[test]
fn find_spot_two_runs_are_the_same() {
    let scene = with(
        level(),
        vec![
            tagged("guard", [1.3, -8.0]),
            seeker(
                "seeker",
                [0.7, -3.1],
                json!({"count": 200, "rules": [
                    {"type": "agent_distance", "weight": 0.3},
                    {"type": "tag_distance", "tag": "guard", "prefer": "far", "weight": 0.7},
                    {"type": "hidden_from", "tag": "guard", "required": false}
                ]}),
            ),
        ],
    );
    let bits = |report: &SpotReport| -> Vec<_> {
        report
            .candidates
            .iter()
            .map(|c| (c.position.map(f64::to_bits), c.score.map(f64::to_bits)))
            .collect()
    };
    let (first, spot) = find(&scene);
    let (second, again) = find(&scene);
    assert_eq!(bits(&first), bits(&second));
    assert_eq!((first.best, spot), (second.best, again));
}

#[test]
fn nav_sample_gives_scripts_the_points_find_spot_looks_at() {
    let mut scene = level();
    let asker = agent(
        &mut scene,
        "asker",
        [8.0, 0.5, -8.0],
        r#"return { on_update = function(_, _, _, host)
            if host.frame() ~= 1 then return end
            local points = host.nav.sample({3, 0.5, 7}, 6, 100)
            for _, p in ipairs(points) do
                host.log(string.format("%.17g %.17g %.17g", p[1], p[2], p[3]))
            end
            host.log("none " .. #host.nav.sample({500, 0, 500}, 6, 100))
            for _ = 1, 30 do host.nav.nearest({900, 0, 900}, 50) end
            host.log("spent " .. tostring(host.nav.sample({3, 0.5, 7}, 6, 100)))
        end }"#,
    );
    let scene = with(
        scene,
        vec![
            asker,
            seeker(
                "seeker",
                [3.0, 7.0],
                json!({"radius": 6.0, "count": 100, "rules": [{"type": "agent_distance"}]}),
            ),
        ],
    );
    let (mut engine, mut runtime) = start(&scene);
    let mut logs = Vec::new();
    for _ in 0..2 {
        engine.step(&mut runtime).unwrap();
        logs.extend(runtime.script_logs().iter().map(|log| log.message.clone()));
    }
    let expected: Vec<_> = report(&runtime, "seeker")
        .unwrap()
        .candidates
        .iter()
        .map(|c| {
            let [x, y, z] = c.position;
            [x, y, z]
        })
        .collect();
    let sampled: Vec<[f64; 3]> = logs[..expected.len()]
        .iter()
        .map(|line| {
            let mut parts = line.split(' ').map(|part| part.parse().unwrap());
            std::array::from_fn(|_| parts.next().unwrap())
        })
        .collect();
    assert_eq!(sampled, expected);
    assert_eq!(logs[expected.len()], "none 0");
    assert!(logs.iter().any(|log| log == "spent nil"), "{logs:?}");
}

#[test]
fn nav_sample_refuses_bad_arguments_by_name() {
    for (arguments, message) in [
        ("{0, 0}, 5, 10", "center must be a table {x, y, z}"),
        ("{0, 0, 0}, 0, 10", "radius must be a number above 0"),
        ("{0, 0, 0}, 101, 10", "at most 100"),
        (
            "{0, 0, 0}, 5, 4",
            "count must be a whole number from 5 to 256",
        ),
        ("{0, 0, 0}, 5, 10.5", "count must be a whole number"),
        (
            "{0, 0, 0}, 5, 10, {speed = 2}",
            "options take radius or agent",
        ),
    ] {
        let mut scene = level();
        let asker = agent(
            &mut scene,
            "asker",
            [0.0, 0.5, -5.0],
            &format!(
                "return {{ on_update = function(_, _, _, host) \
                 host.nav.sample({arguments}) end }}"
            ),
        );
        scene.objects.push(asker);
        let (mut engine, mut runtime) = start(&scene);
        let error = engine.step(&mut runtime).unwrap_err().message;
        assert!(
            error.contains("host.nav.sample: ") && error.contains(message),
            "{arguments}: {error}"
        );
    }
}
