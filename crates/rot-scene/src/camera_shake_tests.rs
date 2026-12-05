use super::*;
use crate::component_scene::TransformProjection;

fn shake(strength: f64, seed: u64) -> Shake {
    Shake {
        strength,
        seconds: 0.8,
        frequency: DEFAULT_FREQUENCY,
        seed,
        start: 2.0,
    }
}

fn largest(offset: &ShakeOffset) -> (f64, f64) {
    (
        offset.offset.iter().fold(0.0_f64, |a, v| a.max(v.abs())),
        offset.turn.iter().fold(0.0_f64, |a, v| a.max(v.abs())),
    )
}

fn times() -> impl Iterator<Item = f64> {
    (0..48).map(|tick| 2.0 + f64::from(tick) / 60.0)
}

#[test]
fn a_shake_stays_within_its_strength_and_shakes_add_up_to_the_limit() {
    for seed in 0..64 {
        let one = [shake(3.0, seed)];
        for now in times() {
            if let Some(offset) = combine(&one, now, 1.0) {
                let (moved, turned) = largest(&offset);
                assert!(moved <= 3.0 * OFFSET_PER_STRENGTH + 1e-12, "{moved}");
                assert!(turned <= (3.0 * TURN_PER_STRENGTH).to_radians() + 1e-12);
            }
        }
    }
    // Twenty strong shakes at once are held to the limit.
    let many: Vec<_> = (0..20).map(|seed| shake(MAX_STRENGTH, seed)).collect();
    let mut peak: f64 = 0.0;
    for now in times() {
        let (moved, turned) = largest(&combine(&many, now, 1.0).unwrap());
        assert!(moved <= MAX_STRENGTH * OFFSET_PER_STRENGTH + 1e-12);
        assert!(turned <= (MAX_STRENGTH * TURN_PER_STRENGTH).to_radians() + 1e-12);
        peak = peak.max(moved);
    }
    // Two shakes move further than one.
    let single = times()
        .filter_map(|now| combine(&[shake(1.0, 7)], now, 1.0))
        .map(|offset| largest(&offset).0)
        .fold(0.0, f64::max);
    let double = times()
        .filter_map(|now| combine(&[shake(1.0, 7), shake(1.0, 8)], now, 1.0))
        .map(|offset| largest(&offset).0)
        .fold(0.0, f64::max);
    assert!(double > single && peak > 0.0);
}

#[test]
fn a_shake_decays_to_nothing_at_its_end() {
    let one = [shake(4.0, 3)];
    assert_eq!(one[0].envelope(0.0), 1.0);
    assert!(one[0].envelope(0.4) < one[0].envelope(0.2));
    assert!(one[0].envelope(0.79) < 1e-3);
    assert_eq!(combine(&one, 2.8, 1.0), None);
    assert_eq!(combine(&one, 5.0, 1.0), None);
    // Not yet started.
    assert_eq!(combine(&one, 1.9, 1.0), None);
    assert!(one[0].done(2.8) && !one[0].done(2.79));
}

#[test]
fn the_same_seed_shakes_the_same_and_another_seed_does_not() {
    let a: Vec<_> = times()
        .map(|now| combine(&[shake(2.0, 11)], now, 1.0))
        .collect();
    let b: Vec<_> = times()
        .map(|now| combine(&[shake(2.0, 11)], now, 1.0))
        .collect();
    let c: Vec<_> = times()
        .map(|now| combine(&[shake(2.0, 12)], now, 1.0))
        .collect();
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(seed("lens", 40, 0), seed("lens", 40, 0));
    assert_ne!(seed("lens", 40, 0), seed("lens", 40, 1));
    assert_ne!(seed("lens", 40, 0), seed("lens", 41, 0));
    assert_ne!(seed("lens", 40, 0), seed("other", 40, 0));
}

#[test]
fn the_player_setting_scales_every_shake_and_zero_moves_nothing() {
    let one = [shake(2.0, 5)];
    for now in times() {
        let full = combine(&one, now, 1.0);
        let half = combine(&one, now, 0.5);
        if let (Some(full), Some(half)) = (full, half) {
            for axis in 0..3 {
                assert!((half.offset[axis] - full.offset[axis] * 0.5).abs() < 1e-12);
                assert!((half.turn[axis] - full.turn[axis] * 0.5).abs() < 1e-12);
            }
        }
        assert_eq!(combine(&one, now, 0.0), None);
    }
}

#[test]
fn applying_a_shake_moves_and_turns_the_pose_in_its_own_axes() {
    let pose = TransformCameraPose {
        eye: [1.0, 2.0, 3.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 60.0,
        },
        aspect_ratio: None,
        clip: None,
    };
    assert_eq!(apply(pose, &ShakeOffset::default()), pose);
    let moved = apply(
        pose,
        &ShakeOffset {
            offset: [0.1, 0.2, 0.3],
            turn: [0.0; 3],
        },
    );
    assert!(
        (DVec3::from_array(moved.eye.map(f64::from)) - DVec3::new(1.1, 2.2, 3.3)).length() < 1e-6
    );
    let turned = apply(
        pose,
        &ShakeOffset {
            offset: [0.0; 3],
            turn: [0.0, 0.1, 0.0],
        },
    );
    let forward = DVec3::from_array(turned.forward.map(f64::from));
    // Yaw to the left about the camera's up.
    assert!((forward - DVec3::new(-(0.1_f64).sin(), 0.0, -(0.1_f64).cos())).length() < 1e-6);
    let up = DVec3::from_array(turned.up.map(f64::from));
    assert!(forward.dot(up).abs() < 1e-6 && (up.length() - 1.0).abs() < 1e-6);
}
