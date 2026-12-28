//! `host.profile` markers: a row with its calls under the callback that
//! ran it, nesting, the limit on names, an open marker closed with one
//! warning, and the same game either way.
use super::*;
use crate::script_profile::{Callback, MarkerRow, Report};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::BindingTarget;
use serde_json::json;

fn scene(script: &str) -> ComponentScene {
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "markers", "objects": [
            {"id": "mover", "name": "mover", "enabled": true, "parent": null,
             "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                "scale": [1.0, 1.0, 1.0]},
             "components": []}]}});
    let mut scene =
        ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap();
    scene.script_files.insert(
        "mover".into(),
        ScriptFile {
            asset_id: "mover".into(),
            path: "Assets/mover.lua".into(),
            text: script.into(),
        },
    );
    scene.objects[0].components.push(ComponentInstance {
        id: "mover-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("mover".into()),
                source_id: "mover".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene
}

fn engine() -> Engine {
    Engine::new(Limits {
        fixed_dt: 1.0 / 60.0,
        ..Limits::default()
    })
    .unwrap()
}

/// Each tick's report and logs, every tick profiled.
fn profiled(script: &str, ticks: usize) -> (Vec<Report>, Vec<ScriptLog>) {
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene(script), 0).unwrap();
    let (mut reports, mut logs) = (Vec::new(), Vec::new());
    for _ in 0..ticks {
        engine.begin_script_profile();
        let result = engine.step(&mut runtime);
        reports.push(engine.finish_script_profile());
        result.unwrap();
        logs.extend(runtime.script_logs().iter().cloned());
    }
    (reports, logs)
}

fn row<'a>(report: &'a Report, name: &str) -> &'a MarkerRow {
    report
        .markers
        .iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no {name} row in {:?}", report.markers))
}

const NESTED: &str = r#"
return { on_update = function(t, _, dt, host)
    local a, b, c = host.profile.scope("chunks", function(x, y)
        for i = 1, 3 do
            host.profile.scope("chunk", function() t.translation[1] = t.translation[1] + dt end)
        end
        return x + y, "two", nil
    end, 1, 2)
    assert(a == 3 and b == "two" and c == nil)
end }
"#;

#[test]
fn a_marker_row_counts_its_calls_under_its_callback_and_nests() {
    let (reports, logs) = profiled(NESTED, 2);
    assert!(logs.is_empty(), "{logs:?}");
    let report = &reports[1];
    let outer = row(report, "chunks");
    assert_eq!(
        (outer.callback, outer.source_id.as_str(), outer.parent),
        (Callback::Update, "mover", None)
    );
    assert_eq!(outer.totals.calls, 1);
    let inner = row(report, "chunk");
    let parent = inner.parent.expect("chunk runs inside chunks");
    assert_eq!(report.markers[parent].name, "chunks");
    assert!(
        parent
            < report
                .markers
                .iter()
                .position(|r| r.name == "chunk")
                .unwrap()
    );
    assert_eq!(inner.totals.calls, 3);
    assert!(inner.worst <= inner.totals.time && inner.totals.time <= outer.totals.time);
    assert!(outer.worst == outer.totals.time);
}

#[test]
fn an_error_inside_a_scope_closes_it_and_is_raised_unchanged() {
    let script = r#"
    return { on_update = function(_, _, _, host)
        local plain_ok, plain = pcall(function() error("boom") end)
        local ok, message = pcall(host.profile.scope, "fails", function() error("boom") end)
        assert(not ok and not plain_ok)
        assert(message == plain:gsub(":3:", ":4:"), message .. " / " .. plain)
        host.profile.scope("after", function() end)
    end }
    "#;
    for profile in [false, true] {
        let mut engine = engine();
        let mut runtime = engine.reset_component(&scene(script), 0).unwrap();
        if profile {
            engine.begin_script_profile();
        }
        engine.step(&mut runtime).unwrap();
        if profile {
            let report = engine.finish_script_profile();
            let after = row(&report, "after");
            assert_eq!(after.parent, None, "fails was closed by its error");
            assert_eq!(row(&report, "fails").totals.calls, 1);
        }
        assert!(runtime.script_logs().is_empty());
    }
}

#[test]
fn names_past_the_limit_fold_into_one_row_with_one_warning() {
    let script = format!(
        r#"
    return {{ on_update = function(_, _, _, host)
        for i = 1, {} do host.profile.begin("m" .. i); host.profile.finish() end
        host.profile.scope(42, function() end)
        host.profile.scope(string.rep("x", 200), function() end)
    end }}
    "#,
        crate::script_markers::MAX_NAMES + 10
    );
    let (reports, logs) = profiled(&script, 2);
    let other = row(&reports[0], crate::script_markers::OTHER);
    // Eleven names past the limit (the long one is one of them) and the number.
    assert_eq!(other.totals.calls, 10 + 1 + 1);
    let named = reports[0]
        .markers
        .iter()
        .filter(|row| row.name != crate::script_markers::OTHER)
        .count();
    assert_eq!(named, crate::script_markers::MAX_NAMES);
    assert!(reports[0]
        .markers
        .iter()
        .all(|row| row.name.len() <= crate::script_markers::MAX_NAME_BYTES));
    let warnings: Vec<_> = logs
        .iter()
        .filter(|log| log.level == ScriptLogLevel::Warning)
        .collect();
    assert_eq!(warnings.len(), 1, "{logs:?}");
    assert!(warnings[0].message.contains("marker names"));
}

#[test]
fn a_marker_left_open_is_closed_at_the_end_of_its_callback_with_one_warning() {
    let script = r#"
    return { on_update = function(_, _, _, host)
        host.profile.begin("left open")
        host.profile.begin("inner")
        host.profile.finish()
    end }
    "#;
    let (reports, logs) = profiled(script, 3);
    for report in &reports {
        let open = row(report, "left open");
        assert_eq!(open.totals.calls, 1);
        assert_eq!(
            report.markers[row(report, "inner").parent.unwrap()].name,
            "left open"
        );
    }
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert_eq!(logs[0].level, ScriptLogLevel::Warning);
    assert!(logs[0]
        .message
        .contains("\"left open\" was still open when on_update"));
}

#[test]
fn markers_nest_no_deeper_than_the_limit() {
    let script = r#"
    return { on_update = function(_, _, _, host)
        for i = 1, 20 do host.profile.begin("level" .. i) end
        for i = 1, 20 do host.profile.finish() end
    end }
    "#;
    let (reports, logs) = profiled(script, 1);
    assert_eq!(reports[0].markers.len(), crate::script_markers::MAX_DEPTH);
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert!(logs[0].message.contains("nest deeper"));
}

/// Every object's pose and script log after `ticks` ticks.
fn outcome(script: &str, profile: bool) -> (Vec<rot_scene::Transform>, usize) {
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene(script), 0).unwrap();
    for _ in 0..30 {
        if profile {
            engine.begin_script_profile();
        }
        engine.step(&mut runtime).unwrap();
        if profile {
            engine.finish_script_profile();
        }
    }
    (
        runtime.component_transforms().unwrap().to_vec(),
        runtime.tick() as usize,
    )
}

#[test]
fn markers_leave_the_game_as_it_would_be_without_them() {
    let plain = r#"
    return { on_update = function(t, _, dt)
        for i = 1, 3 do t.translation[1] = t.translation[1] + math.random() * dt end
    end }
    "#;
    let expected = outcome(plain, false);
    for profile in [false, true] {
        assert_eq!(outcome(plain, profile), expected);
        let marked = outcome(
            NESTED.replace("+ dt", "+ math.random() * dt").as_str(),
            profile,
        );
        // NESTED moves three times by a random step each tick, as plain does.
        assert_eq!(marked, expected, "profiled: {profile}");
    }
}

/// The median tick of 10,000 `host.profile.scope` calls, beside the same
/// loop calling the function directly, with the Profiler closed and open.
/// A figure, not a check: it prints and asserts nothing about time.
#[test]
#[ignore = "timing; run with --ignored --nocapture and give the load average"]
fn measure_ten_thousand_marker_calls_with_the_profiler_closed_and_open() {
    const LOOP: &str = r#"
        local count = 0
        local function work() count = count + 1 end
        return { on_update = function(_, _, _, host)
            for _ = 1, 10000 do %CALL% end
        end }
    "#;
    let median = |call: &str, profile: bool| {
        let mut engine = engine();
        let script = LOOP.replace("%CALL%", call);
        let mut runtime = engine.reset_component(&scene(&script), 0).unwrap();
        let mut times: Vec<_> = (0..41)
            .map(|_| {
                if profile {
                    engine.begin_script_profile();
                }
                let start = std::time::Instant::now();
                engine.step(&mut runtime).unwrap();
                let time = start.elapsed();
                if profile {
                    engine.finish_script_profile();
                }
                time
            })
            .skip(1)
            .collect();
        times.sort();
        times[times.len() / 2]
    };
    for (label, call, profile) in [
        ("direct call, Profiler closed", "work()", false),
        (
            "scope, Profiler closed",
            "host.profile.scope(\"work\", work)",
            false,
        ),
        ("direct call, Profiler open", "work()", true),
        (
            "scope, Profiler open",
            "host.profile.scope(\"work\", work)",
            true,
        ),
    ] {
        println!("{label}: {:?} per tick", median(call, profile));
    }
}
