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
        curve: None,
    }
}

/// A door that a one-second timeline on a separate object slides from 0 to 6.
pub(crate) fn level(edit: impl FnOnce(&mut Timeline)) -> ComponentScene {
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

pub(crate) fn script(scene: &mut ComponentScene, object: &str, text: &str) {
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
        value: None,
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
fn an_events_value_is_the_fifth_argument_and_four_argument_scripts_still_run() {
    use rot_scene::timeline::TimelineEventValue;
    let valued = |time, name, value| rot_scene::timeline::TimelineEvent {
        value: Some(value),
        ..event(time, name)
    };
    let timeline = |timeline: &mut rot_scene::timeline::Timeline| {
        timeline.events = vec![
            event(0.0, "plain"),
            valued(0.2, "number", TimelineEventValue::Number(2.5)),
            valued(0.4, "text", TimelineEventValue::Text("gate a".into())),
        ];
    };
    let mut scene = level(timeline);
    script(
        &mut scene,
        "director",
        r#"return {
    on_animation_event = function(o, props, name, host, value)
        host.log(name .. " " .. type(value) .. " " .. tostring(value))
    end,
    on_update = function() end,
}"#,
    );
    let logged = heard(&scene, 40);
    assert_eq!(
        names(&logged),
        ["plain nil nil", "number number 2.5", "text string gate a"],
        "{logged:?}"
    );

    // A script written for four arguments hears the same events.
    let mut scene = level(timeline);
    script(&mut scene, "director", LISTENER);
    assert_eq!(names(&heard(&scene, 40)), ["plain", "number", "text"]);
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

/// A lamp that starts off, a bell with an Audio Source, a main and a close
/// camera, and a Director whose one-second Timeline switches the lamp on
/// from 0.2583 s (between ticks 15 and 16) to 0.7583 s and does nothing else
/// until `edit` adds to it.
fn cutscene(edit: impl FnOnce(&mut Timeline)) -> ComponentScene {
    use rot_scene::component_audio::AudioSource;
    use rot_scene::component_scene::CameraView;
    use rot_scene::timeline::TimelineActivation;
    let mut scene = base_scene();
    let mut lamp = box_object("lamp", [0.0; 3], [0.5; 3], None);
    lamp.enabled = false;
    let mut bell = box_object("bell", [3.0, 0.0, 0.0], [0.5; 3], None);
    bell.components = vec![ComponentInstance {
        id: "bell-audio".into(),
        enabled: true,
        kind: Component::AudioSource(AudioSource {
            clip: Some("chime".into()),
            play_on_start: false,
            ..AudioSource::default()
        }),
    }];
    scene.objects.extend([lamp, bell]);
    for (id, priority) in [("main", 0), ("close", -5)] {
        let mut camera = box_object(id, [0.0, 2.0, 8.0], [0.5; 3], None);
        camera.components = vec![ComponentInstance {
            id: format!("{id}-camera"),
            enabled: true,
            kind: Component::Camera {
                output: None,
                view: CameraView::transform_perspective(50.0),
                priority,
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        }];
        scene.objects.push(camera);
    }
    let mut timeline = Timeline {
        duration: 1.0,
        activations: vec![TimelineActivation {
            target: "lamp".into(),
            start: 0.2583,
            end: 0.7583,
        }],
        ..Timeline::default()
    };
    edit(&mut timeline);
    let mut director = box_object("director", [0.0, 5.0, 0.0], [0.5; 3], None);
    director.components = vec![ComponentInstance {
        id: "director-timeline".into(),
        enabled: true,
        kind: Component::Timeline(timeline),
    }];
    scene.objects.push(director);
    scene.validate().unwrap();
    scene
}

fn lamp_on(runtime: &Runtime) -> bool {
    let scene = runtime.component_scene().unwrap();
    scene
        .objects
        .iter()
        .find(|o| o.id == "lamp")
        .unwrap()
        .enabled
}

#[test]
fn an_activation_switches_an_object_and_its_collider_without_a_script() {
    for looping in [false, true] {
        let scene = cutscene(|timeline| timeline.looping = looping);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert!(!lamp_on(&runtime));
        let mut last = runtime.component_scene_snapshot().unwrap();
        let (mut on, mut rebuilds) = (Vec::new(), 0);
        for _ in 0..150 {
            engine.step(&mut runtime).unwrap();
            let now = runtime.component_scene_snapshot().unwrap();
            rebuilds += usize::from(!std::sync::Arc::ptr_eq(&now, &last));
            last = now;
            let world = runtime.component_world.as_ref().unwrap();
            let collider = world.colliders.iter().any(|slot| slot.owner_id == "lamp");
            assert_eq!(
                collider,
                lamp_on(&runtime),
                "the collider goes with the lamp"
            );
            on.push(lamp_on(&runtime));
        }
        let changes: Vec<usize> = (1..on.len()).filter(|&i| on[i] != on[i - 1]).collect();
        if looping {
            assert_eq!(changes, [16, 46, 76, 106, 136], "{on:?}");
        } else {
            assert_eq!(changes, [16, 46], "on at its start, off at its end: {on:?}");
        }
        assert_eq!(
            rebuilds,
            changes.len(),
            "a rebuild only when the lamp changes"
        );
    }
}

/// Logs each lifecycle callback of the lamp's script with its frame.
const LAMP: &str = r#"local updated = false
return {
    on_start = function(o, p, host) host.log("start " .. host.frame()) end,
    on_enable = function(o, p, host) host.log("enable " .. host.frame()) end,
    on_disable = function(o, p, host) host.log("disable " .. host.frame()) end,
    on_update = function(o, p, dt, host)
        if not updated then host.log("update " .. host.frame()) end
        updated = true
    end,
}"#;

/// Every log of a run, and the lamp's state after each tick.
fn lamp_run(scene: &ComponentScene, ticks: usize) -> (Vec<String>, Vec<bool>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut logs: Vec<String> = runtime
        .script_logs()
        .iter()
        .map(|log| format!("reset: {}", log.message))
        .collect();
    let mut on = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        logs.extend(runtime.script_logs().iter().map(|log| log.message.clone()));
        on.push(lamp_on(&runtime));
    }
    (logs, on)
}

fn lifecycle(logs: &[String]) -> Vec<&str> {
    logs.iter()
        .map(String::as_str)
        .filter(|log| log.starts_with("enable") || log.starts_with("disable"))
        .collect()
}

#[test]
fn scripts_hear_on_enable_and_on_disable_once_in_the_ticks_a_range_begins_and_ends() {
    let mut scene = cutscene(|_| {});
    script(&mut scene, "lamp", LAMP);
    let (logs, on) = lamp_run(&scene, 90);
    // Tick 16 (frame 17) is the first to show a time in the range.
    assert_eq!((on[15], on[16], on[45], on[46]), (false, true, true, false));
    assert_eq!(lifecycle(&logs), ["enable 17", "disable 47"], "{logs:?}");
    // An object first switched on by a range: its script's on_start runs in
    // the same tick, right after on_enable, and on_update from the next.
    assert_eq!(
        logs,
        ["enable 17", "start 17", "update 18", "disable 47"],
        "nothing runs while the lamp starts off"
    );

    // A script that switches the lamp off in the tick the range begins wins
    // that tick; the timeline switches it on again in the next.
    let mut scene = cutscene(|_| {});
    script(&mut scene, "lamp", LAMP);
    script(
        &mut scene,
        "bell",
        r#"return { on_update = function(o, p, dt, host)
            if host.frame() == 17 then host.find("lamp"):set_enabled(false) end
        end }"#,
    );
    let (logs, on) = lamp_run(&scene, 30);
    assert_eq!((on[16], on[17]), (false, true), "{on:?}");
    assert_eq!(lifecycle(&logs), ["enable 18"], "{logs:?}");
}

fn one_shots(runtime: &Runtime) -> Vec<(String, f32)> {
    use rot_scene::component_audio::SourceAction;
    runtime.audio_batch().map_or_else(Vec::new, |batch| {
        batch
            .commands
            .iter()
            .filter_map(|command| match command.action {
                SourceAction::OneShot(volume) => Some((command.source_id.clone(), volume)),
                _ => None,
            })
            .collect()
    })
}

#[test]
fn an_audio_entry_plays_once_per_crossing_and_per_loop_and_a_seek_skips_it() {
    use rot_scene::timeline::TimelineAudio;
    let chime = |timeline: &mut Timeline| {
        timeline.activations.clear();
        timeline.audio = vec![TimelineAudio::one_shot(0.505, "bell-audio", 0.7)];
    };
    let heard = |scene: &ComponentScene, ticks: usize| {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(scene, 0).unwrap();
        let mut heard = Vec::new();
        for tick in 0..ticks {
            engine.step(&mut runtime).unwrap();
            heard.extend(one_shots(&runtime).into_iter().map(|shot| (tick, shot)));
        }
        heard
    };
    let once = heard(&cutscene(chime), 150);
    assert_eq!(
        once,
        [(31, ("bell-audio".to_owned(), 0.7))],
        "the first tick at 0.505 or later"
    );
    let looping = heard(
        &cutscene(|timeline| {
            chime(timeline);
            timeline.looping = true;
        }),
        150,
    );
    let ticks: Vec<usize> = looping.iter().map(|(tick, _)| *tick).collect();
    assert_eq!(ticks, [31, 91], "once per pass");

    let mut seek = cutscene(chime);
    script(
        &mut seek,
        "director",
        r#"return { on_update = function(o, p, dt, host)
            if host.frame() == 5 then host.self:component("Timeline"):set_time(0.6) end
        end }"#,
    );
    assert!(heard(&seek, 90).is_empty(), "a seek past it skips it");

    let mut quiet = cutscene(chime);
    quiet.objects[1].components[0].enabled = false;
    assert!(heard(&quiet, 90).is_empty(), "a disabled source is skipped");
}

/// A sound clip on the bell: 0.5 s from 0.255, starting 0.3 s into the
/// sound, fading in over 0.1 s and out over the last 0.2 s.
fn trimmed_chime(timeline: &mut Timeline) {
    timeline.activations.clear();
    timeline.audio = vec![rot_scene::timeline::TimelineAudio {
        length: Some(0.5),
        offset: Some(0.3),
        fade_in: Some(0.1),
        fade_out: Some(0.2),
        ..rot_scene::timeline::TimelineAudio::one_shot(0.255, "bell-audio", 0.7)
    }];
}

/// What the mixer is told about the bell each tick, with times to the
/// tenth of a millisecond.
fn bell_log(scene: &ComponentScene, ticks: usize) -> Vec<(usize, String)> {
    use rot_scene::component_audio::SourceAction;
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut log = Vec::new();
    for tick in 0..ticks {
        engine.step(&mut runtime).unwrap();
        let Some(batch) = runtime.audio_batch() else {
            continue;
        };
        for command in batch
            .commands
            .iter()
            .filter(|command| command.source_id == "bell-audio")
        {
            let said = match command.action {
                SourceAction::Fade(fade) if fade.start.is_some() => format!(
                    "start at {:.4} rising to {:.2} over {:.4}",
                    fade.position, fade.level, fade.seconds
                ),
                SourceAction::Fade(fade) => {
                    format!("fade to {:.2} over {:.4}", fade.level, fade.seconds)
                }
                SourceAction::SetVolume(volume) => format!("volume {volume:.2}"),
                other => format!("{other:?}"),
            };
            log.push((tick, said));
        }
    }
    log
}

#[test]
fn a_sound_clip_starts_at_its_offset_fades_and_stops_at_its_end_tick_by_tick() {
    let log = bell_log(&cutscene(trimmed_chime), 70);
    assert_eq!(
        log,
        [
            // Tick 16 shows 0.2667, 0.0117 into the clip: the sound starts
            // that far past its 0.3 s clip in, with the rest of the fade in.
            (16, "start at 0.3117 rising to 0.70 over 0.0883".to_owned()),
            // Tick 34 shows 0.5667, past 0.555 where the fade out begins;
            // it ends with the clip at 0.755.
            (34, "fade to 0.00 over 0.1883".to_owned()),
            // Tick 46 shows 0.7667: the fade out has ended and stopped the
            // source, giving the mixer its Volume back, and the clip ends.
            (46, "Stop".to_owned()),
            (46, "volume 1.00".to_owned()),
            (46, "Stop".to_owned()),
        ],
        "{log:?}"
    );
    // A loop restarts the clip on each pass; no one-shot plays.
    let looping = bell_log(
        &cutscene(|timeline| {
            trimmed_chime(timeline);
            timeline.looping = true;
        }),
        130,
    );
    let starts: Vec<usize> = looping
        .iter()
        .filter(|(_, said)| said.starts_with("start at 0.3117"))
        .map(|(tick, _)| *tick)
        .collect();
    assert_eq!(starts, [16, 76], "{looping:?}");
    // Without a length the same entry is the one-shot it always was.
    let one_shot = bell_log(
        &cutscene(|timeline| {
            trimmed_chime(timeline);
            let cue = &mut timeline.audio[0];
            (cue.length, cue.offset, cue.fade_in, cue.fade_out) = (None, None, None, None);
        }),
        70,
    );
    assert_eq!(one_shot, [(16, "OneShot(0.7)".to_owned())]);
}

#[test]
fn pausing_resuming_seeking_and_stopping_the_timeline_reach_the_clip_voice() {
    let mut scene = cutscene(trimmed_chime);
    script(
        &mut scene,
        "director",
        r#"return { on_update = function(o, p, dt, host)
            local timeline = host.self:component("Timeline")
            local frame = host.frame()
            if frame == 21 then timeline:pause()
            elseif frame == 31 then timeline:play()
            elseif frame == 41 then timeline:set_time(0.6)
            elseif frame == 46 then timeline:stop()
            elseif frame == 51 then timeline:set_time(0.3)
            elseif frame == 56 then timeline:play()
            end
        end }"#,
    );
    let log = bell_log(&scene, 60);
    let tail: Vec<(usize, String)> = log.iter().skip(1).cloned().collect();
    assert_eq!(
        log[0],
        (16, "start at 0.3117 rising to 0.70 over 0.0883".to_owned())
    );
    assert_eq!(
        tail,
        [
            // Paused in the tick after the request, and resumed.
            (21, "Pause".to_owned()),
            (31, "Play".to_owned()),
            // A seek into the clip stops it and starts it again at 0.6:
            // 0.345 into the clip, so 0.645 into the sound, past its fade
            // in and inside its fade out, which ends with the clip.
            (41, "Stop".to_owned()),
            (41, "volume 1.00".to_owned()),
            (41, "start at 0.6450 rising to 0.70 over 0.0000".to_owned()),
            (41, "fade to 0.00 over 0.1550".to_owned()),
            // Stop rewinds the Timeline and stops the sound.
            (46, "Stop".to_owned()),
            (46, "volume 1.00".to_owned()),
            // A seek while stopped plays nothing; Play starts the clip where
            // the Timeline is, 0.045 in with 0.055 of its fade in left.
            (56, "start at 0.3450 rising to 0.70 over 0.0550".to_owned()),
        ],
        "{log:?}"
    );
}

#[test]
fn a_camera_cut_makes_its_camera_active_with_a_blend_without_a_script() {
    use rot_scene::timeline::TimelineCameraCut;
    let cut = |blend: f32| {
        move |timeline: &mut Timeline| {
            timeline.activations.clear();
            timeline.camera_cuts = vec![TimelineCameraCut {
                time: 0.505,
                camera: "close-camera".into(),
                blend,
            }];
        }
    };
    let active = |runtime: &Runtime| {
        let camera = runtime.draw_frame().active_camera().unwrap();
        camera.component_id.clone()
    };
    for blend in [0.25, 0.0] {
        let scene = cutscene(cut(blend));
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for tick in 0..60 {
            engine.step(&mut runtime).unwrap();
            let wanted = if tick < 31 {
                "main-camera"
            } else {
                "close-camera"
            };
            assert_eq!(active(&runtime), wanted, "tick {tick}");
            if tick == 31 {
                let seconds = runtime
                    .draw_frame()
                    .camera_blend()
                    .map(|blend| blend.seconds);
                assert_eq!(seconds, (blend > 0.0).then_some(f64::from(blend)));
            }
        }
    }
    let mut off = cutscene(cut(0.0));
    off.objects[3].components[0].enabled = false;
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&off, 0).unwrap();
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(
        active(&runtime),
        "main-camera",
        "a disabled camera is skipped"
    );

    // A script choosing a camera in the tick of the cut wins.
    let mut chosen = cutscene(cut(0.0));
    script(
        &mut chosen,
        "bell",
        r#"return { on_update = function(o, p, dt, host)
            if host.frame() == 32 then host.set_active_camera(host.find("main"):component("Camera")) end
        end }"#,
    );
    let mut runtime = engine.reset_component(&chosen, 0).unwrap();
    for _ in 0..32 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(active(&runtime), "main-camera", "the script's choice");
}

#[test]
fn a_failed_tick_takes_back_what_the_timeline_staged() {
    use rot_scene::timeline::{TimelineAudio, TimelineCameraCut};
    let mut scene = cutscene(|timeline| {
        timeline.audio = vec![TimelineAudio::one_shot(0.2583, "bell-audio", 1.0)];
        timeline.camera_cuts = vec![TimelineCameraCut {
            time: 0.2583,
            camera: "close-camera".into(),
            blend: 0.0,
        }];
    });
    script(
        &mut scene,
        "bell",
        r#"return { on_update = function(o, p, dt, host)
            if host.frame() == 17 then error("boom") end
        end }"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..16 {
        engine.step(&mut runtime).unwrap();
    }
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("boom"), "{}", error.message);
    assert!(!lamp_on(&runtime), "the lamp stays off");
    assert!(one_shots(&runtime).is_empty(), "no sound");
    let camera = runtime.draw_frame().active_camera().unwrap();
    assert_eq!(camera.component_id, "main-camera", "no cut");
    assert_eq!(runtime.tick(), 16);
}

/// The Animator scene of the animation tests (Idle at x 0, Run at 4, Attack
/// at 10 for half a second then Idle, Dash at 20; a tick is 0.125 s) with a
/// two-second Timeline on a director.
fn dance(
    entries: &[(f32, &str, f32)],
    edit: impl FnOnce(&mut Timeline),
) -> (ComponentScene, Engine) {
    use rot_scene::timeline::TimelineAnimation;
    let (mut scene, engine) = crate::animation_tests::build_sm_scene(None, false);
    let mut timeline = Timeline {
        duration: 2.0,
        animations: entries
            .iter()
            .map(|&(time, state, crossfade)| TimelineAnimation {
                time,
                animator: "rig-anim".into(),
                state: state.into(),
                crossfade,
            })
            .collect(),
        ..Timeline::default()
    };
    edit(&mut timeline);
    let mut director = scene.objects[1].clone();
    (director.id, director.name, director.parent) = ("director".into(), "Director".into(), None);
    director.components = vec![ComponentInstance {
        id: "director-timeline".into(),
        enabled: true,
        kind: Component::Timeline(timeline),
    }];
    scene.objects.push(director);
    scene.validate().unwrap();
    (scene, engine)
}

/// Per tick: the Animator's state and the arm's x.
fn dance_run(scene: &ComponentScene, engine: &mut Engine, ticks: usize) -> Vec<(String, f32)> {
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            let state = runtime
                .animator_snapshots()
                .first()
                .map_or_else(String::new, |snapshot| snapshot.current_state.clone());
            (state, runtime.object_translation("arm").unwrap()[0])
        })
        .collect()
}

#[test]
fn an_animation_entry_starts_its_state_with_a_cross_fade_without_a_script() {
    // Run at 0.4 s and Dash at 0.5 s are both crossed in tick 4 (0.375 to
    // 0.5 s): the later wins, and the fade starts from Idle, not from Run.
    let (scene, mut engine) = dance(&[(0.5, "Dash", 0.5), (0.4, "Run", 0.0)], |_| {});
    let seen = dance_run(&scene, &mut engine, 12);
    assert_eq!(seen[3], ("Idle".into(), 0.0), "before its time");
    assert_eq!(seen[4], ("Dash".into(), 0.0), "starts at 0.5 s, fade at 0");
    assert!(
        (seen[5].1 - 5.0).abs() < 1e-4,
        "a quarter in: {}",
        seen[5].1
    );
    assert!(
        (seen[6].1 - 10.0).abs() < 1e-4,
        "halfway from Idle: {}",
        seen[6].1
    );
    assert_eq!(seen[8], ("Dash".into(), 20.0), "the fade is done");
    assert_eq!(seen[11], ("Dash".into(), 20.0));
}

#[test]
fn an_animation_entry_fires_once_per_pass_and_a_seek_skips_it() {
    let attack = [(0.5, "Attack", 0.0)];
    // Attack lasts half a second, then the Animator goes back to Idle.
    let starts = |seen: &[(String, f32)]| -> Vec<usize> {
        (0..seen.len())
            .filter(|&tick| seen[tick].0 == "Attack" && (tick == 0 || seen[tick - 1].0 != "Attack"))
            .collect()
    };
    let (once, mut engine) = dance(&attack, |_| {});
    let seen = dance_run(&once, &mut engine, 40);
    assert_eq!(starts(&seen), [4], "a one-shot timeline plays it once");
    assert_eq!(seen[4].1, 10.0);
    assert_eq!(seen[12].0, "Idle", "and the Animator carries on");
    let (looping, mut engine) = dance(&attack, |timeline| timeline.looping = true);
    assert_eq!(
        starts(&dance_run(&looping, &mut engine, 40)),
        [4, 20, 36],
        "once per pass"
    );

    let (mut seek, mut engine) = dance(&attack, |_| {});
    script(
        &mut seek,
        "director",
        r#"return { on_update = function(o, p, dt, host)
            if host.frame() == 2 then host.self:component("Timeline"):set_time(0.75) end
        end }"#,
    );
    let seen = dance_run(&seek, &mut engine, 20);
    assert!(
        starts(&seen).is_empty(),
        "a seek past it skips it: {seen:?}"
    );
}

#[test]
fn a_disabled_animator_and_an_unknown_state_are_skipped() {
    let (mut off, mut engine) = dance(&[(0.5, "Run", 0.0)], |_| {});
    off.objects[0].components[0].enabled = false;
    let seen = dance_run(&off, &mut engine, 8);
    assert!(
        seen.iter().all(|(state, x)| state.is_empty() && *x == 0.0),
        "{seen:?}"
    );

    let (renamed, mut engine) = dance(&[(0.5, "Sprint", 0.0), (0.75, "Run", 0.0)], |_| {});
    let seen = dance_run(&renamed, &mut engine, 8);
    assert_eq!(seen[4].0, "Idle", "a state the Animator lacks is skipped");
    assert_eq!(
        seen[6],
        ("Run".into(), 4.0),
        "and the next entry still plays"
    );
}

#[test]
fn a_failed_tick_takes_back_an_animation_and_a_script_play_wins() {
    let (mut failing, mut engine) = dance(&[(0.5, "Run", 0.0)], |_| {});
    script(
        &mut failing,
        "director",
        r#"return { on_update = function(o, p, dt, host)
            if host.frame() == 5 then error("boom") end
        end }"#,
    );
    let mut runtime = engine.reset_component(&failing, 0).unwrap();
    for _ in 0..4 {
        engine.step(&mut runtime).unwrap();
    }
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("boom"), "{}", error.message);
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Idle");
    assert_eq!(runtime.object_translation("arm").unwrap()[0], 0.0);
    assert_eq!(runtime.tick(), 4);

    // A script's play in the tick of the entry is applied after it.
    let (mut chosen, mut engine) = dance(&[(0.5, "Run", 0.5)], |_| {});
    script(
        &mut chosen,
        "rig",
        r#"return { on_update = function(o, p, dt, host)
            if host.frame() == 5 then host.self:component("Animator"):play("Dash") end
        end }"#,
    );
    let seen = dance_run(&chosen, &mut engine, 6);
    assert_eq!(seen[4], ("Dash".into(), 20.0), "the script's state");
    assert_eq!(seen[5], ("Dash".into(), 20.0));
}

#[test]
fn sequencer_preview_matches_committed_moving_cameras_and_interruptions() {
    use rot_scene::component_scene::{
        CameraView, OrthographicClip, TransformCameraPose, TransformLens, TransformOrthographic,
    };
    use rot_scene::timeline::{TimelineAudio, TimelineCameraCut, TimelineEvent};
    use rot_scene::timeline_preview::TimelinePreview;

    let mut scene = cutscene(|timeline| {
        timeline.tracks.extend([
            TimelineTrack {
                target: "main".into(),
                keys: vec![key(0.0, 0.0), key(1.0, 6.0)],
            },
            TimelineTrack {
                target: "close".into(),
                keys: vec![key(0.0, 10.0), key(1.0, 22.0)],
            },
            TimelineTrack {
                target: "lamp".into(),
                keys: vec![key(0.0, 16.0), key(1.0, 20.0)],
            },
        ]);
        timeline.tracks[1].keys[1].rotation[1] = 1.2;
        timeline.camera_cuts = vec![
            TimelineCameraCut {
                time: 0.25,
                camera: "close-camera".into(),
                blend: 0.625,
            },
            TimelineCameraCut {
                time: 0.625,
                camera: "main-camera".into(),
                blend: 0.25,
            },
            TimelineCameraCut {
                time: 0.875,
                camera: "close-camera".into(),
                blend: 0.0,
            },
        ];
        timeline.events.push(TimelineEvent {
            time: 0.25,
            name: "opening".into(),
            value: None,
        });
        timeline
            .audio
            .push(TimelineAudio::one_shot(0.25, "bell-audio", 1.0));
    });
    let close = scene
        .objects
        .iter_mut()
        .find(|object| object.id == "close")
        .unwrap();
    let Component::Camera { view, .. } = &mut close.components[0].kind else {
        unreachable!()
    };
    *view = CameraView::Transform(TransformLens::Orthographic(TransformOrthographic::new(
        8.0,
        None,
        OrthographicClip {
            near: 0.1,
            far: 100.0,
        },
    )));
    let Component::Timeline(timeline) = &scene.objects.last().unwrap().components[0].kind else {
        unreachable!()
    };

    let tick = 0.125;
    let mut preview = TimelinePreview::new(&scene, timeline, tick).unwrap();
    let mut engine = Engine::new(Limits {
        fixed_dt: tick,
        ..Limits::default()
    })
    .unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut first_transition = None;
    let mut checkpoints = Vec::new();
    let authored = scene.clone();
    let assert_pose = |actual: TransformCameraPose, expected: TransformCameraPose| {
        assert!(
            glam::Vec3::from(actual.eye).distance(glam::Vec3::from(expected.eye)) < 0.001,
            "{actual:?} vs {expected:?}"
        );
        for (direction, baseline) in [(actual.forward, expected.forward), (actual.up, expected.up)]
        {
            assert!(
                glam::Vec3::from(direction)
                    .normalize()
                    .dot(glam::Vec3::from(baseline).normalize())
                    > 0.1_f32.to_radians().cos()
            );
        }
        assert_eq!(actual.projection, expected.projection);
    };

    for index in 0..=8 {
        let time = f64::from(index) * tick;
        let evaluated = preview.sample(time).unwrap();
        engine.step(&mut runtime).unwrap();
        let frame = runtime.draw_frame();
        assert_eq!(
            evaluated.shot.active_camera_id.as_deref(),
            frame
                .active_camera()
                .map(|camera| camera.component_id.as_str()),
            "active at {time}"
        );
        assert_eq!(evaluated.frame.camera_pose(), evaluated.shot.pose);
        let lamp_x = |frame: &rot_scene::SceneDrawFrame| {
            let row = frame
                .scene()
                .objects
                .iter()
                .position(|object| object.id == "lamp")?;
            Some(frame.hierarchy()?.matrices()[row].w_axis.x)
        };
        assert_eq!(
            lamp_x(&evaluated.frame),
            lamp_x(frame),
            "activation pose at {time}"
        );
        let expected = match index {
            2..=4 => {
                let blend = frame.camera_blend().unwrap();
                assert_eq!(
                    evaluated.shot.source_camera_id.as_deref(),
                    Some("main-camera")
                );
                first_transition = Some(blend.clone());
                blend.sample_elapsed(time - 0.25)
            }
            5..=6 => {
                let previous = first_transition.as_ref().unwrap();
                let mut interrupted = frame.camera_blend().unwrap().clone();
                assert!(interrupted.source_id.is_none());
                assert!(evaluated.shot.source_camera_id.is_none());
                if index == 5 {
                    assert_eq!(interrupted.from, previous.sample(interrupted.started));
                }
                // Playback commits at a real Instant. Compare its committed
                // endpoints at the same elapsed presentation time as scrubbing.
                interrupted.from = previous.sample_elapsed(0.625 - 0.25);
                interrupted.sample_elapsed(time - 0.625)
            }
            _ => {
                assert!(evaluated.shot.source_camera_id.is_none());
                assert_eq!(evaluated.shot.blend_weight, 1.0);
                frame.camera_pose().unwrap()
            }
        };
        assert_pose(evaluated.shot.pose.unwrap(), expected);
        checkpoints.push(evaluated.shot);
    }
    for index in [8, 4, 1, 6, 2, 5, 0, 3, 7] {
        assert_eq!(
            preview.sample(index as f64 * tick).unwrap().shot,
            checkpoints[index]
        );
    }
    assert_eq!(scene, authored);
}

#[test]
#[ignore = "release CPU measurement"]
fn bench_sequencer_200_keys_20_cuts() {
    use rot_scene::timeline::TimelineCameraCut;
    use rot_scene::timeline_preview::TimelinePreview;
    use std::hint::black_box;

    let scene = cutscene(|timeline| {
        timeline.duration = 12.0;
        timeline.tracks = ["main", "close", "lamp", "bell"]
            .into_iter()
            .enumerate()
            .map(|(track, target)| TimelineTrack {
                target: target.into(),
                keys: (0..50)
                    .map(|i| {
                        let time = i as f32 * 12.0 / 49.0;
                        let x = track as f32 * 4.0 + (time * 0.5).sin();
                        key(time, x)
                    })
                    .collect(),
            })
            .collect();
        timeline.camera_cuts = (0..20)
            .map(|index| TimelineCameraCut {
                time: 0.375 + index as f32 * 0.5,
                camera: if index % 2 == 0 {
                    "close-camera"
                } else {
                    "main-camera"
                }
                .into(),
                blend: [0.0, 0.25, 0.75, 1.0][index % 4],
            })
            .collect();
    });
    let Component::Timeline(timeline) = &scene.objects.last().unwrap().components[0].kind else {
        unreachable!()
    };
    let tick = crate::DEFAULT_FIXED_TICK.as_secs_f64();
    let make_preview =
        || TimelinePreview::new(black_box(&scene), black_box(timeline), tick).unwrap();
    let mut preview = make_preview();
    let times: Vec<_> = (0..2400)
        .map(|index| f64::from((index * 383) % 2401) * 12.0 / 2400.0)
        .collect();
    for &seconds in &times[..240] {
        black_box(preview.sample(seconds).unwrap());
    }
    let mut prepare = Vec::with_capacity(64);
    for _ in 0..64 {
        let start = Instant::now();
        let mut live = make_preview();
        let first = live.sample(black_box(0.0)).unwrap();
        prepare.push(start.elapsed().as_secs_f64() * 1e6);
        black_box(first);
    }
    let mut seek = Vec::with_capacity(times.len());
    let mut sought = 0;
    for seconds in times {
        let start = Instant::now();
        let sample = preview.sample(black_box(seconds)).unwrap();
        seek.push(start.elapsed().as_secs_f64() * 1e6);
        sought += usize::from(sample.shot.active_camera_id.as_deref() == Some("close-camera"));
        black_box(sample.frame);
    }
    assert!(sought > 800 && sought < 1600, "{sought} close shots");
    prepare.sort_by(f64::total_cmp);
    seek.sort_by(f64::total_cmp);
    let percentile =
        |values: &[f64], percentage: usize| values[(values.len() * percentage).div_ceil(100) - 1];
    eprintln!(
        "sequencer 200 keys / 20 cuts: prepare + first frame p50={:.3} us p95={:.3} us ({} runs), seek p50={:.3} us p95={:.3} us ({} non-monotone seeks, {sought} close shots)",
        percentile(&prepare, 50), percentile(&prepare, 95), prepare.len(),
        percentile(&seek, 50), percentile(&seek, 95), seek.len(),
    );
}

#[test]
fn sequencer_preview_shows_the_first_reached_frame_at_an_authored_cue() {
    use rot_scene::timeline::TimelineCameraCut;
    use rot_scene::timeline_preview::TimelinePreview;
    let scene = cutscene(|timeline| {
        timeline.camera_cuts.push(TimelineCameraCut {
            time: 0.5,
            camera: "close-camera".into(),
            blend: 0.0,
        });
    });
    let Component::Timeline(timeline) = &scene.objects.last().unwrap().components[0].kind else {
        unreachable!()
    };
    let tick = crate::DEFAULT_FIXED_TICK.as_secs_f64();
    let mut preview = TimelinePreview::new(&scene, timeline, tick).unwrap();
    let before = preview.sample(0.5 - 1.0e-7).unwrap().shot;
    assert_eq!(before.active_camera_id.as_deref(), Some("main-camera"));

    let exact = preview.sample(0.5).unwrap().shot;
    let matched = preview.sample(30.0 * tick).unwrap().shot;
    assert_eq!(exact, matched);
    assert_eq!(exact.active_camera_id.as_deref(), Some("close-camera"));
    assert!(exact.seconds > 0.5);
    assert_eq!(preview.sample(0.5 - 1.0e-7).unwrap().shot, before);
}
