//! A bus ducking under another through the device's own tracks, rendered
//! offline at 8 kHz.
use super::*;
use rot_scene::audio_mixer::{AudioBus, BusDuck};

/// `seconds` of a tone of `period` samples at `amplitude` on `channel`.
fn tone_on(channel: usize, period: usize, amplitude: f32, seconds: f32) -> ResolvedSound {
    ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: (0..(seconds * 8_000.0) as usize)
            .map(|frame| {
                let mut stereo = [0.0; 2];
                stereo[channel] = (std::f32::consts::TAU * (frame % period) as f32 / period as f32)
                    .sin()
                    * amplitude;
                stereo
            })
            .collect(),
    }))
}

/// Default buses and Voice, with Music ducking under Voice by 12 dB.
fn ducked_mixer(listen_to: &str) -> Arc<AudioMixerState> {
    let mut mixer = AudioMixerState::default();
    mixer.settings.buses.push(AudioBus::new("voice", "Voice"));
    mixer.settings.buses[1].duck = Some(BusDuck {
        listen_to: listen_to.into(),
        threshold_db: -30.0,
        amount_db: 12.0,
        attack_ms: 50.0,
        release_ms: 300.0,
    });
    Arc::new(mixer)
}

/// The left channel's peak, in dB, over the next `frames` frames.
fn peak_db(device: &mut Device<RecordingBackend>, frames: usize) -> f32 {
    let mut samples = vec![0.0; frames * 2];
    device.manager.backend_mut().record(&mut samples);
    let peak = samples
        .as_chunks::<2>()
        .0
        .iter()
        .fold(0.0_f32, |peak, frame| peak.max(frame[0].abs()));
    20.0 * peak.log10()
}

/// Music on the left for four seconds; a voice line on the right from 0.5
/// to 1.5 seconds. The left channel's peak before the line, late in it and
/// after it, and the largest drop the pane reads.
fn music_under_a_voice(mixer: &Arc<AudioMixerState>) -> ([f32; 3], BTreeMap<String, f32>) {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    device.set_mixer(mixer, false, false);
    device.play(
        "music",
        &tone_on(0, 8, 0.2, 4.0),
        request(MUSIC_BUS, Some("music"), Route::Flat(None)),
    );
    peak_db(&mut device, 2_000);
    let before = peak_db(&mut device, 2_000);
    device.play(
        "voice",
        &tone_on(1, 20, 0.5, 1.0),
        request("voice", None, Route::Flat(None)),
    );
    // The attack is 50 ms, 400 frames; a block or two of listening on top.
    peak_db(&mut device, 800);
    device.ducks();
    let during = peak_db(&mut device, 6_000);
    let held = device.ducks();
    // The line ends 1 s after it began; then the 300 ms release, 2,400
    // frames, with a block or two on top.
    peak_db(&mut device, 1_200 + 2_800);
    let after = peak_db(&mut device, 2_000);
    ([before, during, after], held)
}

#[test]
fn music_drops_by_the_duck_amount_while_a_voice_plays_and_comes_back() {
    let ([before, during, after], held) = music_under_a_voice(&ducked_mixer("voice"));
    eprintln!("duck: music {before:.2} dB, {during:.2} dB under the voice, {after:.2} dB after; held {held:?}");
    assert!((before - during - 12.0).abs() < 0.2, "{before} -> {during}");
    assert!((after - before).abs() < 0.01, "{before} -> {after}");
    assert!((held["music"] - 12.0).abs() < 0.1, "{held:?}");
    assert!(!held.contains_key("voice"), "Voice has no Duck: {held:?}");

    // Without the Duck, the music is level throughout.
    let ([before, during, after], held) = music_under_a_voice(&Arc::new({
        let mut mixer = (*ducked_mixer("voice")).clone();
        mixer.settings.buses[1].duck = None;
        mixer
    }));
    assert!((before - during).abs() < 0.01 && (before - after).abs() < 0.01);
    assert!(held.is_empty(), "{held:?}");
}

#[test]
fn a_duck_under_a_bus_the_mixer_does_not_have_leaves_the_music_alone() {
    // Validation refuses this; a mixer that skipped it still plays.
    let ([before, during, _], held) = music_under_a_voice(&ducked_mixer("gone"));
    assert!((before - during).abs() < 0.01, "{before} -> {during}");
    assert_eq!(held.get("music"), Some(&0.0));
}

#[test]
fn soloing_another_bus_in_the_editor_does_not_change_what_ducks() {
    // Mute and Solo come after the level the Duck listens to, as a built
    // game, which has neither, would hear it.
    let mixer = ducked_mixer("voice");
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    device.set_mixer(&mixer, false, false);
    device.set_monitor(&crate::audio::BusMonitor {
        soloed: [MUSIC_BUS.to_owned()].into(),
        ..Default::default()
    });
    device.play(
        "music",
        &tone_on(0, 8, 0.2, 4.0),
        request(MUSIC_BUS, Some("music"), Route::Flat(None)),
    );
    peak_db(&mut device, 2_000);
    let before = peak_db(&mut device, 2_000);
    device.play(
        "voice",
        &tone_on(1, 20, 0.5, 1.0),
        request("voice", None, Route::Flat(None)),
    );
    peak_db(&mut device, 800);
    let during = peak_db(&mut device, 4_000);
    assert!((before - during - 12.0).abs() < 0.2, "{before} -> {during}");
}
