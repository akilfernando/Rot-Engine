//! Fit Group: a camera whose target is a Target Group's object widens and
//! narrows its view, between a minimum and a maximum, so every member and
//! the room around it stays in view. An orthographic 2D follow changes its
//! vertical size; a perspective Look At changes its field of view. The
//! change is damped like the follow and the turn.
use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

use crate::camera_follow_2d::FollowPlane;
use crate::target_group::MemberPlace;
use crate::SceneError;

/// The width over height a view without its own aspect ratio is fitted
/// for, since its window can be any shape.
pub const ADAPTIVE_ASPECT: f64 = 16.0 / 9.0;

/// Fit the view to the target's Target Group.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupFit {
    /// The smallest vertical size, or field of view in degrees.
    pub min: f32,
    /// The largest vertical size, or field of view in degrees.
    pub max: f32,
    /// World units kept clear beyond each member's radius.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub margin: f32,
    /// Seconds to cover 95% of a change; 0 keeps up at once.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damping: f32,
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

impl GroupFit {
    pub const MAX_MARGIN: f32 = 10_000.0;
    pub const MAX_DAMPING: f32 = 10.0;
    /// The vertical sizes an orthographic fit may use.
    pub const SIZE: (f32, f32) = (0.01, 10_000.0);
    /// The fields of view, in degrees, a perspective fit may use.
    pub const FOV: (f32, f32) = (10.0, 120.0);

    pub fn new(min: f32, max: f32) -> Self {
        Self {
            min,
            max,
            margin: 1.0,
            damping: 0.5,
        }
    }

    /// Check the limits against `(low, high)`, the range of the value fitted.
    pub fn validate(&self, camera: &str, (low, high): (f32, f32)) -> Result<(), SceneError> {
        let within =
            |value: f32, low: f32, high: f32| value.is_finite() && (low..=high).contains(&value);
        if !within(self.min, low, high) || !within(self.max, low, high) || self.min > self.max {
            return Err(SceneError::Invalid(format!(
                "Camera {camera} Fit Group needs a minimum at or below the maximum, both {low} to {high}."
            )));
        }
        if !within(self.margin, 0.0, Self::MAX_MARGIN)
            || !within(self.damping, 0.0, Self::MAX_DAMPING)
        {
            return Err(SceneError::Invalid(format!(
                "Camera {camera} Fit Group needs a margin of 0 to 10000 and damping of 0 to 10 seconds."
            )));
        }
        Ok(())
    }

    /// One fixed tick of `dt` seconds from `from` toward `goal`.
    pub fn step(&self, from: f64, goal: f64, dt: f64) -> f64 {
        let share = if self.damping <= 0.0 {
            1.0
        } else {
            1.0 - (-3.0 * dt / f64::from(self.damping)).exp()
        };
        from + (goal - from) * share
    }

    fn limit(&self, value: f64) -> f64 {
        value.clamp(f64::from(self.min), f64::from(self.max))
    }

    /// The vertical size that keeps every member, its radius and the margin
    /// inside an orthographic view centred on `centre` in `plane`, at most
    /// `cap` (what level bounds hold), within the limits.
    pub fn orthographic_size(
        &self,
        plane: &FollowPlane,
        centre: DVec2,
        aspect: f64,
        members: &[MemberPlace],
        cap: Option<f64>,
    ) -> f64 {
        let margin = f64::from(self.margin);
        let half = members
            .iter()
            .map(|member| {
                let gap = (plane.project(member.position) - centre).abs();
                let room = member.radius + margin;
                (gap.y + room).max((gap.x + room) / aspect)
            })
            .fold(0.0, f64::max);
        let wanted = half * 2.0;
        self.limit(cap.map_or(wanted, |cap| wanted.min(cap)))
    }

    /// The vertical field of view, in degrees, that keeps every member, its
    /// radius and the margin inside a perspective view from `eye` turned by
    /// `rotation`, within the limits. A member behind the camera or around
    /// it takes the maximum.
    pub fn field_of_view(
        &self,
        eye: DVec3,
        rotation: DQuat,
        aspect: f64,
        members: &[MemberPlace],
    ) -> f64 {
        let margin = f64::from(self.margin);
        let widest = f64::from(Self::FOV.1).to_radians() * 0.5;
        let inverse = rotation.inverse();
        let half = members
            .iter()
            .map(|member| {
                let offset = member.position - eye;
                let local = inverse * offset;
                let depth = -local.z;
                let distance = offset.length();
                let room = member.radius + margin;
                if depth <= 1e-6 || room >= distance {
                    return widest;
                }
                let pad = (room / distance).asin();
                let up = (local.y.abs() / depth).atan() + pad;
                let across =
                    ((local.x.abs() / depth).atan() + pad).min(std::f64::consts::FRAC_PI_2 - 1e-3);
                // The vertical angle that shows this much across.
                let across = (across.tan() / aspect).atan();
                up.max(across)
            })
            .fold(0.0, f64::max);
        self.limit((half * 2.0).to_degrees())
    }
}

#[cfg(test)]
#[path = "camera_fit_tests.rs"]
mod tests;
