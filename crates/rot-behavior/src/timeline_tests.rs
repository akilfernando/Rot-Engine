//! Timelines in a running scene: playback without scripts, and script control.
use std::collections::BTreeMap;
use std::time::Instant;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::timeline::{Timeline, TimelineEase, TimelineKey, TimelineTrack};
use rot_scene::{BehaviorBinding, BindingTarget};

use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, Runtime};

fn key(time: f32, x: f32) -> TimelineKey {
    TimelineKey {
        time,
        translation: [x, 0.0, 0.0],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        ease: TimelineEase::Linear,
    }
}

/// A door that a one-second timeline on a separate object slides from 0 to 6.
fn level(edit: impl FnOnce(&mut Timeline)) -> ComponentScene {
    let mut scene = base_scene();
    let mut door = box_object("door", [0.0; 3], [0.5; 3], None);
    door.components
        .retain(|component| !matches!(component.kind, Component::Collider { .. }));
    scene.objects.push(door);
    let mut director = box_object("director", [0.0, 5.0, 0.0], [0.5; 3], None);
    director
        .components
        .retain(|component| !matches!(component.kind, Component::Collider { .. }));
    let mut timeline = Timeline {
        duration: 1.0,
        tracks: vec![TimelineTrack {
            target: "door".into(),
            keys: vec![key(0.0, 0.0), key(1.0, 6.0)],
        }],
        ..Timeline::default()
    };
    edit(&mut timeline);
    director.components.push(ComponentInstance {
        id: "director-timeline".into(),
        enabled: true,
        kind: Component::Timeline(timeline),
    });
    scene.objects.push(director);
    scene.validate().unwrap();
    scene
}

fn script(scene: &mut ComponentScene, object: &str, text: &str) {
    let source = format!("{object}-src");
    scene.script_files.insert(
        source.clone(),
        ScriptFile {
            asset_id: source.clone(),
            path: format!("Scripts/{object}.lua"),
            text: text.into(),
        },
    );
    let owner = scene
        .objects
        .iter_mut()
        .find(|item| item.id == object)
        .unwrap();
    owner.components.push(ComponentInstance {
        id: format!("{object}-script"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(object.into()),
                source_id: source,
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
}

fn x(runtime: &Runtime) -> f32 {
    runtime.object_translation("door").unwrap()[0]
}

fn play(scene: &ComponentScene, ticks: usize) -> (Engine, Runtime, Vec<f32>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut seen = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        seen.push(x(&runtime));
    }
    (engine, runtime, seen)
}

#[test]
fn a_timeline_plays_once_without_any_script_and_holds_its_end() {
    let scene = level(|_| {});
    let (_, runtime, seen) = play(&scene, 90);
    assert!(
        !runtime.is_static_component(),
        "a timeline keeps Play ticking"
    );
    assert_eq!(seen[0], 0.0, "the first tick shows the first key");
    // One sixtieth of a second later, a sixtieth of the way.
    assert!((seen[1] - 0.1).abs() < 1e-4, "{}", seen[1]);
    assert!((seen[30] - 3.0).abs() < 1e-3, "{}", seen[30]);
    assert!(seen.windows(2).all(|pair| pair[1] >= pair[0]));
    assert_eq!(seen[60], 6.0, "the last key after one second");
    assert_eq!(seen[89], 6.0, "and it stays there");
}

#[test]
fn eases_loops_speed_and_disabling_change_the_motion() {
    let smooth = level(|timeline| timeline.tracks[0].keys[0].ease = TimelineEase::Smooth);
    let (_, _, seen) = play(&smooth, 31);
    assert!((seen[15] - 6.0 * 5.0 / 32.0).abs() < 1e-3, "{}", seen[15]);
    assert!((seen[30] - 3.0).abs() < 1e-3);

    let step = level(|timeline| timeline.tracks[0].keys[0].ease = TimelineEase::Step);
    let (_, _, seen) = play(&step, 61);
    assert_eq!((seen[59], seen[60]), (0.0, 6.0));

    let looping = level(|timeline| timeline.looping = true);
    let (_, _, seen) = play(&looping, 200);
    assert!((seen[59] - 5.9).abs() < 1e-3, "{}", seen[59]);
    assert!(seen[60].abs() < 1e-3, "back to the start: {}", seen[60]);
    assert!((seen[90] - 3.0).abs() < 1e-3, "{}", seen[90]);
    // The period is exactly the duration: no drift after three loops.
    assert!(seen[180].abs() < 1e-3 && (seen[195] - 1.5).abs() < 1e-3);

    let fast = level(|timeline| timeline.speed = 2.0);
    let (_, _, seen) = play(&fast, 40);
    assert!((seen[15] - 3.0).abs() < 1e-3 && seen[30] == 6.0);

    let waiting = level(|timeline| timeline.play_on_start = false);
    let (_, _, seen) = play(&waiting, 30);
    assert!(seen.iter().all(|&at| at == 0.0));

    let mut off = level(|_| {});
    off.objects[1].components.last_mut().unwrap().enabled = false;
    let (_, _, seen) = play(&off, 30);
    assert!(seen.iter().all(|&at| at == 0.0), "a disabled timeline");

    let mut hidden = level(|_| {});
    hidden.objects[0].enabled = false;
    let (_, _, seen) = play(&hidden, 30);
    assert!(seen.iter().all(|&at| at == 0.0), "a disabled target");
}

#[test]
fn scripts_pause_play_seek_stop_and_set_speed() {
    let mut scene = level(|timeline| timeline.duration = 2.0);
    if let Component::Timeline(timeline) = &mut scene.objects[1].components.last_mut().unwrap().kind
    {
        timeline.tracks[0].keys[1].time = 2.0;
    }
    script(
        &mut scene,
        "director",
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local timeline = host.self:component("Timeline")
        if ticks == 1 then
            assert(timeline.duration == 2 and timeline.looping == false)
            assert(timeline.playing == true and timeline.speed == 1)
        elseif ticks == 10 then
            timeline:pause()
        elseif ticks == 20 then
            assert(timeline.playing == false)
            timeline:set_time(1)
        elseif ticks == 30 then
            timeline:set_speed(2)
            timeline:play()
        elseif ticks == 40 then
            timeline:stop()
        end
        host.log(string.format("%.3f %s %.0f", timeline.time, tostring(timeline.playing), timeline.speed))
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut seen = Vec::new();
    let mut logs = Vec::new();
    for _ in 0..50 {
        engine.step(&mut runtime).unwrap();
        seen.push(x(&runtime));
        logs.push(runtime.script_logs().last().unwrap().message.clone());
    }
    // Paused from the tick after the request: the pose stops changing.
    assert!(seen[9] > seen[8], "{seen:?}");
    assert_eq!(seen[10], seen[9], "{seen:?}");
    assert_eq!(seen[10], seen[19], "{seen:?}");
    assert!(logs[12].ends_with("false 1"), "{}", logs[12]);
    // Seeking while paused shows that pose: half way is 3.
    assert_eq!(seen[20], 3.0, "{seen:?}");
    assert_eq!(seen[29], 3.0);
    assert_eq!(logs[21], "1.000 false 1");
    // Playing again at double speed: a thirtieth of a second per tick.
    assert!((seen[31] - 3.1).abs() < 1e-3, "{}", seen[31]);
    assert!((seen[39] - seen[38] - 0.1).abs() < 1e-3);
    assert!(logs[35].ends_with("true 2"), "{}", logs[35]);
    // Stop returns to the first key and stays.
    assert_eq!((seen[40], seen[49]), (0.0, 0.0), "{seen:?}");
    assert_eq!(logs[45], "0.000 false 2");
}

#[test]
fn a_script_write_wins_and_bad_requests_fail_with_a_reason() {
    let mut scene = level(|_| {});
    script(
        &mut scene,
        "door",
        r#"return { on_update = function(o) o.translation = {0, 2, 0} end }"#,
    );
    let (_, runtime, _) = play(&scene, 5);
    assert_eq!(
        runtime.object_translation("door").unwrap(),
        [0.0, 2.0, 0.0],
        "the script runs after the timeline"
    );

    for (call, reason) in [
        ("t:set_time(-1)", "set_time requires seconds"),
        ("t:set_time(1.5)", "set_time requires seconds"),
        ("t:set_speed(101)", "set_speed requires a number"),
        ("t:set_speed(0 / 0)", "set_speed requires a number"),
    ] {
        let mut scene = level(|_| {});
        script(
            &mut scene,
            "director",
            &format!(
                "return {{ on_update = function(o, props, dt, host)\n\
                 local t = host.self:component(\"Timeline\")\n{call}\nend }}"
            ),
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(reason), "{call}: {}", error.message);
        // The failed tick did not advance the timeline.
        assert_eq!(x(&runtime), 0.0);
    }
}

#[test]
#[ignore = "release performance benchmark: 100 timelines of 4 tracks <= 0.2 ms per tick"]
fn bench_100_timelines() {
    let mut scene = base_scene();
    for index in 0..400 {
        let mut target = box_object(
            &format!("target-{index:03}"),
            [(index % 20) as f32 * 2.0, 0.0, (index / 20) as f32 * 2.0],
            [0.5; 3],
            None,
        );
        target
            .components
            .retain(|component| !matches!(component.kind, Component::Collider { .. }));
        scene.objects.push(target);
    }
    for index in 0..100 {
        let mut director = box_object(&format!("director-{index:03}"), [0.0; 3], [0.5; 3], None);
        director.components.clear();
        director.components.push(ComponentInstance {
            id: format!("timeline-{index:03}"),
            enabled: true,
            kind: Component::Timeline(Timeline {
                duration: 4.0,
                looping: true,
                tracks: (0..4)
                    .map(|track| TimelineTrack {
                        target: format!("target-{:03}", index * 4 + track),
                        keys: (0..8)
                            .map(|step| TimelineKey {
                                ease: TimelineEase::Smooth,
                                ..key(step as f32 * 0.5, step as f32)
                            })
                            .collect(),
                    })
                    .collect(),
                ..Timeline::default()
            }),
        });
        scene.objects.push(director);
    }
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    let mut samples = Vec::with_capacity(600);
    for _ in 0..600 {
        let start = Instant::now();
        engine.step(&mut runtime).unwrap();
        samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "timeline bench: whole tick with 100 timelines moving 400 objects, median {:.3} ms, p99 {:.3} ms",
        samples[300], samples[594]
    );
    assert!(samples[300] <= 0.2, "median tick {:.3} ms", samples[300]);
}

const LISTENER: &str = r#"return {
    on_animation_event = function(o, props, name, host) host.log(name) end,
    on_update = function() end,
}"#;

fn event(time: f32, name: &str) -> rot_scene::timeline::TimelineEvent {
    rot_scene::timeline::TimelineEvent {
        time,
        name: name.into(),
    }
}

/// Step a scene and return each logged event with the tick it arrived in.
fn heard(scene: &ComponentScene, ticks: usize) -> Vec<(usize, String)> {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut out = Vec::new();
    for tick in 0..ticks {
        engine.step(&mut runtime).unwrap();
        // The log holds what the last tick wrote.
        for log in runtime.script_logs() {
            out.push((tick, log.message.clone()));
        }
    }
    out
}

fn names(heard: &[(usize, String)]) -> Vec<&str> {
    heard.iter().map(|(_, name)| name.as_str()).collect()
}

#[test]
fn events_reach_scripts_once_when_their_time_is_shown() {
    let mut scene = level(|timeline| {
        timeline.events = vec![event(1.0, "end"), event(0.505, "mid"), event(0.0, "start")];
    });
    script(&mut scene, "director", LISTENER);
    let heard = heard(&scene, 120);
    assert_eq!(names(&heard), ["start", "mid", "end"], "{heard:?}");
    assert_eq!(heard[0].0, 0, "an event at 0 fires on the first tick");
    assert_eq!(heard[1].0, 31, "the first tick showing 0.505 or later");
    assert!((60..=61).contains(&heard[2].0), "{heard:?}");

    // Without a script the timeline plays as before.
    let silent = level(|timeline| timeline.events = vec![event(0.5, "mid")]);
    let (_, _, seen) = play(&silent, 61);
    assert_eq!((seen[0], seen[60]), (0.0, 6.0));
}

#[test]
fn a_loop_fires_each_event_once_per_pass_and_the_end_before_the_start() {
    let mut scene = level(|timeline| {
        timeline.looping = true;
        timeline.events = vec![event(0.0, "start"), event(0.505, "mid"), event(1.0, "end")];
    });
    script(&mut scene, "director", LISTENER);
    let heard = heard(&scene, 200);
    assert_eq!(
        names(&heard),
        ["start", "mid", "end", "start", "mid", "end", "start", "mid", "end", "start"],
        "{heard:?}"
    );
    // The end and the next start arrive in the same tick.
    assert_eq!(heard[2].0, heard[3].0);
}

#[test]
fn a_fast_timeline_fires_the_events_it_skips_over_in_time_order() {
    let mut scene = level(|timeline| {
        timeline.speed = 40.0;
        timeline.events = vec![event(0.5, "second"), event(0.2, "first")];
    });
    script(&mut scene, "director", LISTENER);
    let heard = heard(&scene, 10);
    assert_eq!(heard, [(1, "first".to_owned()), (1, "second".to_owned())]);
}

#[test]
fn seeking_past_an_event_skips_it_and_idle_timelines_fire_nothing() {
    let mut scene = level(|timeline| {
        timeline.events = vec![event(0.505, "skipped"), event(0.9, "after")];
    });
    script(
        &mut scene,
        "director",
        r#"local ticks = 0
return {
    on_animation_event = function(o, props, name, host) host.log(name) end,
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        if ticks == 5 then host.self:component("Timeline"):set_time(0.8) end
    end,
}"#,
    );
    assert_eq!(names(&heard(&scene, 120)), ["after"]);

    let mut waiting = level(|timeline| {
        timeline.play_on_start = false;
        timeline.events = vec![event(0.0, "start")];
    });
    script(&mut waiting, "director", LISTENER);
    assert!(heard(&waiting, 30).is_empty(), "a paused timeline");

    let mut off = level(|timeline| timeline.events = vec![event(0.0, "start")]);
    off.objects[1].components.last_mut().unwrap().enabled = false;
    script(&mut off, "director", LISTENER);
    assert!(heard(&off, 30).is_empty(), "a disabled timeline");
}

#[test]
fn the_draw_frame_carries_the_play_clock_for_material_shaders() {
    let mut scene = level(|timeline| timeline.looping = true);
    // A script that moves an object every tick, so frames are rebuilt.
    script(
        &mut scene,
        "director",
        r#"return { on_update = function(o, props, dt, host) o.translation = {0, 5 + host.time(), 0} end }"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(runtime.draw_frame().shader_time(), 0.0, "before Play runs");
    let mut last = 0.0;
    for tick in 1..=120 {
        engine.step(&mut runtime).unwrap();
        let now = runtime.draw_frame().shader_time();
        assert!(now >= last, "tick {tick}: {last} -> {now}");
        last = now;
    }
    // Two seconds of ticks, within one tick.
    assert!((last - 2.0).abs() <= 1.0 / 60.0 + 1e-4, "{last}");
    assert!(
        (f64::from(last) - runtime.scene_flow.time()).abs() <= 1.0 / 60.0 + 1e-4,
        "{last} against the script clock {}",
        runtime.scene_flow.time()
    );
}
