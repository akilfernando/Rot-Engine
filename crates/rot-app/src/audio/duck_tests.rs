//! A follower and a duck driven block by block, as two tracks would run
//! them, without a device.
use super::*;
use kira::info::MockInfoBuilder;

const RATE: u32 = 8_000;
const BLOCK: usize = 128;
const DT: f64 = 1.0 / RATE as f64;

fn settings(slot: u32) -> DuckSettings {
    DuckSettings::new(
        slot,
        &BusDuck {
            listen_to: "voice".into(),
            threshold_db: -30.0,
            amount_db: 12.0,
            attack_ms: 50.0,
            release_ms: 400.0,
        },
    )
}

/// A tone at `amplitude` while `on(block)`, silence otherwise.
fn voice_block(block: usize, amplitude: f32) -> Vec<Frame> {
    (0..BLOCK)
        .map(|frame| {
            let t = (block * BLOCK + frame) as f32;
            Frame::from_mono((t * 0.3).sin() * amplitude)
        })
        .collect()
}

/// The ducked bus's gain at each frame over `blocks` blocks: its input is a
/// steady 0.5, so the gain is the output over 0.5. `voice(block)` gives the
/// listened bus's amplitude in that block, or `None` when its track is gone
/// and its follower no longer runs.
fn gains(blocks: usize, voice: impl Fn(usize) -> Option<f32>) -> (Vec<f32>, Vec<u32>, f32) {
    let levels = DuckLevels::new();
    let held = Peak::new();
    let (mut follower, _) = LevelFollowerBuilder {
        levels: Arc::clone(&levels),
        slot: Some(3),
    }
    .build();
    let (mut duck, _) = DuckBuilder {
        levels,
        settings: Some(settings(3)),
        held: Arc::clone(&held),
    }
    .build();
    let info = MockInfoBuilder::new().build();
    let mut out = Vec::new();
    let mut bits = Vec::new();
    let mut most = 0.0_f32;
    for block in 0..blocks {
        if let Some(amplitude) = voice(block) {
            let mut frames = voice_block(block, amplitude);
            let before = frames.clone();
            follower.on_start_processing();
            follower.process(&mut frames, DT, &info);
            assert_eq!(frames, before, "the follower changes nothing");
        }
        let mut music = vec![Frame::from_mono(0.5); BLOCK];
        duck.on_start_processing();
        duck.process(&mut music, DT, &info);
        out.extend(music.iter().map(|frame| frame.left / 0.5));
        bits.extend(music.iter().map(|frame| frame.left.to_bits()));
        most = most.max(held.take());
    }
    (out, bits, most)
}

fn frames(ms: f32) -> usize {
    (ms / 1000.0 * RATE as f32) as usize
}

#[test]
fn a_loud_listened_bus_drops_the_ducked_bus_by_the_amount_within_the_attack_and_release() {
    // The voice speaks from block 20 to block 80, at -6 dB.
    let (start, end) = (20 * BLOCK, 80 * BLOCK);
    let (gain, bits, held) = gains(160, |block| {
        Some(if (20..80).contains(&block) { 0.5 } else { 0.0 })
    });
    let ducked = 10f32.powf(-12.0 / 20.0);
    // Untouched, bit for bit, before the voice.
    assert!(bits[..start].iter().all(|bits| *bits == 0.5f32.to_bits()));
    // The drop is gradual: half way through the attack it is half done.
    let half = gain[start + frames(25.0)];
    assert!(half < 0.9 && half > ducked * 1.2, "{half}");
    // Within the attack time (and one block of listening) it is all the way
    // down, and stays there while the voice speaks.
    let down = start + BLOCK + frames(50.0);
    eprintln!(
        "duck: gain {:.4} at the attack, {ducked:.4} expected",
        gain[down]
    );
    for (at, gain) in gain.iter().enumerate().take(end).skip(down) {
        assert!((gain - ducked).abs() < 1e-4, "{at}: {gain}");
    }
    // After the voice it comes back within the release time, then is exact.
    let mid_release = gain[end + BLOCK + frames(200.0)];
    assert!(
        mid_release > ducked * 1.2 && mid_release < 0.9,
        "{mid_release}"
    );
    let up = end + BLOCK + frames(400.0) + 1;
    assert!(bits[up..].iter().all(|bits| *bits == 0.5f32.to_bits()));
    // The pane's reading: the whole amount.
    assert!((held - 12.0).abs() < 1e-3, "{held}");
}

#[test]
fn silence_or_a_quiet_listened_bus_leaves_the_ducked_bus_alone() {
    for amplitude in [0.0, 0.02] {
        // 0.02 is -34 dB: under the -30 dB threshold.
        let (_, bits, held) = gains(80, |_| Some(amplitude));
        assert!(
            bits.iter().all(|bits| *bits == 0.5f32.to_bits()),
            "{amplitude}"
        );
        assert_eq!(held, 0.0);
    }
}

#[test]
fn a_listened_bus_whose_track_goes_away_while_loud_lets_the_duck_return() {
    // The voice is loud, then its track is removed: its follower writes no
    // more, and its last level is loud.
    let (gain, bits, _) = gains(200, |block| (block < 40).then_some(0.5));
    assert!(gain[39 * BLOCK] < 0.3);
    let stale = 40 * BLOCK + STALE_BLOCKS as usize * BLOCK;
    let up = stale + BLOCK + frames(400.0) + 1;
    assert!(bits[up..].iter().all(|bits| *bits == 0.5f32.to_bits()));
}

#[test]
fn a_duck_turned_off_while_held_returns_at_its_release() {
    let levels = DuckLevels::new();
    let (mut duck, mut handle) = DuckBuilder {
        levels: Arc::clone(&levels),
        settings: Some(settings(0)),
        held: Peak::new(),
    }
    .build();
    let info = MockInfoBuilder::new().build();
    let mut last = Vec::new();
    for block in 0..120 {
        if block < 40 {
            levels.write(0, 0.5);
        }
        if block == 30 {
            handle.set(None);
        }
        let mut music = vec![Frame::from_mono(0.5); BLOCK];
        duck.on_start_processing();
        duck.process(&mut music, DT, &info);
        last = music;
        if block == 29 {
            assert!(last[BLOCK - 1].left < 0.2);
        }
    }
    assert!(last.iter().all(|frame| frame.left == 0.5));
}
