//! Rendered bus fades, read back from the offline renderer.
use super::*;
use rot_scene::audio_mixer::BusFade;

fn level_clip() -> ResolvedSound {
    ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: vec![[0.5, 0.5]; 8_000].into(),
    }))
}

fn levels(device: &mut Device<RecordingBackend>, frames: usize) -> Vec<f32> {
    let mut samples = vec![0.0; frames * 2];
    device.manager.backend_mut().record(&mut samples);
    samples.iter().step_by(2).map(|left| left / 0.5).collect()
}

/// The mixer as `fade_bus` leaves it: the target saved as the volume and
/// the fade beside it.
fn fading(
    bus: &str,
    from: f32,
    to: f32,
    seconds: f32,
    elapsed: f32,
    serial: u64,
) -> Arc<AudioMixerState> {
    let mut mixer = AudioMixerState::default();
    mixer
        .settings
        .buses
        .iter_mut()
        .find(|entry| entry.id == bus)
        .unwrap()
        .volume = to;
    mixer.fades.insert(
        bus.into(),
        BusFade {
            from,
            seconds,
            elapsed,
            serial,
        },
    );
    mixer.fade_serial = serial;
    Arc::new(mixer)
}

#[test]
fn a_bus_fade_ramps_every_sample_from_the_level_reached() {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    device.set_mixer(&Arc::new(AudioMixerState::default()), false, false);
    assert_eq!(
        device.play(
            "music",
            &level_clip(),
            request(MUSIC_BUS, Some("music"), Route::Flat(None))
        ),
        OutputStatus::Ready
    );
    levels(&mut device, 800);
    device.set_mixer(&fading(MUSIC_BUS, 1.0, 0.0, 1.0, 0.0, 1), false, false);
    let down = levels(&mut device, 4_000);
    let half = *down.last().unwrap();
    let step = down
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max);
    eprintln!("bus fade: level after 0.5 s {half:.4}, largest step {step:.6}");
    assert!((half - 0.5).abs() < 0.02, "{half}");
    assert!(step <= 1.0 / 8_000.0 + 1e-5, "{step}");
    // A new fade starts where this one got to.
    device.set_mixer(&fading(MUSIC_BUS, half, 1.0, 0.5, 0.0, 2), false, false);
    let up = levels(&mut device, 4_400);
    assert!((up[0] - half).abs() <= 2.0 / 4_000.0, "{} {half}", up[0]);
    assert_eq!(*up.last().unwrap(), 1.0);
}

#[test]
fn a_bus_track_made_during_a_fade_starts_at_the_level_reached() {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    // Half way through a one-second fade from 1 to 0 when the first sound
    // on the bus starts.
    device.set_mixer(&fading(MUSIC_BUS, 1.0, 0.0, 1.0, 0.5, 1), false, false);
    assert_eq!(
        device.play(
            "music",
            &level_clip(),
            request(MUSIC_BUS, Some("music"), Route::Flat(None))
        ),
        OutputStatus::Ready
    );
    let heard = levels(&mut device, 4_400);
    eprintln!(
        "late bus: starts {:.4}, ends {:.4}",
        heard[200], heard[4_399]
    );
    assert!((heard[200] - 0.5).abs() < 0.03, "{}", heard[200]);
    assert_eq!(heard[4_399], 0.0);
}

#[test]
fn a_master_fade_holds_while_the_host_pauses() {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    device.set_mixer(&fading(MASTER_BUS, 1.0, 0.0, 1.0, 0.0, 1), false, false);
    assert_eq!(
        device.play(
            "ui",
            &level_clip(),
            request(UI_BUS, Some("ui"), Route::Flat(None))
        ),
        OutputStatus::Ready
    );
    let before = *levels(&mut device, 2_000).last().unwrap();
    let mixer = Arc::clone(&device.mixer);
    device.set_mixer(&mixer, true, false);
    levels(&mut device, 4_000);
    device.set_mixer(&mixer, false, false);
    // 0.05 s after the hold: the fade has gone on 0.05 s from where it was.
    let after = *levels(&mut device, 400).last().unwrap();
    eprintln!("master: {before:.4} before the hold, {after:.4} 0.05 s after");
    assert!((before - 0.75).abs() < 0.03, "{before}");
    assert!((after - (before - 0.05)).abs() < 0.03, "{before} {after}");
}
