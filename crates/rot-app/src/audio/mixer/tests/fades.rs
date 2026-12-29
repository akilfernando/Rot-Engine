//! Rendered fades: every sample is read back from the offline renderer, so
//! nothing here opens an output device.
use super::*;

/// One second of a constant level on the chosen channels, so each rendered
/// sample is that level times the gain at that sample.
fn level_clip(left: f32, right: f32) -> ResolvedSound {
    ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: vec![[left, right]; 8_000].into(),
    }))
}

fn render(device: &mut Device<RecordingBackend>, frames: usize) -> Vec<[f32; 2]> {
    let mut samples = vec![0.0; frames * 2];
    device.manager.backend_mut().record(&mut samples);
    samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|frame| [frame[0], frame[1]])
        .collect()
}

fn largest_step(levels: &[f32]) -> f32 {
    levels
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_source_without_fades_renders_the_same_samples_as_its_volume() {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    let mut request = request(SFX_BUS, Some("steady"), Route::Flat(None));
    request.values.volume = 0.3;
    assert_eq!(
        device.play("steady", &level_clip(0.5, 0.5), request),
        OutputStatus::Ready
    );
    let expected = 0.5 * db(0.3).as_amplitude();
    let rendered = render(&mut device, 4_000);
    // The first block is Kira's own start; every sample after is exact.
    assert!(rendered[200..]
        .iter()
        .all(|frame| frame[0] == expected && frame[1] == expected));
}

#[test]
fn a_fade_ramps_every_sample_and_a_new_fade_starts_from_the_level_reached() {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    assert_eq!(
        device.play(
            "music",
            &level_clip(0.5, 0.5),
            request(SFX_BUS, Some("music"), Route::Flat(None))
        ),
        OutputStatus::Ready
    );
    render(&mut device, 800);
    // Fade out over one second, interrupted at half way.
    device.fade_source("music", 0.0, 1.0, Curve::Linear);
    let out: Vec<f32> = render(&mut device, 4_000)
        .iter()
        .map(|frame| frame[0] / 0.5)
        .collect();
    let halfway = *out.last().unwrap();
    eprintln!(
        "fade out: level after 0.5 s {halfway:.4}, largest step {:.6}",
        largest_step(&out)
    );
    assert!((halfway - 0.5).abs() < 0.02, "{halfway}");
    assert!(largest_step(&out) <= 1.0 / 8_000.0 + 1e-5);
    assert!(out.windows(2).all(|pair| pair[1] <= pair[0]));
    // Back up to full over half a second, from where it is.
    device.fade_source("music", 1.0, 0.5, Curve::Linear);
    let up: Vec<f32> = render(&mut device, 4_400)
        .iter()
        .map(|frame| frame[0] / 0.5)
        .collect();
    let jump = (up[0] - halfway).abs();
    eprintln!(
        "interrupted: first step {jump:.6}, end {:.4}",
        up.last().unwrap()
    );
    assert!(jump <= 2.0 / 4_000.0, "{jump}");
    assert!(largest_step(&up) <= 1.0 / 4_000.0 + 1e-5);
    assert_eq!(*up.last().unwrap(), 1.0);
}

#[test]
fn an_equal_power_crossfade_keeps_the_summed_power_level() {
    let crossfade = |curve: Curve| {
        let mut device = Device::<RecordingBackend>::recording().unwrap();
        assert_eq!(
            device.play(
                "from",
                &level_clip(0.5, 0.0),
                request(SFX_BUS, Some("from"), Route::Flat(None))
            ),
            OutputStatus::Ready
        );
        let mut to = request(SFX_BUS, Some("to"), Route::Flat(None));
        to.silent = true;
        assert_eq!(
            device.play("to", &level_clip(0.0, 0.5), to),
            OutputStatus::Ready
        );
        render(&mut device, 800);
        device.fade_source("from", 0.0, 1.0, curve);
        device.fade_source("to", 1.0, 1.0, curve);
        let power: Vec<f32> = render(&mut device, 8_400)
            .iter()
            .map(|[left, right]| (left / 0.5).powi(2) + (right / 0.5).powi(2))
            .collect();
        power
    };
    let equal = crossfade(Curve::EqualPower);
    let worst = equal
        .iter()
        .map(|power| (power - 1.0).abs())
        .fold(0.0, f32::max);
    let linear_dip = crossfade(Curve::Linear)
        .into_iter()
        .fold(f32::MAX, f32::min);
    eprintln!("equal power: worst summed-power error {worst:.6}; linear dips to {linear_dip:.4}");
    assert!(worst < 1e-3, "{worst}");
    assert!((linear_dip - 0.5).abs() < 0.01, "{linear_dip}");
}

#[test]
fn a_paused_source_holds_its_fade_where_it_is() {
    let mut device = Device::<RecordingBackend>::recording().unwrap();
    assert_eq!(
        device.play(
            "music",
            &level_clip(0.5, 0.5),
            request(SFX_BUS, Some("music"), Route::Flat(None))
        ),
        OutputStatus::Ready
    );
    render(&mut device, 800);
    device.fade_source("music", 0.0, 1.0, Curve::Linear);
    render(&mut device, 2_000);
    device.pause_source("music");
    render(&mut device, 4_000);
    assert!(device.resume_source("music"));
    let resumed: Vec<f32> = render(&mut device, 2_000)
        .iter()
        .map(|frame| frame[0] / 0.5)
        .collect();
    // A quarter of the fade ran before the pause; the next quarter after.
    let end = *resumed.last().unwrap();
    eprintln!("held: level after 0.25 s + pause + 0.25 s {end:.4}");
    assert!((end - 0.5).abs() < 0.03, "{end}");
}
