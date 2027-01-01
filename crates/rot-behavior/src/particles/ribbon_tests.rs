//! Line Renderers and Trail Renderers in Play.
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, LiveComponentPatch, Runtime, ScriptLogLevel};
use rot_scene::{
    component_scene::{Component, ComponentInstance, ComponentScene},
    particles::DrawTrailPoint,
    ribbon::{EndCap, LineRenderer, TextureMode, TrailRenderer, CAP_POINTS},
    Transform,
};
use std::sync::Arc;

fn line_scene(line: LineRenderer) -> ComponentScene {
    let mut scene = empty_component_scene("ribbons");
    let mut beam = simple_object("beam", None);
    beam.transform.translation = [10.0, 0.0, 0.0];
    beam.components.push(ComponentInstance {
        id: "line".into(),
        enabled: true,
        kind: Component::LineRenderer(line),
    });
    scene.objects.push(beam);
    scene
}

fn ribbon_points(runtime: &Runtime) -> Vec<DrawTrailPoint> {
    runtime
        .draw_frame()
        .particles()
        .map(|frame| frame.trail_points.clone())
        .unwrap_or_default()
}

fn positions(runtime: &Runtime) -> Vec<[f32; 3]> {
    ribbon_points(runtime)
        .iter()
        .map(|point| point.position)
        .collect()
}

fn move_beam(engine: &mut Engine, runtime: &mut Runtime, x: f32) {
    let patch = LiveComponentPatch {
        transforms: [(
            "beam".into(),
            Transform {
                translation: [x, 0.0, 0.0],
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    };
    assert!(engine.apply_live_patch(runtime, &patch).unwrap());
}

#[test]
fn a_line_follows_its_points_in_local_and_world_space() {
    let line = LineRenderer {
        points: vec![[0.0; 3], [0.0, 2.0, 0.0], [4.0, 2.0, 0.0]],
        start_width: 1.0,
        end_width: 0.0,
        ..Default::default()
    };
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component(&line_scene(line.clone()), 0)
        .unwrap();
    // Drawn from the start, with no particle system in the scene.
    let frame = Arc::clone(runtime.draw_frame().particles().unwrap());
    assert!(frame.particles.is_empty());
    assert_eq!(frame.systems.len(), 1);
    assert_eq!(frame.systems[0].count, 0);
    assert_eq!(frame.systems[0].owner_id.as_deref(), Some("beam"));
    assert_eq!(frame.systems[0].trail, Some(0..3));
    assert_eq!(
        positions(&runtime),
        [[10.0, 0.0, 0.0], [10.0, 2.0, 0.0], [14.0, 2.0, 0.0]]
    );
    // Width by distance along: a third of the way at the corner.
    let widths: Vec<_> = ribbon_points(&runtime)
        .iter()
        .map(|point| point.half_width)
        .collect();
    assert_eq!(widths, [-0.5, 0.5 * (1.0 - 2.0 / 6.0), 0.0]);
    // Local points move with the object.
    move_beam(&mut engine, &mut runtime, -3.0);
    assert_eq!(positions(&runtime)[0], [-3.0, 0.0, 0.0]);

    let world = LineRenderer {
        use_world_space: true,
        ..line
    };
    let mut runtime = engine.reset_component(&line_scene(world), 0).unwrap();
    assert_eq!(positions(&runtime)[0], [0.0; 3]);
    move_beam(&mut engine, &mut runtime, -3.0);
    assert_eq!(
        positions(&runtime),
        [[0.0; 3], [0.0, 2.0, 0.0], [4.0, 2.0, 0.0]],
        "world points stay put"
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(positions(&runtime)[2], [4.0, 2.0, 0.0]);
}

#[test]
fn a_disabled_line_or_object_draws_nothing() {
    let mut scene = line_scene(LineRenderer::default());
    scene.objects[0].components[0].enabled = false;
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert!(runtime.draw_frame().particles().is_none());

    let scene = line_scene(LineRenderer::default());
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert!(runtime.draw_frame().particles().is_some());
    let patch = LiveComponentPatch {
        object_enabled: [("beam".into(), false)].into(),
        ..Default::default()
    };
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    assert!(runtime.draw_frame().particles().is_none());
}

const RETARGET: &str = r#"
local line
local clicks = 0
return {
    on_start = function(_, _, host)
        line = host.self:component("LineRenderer")
        assert(line.point_count == 2)
        line:set_points({{0, 0, 0}, {0, 1, 0}, {0, 1, 5}})
        -- Read back from the tick's start until it commits.
        assert(line.point_count == 2)
    end,
    on_update = function(_, _, _, host)
        assert(line.point_count == 3, line.point_count)
        line:set_point(3, {2, 1, 5})
    end,
    on_click = function(_, _, host)
        clicks = clicks + 1
        line:set_point(1, {0, -1, 0})
    end,
}
"#;

#[test]
fn set_points_and_set_point_commit_with_the_tick() {
    use rot_scene::game_ui::{UiButton, UiInput, UiRect};
    let mut scene = line_scene(LineRenderer::default());
    scene.objects[0].transform.translation = [0.0; 3];
    scene.objects[0].components.extend([
        ComponentInstance {
            id: "rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "button".into(),
            enabled: true,
            kind: Component::UiButton(UiButton::default()),
        },
    ]);
    let mut canvas = simple_object("canvas", None);
    canvas.components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(Default::default()),
    });
    scene.objects.push(canvas);
    scene.objects[0].parent = Some("canvas".into());
    attach_file_script(
        &mut scene,
        "beam",
        "script",
        "retarget",
        "retarget.lua",
        RETARGET,
        Default::default(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    // on_start's set_points committed with the reset.
    assert_eq!(
        positions(&runtime),
        [[0.0; 3], [0.0, 1.0, 0.0], [0.0, 1.0, 5.0]]
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(positions(&runtime)[2], [2.0, 1.0, 5.0]);
    // A UI callback has no time step; the change still draws.
    let before = runtime.tick();
    assert!(engine
        .dispatch_game_ui(
            &mut runtime,
            &UiInput::Click("beam".into()),
            &Default::default()
        )
        .unwrap());
    assert_eq!(runtime.tick(), before);
    assert_eq!(positions(&runtime)[0], [0.0, -1.0, 0.0]);

    // An authored edit in Play replaces what the script set.
    let edited = LineRenderer {
        points: vec![[0.0; 3], [7.0, 0.0, 0.0]],
        ..Default::default()
    };
    let patch = LiveComponentPatch {
        components: vec![(
            "beam".into(),
            ComponentInstance {
                id: "line".into(),
                enabled: true,
                kind: Component::LineRenderer(edited),
            },
        )],
        ..Default::default()
    };
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    assert_eq!(positions(&runtime), [[0.0; 3], [7.0, 0.0, 0.0]]);
}

#[test]
fn scripts_get_errors_for_bad_points() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    for (call, message) in [
        ("line:set_points({{0, 0, 0}})", "2 to 256 points"),
        ("line:set_points({{0, 0, 0}, {0, 0}})", "three numbers"),
        ("line:set_points({{0, 0, 0}, {0, 0, 1e9}})", "within"),
        ("line:set_points({{0, 0, 0}, 5})", "table {x, y, z}"),
        ("line:set_point(3, {0, 0, 0})", "between 1 and 2"),
        ("line:set_point(0, {0, 0, 0})", "between 1 and 2"),
        (
            "assert(host.self:component('LineRenderer', 'other') == nil) error('none')",
            "none",
        ),
    ] {
        let mut scene = line_scene(LineRenderer::default());
        let code = format!(
            "return {{ on_start = function(_, _, host)\n\
             local line = host.self:component('LineRenderer', 'line')\n{call}\nend }}"
        );
        attach_file_script(
            &mut scene,
            "beam",
            "script",
            "bad",
            "bad.lua",
            &code,
            Default::default(),
        );
        let error = engine.reset_component(&scene, 0).unwrap_err();
        assert!(error.message.contains(message), "{call}: {error:?}");
    }
}

#[test]
fn lines_replay_the_same() {
    let mut scene = line_scene(LineRenderer::default());
    attach_file_script(
        &mut scene,
        "beam",
        "script",
        "sweep",
        "sweep.lua",
        r#"
local t = 0
return {
    on_update = function(_, _, _, host)
        t = t + 0.1
        host.self:component("LineRenderer"):set_point(2, {math.sin(t), 1, math.cos(t)})
    end,
}
"#,
        Default::default(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let run = |engine: &mut Engine| {
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        (0..30)
            .map(|_| {
                engine.step(&mut runtime).unwrap();
                ribbon_points(&runtime)
            })
            .collect::<Vec<_>>()
    };
    let first = run(&mut engine);
    assert_eq!(first, run(&mut engine));
    assert_ne!(first[0], first[29]);
}

#[test]
fn ribbons_beyond_the_limit_are_left_out_with_one_warning() {
    let mut scene = empty_component_scene("many-lines");
    for index in 0..300 {
        let mut object = simple_object(&format!("beam-{index:03}"), None);
        object.transform.translation = [index as f32, 0.0, 0.0];
        object.components.push(ComponentInstance {
            id: format!("line-{index:03}"),
            enabled: true,
            kind: Component::LineRenderer(LineRenderer::default()),
        });
        scene.objects.push(object);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let frame = Arc::clone(runtime.draw_frame().particles().unwrap());
    assert_eq!(frame.systems.len(), rot_scene::ribbon::MAX_RIBBONS);
    assert_eq!(
        frame.systems.last().unwrap().owner_id.as_deref(),
        Some("beam-255"),
        "the first in object order"
    );
    let warnings = |runtime: &Runtime| {
        runtime
            .script_logs()
            .iter()
            .filter(|log| log.level == ScriptLogLevel::Warning)
            .map(|log| log.message.clone())
            .collect::<Vec<_>>()
    };
    let first = warnings(&runtime);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(first[0].contains("44 more"), "{first:?}");
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
        assert!(warnings(&runtime).is_empty());
    }
}

fn trail_scene(trail: TrailRenderer, script: &str) -> ComponentScene {
    let mut scene = empty_component_scene("trails");
    let mut runner = simple_object("runner", None);
    runner.components.push(ComponentInstance {
        id: "trail".into(),
        enabled: true,
        kind: Component::TrailRenderer(trail),
    });
    scene.objects.push(runner);
    attach_file_script(
        &mut scene,
        "runner",
        "script",
        "run",
        "run.lua",
        script,
        Default::default(),
    );
    scene
}

/// Moves the object 0.1 along +X each tick until tick `STOP`, with `EXTRA`
/// run each tick after the move.
const RUN: &str = r#"
local ticks = 0
return {
    on_update = function(pose, _, _, host)
        ticks = ticks + 1
        if ticks <= STOP then
            pose.translation[1] = pose.translation[1] + 0.1
        end
        local trail = host.self:component("TrailRenderer")
        EXTRA
    end,
}
"#;

fn run(stop: u32, extra: &str) -> String {
    RUN.replace("STOP", &stop.to_string())
        .replace("EXTRA", extra)
}

fn steps(engine: &mut Engine, runtime: &mut Runtime, count: usize) {
    for _ in 0..count {
        engine.step(runtime).unwrap();
    }
}

/// From the head to the tail along X.
fn length(points: &[DrawTrailPoint]) -> f32 {
    points.first().map_or(0.0, |head| {
        head.position[0] - points.last().unwrap().position[0]
    })
}

fn half_trail() -> TrailRenderer {
    TrailRenderer {
        time: 0.5,
        start_width: 1.0,
        end_width: 0.0,
        ..Default::default()
    }
}

#[test]
fn a_moving_object_leaves_a_trail_its_time_long_that_fades_and_shortens_when_it_stops() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let dt = Limits::default().fixed_dt as f32;
    let mut runtime = engine
        .reset_component(&trail_scene(half_trail(), &run(120, "")), 0)
        .unwrap();
    // Nothing yet: the object has not moved.
    assert!(ribbon_points(&runtime).is_empty());
    steps(&mut engine, &mut runtime, 60);
    let points = ribbon_points(&runtime);
    let frame = Arc::clone(runtime.draw_frame().particles().unwrap());
    assert_eq!(frame.systems.len(), 1);
    assert_eq!(frame.systems[0].count, 0);
    assert_eq!(frame.systems[0].owner_id.as_deref(), Some("runner"));
    let (head, tail) = (points[0], *points.last().unwrap());
    // The head is at the object, which has moved 60 × 0.1.
    assert!((head.position[0] - 6.0).abs() < 1e-3, "{head:?}");
    // The tail is where the object was half a second ago: 0.5 s at 0.1 a tick.
    let reach = 0.5 * 0.1 / dt;
    assert!((length(&points) - reach).abs() < 1e-3, "{points:?}");
    // Full width and colour at the object, nothing at the tail.
    assert_eq!(head.half_width, -0.5, "a new ribbon starts here");
    assert!(tail.half_width.abs() < 1e-3, "{tail:?}");
    assert_eq!(head.color[3], 1.0);
    assert!(tail.color[3] < 1e-3, "{tail:?}");
    assert!(points.windows(2).all(|pair| {
        pair[0].color[3] >= pair[1].color[3] && pair[0].position[0] > pair[1].position[0]
    }));
    assert!(points.len() <= TrailRenderer::POINTS);

    // It stops after tick 120: the trail shortens, then is gone after Time.
    steps(&mut engine, &mut runtime, 60 + 15);
    let shorter = ribbon_points(&runtime);
    assert!(
        (length(&shorter) - (reach - 1.5)).abs() < 1e-3,
        "{shorter:?}"
    );
    steps(&mut engine, &mut runtime, 16);
    assert!(ribbon_points(&runtime).is_empty());
    assert!(runtime.draw_frame().particles().is_none());
}

#[test]
fn a_long_trail_keeps_at_most_64_points() {
    let trail = TrailRenderer {
        time: 2.0,
        ..half_trail()
    };
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component(&trail_scene(trail, &run(1000, "")), 0)
        .unwrap();
    steps(&mut engine, &mut runtime, 300);
    let points = ribbon_points(&runtime);
    assert!(
        (60..=TrailRenderer::POINTS).contains(&points.len()),
        "{}",
        points.len()
    );
    let reach = 2.0 * 0.1 / Limits::default().fixed_dt as f32;
    assert!(
        (length(&points) - reach).abs() < 1e-2,
        "{}",
        length(&points)
    );
}

#[test]
fn set_emitting_and_clear_commit_with_the_tick() {
    let extra = r#"
        if ticks == 30 then
            assert(trail.emitting)
            trail:clear()
        elseif ticks == 40 then
            trail:set_emitting(false)
            -- Read back from the tick's start until it commits.
            assert(trail.emitting)
        elseif ticks == 41 then
            assert(not trail.emitting)
        elseif ticks == 80 then
            trail:set_emitting(true)
        end
    "#;
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component(&trail_scene(half_trail(), &run(1000, extra)), 0)
        .unwrap();
    steps(&mut engine, &mut runtime, 29);
    assert!(length(&ribbon_points(&runtime)) > 2.0);
    // Cleared at tick 30: only the step since then remains.
    steps(&mut engine, &mut runtime, 1);
    assert!(
        length(&ribbon_points(&runtime)) < 0.11,
        "{:?}",
        ribbon_points(&runtime)
    );
    steps(&mut engine, &mut runtime, 10);
    assert!(length(&ribbon_points(&runtime)) > 0.9);
    // Stopped at tick 40 while still moving: the head stays at the last
    // point and the rest runs out within Time.
    steps(&mut engine, &mut runtime, 31);
    assert!(ribbon_points(&runtime).is_empty());
    steps(&mut engine, &mut runtime, 20);
    assert!(length(&ribbon_points(&runtime)) > 0.9, "started again");
}

#[test]
fn a_disabled_trail_loses_its_points() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut scene = trail_scene(half_trail(), &run(1000, ""));
    // A disabled component draws nothing.
    scene.objects[0].components[0].enabled = false;
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    steps(&mut engine, &mut runtime, 20);
    assert!(ribbon_points(&runtime).is_empty());

    scene.objects[0].components[0].enabled = true;
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    steps(&mut engine, &mut runtime, 20);
    assert!(length(&ribbon_points(&runtime)) > 1.0);
    let toggle = |engine: &mut Engine, runtime: &mut Runtime, enabled| {
        let patch = LiveComponentPatch {
            object_enabled: [("runner".into(), enabled)].into(),
            ..Default::default()
        };
        assert!(engine.apply_live_patch(runtime, &patch).unwrap());
    };
    toggle(&mut engine, &mut runtime, false);
    assert!(runtime.draw_frame().particles().is_none());
    toggle(&mut engine, &mut runtime, true);
    // Back on, the trail starts again from where the object is.
    assert!(ribbon_points(&runtime).is_empty());
    steps(&mut engine, &mut runtime, 1);
    assert!(length(&ribbon_points(&runtime)) < 0.21);
}

#[test]
fn trails_replay_the_same() {
    let scene = trail_scene(
        half_trail(),
        &run(
            1000,
            "pose.translation[2] = math.sin(ticks * 0.2)\n\
             if ticks % 25 == 0 then trail:set_emitting(not trail.emitting) end",
        ),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let run = |engine: &mut Engine| {
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        (0..90)
            .map(|_| {
                engine.step(&mut runtime).unwrap();
                ribbon_points(&runtime)
            })
            .collect::<Vec<_>>()
    };
    let first = run(&mut engine);
    assert_eq!(first, run(&mut engine));
    assert_ne!(first[20], first[60]);
}

/// Trails with none of the later options, among them the ribbons sample's as
/// it was when they were added, along a path that stops and turns back. The
/// digest is from the code before them.
#[test]
fn trails_without_options_draw_as_before() {
    use sha2::{Digest, Sha256};
    let mut scene = line_scene(LineRenderer::default());
    let sample = serde_json::json!({
        "start_width": 0.35, "start_color": [1.0, 0.75, 0.3, 1.0],
        "end_color": [1.0, 0.3, 0.1, 0.0], "blend": "additive",
    });
    for (id, trail) in [
        ("sample", serde_json::from_value(sample).unwrap()),
        ("default", TrailRenderer::default()),
        (
            "short",
            TrailRenderer {
                time: 0.1,
                end_width: 0.8,
                ..Default::default()
            },
        ),
    ] {
        scene.objects[0].components.push(ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::TrailRenderer(trail),
        });
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut hash = Sha256::new();
    for tick in 0..200_u16 {
        // Out for 80 ticks, still for 40, then back.
        let along = match tick {
            0..80 => tick,
            80..120 => 80,
            _ => 200 - tick,
        };
        if !(81..=120).contains(&tick) {
            move_beam(&mut engine, &mut runtime, f32::from(along) * 0.125);
        }
        engine.step(&mut runtime).unwrap();
        let points = ribbon_points(&runtime);
        hash.update((points.len() as u64).to_le_bytes());
        for point in points {
            let values = point.position.into_iter().chain([point.half_width]);
            let values = values.chain(point.tangent).chain([point.fade]);
            for value in values.chain(point.color) {
                hash.update(value.to_le_bytes());
            }
        }
    }
    assert_eq!(
        format!("{:x}", hash.finalize()),
        "430e8d21c065631b7f4e144ce2fe4e11ed72dd3450d24b5c168649282760b15a"
    );
}

/// A curve and a gradient as a scene file gives them.
fn styled<T: serde::de::DeserializeOwned>(mut fields: serde_json::Value) -> T {
    fields["width_curve"] = serde_json::json!({"keys": [
        {"time": 0.0, "value": 1.0, "ease": "smooth"}, {"time": 0.6, "value": 0.2, "ease": "step"},
        {"time": 1.0, "value": 1.5},
    ]});
    fields["gradient"] = serde_json::json!({
        "colors": [{"time": 0.0, "color": [1.0, 0.0, 0.0]}, {"time": 0.3, "color": [0.0, 1.0, 0.0]}],
        "alphas": [{"time": 0.4, "alpha": 1.0}, {"time": 0.9, "alpha": 0.0}],
    });
    serde_json::from_value(fields).unwrap()
}

#[test]
fn a_styled_line_draws_the_same_in_play_as_in_edit_and_keeps_its_point_count() {
    let line: LineRenderer = styled(serde_json::json!({}));
    let mut scene = line_scene(line.clone());
    let edit = rot_scene::ribbon::authored_lines(&scene).unwrap();
    assert_eq!(edit.trail_points.len(), 2 + line.cuts().len());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let play = runtime.draw_frame().particles().unwrap();
    assert_eq!(play.trail_points, edit.trail_points);
    assert_eq!(play.systems[0].center, edit.systems[0].center);

    // The script counts and sets its own two or three points only.
    attach_file_script(
        &mut scene,
        "beam",
        "script",
        "retarget",
        "retarget.lua",
        RETARGET,
        Default::default(),
    );
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(ribbon_points(&runtime).len(), 3 + line.cuts().len());
}

#[test]
fn a_live_edit_restyles_a_trail_and_keeps_where_it_was() {
    let mut scene = line_scene(LineRenderer::default());
    scene.objects[0].components[0].kind = Component::TrailRenderer(TrailRenderer::default());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for tick in 0..70_u8 {
        move_beam(&mut engine, &mut runtime, f32::from(tick));
        engine.step(&mut runtime).unwrap();
    }
    let plain = positions(&runtime);
    let trail: TrailRenderer = styled(serde_json::json!({}));
    let mut component = scene.objects[0].components[0].clone();
    component.kind = Component::TrailRenderer(trail.clone());
    let patch = LiveComponentPatch {
        components: vec![("beam".into(), component)],
        ..Default::default()
    };
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    let restyled = ribbon_points(&runtime);
    assert!(restyled.len() > plain.len(), "points for the curve");
    for place in &plain {
        assert!(restyled.iter().any(|point| point.position == *place));
    }
    let tail = restyled.last().unwrap();
    assert_eq!(tail.half_width, 0.375, "the last key at the tail");
    assert_eq!(tail.color, [0.0, 1.0, 0.0, 0.0]);
}

fn alongs(runtime: &Runtime) -> Vec<f32> {
    let frame = runtime.draw_frame().particles();
    frame.map_or_else(Vec::new, |frame| frame.trail_alongs.clone())
}

#[test]
fn a_texture_added_in_play_lies_along_the_trail_that_is_there() {
    let mut trail = TrailRenderer {
        texture_mode: TextureMode::Tile,
        tile_length: 0.7,
        ..half_trail()
    };
    let mut engine = Engine::new(Limits::default()).unwrap();
    let scene = trail_scene(trail.clone(), &run(100, ""));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    steps(&mut engine, &mut runtime, 10);
    assert!(alongs(&runtime).is_empty());
    trail.texture = Some("rope".into());
    let mut component = scene.objects[0].components[0].clone();
    component.kind = Component::TrailRenderer(trail);
    let patch = LiveComponentPatch {
        components: vec![("runner".into(), component)],
        ..Default::default()
    };
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    for _ in 0..3 {
        let (points, alongs) = (ribbon_points(&runtime), alongs(&runtime));
        assert!(points.len() == alongs.len() && points.len() > 5);
        let copies = |at: usize| points[at].position[0] / 0.7 + alongs[at];
        for at in 1..points.len() {
            assert!((copies(at) - copies(0)).abs() < 1e-3, "{alongs:?}");
        }
        steps(&mut engine, &mut runtime, 5);
    }
}

/// How far `value` is from the nearest whole number.
fn off_whole(value: f32) -> f32 {
    (value - value.round()).abs()
}

#[test]
fn a_tiled_trail_stays_with_the_ground_while_its_tail_goes() {
    let trail = TrailRenderer {
        time: 0.5,
        texture: Some("rope".into()),
        texture_mode: TextureMode::Tile,
        tile_length: 0.7,
        ..Default::default()
    };
    let mut engine = Engine::new(Limits::default()).unwrap();
    // It moves for 100 ticks, then stands while the rest runs out.
    let scene = trail_scene(trail, &run(100, ""));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut tails = Vec::new();
    for tick in 1..=125 {
        engine.step(&mut runtime).unwrap();
        let (points, alongs) = (ribbon_points(&runtime), alongs(&runtime));
        assert_eq!(points.len(), alongs.len());
        assert!(points.len() >= 2, "tick {tick}");
        for (point, along) in points.iter().zip(&alongs) {
            // The trail began at 0, and a copy starts every 0.7 from there.
            let copies = point.position[0] / 0.7 + along;
            assert!(off_whole(copies) < 1e-3, "tick {tick}: {point:?} {along}");
        }
        tails.push(points.last().unwrap().position[0]);
    }
    assert!(tails[124] > 8.0, "the tail went: {}", tails[124]);
}

#[test]
fn a_texture_scrolls_on_game_time_and_keeps_its_place_across_an_edit() {
    let line = LineRenderer {
        texture: Some("rope".into()),
        scroll: 0.5,
        ..Default::default()
    };
    let mut scene = line_scene(line.clone());
    attach_file_script(
        &mut scene,
        "beam",
        "script",
        "slow",
        "slow.lua",
        "return { on_update = function(_, _, _, host)\n\
         if host.frame() == 20 then host.set_time_scale(0) end\nend }",
        Default::default(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(alongs(&runtime), [0.0, 1.0]);
    steps(&mut engine, &mut runtime, 10);
    let dt = Limits::default().fixed_dt as f32;
    let expected = 1.0 - 10.0 * dt * 0.5;
    let moved = alongs(&runtime);
    assert!((moved[0] - expected).abs() < 1e-5, "{moved:?}");
    assert!((moved[1] - moved[0] - 1.0).abs() < 1e-5, "{moved:?}");
    // Paused, there are no ticks; drawing again moves nothing.
    move_beam(&mut engine, &mut runtime, 3.0);
    assert_eq!(alongs(&runtime), moved);

    // A new speed goes on from here.
    let mut component = scene.objects[0].components[0].clone();
    component.kind = Component::LineRenderer(LineRenderer {
        scroll: -1.0,
        ..line
    });
    let patch = LiveComponentPatch {
        components: vec![("beam".into(), component)],
        ..Default::default()
    };
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    assert_eq!(alongs(&runtime), moved);
    steps(&mut engine, &mut runtime, 1);
    let back = alongs(&runtime);
    assert!((back[0] - moved[0] - dt).abs() < 1e-5, "{back:?}");

    // At Time Scale 0 ticks go on and the texture stands.
    steps(&mut engine, &mut runtime, 20);
    assert_eq!(runtime.time_scale(), 0.0);
    let still = alongs(&runtime);
    steps(&mut engine, &mut runtime, 20);
    assert_eq!(alongs(&runtime), still);
}

#[test]
fn a_textured_line_starts_play_as_it_shows_in_edit() {
    let line = LineRenderer {
        points: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 3.0, 0.0]],
        texture: Some("rope".into()),
        texture_mode: TextureMode::Tile,
        tile_length: 0.3,
        ..Default::default()
    };
    let scene = line_scene(line);
    let edit = rot_scene::ribbon::authored_lines(&scene).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let play = runtime.draw_frame().particles().unwrap();
    assert_eq!(play.trail_alongs, edit.trail_alongs);
    assert_eq!(play.systems[0].texture, edit.systems[0].texture);
    assert_eq!(play.systems[0].trail_picture, edit.systems[0].trail_picture);
    // Untextured, nothing is added.
    let runtime = engine
        .reset_component(&line_scene(LineRenderer::default()), 0)
        .unwrap();
    assert!(alongs(&runtime).is_empty());
}

#[test]
fn a_script_moves_a_loop_and_edit_shows_the_same_loop() {
    let line = LineRenderer {
        points: vec![[0.0; 3], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0]],
        looped: true,
        texture: Some("rope".into()),
        ..Default::default()
    };
    let mut scene = line_scene(line);
    let edit = rot_scene::ribbon::authored_lines(&scene).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let play = runtime.draw_frame().particles().unwrap();
    assert_eq!(play.trail_points, edit.trail_points);
    assert_eq!(play.trail_alongs, edit.trail_alongs);
    assert_eq!(play.systems[0].trail_picture, edit.systems[0].trail_picture);

    // The script counts its own points, and the line closes at its new first.
    attach_file_script(
        &mut scene,
        "beam",
        "script",
        "close",
        "close.lua",
        "return { on_update = function(_, _, _, host)\n\
         local line = host.self:component('LineRenderer')\n\
         assert(line.point_count == 3)\n\
         line:set_point(1, {0, 1, 0})\nend }",
        Default::default(),
    );
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let drawn = positions(&runtime);
    assert_eq!(drawn.len(), 4);
    assert_eq!(drawn[0], [10.0, 1.0, 0.0]);
    assert_eq!(drawn[3], drawn[0]);
}

#[test]
fn a_trail_that_turns_back_keeps_round_ends() {
    let trail = TrailRenderer {
        end_width: 0.5,
        end_cap: EndCap::Round,
        ..half_trail()
    };
    // Out along X for 10 ticks and back along the same line.
    let back = "if ticks > 10 then pose.translation[1] = pose.translation[1] - 0.2 end";
    let scene = trail_scene(trail, &run(1000, back));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for tick in 1..=60 {
        engine.step(&mut runtime).unwrap();
        let points = ribbon_points(&runtime);
        assert!(points.len() >= 2 + 2 * CAP_POINTS, "tick {tick}");
        assert!(points.iter().all(|point| {
            let tangent = glam::Vec3::from_array(point.tangent);
            (tangent.length() - 1.0).abs() < 1e-4 && point.position.iter().all(|at| at.is_finite())
        }));
        // The head is round the way the object goes.
        let ahead = points[0].position[0] - points[CAP_POINTS].position[0];
        assert_eq!(ahead > 0.0, tick <= 10, "tick {tick}: {ahead}");
    }
}

/// A line and a trail on one object that moves 0.1 a tick, both 1 wide and
/// textured. `script` runs each tick with `line`, `trail` and `ticks`.
fn both_scene(script: &str) -> ComponentScene {
    let trail = TrailRenderer {
        end_width: 1.0,
        end_color: [1.0; 4],
        texture: Some("rope".into()),
        ..half_trail()
    };
    let code = format!("local line = host.self:component('LineRenderer')\n{script}");
    let mut scene = trail_scene(trail, &run(1000, &code));
    scene.objects[0].components.push(ComponentInstance {
        id: "line".into(),
        enabled: true,
        kind: Component::LineRenderer(LineRenderer {
            start_width: 1.0,
            end_width: 1.0,
            end_cap: EndCap::Round,
            texture: Some("rope".into()),
            texture_mode: TextureMode::Tile,
            ..Default::default()
        }),
    });
    scene
}

/// The widest half width, the first colour and where the texture starts, for
/// each ribbon.
fn looks(runtime: &Runtime) -> Vec<(f32, [f32; 4], f32)> {
    let Some(frame) = runtime.draw_frame().particles() else {
        return Vec::new();
    };
    let ribbons = frame.systems.iter().map(|system| {
        let points = &frame.trail_points[system.trail.clone().unwrap()];
        let widest = points.iter().map(|point| point.half_width.abs());
        let first = system.trail_picture.unwrap().first;
        let widest = widest.fold(0.0, f32::max);
        (widest, points[0].color, frame.trail_alongs[first])
    });
    ribbons.collect()
}

#[test]
fn a_script_changes_the_width_color_and_texture_of_both_ribbons() {
    let scene = both_scene(
        r#"
        for _, ribbon in ipairs({ line, trail }) do
            local color = ribbon.color
            if ticks == 5 then
                assert(ribbon.width_scale == 1 and ribbon.texture_offset == 0)
                assert(#color == 4 and color[1] == 1 and color[4] == 1)
                ribbon:set_width_scale(0.5)
                ribbon:set_color({ 0.5, 1, 0, 0.25 })
                ribbon:set_texture_offset(0.25)
                -- Read back from the tick's start until it commits.
                assert(ribbon.width_scale == 1)
            elseif ticks == 6 then
                assert(ribbon.width_scale == 0.5 and ribbon.texture_offset == 0.25)
                assert(color[1] == 0.5 and color[3] == 0 and color[4] == 0.25)
                -- A left-out alpha stays.
                ribbon:set_color({ 1, 1, 1 })
            end
        end"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    steps(&mut engine, &mut runtime, 4);
    let before = looks(&runtime);
    assert_eq!(before.len(), 2);
    assert!(before
        .iter()
        .all(|look| look.0 == 0.5 && look.1 == [1.0; 4]));
    steps(&mut engine, &mut runtime, 1);
    let after = looks(&runtime);
    let moved = |after: &[(f32, [f32; 4], f32)], of: usize| after[of].2 - before[of].2;
    for (of, look) in after.iter().enumerate() {
        assert_eq!((look.0, look.1), (0.25, [0.5, 1.0, 0.0, 0.25]), "{of}");
    }
    // The stretched trail starts at 0, now a quarter back; the round end of
    // the narrower line is a quarter shorter too.
    assert!((moved(&after, 0) - 0.75).abs() < 1e-5, "{after:?}");
    assert!((moved(&after, 1) - 1.0).abs() < 1e-5, "{after:?}");
    let frame = runtime.draw_frame().particles().unwrap();
    assert!(frame.systems[0].trail_picture.unwrap().repeats, "moved");

    // Kept while the game goes on.
    steps(&mut engine, &mut runtime, 40);
    for look in looks(&runtime) {
        assert_eq!((look.0, look.1), (0.25, [1.0, 1.0, 1.0, 0.25]));
    }
    // Another part of the scene changes: still kept. The component itself is
    // edited: back to what it says.
    let edit = |engine: &mut Engine, runtime: &mut Runtime, index: usize| {
        let mut component = scene.objects[0].components[index].clone();
        match &mut component.kind {
            Component::TrailRenderer(trail) => trail.time = 0.4,
            Component::LineRenderer(line) => line.points[1] = [0.0, 0.0, 2.0],
            other => panic!("{other:?}"),
        }
        let patch = LiveComponentPatch {
            components: vec![("runner".into(), component)],
            ..Default::default()
        };
        assert!(engine.apply_live_patch(runtime, &patch).unwrap());
    };
    edit(&mut engine, &mut runtime, 0);
    let now = looks(&runtime);
    assert_eq!((now[0].0, now[0].1), (0.5, [1.0; 4]));
    assert_eq!((now[1].0, now[1].1[3]), (0.25, 0.25));
    let line = scene.objects[0].components.len() - 1;
    edit(&mut engine, &mut runtime, line);
    let now = looks(&runtime);
    assert_eq!((now[1].0, now[1].1), (0.5, [1.0; 4]));
    // The scripts read that too, and a new Play starts as authored.
    let fresh = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(looks(&fresh)[0].0, 0.5);
}

/// The first color of the trail, then of the line.
fn colors_after(scene: &ComponentScene, ticks: usize) -> [[f32; 4]; 2] {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    steps(&mut engine, &mut runtime, ticks);
    let looks = looks(&runtime);
    [looks[0].1, looks[1].1]
}

#[test]
fn a_line_color_without_alpha_keeps_the_alpha_staged_before_it() {
    let scene = both_scene(
        r#"
        if ticks == 5 then
            trail:set_color({ 1, 1, 1, 0.9 })
            line:set_color({ 1, 0, 0, 0.75 })
            line:set_color({ 0.5, 1, 0, 0.25 })
            -- Another ribbon's color is not this one's.
            trail:set_color({ 0, 0, 1, 0.5 })
            line:set_color({ 0, 1, 1 })
        end"#,
    );
    assert_eq!(colors_after(&scene, 5)[1], [0.0, 1.0, 1.0, 0.25]);
}

#[test]
fn a_trail_color_without_alpha_keeps_the_alpha_staged_before_it() {
    let scene = both_scene(
        r#"
        if ticks == 5 then
            line:set_color({ 1, 1, 1, 0.9 })
            trail:set_color({ 1, 0, 0, 0.75 })
            trail:set_color({ 0.5, 1, 0, 0.25 })
            -- Another ribbon's color is not this one's.
            line:set_color({ 0, 0, 1, 0.5 })
            trail:set_color({ 0, 1, 1 })
        end"#,
    );
    assert_eq!(colors_after(&scene, 5)[0], [0.0, 1.0, 1.0, 0.25]);
}

#[test]
fn a_texture_offset_adds_to_scroll() {
    let line = LineRenderer {
        texture: Some("rope".into()),
        scroll: 0.5,
        ..Default::default()
    };
    let mut scene = line_scene(line);
    attach_file_script(
        &mut scene,
        "beam",
        "script",
        "move",
        "move.lua",
        "return { on_update = function(_, _, _, host)\n\
         host.self:component('LineRenderer'):set_texture_offset(-1e9 - 0.25)\nend }",
        Default::default(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    steps(&mut engine, &mut runtime, 12);
    let scrolled = 12.0 * Limits::default().fixed_dt as f32 * 0.5;
    let start = alongs(&runtime)[0];
    let expected = (0.25 - scrolled).rem_euclid(1.0);
    assert!((start - expected).abs() < 1e-5, "{start} {expected}");
}

#[test]
fn bad_ribbon_looks_are_refused_by_name() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    for kind in ["LineRenderer", "TrailRenderer"] {
        for (call, message) in [
            ("set_width_scale(-1)", format!("{kind}:set_width_scale")),
            ("set_width_scale(1001)", "between 0 and 1000".into()),
            ("set_width_scale(0/0)", "between 0 and 1000".into()),
            ("set_color({ 1, 1 })", "set_color requires 3 or 4".into()),
            ("set_color({ 1, 1, 2 })", "set_color".into()),
            ("set_texture_offset(1/0)", "a finite number".into()),
        ] {
            let scene = both_scene(&format!("host.self:component('{kind}'):{call}"));
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            let error = engine.step(&mut runtime).unwrap_err();
            assert!(error.message.contains(&message), "{call}: {error:?}");
        }
    }
}

/// 256 lines of 256 points that a script-moved camera would redraw each tick,
/// plain and with every option. Run it in a release build.
#[test]
#[ignore = "benchmark: 256 ribbons of 256 points; run in a release build"]
fn full_ribbons_timing() {
    let points: Vec<_> = (0..256)
        .map(|at| {
            let turn = at as f32 * 0.1;
            [turn.cos() * 4.0, at as f32 * 0.01, turn.sin() * 4.0]
        })
        .collect();
    let plain = LineRenderer {
        points,
        ..Default::default()
    };
    let mut full: LineRenderer = styled(serde_json::json!({
        "texture": "rope", "texture_mode": "tile", "scroll": 0.5, "end_cap": "round",
    }));
    full.points = plain.points.clone();
    let looped = LineRenderer {
        looped: true,
        ..full.clone()
    };
    let mut engine = Engine::new(Limits::default()).unwrap();
    for (name, line) in [("plain", plain), ("full", full), ("full, looped", looped)] {
        let mut scene = empty_component_scene("full-ribbons");
        for index in 0..rot_scene::ribbon::MAX_RIBBONS {
            let mut object = simple_object(&format!("line-{index:03}"), None);
            object.components.push(ComponentInstance {
                id: format!("ribbon-{index:03}"),
                enabled: true,
                kind: Component::LineRenderer(line.clone()),
            });
            scene.objects.push(object);
        }
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        steps(&mut engine, &mut runtime, 5);
        let mut times: Vec<_> = (0..60)
            .map(|_| {
                let start = std::time::Instant::now();
                engine.step(&mut runtime).unwrap();
                start.elapsed()
            })
            .collect();
        times.sort_unstable();
        let points = ribbon_points(&runtime).len();
        assert!(points >= 256 * 256);
        println!("{name}: {points} points, median tick {:?}", times[30]);
    }
}

/// Ribbons without options, as they were before P5B-311: 256 lines of 256
/// points and 256 trails of 64. It uses nothing newer, so it can be pasted into
/// the revision before the package and timed there.
#[test]
#[ignore = "benchmark: 256 plain lines, then 256 plain trails; run in a release build"]
fn plain_ribbons_timing() {
    let line = Component::LineRenderer(LineRenderer {
        points: (0..256)
            .map(|at| {
                let turn = at as f32 * 0.1;
                [turn.cos() * 4.0, at as f32 * 0.01, turn.sin() * 4.0]
            })
            .collect(),
        ..Default::default()
    });
    let trail = Component::TrailRenderer(TrailRenderer::default());
    let mut engine = Engine::new(Limits::default()).unwrap();
    for (name, kind, most) in [("lines", line, 256), ("trails", trail, 64)] {
        let mut scene = trail_scene(TrailRenderer::default(), &run(1_000_000, ""));
        scene.objects[0]
            .components
            .retain(|part| part.id != "trail");
        for index in 0..rot_scene::ribbon::MAX_RIBBONS {
            let mut object = simple_object(&format!("ribbon-{index:03}"), Some("runner"));
            object.components.push(ComponentInstance {
                id: format!("part-{index:03}"),
                enabled: true,
                kind: kind.clone(),
            });
            scene.objects.push(object);
        }
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        steps(&mut engine, &mut runtime, 130);
        let mut times: Vec<_> = (0..120)
            .map(|_| {
                let start = std::time::Instant::now();
                engine.step(&mut runtime).unwrap();
                start.elapsed()
            })
            .collect();
        times.sort_unstable();
        let points = ribbon_points(&runtime).len();
        assert!(points > 256 * most / 2, "{name}: {points}");
        println!("{name}: {points} points, median tick {:?}", times[60]);
    }
}
