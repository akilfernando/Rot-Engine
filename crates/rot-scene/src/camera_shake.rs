//! Camera shake: a decaying, seeded offset and turn added to a camera's
//! drawn view only.
use crate::component_scene::TransformCameraPose;
use glam::{DQuat, DVec3};
use std::sync::Arc;

/// Strength of one shake, and of all a camera's shakes together.
pub const MAX_STRENGTH: f64 = 10.0;
pub const MAX_SECONDS: f64 = 60.0;
pub const MAX_FREQUENCY: f64 = 60.0;
pub const DEFAULT_FREQUENCY: f64 = 15.0;
/// Shakes a camera keeps at once; a new one replaces the one closest to
/// its end.
pub const MAX_SHAKES: usize = 32;
/// World units of movement and degrees of turn at strength 1.
pub const OFFSET_PER_STRENGTH: f64 = 0.05;
pub const TURN_PER_STRENGTH: f64 = 0.5;

/// One shake on one camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shake {
    pub strength: f64,
    pub seconds: f64,
    pub frequency: f64,
    pub seed: u64,
    /// Scene time when it started.
    pub start: f64,
}

/// What a shake adds to a camera's drawn pose, in the camera's own axes:
/// `offset` along right, up and back in world units, `turn` as pitch, yaw
/// and roll in radians.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShakeOffset {
    pub offset: [f64; 3],
    pub turn: [f64; 3],
}

/// A camera's shake at the committed tick.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraShakeSample {
    pub id: Arc<str>,
    pub shake: ShakeOffset,
}

fn mix(mut value: u64) -> u64 {
    // SplitMix64.
    value = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn unit(value: u64) -> f64 {
    (value >> 11) as f64 / (1_u64 << 53) as f64
}

/// A seed for a shake from the camera, the tick and its order in the tick.
pub fn seed(camera: &str, tick: u64, index: u64) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    for byte in camera.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3);
    }
    mix(hash ^ mix(tick ^ mix(index)))
}

impl Shake {
    /// How much of its strength is left `elapsed` seconds in: from 1 down
    /// to 0 at `seconds`, easing out.
    pub fn envelope(&self, elapsed: f64) -> f64 {
        if elapsed < 0.0 || self.done(self.start + elapsed) {
            return 0.0;
        }
        let left = 1.0 - elapsed / self.seconds;
        left * left
    }

    /// Six channels in -1..=1: offset right, up, back and turn pitch, yaw,
    /// roll. Each is two sines near the shake's frequency with phases from
    /// the seed.
    fn signal(&self, elapsed: f64) -> [f64; 6] {
        std::array::from_fn(|channel| {
            let key = mix(self.seed ^ mix(channel as u64 + 1));
            let wave = |part: u64, weight: f64| {
                let bits = mix(key ^ part);
                let rate = self.frequency * (0.7 + 0.6 * unit(bits));
                let phase = std::f64::consts::TAU * unit(mix(bits));
                weight * (std::f64::consts::TAU * rate * elapsed + phase).sin()
            };
            wave(1, 0.6) + wave(2, 0.4)
        })
    }

    /// Whether the shake has ended. Scene time adds up fixed ticks, so a
    /// nanosecond short of the end counts as the end.
    pub fn done(&self, now: f64) -> bool {
        now - self.start >= self.seconds - 1e-9
    }
}

/// The sum of a camera's shakes at `now`, scaled by the player's setting.
/// Their total strength is held to `MAX_STRENGTH`. `None` when nothing
/// moves.
pub fn combine(shakes: &[Shake], now: f64, scale: f64) -> Option<ShakeOffset> {
    if scale <= 0.0 {
        return None;
    }
    let mut total = [0.0; 6];
    let mut strength = 0.0;
    for shake in shakes {
        let elapsed = now - shake.start;
        let amount = shake.strength * shake.envelope(elapsed);
        if amount <= 0.0 {
            continue;
        }
        strength += amount;
        for (sum, value) in total.iter_mut().zip(shake.signal(elapsed)) {
            *sum += amount * value;
        }
    }
    if strength <= 0.0 {
        return None;
    }
    let limit = if strength > MAX_STRENGTH {
        MAX_STRENGTH / strength
    } else {
        1.0
    } * scale.min(1.0);
    let turn = TURN_PER_STRENGTH.to_radians();
    Some(ShakeOffset {
        offset: std::array::from_fn(|axis| total[axis] * limit * OFFSET_PER_STRENGTH),
        turn: std::array::from_fn(|axis| total[axis + 3] * limit * turn),
    })
}

/// A pose moved and turned by a shake in its own axes.
pub fn apply(pose: TransformCameraPose, shake: &ShakeOffset) -> TransformCameraPose {
    let forward = DVec3::from_array(pose.forward.map(f64::from));
    let Some(forward) = forward.try_normalize() else {
        return pose;
    };
    let Some(right) = forward
        .cross(DVec3::from_array(pose.up.map(f64::from)))
        .try_normalize()
    else {
        return pose;
    };
    let up = right.cross(forward);
    let [x, y, z] = shake.offset;
    let eye = DVec3::from_array(pose.eye.map(f64::from)) + right * x + up * y - forward * z;
    let [pitch, yaw, roll] = shake.turn;
    let turn = DQuat::from_axis_angle(up, yaw)
        * DQuat::from_axis_angle(right, pitch)
        * DQuat::from_axis_angle(forward, roll);
    TransformCameraPose {
        eye: eye.as_vec3().to_array(),
        forward: (turn * forward).as_vec3().to_array(),
        up: (turn * up).as_vec3().to_array(),
        ..pose
    }
}

#[cfg(test)]
#[path = "camera_shake_tests.rs"]
mod tests;
