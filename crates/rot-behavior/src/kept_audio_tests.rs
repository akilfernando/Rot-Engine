//! A kept object's Audio Source across a scene change (P5B-236): its
//! playback state arrives with it, Play On Start does not pick again, a fade
//! in progress goes on, and a source whose clip the next scene lacks stops
//! with a warning. Hosts read `Runtime::kept_sounds` to keep its voice.
use std::collections::BTreeMap;

use rot_scene::component_audio::{AudioSource, SourceAction};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime, SceneRequest, SceneSession};

const A: &str = "a.scene.json";
const B: &str = "b.scene.json";

fn session() -> SceneSession {
    SceneSession::new(
        vec![(A.into(), "a".into()), (B.into(), "b".into())],
        A.into(),
    )
}

fn durations() -> crate::SoundDurations {
    [("tone".to_owned(), 1.0), ("tone2".to_owned(), 1.0)].into()
}

fn source(id: &str, source: AudioSource) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::AudioSource(source),
    }
}

fn named(id: &str, name: &str) -> ObjectNode {
    let mut object = simple_object(id, None);
    object.name = name.into();
    object
}

/// Scene A: Music, kept, plays a looping tone with two variations from
/// startup; Stay plays the same tone and stays behind. The director fades
/// Music to 0.2 over a second at tick 1 and loads B at tick `load_at`.
fn scene_a(load_at: u32) -> ComponentScene {
    let mut scene = empty_component_scene("a");
    let mut music = named("music", "Music");
    music.components.push(ComponentInstance {
        id: "music-keep".into(),
        enabled: true,
        kind: Component::KeepAcrossScenes,
    });
    music.components.push(source(
        "music-source",
        AudioSource {
            clip: Some("tone".into()),
            clips: vec!["tone2".into()],
            pitch_variation: 0.2,
            volume: 0.8,
            looping: true,
            ..AudioSource::default()
        },
    ));
    scene.objects.push(music);
    let mut stay = named("stay", "Stay");
    stay.components.push(source(
        "stay-source",
        AudioSource {
            clip: Some("tone".into()),
            looping: true,
            ..AudioSource::default()
        },
    ));
    scene.objects.push(stay);
    scene.objects.push(named("director", "Director"));
    attach_file_script(
        &mut scene,
        "director",
        "director-script",
        "director-file",
        "Assets/Director.lua",
        &format!(
            r#"local tick = 0
            return {{
                on_update = function(_, _, _, host)
                    tick = tick + 1
                    if tick == 1 then
                        host.find("music"):component("AudioSource"):fade_to(0.2, 1.0)
                    elseif tick == {load_at} then
                        host.load_scene("b")
                    end
                end,
            }}"#
        ),
        BTreeMap::new(),
    );
    // Music's own script says what it reads at each start.
    attach_file_script(
        &mut scene,
        "music",
        "music-script",
        "music-file",
        "Assets/Music.lua",
        r#"return {
            on_start = function(_, _, host)
                local music = host.self:component("AudioSource")
                host.log(string.format("start playing %s volume %.2f",
                    tostring(music.is_playing), music.volume))
            end,
            -- Where a Play Check can see it: x is the level, y 1 while it plays.
            on_update = function(pose, _, _, host)
                local music = host.self:component("AudioSource")
                pose.translation[1] = music.volume
                pose.translation[2] = music.is_playing and 1 or 0
            end,
        }"#,
        BTreeMap::new(),
    );
    scene
}

/// Scene B: only a ground.
fn scene_b() -> ComponentScene {
    let mut scene = empty_component_scene("b");
    scene.objects.push(named("ground", "Ground"));
    scene
}

/// A from startup to its load request.
fn run_a(load_at: u32) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_sound_durations(durations());
    let mut runtime = engine
        .reset_component_with_session(&scene_a(load_at), 0, false, session())
        .unwrap();
    for _ in 0..load_at {
        engine.step(&mut runtime).unwrap();
    }
    (engine, runtime)
}

/// Take the load and start B with what was kept, with B's sounds.
fn change(source: &mut Runtime, sounds: crate::SoundDurations) -> (Engine, Runtime) {
    assert_eq!(
        source.take_scene_request(),
        Some(SceneRequest::Load(B.into()))
    );
    let mut scene = scene_b();
    let arrival = source.carry_kept_into(&mut scene).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_sound_durations(sounds);
    let next = engine
        .reset_component_with_session(
            &scene,
            0,
            false,
            source.scene_session_for(B.into()).with_kept(arrival),
        )
        .unwrap();
    (engine, next)
}

fn commands(runtime: &Runtime) -> Vec<(String, SourceAction)> {
    runtime
        .audio_batch()
        .map_or(&[][..], |batch| &batch.commands)
        .iter()
        .map(|command| (command.source_id.clone(), command.action))
        .collect()
}

fn logs(runtime: &Runtime) -> Vec<String> {
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

#[test]
fn a_kept_source_arrives_playing_where_it_was_and_its_fade_goes_on() {
    let (_engine, mut a) = run_a(20);
    let left = a.source_audio.states["music-source"].clone();
    assert!(left.is_playing());
    assert!(left.seconds() > 0.3, "{}", left.seconds());
    let fade_left = left.fade_left().expect("the fade is in progress");
    assert!(fade_left > 0.5, "{fade_left}");
    assert!(left.level() < 0.8 && left.level() > 0.2, "{}", left.level());
    let variation = left.variation();
    assert!(
        variation.pitch != 1.0,
        "a variation was picked: {variation:?}"
    );

    let (mut engine, mut b) = change(&mut a, durations());
    // Seconds, variation, fade, Volume and the variation stream, as left.
    assert_eq!(b.source_audio.states["music-source"], left);
    assert_eq!(b.source_audio.states.len(), 1, "Stay stayed in A");
    // Play On Start picks nothing again: B starts with no command for it.
    assert_eq!(commands(&b), []);
    assert_eq!(b.kept_sounds(), ["music-source".to_owned()].into());
    // The kept script starts again and reads the source as it was.
    assert_eq!(
        logs(&b),
        [format!("start playing true volume {:.2}", left.level())]
    );

    // The fade goes on from where it was and ends at 0.2.
    engine.step(&mut b).unwrap();
    let state = &b.source_audio.states["music-source"];
    assert!(state.level() < left.level(), "{}", state.level());
    assert!(state.seconds() > left.seconds());
    let ticks = (fade_left / Limits::default().fixed_dt).ceil() as usize;
    for _ in 0..ticks {
        engine.step(&mut b).unwrap();
    }
    let state = &b.source_audio.states["music-source"];
    assert_eq!(state.fade_left(), None);
    assert!((state.level() - 0.2).abs() < 1e-6, "{}", state.level());
    assert!(state.is_playing());
}

#[test]
fn a_kept_source_whose_clip_is_missing_stops_with_a_warning() {
    let (_engine, mut a) = run_a(2);
    let (_engine, b) = change(&mut a, [("other".to_owned(), 1.0)].into());
    let music = &b.source_audio.states["music-source"];
    assert!(!music.is_playing());
    assert!(b.kept_sounds().is_empty());
    assert!(commands(&b).contains(&("music-source".to_owned(), SourceAction::Stop)));
    let warnings: Vec<_> = b
        .script_logs()
        .iter()
        .filter(|log| log.level == crate::ScriptLogLevel::Warning)
        .map(|log| log.message.as_str())
        .collect();
    assert_eq!(
        warnings,
        ["Kept object \"Music\" stopped its sound: the clip is missing here."]
    );
}

#[test]
fn a_change_with_nothing_kept_starts_sources_as_before() {
    // Without Keep Across Scenes, A's Music is a fresh source when A loads
    // again: Play On Start picks it from the beginning.
    let mut scene = scene_a(2);
    scene.objects[0]
        .components
        .retain(|component| component.id != "music-keep");
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_sound_durations(durations());
    let fresh = engine
        .reset_component_with_session(&scene, 0, false, session())
        .unwrap();
    let mut source = engine
        .reset_component_with_session(&scene, 0, false, session())
        .unwrap();
    engine.step(&mut source).unwrap();
    engine.step(&mut source).unwrap();
    assert_eq!(
        source.take_scene_request(),
        Some(SceneRequest::Load(B.into()))
    );
    let mut again = scene.clone();
    assert_eq!(source.carry_kept_into(&mut again).unwrap(), None);
    let mut next_engine = Engine::new(Limits::default()).unwrap();
    next_engine.set_sound_durations(durations());
    let next = next_engine
        .reset_component_with_session(&again, 0, false, source.scene_session_for(A.into()))
        .unwrap();
    assert!(next.kept_sounds().is_empty());
    assert_eq!(commands(&next), commands(&fresh));
    assert_eq!(
        next.source_audio.states["music-source"],
        fresh.source_audio.states["music-source"]
    );
}

#[test]
fn a_change_with_a_kept_source_repeats_exactly() {
    let run = || {
        let (_engine, mut a) = run_a(20);
        let (mut engine, mut b) = change(&mut a, durations());
        let mut seen = vec![format!("{:?}", b.source_audio.states)];
        for _ in 0..30 {
            engine.step(&mut b).unwrap();
            seen.push(format!("{:?} {:?}", b.source_audio.states, commands(&b)));
        }
        seen
    };
    assert_eq!(run(), run());
}

#[test]
fn a_play_check_across_the_change_finds_the_fade_going_on_and_repeats() {
    use crate::play_check::{
        build_scene_list_sha256, run_component_with_scene_load, CheckIdentity, Comparison,
        ComponentResources, Expectation, ExpectedSceneLoad, PlayCheck, SceneLoadTarget, Selection,
        Status, FORMAT, VERSION,
    };
    use rot_scene::input::ActionFrame;
    use rot_scene::StateValue;
    // The same twenty ticks in A and ten in B, run directly.
    let (_engine, mut a) = run_a(20);
    let (mut engine, mut b) = change(&mut a, durations());
    for _ in 0..10 {
        engine.step(&mut b).unwrap();
    }
    let seen = b.object_translation("music").unwrap();
    assert!(
        seen[0] > 0.2 && seen[0] < 0.75,
        "mid-fade, not restarted: {seen:?}"
    );
    assert_eq!(seen[1], 1.0, "still playing");

    let (source, destination) = (scene_a(20), scene_b());
    let entries = vec![
        (A.to_owned(), "a".to_owned()),
        (B.to_owned(), "b".to_owned()),
    ];
    let tick = crate::DEFAULT_FIXED_TICK.as_nanos() as u64;
    let identity = |scene: &ComponentScene, digit: char| {
        let digest: String = std::iter::repeat_n(digit, 64).collect();
        CheckIdentity::for_saved_scene(digest.clone(), &scene.actions, digest, tick).unwrap()
    };
    let case = PlayCheck {
        format: FORMAT.into(),
        version: VERSION,
        name: "Music goes on".into(),
        identity: identity(&source, '1'),
        frames: vec![ActionFrame::default(); 30],
        expectations: vec![Expectation {
            select: Selection::Translation {
                object_id: "music".into(),
            },
            comparison: Comparison::Equals {
                expected: StateValue::Vec3(seen.map(f64::from)),
                tolerance: Some(1e-6),
            },
        }],
        scene_load: Some(ExpectedSceneLoad {
            file: B.into(),
            scene_id: "b".into(),
            identity: identity(&destination, '2'),
            build_scenes_sha256: build_scene_list_sha256(&entries),
        }),
    };
    let run = || {
        let clips = Default::default();
        // B's own resources have no sounds: the kept source brings its own.
        run_component_with_scene_load(
            &source,
            &case,
            case.identity.clone(),
            &clips,
            ComponentResources {
                sound_durations: durations(),
                ..Default::default()
            },
            SceneLoadTarget {
                source_file: A.into(),
                file: B.into(),
                entries: entries.clone(),
                identity: identity(&destination, '2'),
                scene: &destination,
                clips: &clips,
                resources: Default::default(),
            },
            Default::default(),
        )
    };
    let first = run();
    assert_eq!(first.status, Status::Passed, "{first:?}");
    assert_eq!(
        first.scene_load.as_ref().unwrap().transition_frame,
        Some(20)
    );
    let second = run();
    assert_eq!(
        format!("{:?}", first.results),
        format!("{:?}", second.results)
    );
}
