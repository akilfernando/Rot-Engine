//! The scene's Wind and how it sways a plant.
//!
//! A plant with a Wind Response leans along the wind by an amount that
//! rises with height above its base and swings with game time:
//!
//! `offset = direction * strength * response * sway * height`
//! `sway = (1 + sin(TAU * speed * time + phase)) / 2`
//!
//! `height` is the world height of the vertex above the mesh's lowest point
//! (its mesh-space minimum Y), and `phase` comes from the bits of the
//! plant's world X and Z ([`phase`]), so neighbours do not sway in step and
//! a plant keeps its phase from frame to frame. The renderer applies this in
//! the vertex stage of the foliage draw and of its shadow passes; `time` is
//! the game's clock, so the sway pauses with the game and repeats in a
//! replay.
use serde::{Deserialize, Serialize};

/// Strength is metres of lean per metre of height at full Wind Response.
pub const MAX_STRENGTH: f32 = 1.0;
/// Speed is sways per second.
pub const MAX_SPEED: f32 = 10.0;
pub const MAX_DIRECTION: f32 = 360.0;

fn default_speed() -> f32 {
    1.0
}

fn is_default_speed(speed: &f32) -> bool {
    *speed == default_speed()
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

/// The scene's Wind. Unset, or with Strength 0, nothing sways.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wind {
    /// Degrees the wind blows toward: 0 is +X, 90 is +Z, like Water's
    /// Direction.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub direction: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub strength: f32,
    #[serde(default = "default_speed", skip_serializing_if = "is_default_speed")]
    pub speed: f32,
}

impl Default for Wind {
    fn default() -> Self {
        Self {
            direction: 0.0,
            strength: 0.0,
            speed: default_speed(),
        }
    }
}

impl Wind {
    pub fn validate(&self) -> Result<(), crate::SceneError> {
        let checks = [
            ("direction", self.direction, -MAX_DIRECTION, MAX_DIRECTION),
            ("strength", self.strength, 0.0, MAX_STRENGTH),
            ("speed", self.speed, 0.0, MAX_SPEED),
        ];
        for (name, value, low, high) in checks {
            if !(low..=high).contains(&value) {
                return Err(crate::SceneError::Invalid(format!(
                    "wind.{name} must be a number from {low} to {high}"
                )));
            }
        }
        Ok(())
    }

    pub fn is_calm(&self) -> bool {
        self.strength == 0.0
    }

    /// The horizontal direction the wind blows toward.
    pub fn heading(&self) -> [f32; 2] {
        let radians = self.direction.to_radians();
        [radians.cos(), radians.sin()]
    }

    /// The sways completed by `time`, less whole ones: in `[0, 1)`. Kept in
    /// `f64` so a long game does not lose precision.
    pub fn turns(&self, time: f32) -> f32 {
        (f64::from(self.speed) * f64::from(time)).rem_euclid(1.0) as f32
    }

    /// The fraction of the full lean a plant with `phase` has at `time`.
    pub fn sway(&self, time: f32, phase: f32) -> f32 {
        sway_at(self.turns(time), phase)
    }

    /// The horizontal offset, in world units per world unit of height above
    /// the base, of a plant with `response` and `phase` at `time`.
    pub fn lean(&self, response: f32, time: f32, phase: f32) -> [f32; 2] {
        let amount = self.strength * response * self.sway(time, phase);
        let [x, z] = self.heading();
        [x * amount, z * amount]
    }
}

/// The fraction of the full lean at `turns` of a sway for a plant with
/// `phase`; the vertex stage of the foliage draw computes the same.
pub fn sway_at(turns: f32, phase: f32) -> f32 {
    (1.0 + (std::f32::consts::TAU * turns + phase).sin()) * 0.5
}

/// A plant's sway phase in radians, in `[0, TAU)`, from the bits of its
/// world X and Z. The vertex stage of the foliage draw computes the same
/// from the plant's model matrix.
pub fn phase(x: f32, z: f32) -> f32 {
    use crate::foliage_cells::mix;
    let hash = mix(mix(z.to_bits() ^ 0x85eb_ca6b).wrapping_add(x.to_bits()));
    (hash >> 8) as f32 / (1u32 << 24) as f32 * std::f32::consts::TAU
}

/// The range of a Foliage group's Wind Response.
pub const RESPONSE_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calm_and_default_wind_save_nothing_and_ranges_hold() {
        assert_eq!(serde_json::to_string(&Wind::default()).unwrap(), "{}");
        let wind = Wind {
            direction: 90.0,
            strength: 0.2,
            speed: 0.5,
        };
        let text = serde_json::to_string(&wind).unwrap();
        assert_eq!(serde_json::from_str::<Wind>(&text).unwrap(), wind);
        for bad in [
            Wind {
                strength: 1.5,
                ..wind
            },
            Wind {
                strength: -0.1,
                ..wind
            },
            Wind {
                speed: 11.0,
                ..wind
            },
            Wind {
                direction: f32::NAN,
                ..wind
            },
            Wind {
                direction: 400.0,
                ..wind
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
        assert!(wind.validate().is_ok());
    }

    #[test]
    fn lean_follows_the_heading_strength_response_and_time() {
        let wind = Wind {
            direction: 90.0,
            strength: 0.4,
            speed: 0.5,
        };
        let [x, z] = wind.lean(0.5, 0.0, std::f32::consts::FRAC_PI_2);
        assert!(x.abs() < 1e-6 && (z - 0.2).abs() < 1e-6, "{x} {z}");
        assert_eq!(wind.lean(0.0, 3.0, 1.0), [0.0, 0.0]);
        assert_eq!(
            Wind {
                strength: 0.0,
                ..wind
            }
            .lean(1.0, 3.0, 1.0),
            [0.0, 0.0]
        );
        // Different phases sway apart; the same time and phase repeat.
        assert_ne!(wind.sway(1.0, 0.0), wind.sway(1.0, 2.0));
        assert_eq!(wind.sway(1.25, 0.3), wind.sway(1.25, 0.3));
        // One period is 1 / speed seconds.
        assert!((wind.sway(0.3, 0.7) - wind.sway(2.3, 0.7)).abs() < 1e-5);
    }
}
