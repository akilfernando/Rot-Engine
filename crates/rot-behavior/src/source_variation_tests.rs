//! Audio Source variations: each play picks a clip, pitch and volume from the
//! source's own random stream, never the same clip twice in a row, and the
//! same on every run.
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits};
use rot_scene::component_audio::{AudioSource, SourceAction, Variation};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};

/// A scene whose script plays `steps` as a one shot every tick, `music` on the
/// first tick and every 30th, and logs one `math.random()` each tick.
fn scene(source: AudioSource) -> ComponentScene {
    let mut scene = empty_component_scene("variations");
    scene.objects.push(simple_object("walker", None));
    scene.objects[0].components.extend([
        ComponentInstance {
            id: "steps".into(),
            enabled: true,
            kind: Component::AudioSource(source.clone()),
        },
        ComponentInstance {
            id: "music".into(),
            enabled: true,
            kind: Component::AudioSource(AudioSource {
                looping: true,
                ..source
            }),
        },
    ]);
    attach_file_script(
        &mut scene,
        "walker",
        "walk",
        "walk",
        "Assets/walk.lua",
        r#"
        local steps, music
        return {
            on_start = function(_, _, h)
                steps = h.self:component("AudioSource", "steps")
                music = h.self:component("AudioSource", "music")
            end,
            on_update = function(_, _, _, h)
                steps:play_one_shot(0.5)
                if h.frame() % 30 == 1 then music:play() end
                h.log(tostring(math.random()))
            end,
        }
        "#,
        Default::default(),
    );
    scene
}

fn varied() -> AudioSource {
    AudioSource {
        clip: Some("step-a".into()),
        clips: vec!["step-b".into(), "step-c".into()],
        pitch_variation: 0.1,
        volume_variation: 0.3,
        play_on_start: false,
        ..AudioSource::default()
    }
}

/// Every command and every logged random number of `ticks` ticks.
fn run(scene: &ComponentScene, ticks: usize) -> (Vec<(String, SourceAction)>, Vec<String>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_sound_durations(
        [("step-a", 0.2), ("step-b", 0.3), ("step-c", 0.4)]
            .map(|(id, seconds)| (id.to_owned(), seconds))
            .into(),
    );
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut commands = Vec::new();
    let mut randoms = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        for command in runtime.audio_batch().map_or(&[][..], |b| &b.commands) {
            commands.push((command.source_id.clone(), command.action));
        }
        randoms.push(runtime.script_logs().last().unwrap().message.clone());
    }
    (commands, randoms)
}

fn picks(commands: &[(String, SourceAction)]) -> Vec<Variation> {
    commands
        .iter()
        .filter(|(id, _)| id == "steps")
        .filter_map(|(_, action)| match action {
            SourceAction::OneShotVariation(gain, variation) => {
                assert_eq!(*gain, 0.5);
                Some(*variation)
            }
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn variations_never_repeat_a_clip_stay_in_range_and_replay_the_same() {
    let scene = scene(varied());
    let (commands, randoms) = run(&scene, 600);
    let picks = picks(&commands);
    assert_eq!(picks.len(), 600);
    let mut counts = [0; 3];
    for pair in picks.windows(2) {
        assert_ne!(pair[0].clip, pair[1].clip, "the same clip twice in a row");
    }
    for pick in &picks {
        counts[usize::from(pick.clip)] += 1;
        assert!((0.9..=1.1).contains(&pick.pitch), "{pick:?}");
        assert!((0.7..=1.0).contains(&pick.volume), "{pick:?}");
    }
    // Each clip gets about a third of 600 plays.
    assert!(
        counts.iter().all(|count| (150..=250).contains(count)),
        "{counts:?}"
    );
    // The ranges are used, not only their middle.
    let (low, high) = picks
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), pick| {
            (low.min(pick.pitch), high.max(pick.pitch))
        });
    assert!(low < 0.92 && high > 1.08, "{low}..{high}");

    // The looping source picks once per play and keeps the clip it picked.
    let music: Vec<_> = commands
        .iter()
        .filter(|(id, _)| id == "music")
        .map(|(_, action)| *action)
        .collect();
    assert_eq!(music.len(), 20);
    assert!(music
        .iter()
        .all(|action| matches!(action, SourceAction::PlayVariation(_))));

    // A second run, and a run after Reset, pick the same.
    let (again, again_randoms) = run(&scene, 600);
    assert_eq!(again, commands);
    assert_eq!(again_randoms, randoms);
}

#[test]
fn two_clips_alternate_and_one_clip_with_no_variation_plays_as_before() {
    let mut two = varied();
    two.clips.truncate(1);
    two.pitch_variation = 0.0;
    two.volume_variation = 0.0;
    let picks = picks(&run(&scene(two), 50).0);
    for (index, pick) in picks.iter().enumerate() {
        assert_eq!(pick.clip, (picks[0].clip + index as u16) % 2);
        assert_eq!((pick.pitch, pick.volume), (1.0, 1.0));
    }

    // Without variations the commands are the plain ones they always were,
    // and scripts see the same math.random sequence as with variations.
    let plain = AudioSource {
        clip: Some("step-a".into()),
        play_on_start: false,
        ..AudioSource::default()
    };
    let (commands, randoms) = run(&scene(plain), 60);
    assert!(commands
        .iter()
        .all(|(_, action)| matches!(action, SourceAction::OneShot(_) | SourceAction::Play)));
    let (_, varied_randoms) = run(&scene(varied()), 60);
    assert_eq!(randoms, varied_randoms);
}
