//! A source started part way into its clip, as a Timeline sound clip starts
//! it, rendered on an offline Output: nothing opens an output device.
use super::*;
use crate::audio::{Output, OFFLINE_SAMPLE_RATE};
use rot_scene::component_audio::{AudioCommand, Emitter, SourceAction, SourceFade};

/// Two seconds whose every sample is a tenth of its time, so a rendered
/// sample tells the position it was read from.
fn ramp() -> Arc<ResolvedSound> {
    Arc::new(ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: (0..16_000)
            .map(|frame| [frame as f32 / 8_000.0 * 0.1; 2])
            .collect(),
    })))
}

/// The mean left sample over `seconds` after skipping `skip` seconds, from
/// a source started `position` seconds into the ramp.
fn heard_from(position: f32, skip: f32, seconds: f32) -> f32 {
    let mut output = Output::offline(BTreeMap::from([("ramp".to_owned(), ramp())]));
    output.frame = Some(Arc::new(AudioFrame {
        listener: None,
        zones: Vec::new(),
        emitters: [(
            "chime-source".to_owned(),
            Emitter {
                position: [0.0; 3],
                source: Arc::new(AudioSource {
                    clip: Some("ramp".into()),
                    ..AudioSource::default()
                }),
            },
        )]
        .into(),
    }));
    output.set_mixer(&Arc::new(AudioMixerState::default()), false);
    output.consume_frame(
        1,
        &[AudioCommand {
            source_id: "chime-source".into(),
            action: SourceAction::Fade(SourceFade {
                level: 1.0,
                seconds: 0.0,
                equal_power: false,
                start: Some(Variation::NONE),
                position,
            }),
        }],
        [],
    );
    let frames = |seconds: f32| (OFFLINE_SAMPLE_RATE as f32 * seconds) as usize;
    output.render(frames(skip));
    let samples = output.render(frames(seconds));
    let left: Vec<f32> = samples.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    left.iter().sum::<f32>() / left.len() as f32
}

#[test]
fn a_start_position_plays_the_clip_from_that_point() {
    // After the short start ramp, a tenth of a second is heard: the mean of
    // the ramp over it tells where in the clip it was read.
    let from_start = heard_from(0.0, 0.05, 0.1);
    let from_one = heard_from(1.0, 0.05, 0.1);
    let expected = |position: f32| 0.1 * (position + 0.05 + 0.05);
    eprintln!(
        "from 0: {from_start:.5} (expected {:.5}); from 1 s: {from_one:.5} (expected {:.5})",
        expected(0.0),
        expected(1.0)
    );
    assert!((from_start - expected(0.0)).abs() < 0.002, "{from_start}");
    assert!((from_one - expected(1.0)).abs() < 0.002, "{from_one}");
}
