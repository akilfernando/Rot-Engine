//! The bus effects driven block by block, without a device.
use super::*;
use kira::{effect::delay::DelayBuilder, info::MockInfoBuilder};
use std::time::Duration;

const RATE: u32 = 8_000;
const BLOCK: usize = 128;

/// Bursts of a tone with silences between, on both channels, different on
/// each, so a repeat and its source can be told apart.
fn signal(frames: usize) -> Vec<Frame> {
    (0..frames)
        .map(|frame| {
            if frame % 3_000 < 700 {
                let t = frame as f32;
                Frame::new((t * 0.31).sin() * 0.4, (t * 0.07).sin() * 0.3)
            } else {
                Frame::ZERO
            }
        })
        .collect()
}

/// Run `effect` over `input` in blocks as a track would, calling `between`
/// before each block with the block's index.
fn run(effect: &mut dyn Effect, input: &[Frame], mut between: impl FnMut(usize)) -> Vec<Frame> {
    effect.init(RATE, BLOCK);
    let info = MockInfoBuilder::new().build();
    let mut out = input.to_vec();
    for (index, block) in out.chunks_mut(BLOCK).enumerate() {
        between(index);
        effect.on_start_processing();
        effect.process(block, 1.0 / f64::from(RATE), &info);
    }
    out
}

fn bits(frames: &[Frame]) -> Vec<(u32, u32)> {
    frames
        .iter()
        .map(|frame| (frame.left.to_bits(), frame.right.to_bits()))
        .collect()
}

#[test]
fn an_echo_at_a_fixed_time_renders_the_same_samples_as_kiras_delay() {
    let input = signal(3 * RATE as usize);
    let tween = Tween {
        duration: Duration::from_millis(50),
        ..Tween::default()
    };
    let (mut kira, mut kira_handle) = DelayBuilder::new()
        .delay_time(Duration::from_millis(330))
        .feedback(Decibels(-7.0))
        .mix(Mix(0.4))
        .build();
    let expected = run(kira.as_mut(), &input, |block| {
        if block == 40 {
            kira_handle.set_mix(Mix(0.8), tween);
            kira_handle.set_feedback(Decibels(-3.0), tween);
        }
    });
    let (mut echo, mut handle) = EchoBuilder {
        seconds: f64::from(330.0_f32) / 1000.0,
        feedback: Decibels(-7.0),
        mix: Mix(0.4),
    }
    .build();
    let rendered = run(echo.as_mut(), &input, |block| {
        if block == 40 {
            handle.set_mix(Mix(0.8), tween);
            handle.set_feedback(Decibels(-3.0), tween);
        }
    });
    assert!(expected.iter().skip(2_640).any(|frame| frame.left != 0.0));
    assert_eq!(bits(&rendered), bits(&expected));
}

#[test]
fn an_echo_time_change_crosses_over_without_a_step() {
    // A steady tone into a fully wet echo: the repeats are the tone again,
    // so the output is a sine whose phase depends on the echo time.
    let tone: Vec<Frame> = (0..3 * RATE as usize)
        .map(|frame| Frame::from_mono((frame as f32 * 0.05).sin() * 0.5))
        .collect();
    let (mut echo, mut handle) = EchoBuilder {
        seconds: 0.33,
        feedback: Decibels(-40.0),
        mix: Mix::WET,
    }
    .build();
    let out = run(echo.as_mut(), &tone, |block| {
        if block == 70 {
            handle.set_time(0.121);
        }
    });
    let largest_step = |frames: &[Frame]| {
        frames
            .windows(2)
            .map(|pair| (pair[1].left - pair[0].left).abs())
            .fold(0.0_f32, f32::max)
    };
    let steady = largest_step(&out[4_000..70 * BLOCK]);
    let change = largest_step(&out[70 * BLOCK - 1..80 * BLOCK]);
    eprintln!("echo time change: steady step {steady:.7}, during {change:.7}");
    // The repeats are the tone 40 dB down. Crossing from one repeat to
    // another of opposite phase is a change of twice their level, which
    // may take no larger steps than a plain bus volume change of that size
    // (over 50 ms).
    let level = 0.5 * Decibels(-40.0).as_amplitude();
    assert!(steady > 0.0 && steady <= level * 0.051, "{steady}");
    let threshold = 2.0 * level / (0.05 * RATE as f32);
    assert!(change <= steady + threshold, "{change} against {steady}");
    // After the crossover the repeat is 121 ms behind the tone (with the
    // second repeat, 40 dB quieter again, on top).
    let lag = (0.121 * f64::from(RATE)) as usize;
    let end = out.len() - 1;
    let expected = tone[end - lag].left * Decibels(-40.0).as_amplitude();
    let wet_only = out[end].left;
    assert!(
        (wet_only - expected).abs() < level * 0.02,
        "{wet_only} {expected}"
    );
}

#[test]
fn a_flat_equaliser_and_an_absent_compressor_leave_every_sample_alone() {
    let input = signal(RATE as usize);
    for eq in [None, Some(BusEq::default())] {
        let (mut effect, _) = BusEqBuilder(eq).build();
        assert_eq!(bits(&run(effect.as_mut(), &input, |_| {})), bits(&input));
    }
    let (mut effect, _) = CompressorBuilder {
        compressor: None,
        reduction: Peak::new(),
    }
    .build();
    assert_eq!(bits(&run(effect.as_mut(), &input, |_| {})), bits(&input));
}

#[test]
fn an_equaliser_cleared_while_playing_glides_back_to_untouched_samples() {
    let input = signal(2 * RATE as usize);
    let cut = BusEq {
        low_db: -12.0,
        ..BusEq::default()
    };
    let (mut effect, mut handle) = BusEqBuilder(Some(cut)).build();
    let out = run(effect.as_mut(), &input, |block| {
        if block == 20 {
            handle.set(None, true, Tween::default());
        }
    });
    // Once the gain reaches 0 dB the band is skipped: exact again.
    assert_eq!(bits(&out[40 * BLOCK..]), bits(&input[40 * BLOCK..]));
    assert_ne!(bits(&out[..20 * BLOCK]), bits(&input[..20 * BLOCK]));
}

#[test]
fn a_bell_width_in_octaves_gives_the_usual_q() {
    // One octave is a Q of about 1.41; two octaves about 0.67.
    assert!((bell_q(1.0) - std::f64::consts::SQRT_2).abs() < 1e-9);
    assert!((bell_q(2.0) - 2.0 / 3.0).abs() < 1e-9);
}

#[test]
fn a_bus_filter_that_is_on_renders_the_same_samples_as_kiras() {
    use kira::effect::filter::{FilterBuilder, FilterMode};
    let input = signal(RATE as usize);
    let tween = Tween {
        duration: Duration::from_millis(50),
        ..Tween::default()
    };
    for (pass, mode) in [
        (Pass::Low, FilterMode::LowPass),
        (Pass::High, FilterMode::HighPass),
    ] {
        let (mut kira, mut kira_handle) = FilterBuilder::new().mode(mode).cutoff(700.0).build();
        let expected = run(kira.as_mut(), &input, |block| {
            if block == 20 {
                kira_handle.set_cutoff(250.0, tween);
            }
        });
        let (mut filter, mut handle) = BusFilterBuilder {
            pass,
            cutoff: Some(700.0),
            mix: ON,
        }
        .build();
        let rendered = run(filter.as_mut(), &input, |block| {
            if block == 20 {
                handle.set(Some(250.0), ON, tween);
            }
        });
        assert_ne!(bits(&rendered), bits(&input));
        assert_eq!(bits(&rendered), bits(&expected), "{pass:?}");
        // One that is off leaves every sample as it came in.
        let (mut off, _) = BusFilterBuilder {
            pass,
            cutoff: None,
            mix: FilterMix::default(),
        }
        .build();
        assert_eq!(bits(&run(off.as_mut(), &input, |_| {})), bits(&input));
    }
}

const ON: FilterMix = FilterMix {
    wet: 1.0,
    moving: false,
};

fn by_snapshot(wet: f32) -> FilterMix {
    FilterMix { wet, moving: true }
}

#[test]
fn an_open_filter_a_snapshot_brings_in_and_takes_out_does_not_swell() {
    let tween = Tween {
        duration: Duration::from_millis(50),
        ..Tween::default()
    };
    // A tone a 200 Hz filter would take away.
    let input: Vec<Frame> = (0..RATE as usize)
        .map(|frame| Frame::from_mono(if frame % 2 == 0 { 0.5 } else { -0.5 }))
        .collect();
    let (mut filter, mut handle) = BusFilterBuilder {
        pass: Pass::Low,
        cutoff: None,
        mix: FilterMix::default(),
    }
    .build();
    let out = run(filter.as_mut(), &input, |block| match block {
        // Two changes before one block, as when ticks catch up. It was last
        // off at another cutoff, which must not be heard.
        10 => {
            handle.set(Some(200.0), ON, tween);
            handle.set(None, FilterMix::default(), tween);
        }
        // A snapshot brings it in and takes it out again.
        20 => {
            handle.set(Some(20_000.0), by_snapshot(0.0), tween);
            handle.set(Some(19_000.0), by_snapshot(0.6), tween);
        }
        25 => handle.set(Some(19_000.0), ON, tween),
        30 => handle.set(Some(19_500.0), by_snapshot(0.5), tween),
        35 => handle.set(None, FilterMix::default(), tween),
        _ => {}
    });
    for (index, frame) in out.iter().enumerate().skip(BLOCK) {
        let level = frame.left.abs();
        assert!((level - 0.5).abs() < 1e-3, "{index}: {level}");
    }
}
