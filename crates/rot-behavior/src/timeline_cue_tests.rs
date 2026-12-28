//! A Timeline's fades, effects and nested Timelines in a running scene.
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::timeline::Timeline;
use rot_scene::timeline_cues::{FadeDirection, TimelineFade};

use crate::physics::tests::{base_scene, box_object};
use crate::timeline_tests::script;
use crate::{Engine, Limits, Runtime};

/// An object with no collider, holding `components`.
fn holder(id: &str, components: Vec<ComponentInstance>) -> rot_scene::component_scene::ObjectNode {
    let mut object = box_object(id, [0.0; 3], [0.5; 3], None);
    object
        .components
        .retain(|component| !matches!(component.kind, Component::Collider { .. }));
    object.components.extend(components);
    object
}

fn timeline_part(id: &str, timeline: Timeline) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Timeline(timeline),
    }
}

/// A four-second Timeline on "director": Out over 1..2 s, In over 3..4 s.
fn faded(edit: impl FnOnce(&mut Timeline)) -> ComponentScene {
    let mut timeline = Timeline {
        duration: 4.0,
        fades: vec![
            TimelineFade::black(1.0, 2.0, FadeDirection::Out),
            TimelineFade::black(3.0, 4.0, FadeDirection::In),
        ],
        ..Timeline::default()
    };
    edit(&mut timeline);
    let mut scene = base_scene();
    scene.objects.push(holder(
        "director",
        vec![timeline_part("director-timeline", timeline)],
    ));
    scene.validate().unwrap();
    scene
}

fn alpha(runtime: &Runtime) -> f32 {
    runtime
        .draw_frame()
        .screen_fade()
        .map_or(0.0, |fade| fade[3])
}

/// The fade's alpha after each of `ticks` ticks; tick `n` shows time n/60.
fn alphas(scene: &ComponentScene, ticks: usize) -> Vec<f32> {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            alpha(&runtime)
        })
        .collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_fade_follows_play_through_an_out_a_hold_and_an_in() {
    let seen = alphas(&faded(|_| {}), 260);
    assert!(seen[..60].iter().all(|&a| a == 0.0), "clear before 1 s");
    assert!(seen[60] < 1e-3, "{}", seen[60]);
    assert!(
        near(seen[90], 0.5),
        "half way through the Out: {}",
        seen[90]
    );
    assert!(near(seen[105], 0.75), "{}", seen[105]);
    assert!(seen[120..=180].iter().all(|&a| near(a, 1.0)), "held");
    assert!(near(seen[195], 0.75), "{}", seen[195]);
    assert!(
        near(seen[210], 0.5),
        "half way through the In: {}",
        seen[210]
    );
    assert_eq!(seen[240], 0.0, "clear at the end");
    assert_eq!(seen[259], 0.0, "and after it");
    // The colour is the entry's.
    let scene = faded(|timeline| timeline.fades[0].color = [1.0, 0.5, 0.0]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..=150 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(
        runtime.draw_frame().screen_fade(),
        Some([1.0, 0.5, 0.0, 1.0])
    );
    // A Timeline that has not played draws nothing, nor does a disabled one.
    assert!(alphas(&faded(|t| t.play_on_start = false), 150)
        .iter()
        .all(|&a| a == 0.0));
    let mut off = faded(|_| {});
    off.objects
        .last_mut()
        .unwrap()
        .components
        .last_mut()
        .unwrap()
        .enabled = false;
    assert!(alphas(&off, 150).iter().all(|&a| a == 0.0));
}

/// Alphas of the faded scene with a script on the director running
/// `body` in `on_update` with `ticks` counted from 1.
fn scripted(body: &str, ticks: usize) -> Vec<f32> {
    let mut scene = faded(|_| {});
    script(
        &mut scene,
        "director",
        &format!(
            r#"local ticks = 0
return {{
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local timeline = host.self:component("Timeline")
        {body}
    end,
}}"#
        ),
    );
    alphas(&scene, ticks)
}

#[test]
fn scrubbing_back_removes_the_fade_and_stopping_clears_it() {
    // At 2.5 s the screen is held; a jump to 0.5 s clears it at once.
    let seen = scripted("if ticks == 150 then timeline:set_time(0.5) end", 170);
    assert!(near(seen[149], 1.0), "{}", seen[149]);
    assert_eq!(seen[150], 0.0, "back before the Out: {:?}", &seen[148..152]);
    assert!(seen[150..].iter().all(|&a| a == 0.0));
    // A jump back into the Out shows its value there.
    let seen = scripted("if ticks == 150 then timeline:set_time(1.25) end", 152);
    assert!(near(seen[150], 0.25), "{}", seen[150]);
    // Stopped half way through the Out: cleared, and it stays clear.
    let seen = scripted("if ticks == 90 then timeline:stop() end", 200);
    assert!(near(seen[89], 0.483), "{}", seen[89]);
    assert!(seen[90..].iter().all(|&a| a == 0.0), "{:?}", &seen[88..95]);
    // Paused half way, the fade holds where it is.
    let seen = scripted("if ticks == 90 then timeline:pause() end", 200);
    assert!(seen[90..].iter().all(|&a| a == seen[90]) && seen[90] > 0.4);
}

#[test]
fn of_two_timelines_fading_at_once_the_stronger_shows() {
    let mut scene = faded(|_| {});
    // A second Timeline fading to white over 0..4 s.
    scene.objects.push(holder(
        "second",
        vec![timeline_part(
            "second-timeline",
            Timeline {
                duration: 4.0,
                fades: vec![TimelineFade {
                    color: [1.0; 3],
                    ..TimelineFade::black(0.0, 4.0, FadeDirection::Out)
                }],
                ..Timeline::default()
            },
        )],
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut seen = Vec::new();
    for _ in 0..200 {
        engine.step(&mut runtime).unwrap();
        seen.push(runtime.draw_frame().screen_fade());
    }
    // At 0.5 s only the white one shows; at 1.5 s black is the stronger.
    let white = seen[30].unwrap();
    assert!(white[0] == 1.0 && near(white[3], 0.125), "{white:?}");
    let black = seen[90].unwrap();
    assert!(black[0] == 0.0 && near(black[3], 0.5), "{black:?}");
}

#[test]
fn a_fade_is_picture_only_and_continues_the_same_after_a_load() {
    // The same scene with and without fades moves nothing differently.
    let plain = faded(|timeline| timeline.fades.clear());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut with = engine.reset_component(&faded(|_| {}), 0).unwrap();
    let mut without = engine.reset_component(&plain, 0).unwrap();
    for _ in 0..120 {
        engine.step(&mut with).unwrap();
        engine.step(&mut without).unwrap();
        assert_eq!(with.component_transforms(), without.component_transforms());
    }
    // A save keeps the Timeline's time and a load sets it again with
    // set_time: from 1.5 s the fade goes on as in an unbroken run.
    let unbroken = alphas(&faded(|_| {}), 200);
    let loaded = scripted("if ticks == 1 then timeline:set_time(1.5) end", 110);
    for (offset, alpha) in loaded[1..].iter().enumerate() {
        assert!(
            near(*alpha, unbroken[90 + offset]),
            "{offset}: {alpha} against {}",
            unbroken[90 + offset]
        );
    }
}
