//! AI Controllers over real physics, Lua, and the Play transaction.
use std::time::Instant;

use rot_scene::ai_controller::{AiAction, AiCondition, AiController, AiState, AiTransition};
use rot_scene::component_scene::{Component, ComponentInstance, ObjectNode};
use rot_scene::navigation::NavAgent;

use super::{agent, bench_level, box_object, level};
use crate::{Engine, Limits, LiveComponentPatch, Runtime};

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

fn transition(target: &str, condition: AiCondition) -> AiTransition {
    AiTransition {
        target: target.into(),
        condition,
    }
}

fn state(id: &str, tag: Option<&str>, transitions: Vec<AiTransition>) -> AiState {
    AiState {
        id: id.into(),
        name: id.into(),
        action: tag.map_or(AiAction::Wait, |tag| AiAction::MoveTo { tag: tag.into() }),
        transitions,
    }
}

fn controller(id: &str, entry: &str, states: Vec<AiState>) -> ComponentInstance {
    component(
        format!("{id}-ai"),
        Component::AiController(AiController {
            entry: entry.into(),
            states,
        }),
    )
}

fn guard(id: &str, at: [f32; 3], entry: &str, states: Vec<AiState>) -> ObjectNode {
    let mut object = box_object(id, at, [0.3, 0.5, 0.3], None);
    object.components.push(component(
        format!("{id}-nav"),
        Component::NavAgent(NavAgent::default()),
    ));
    object.components.push(controller(id, entry, states));
    object
}

fn current(runtime: &Runtime, id: &str) -> Option<String> {
    runtime.ai_controller_states().remove(id)
}

fn requests(runtime: &Runtime) -> [u64; 2] {
    runtime.component_world.as_ref().unwrap().ai.requests
}

fn route<'a>(runtime: &'a Runtime, id: &str) -> &'a crate::navigation::NavAgentState {
    &runtime.component_world.as_ref().unwrap().nav.states[id]
}

#[test]
fn ai_patrol_passes_the_wall_on_both_legs_then_pursues_and_returns() {
    let mut scene = level();
    scene.objects.extend([
        marker("north", "north", [0.0, 0.0, 4.0]),
        marker("south", "south", [0.0, 0.0, -4.0]),
        marker("visitor", "visitor", [3.0, 0.0, 4.0]),
    ]);
    scene.objects.last_mut().unwrap().enabled = false;
    let acquire = || AiCondition::TargetWithin {
        tag: "visitor".into(),
        distance: 18.0,
    };
    scene.objects.push(guard(
        "guard",
        [0.0, 0.5, -4.0],
        "north",
        vec![
            state(
                "north",
                Some("north"),
                vec![
                    transition("chase", acquire()),
                    transition("south", AiCondition::Arrived),
                ],
            ),
            state(
                "south",
                Some("south"),
                vec![
                    transition("chase", acquire()),
                    transition("north", AiCondition::Arrived),
                ],
            ),
            state(
                "chase",
                Some("visitor"),
                vec![transition("north", AiCondition::Unreachable)],
            ),
        ],
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert!(!runtime.is_static_component());
    assert!(runtime.ai_controller_states().is_empty());
    let mut crossed = [false; 2];
    let mut previous: f32 = -4.0;
    let mut north = false;
    let mut activated = false;
    for _ in 0..800 {
        engine.step(&mut runtime).unwrap();
        let [x, y, z] = runtime.object_translation("guard").unwrap();
        assert_eq!(y, 0.5);
        assert!(
            !(x.abs() < 6.2 && z.abs() < 0.7),
            "guard intersected the wall at {x},{z}"
        );
        if previous < 0.0 && z >= 0.0 {
            assert!(x.abs() >= 6.2);
            crossed[0] = true;
        } else if previous > 0.0 && z <= 0.0 {
            assert!(x.abs() >= 6.2);
            crossed[1] = true;
        }
        previous = z;
        match current(&runtime, "guard-ai").unwrap().as_str() {
            "north" if activated => {
                assert_eq!(
                    route(&runtime, "guard-nav").destination,
                    Some([0.0, 0.0, 4.0])
                );
                assert_eq!(requests(&runtime), [5, 1]);
                return;
            }
            "north" => north = true,
            "south" => {
                if route(&runtime, "guard-nav").status == crate::navigation::NavStatus::Arrived {
                    assert!(north && crossed == [true; 2]);
                    // The arrival condition is also true. Chase has priority.
                    engine
                        .apply_live_patch(
                            &mut runtime,
                            &LiveComponentPatch {
                                object_enabled: [("visitor".into(), true)].into(),
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    engine.step(&mut runtime).unwrap();
                    assert_eq!(current(&runtime, "guard-ai").as_deref(), Some("chase"));
                    let origin = runtime.object_translation("guard").unwrap();
                    for _ in 0..60 {
                        engine.step(&mut runtime).unwrap();
                        assert_eq!(current(&runtime, "guard-ai").as_deref(), Some("chase"));
                    }
                    let at = runtime.object_translation("guard").unwrap();
                    assert!((at[0] - origin[0]).hypot(at[2] - origin[2]) > 2.0);
                    assert_eq!(requests(&runtime), [3, 0]);
                    engine
                        .apply_live_patch(
                            &mut runtime,
                            &LiveComponentPatch {
                                transforms: [(
                                    "visitor".into(),
                                    rot_scene::Transform {
                                        translation: [7.0, 0.0, 7.0],
                                        ..Default::default()
                                    },
                                )]
                                .into(),
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    engine.step(&mut runtime).unwrap();
                    assert_eq!(
                        route(&runtime, "guard-nav").status,
                        crate::navigation::NavStatus::Unreachable
                    );
                    activated = true;
                }
            }
            other => panic!("unexpected state {other}"),
        }
    }
    panic!("guard did not make both patrol legs and return");
}

#[test]
fn ai_uses_world_space_scene_order_and_limited_repaths() {
    let mut scene = level();
    let first = marker("first", "quarry", [3.0, 0.5, 0.0]);
    let mut parent = marker("parent", "other", [0.0, 0.0, -4.0]);
    parent.components.clear();
    let mut first = first;
    first.parent = Some("parent".into());
    let mut second = marker("second", "quarry", [-3.0, 0.5, -4.0]);
    second.enabled = false;
    let mut guard = guard(
        "guard",
        [0.0, 0.5, -4.0],
        "follow",
        vec![
            state(
                "follow",
                Some("quarry"),
                vec![transition(
                    "lost",
                    AiCondition::TargetOutside {
                        tag: "quarry".into(),
                        distance: 10.0,
                    },
                )],
            ),
            state(
                "lost",
                None,
                vec![transition(
                    "follow",
                    AiCondition::TargetWithin {
                        tag: "quarry".into(),
                        distance: 10.0,
                    },
                )],
            ),
        ],
    );
    // Self must not satisfy the selector.
    guard.tags.push("quarry".into());
    scene.objects.extend([first.clone(), second, parent, guard]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine
        .apply_live_patch(
            &mut runtime,
            &LiveComponentPatch {
                object_enabled: [("second".into(), true)].into(),
                ..Default::default()
            },
        )
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        route(&runtime, "guard-nav").destination,
        Some([3.0, 0.5, -4.0])
    );
    for _ in 0..70 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(requests(&runtime), [1, 0]);
    let moved = |x| {
        let mut transform = first.transform.clone();
        transform.translation[0] = x;
        LiveComponentPatch {
            transforms: [("first".into(), transform)].into(),
            ..Default::default()
        }
    };
    engine.apply_live_patch(&mut runtime, &moved(3.2)).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(requests(&runtime), [1, 0]);
    engine.apply_live_patch(&mut runtime, &moved(3.4)).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(requests(&runtime), [2, 1]);
    engine.apply_live_patch(&mut runtime, &moved(4.0)).unwrap();
    for _ in 0..10 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(requests(&runtime), [2, 1]);
    for _ in 0..8 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(requests(&runtime), [3, 2]);
    engine
        .apply_live_patch(
            &mut runtime,
            &LiveComponentPatch {
                object_enabled: [("parent".into(), false)].into(),
                ..Default::default()
            },
        )
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        route(&runtime, "guard-nav").destination,
        Some([-3.0, 0.5, -4.0])
    );
    engine
        .apply_live_patch(
            &mut runtime,
            &LiveComponentPatch {
                object_enabled: [("second".into(), false)].into(),
                ..Default::default()
            },
        )
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(current(&runtime, "guard-ai").as_deref(), Some("lost"));
    assert_eq!(route(&runtime, "guard-nav").destination, None);
    for _ in 0..5 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(current(&runtime, "guard-ai").as_deref(), Some("lost"));
}

#[test]
fn ai_lua_navigation_has_precedence_and_live_disable_clears_only_its_own_route() {
    let mut scene = level();
    let mut lua = agent(
        &mut scene,
        "lua",
        [0.0, 0.5, -4.0],
        r#"
        return {
            on_update = function(o, p, dt, host)
                if host.frame() == 1 then
                    host.self:component("NavAgent"):set_destination({7, 0, 7})
                end
            end,
        }
    "#,
    );
    let states = vec![
        state(
            "move",
            Some("marker"),
            vec![transition("wrong", AiCondition::Unreachable)],
        ),
        state("wrong", None, Vec::new()),
    ];
    lua.components
        .push(controller("lua", "move", states.clone()));
    let plain = guard("plain", [0.0, 0.5, -3.0], "move", states);
    let mut off = plain.components.last().unwrap().clone();
    off.enabled = false;
    scene
        .objects
        .extend([marker("goal", "marker", [4.0, 0.0, -3.0]), lua, plain]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        route(&runtime, "lua-nav").destination,
        Some([7.0, 0.0, 7.0])
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        current(&runtime, "lua-ai").as_deref(),
        Some("move"),
        "script status belongs to another route"
    );
    assert!(route(&runtime, "plain-nav").controller_request.is_some());
    let mut lua_off = off.clone();
    lua_off.id = "lua-ai".into();
    engine
        .apply_live_patch(
            &mut runtime,
            &LiveComponentPatch {
                components: vec![("plain".into(), off.clone()), ("lua".into(), lua_off)],
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(route(&runtime, "plain-nav").destination, None);
    assert_eq!(
        route(&runtime, "lua-nav").destination,
        Some([7.0, 0.0, 7.0])
    );
    assert!(runtime.ai_controller_states().is_empty());
    off.enabled = true;
    engine
        .apply_live_patch(
            &mut runtime,
            &LiveComponentPatch {
                components: vec![("plain".into(), off)],
                ..Default::default()
            },
        )
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(current(&runtime, "plain-ai").as_deref(), Some("move"));
    assert_eq!(
        route(&runtime, "plain-nav").destination,
        Some([4.0, 0.0, -3.0])
    );
}

#[test]
fn ai_clock_is_scaled_and_failed_tick_discards_staged_state_and_time() {
    use rot_scene::game_ui::{UiButton, UiCanvas, UiInput, UiRect};

    let timer = |id, seconds| {
        guard(
            id,
            [0.0, 0.5, -4.0],
            "wait",
            vec![
                state(
                    "wait",
                    None,
                    vec![transition("done", AiCondition::After { seconds })],
                ),
                state(
                    "done",
                    None,
                    vec![transition("later", AiCondition::After { seconds: 0.0 })],
                ),
                state("later", None, Vec::new()),
            ],
        )
    };
    let mut scene = level();
    let mut clock = agent(
        &mut scene,
        "clock",
        [0.0, 0.5, -3.0],
        r#"
        return {
            on_update = function(o, p, dt, host)
                if host.frame() == 1 then host.set_time_scale(0) end
                if host.frame() == 3 then
                    host.globals.invalid = function() end
                end
            end,
            on_click = function(o, p, host) host.set_time_scale(2) end,
        }
    "#,
    );
    let mut canvas = marker("clock-canvas", "clock-canvas", [0.0; 3]);
    canvas.components.push(component(
        "clock-canvas-ui",
        Component::UiCanvas(UiCanvas::default()),
    ));
    clock.parent = Some(canvas.id.clone());
    clock.components.extend([
        component("clock-rect", Component::UiRect(UiRect::default())),
        component("clock-button", Component::UiButton(UiButton::default())),
    ]);
    scene
        .objects
        .extend([canvas, clock, timer("a", 0.03), timer("b", 0.055)]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.time_scale(), 0.0);
    let before = runtime.ai_controller_states();
    assert_eq!(before.get("a-ai").map(String::as_str), Some("wait"));
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.ai_controller_states(), before);
    assert!(engine
        .dispatch_game_ui(
            &mut runtime,
            &UiInput::Click("clock".into()),
            &rot_scene::input::InputDevices::default()
        )
        .unwrap());
    assert_eq!(runtime.time_scale(), 2.0);
    let before_time = runtime.scene_flow.time();
    let tick = runtime.tick();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("host.globals"), "{error:?}");
    assert_eq!(runtime.tick(), tick);
    assert_eq!(runtime.scene_flow.time(), before_time);
    assert_eq!(runtime.ai_controller_states(), before);
    // Discarded Lua leaves its module requiring replacement before the next tick.
    let mut repaired = scene.script_files["clock-src"].clone();
    repaired.text = "return { on_update = function() end }".into();
    assert!(engine
        .reload_component_file(&mut runtime, "clock-src", repaired)
        .unwrap());
    assert_eq!(runtime.scene_flow.time(), before_time);
    assert_eq!(runtime.ai_controller_states(), before);
    engine.step(&mut runtime).unwrap();
    assert_eq!(current(&runtime, "a-ai").as_deref(), Some("done"));
    assert_eq!(current(&runtime, "b-ai").as_deref(), Some("wait"));
    engine.step(&mut runtime).unwrap();
    assert_eq!(current(&runtime, "a-ai").as_deref(), Some("later"));
    assert_eq!(current(&runtime, "b-ai").as_deref(), Some("done"));
}

#[test]
#[ignore = "release performance benchmark: bake and 100 AI Controllers"]
fn bench_100_ai_controllers() {
    use rot_scene::timeline::{Timeline, TimelineEase, TimelineKey, TimelineTrack};

    let mut scene = bench_level();
    for index in 0..50 {
        let lane = index as f32 * 0.9 - 22.0;
        let west = format!("west-{index:02}");
        let east = format!("east-{index:02}");
        scene.objects.extend([
            marker(&west, &west, [-23.0, 0.0, lane]),
            marker(&east, &east, [23.0, 0.0, lane]),
        ]);
        for (side, x, entry) in [("west", -23.0, "east"), ("east", 23.0, "west")] {
            let id = format!("agent-{side}-{index:02}");
            scene.objects.push(guard(
                &id,
                [x, 0.5, lane],
                entry,
                vec![
                    state(
                        "east",
                        Some(&east),
                        vec![
                            transition("west", AiCondition::Arrived),
                            transition("west", AiCondition::Unreachable),
                        ],
                    ),
                    state(
                        "west",
                        Some(&west),
                        vec![
                            transition("east", AiCondition::Arrived),
                            transition("east", AiCondition::Unreachable),
                        ],
                    ),
                ],
            ));
        }
    }
    let mut director = marker("director", "director", [0.0; 3]);
    let key = |time, z| TimelineKey {
        time,
        translation: [23.0, 0.0, z],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        ease: TimelineEase::Linear,
        curve: None,
    };
    director.components.push(component(
        "director-timeline",
        Component::Timeline(Timeline {
            duration: 10.0,
            tracks: vec![TimelineTrack {
                target: "east-00".into(),
                keys: vec![key(0.0, -22.0), key(10.0, -17.0)],
            }],
            ..Default::default()
        }),
    ));
    scene.objects.push(director);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let start = Instant::now();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let prep_ms = start.elapsed().as_secs_f64() * 1_000.0;
    let start = Instant::now();
    engine.step(&mut runtime).unwrap();
    let first_ms = start.elapsed().as_secs_f64() * 1_000.0;
    assert_eq!(requests(&runtime), [100, 0]);
    let mut samples = Vec::with_capacity(600);
    for _ in 0..600 {
        let start = Instant::now();
        engine.step(&mut runtime).unwrap();
        samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    samples.sort_by(f64::total_cmp);
    let median = samples[samples.len() / 2];
    let p99 = samples[samples.len() * 99 / 100];
    let [total, repaths] = requests(&runtime);
    println!(
        "AI bench: prepare {prep_ms:.2} ms; bake + 100 paths {first_ms:.2} ms; 600 ticks median {median:.3} ms, p99 {p99:.3} ms; {total} destination requests, {repaths} same-target pursuit repaths"
    );
    assert!((1..=20).contains(&repaths), "{repaths} pursuit repaths");
    assert!(median <= 0.5, "median tick {median:.3} ms");
}

#[test]
fn ai_spawned_templates_and_targets_join_and_leave_the_live_population() {
    let mut scene = level();
    let director = agent(
        &mut scene,
        "director",
        [0.0, 0.5, -7.0],
        r#"local guard, target
        return {
            on_update = function(o, p, dt, host)
                local frame = host.frame()
                if frame == 1 then
                    local guard_template = host.find("guard-template")
                    local target_template = host.find("target-template")
                    guard = host.spawn(guard_template, guard_template.transform)
                    target = host.spawn(target_template, target_template.transform)
                elseif frame == 3 then
                    host.destroy(target)
                elseif frame == 5 then
                    host.destroy(guard)
                end
            end,
        }"#,
    );
    let mut template = guard(
        "guard-template",
        [0.0, 0.5, -4.0],
        "move",
        vec![
            state(
                "move",
                Some("target"),
                vec![transition("lost", AiCondition::Unreachable)],
            ),
            state("lost", None, Vec::new()),
        ],
    );
    template.enabled = false;
    let mut target = marker("target-template", "target", [3.0, 0.0, -4.0]);
    target.enabled = false;
    scene.objects.extend([director, template, target]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(runtime.ai_controller_states().is_empty());
    let spawned = runtime
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .find(|object| object.id == "rot-spawn-1-o0")
        .unwrap();
    let part_id = |predicate: fn(&Component) -> bool| {
        spawned
            .components
            .iter()
            .find(|part| predicate(&part.kind))
            .unwrap()
            .id
            .clone()
    };
    let ai_id = part_id(|part| matches!(part, Component::AiController(_)));
    let nav_id = part_id(|part| matches!(part, Component::NavAgent(_)));
    engine.step(&mut runtime).unwrap();
    assert_eq!(requests(&runtime), [1, 0]);
    assert_eq!(current(&runtime, &ai_id).as_deref(), Some("move"));
    assert_eq!(route(&runtime, &nav_id).destination, Some([3.0, 0.0, -4.0]));
    engine.step(&mut runtime).unwrap();
    assert_eq!(route(&runtime, &nav_id).destination, None);
    engine.step(&mut runtime).unwrap();
    assert_eq!(current(&runtime, &ai_id).as_deref(), Some("lost"));
    engine.step(&mut runtime).unwrap();
    assert!(runtime.ai_controller_states().is_empty());
    assert!(runtime.object_translation("rot-spawn-1-o0").is_none());
}

#[test]
fn ai_missing_target_stops_reports_unreachable_and_resumes_on_appearance() {
    use crate::navigation::NavStatus;

    let mut scene = level();
    let mut goal = marker("goal", "goal", [4.0, 0.0, -4.0]);
    goal.enabled = false;
    scene.objects.extend([
        goal,
        guard(
            "guard",
            [0.0, 0.5, -4.0],
            "find",
            vec![state("find", Some("goal"), Vec::new())],
        ),
    ]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let missing = route(&runtime, "guard-nav").clone();
    assert_eq!(missing.status, NavStatus::Unreachable);
    assert_eq!(missing.destination, None);
    engine.step(&mut runtime).unwrap();
    assert_eq!(route(&runtime, "guard-nav"), &missing);
    assert_eq!(requests(&runtime), [0, 0]);
    let toggle = |enabled| LiveComponentPatch {
        object_enabled: [("goal".into(), enabled)].into(),
        ..Default::default()
    };
    engine
        .apply_live_patch(&mut runtime, &toggle(true))
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(route(&runtime, "guard-nav").status, NavStatus::Moving);
    assert_eq!(requests(&runtime), [1, 0]);
    engine
        .apply_live_patch(&mut runtime, &toggle(false))
        .unwrap();
    assert_eq!(route(&runtime, "guard-nav").destination, None);
    engine.step(&mut runtime).unwrap();
    assert_eq!(route(&runtime, "guard-nav").status, NavStatus::Unreachable);
    assert_eq!(requests(&runtime), [1, 0]);
}
