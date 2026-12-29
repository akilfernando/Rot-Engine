//! A bus's equaliser, compressor and reverb and echo tuning, rendered
//! offline at 8 kHz and read back sample by sample.
use super::*;
use kira::info::MockInfoBuilder;
use rot_scene::audio_mixer::{AudioBus, BusCompressor, BusEq};

const RATE: f32 = 8_000.0;

/// Two seconds of a tone with a whole number of samples to a cycle, at
/// `amplitude`, on one channel.
fn tone(channel: usize, period: usize, amplitude: f32) -> ResolvedSound {
    ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: (0..16_000)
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

/// A burst of `frames` frames of a tone, then silence.
fn burst(period: usize, frames: usize) -> ResolvedSound {
    ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: (0..frames)
            .map(|frame| {
                let sample =
                    (std::f32::consts::TAU * (frame % period) as f32 / period as f32).sin() * 0.3;
                [sample, 0.0]
            })
            .collect(),
    }))
}

fn mixer_with(change: impl FnOnce(&mut AudioBus)) -> Arc<AudioMixerState> {
    mixer_on(MUSIC_BUS, change)
}

fn mixer_on(bus: &str, change: impl FnOnce(&mut AudioBus)) -> Arc<AudioMixerState> {
    let mut mixer = AudioMixerState::default();
    change(
        mixer
            .settings
            .buses
            .iter_mut()
            .find(|entry| entry.id == bus)
            .unwrap(),
    );
    mixer.settings.validate().unwrap();
    Arc::new(mixer)
}

fn render(device: &mut Device<RecordingBackend>, frames: usize) -> Vec<[f32; 2]> {
    let mut samples = vec![0.0; frames * 2];
    device.manager.backend_mut().record(&mut samples);
    samples.as_chunks::<2>().0.to_vec()
}

fn frame_energy(frames: &[[f32; 2]]) -> [f32; 2] {
    frames.iter().fold([0.0; 2], |sum, frame| {
        [sum[0] + frame[0].powi(2), sum[1] + frame[1].powi(2)]
    })
}

fn db_ratio(after: f32, before: f32) -> f32 {
    10.0 * (after / before).log10()
}

/// The energy of a tone of `period` on Music (left) and the same tone on UI
/// (right), after the effects settle, with Music set up by `mixer`.
fn tones(period: usize, mixer: &Arc<AudioMixerState>) -> [f32; 2] {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    device.set_mixer(mixer, false, false);
    for (id, channel, bus) in [("music", 0, MUSIC_BUS), ("ui", 1, UI_BUS)] {
        assert_eq!(
            device.play(
                id,
                &tone(channel, period, 0.1),
                request(bus, Some(id), Route::Flat(None))
            ),
            OutputStatus::Ready
        );
    }
    render(&mut device, 2_000);
    frame_energy(&render(&mut device, 4_000))
}

#[test]
fn a_bus_equaliser_shapes_low_middle_and_high_tones_on_that_bus_only() {
    // At 8 kHz an 80-sample period is 100 Hz, 11 samples is 727 Hz and 3
    // samples is 2,667 Hz.
    let (low, middle, high) = (80, 11, 3);
    let flat = Arc::new(AudioMixerState::default());
    let open = [low, middle, high].map(|period| tones(period, &flat));
    let with = |eq: BusEq| {
        let mixer = mixer_with(|bus| bus.eq = Some(eq));
        [low, middle, high].map(|period| tones(period, &mixer))
    };
    let change = |shaped: [[f32; 2]; 3]| -> [[f32; 2]; 3] {
        std::array::from_fn(|tone| {
            std::array::from_fn(|channel| db_ratio(shaped[tone][channel], open[tone][channel]))
        })
    };

    // A low shelf cut lowers the low tone and leaves the high one.
    let shelf_cut = change(with(BusEq {
        low_hz: 300.0,
        low_db: -12.0,
        ..BusEq::default()
    }));
    eprintln!("low shelf -12 dB at 300 Hz: {shelf_cut:?}");
    assert!(shelf_cut[0][0] < -9.0, "{shelf_cut:?}");
    assert!(shelf_cut[2][0].abs() < 1.0, "{shelf_cut:?}");

    // A high shelf boost raises the high tone and leaves the low one.
    let shelf_boost = change(with(BusEq {
        high_hz: 1_500.0,
        high_db: 12.0,
        ..BusEq::default()
    }));
    eprintln!("high shelf +12 dB at 1500 Hz: {shelf_boost:?}");
    assert!(shelf_boost[2][0] > 9.0, "{shelf_boost:?}");
    assert!(shelf_boost[0][0].abs() < 1.0, "{shelf_boost:?}");

    // A half-octave bell on the middle tone moves only that tone.
    let bell = change(with(BusEq {
        mid_hz: 8_000.0 / 11.0,
        mid_db: 12.0,
        mid_octaves: 0.5,
        ..BusEq::default()
    }));
    eprintln!("bell +12 dB, half an octave at 727 Hz: {bell:?}");
    assert!(bell[1][0] > 10.0, "{bell:?}");
    assert!(bell[0][0].abs() < 1.0 && bell[2][0].abs() < 1.0, "{bell:?}");

    // UI, beside it, is untouched by any of them.
    for shaped in [shelf_cut, shelf_boost, bell] {
        for tone in shaped {
            assert!(tone[1].abs() < 0.1, "{shaped:?}");
        }
    }
}

#[test]
fn a_bus_equaliser_at_zero_decibels_renders_the_same_samples_as_none() {
    let render_with = |mixer: Arc<AudioMixerState>| {
        let mut device = Device::<RecordingBackend>::recording().unwrap();
        device.set_mixer(&mixer, false, false);
        device.play(
            "music",
            &tone(0, 7, 0.2),
            request(MUSIC_BUS, Some("music"), Route::Flat(None)),
        );
        render(&mut device, 4_000)
    };
    let none = render_with(Arc::new(AudioMixerState::default()));
    let flat = render_with(mixer_with(|bus| bus.eq = Some(BusEq::default())));
    assert!(none.iter().any(|frame| frame[0] != 0.0));
    assert_eq!(
        none.iter().map(|f| f.map(f32::to_bits)).collect::<Vec<_>>(),
        flat.iter().map(|f| f.map(f32::to_bits)).collect::<Vec<_>>()
    );
}

/// The peak of a 1,000 Hz tone at `amplitude` on `bus` after a quarter
/// second, in dB, and the reduction read for each bus with a compressor.
fn compressed(
    amplitude: f32,
    bus: &str,
    mixer: &Arc<AudioMixerState>,
) -> (f32, BTreeMap<String, f32>) {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    device.set_mixer(mixer, false, false);
    device.play(
        "tone",
        &tone(0, 8, amplitude),
        request(bus, Some("tone"), Route::Flat(None)),
    );
    render(&mut device, 2_000);
    device.reductions();
    let peak = render(&mut device, 2_000)
        .iter()
        .fold(0.0_f32, |peak, frame| peak.max(frame[0].abs()));
    (20.0 * peak.log10(), device.reductions())
}

#[test]
fn a_bus_compressor_reduces_a_loud_tone_by_its_ratio_and_leaves_a_quiet_one() {
    let settings = BusCompressor {
        threshold_db: -20.0,
        ratio: 4.0,
        attack_ms: 5.0,
        release_ms: 100.0,
        makeup_db: 0.0,
    };
    let on = mixer_with(|bus| bus.compressor = Some(settings));
    let none = Arc::new(AudioMixerState::default());

    // A full-scale tone is 20 dB over: 5 dB over is left after a 4:1 ratio.
    let (loud_in, readings) = compressed(1.0, MUSIC_BUS, &none);
    assert!(
        readings.is_empty(),
        "no compressor, no reading: {readings:?}"
    );
    let (loud_out, readings) = compressed(1.0, MUSIC_BUS, &on);
    let over_in = loud_in - settings.threshold_db;
    let over_out = loud_out - settings.threshold_db;
    eprintln!(
        "compressor 4:1 at -20 dB: in {loud_in:.2} dB, out {loud_out:.2} dB, \
         over {over_in:.2} -> {over_out:.2}, reading {readings:?}"
    );
    assert!(
        (over_out - over_in / settings.ratio).abs() < 1.0,
        "{over_in} -> {over_out}"
    );
    let reading = readings[MUSIC_BUS];
    assert!(
        (reading - (loud_in - loud_out)).abs() < 1.0,
        "the reading is the reduction: {reading} for {loud_in} -> {loud_out}"
    );

    // A tone 6 dB under the threshold is untouched.
    let (quiet_in, _) = compressed(0.05, MUSIC_BUS, &none);
    let (quiet_out, readings) = compressed(0.05, MUSIC_BUS, &on);
    assert!(
        (quiet_out - quiet_in).abs() < 0.01,
        "{quiet_in} {quiet_out}"
    );
    assert_eq!(readings[MUSIC_BUS], 0.0);

    // Makeup gain is added to both.
    let makeup = mixer_with(|bus| {
        bus.compressor = Some(BusCompressor {
            makeup_db: 6.0,
            ..settings
        })
    });
    let (loud_up, _) = compressed(1.0, MUSIC_BUS, &makeup);
    let (quiet_up, _) = compressed(0.05, MUSIC_BUS, &makeup);
    assert!(
        (loud_up - loud_out - 6.0).abs() < 0.1,
        "{loud_out} {loud_up}"
    );
    assert!(
        (quiet_up - quiet_in - 6.0).abs() < 0.1,
        "{quiet_in} {quiet_up}"
    );
}

#[test]
fn a_master_compressor_and_equaliser_act_on_every_bus() {
    let settings = BusCompressor {
        threshold_db: -20.0,
        ratio: 4.0,
        ..BusCompressor::default()
    };
    let master = mixer_on(MASTER_BUS, |bus| {
        bus.compressor = Some(settings);
        bus.eq = Some(BusEq {
            high_hz: 2_000.0,
            high_db: -6.0,
            ..BusEq::default()
        });
    });
    let (plain, _) = compressed(1.0, SFX_BUS, &Arc::new(AudioMixerState::default()));
    let (squeezed, readings) = compressed(1.0, SFX_BUS, &master);
    eprintln!("Master compressor on SFX: {plain:.2} -> {squeezed:.2} dB, {readings:?}");
    assert!(plain - squeezed > 10.0, "{plain} {squeezed}");
    assert!(readings[MASTER_BUS] > 10.0, "{readings:?}");
    assert!(!readings.contains_key(SFX_BUS));
    // A source routed straight to Master is compressed once, not twice.
    let (direct, _) = compressed(1.0, MASTER_BUS, &master);
    assert!((direct - squeezed).abs() < 0.5, "{direct} {squeezed}");
}

/// The energy of a burst's tail on Music between `from` and `to` seconds
/// after the burst starts.
fn tail(period: usize, mixer: &Arc<AudioMixerState>, [from, to]: [f32; 2]) -> f32 {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    device.set_mixer(mixer, false, false);
    device.play(
        "burst",
        &burst(period, 800),
        request(MUSIC_BUS, None, Route::Flat(None)),
    );
    let frames = render(&mut device, (to * RATE) as usize);
    let energy = frame_energy(&frames[(from * RATE) as usize..]);
    energy[0] + energy[1]
}

#[test]
fn a_larger_reverb_rings_longer_and_more_damping_dulls_its_tail() {
    let reverb = |size: f32, damping: f32| {
        mixer_with(|bus| {
            bus.reverb = 0.6;
            bus.reverb_size = size;
            bus.reverb_damping = damping;
        })
    };
    // From half a second to a second and a half after a tenth-second burst.
    let late = [0.5, 1.5];
    let small = tail(7, &reverb(0.2, 0.1), late);
    let default = tail(7, &reverb(0.5, 0.1), late);
    let large = tail(7, &reverb(0.9, 0.1), late);
    eprintln!(
        "reverb tail energy, size 0.2 / 0.5 / 0.9: {small:.3e} / {default:.3e} / {large:.3e}"
    );
    assert!(
        large > default * 4.0 && default > small * 4.0,
        "{small} {default} {large}"
    );

    // Damping takes the highs out of the tail faster than the lows: the
    // tail of a 2,667 Hz burst against that of a 100 Hz one.
    let early = [0.15, 0.6];
    let highs = |damping: f32| {
        let mixer = reverb(0.5, damping);
        tail(3, &mixer, early) / tail(80, &mixer, early)
    };
    let (bright, dull) = (highs(0.0), highs(0.9));
    eprintln!("reverb tail, highs against lows, damping 0 / 0.9: {bright:.3} / {dull:.3}");
    assert!(dull < bright * 0.5, "{bright} {dull}");
}

#[test]
fn echo_time_and_feedback_set_the_spacing_and_level_of_repeats() {
    // A 50 ms burst; with a 200 ms echo the repeats start at 1,600 and
    // 3,200 frames.
    let hear = |ms: f32, feedback_db: f32| {
        let mixer = mixer_with(|bus| {
            bus.echo = 0.5;
            bus.echo_ms = ms;
            bus.echo_feedback_db = feedback_db;
        });
        let mut device = Device::<RecordingBackend>::recording().unwrap();
        device.set_mixer(&mixer, false, false);
        device.play(
            "burst",
            &burst(7, 400),
            request(MUSIC_BUS, None, Route::Flat(None)),
        );
        render(&mut device, 4_000)
    };
    let left = |frames: &[[f32; 2]], from: usize, to: usize| frame_energy(&frames[from..to])[0];
    for feedback_db in [-3.0, -12.0] {
        let frames = hear(200.0, feedback_db);
        let gap = left(&frames, 450, 1_590);
        let first = left(&frames, 1_600, 2_000);
        let second_gap = left(&frames, 2_050, 3_190);
        let second = left(&frames, 3_200, 3_600);
        let spacing = db_ratio(second, first);
        eprintln!("echo 200 ms at {feedback_db} dB: repeat to repeat {spacing:.2} dB");
        assert!(
            gap < first * 1e-4 && second_gap < first * 1e-4,
            "{gap} {second_gap}"
        );
        assert!((spacing - feedback_db).abs() < 0.5, "{spacing}");
    }
    // At the default time the first repeat is 2,640 frames later instead.
    let frames = hear(330.0, -7.0);
    assert!(left(&frames, 1_600, 2_000) < 1e-8);
    assert!(left(&frames, 2_640, 3_040) > 1e-3);
}

#[test]
fn a_bus_without_the_tuning_fields_rings_as_kiras_default_reverb() {
    use kira::effect::reverb::ReverbBuilder;
    let input: Vec<Frame> = (0..8_000)
        .map(|frame| {
            if frame < 800 {
                Frame::new((frame as f32 * 0.3).sin() * 0.4, 0.0)
            } else {
                Frame::ZERO
            }
        })
        .collect();
    let run = |builder: ReverbBuilder| {
        let (mut effect, _) = kira::effect::EffectBuilder::build(builder);
        effect.init(8_000, 128);
        let info = MockInfoBuilder::new().build();
        let mut out = input.clone();
        for block in out.chunks_mut(128) {
            effect.on_start_processing();
            effect.process(block, 1.0 / 8_000.0, &info);
        }
        out.iter()
            .map(|frame| (frame.left.to_bits(), frame.right.to_bits()))
            .collect::<Vec<_>>()
    };
    let bus = AudioBus::new("music", "Music");
    let tuned = run(ReverbBuilder::new()
        .feedback(f64::from(reverb_feedback(bus.reverb_size)))
        .damping(f64::from(bus.reverb_damping))
        .mix(Mix(0.4)));
    let kira_default = run(ReverbBuilder::new().mix(Mix(0.4)));
    assert_eq!(tuned, kira_default);
    assert_eq!(reverb_feedback(0.5), 0.9);
}

/// The largest sample-to-sample step on the left channel.
fn largest_step(frames: &[[f32; 2]]) -> f32 {
    frames
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn changing_any_effect_field_during_play_makes_no_step_above_a_volume_change() {
    // Every effect on, on a steady 100 Hz tone.
    let all = |bus: &mut AudioBus| {
        bus.reverb = 0.3;
        bus.echo = 0.3;
        bus.eq = Some(BusEq {
            low_db: -6.0,
            mid_db: 3.0,
            high_db: -3.0,
            ..BusEq::default()
        });
        bus.compressor = Some(BusCompressor {
            threshold_db: -24.0,
            ..BusCompressor::default()
        });
    };
    type Change = fn(&mut AudioBus);
    let changes: [(&str, Change); 12] = [
        ("eq low gain", |bus| bus.eq.as_mut().unwrap().low_db = -18.0),
        ("eq low frequency", |bus| {
            bus.eq.as_mut().unwrap().low_hz = 600.0
        }),
        ("eq mid", |bus| bus.eq.as_mut().unwrap().mid_db = -12.0),
        ("eq off", |bus| bus.eq = None),
        ("threshold", |bus| {
            bus.compressor.as_mut().unwrap().threshold_db = -36.0
        }),
        ("ratio", |bus| bus.compressor.as_mut().unwrap().ratio = 12.0),
        ("makeup", |bus| {
            bus.compressor.as_mut().unwrap().makeup_db = 9.0
        }),
        ("compressor off", |bus| bus.compressor = None),
        ("reverb size", |bus| bus.reverb_size = 1.0),
        ("reverb damping", |bus| bus.reverb_damping = 0.9),
        ("echo time", |bus| bus.echo_ms = 120.0),
        ("echo feedback", |bus| bus.echo_feedback_db = -1.0),
    ];
    // The step a full-scale plain bus volume change takes each sample.
    let threshold = 1.0 / (BUS_VOLUME_SECONDS * RATE);
    for (name, change) in changes {
        let mut device = Device::<RecordingBackend>::recording().unwrap();
        let mut mixer = mixer_with(all);
        device.set_mixer(&mixer, false, false);
        device.play(
            "tone",
            &tone(0, 80, 0.3),
            request(MUSIC_BUS, Some("tone"), Route::Flat(None)),
        );
        render(&mut device, 4_000);
        let before = largest_step(&render(&mut device, 2_000));
        let bus = Arc::make_mut(&mut mixer)
            .settings
            .buses
            .iter_mut()
            .find(|bus| bus.id == MUSIC_BUS)
            .unwrap();
        change(bus);
        device.set_mixer(&mixer, false, false);
        let during = largest_step(&render(&mut device, 1_600));
        let after = largest_step(&render(&mut device, 2_000));
        eprintln!("{name}: largest step before {before:.5}, during {during:.5}, after {after:.5}");
        assert!(
            during <= before.max(after) + threshold,
            "{name}: {during} against {before} and {after}"
        );
    }
}

/// Four buses with every effect on, and Master with an EQ and compressor,
/// each bus playing a looping tone; timed against the same buses with no
/// effects. Run once in release: the cost of each effect is per sample, so
/// the share of real time at 8 kHz scales to 48 kHz by six.
#[test]
#[ignore = "release timing of four buses with every effect"]
fn four_buses_with_every_effect_render_well_inside_real_time() {
    use std::time::Instant;
    let every_effect = |bus: &mut AudioBus| {
        bus.low_pass_hz = Some(3_000.0);
        bus.high_pass_hz = Some(80.0);
        bus.reverb = 0.4;
        bus.reverb_size = 0.7;
        bus.reverb_damping = 0.3;
        bus.echo = 0.3;
        bus.echo_ms = 250.0;
        bus.echo_feedback_db = -6.0;
        bus.eq = Some(BusEq {
            low_db: -3.0,
            mid_db: 2.0,
            high_db: 3.0,
            ..BusEq::default()
        });
        bus.compressor = Some(BusCompressor::default());
    };
    let buses = |effects: bool| {
        let mut mixer = AudioMixerState::default();
        mixer
            .settings
            .buses
            .push(AudioBus::new("ambience", "Ambience"));
        for bus in &mut mixer.settings.buses {
            if !effects {
                continue;
            }
            if bus.id == MASTER_BUS {
                bus.eq = Some(BusEq {
                    low_db: 2.0,
                    ..BusEq::default()
                });
                bus.compressor = Some(BusCompressor::default());
            } else {
                every_effect(bus);
            }
        }
        mixer.settings.validate().unwrap();
        Arc::new(mixer)
    };
    let seconds = 120;
    let time = |effects: bool| {
        let mut device = Device::<RecordingBackend>::recording().unwrap();
        device.set_mixer(&buses(effects), false, false);
        for (index, bus) in ["music", "sfx", "ui", "ambience"].into_iter().enumerate() {
            let id = format!("tone-{bus}");
            device.play(
                &id,
                &tone(index % 2, 7 + index * 13, 0.4),
                request(bus, Some(&id), Route::Flat(None)),
            );
        }
        render(&mut device, 8_000);
        let start = Instant::now();
        for _ in 0..seconds {
            // Kira processes in its own internal blocks; hand it a second
            // at a time as a device callback would in smaller pieces.
            for _ in 0..16 {
                render(&mut device, 500);
            }
        }
        start.elapsed().as_secs_f64()
    };
    let plain = time(false);
    let effects = time(true);
    let share = |elapsed: f64| elapsed / f64::from(seconds) * 6.0 * 100.0;
    eprintln!(
        "{seconds} s at 8 kHz: no effects {plain:.3} s, every effect {effects:.3} s; \
         at 48 kHz that is {:.2}% and {:.2}% of real time",
        share(plain),
        share(effects)
    );
    assert!(share(effects) < 25.0, "{}", share(effects));
}
