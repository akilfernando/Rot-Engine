//! Animation Players in a running scene: one clip moving objects from their
//! own saved poses, events, script control, replay and physics.
use std::collections::BTreeMap;

use rot_scene::animation_clip::{AnimationClip, AnimationPlayer};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::timeline::{TimelineEase, TimelineEvent, TimelineKey};
use rot_scene::{BehaviorBinding, BindingTarget, RigidBodyType};

use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime};

fn key(time: f32, y: f32) -> TimelineKey {
    TimelineKey {
        time,
        // The clip's own numbers: only the change since the first key moves
        // an object, so 100 here and below does not place anything at 100.
        translation: [100.0, y, 100.0],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        ease: TimelineEase::Linear,
        curve: None,
    }
}

/// Up 2 over one second and down again: a two-second bob on Y only.
fn bob() -> AnimationClip {
    AnimationClip {
        duration: 2.0,
        keys: vec![key(0.0, 10.0), key(1.0, 12.0), key(2.0, 10.0)],
        ..AnimationClip::default()
    }
}

fn player(id: &str, edit: impl FnOnce(&mut AnimationPlayer)) -> ComponentInstance {
    let mut player = AnimationPlayer {
        clip: "clip-bob".into(),
        ..AnimationPlayer::default()
    };
    edit(&mut player);
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::AnimationPlayer(player),
    }
}

fn bare(id: &str, at: [f32; 3]) -> rot_scene::component_scene::ObjectNode {
    let mut object = box_object(id, at, [0.5; 3], None);
    object
        .components
        .retain(|component| !matches!(component.kind, Component::Collider { .. }));
    object
}

/// Two coins in different places sharing the Bob clip.
fn coins(edit: impl Fn(&mut AnimationPlayer)) -> ComponentScene {
    let mut scene = base_scene();
    for (id, at) in [("coin-a", [0.0, 0.0, 0.0]), ("coin-b", [5.0, 3.0, -2.0])] {
        let mut coin = bare(id, at);
        coin.components.push(player(&format!("{id}-player"), &edit));
        scene.objects.push(coin);
    }
    scene.animation_clips.insert("clip-bob".into(), bob());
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

fn run(scene: &ComponentScene, ticks: usize, object: &str) -> (Runtime, Vec<[f32; 3]>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut seen = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        seen.push(runtime.object_translation(object).unwrap());
    }
    (runtime, seen)
}

#[test]
fn one_clip_moves_two_objects_from_their_own_places_each_tick_looping_and_once() {
    let scene = coins(|_| {});
    for (id, at) in [("coin-a", [0.0, 0.0, 0.0]), ("coin-b", [5.0, 3.0, -2.0])] {
        let (_, seen) = run(&scene, 241, id);
        // The first tick shows the first key: the saved pose.
        assert_eq!(seen[0], at, "{id}");
        for (tick, position) in seen.iter().enumerate() {
            // Time on tick n is n/60 s, wrapped every two seconds.
            let t = (tick % 120) as f32 / 60.0;
            let rise = if t <= 1.0 { 2.0 * t } else { 2.0 * (2.0 - t) };
            assert_eq!([position[0], position[2]], [at[0], at[2]], "{id} {tick}");
            assert!(
                (position[1] - (at[1] + rise)).abs() < 1e-4,
                "{id} tick {tick}: {} vs {}",
                position[1],
                at[1] + rise
            );
        }
        assert!(
            (seen[60][1] - (at[1] + 2.0)).abs() < 1e-4,
            "top at one second"
        );
        assert!((seen[120][1] - at[1]).abs() < 1e-4, "back at the start");
    }

    let once = coins(|player| player.looping = false);
    let (_, seen) = run(&once, 200, "coin-b");
    assert!((seen[60][1] - 5.0).abs() < 1e-4);
    assert_eq!(seen[120][1], 3.0, "the last key");
    assert!(
        seen[120..].iter().all(|position| position[1] == 3.0),
        "holds the last key"
    );

    let waiting = coins(|player| player.play_on_start = false);
    let (_, seen) = run(&waiting, 30, "coin-a");
    assert!(seen.iter().all(|position| *position == [0.0; 3]));

    let fast = coins(|player| player.speed = 2.0);
    let (_, seen) = run(&fast, 31, "coin-a");
    assert!((seen[30][1] - 2.0).abs() < 1e-4, "{}", seen[30][1]);
}

/// A clip file with an Overshoot curve plays the same curve a Timeline key
/// with those handles samples, from the object's own place.
#[test]
fn a_clip_files_curve_plays_as_the_timeline_samples_it() {
    use rot_scene::timeline::{CurvePreset, TimelineTrack};
    let mut scene = coins(|_| {});
    let clip = scene.animation_clips.get_mut("clip-bob").unwrap();
    clip.keys[0].ease = TimelineEase::Curve;
    clip.keys[0].curve = Some(CurvePreset::Overshoot.handles());
    let track = TimelineTrack {
        target: "coin-b".into(),
        keys: clip.keys.clone(),
    };
    scene.validate().unwrap();
    let (_, seen) = run(&scene, 61, "coin-b");
    for (tick, position) in seen.iter().enumerate() {
        let wanted = 3.0 + track.sample(tick as f32 / 60.0).unwrap().translation[1] - 10.0;
        assert!((position[1] - wanted).abs() < 1e-4, "tick {tick}");
    }
    let peak = seen
        .iter()
        .map(|position| position[1])
        .fold(f32::MIN, f32::max);
    assert!(peak > 5.1, "it passes the top at 5: {peak}");
    assert!((seen[60][1] - 5.0).abs() < 1e-4, "and settles there");
}

#[test]
fn a_script_moving_x_is_not_undone_by_a_clip_that_only_bobs_y() {
    let mut scene = coins(|_| {});
    script(
        &mut scene,
        "coin-a",
        r#"return { on_update = function(o, props, dt)
    local t = o.translation
    o.translation = {t[1] + 0.5, t[2], t[3]}
end }"#,
    );
    let (_, seen) = run(&scene, 61, "coin-a");
    // The script has moved X by 0.5 every tick; the clip still bobs Y.
    assert!((seen[60][0] - 30.5).abs() < 1e-3, "{:?}", seen[60]);
    assert!((seen[60][1] - 2.0).abs() < 1e-4, "{:?}", seen[60]);
    assert_eq!(seen[60][2], 0.0);
}

const LISTENER: &str = r#"return {
    on_animation_event = function(o, props, name, host, value)
        host.log(name .. " " .. tostring(value))
    end,
}"#;

#[test]
fn a_clips_events_reach_the_objects_scripts_once_per_pass() {
    let mut scene = coins(|_| {});
    scene.animation_clips.get_mut("clip-bob").unwrap().events = vec![
        TimelineEvent {
            time: 1.0,
            name: "top".into(),
            value: Some(rot_scene::timeline::TimelineEventValue::Number(2.0)),
        },
        TimelineEvent {
            time: 0.0,
            name: "start".into(),
            value: None,
        },
    ];
    scene.validate().unwrap();
    script(&mut scene, "coin-a", LISTENER);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut heard = Vec::new();
    for tick in 0..300 {
        engine.step(&mut runtime).unwrap();
        for log in runtime.script_logs() {
            heard.push((tick, log.message.clone()));
        }
    }
    let names: Vec<&str> = heard.iter().map(|(_, name)| name.as_str()).collect();
    // Two and a half passes: each event once per pass, in order; the third
    // top falls on tick 300, just after the run.
    assert_eq!(
        names,
        ["start nil", "top 2.0", "start nil", "top 2.0", "start nil"],
        "{heard:?}"
    );
    assert_eq!(heard[0].0, 0);
    assert!((60..=61).contains(&heard[1].0), "{heard:?}");
}

#[test]
fn scripts_play_stop_and_seek_an_animation_player() {
    let mut scene = coins(|player| player.play_on_start = false);
    script(
        &mut scene,
        "coin-a",
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local clip = host.self:component("AnimationPlayer")
        assert(host.self:component("Timeline") == nil)
        if ticks == 1 then
            assert(clip.duration == 2 and clip.looping == true and clip.playing == false)
        elseif ticks == 10 then
            clip:play()
        elseif ticks == 40 then
            clip:set_time(1)
        elseif ticks == 50 then
            clip:stop()
        elseif ticks == 60 then
            clip:set_speed(3)
        end
        host.log(string.format("%.3f %s %.0f", clip.time, tostring(clip.playing), clip.speed))
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut seen = Vec::new();
    let mut logs = Vec::new();
    for _ in 0..65 {
        engine.step(&mut runtime).unwrap();
        seen.push(runtime.object_translation("coin-a").unwrap()[1]);
        logs.push(runtime.script_logs().last().unwrap().message.clone());
    }
    assert!(seen[..10].iter().all(|&y| y == 0.0), "{seen:?}");
    // Playing from the tick after the request.
    assert!(seen[11] > 0.0, "{seen:?}");
    // Seeking to one second shows the top of the bob, then plays on.
    assert!((seen[40] - 2.0).abs() < 1e-4, "{}", seen[40]);
    assert!(seen[45] < seen[40]);
    // Stop goes back to the saved pose and stays.
    assert_eq!((seen[50], seen[59]), (0.0, 0.0), "{seen:?}");
    assert_eq!(logs[55], "0.000 false 1");
    assert!(logs[62].ends_with("false 3"), "{}", logs[62]);
}

#[test]
fn a_replay_of_the_same_scene_gives_the_same_poses() {
    let scene = coins(|player| player.speed = 1.3);
    let (_, first) = run(&scene, 180, "coin-b");
    let (_, second) = run(&scene, 180, "coin-b");
    assert_eq!(first, second);
}

#[test]
fn a_kinematic_platform_driven_by_a_clip_carries_a_box() {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [20.0, 0.5, 20.0],
        None,
    ));
    let mut platform = box_object(
        "platform",
        [0.0, 1.0, 0.0],
        [2.0, 0.25, 2.0],
        Some(rb_component("platform-rb", RigidBodyType::Kinematic)),
    );
    platform
        .components
        .push(player("platform-player", |player| {
            player.looping = false;
        }));
    scene.objects.push(platform);
    scene.objects.push(box_object(
        "cargo",
        [0.0, 1.75, 0.0],
        [0.25; 3],
        Some(rb_component("cargo-rb", RigidBodyType::Dynamic)),
    ));
    scene.animation_clips.insert("clip-bob".into(), bob());
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut platform_y = Vec::new();
    let mut cargo_y = Vec::new();
    for _ in 0..70 {
        engine.step(&mut runtime).unwrap();
        platform_y.push(runtime.object_translation("platform").unwrap()[1]);
        cargo_y.push(runtime.object_translation("cargo").unwrap()[1]);
    }
    // The platform rose 2 in one second and the box rode up on top of it.
    assert!((platform_y[60] - 3.0).abs() < 1e-3, "{}", platform_y[60]);
    assert!(
        cargo_y[65] > 3.0 && cargo_y[65] < 4.0,
        "cargo at {} with the platform at {}",
        cargo_y[65],
        platform_y[65]
    );
}

#[test]
fn a_missing_clip_or_component_is_one_console_warning() {
    let mut scene = coins(|_| {});
    scene
        .animation_clips
        .get_mut("clip-bob")
        .unwrap()
        .property_tracks
        .push(rot_scene::animation_clip::ClipPropertyTrack {
            component: "light".into(),
            field: "intensity".into(),
            keys: vec![rot_scene::timeline_property::TimelinePropertyKey {
                time: 0.0,
                value: rot_scene::timeline_property::TimelineValue::Number(1.0),
                ease: TimelineEase::Linear,
                curve: None,
            }],
        });
    if let Component::AnimationPlayer(player) =
        &mut scene.objects[1].components.last_mut().unwrap().kind
    {
        player.clip = "clip-gone".into();
    }
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut warnings = Vec::new();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
        warnings.extend(
            runtime
                .script_logs()
                .iter()
                .filter(|log| log.level == crate::ScriptLogLevel::Warning)
                .map(|log| log.message.clone()),
        );
    }
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings.iter().any(|w| w.contains("clip-gone")),
        "{warnings:?}"
    );
    assert!(
        warnings.iter().any(|w| w.contains("light intensity")),
        "{warnings:?}"
    );
    // The coin with a clip still bobs; the other stays.
    assert!(runtime.object_translation("coin-a").unwrap()[1] > 0.0);
    assert_eq!(
        runtime.object_translation("coin-b").unwrap(),
        [5.0, 3.0, -2.0]
    );
}
