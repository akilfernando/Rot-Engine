//! `host.nav` path queries in a running scene.
use rot_scene::navigation::NavLink;

use super::*;
use crate::navigation::{NavQueries, NavStatus};
use crate::Runtime;

/// A scene with `level()` and one scripted object that is not an agent.
fn asker(script: &str) -> ComponentScene {
    let mut scene = level();
    let mut object = agent(&mut scene, "asker", [-8.0, 0.5, -8.0], script);
    // Keep the script, drop the Nav Agent: queries need no agent.
    object
        .components
        .retain(|part| !matches!(part.kind, Component::NavAgent(_)));
    scene.objects.push(object);
    scene
}

fn logs(runtime: &Runtime) -> Vec<String> {
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

/// Reset and step `ticks` times, with every log the run wrote in order.
fn run(scene: &ComponentScene, ticks: usize) -> (Engine, Runtime, Vec<String>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut written = logs(&runtime);
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        written.extend(logs(&runtime));
    }
    (engine, runtime, written)
}

/// Logs `status length points` and each point, rounded to 3 places.
const DESCRIBE: &str = r#"
local function describe(path)
    if path == nil then return "nil" end
    local text = path.status .. " " .. string.format("%.3f", path.length) .. " " .. #path.points
    for _, p in ipairs(path.points) do
        text = text .. string.format(" (%.3f %.3f %.3f)", p[1], p[2], p[3])
    end
    return text
end
"#;

#[test]
fn a_path_query_crosses_open_ground_and_goes_round_the_wall() {
    let script = format!(
        r#"{DESCRIBE}
return {{
    on_update = function(_, _, _, host)
        if host.frame() ~= 1 then return end
        host.log(describe(host.nav.path({{0, 0, -5}}, {{4, 0, -5}})))
        host.log(describe(host.nav.path({{0, 0, -5}}, {{0, 0, 5}})))
        host.log(tostring(host.nav.reachable({{0, 0, -5}}, {{0, 0, 5}})))
    end,
}}"#
    );
    let (_, _, logs) = run(&asker(&script), 1);
    assert_eq!(
        logs[0], "complete 4.000 2 (0.000 0.000 -5.000) (4.000 0.000 -5.000)",
        "open ground: the start and the goal"
    );
    let around: Vec<&str> = logs[1].split(' ').collect();
    assert_eq!(around[0], "complete");
    let length: f64 = around[1].parse().unwrap();
    assert!((16.0..20.0).contains(&length), "{}", logs[1]);
    assert!(logs[1].ends_with("(0.000 0.000 5.000)"), "{}", logs[1]);
    assert_eq!(logs[2], "true");
}

/// The script asks for a path, then sends its agent along it in the same
/// tick: the query's points are the agent's waypoints and its length the
/// agent's remaining distance.
#[test]
fn a_query_returns_the_route_an_agent_walks() {
    let script = format!(
        r#"{DESCRIBE}
return {{
    on_update = function(_, _, _, host)
        local agent = host.self:component("NavAgent")
        if host.frame() == 1 then
            local at = host.self.world_transform.translation
            host.log(describe(host.nav.path({{at[1], at[2], at[3]}}, {{0, 0, 5}}, {{ agent = agent }})))
            agent:set_destination({{0, 0, 5}})
        elseif host.frame() == 2 then
            host.log(string.format("%.6f", agent.remaining_distance))
        end
    end,
}}"#
    );
    let mut scene = level();
    let walker = agent(&mut scene, "walker", [0.0, 0.5, -5.0], &script);
    scene.objects.push(walker);
    let (engine, runtime, logs) = run(&scene, 2);
    let query: Vec<&str> = logs[0].split(' ').collect();
    assert_eq!(query[0], "complete");
    let length: f64 = query[1].parse().unwrap();
    let remaining: f64 = logs[1].parse().unwrap();
    let walked = 3.5 * engine.limits.fixed_dt;
    assert!(
        (length - (remaining + walked)).abs() < 2e-3,
        "{length} against {remaining} + {walked}"
    );
    // The agent's waypoints are the query's points after its start.
    let state = &runtime.component_world.as_ref().unwrap().nav.states["walker-nav"];
    let corners: Vec<String> = state
        .path
        .iter()
        .map(|p| format!("({:.3} {:.3} {:.3})", p[0], p[1], p[2]))
        .collect();
    let points = logs[0].split_once(") (").unwrap().1;
    assert_eq!(format!("({points}"), corners.join(" "));
}

#[test]
fn queries_report_unreachable_goals_and_ground_off_the_floor() {
    let script = format!(
        r#"{DESCRIBE}
local function point(p) return p and string.format("%.3f %.3f %.3f", p[1], p[2], p[3]) or "nil" end
return {{
    on_update = function(_, _, _, host)
        if host.frame() ~= 1 then return end
        -- Inside the sealed room, then from off the floor.
        host.log(describe(host.nav.path({{0, 0, -5}}, {{7, 0, 7}})))
        host.log(tostring(host.nav.reachable({{0, 0, -5}}, {{7, 0, 7}})))
        host.log(describe(host.nav.path({{40, 0, 0}}, {{0, 0, -5}})))
        host.log(tostring(host.nav.reachable({{40, 0, 0}}, {{0, 0, -5}})))
        -- Nearest: on the ground, beside the wall, too far, out of range.
        host.log(point(host.nav.nearest({{1.25, 0, -3.5}}, 2)))
        host.log(point(host.nav.nearest({{0, 0, 0.3}}, 2)))
        host.log(point(host.nav.nearest({{14, 0, 0}}, 2)))
        host.log(point(host.nav.nearest({{14, 0, 0}}, 10)))
    end,
}}"#
    );
    let (_, _, logs) = run(&asker(&script), 1);
    assert_eq!(logs[0], "unreachable 0.000 0");
    assert_eq!(logs[1], "false");
    assert_eq!(logs[2], "unreachable 0.000 0");
    assert_eq!(logs[3], "false");
    assert_eq!(
        logs[4], "1.250 0.000 -3.500",
        "a point on the ground is kept"
    );
    // Inside the wall: the floor at the edge of the radius on its side.
    let beside: Vec<f64> = logs[5].split(' ').map(|v| v.parse().unwrap()).collect();
    assert!(
        beside[1] == 0.0 && (0.8..1.2).contains(&beside[2]),
        "{}",
        logs[5]
    );
    assert_eq!(logs[6], "nil", "nothing within 2 units");
    let edge: Vec<f64> = logs[7].split(' ').map(|v| v.parse().unwrap()).collect();
    assert!((9.3..9.7).contains(&edge[0]), "{}", logs[7]);
}

#[test]
fn a_path_query_crosses_a_navigation_link() {
    let script = format!(
        r#"{DESCRIBE}
return {{
    on_update = function(_, _, _, host)
        if host.frame() ~= 1 then return end
        host.log(describe(host.nav.path({{-4, 0, 0}}, {{4, 0, 0}}, {{ radius = 0.22 }})))
        host.log(describe(host.nav.path({{4, 0, 0}}, {{-4, 0, 0}}, {{ radius = 0.22 }})))
    end,
}}"#
    );
    let mut scene = base_scene();
    for (id, x) in [("west", -4.0), ("east", 4.0)] {
        scene
            .objects
            .push(box_object(id, [x, -0.5, 0.0], [3.0, 0.5, 3.0], None));
    }
    let mut owner = box_object("bridge", [0.0; 3], [0.5; 3], None);
    owner.components = vec![ComponentInstance {
        id: "bridge-part".into(),
        enabled: true,
        kind: Component::NavLink(NavLink {
            start: [-2.0, 0.0, 0.0],
            end: [2.0, 0.0, 0.0],
            bidirectional: false,
            arc_height: 1.0,
        }),
    }];
    scene.objects.push(owner);
    let mut object = agent(&mut scene, "asker", [-4.0, 0.5, 2.0], &script);
    object
        .components
        .retain(|part| !matches!(part.kind, Component::NavAgent(_)));
    scene.objects.push(object);
    let (_, _, logs) = run(&scene, 1);
    // Walk to the takeoff, cross, walk on.
    assert!(logs[0].starts_with("complete "), "{}", logs[0]);
    assert!(
        logs[0].contains("(-2.000 0.000 0.000) (2.000 0.000 0.000)"),
        "{}",
        logs[0]
    );
    assert!(logs[0].ends_with("(4.000 0.000 0.000)"), "{}", logs[0]);
    let length: f64 = logs[0].split(' ').nth(1).unwrap().parse().unwrap();
    assert!((8.0..8.6).contains(&length), "{}", logs[0]);
    assert_eq!(logs[1], "unreachable 0.000 0", "the link goes one way");
}

#[test]
fn a_search_stops_at_its_limit_with_a_partial_path_and_the_tick_budget_holds() {
    // The limit: the grid search alone, with a small limit.
    let scene = level();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let world = runtime.component_world.as_ref().unwrap();
    let queries = NavQueries::for_world(world);
    let full = queries
        .path([0.0, 0.0, -5.0], [0.0, 0.0, 5.0], &NavAgent::default())
        .unwrap();
    assert_eq!(full.status, crate::navigation::PathStatus::Complete);
    let bake = 100 * 100;
    let searched = queries.work() - bake;
    assert!(searched > 200, "{searched}");
    let grid = &queries.take_baked().0[0];
    let mut work = 0;
    let plan = grid.plan([0.0, 0.0, -5.0], [0.0, 0.0, 5.0], 200, &mut work);
    assert_eq!(work, 200);
    let partial = crate::navigation::query_path_of(grid, [0.0, 0.0, -5.0], plan);
    assert_eq!(partial.status, crate::navigation::PathStatus::Partial);
    assert!(partial.points.len() >= 2 && partial.length > 0.0);
    // It ends on the ground nearer the goal than it began.
    let end = partial.points.last().unwrap();
    assert!((end[0].abs() + (end[2] - 5.0).abs()) < 10.0, "{end:?}");

    // The budget: scans of an empty area use it up within a few calls;
    // later calls return nil, with one warning naming the script.
    let script = r#"return {
    on_update = function(_, _, _, host)
        local results = {}
        for i = 1, 6 do
            results[i] = tostring(host.nav.nearest({900, 0, 900}, 50))
            results[i] = results[i] .. "/" .. tostring(host.nav.reachable({0, 0, -5}, {4, 0, -5}))
        end
        host.log(table.concat(results, " "))
    end,
}"#;
    let (_, _, logs) = run(&asker(script), 2);
    let warnings: Vec<&String> = logs.iter().filter(|log| log.contains("budget")).collect();
    assert_eq!(warnings.len(), 1, "{logs:?}");
    assert!(warnings[0].contains("Scripts/asker.lua"), "{}", warnings[0]);
    let lines: Vec<&String> = logs.iter().filter(|log| log.starts_with("nil/")).collect();
    // Each tick: the first scans run, then the budget is spent.
    for line in &lines {
        assert!(line.starts_with("nil/true"), "{line}");
        assert!(line.ends_with("nil/nil"), "{line}");
    }
    assert_eq!(lines.len(), 2, "{logs:?}");
}

#[test]
fn queries_refuse_bad_arguments_by_name_and_wait_for_the_first_tick() {
    for (call, message) in [
        (
            "host.nav.path({0, 0/0, 0}, {1, 0, 0})",
            "host.nav.path: from must be a table {x, y, z}",
        ),
        (
            "host.nav.path({0, 0, 0}, {1, 0})",
            "host.nav.path: to must be a table {x, y, z}",
        ),
        (
            "host.nav.nearest({0, 0, 0}, 51)",
            "host.nav.nearest: max_distance must be a number from 0 to 50",
        ),
        (
            "host.nav.reachable({0, 0, 0}, {1, 0, 0}, { radius = 0 })",
            "host.nav.reachable: radius must be a number from 0.05 to 100",
        ),
        (
            "host.nav.path({0, 0, 0}, {1, 0, 0}, { speed = 2 })",
            "host.nav.path: options take radius or agent",
        ),
    ] {
        let script = format!("return {{ on_update = function(_, _, _, host) {call} end }}");
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&asker(&script), 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
    }
    // In on_start when Play starts there is no ground yet: nil, one warning.
    let script = r#"return {
    on_start = function(_, _, host)
        host.log("start " .. tostring(host.nav.path({0, 0, -5}, {4, 0, -5})))
        host.log("start " .. tostring(host.nav.reachable({0, 0, -5}, {4, 0, -5})))
    end,
    on_update = function(_, _, _, host)
        if host.frame() == 1 then
            host.log("tick " .. tostring(host.nav.reachable({0, 0, -5}, {4, 0, -5})))
        end
    end,
}"#;
    let (_, _, logs) = run(&asker(script), 1);
    assert!(logs[0].contains("first tick"), "{logs:?}");
    assert!(logs[0].contains("Scripts/asker.lua"), "{logs:?}");
    assert_eq!(logs[1], "start nil");
    assert_eq!(logs[2], "start nil", "one warning per script");
    assert_eq!(logs[3], "tick true");
}

/// Queries change nothing: a run that asks every tick moves its agent
/// exactly as a run that does not, and a second run repeats the first.
#[test]
fn queries_change_nothing_and_repeat_exactly() {
    let walk = |ask: bool| {
        let script = format!(
            r#"{DESCRIBE}
return {{
    on_update = function(_, _, _, host)
        local agent = host.self:component("NavAgent")
        if host.frame() == 1 then agent:set_destination({{0, 0, 5}}) end
        if {ask} then
            local at = host.self.world_transform.translation
            host.log(describe(host.nav.path({{at[1], at[2], at[3]}}, {{0, 0, 5}}, {{ radius = 0.6 }})))
        end
    end,
}}"#
        );
        let mut scene = level();
        let walker = agent(&mut scene, "walker", [0.0, 0.5, -5.0], &script);
        scene.objects.push(walker);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut poses = Vec::new();
        let mut written = Vec::new();
        for _ in 0..240 {
            engine.step(&mut runtime).unwrap();
            poses.push(runtime.object_translation("walker").unwrap());
            written.extend(logs(&runtime));
        }
        let state = &runtime.component_world.as_ref().unwrap().nav.states["walker-nav"];
        assert_eq!(state.status, NavStatus::Moving);
        (poses, written)
    };
    let (quiet, _) = walk(false);
    let (asking, first) = walk(true);
    assert_eq!(quiet, asking, "the queries moved nothing");
    let (_, second) = walk(true);
    assert_eq!(first.len(), 240);
    assert_eq!(first, second, "the same paths on a second run");
}
