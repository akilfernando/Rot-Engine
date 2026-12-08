//! Timed moves, resizes and fades of a Rect Transform.
use rot_scene::component_scene::{Component, ComponentInstance};
use rot_scene::game_ui::UiRect;

use crate::lua_component_tests::simple_object;
use crate::lua_game_ui_rect_tests::{logs, play, scene};
use crate::{Engine, Limits};

fn dt() -> f32 {
    Limits::default().fixed_dt as f32
}

/// Position, size and opacity overrides after one tick.
type Values = (Option<[f32; 2]>, Option<[f32; 2]>, Option<f32>);

/// Run `script` for `ticks` fixed ticks and return the panel's Play values
/// after each.
fn run(script: &str, ticks: usize) -> Vec<Values> {
    let scene = scene(script);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            play(&runtime)
        })
        .collect()
}

const MOVE_AND_FADE: &str = r#"return { on_update = function(_, _, _, host)
    local rect = host.find("panel"):component("UiRect")
    if host.frame() == 1 then
        rect:move_to(-90, 20, 0.5)
        rect:fade_to(0, 0.25, "smooth")
        host.log(tostring(rect.moving) .. " " .. tostring(rect.fading) .. " " .. tostring(rect.resizing))
    elseif host.frame() == 40 then
        host.log(tostring(rect.moving) .. " " .. tostring(rect.fading))
    end
end }"#;

#[test]
fn a_move_and_a_fade_advance_with_the_fixed_tick_and_end_at_their_values() {
    let seen = run(MOVE_AND_FADE, 40);
    // Tick 1 starts them from what shows: position (10, 20), opacity 1.
    assert_eq!(seen[0], (None, None, None));
    let ticks_for = |seconds: f32| (seconds / dt()).ceil() as usize;
    // Linear: after n ticks, n * dt of 0.5 seconds of the way.
    for n in [1, 5, 15] {
        let fraction = n as f32 * dt() / 0.5;
        let [x, y] = seen[n].0.unwrap();
        assert!((x - (10.0 - 100.0 * fraction)).abs() < 1e-3, "{n}: {x}");
        assert_eq!(y, 20.0);
    }
    // Smooth: half way in time is half way in value, and slower at the
    // ends than linear.
    let half = ticks_for(0.125);
    if (half as f32 * dt() - 0.125).abs() < 1e-6 {
        assert!((seen[half].2.unwrap() - 0.5).abs() < 1e-5);
    }
    assert!(seen[1].2.unwrap() > 1.0 - dt() / 0.25);
    // Each ends exactly at its value and then stays.
    let fade_end = ticks_for(0.25);
    let move_end = ticks_for(0.5);
    assert_eq!(seen[fade_end].2, Some(0.0));
    assert_eq!(seen[move_end].0, Some([-90.0, 20.0]));
    assert_eq!(seen[39], (Some([-90.0, 20.0]), None, Some(0.0)));
}

#[test]
fn replays_of_the_same_ticks_are_identical() {
    assert_eq!(run(MOVE_AND_FADE, 40), run(MOVE_AND_FADE, 40));
}

#[test]
fn moving_fading_and_resizing_report_a_running_change() {
    let scene = scene(MOVE_AND_FADE);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(logs(&runtime), ["true true false"]);
    for _ in 1..40 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(logs(&runtime), ["false false"]);
}

#[test]
fn a_newer_call_replaces_an_older_one_from_where_it_is() {
    let seen = run(
        &r#"return { on_update = function(_, _, _, host)
            local rect = host.find("panel"):component("UiRect")
            if host.frame() == 1 then
                rect:resize_to(400, 100, 1)
            elseif host.frame() == 11 then
                -- From the size it has reached, back to 200 wide in 10 ticks.
                rect:resize_to(200, 100, TEN_TICKS)
            end
        end }"#
            .replace("TEN_TICKS", &(10.0 * f64::from(dt())).to_string()),
        30,
    );
    let reached = seen[10].1.unwrap();
    assert!(reached[0] > 200.0 && reached[0] < 400.0, "{reached:?}");
    // The first change no longer pulls it: it goes down from where it was.
    let next = seen[11].1.unwrap();
    assert!(next[0] < reached[0], "{next:?} after {reached:?}");
    assert_eq!(seen[20].1, Some([200.0, 100.0]));
    assert_eq!(seen[29].1, Some([200.0, 100.0]));
}

#[test]
fn zero_seconds_applies_at_once_and_a_setter_stops_a_change() {
    let seen = run(
        r#"return { on_update = function(_, _, _, host)
            local rect = host.find("panel"):component("UiRect")
            if host.frame() == 1 then
                rect:fade_to(0.5, 0)
                assert(rect.opacity == 0.5 and not rect.fading)
                rect:move_to(0, 0, 1, "step")
            elseif host.frame() == 5 then
                -- Step holds the start until the end.
                assert(rect.position.x == 10 and rect.moving)
                rect:set_position(3, 4)
                assert(not rect.moving)
            end
        end }"#,
        12,
    );
    assert_eq!(seen[0].2, Some(0.5));
    assert_eq!(seen[3].0, Some([10.0, 20.0]));
    assert_eq!(seen[4].0, Some([3.0, 4.0]));
    assert_eq!(seen[11].0, Some([3.0, 4.0]), "the move did not resume");
}

#[test]
fn durations_eases_and_the_running_cap_are_checked() {
    for (call, problem) in [
        (
            "rect:move_to(0, 0, 3601)",
            "A timed UI change takes 0 to 3600 seconds",
        ),
        (
            "rect:fade_to(0, -1)",
            "A timed UI change takes 0 to 3600 seconds",
        ),
        (
            "rect:fade_to(0, 1, 'bounce')",
            "Unknown ease bounce: use linear, smooth or step",
        ),
        ("rect:fade_to(2, 1)", "UI opacity must be between 0 and 1"),
    ] {
        let scene = scene(&format!(
            r#"return {{ on_update = function(_, _, _, host)
                local rect = host.find("panel"):component("UiRect")
                {call}
            end }}"#
        ));
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(problem), "{call}: {}", error.message);
    }
    // 342 panels with three changes each pass the cap of 1024 running.
    let mut scene = scene(
        r#"return { on_update = function(_, _, _, host)
            if host.frame() ~= 1 then return end
            for index = 1, 342 do
                local rect = host.find("extra-" .. index):component("UiRect")
                rect:move_to(1, 1, 10)
                rect:resize_to(1, 1, 10)
                rect:fade_to(0, 10)
            end
        end }"#,
    );
    for index in 1..=342 {
        let id = format!("extra-{index}");
        let mut object = simple_object(&id, Some("canvas"));
        object.components.push(ComponentInstance {
            id: format!("{id}-rect"),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        });
        scene.objects.push(object);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error
            .message
            .contains("Too many timed UI changes: at most 1024 run at once"),
        "{}",
        error.message
    );
}
