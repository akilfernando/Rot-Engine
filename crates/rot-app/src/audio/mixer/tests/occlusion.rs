//! A source muffled by a wall, rendered on an offline Output: nothing opens
//! an output device and nothing is heard. A high tone and a low tone are
//! rendered apart, so each one's energy says how much of it got through.
use super::motion::frequency;
use super::*;
use crate::audio::{Output, OFFLINE_SAMPLE_RATE};
use rot_scene::component_audio::{AudioCommand, AudioMotion, Emitter, SourceAction, SourceMotion};

const LOW: f32 = 200.0;
const HIGH: f32 = 5_000.0;

/// Two seconds of a sine at `hz`, looped by the source.
fn sine(hz: f32) -> Arc<ResolvedSound> {
    let rate = OFFLINE_SAMPLE_RATE as f32;
    Arc::new(ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: OFFLINE_SAMPLE_RATE,
        frames: (0..OFFLINE_SAMPLE_RATE as usize * 2)
            .map(|frame| [(std::f32::consts::TAU * hz * frame as f32 / rate).sin() * 0.2; 2])
            .collect(),
    })))
}

fn frames(seconds: f32) -> usize {
    (OFFLINE_SAMPLE_RATE as f32 * seconds) as usize
}

fn energy(samples: &[f32]) -> f32 {
    samples.iter().map(|sample| sample * sample).sum()
}

const LISTENER: AudioPose = AudioPose {
    position: [0.0; 3],
    forward: [0.0, 0.0, -1.0],
    up: [0.0, 1.0, 0.0],
};

fn frame(blend: f32, occlusion: f32) -> Arc<AudioFrame> {
    Arc::new(AudioFrame {
        listener: Some(LISTENER),
        zones: Vec::new(),
        emitters: [(
            "radio-source".to_owned(),
            Emitter {
                position: [0.0, 0.0, -1.0],
                source: Arc::new(AudioSource {
                    clip: Some("tone".into()),
                    looping: true,
                    spatial_blend: blend,
                    occlusion,
                    ..AudioSource::default()
                }),
            },
        )]
        .into(),
    })
}

fn muffled(occlusion: f32) -> Arc<AudioMotion> {
    Arc::new(AudioMotion {
        sources: [(
            "radio-source".to_owned(),
            SourceMotion {
                occlusion,
                occludable: true,
                ..SourceMotion::default()
            },
        )]
        .into(),
    })
}

/// An offline output playing `tone` from a source with Occlusion 1 and
/// `blend`, `motion` in force from its start.
fn playing(tone: f32, blend: f32, motion: Option<Arc<AudioMotion>>) -> Output {
    let mut output = Output::offline(BTreeMap::from([("tone".to_owned(), sine(tone))]));
    output.frame = Some(frame(blend, 1.0));
    output.listener = Some(LISTENER);
    output.motion = motion;
    output.set_mixer(&Arc::new(AudioMixerState::default()), false);
    output.consume_frame(
        1,
        &[AudioCommand {
            source_id: "radio-source".into(),
            action: SourceAction::Play,
        }],
        [],
    );
    output
}

/// The energy of half a second of `tone`, after a tenth of a second.
fn heard(tone: f32, blend: f32, occlusion: f32) -> f32 {
    let mut output = playing(tone, blend, Some(muffled(occlusion)));
    output.render(frames(0.1));
    energy(&output.render(frames(0.5)))
}

#[test]
fn a_blocked_source_is_quieter_and_duller_on_its_spatial_share_only() {
    let share = |tone: f32, blend: f32| heard(tone, blend, 1.0) / heard(tone, blend, 0.0);
    let (low, high) = (share(LOW, 1.0), share(HIGH, 1.0));
    let (low_half, high_half) = (share(LOW, 0.5), share(HIGH, 0.5));
    eprintln!(
        "blocked / clear energy, Spatial Blend 1: {LOW} Hz {low:.4}, {HIGH} Hz {high:.5}; \
         Spatial Blend 0.5: {low_half:.4}, {high_half:.4}"
    );
    // Fully blocked: 12 dB down (energy x 0.063) with the low tone under
    // the 500 Hz cutoff, and the high tone far below that.
    assert!((0.04..0.08).contains(&low), "{low}");
    assert!(high < low * 0.05, "{high} against {low}");
    // At Spatial Blend 0.5 the 2D half is not filtered: both tones keep
    // at least that half's energy, a quarter of the whole.
    assert!(low_half > 0.2 && high_half > 0.2, "{low_half} {high_half}");
    assert!(high_half < low_half, "{high_half} {low_half}");
    // Blocking changes the level, not the pitch.
    let mut output = playing(LOW, 1.0, Some(muffled(1.0)));
    output.render(frames(0.1));
    let pitch = frequency(&output.render(frames(0.5)));
    assert!((pitch / LOW - 1.0).abs() < 0.01, "{pitch}");
}

#[test]
fn muffling_eases_in_and_out_over_a_fraction_of_a_second() {
    let mut output = playing(HIGH, 1.0, Some(muffled(0.0)));
    output.render(frames(0.1));
    let window = || frames(0.02);
    let mut levels = Vec::new();
    for step in 0..40 {
        if step == 2 || step == 22 {
            output.motion = Some(muffled(if step == 2 { 1.0 } else { 0.0 }));
            output
                .device
                .as_mut()
                .unwrap()
                .set_motion(output.motion.as_ref());
        }
        levels.push(energy(&output.render(window())));
    }
    let clear = levels[1];
    let relative: Vec<f32> = levels.iter().map(|level| level / clear).collect();
    eprintln!("high tone each 20 ms, blocked at 40 ms, clear at 440 ms: {relative:.3?}");
    // In: it falls over several windows, not at once, and settles low.
    assert!(relative[2] > 0.3, "no step down: {relative:?}");
    assert!(
        relative[2..12]
            .windows(2)
            .all(|pair| pair[1] <= pair[0] * 1.05),
        "{relative:?}"
    );
    assert!(
        relative[14..22].iter().all(|level| *level < 0.05),
        "{relative:?}"
    );
    // Out: it rises back over several windows to where it was.
    assert!(relative[22] < 0.5, "no step up: {relative:?}");
    assert!(
        relative[34..]
            .iter()
            .all(|level| (level - 1.0).abs() < 0.05),
        "{relative:?}"
    );
}

#[test]
fn a_source_without_occlusion_gets_no_filter_and_sounds_as_before() {
    let start = |occlusion: f32, motion: Option<Arc<AudioMotion>>| {
        let mut output = Output::offline(BTreeMap::from([("tone".to_owned(), sine(HIGH))]));
        output.frame = Some(frame(1.0, occlusion));
        output.listener = Some(LISTENER);
        output.motion = motion;
        output.set_mixer(&Arc::new(AudioMixerState::default()), false);
        output.consume_frame(
            1,
            &[AudioCommand {
                source_id: "radio-source".into(),
                action: SourceAction::Play,
            }],
            [],
        );
        output
    };
    let filters = |output: &Output| {
        let crate::audio::offline::Sink::Offline(device) = output.device.as_ref().unwrap() else {
            unreachable!("an offline output")
        };
        let voices = &device.voices;
        assert_eq!(voices.len(), 1);
        (voices[0].spatial.is_some(), voices[0].filter.is_some())
    };
    // Occlusion 0, with no table or one that leaves it unmuffled: the
    // spatial track is built as before, with no effect, and renders the
    // same samples.
    let plain = Arc::new(AudioMotion {
        sources: [("radio-source".to_owned(), SourceMotion::default())].into(),
    });
    let mut before = start(0.0, None);
    let mut after = start(0.0, Some(plain));
    assert_eq!(filters(&before), (true, false));
    assert_eq!(filters(&after), (true, false));
    assert_eq!(before.render(frames(0.3)), after.render(frames(0.3)));
    // An Occlusion gives the spatial path its filter.
    assert_eq!(filters(&start(1.0, Some(muffled(0.0)))), (true, true));
}
