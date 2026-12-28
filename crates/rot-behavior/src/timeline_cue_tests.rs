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
    directed(timeline, Vec::new())
}

/// A scene with `timeline` on "director" and `others` after it.
fn directed(
    timeline: Timeline,
    others: Vec<rot_scene::component_scene::ObjectNode>,
) -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(holder(
        "director",
        vec![timeline_part("director-timeline", timeline)],
    ));
    scene.objects.extend(others);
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

/// A Timeline on "director" with an effect over 1..2 s on the "sparks"
/// Particle System, which emits one particle a tick that lives 5 s and
/// does not play by itself.
fn sparking(edit: impl FnOnce(&mut Timeline)) -> ComponentScene {
    use rot_scene::timeline_cues::TimelineEffect;
    let mut timeline = Timeline {
        duration: 4.0,
        effects: vec![TimelineEffect {
            system: "sparks".into(),
            start: 1.0,
            end: Some(2.0),
        }],
        ..Timeline::default()
    };
    edit(&mut timeline);
    let emitter = holder(
        "emitter",
        vec![ComponentInstance {
            id: "sparks".into(),
            enabled: true,
            kind: Component::ParticleSystem(rot_scene::particles::ParticleSystem {
                play_on_start: false,
                emission_rate: 60.0,
                start_lifetime: [5.0; 2],
                ..Default::default()
            }),
        }],
    );
    directed(timeline, vec![emitter])
}

fn live(runtime: &Runtime) -> usize {
    runtime
        .draw_frame()
        .particles()
        .map_or(0, |frame| frame.particles.len())
}

/// Live particles after each tick of `scene`.
fn counts(scene: &ComponentScene, ticks: usize) -> Vec<usize> {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            live(&runtime)
        })
        .collect()
}

fn rising(counts: &[usize]) -> bool {
    counts.windows(2).all(|pair| pair[1] > pair[0])
}

#[test]
fn an_effect_starts_its_system_from_empty_and_its_end_lets_particles_live_out() {
    let seen = counts(&sparking(|_| {}), 200);
    assert!(seen[..60].iter().all(|&n| n == 0), "nothing before 1 s");
    assert!(
        seen[61] > 0 && rising(&seen[61..119]),
        "{:?}",
        &seen[58..70]
    );
    let at_end = seen[121];
    assert!(at_end > 40, "about a second of particles: {at_end}");
    // Emission stopped at 2 s; the particles live out their 5 s.
    assert!(
        seen[121..200].iter().all(|&n| n == at_end),
        "{:?}",
        &seen[115..130]
    );
    // Without an end the effect runs to the Timeline's end, then stops.
    let seen = counts(&sparking(|t| t.effects[0].end = None), 300);
    assert!(rising(&seen[61..239]), "{:?}", &seen[230..245]);
    assert!(seen[241..300].iter().all(|&n| n == seen[241]));
}

#[test]
fn a_loop_and_a_scrub_before_the_start_clear_the_effect() {
    // Looping every 3 s: the wrap clears the system and 1 s on it starts
    // again from empty.
    let seen = counts(
        &sparking(|t| {
            t.duration = 3.0;
            t.looping = true;
        }),
        330,
    );
    assert!(seen[179] > 40, "{:?}", &seen[175..185]);
    // The 3 s loop wraps on the tick after 180 sixtieths add up to 3 s.
    assert!(
        seen[182..240].iter().all(|&n| n == 0),
        "the wrap clears it: {:?}",
        &seen[178..185]
    );
    assert!(
        seen[243] > 0 && rising(&seen[243..299]),
        "{:?}",
        &seen[238..250]
    );

    // At 1.5 s a script moves the playhead to 0.5 s: emptied at once, and
    // it starts again when playback reaches 1 s.
    let mut scene = sparking(|_| {});
    script(
        &mut scene,
        "director",
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local timeline = host.self:component("Timeline")
        if ticks == 90 then timeline:set_time(0.5) end
        if ticks == 150 then timeline:set_time(1.5) end
    end,
}"#,
    );
    let seen = counts(&scene, 200);
    assert!(seen[89] > 20);
    assert!(seen[90..120].iter().all(|&n| n == 0), "{:?}", &seen[88..95]);
    assert!(seen[121] > 0);
    // A jump into the effect plays it from empty at the jump.
    assert!(seen[149] > seen[151], "{:?}", &seen[147..155]);
    assert!(
        seen[150] <= 2 && rising(&seen[150..170]),
        "{:?}",
        &seen[147..155]
    );
}

/// "director" plays "inner-timeline" from 1 s at half speed: a 2 s
/// Timeline on "inner" that slides "puppet" along x from 0 to 2 and
/// sends "beat" at 0.25 s. The inner one would play on start by itself.
fn nested(edit: impl FnOnce(&mut Timeline)) -> ComponentScene {
    use rot_scene::timeline::{TimelineEase, TimelineEvent, TimelineKey, TimelineTrack};
    use rot_scene::timeline_cues::TimelineNested;
    let key = |time: f32| TimelineKey {
        time,
        translation: [time, 0.0, 0.0],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        ease: TimelineEase::Linear,
        curve: None,
    };
    let inner = Timeline {
        duration: 2.0,
        speed: 0.5,
        tracks: vec![TimelineTrack {
            target: "puppet".into(),
            keys: vec![key(0.0), key(2.0)],
        }],
        events: vec![TimelineEvent {
            time: 0.25,
            name: "beat".into(),
            value: None,
        }],
        ..Timeline::default()
    };
    let mut outer = Timeline {
        duration: 6.0,
        timelines: vec![TimelineNested {
            timeline: "inner-timeline".into(),
            start: 1.0,
            end: None,
        }],
        ..Timeline::default()
    };
    edit(&mut outer);
    directed(
        outer,
        vec![
            holder("puppet", Vec::new()),
            holder("inner", vec![timeline_part("inner-timeline", inner)]),
        ],
    )
}

fn puppet(runtime: &Runtime) -> f32 {
    runtime.object_translation("puppet").unwrap()[0]
}

/// The puppet's x after each tick, and what the inner object's script
/// logged, with the tick.
fn watch(scene: &ComponentScene, ticks: usize) -> (Vec<f32>, Vec<(usize, String)>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let (mut seen, mut heard) = (Vec::new(), Vec::new());
    for tick in 0..ticks {
        engine.step(&mut runtime).unwrap();
        seen.push(puppet(&runtime));
        heard.extend(
            runtime
                .script_logs()
                .iter()
                .map(|log| (tick, log.message.clone())),
        );
    }
    (seen, heard)
}

/// The inner Timeline's time the outer one at `tick` puts it at.
fn inner_at(tick: usize) -> f32 {
    ((tick as f32 / 60.0 - 1.0) * 0.5).clamp(0.0, 2.0)
}

#[test]
fn a_nested_timeline_follows_its_drivers_time_at_its_own_speed() {
    let (seen, _) = watch(&nested(|_| {}), 360);
    // Its own Play On Start is ignored: it waits for the outer one.
    assert!(seen[..60].iter().all(|&x| x == 0.0), "{:?}", &seen[..5]);
    for tick in [60, 61, 90, 120, 180, 240, 299] {
        assert!(near(seen[tick], inner_at(tick)), "{tick}: {}", seen[tick]);
    }
    // Driven to its end at 5 s, then left where it ended.
    assert!(
        seen[300..].iter().all(|&x| x == 2.0),
        "{:?}",
        &seen[298..302]
    );
}

#[test]
fn pausing_and_scrubbing_the_driver_carry_through() {
    let mut scene = nested(|_| {});
    script(
        &mut scene,
        "director",
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local timeline = host.self:component("Timeline")
        if ticks == 120 then timeline:pause() end
        if ticks == 150 then timeline:play() end
        if ticks == 200 then timeline:set_time(4.5) end
        if ticks == 220 then timeline:set_time(0.5) end
        if ticks == 240 then timeline:set_time(5.5) end
    end,
}"#,
    );
    let (seen, _) = watch(&scene, 260);
    // Paused after the 120th tick for 30 ticks: held, then on from there.
    let held = seen[120];
    assert!(
        seen[120..150].iter().all(|&x| x == held),
        "{:?}",
        &seen[118..152]
    );
    assert!(seen[151] > held);
    // A jump to 4.5 s puts it at 1.75 s at once.
    assert!(near(seen[200], 1.75), "{:?}", &seen[198..203]);
    assert!(seen[201] > seen[200]);
    // Back before its entry: at its start, and still.
    assert!(
        seen[220..240].iter().all(|&x| x == 0.0),
        "{:?}",
        &seen[218..223]
    );
    // Past its entry: at its end.
    assert!(
        seen[240..].iter().all(|&x| x == 2.0),
        "{:?}",
        &seen[238..243]
    );
}

#[test]
fn a_nested_timelines_event_fires_once_on_its_own_object() {
    let mut scene = nested(|outer| outer.looping = false);
    script(
        &mut scene,
        "inner",
        r#"return {
    on_animation_event = function(o, props, name, host) host.log(name) end,
    on_update = function() end,
}"#,
    );
    let (_, heard) = watch(&scene, 420);
    let names: Vec<&str> = heard.iter().map(|(_, name)| name.as_str()).collect();
    assert_eq!(names, ["beat"], "{heard:?}");
    // 0.25 s of the inner Timeline at half speed is 1.5 s in.
    assert!((90..=91).contains(&heard[0].0), "{heard:?}");
}

#[test]
fn a_nested_timeline_after_a_load_continues_the_same() {
    // A load puts the driver back at its saved time; what it plays
    // follows at once and goes on as if never stopped.
    let (played, _) = watch(&nested(|_| {}), 260);
    let mut scene = nested(|_| {});
    script(
        &mut scene,
        "director",
        r#"local done = false
return {
    on_update = function(o, props, dt, host)
        if not done then
            done = true
            host.self:component("Timeline"):set_time(2.5)
        end
    end,
}"#,
    );
    let (loaded, _) = watch(&scene, 110);
    // The jump shows on the second tick, at 2.5 s, which was tick 150.
    for (tick, &x) in loaded.iter().enumerate().skip(1) {
        assert!(
            near(x, played[tick + 149]),
            "{tick}: {x} {}",
            played[tick + 149]
        );
    }
}

#[test]
fn timelines_that_play_each_other_are_refused() {
    use rot_scene::timeline_cues::TimelineNested;
    let mut scene = nested(|_| {});
    let back = TimelineNested {
        timeline: "director-timeline".into(),
        start: 0.0,
        end: None,
    };
    for object in &mut scene.objects {
        for part in &mut object.components {
            if let (Component::Timeline(timeline), "inner-timeline") =
                (&mut part.kind, part.id.as_str())
            {
                timeline.timelines.push(back.clone());
            }
        }
    }
    let error = scene.validate().unwrap_err().to_string();
    assert!(error.contains("which plays this one back"), "{error}");
    // Play refuses it too: neither drives the other, with a warning.
    let runtime = crate::timeline::TimelineRuntime::new(&std::sync::Arc::new(scene));
    assert_eq!(runtime.drivers(), [None, None]);
    assert!(
        runtime
            .unlogged
            .iter()
            .any(|line| line.contains("which plays it back")),
        "{:?}",
        runtime.unlogged
    );
}
