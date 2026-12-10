//! Ground below other ground in a running scene: under a roof, under and
//! over a bridge, and up a ramp to an upper floor.
use std::sync::atomic::AtomicBool;

use rot_scene::navigation::{NavLink, NavObstacle};

use super::*;
use crate::navigation::NavStatus;

/// Angle of the ramp: 3 up over 6 along.
const RAMP: f64 = 0.463_647_609_000_806_1;

/// A 24 by 24 floor with its top at 0, and above it:
/// - a deck from 4 down to 3.8 over X -1.5..1.5 and Z -8..8, joined to
///   nothing;
/// - a roof from 3.2 down to 3 over X 5..9 and Z -2..2 on four posts;
/// - an upper floor from 3 down to 2.8 over X -9.5..-4.5 and Z 2..8, with
///   a ramp 2.4 wide up to it along Z from (Z -4, height 0) to (Z 2,
///   height 3).
pub(crate) fn stacked() -> ComponentScene {
    let mut scene = base_scene();
    for (id, at, half) in [
        ("floor", [0.0, -0.5, 0.0], [12.0, 0.5, 12.0]),
        ("deck", [0.0, 3.9, 0.0], [1.5, 0.1, 8.0]),
        ("roof", [7.0, 3.1, 0.0], [2.0, 0.1, 2.0]),
        ("post-1", [5.25, 1.5, -1.75], [0.25, 1.5, 0.25]),
        ("post-2", [8.75, 1.5, -1.75], [0.25, 1.5, 0.25]),
        ("post-3", [5.25, 1.5, 1.75], [0.25, 1.5, 0.25]),
        ("post-4", [8.75, 1.5, 1.75], [0.25, 1.5, 0.25]),
        ("upper", [-7.0, 2.9, 5.0], [2.5, 0.1, 3.0]),
    ] {
        scene.objects.push(box_object(id, at, half, None));
    }
    // The ramp's top face runs from (Z -4, 0) to (Z 2, 3); its centre is
    // half its 0.2 thickness below the middle of that face.
    let (sin, cos) = RAMP.sin_cos();
    let mut ramp = box_object(
        "ramp",
        [-7.0, (1.5 - 0.1 * cos) as f32, (-1.0 + 0.1 * sin) as f32],
        [1.2, 0.1, (45.0_f64.sqrt() / 2.0) as f32],
        None,
    );
    ramp.transform.rotation = [-RAMP as f32, 0.0, 0.0];
    scene.objects.push(ramp);
    scene
}

/// Sends an agent back and forth between two points, logging nothing.
fn shuttle(a: [f64; 3], b: [f64; 3]) -> String {
    format!(
        r#"local far = false
return {{
    on_update = function(o, props, dt, host)
        local agent = host.self:component("NavAgent")
        if agent.status ~= "moving" then
            far = not far
            if far then
                agent:set_destination({{{}, {}, {}}})
            else
                agent:set_destination({{{}, {}, {}}})
            end
        end
    end,
}}"#,
        b[0], b[1], b[2], a[0], a[1], a[2]
    )
}

/// Sends an agent to one point once.
fn walk_to(goal: [f64; 3]) -> String {
    format!(
        r#"return {{ on_start = function(_, _, host)
    host.self:component("NavAgent"):set_destination({{{}, {}, {}}})
end }}"#,
        goal[0], goal[1], goal[2]
    )
}

fn nav_status(runtime: &crate::Runtime, id: &str) -> NavStatus {
    runtime
        .component_world
        .as_ref()
        .unwrap()
        .nav
        .states
        .get(&format!("{id}-nav"))
        .map_or(NavStatus::Idle, |state| state.status)
}

#[test]
fn a_guard_patrols_under_a_roof() {
    let mut scene = stacked();
    let guard = agent(
        &mut scene,
        "guard",
        [7.0, 0.5, -6.0],
        &shuttle([7.0, 0.0, -6.0], [7.0, 0.0, 6.0]),
    );
    scene.objects.push(guard);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let (mut under, mut ends) = (0, [false; 2]);
    for _ in 0..600 {
        engine.step(&mut runtime).unwrap();
        let at = runtime.object_translation("guard").unwrap();
        assert_eq!(at[1], 0.5, "the guard stays on the floor: {at:?}");
        if (at[0] - 7.0).abs() < 2.0 && at[2].abs() < 2.0 {
            under += 1;
        }
        ends[0] |= at[2] > 5.8;
        ends[1] |= at[2] < -5.8 && under > 0;
    }
    assert!(ends[0] && ends[1], "out and back: {ends:?}");
    assert!(under > 30, "{under} ticks under the roof");
}

#[test]
fn two_agents_pass_above_and_below_a_bridge_without_pushing_each_other() {
    let mut scene = stacked();
    let over = agent(
        &mut scene,
        "over",
        [0.0, 4.5, -6.0],
        &walk_to([0.0, 4.0, 6.0]),
    );
    let under = agent(
        &mut scene,
        "under",
        [0.0, 0.5, 6.0],
        &walk_to([0.0, 0.0, -6.0]),
    );
    scene.objects.extend([over, under]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut met = false;
    for _ in 0..300 {
        engine.step(&mut runtime).unwrap();
        let a = runtime.object_translation("over").unwrap();
        let b = runtime.object_translation("under").unwrap();
        assert_eq!((a[0], a[1]), (0.0, 4.5), "over left its line: {a:?}");
        assert_eq!((b[0], b[1]), (0.0, 0.5), "under left its line: {b:?}");
        met |= (a[2] - b[2]).abs() < 0.5;
    }
    assert!(met, "they passed each other");
    assert_eq!(nav_status(&runtime, "over"), NavStatus::Arrived);
    assert_eq!(nav_status(&runtime, "under"), NavStatus::Arrived);
    assert!(runtime.object_translation("over").unwrap()[2] > 5.8);
    assert!(runtime.object_translation("under").unwrap()[2] < -5.8);
}

#[test]
fn a_route_climbs_a_ramp_to_an_upper_floor() {
    let mut scene = stacked();
    let climber = agent(
        &mut scene,
        "climber",
        [-7.0, 0.5, -8.0],
        &walk_to([-7.0, 3.0, 5.0]),
    );
    scene.objects.push(climber);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut previous = runtime.object_translation("climber").unwrap();
    for _ in 0..600 {
        engine.step(&mut runtime).unwrap();
        let at = runtime.object_translation("climber").unwrap();
        // Up the ramp: never lower than it was, never more than a step
        // higher in one tick.
        assert!(at[1] >= previous[1] - 1e-4, "{previous:?} to {at:?}");
        assert!(at[1] - previous[1] < 0.3, "{previous:?} to {at:?}");
        previous = at;
        if nav_status(&runtime, "climber") == NavStatus::Arrived {
            break;
        }
    }
    assert_eq!(nav_status(&runtime, "climber"), NavStatus::Arrived);
    let at = runtime.object_translation("climber").unwrap();
    assert!((at[1] - 3.5).abs() < 1e-4, "on the upper floor: {at:?}");
    assert!(
        (at[0] + 7.0).abs() < 0.2 && (at[2] - 5.0).abs() < 0.2,
        "{at:?}"
    );
}

/// Logs `status`, the number of points and the last point.
const DESCRIBE: &str = r#"
local function describe(path)
    if path == nil then return "nil" end
    local last = path.points[#path.points]
    return string.format("%s %d (%.2f %.2f %.2f)", path.status, #path.points, last[1], last[2], last[3])
end
"#;

fn asked(scene: &mut ComponentScene, calls: &str) -> Vec<String> {
    let script = format!(
        r#"{DESCRIBE}
return {{
    on_update = function(_, _, _, host)
        if host.frame() ~= 1 then return end
        {calls}
    end,
}}"#
    );
    let mut object = agent(scene, "asker", [10.0, 0.5, 10.0], &script);
    object
        .components
        .retain(|part| !matches!(part.kind, Component::NavAgent(_)));
    scene.objects.push(object);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

#[test]
fn a_path_to_height_0_and_to_height_4_at_one_point_ends_on_different_floors() {
    let mut scene = stacked();
    let logs = asked(
        &mut scene,
        r#"host.log(describe(host.nav.path({-7, 0, -8}, {-7, 0, 5})))
        host.log(describe(host.nav.path({-7, 0, -8}, {-7, 4, 5})))"#,
    );
    assert_eq!(logs.len(), 2, "{logs:?}");
    assert!(logs[0].starts_with("complete") && logs[0].ends_with("(-7.00 0.00 5.00)"));
    assert!(logs[1].starts_with("complete") && logs[1].ends_with("(-7.00 3.00 5.00)"));
}

#[test]
fn an_obstacle_on_the_deck_leaves_the_ground_below_walkable() {
    let mut scene = stacked();
    let mut crate_box = box_object("crate", [0.0, 4.5, 0.0], [0.5; 3], None);
    crate_box.components.push(ComponentInstance {
        id: "crate-obstacle".into(),
        enabled: true,
        kind: Component::NavObstacle(NavObstacle::default()),
    });
    scene.objects.push(crate_box);
    let logs = asked(
        &mut scene,
        r#"host.log(describe(host.nav.path({-5, 0, 0}, {5, 0, 0})))
        local under = host.nav.nearest({0, 0, 0}, 1)
        host.log(string.format("%.2f %.2f %.2f", under[1], under[2], under[3]))
        local deck = host.nav.nearest({0, 4, 0}, 3)
        host.log(string.format("%.2f %.2f %.2f", deck[1], deck[2], deck[3]))"#,
    );
    assert_eq!(logs.len(), 3, "{logs:?}");
    // Straight under the crate along the floor.
    assert_eq!(logs[0], "complete 2 (5.00 0.00 0.00)");
    assert_eq!(logs[1], "0.00 0.00 0.00");
    // On the deck, the nearest ground is past the crate and the radius.
    let deck: Vec<f64> = logs[2]
        .split(' ')
        .map(|value| value.parse().unwrap())
        .collect();
    assert_eq!(deck[1], 4.0, "{logs:?}");
    assert!(deck[2].abs() >= 0.85, "{logs:?}");
}

#[test]
fn a_link_from_the_floor_under_an_upper_floor_binds() {
    let mut scene = stacked();
    let mut post = box_object("link", [0.0, 0.0, 0.0], [0.1; 3], None);
    post.components = vec![ComponentInstance {
        id: "under-link".into(),
        enabled: true,
        kind: Component::NavLink(NavLink {
            start: [-7.0, 0.0, 5.0],
            end: [4.0, 0.0, 9.0],
            ..NavLink::default()
        }),
    }];
    scene.objects.push(post);
    let preview = crate::nav_preview::walkable_outline(
        &scene,
        &crate::CollisionMeshes::default(),
        crate::physics_debug::Snapshot::WALKABLE_LIMIT,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(preview.link_bindings.len(), 1);
    assert_eq!(
        preview.link_bindings[0].status,
        crate::navigation::NavLinkBindingStatus::Bound
    );
    // The outline has edges at the floor, the deck, the roof and the
    // upper floor.
    for height in [0.03, 3.03, 3.23, 4.03] {
        assert!(
            preview
                .segments
                .iter()
                .any(|[from, _]| (from[1] - height).abs() < 1e-4),
            "no edge at {height}"
        );
    }
}
