//! `host.ai.noise` and Heard Noise: who hears a noise, when, and for how
//! long.
use rot_scene::behavior_tree::{BehaviorTree, BlackboardValue};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::navigation::NavAgent;
use serde_json::{json, Value};

use crate::navigation_tests::{agent, level};
use crate::physics::tests::box_object;
use crate::{Engine, Limits, Runtime};

const HEARD: &str = "root.children[0].children[1]";

/// `{id}`-tree waits in its first branch while Heard Noise succeeds and in
/// its second otherwise; the noise's position goes to `at`.
fn ears(id: &str, heard: Value) -> [ComponentInstance; 1] {
    let mut node = json!({"type": "heard_noise", "store": "at"});
    for (key, value) in heard.as_object().unwrap() {
        node[key] = value.clone();
    }
    let tree: BehaviorTree = serde_json::from_value(json!({
        "blackboard": [{"name": "at", "type": "vector"}],
        "root": {"type": "selector", "children": [
            {"type": "sequence", "children": [node, {"type": "wait", "seconds": 600.0}]},
            {"type": "wait", "seconds": 600.0}
        ]}
    }))
    .unwrap();
    tree.validate().unwrap();
    [ComponentInstance {
        id: format!("{id}-tree"),
        enabled: true,
        kind: Component::BehaviorTree(tree),
    }]
}

fn listener(id: &str, at: [f32; 3], heard: Value) -> ObjectNode {
    let mut object = box_object(id, at, [0.3, 0.5, 0.3], None);
    object.components.push(ComponentInstance {
        id: format!("{id}-nav"),
        enabled: true,
        kind: Component::NavAgent(NavAgent::default()),
    });
    object.components.extend(ears(id, heard));
    object
}

/// The level with a script that runs `body` each tick, with `host` and
/// `frame`, between the two listener lists in scene order.
fn scene(before: Vec<ObjectNode>, body: &str, after: Vec<ObjectNode>) -> ComponentScene {
    scripted(
        before,
        &format!(
            "return {{ on_update = function(_, _, _, host) \
             local frame = host.frame(); {body} end }}"
        ),
        after,
    )
}

fn scripted(before: Vec<ObjectNode>, script: &str, after: Vec<ObjectNode>) -> ComponentScene {
    let mut scene = level();
    scene.objects.extend(before);
    let maker = agent(&mut scene, "maker", [8.0, 0.5, -8.0], script);
    scene.objects.push(maker);
    scene.objects.extend(after);
    scene
}

struct Play {
    engine: Engine,
    runtime: Runtime,
    logs: Vec<String>,
}

impl Play {
    fn new(scene: &ComponentScene) -> Self {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let runtime = engine.reset_component(scene, 0).unwrap();
        Self {
            engine,
            runtime,
            logs: Vec::new(),
        }
    }

    fn step(&mut self) {
        self.engine.step(&mut self.runtime).unwrap();
        self.logs.extend(
            self.runtime
                .script_logs()
                .iter()
                .map(|log| log.message.clone()),
        );
    }

    /// Whether the listener's Heard Noise succeeded in the last tick, and
    /// where it says the noise was.
    fn hears(&self, id: &str) -> Option<[f64; 3]> {
        let state = &self.runtime.behavior_tree_states()[&format!("{id}-tree")];
        (state.running.as_deref() == Some(HEARD)).then(|| match state.blackboard[0].2 {
            Some(BlackboardValue::Vector(at)) => at,
            ref other => panic!("no position: {other:?}"),
        })
    }

    /// The ticks, from 1, in which `id` heard something.
    fn ticks(&mut self, ids: &[&str], ticks: usize) -> Vec<Vec<usize>> {
        let mut heard = vec![Vec::new(); ids.len()];
        for tick in 1..=ticks {
            self.step();
            for (id, heard) in ids.iter().zip(&mut heard) {
                if self.hears(id).is_some() {
                    heard.push(tick);
                }
            }
        }
        heard
    }
}

const GUARD: [f32; 3] = [0.0, 0.5, -5.0];

#[test]
fn heard_noise_inside_the_radius_through_a_wall_and_not_outside() {
    let one_tick = json!({"memory": 0.0});
    let scene = scene(
        vec![
            listener("near", GUARD, one_tick.clone()),
            // Behind the level's wall: walls do not stop a noise.
            listener("behind", [0.0, 0.5, 2.0], one_tick.clone()),
            listener("far", [-9.0, 0.5, -5.0], one_tick),
        ],
        "if frame == 2 then host.ai.noise({0, 0.5, -2}, 4) end",
        vec![],
    );
    let mut play = Play::new(&scene);
    assert_eq!(
        play.ticks(&["near", "behind", "far"], 4),
        [vec![2], vec![2], vec![]],
        "in the tick that made it, the edge of the radius included"
    );
    let state = &play.runtime.behavior_tree_states()["near-tree"];
    assert_eq!(
        state.blackboard[0].2,
        Some(BlackboardValue::Vector([0.0, 0.5, -2.0])),
        "the stored position stays after the noise is gone"
    );
}

#[test]
fn heard_noise_takes_only_its_tag_when_it_has_one() {
    let scene = scene(
        vec![
            listener("any", GUARD, json!({"memory": 0.0})),
            listener("glass", GUARD, json!({"memory": 0.0, "tag": "glass"})),
        ],
        r#"if frame == 1 then host.ai.noise({0, 0, -4}, 5) end
           if frame == 2 then host.ai.noise({0, 0, -4}, 5, "step") end
           if frame == 3 then host.ai.noise({0, 0, -4}, 5, "glass") end"#,
        vec![],
    );
    let heard = Play::new(&scene).ticks(&["any", "glass"], 4);
    assert_eq!(heard, [vec![1, 2, 3], vec![3]]);
}

#[test]
fn heard_noise_memory_runs_out_and_a_new_noise_renews_it() {
    let scene = scene(
        vec![
            // Three ticks of memory, and the default five seconds.
            listener("short", GUARD, json!({"memory": 0.05})),
            listener("long", GUARD, json!({})),
        ],
        "if frame == 2 or frame == 4 or frame == 10 then \
         host.ai.noise({frame, 0, -5}, 20) end",
        vec![],
    );
    let mut play = Play::new(&scene);
    let heard = play.ticks(&["short", "long"], 330);
    assert_eq!(heard[0], [2, 3, 4, 5, 6, 7, 10, 11, 12, 13]);
    assert_eq!(heard[1], (2..=310).collect::<Vec<_>>());
}

#[test]
fn heard_noise_the_nearest_wins_then_the_first_made_and_a_later_tick_replaces_it() {
    let scene = scene(
        vec![listener("guard", GUARD, json!({}))],
        "if frame == 1 then \
           host.ai.noise({4, 0.5, -5}, 20); host.ai.noise({2, 0.5, -5}, 20); \
           host.ai.noise({-2, 0.5, -5}, 20) end \
         if frame == 3 then host.ai.noise({6, 0.5, -5}, 20) end",
        vec![],
    );
    let mut play = Play::new(&scene);
    play.step();
    assert_eq!(play.hears("guard"), Some([2.0, 0.5, -5.0]));
    play.step();
    assert_eq!(play.hears("guard"), Some([2.0, 0.5, -5.0]));
    play.step();
    assert_eq!(play.hears("guard"), Some([6.0, 0.5, -5.0]));
}

#[test]
fn heard_noise_past_the_limit_is_dropped_with_one_warning() {
    let scene = scene(
        vec![listener("guard", GUARD, json!({"memory": 0.0}))],
        // 255 out of earshot, then one more that fits and one that does not.
        r#"for i = 1, 255 do host.ai.noise({900, 0, 0}, 1) end
           if frame == 1 then host.ai.noise({900, 0, 0}, 1) end
           host.ai.noise({0, 0, -5}, 5)
           host.ai.noise({0, 0, -4}, 50)"#,
        vec![],
    );
    let mut play = Play::new(&scene);
    assert_eq!(play.ticks(&["guard"], 3), [vec![2, 3]]);
    assert_eq!(play.hears("guard"), Some([0.0, 0.0, -5.0]));
    let warnings: Vec<_> = play
        .logs
        .iter()
        .filter(|log| log.contains("at most 256 noises"))
        .collect();
    assert_eq!(warnings.len(), 1, "{:?}", play.logs);
}

/// Every place a script can make a noise from: each tree hears it in one
/// tick, the same one, wherever it is in the scene.
#[test]
fn heard_noise_reaches_every_tree_exactly_once_from_any_callback() {
    let once = json!({"memory": 0.0});
    let noise = "host.ai.noise({0, 0, 0}, 100)";
    for (place, script, tick) in [
        (
            "on_start",
            format!("return {{ on_start = function(_, _, host) {noise} end }}"),
            1,
        ),
        (
            "on_update",
            format!(
                "return {{ on_update = function(_, _, _, host) \
                 if host.frame() == 2 then {noise} end end }}"
            ),
            2,
        ),
        (
            "on_late_update",
            format!(
                "return {{ on_late_update = function(_, _, _, host) \
                 if host.frame() == 2 then {noise} end end }}"
            ),
            2,
        ),
        // Trees are already running, so all of them hear it next tick.
        (
            "a Script Task",
            format!(
                "return {{ functions = {{ shout = function(_, host) \
                 if host.frame() == 2 then {noise} end return \"running\" end }} }}"
            ),
            3,
        ),
        // Time stands still when it is made, so it waits for the next tick.
        (
            "a coroutine at time scale 0",
            format!(
                "return {{ on_start = function(_, _, host) host.start_coroutine(function() \
                 host.wait_frames(1) host.set_time_scale(0) host.wait_unscaled(0.05) \
                 {noise} host.wait_unscaled(0.05) host.set_time_scale(1) end) end }}"
            ),
            0,
        ),
    ] {
        let mut scene = scripted(
            vec![listener("first", GUARD, once.clone())],
            &script,
            vec![listener("last", GUARD, once.clone())],
        );
        if script.contains("shout") {
            let maker = scene.objects.iter_mut().find(|o| o.id == "maker").unwrap();
            maker.components.push(ComponentInstance {
                id: "maker-tree".into(),
                enabled: true,
                kind: Component::BehaviorTree(
                    serde_json::from_value(
                        json!({"root": {"type": "script_task", "function": "shout"}}),
                    )
                    .unwrap(),
                ),
            });
        }
        let mut play = Play::new(&scene);
        let mut heard = [0, 0];
        for step in 1..=30 {
            play.step();
            let now = ["first", "last"].map(|id| play.hears(id).is_some());
            assert_eq!(now[0], now[1], "{place}: both in the same tick");
            // A tick with no game time runs no tree, so the state it shows is
            // the last one's; count changes, not repeats.
            if tick > 0 && now[0] {
                assert_eq!(step, tick, "{place}");
            }
            for (heard, now) in heard.iter_mut().zip(now) {
                *heard += usize::from(now);
            }
        }
        assert_eq!(heard, [1, 1], "{place}: {:?}", play.logs);
    }
}

#[test]
fn heard_noise_is_not_heard_by_an_inactive_agent_nor_remembered_by_it() {
    let scene = scene(
        vec![listener("guard", GUARD, json!({}))],
        r#"local guard = host.find("guard")
           if frame == 1 then guard:set_enabled(false); host.ai.noise({0, 0, -5}, 5) end
           if frame == 3 then guard:set_enabled(true) end
           if frame == 5 then host.ai.noise({0, 0, -5}, 5) end
           if frame == 7 then guard:set_enabled(false) end
           if frame == 9 then guard:set_enabled(true) end"#,
        vec![],
    );
    let heard = Play::new(&scene).ticks(&["guard"], 14);
    assert_eq!(heard, [vec![5, 6]]);
}

#[test]
fn a_reset_forgets_noises() {
    let scene = scene(
        vec![listener("guard", GUARD, json!({}))],
        "if frame == 1 then host.ai.noise({0, 0, -5}, 5) end",
        vec![],
    );
    let mut play = Play::new(&scene);
    play.step();
    assert!(play.hears("guard").is_some());
    let quiet = scripted(
        vec![listener("guard", GUARD, json!({}))],
        "return { on_update = function() end }",
        vec![],
    );
    play.runtime = play.engine.reset_component(&quiet, 1).unwrap();
    assert_eq!(play.ticks(&["guard"], 5), [Vec::<usize>::new()]);
}

#[test]
fn heard_noise_two_runs_are_the_same() {
    let scene = scene(
        vec![
            listener("one", GUARD, json!({"memory": 0.3})),
            listener(
                "two",
                [-4.0, 0.5, 3.0],
                json!({"memory": 0.1, "tag": "step"}),
            ),
        ],
        r#"if frame % 7 == 0 then host.ai.noise({frame % 5, 0, -frame % 9}, 6, "step") end
           if frame % 11 == 0 then host.ai.noise({-frame % 6, 0, 1}, 5) end"#,
        vec![],
    );
    let run = || {
        let mut play = Play::new(&scene);
        (0..240)
            .map(|_| {
                play.step();
                play.runtime.behavior_tree_states()
            })
            .collect::<Vec<_>>()
    };
    let first = run();
    assert!(first == run());
}

#[test]
fn noise_refuses_bad_arguments_by_name() {
    for (call, message) in [
        (
            "host.ai.noise({0, 0}, 5)",
            "host.ai.noise: position must be a table {x, y, z}",
        ),
        (
            "host.ai.noise({0, 0/0, 0}, 5)",
            "host.ai.noise: position must be a table {x, y, z}",
        ),
        (
            "host.ai.noise({0, 0, 0}, -1)",
            "host.ai.noise: radius must be a number from 0",
        ),
        (
            "host.ai.noise({0, 0, 0})",
            "host.ai.noise: radius must be a number from 0",
        ),
        (
            "host.ai.noise({0, 0, 0}, 5, \" glass\")",
            "host.ai.noise: tag must be a string",
        ),
    ] {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine
            .reset_component(&scene(vec![], call, vec![]), 0)
            .unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
    }
}
