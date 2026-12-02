use std::sync::atomic::AtomicBool;

use rot_scene::navigation::NavLink;

use super::*;
use crate::nav_preview::{walkable_outline, NavLinkBindingStatus};
use crate::navigation::{take_binding_attempts, NavStatus};
use crate::{LiveComponentPatch, Runtime};

fn banks(width: f32, gap: f32) -> ComponentScene {
    let mut scene = base_scene();
    for (id, x) in [("west", -3.0 - gap), ("east", 3.0 + gap)] {
        scene
            .objects
            .push(box_object(id, [x, -0.5, 0.0], [3.0, 0.5, width], None));
    }
    scene
}

fn crossing(z: f32, bidirectional: bool) -> NavLink {
    NavLink {
        start: [-2.0, 0.0, z],
        end: [2.0, 0.0, z],
        bidirectional,
        arc_height: 1.0,
    }
}

fn place_link(scene: &mut ComponentScene, id: &str, link: NavLink, enabled: bool) {
    let mut owner = box_object(id, [0.0; 3], [0.5; 3], None);
    owner.components = vec![ComponentInstance {
        id: format!("{id}-part"),
        enabled,
        kind: Component::NavLink(link),
    }];
    scene.objects.push(owner);
}

fn carrier(scene: &mut ComponentScene, id: &str, start: [f32; 3], script: &str) {
    let mut object = agent(scene, id, start, script);
    let Component::NavAgent(nav) = &mut object.components[2].kind else {
        panic!("fixture contains the Nav Agent after its mesh and collider");
    };
    nav.speed = 2.0;
    nav.radius = 0.22;
    nav.stopping_distance = 0.0;
    scene.objects.push(object);
}

fn status_for(runtime: &Runtime, id: &str) -> NavStatus {
    runtime
        .component_world
        .as_ref()
        .unwrap()
        .nav
        .states
        .get(&format!("{id}-nav"))
        .map_or(NavStatus::Idle, |nav| nav.status)
}

fn close(runtime: &Runtime, x: f32, y: f32) {
    let point = runtime.object_translation("carrier").unwrap();
    assert!(
        (point[0] - x).abs() <= 0.02 && (point[1] - y).abs() <= 0.02,
        "{point:?}, expected [{x}, {y}, 0]"
    );
}

const FORWARD: &str = r#"return {
    on_start = function(_, _, host)
        host.self:component("NavAgent"):set_destination({2,0,0})
    end,
    on_update = function() end
}"#;

#[test]
fn navigation_link_arc_meets_the_fixed_tick_oracle() {
    let mut scene = banks(3.0, 1.0);
    place_link(&mut scene, "bridge", crossing(0.0, false), true);
    carrier(&mut scene, "carrier", [-2.0, 0.6, 0.0], FORWARD);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    close(&runtime, -2.0, 0.6);
    take_binding_attempts();
    for frame in 1..=120 {
        engine.step(&mut runtime).unwrap();
        match frame {
            1 => assert_eq!(take_binding_attempts(), 1),
            30 => close(&runtime, -1.0, 1.35),
            60 => close(&runtime, 0.0, 1.60),
            120 => close(&runtime, 2.0, 0.60),
            _ => {}
        }
    }
    assert_eq!(take_binding_attempts(), 0);
    assert_eq!(status_for(&runtime, "carrier"), NavStatus::Arrived);
}

#[test]
fn navigation_link_direction_and_binding_control_crossing() {
    let reverse = FORWARD.replace("{2,0,0}", "{-2,0,0}");
    for (script, start, link, enabled, expected_status, expected_x, binding) in [
        (
            reverse.as_str(),
            2.0,
            crossing(0.0, false),
            true,
            NavStatus::Unreachable,
            2.0,
            NavLinkBindingStatus::Bound,
        ),
        (
            reverse.as_str(),
            2.0,
            crossing(0.0, true),
            true,
            NavStatus::Arrived,
            -2.0,
            NavLinkBindingStatus::Bound,
        ),
        (
            FORWARD,
            -2.0,
            crossing(0.0, true),
            false,
            NavStatus::Unreachable,
            -2.0,
            NavLinkBindingStatus::Disabled,
        ),
        (
            FORWARD,
            -2.0,
            NavLink {
                end: [0.0, 0.0, 0.0],
                ..crossing(0.0, true)
            },
            true,
            NavStatus::Unreachable,
            -2.0,
            NavLinkBindingStatus::UnboundEnd,
        ),
    ] {
        let mut scene = banks(3.0, 1.0);
        place_link(&mut scene, "bridge", link, enabled);
        carrier(&mut scene, "carrier", [start, 0.6, 0.0], script);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let preview =
            walkable_outline(&scene, &Default::default(), 12, &AtomicBool::new(false)).unwrap();
        assert_eq!(preview.link_bindings[0].status, binding);
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..120 {
            engine.step(&mut runtime).unwrap();
        }
        assert_eq!(status_for(&runtime, "carrier"), expected_status);
        close(&runtime, expected_x, 0.6);
    }
    // This goal is within the old nearest-cell search radius of the wrong
    // bank, but is a valid destination on a disconnected region.
    let mut scene = banks(3.0, 0.3);
    let nearby = FORWARD.replace("{2,0,0}", "{0.7,0,0}");
    carrier(&mut scene, "carrier", [-1.5, 0.6, 0.0], &nearby);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(status_for(&runtime, "carrier"), NavStatus::Unreachable);
}

#[test]
fn navigation_link_freezes_and_applies_the_last_queued_command_at_landing() {
    for stop in [true, false] {
        let on_update = r#"function(_, _, _, host)
            local nav = host.self:component("NavAgent")
            if host.frame() == 31 then nav:set_speed(0)
            elseif host.frame() == 51 then nav:set_speed(2)
            elseif host.frame() == 61 then nav:set_destination({-3,0,0})
            STOP_CASE
            end
        end"#;
        let last = if stop {
            "elseif host.frame() == 71 then nav:stop()"
        } else {
            ""
        };
        let script = FORWARD.replace("function() end", &on_update.replace("STOP_CASE", last));
        let mut scene = banks(3.0, 1.0);
        place_link(&mut scene, "bridge", crossing(0.0, true), true);
        carrier(&mut scene, "carrier", [-2.0, 0.6, 0.0], &script);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for tick in 1..=140 {
            engine.step(&mut runtime).unwrap();
            match tick {
                30 | 50 => close(&runtime, -1.0, 1.35),
                80 => close(&runtime, 0.0, 1.60),
                _ => {}
            }
        }
        close(&runtime, 2.0, 0.60);
        if stop {
            assert_eq!(status_for(&runtime, "carrier"), NavStatus::Idle);
        } else {
            assert_eq!(status_for(&runtime, "carrier"), NavStatus::Moving);
            for _ in 0..160 {
                engine.step(&mut runtime).unwrap();
            }
            close(&runtime, -3.0, 0.60);
            assert_eq!(status_for(&runtime, "carrier"), NavStatus::Arrived);
        }
    }
}

#[test]
fn navigation_link_pause_and_rejection_preserve_crossing_progress() {
    for failure in [false, true] {
        let mut scene = banks(3.0, 1.0);
        place_link(&mut scene, "bridge", crossing(0.0, false), true);
        if failure {
            let mut sphere = box_object("sphere", [5.0, 4.0, 0.0], [0.5; 3], None);
            let Component::Collider { shape, .. } = &mut sphere.components[1].kind else {
                unreachable!()
            };
            *shape = rot_scene::ColliderShape::Sphere { radius: 0.4 };
            scene.objects.push(sphere);
        }
        let edit = if failure {
            r#"host.find("sphere"):set_transform({translation={5,4,0},rotation={0,0,0},scale={1,2,1}})"#
        } else {
            "host.set_time_scale(0)"
        };
        let script = FORWARD.replace(
            "function() end",
            &format!("function(_, _, _, host) if host.frame() == 31 then {edit} end end"),
        );
        carrier(&mut scene, "carrier", [-2.0, 0.6, 0.0], &script);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..30 {
            engine.step(&mut runtime).unwrap();
        }
        let checkpoint = runtime.object_translation("carrier");
        let before = runtime.component_world.as_ref().unwrap().nav.states.clone();
        if failure {
            let diagnostic = engine.step(&mut runtime).unwrap_err();
            assert!(diagnostic.message.contains("uniform"), "{diagnostic:?}");
            assert_eq!(runtime.tick(), 30);
            assert_eq!(runtime.object_translation("carrier"), checkpoint);
            assert!(std::sync::Arc::ptr_eq(
                &before,
                &runtime.component_world.as_ref().unwrap().nav.states
            ));
        } else {
            engine.step(&mut runtime).unwrap();
            assert_eq!(runtime.time_scale(), 0.0);
            let paused = runtime.object_translation("carrier");
            for _ in 0..20 {
                engine.step(&mut runtime).unwrap();
            }
            assert_eq!(runtime.object_translation("carrier"), paused);
        }
    }
}

#[test]
fn navigation_link_live_disabling_invalidates_the_route_before_takeoff() {
    let mut scene = banks(3.0, 1.0);
    place_link(&mut scene, "bridge", crossing(0.0, true), true);
    carrier(&mut scene, "carrier", [-4.0, 0.6, 0.0], FORWARD);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(status_for(&runtime, "carrier"), NavStatus::Moving);
    let point = runtime.object_translation("carrier");
    let mut disabled = scene.objects[2].components[0].clone();
    disabled.enabled = false;
    engine
        .apply_live_patch(
            &mut runtime,
            &LiveComponentPatch {
                components: vec![("bridge".into(), disabled)],
                ..Default::default()
            },
        )
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(status_for(&runtime, "carrier"), NavStatus::Unreachable);
    assert_eq!(runtime.object_translation("carrier"), point);
}

#[test]
fn navigation_link_equal_cost_edges_use_stable_component_order() {
    for reverse in [false, true] {
        let mut scene = banks(3.0, 1.0);
        let edges = [("bridge-z", 3.0), ("bridge-a", 1.0)];
        for (name, height) in if reverse { [edges[1], edges[0]] } else { edges } {
            place_link(
                &mut scene,
                name,
                NavLink {
                    arc_height: height,
                    ..crossing(0.0, false)
                },
                true,
            );
        }
        carrier(&mut scene, "carrier", [-2.0, 0.6, 0.0], FORWARD);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..60 {
            engine.step(&mut runtime).unwrap();
        }
        close(&runtime, 0.0, 1.6);
    }
}

#[test]
fn navigation_link_route_preserves_both_takeoffs_and_landings_across_three_banks() {
    let mut scene = base_scene();
    for (id, x) in [("west", -5.0), ("middle", 0.0), ("east", 5.0)] {
        scene
            .objects
            .push(box_object(id, [x, -0.5, 0.0], [2.0, 0.5, 2.0], None));
    }
    for (id, start, end) in [("first", -4.0, -1.0), ("second", 1.0, 4.0)] {
        place_link(
            &mut scene,
            id,
            NavLink {
                start: [start, 0.0, 0.0],
                end: [end, 0.0, 0.0],
                arc_height: 1.0,
                ..NavLink::default()
            },
            true,
        );
    }
    let script = FORWARD.replace("{2,0,0}", "{5,0,0}");
    carrier(&mut scene, "carrier", [-5.0, 0.6, 0.0], &script);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let (mut first_cross, mut middle_ground, mut final_cross) = (false, false, false);
    for _ in 0..340 {
        engine.step(&mut runtime).unwrap();
        let [x, y, z] = runtime.object_translation("carrier").unwrap();
        if (-2.9..-2.1).contains(&x) {
            first_cross |= y > 1.4;
        }
        if (-0.2..0.2).contains(&x) {
            middle_ground |= (y - 0.6).abs() < 1e-5;
        }
        if (2.1..2.9).contains(&x) {
            final_cross |= y > 1.4;
        }
        assert!(z.abs() <= 0.3);
    }
    assert!(first_cross && middle_ground && final_cross);
    assert_eq!(status_for(&runtime, "carrier"), NavStatus::Arrived);
    close(&runtime, 5.0, 0.6);
}

#[test]
#[ignore = "release benchmark: 100 agents crossing 64 links"]
fn bench_100_nav_agents_64_links() {
    let mut scene = banks(40.0, 1.0);
    let lane = |index: usize| (index % 64) as f32 * 1.1 - 34.65;
    for index in 0..64 {
        place_link(
            &mut scene,
            &format!("bridge-{index:02}"),
            crossing(lane(index), true),
            true,
        );
    }
    let script = r#"return {
        on_update = function(o, props, _, host)
            local nav = host.self:component("NavAgent")
            if nav.status ~= "moving" then
                nav:set_destination({o.translation[1] < 0 and 2 or -2, 0, props.lane})
            end
        end
    }"#;
    for index in 0..100 {
        let id = format!("carrier-{index:03}");
        let z = lane(index);
        carrier(
            &mut scene,
            &id,
            [if index < 50 { -2.0 } else { 2.0 }, 0.6, z],
            script,
        );
        let object = scene.objects.last_mut().unwrap();
        let Component::Script { binding, .. } = &mut object.components.last_mut().unwrap().kind
        else {
            unreachable!()
        };
        binding.properties.insert(
            "lane".into(),
            rot_scene::PropertyValue::Number(f64::from(z)),
        );
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    take_binding_attempts();
    let start = Instant::now();
    engine.step(&mut runtime).unwrap();
    let first_ms = start.elapsed().as_secs_f64() * 1_000.0;
    assert_eq!(take_binding_attempts(), 64);

    let mut samples = Vec::with_capacity(600);
    let mut completed = 0;
    for _ in 0..600 {
        let start = Instant::now();
        engine.step(&mut runtime).unwrap();
        samples.push(start.elapsed().as_secs_f64() * 1_000.0);
        completed += runtime
            .component_world
            .as_ref()
            .unwrap()
            .nav
            .states
            .values()
            .filter(|nav| nav.status == NavStatus::Arrived)
            .count();
    }
    samples.sort_by(f64::total_cmp);
    let median = samples[300];
    let p99 = samples[594];
    let worst = samples[599];
    assert_eq!(take_binding_attempts(), 0);
    println!(
        "nav links bench: bake + 100 paths {first_ms:.2} ms; whole tick median {median:.3} ms, p99 {p99:.3} ms, worst {worst:.3} ms; completed crossings {completed}, rebinding attempts 0"
    );
    assert!(completed >= 300, "expected all 100 carriers to shuttle");
    assert!(median <= 0.5, "median tick {median:.3} ms");
}
