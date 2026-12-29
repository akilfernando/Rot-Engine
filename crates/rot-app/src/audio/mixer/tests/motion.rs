//! Doppler shifts, rendered on an offline Output: nothing opens an output
//! device and nothing is heard. Frequencies are measured by counting zero
//! crossings of the rendered mono sum.
use super::*;
use crate::audio::{Output, OFFLINE_SAMPLE_RATE};
use rot_scene::component_audio::{AudioCommand, AudioMotion, Emitter, SourceAction, SourceMotion};

/// The tone every test plays, in hertz.
const TONE: f32 = 400.0;

/// Two seconds of a 400 Hz sine at the offline rate, looped by the source.
fn tone() -> Arc<ResolvedSound> {
    let rate = OFFLINE_SAMPLE_RATE as f32;
    Arc::new(ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: OFFLINE_SAMPLE_RATE,
        frames: (0..OFFLINE_SAMPLE_RATE as usize * 2)
            .map(|frame| [(std::f32::consts::TAU * TONE * frame as f32 / rate).sin() * 0.2; 2])
            .collect(),
    })))
}

fn frames(seconds: f32) -> usize {
    (OFFLINE_SAMPLE_RATE as f32 * seconds) as usize
}

/// The dominant frequency of interleaved stereo, from the zero crossings of
/// its mono sum: two a cycle.
pub(super) fn frequency(samples: &[f32]) -> f32 {
    let mono: Vec<f32> = samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[l, r]| l + r)
        .collect();
    let crossings = mono
        .windows(2)
        .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
        .count();
    crossings as f32 / 2.0 / (mono.len() as f32 / OFFLINE_SAMPLE_RATE as f32)
}

const LISTENER: AudioPose = AudioPose {
    position: [0.0; 3],
    forward: [0.0, 0.0, -1.0],
    up: [0.0, 1.0, 0.0],
};

/// A frame with one looping source a metre in front of the listener.
fn frame(blend: f32) -> Arc<AudioFrame> {
    Arc::new(AudioFrame {
        listener: Some(LISTENER),
        zones: Vec::new(),
        emitters: [(
            "car-source".to_owned(),
            Emitter {
                position: [0.0, 0.0, -1.0],
                source: Arc::new(AudioSource {
                    clip: Some("tone".into()),
                    looping: true,
                    spatial_blend: blend,
                    doppler: 1.0,
                    ..AudioSource::default()
                }),
            },
        )]
        .into(),
    })
}

fn shifted(doppler: f32) -> Arc<AudioMotion> {
    Arc::new(AudioMotion {
        sources: [(
            "car-source".to_owned(),
            SourceMotion {
                doppler,
                ..SourceMotion::default()
            },
        )]
        .into(),
    })
}

/// An offline output playing the source with `motion` from its start.
fn playing(blend: f32, motion: Option<Arc<AudioMotion>>) -> Output {
    let mut output = Output::offline(BTreeMap::from([("tone".to_owned(), tone())]));
    output.frame = Some(frame(blend));
    output.listener = Some(LISTENER);
    output.motion = motion;
    output.set_mixer(&Arc::new(AudioMixerState::default()), false);
    output.consume_frame(
        1,
        &[AudioCommand {
            source_id: "car-source".into(),
            action: SourceAction::Play,
        }],
        [],
    );
    output
}

#[test]
fn a_doppler_shift_plays_the_tone_higher_or_lower_by_its_factor() {
    let measured = |blend: f32, doppler: Option<f32>| {
        let mut output = playing(blend, doppler.map(shifted));
        output.render(frames(0.1));
        frequency(&output.render(frames(0.5)))
    };
    let still = measured(1.0, None);
    let up = measured(1.0, Some(1.1));
    let down = measured(1.0, Some(0.9));
    eprintln!("tone {TONE} Hz: still {still:.1}, x1.1 {up:.1}, x0.9 {down:.1}");
    // Half a second holds 200 cycles; a crossing either end is 0.25%.
    let near = |heard: f32, wanted: f32| (heard / wanted - 1.0).abs() < 0.005;
    assert!(near(still, TONE), "{still}");
    assert!(near(up, TONE * 1.1), "{up}");
    assert!(near(down, TONE * 0.9), "{down}");
}

#[test]
fn a_new_shift_glides_over_a_tenth_of_a_second_instead_of_stepping() {
    let mut output = playing(1.0, Some(shifted(1.0)));
    output.render(frames(0.1));
    let position = |output: &Output| output.source_positions()["car-source"].0;
    // The clip advances by the rate over each 10 ms: four windows at 1,
    // then the shift to 1.2 and twenty more.
    let mut rates = Vec::new();
    let mut before = position(&output);
    for window in 0..24 {
        if window == 4 {
            output.motion = Some(shifted(1.2));
            let device = output.device.as_mut().unwrap();
            device.set_motion(output.motion.as_ref());
        }
        output.render(frames(0.01));
        let now = position(&output);
        rates.push(((now - before) / 0.01) as f32);
        before = now;
    }
    eprintln!("rate each 10 ms, 1.0 then 1.2 from the fifth: {rates:.3?}");
    // The first window can read the position the render before left.
    assert!(
        rates[1..4].iter().all(|rate| (rate - 1.0).abs() < 0.01),
        "{rates:?}"
    );
    let after = &rates[4..];
    assert!(after[0] < 1.05, "no step: {rates:?}");
    assert!(
        after.windows(2).all(|pair| pair[1] >= pair[0] - 0.01),
        "it rises without falling back: {rates:?}"
    );
    assert!(
        after[15..].iter().all(|rate| (rate - 1.2).abs() < 0.01),
        "{rates:?}"
    );
}

#[test]
fn no_shift_or_a_shift_of_one_renders_the_same_samples_as_before() {
    let render = |motion: Option<Arc<AudioMotion>>| {
        let mut output = playing(0.5, motion);
        output.render(frames(0.3))
    };
    let plain = render(None);
    let other = render(Some(Arc::new(AudioMotion {
        sources: [(
            "someone-else".to_owned(),
            SourceMotion {
                doppler: 1.5,
                ..SourceMotion::default()
            },
        )]
        .into(),
    })));
    let one = render(Some(shifted(1.0)));
    assert!(plain.iter().any(|sample| *sample != 0.0));
    let same = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits());
    assert!(same(&plain, &other), "a shift for another source");
    assert!(same(&plain, &one), "a shift of 1");
}

/// A game where a car with a looping tone drives along X at `speed` metres
/// a second past a listener at the origin, half a metre to one side, from
/// 40 m away. At tick `jump`, if any, the car jumps 10 m ahead.
pub(super) fn passing_car(
    doppler: f32,
    speed: f32,
    jump: Option<u64>,
) -> rot_scene::component_scene::ComponentScene {
    let scene = serde_json::json!({
        "format": "rot-scene",
        "format_version": rot_scene::component_scene::FORMAT_VERSION,
        "scene": {
            "id": "passing-car",
            "objects": [
                {
                    "id": "listener", "name": "Listener", "enabled": true, "parent": null,
                    "transform": {"translation": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
                    "components": [{"id": "ears", "enabled": true, "type": "audio_listener"}]
                },
                {
                    "id": "car", "name": "Car", "enabled": true, "parent": null,
                    "transform": {"translation": [-40, 0, -0.5], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
                    "components": [
                        {"id": "car-source", "enabled": true, "type": "audio_source", "clip": "tone",
                         "looping": true, "spatial_blend": 1, "max_distance": 1000, "doppler": doppler},
                        {"id": "car-script", "enabled": true, "type": "script", "source_kind": "asset",
                         "binding": {"object_id": "car", "source_id": "drive", "enabled": true, "properties": {}}}
                    ]
                }
            ]
        }
    });
    let mut scene =
        rot_scene::component_scene::ComponentScene::read_json(scene.to_string().as_bytes())
            .expect("scene");
    let jump = jump.map_or(-1, |tick| tick as i64);
    let text = format!(
        "local tick = 0
        return {{
            on_update = function(transform, _, dt, host)
                tick = tick + 1
                local x = transform.translation[1] + {speed} * dt
                if tick == {jump} then x = x + 10 end
                transform.translation[1] = x
                host.self:set_transform(transform)
            end,
        }}"
    );
    let file = rot_scene::component_scene::ScriptFile {
        asset_id: "drive".into(),
        path: "Assets/Drive.lua".into(),
        text,
    };
    scene
        .bake_script_assets([("drive".to_owned(), file)].into())
        .expect("baked");
    scene
}

/// Each tick's rendered stereo for `ticks` ticks of `scene`, fed to an
/// offline output as the player feeds its own, and the car's X each tick.
pub(super) fn render_game(
    scene: &rot_scene::component_scene::ComponentScene,
    ticks: u64,
) -> (Vec<Vec<f32>>, Vec<f32>) {
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    engine.set_sound_durations([("tone".to_owned(), 2.0)].into());
    let mut game = engine.reset_component(scene, 0).unwrap();
    let mut output = Output::offline(BTreeMap::from([("tone".to_owned(), tone())]));
    let per_tick = (OFFLINE_SAMPLE_RATE as f64 * rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64())
        .round() as usize;
    let car = scene.objects.iter().position(|o| o.id == "car").unwrap();
    let (mut rendered, mut x) = (Vec::new(), Vec::new());
    for tick in 0..ticks {
        if tick > 0 {
            engine.step(&mut game).unwrap();
        }
        output.frame(game.draw_frame(), std::time::Instant::now());
        output.set_mixer(game.audio_mixer(), false);
        if let Some(batch) = game.audio_batch() {
            output.consume_frame(batch.commit_revision, &batch.commands, []);
        }
        rendered.push(output.render(per_tick));
        x.push(game.component_transforms().unwrap()[car].translation[0]);
    }
    (rendered, x)
}

#[test]
fn a_passing_car_sounds_higher_coming_and_lower_going_by_the_doppler_ratio() {
    const SPEED: f32 = 20.0;
    let ticks = |seconds: f64| (seconds / rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64()) as usize;
    let heard = |doppler: f32, jump: Option<u64>, from: f64, to: f64| {
        let (rendered, x) = render_game(&passing_car(doppler, SPEED, jump), ticks(4.0) as u64);
        let samples: Vec<f32> = rendered[ticks(from)..ticks(to)].concat();
        (frequency(&samples), x)
    };
    // Coming: from 34 m to 14 m away; going: from 14 m to 34 m past.
    let (coming, x) = heard(1.0, None, 0.3, 1.3);
    let (going, _) = heard(1.0, None, 2.7, 3.7);
    let (still, _) = heard(0.0, None, 0.3, 1.3);
    eprintln!(
        "car at {SPEED} m/s, x {:.1} -> {:.1}: coming {coming:.2} Hz, going {going:.2} Hz, Doppler 0 {still:.2} Hz",
        x[0],
        x[x.len() - 1]
    );
    let c = rot_scene::component_audio::SPEED_OF_SOUND;
    // The car is half a metre off the line, so along it it closes at
    // nearly its full speed: under 0.1% less at 14 m.
    let near = |heard: f32, wanted: f32| (heard / wanted - 1.0).abs() < 0.01;
    assert!(near(coming, TONE * c / (c - SPEED)), "{coming}");
    assert!(near(going, TONE * c / (c + SPEED)), "{going}");
    assert!(near(still, TONE), "{still}");
    // Doppler 2 doubles the speeds.
    let (doubled, _) = heard(2.0, None, 0.3, 1.3);
    assert!(near(doubled, TONE * c / (c - 2.0 * SPEED)), "{doubled}");

    // A jump of 10 m in one tick is a teleport, not 600 m/s: the shift
    // stays where it was through the jump.
    let jump = ticks(1.0) as u64;
    let (around, x) = heard(1.0, Some(jump), 0.9, 1.15);
    eprintln!(
        "jump at tick {jump}: x {:.1} -> {:.1}; {around:.2} Hz across it",
        x[jump as usize - 1],
        x[jump as usize]
    );
    assert!(x[jump as usize] - x[jump as usize - 1] > 9.0);
    assert!(near(around, TONE * c / (c - SPEED)), "{around}");
}
