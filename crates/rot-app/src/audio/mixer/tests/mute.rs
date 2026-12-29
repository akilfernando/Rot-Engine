//! Mute Audio on an offline Output: silence while muted, sound after, and the
//! mixer left as it was.
use super::*;
use crate::audio::{offline::Sink, Output, OFFLINE_SAMPLE_RATE};

/// Two seconds of tone, long enough to mute and unmute in the middle.
fn tone() -> Arc<ResolvedSound> {
    Arc::new(ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: (0..16_000)
            .map(|frame| [(frame as f32 * 0.172).sin() * 0.2; 2])
            .collect(),
    })))
}

/// Peak and energy of the next `seconds` the output plays.
fn listen(output: &mut Output, seconds: f32) -> (f32, f32) {
    let samples = output.render((OFFLINE_SAMPLE_RATE as f32 * seconds) as usize);
    let peak = samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
    let [left, right] = energy(&samples);
    (peak, left + right)
}

/// The levels the mixer reached, which Mute Audio must not touch: Master
/// and the SFX bus the cue plays on.
fn levels(output: &Output) -> (f32, Option<f32>) {
    let Some(Sink::Offline(device)) = &output.device else {
        panic!("the output opened no offline device");
    };
    (
        device.master.gain.reached(),
        device
            .buses
            .get(SFX_BUS)
            .map(|bus| bus.volume.gain.reached()),
    )
}

#[test]
fn mute_silences_an_offline_output_and_leaves_the_mixer_as_it_was() {
    let sounds = BTreeMap::from([("tone".to_owned(), tone())]);
    let mut mixer = AudioMixerState::default();
    mixer.settings.buses[0].volume = 0.8;
    let mixer = Arc::new(mixer);

    // Unmuted, as a reference.
    let mut plain = Output::offline(sounds.clone());
    plain.set_mixer(&mixer, false);
    plain.consume(1, [("tone", 1.0)]);
    let (_, heard) = listen(&mut plain, 0.25);
    assert!(heard > 1.0, "the unmuted tone is silent: {heard}");

    // Muted before the first voice: the device opens muted, so not one
    // sample is heard, yet the voice plays.
    let mut output = Output::offline(sounds.clone());
    output.set_muted(true);
    output.set_mixer(&mixer, false);
    output.consume(1, [("tone", 1.0)]);
    assert_eq!(output.status(), OutputStatus::Ready);
    let (peak, _) = listen(&mut output, 0.25);
    assert_eq!(peak, 0.0, "a muted output played sound");
    assert_eq!(levels(&output), levels(&plain));
    let Some(Sink::Offline(device)) = &output.device else {
        unreachable!()
    };
    assert!(device.has_active_voice(), "muting stopped the voice");
    assert!(Arc::ptr_eq(&output.mix_snapshot().mixer, &mixer));

    // Unmuted in the middle of the sound, it is heard from where it is
    // after the short ramp, as loud as the reference.
    output.set_muted(false);
    let _ = listen(&mut output, 0.1);
    let (_, after) = listen(&mut output, 0.25);
    let _ = listen(&mut plain, 0.1);
    let (_, reference) = listen(&mut plain, 0.25);
    assert!(
        (after - reference).abs() <= reference * 0.05,
        "unmuted {after} against {reference}"
    );
    assert_eq!(levels(&output), levels(&plain));

    // Muted again mid-sound: silent after the ramp, the voice still playing.
    output.set_muted(true);
    let _ = listen(&mut output, 0.1);
    let (peak, _) = listen(&mut output, 0.25);
    assert_eq!(peak, 0.0, "muting mid-sound left sound");
    assert_eq!(levels(&output), levels(&plain));

    // Mute survives the per-run rebuild and applies when the device opens.
    output.reset(sounds);
    assert!(output.muted());
    output.set_mixer(&mixer, false);
    output.consume(1, [("tone", 1.0)]);
    let (peak, _) = listen(&mut output, 0.25);
    assert_eq!(peak, 0.0, "a rebuilt output forgot Mute Audio");
}
