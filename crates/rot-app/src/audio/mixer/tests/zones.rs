//! Audio Reverb Zones measured on the bus: the reverb tail a burst leaves
//! with the listener inside, outside, part way out and where zones overlap.
use super::*;
use rot_scene::audio_zone::{AudioReverbZone, ZoneFrame, ZoneShape};

/// A tenth of a second of tone, then silence.
fn burst() -> ResolvedSound {
    ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: (0..800)
            .map(|frame| [(frame as f32 * 0.6).sin() * 0.3; 2])
            .collect(),
    }))
}

fn zone(at: f64, reverb: f32, priority: i32) -> ZoneFrame {
    ZoneFrame {
        zone: AudioReverbZone {
            shape: ZoneShape::Box,
            size: [4.0; 3],
            bus: MUSIC_BUS.into(),
            reverb,
            blend_distance: 2.0,
            priority,
            ..AudioReverbZone::default()
        },
        world: glam::DMat4::from_translation(glam::DVec3::new(at, 0.0, 0.0)),
    }
}

fn pose(x: f32) -> AudioPose {
    AudioPose {
        position: [x, 0.0, 0.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
    }
}

/// Energy of the quarter second after a burst on Music, with the listener
/// at `x`, the zones placed, and Music's own reverb at `base`. `moved` puts
/// the listener at another place first, so the change is a move.
fn tail(zones: Vec<ZoneFrame>, x: f32, base: f32, moved: Option<f32>) -> f32 {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    let mut mixer = AudioMixerState::default();
    mixer.settings.buses[1].reverb = base;
    device.set_mixer(&Arc::new(mixer), false, false);
    let frame = Arc::new(AudioFrame {
        listener: None,
        emitters: BTreeMap::new(),
        zones,
    });
    if let Some(first) = moved {
        device.frame(Some(&frame), Some(pose(first)));
        assert_eq!(
            device.play(
                "music",
                &burst(),
                request(MUSIC_BUS, None, Route::Flat(None))
            ),
            OutputStatus::Ready
        );
        let mut settle = [0.0; 8_000];
        device.manager.backend_mut().record(&mut settle);
    }
    device.frame(Some(&frame), Some(pose(x)));
    // Let the reverb amount's 50 ms fade settle before the burst.
    let mut settle = [0.0; 1_600];
    device.manager.backend_mut().record(&mut settle);
    assert_eq!(
        device.play(
            "music",
            &burst(),
            request(MUSIC_BUS, None, Route::Flat(None))
        ),
        OutputStatus::Ready
    );
    let mut during = [0.0; 2_048];
    device.manager.backend_mut().record(&mut during);
    let mut after = [0.0; 4_096];
    device.manager.backend_mut().record(&mut after);
    energy(&after)[0]
}

#[test]
fn a_zone_sets_its_bus_reverb_inside_blends_outside_and_lets_go_beyond() {
    let plain = |amount| tail(Vec::new(), 0.0, amount, None);
    let (none, quarter, half, most) = (plain(0.0), plain(0.2), plain(0.4), plain(0.8));
    let inside = tail(vec![zone(0.0, 0.8, 0)], 0.0, 0.0, None);
    let part = tail(vec![zone(0.0, 0.8, 0)], 3.0, 0.0, None);
    let outside = tail(vec![zone(0.0, 0.8, 0)], 9.0, 0.0, None);
    let entered = tail(vec![zone(0.0, 0.8, 0)], 0.0, 0.0, Some(9.0));
    let left = tail(vec![zone(0.0, 0.8, 0)], 9.0, 0.0, Some(0.0));
    let script = tail(vec![zone(0.0, 0.8, 0)], 9.0, 0.2, None);
    let overlap = tail(vec![zone(0.0, 0.8, 0), zone(0.5, 0.2, 3)], 0.2, 0.0, None);
    eprintln!(
        "zone tails: none {none:.4}, 0.2 {quarter:.4}, 0.4 {half:.4}, 0.8 {most:.4}; \
         inside {inside:.4}, 1 m into the blend {part:.4}, outside {outside:.4}, \
         entered {entered:.4}, left {left:.4}, outside with script 0.2 {script:.4}, \
         overlap {overlap:.4}"
    );
    let close = |a: f32, b: f32| (a - b).abs() <= b.max(1e-3) * 0.02;
    assert!(
        most > half * 1.5 && half > none * 3.0,
        "{none} {half} {most}"
    );
    assert!(close(inside, most), "{inside} {most}");
    // Half way across the 2 m blend the amount is half way: 0.4.
    assert!(close(part, half), "{part} {half}");
    assert!(close(outside, none), "{outside} {none}");
    assert!(close(entered, most), "{entered} {most}");
    assert!(close(left, none), "{left} {none}");
    // Outside every zone the script's (or Project Settings') amount holds.
    assert!(close(script, quarter), "{script} {quarter}");
    // Inside both, the higher priority zone's amount wins.
    assert!(close(overlap, quarter), "{overlap} {quarter}");
}

#[test]
fn mixer_readback_matches_offline_zone_targets_without_opening_a_device() {
    use crate::audio::{Output, ReverbTarget};

    let mut output = Output::offline(BTreeMap::new());
    let mut mixer = AudioMixerState::default();
    mixer.settings.buses[1].reverb = 0.2;
    output.set_mixer(&Arc::new(mixer), false);
    output.frame = Some(Arc::new(AudioFrame {
        listener: None,
        emitters: BTreeMap::new(),
        zones: vec![zone(0.0, 0.8, 0)],
    }));
    for (x, target) in [(0.0, 0.8), (3.0, 0.5), (9.0, 0.2)] {
        output.listener = Some(pose(x));
        let snapshot = output.mix_snapshot();
        let reported = snapshot.reverb(MUSIC_BUS).unwrap();
        assert_eq!(snapshot.listener_position, Some([x, 0.0, 0.0]));
        assert_eq!(reported.base, 0.2);
        assert!((reported.target - target).abs() < 1e-6);
        assert_eq!(
            snapshot.reverb(SFX_BUS),
            Some(ReverbTarget {
                base: 0.0,
                target: 0.0
            })
        );
        assert_eq!(snapshot.reverb("missing"), None);
        let with_zone = tail(vec![zone(0.0, 0.8, 0)], x, 0.2, None);
        let with_fixed_reverb = tail(Vec::new(), 0.0, reported.target, None);
        assert!((with_zone - with_fixed_reverb).abs() <= with_fixed_reverb.max(1e-3) * 0.02);
        assert!(output.device.is_none());
    }
    output.listener = None;
    let snapshot = output.mix_snapshot();
    assert_eq!(snapshot.listener_position, None);
    assert_eq!(
        snapshot.reverb(MUSIC_BUS),
        Some(ReverbTarget {
            base: 0.2,
            target: 0.2
        })
    );
}
