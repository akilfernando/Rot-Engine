//! Timeline clips in a running scene: a model clip shown on an Animator for a
//! stretch of time, with or without a state machine, and its root travel.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::timeline::{Timeline, TimelineClip};
use rot_scene::{Clip, Transform};

use crate::{Engine, Runtime};

/// A second of the arm moving from the origin to (8, 2, 0) while turning a
/// quarter about Z: every tick of it shows a different pose.
fn wave() -> Clip {
    Clip::decode(
        br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
            {"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,1.0],"values":[[0.0,0.0,0.0],[8.0,2.0,0.0]]},
            {"node":"Rig/Arm","property":"rotation","interpolation":"linear","times":[0.0,1.0],"values":[[0.0,0.0,0.0,1.0],[0.0,0.0,0.70710677,0.70710677]]}
        ]}"#,
    )
    .unwrap()
}

/// The 0.5 s to 2 s clip: the wave from a quarter in, at half speed.
fn wave_entry() -> TimelineClip {
    TimelineClip {
        time: 0.5,
        length: 1.5,
        animator: "rig-anim".into(),
        clip: "clip_wave".into(),
        offset: 0.25,
        speed: 0.5,
    }
}

/// The Animator test rig (Idle holds the arm at the origin; 0.125 s ticks)
/// with a 3 s Timeline playing the wave. Without `states` the Animator is a
/// single looping Idle clip.
fn rig(
    states: bool,
    edit: impl FnOnce(&mut ComponentScene, &mut Timeline),
) -> (ComponentScene, Engine) {
    let (mut scene, mut engine) = crate::animation_tests::build_sm_scene(None, false);
    let mut clips = crate::Clips::clone(&engine.clips);
    clips.insert("clip_wave".into(), Arc::new(wave()));
    engine.set_clips(clips);
    if !states {
        let Component::Animator { state_machine, .. } = &mut scene.objects[0].components[0].kind
        else {
            unreachable!()
        };
        *state_machine = None;
    }
    let mut timeline = Timeline {
        duration: 3.0,
        clips: vec![wave_entry()],
        ..Timeline::default()
    };
    edit(&mut scene, &mut timeline);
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

fn local(runtime: &Runtime, id: &str) -> Transform {
    let world = runtime.component_world.as_ref().unwrap();
    world.local_transforms[world.object_indices[id]].clone()
}

/// The arm's local transform after each tick.
fn arm_run(scene: &ComponentScene, engine: &mut Engine, ticks: usize) -> Vec<Transform> {
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            local(&runtime, "arm")
        })
        .collect()
}

/// The arm as the wave clip poses it directly at clip seconds `seconds`.
fn sampled(scene: &ComponentScene, seconds: f64) -> Transform {
    let clip = wave();
    let indices: HashMap<String, usize> = scene
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| (object.id.clone(), index))
        .collect();
    let binding = rot_scene::AnimationBinding {
        clip: "clip_wave".into(),
        looping: true,
        targets: BTreeMap::from([("Rig/Arm".into(), "arm".into())]),
    };
    let tracks = clip.resolve_indexed_tracks(&binding, &indices).unwrap();
    let mut transforms: Vec<Transform> =
        scene.objects.iter().map(|o| o.transform.clone()).collect();
    clip.apply_indexed(&tracks, true, seconds, &mut transforms)
        .unwrap();
    transforms[indices["arm"]].clone()
}

#[test]
fn a_timeline_clip_poses_an_animator_with_or_without_states_and_it_carries_on_after() {
    for states in [true, false] {
        let (scene, mut engine) = rig(states, |_, _| {});
        let seen = arm_run(&scene, &mut engine, 24);
        let idle = Transform::default();
        for (tick, arm) in seen.iter().enumerate() {
            // Tick k shows Timeline time k / 8.
            let time = tick as f64 * 0.125;
            let expected = if (0.5..2.0).contains(&time) {
                sampled(&scene, 0.25 + (time - 0.5) * 0.5)
            } else {
                idle.clone()
            };
            assert_eq!(*arm, expected, "states {states}, tick {tick} at {time} s");
        }
        // The clip moved the arm part way along: from a quarter in to
        // 0.9375 of the way, never the origin.
        assert_eq!(seen[4].translation, [2.0, 0.5, 0.0]);
        assert_eq!(seen[15].translation, [7.5, 1.875, 0.0]);
        // Two runs show the same poses, bit for bit.
        assert_eq!(arm_run(&scene, &mut engine, 24), seen);
    }
}

#[test]
fn a_paused_timeline_holds_its_clip_and_stop_hands_the_animator_back() {
    let (mut scene, mut engine) = rig(true, |_, _| {});
    crate::timeline_tests::script(
        &mut scene,
        "director",
        r#"return { on_update = function(o, p, dt, host)
            local timeline = host.self:component("Timeline")
            if host.frame() == 7 then timeline:pause()
            elseif host.frame() == 12 then timeline:stop()
            end
        end }"#,
    );
    let seen = arm_run(&scene, &mut engine, 16);
    // Paused at tick 7, the pose of tick 6 (0.75 s) holds while the Idle
    // state goes on underneath.
    let held = sampled(&scene, 0.25 + 0.25 * 0.5);
    assert_eq!(seen[6], held);
    assert!(seen[7..12].iter().all(|arm| *arm == held), "{seen:?}");
    // Stopped: back to 0 s, before the clip, so Idle shows again.
    assert!(
        seen[12..].iter().all(|arm| *arm == Transform::default()),
        "{seen:?}"
    );
}

#[test]
fn a_timeline_clip_moves_a_root_motion_target_by_the_clips_travel() {
    let (scene, mut engine) = rig(true, |scene, _| {
        let Component::Animator { root_motion, .. } = &mut scene.objects[0].components[0].kind
        else {
            unreachable!()
        };
        *root_motion = Some(rot_scene::RootMotion {
            node: "Rig/Arm".into(),
            target: None,
            include_height: false,
        });
    });
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut rig_x = Vec::new();
    let mut arm = Vec::new();
    for _ in 0..24 {
        engine.step(&mut runtime).unwrap();
        rig_x.push(local(&runtime, "rig").translation[0]);
        arm.push(local(&runtime, "arm"));
    }
    // Before the clip Idle does not travel.
    assert!(rig_x[..5].iter().all(|x| *x == 0.0), "{rig_x:?}");
    // Each tick in the clip moves on 0.0625 clip seconds: half a unit of x.
    for tick in 5..16 {
        assert!(
            (rig_x[tick] - rig_x[tick - 1] - 0.5).abs() < 1e-5,
            "tick {tick}: {rig_x:?}"
        );
    }
    // The bone is held where the clip starts, on the ground plane, while
    // its height comes from the clip.
    assert_eq!(arm[8].translation[0], 0.0);
    assert!((arm[8].translation[1] - sampled(&scene, 0.5).translation[1]).abs() < 1e-6);
    // After the clip the Animator's Idle travels nowhere and the rig stays.
    assert!(rig_x[16..].iter().all(|x| *x == rig_x[15]), "{rig_x:?}");
    assert!((rig_x[15] - 5.5).abs() < 1e-4, "{rig_x:?}");
}

#[test]
fn a_clip_the_animators_model_lacks_is_warned_of_and_shows_nothing() {
    let (scene, mut engine) = rig(true, |_, timeline| {
        timeline.clips[0].clip = "clip_gone".into()
    });
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut warnings = Vec::new();
    for _ in 0..8 {
        engine.step(&mut runtime).unwrap();
        warnings.extend(runtime.script_logs().iter().map(|log| log.message.clone()));
        assert_eq!(local(&runtime, "arm"), Transform::default());
    }
    let gone: Vec<&String> = warnings
        .iter()
        .filter(|w| w.contains("clip_gone"))
        .collect();
    assert_eq!(gone.len(), 1, "{warnings:?}");
}

#[test]
fn the_stopped_preview_poses_a_timeline_clip_as_play_shows_it() {
    use rot_scene::timeline_preview::TimelinePreview;
    for states in [true, false] {
        let (scene, mut engine) = rig(states, |_, _| {});
        let Component::Timeline(timeline) = &scene.objects.last().unwrap().components[0].kind
        else {
            unreachable!()
        };
        let mut preview = TimelinePreview::new(&scene, timeline, 0.125).unwrap();
        let clips = crate::Clips::clone(&engine.clips);
        preview.load_clips(&|id| clips.get(id).cloned());
        let arm = scene.objects.iter().position(|o| o.id == "arm").unwrap();
        let played = arm_run(&scene, &mut engine, 24);
        for (tick, shown) in played.iter().enumerate() {
            preview.sample(tick as f64 * 0.125).unwrap();
            assert_eq!(
                preview.locals()[arm],
                *shown,
                "states {states}, tick {tick}"
            );
        }
        // Without the project's clips the preview shows the saved pose.
        let mut bare = TimelinePreview::new(&scene, timeline, 0.125).unwrap();
        bare.sample(1.0).unwrap();
        assert_eq!(bare.locals()[arm], scene.objects[arm].transform);
    }
}
