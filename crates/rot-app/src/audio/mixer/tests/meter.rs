//! The Audio Mixer pane's peak meters and its Mute and Solo, on an offline
//! Output: what each bus reads, and what is heard.
use super::*;
use crate::audio::{offline::Sink, BusMonitor, Output, OFFLINE_SAMPLE_RATE};
use rot_scene::component_audio::{AudioCommand, Emitter, SourceAction};

/// Two seconds of a 0.2 tone, on both channels or on one.
fn tone(channels: [bool; 2]) -> Arc<ResolvedSound> {
    Arc::new(ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: (0..16_000)
            .map(|frame| {
                let sample = (frame as f32 * 0.172).sin() * 0.2;
                channels.map(|on| if on { sample } else { 0.0 })
            })
            .collect(),
    })))
}

fn listen(output: &mut Output, seconds: f32) -> [f32; 2] {
    energy(&output.render((OFFLINE_SAMPLE_RATE as f32 * seconds) as usize))
}

/// An offline output with SFX at `sfx_volume` and a looping source on
/// Music ready to play.
fn output(sfx_volume: f32) -> (Output, Arc<AudioMixerState>) {
    let sounds = BTreeMap::from([
        ("left".to_owned(), tone([true, false])),
        ("right".to_owned(), tone([false, true])),
    ]);
    let mut mixer = AudioMixerState::default();
    mixer
        .settings
        .buses
        .iter_mut()
        .find(|bus| bus.id == SFX_BUS)
        .unwrap()
        .volume = sfx_volume;
    let mixer = Arc::new(mixer);
    let mut output = Output::offline(sounds);
    output.frame = Some(Arc::new(AudioFrame {
        listener: None,
        zones: Vec::new(),
        emitters: [(
            "music-source".to_owned(),
            Emitter {
                position: [0.0; 3],
                source: Arc::new(AudioSource {
                    clip: Some("right".into()),
                    bus: MUSIC_BUS.into(),
                    looping: true,
                    ..AudioSource::default()
                }),
            },
        )]
        .into(),
    }));
    output.set_mixer(&mixer, false);
    (output, mixer)
}

fn peak(peaks: &BTreeMap<String, f32>, bus: &str) -> f32 {
    peaks.get(bus).copied().unwrap_or(0.0)
}

#[test]
fn a_bus_meter_reads_its_peak_once_and_master_reads_the_mix() {
    let (mut output, mixer) = output(0.5);
    assert!(output.peaks().is_empty(), "no device yet");
    // SFX on the left channel.
    output.consume(1, [("left", 1.0)]);
    listen(&mut output, 0.25);
    let peaks = output.peaks();
    // A 0.2 tone on SFX at volume 0.5 peaks at 0.1 on SFX and on Master.
    assert!((peak(&peaks, SFX_BUS) - 0.1).abs() < 0.005, "{peaks:?}");
    assert!((peak(&peaks, MASTER_BUS) - 0.1).abs() < 0.005, "{peaks:?}");
    assert_eq!(peak(&peaks, MUSIC_BUS), 0.0, "{peaks:?}");
    // Read again with no new sound, every meter is back to 0.
    let again = output.peaks();
    assert!(again.values().all(|peak| *peak == 0.0), "{again:?}");

    // Music plays too, on the right channel at full volume: Music reads 0.2
    // and Master its louder channel.
    output.consume_frame(
        2,
        &[AudioCommand {
            source_id: "music-source".into(),
            action: SourceAction::Play,
        }],
        [],
    );
    listen(&mut output, 0.25);
    let peaks = output.peaks();
    assert!((peak(&peaks, MUSIC_BUS) - 0.2).abs() < 0.01, "{peaks:?}");
    assert!((peak(&peaks, SFX_BUS) - 0.1).abs() < 0.005, "{peaks:?}");
    assert!((peak(&peaks, MASTER_BUS) - 0.2).abs() < 0.01, "{peaks:?}");

    // Mute Audio silences the output; Master's meter is before it.
    output.set_muted(true);
    listen(&mut output, 0.1);
    output.peaks();
    let samples = output.render(OFFLINE_SAMPLE_RATE as usize / 4);
    assert!(samples.iter().all(|sample| *sample == 0.0));
    assert!((peak(&output.peaks(), MASTER_BUS) - 0.2).abs() < 0.01);
    output.set_muted(false);

    // A paused bus is skipped by the mixer, so its meter reads 0, not the
    // level it had.
    output.set_mixer(&mixer, true);
    listen(&mut output, 0.1);
    output.peaks();
    listen(&mut output, 0.1);
    let paused = output.peaks();
    assert_eq!(peak(&paused, SFX_BUS), 0.0, "{paused:?}");
    assert_eq!(peak(&paused, MUSIC_BUS), 0.0, "{paused:?}");
}

#[test]
fn solo_and_mute_choose_the_buses_heard_and_leave_the_mix_as_it_was() {
    let play = |monitor: &BusMonitor| {
        let (mut output, mixer) = output(1.0);
        output.set_monitor(monitor);
        // SFX on the left channel, Music on the right.
        output.consume_frame(
            1,
            &[AudioCommand {
                source_id: "music-source".into(),
                action: SourceAction::Play,
            }],
            [("left", 1.0, None, None)],
        );
        let heard = listen(&mut output, 0.25);
        (output, mixer, heard)
    };
    let set = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect();
    let (mut plain, mixer, both) = play(&BusMonitor::default());
    assert!(both.iter().all(|energy| *energy > 1.0), "{both:?}");

    // Solo SFX: Music is silent and SFX plays as loud as before.
    let solo = BusMonitor {
        soloed: set(&[SFX_BUS]),
        ..BusMonitor::default()
    };
    let (mut soloed, _, heard) = play(&solo);
    assert!(heard[1] == 0.0, "Music under a Solo on SFX: {heard:?}");
    assert!(
        (heard[0] / both[0] - 1.0).abs() < 0.01,
        "{heard:?} {both:?}"
    );
    // Music's meter reads the silence it plays.
    assert_eq!(peak(&soloed.peaks(), MUSIC_BUS), 0.0);

    // Mute SFX: SFX is silent and Music is not.
    let mute = BusMonitor {
        muted: set(&[SFX_BUS]),
        ..BusMonitor::default()
    };
    let (_, _, heard) = play(&mute);
    assert!(heard[0] == 0.0 && heard[1] > 1.0, "{heard:?}");
    // Muted and soloed together: muted wins.
    let (_, _, heard) = play(&BusMonitor {
        muted: set(&[SFX_BUS]),
        soloed: set(&[SFX_BUS]),
    });
    assert_eq!(heard, [0.0, 0.0]);

    // Clearing the Solo mid-sound brings Music back after the short ramp.
    soloed.set_monitor(&BusMonitor::default());
    listen(&mut soloed, 0.1);
    let back = listen(&mut soloed, 0.25);
    listen(&mut plain, 0.1);
    let reference = listen(&mut plain, 0.25);
    for (back, reference) in back.into_iter().zip(reference) {
        assert!((back / reference - 1.0).abs() < 0.05, "{back} {reference}");
    }

    // Neither changes the mix a build plays: volumes, the levels reached
    // and what scripts read are the same as with no Solo or Mute, and a
    // new output hears every bus.
    let levels = |output: &Output| {
        let Some(Sink::Offline(device)) = &output.device else {
            panic!("no offline device");
        };
        let mut levels: Vec<_> = device
            .buses
            .iter()
            .map(|(id, bus)| (id.clone(), bus.volume.gain.reached()))
            .collect();
        levels.push((MASTER_BUS.into(), device.master.gain.reached()));
        levels
    };
    let (muted, _, _) = play(&mute);
    assert_eq!(levels(&muted), levels(&plain));
    assert!(Arc::ptr_eq(&plain.mix_snapshot().mixer, &mixer));
    assert_eq!(
        Output::offline(BTreeMap::new()).monitor,
        BusMonitor::default()
    );
    let mut rebuilt = muted;
    rebuilt.reset(BTreeMap::new());
    assert_eq!(rebuilt.monitor, mute, "Mute survives the per-run rebuild");
}
