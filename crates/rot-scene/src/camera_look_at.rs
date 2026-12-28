//! Look At: a Transform camera that keeps its position and turns toward an
//! object every tick.
use glam::{DMat3, DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::SceneError;

/// Turn a Transform camera toward an object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraLookAt {
    /// The object the camera aims at.
    pub target: String,
    /// A point on the target to aim at, in the target's own axes (its
    /// rotation, not its scale).
    #[serde(default, skip_serializing_if = "is_zero_offset")]
    pub offset: [f32; 3],
    /// Seconds for the view to turn most of the way to the target; 0 aims at
    /// once.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damping: f32,
    /// On a perspective camera whose target is a Target Group, change the
    /// field of view to keep every member in view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<crate::camera_fit::GroupFit>,
}

fn is_zero_offset(offset: &[f32; 3]) -> bool {
    *offset == [0.0; 3]
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

impl CameraLookAt {
    pub const MAX_OFFSET: f32 = 10_000.0;
    pub const MAX_DAMPING: f32 = 10.0;

    pub fn new(target: String) -> Self {
        Self {
            target,
            offset: [0.0; 3],
            damping: 0.0,
            fit: None,
        }
    }

    pub fn validate(&self, camera: &str) -> Result<(), SceneError> {
        crate::validate_id(&self.target).map_err(|error| {
            SceneError::Invalid(format!("Camera {camera} Look At target: {error}"))
        })?;
        if !self
            .offset
            .iter()
            .all(|value| value.is_finite() && value.abs() <= Self::MAX_OFFSET)
        {
            return Err(SceneError::Invalid(format!(
                "Camera {camera} Look At offset must be finite and within ±10000."
            )));
        }
        if !(0.0..=Self::MAX_DAMPING).contains(&self.damping) {
            return Err(SceneError::Invalid(format!(
                "Camera {camera} Look At damping must be 0 to 10 seconds."
            )));
        }
        Ok(())
    }

    /// The world point to aim at on a target with this position and rotation.
    pub fn aim_point(&self, position: DVec3, rotation: DQuat) -> DVec3 {
        position + rotation * DVec3::from_array(self.offset.map(f64::from))
    }

    /// How far toward the target the view turns in `dt` seconds: all of the
    /// way without damping, 95% of the way after `damping` seconds.
    pub fn blend(&self, dt: f64) -> f64 {
        if self.damping <= 0.0 {
            1.0
        } else {
            1.0 - (-3.0 * dt / f64::from(self.damping)).exp()
        }
    }
}

/// A rotation whose -Z axis points from `eye` to `point`, with its up as near
/// to world up as possible. Straight up or down, the up comes from `hint`, a
/// rotation the camera had: its up, then its back. `None` when the point is
/// at the eye.
pub fn aim(eye: DVec3, point: DVec3, hint: DQuat) -> Option<DQuat> {
    if (point - eye).length() < 1e-6 {
        return None;
    }
    let forward = (point - eye).try_normalize()?;
    // The first candidate not along the view gives a level right axis.
    let right = [
        DVec3::Y,
        hint * DVec3::Y,
        hint * DVec3::Z,
        DVec3::Z,
        DVec3::X,
    ]
    .into_iter()
    .find_map(|up| {
        let right = forward.cross(up);
        (right.length() > 1e-6).then(|| right.normalize())
    })?;
    let up = right.cross(forward);
    Some(DQuat::from_mat3(&DMat3::from_cols(right, up, -forward)).normalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forward(rotation: DQuat) -> DVec3 {
        rotation * -DVec3::Z
    }

    #[test]
    fn aims_at_the_point_with_world_up_and_no_roll() {
        let eye = DVec3::new(1.0, 2.0, 3.0);
        for point in [
            DVec3::new(5.0, 0.0, -4.0),
            DVec3::new(-3.0, 7.0, 3.0),
            DVec3::new(1.0, 1.0, 10.0),
        ] {
            let rotation = aim(eye, point, DQuat::IDENTITY).unwrap();
            assert!((forward(rotation) - (point - eye).normalize()).length() < 1e-9);
            // No roll: the right axis stays level.
            assert!((rotation * DVec3::X).y.abs() < 1e-9);
            assert!((rotation * DVec3::Y).y > 0.0);
        }
    }

    #[test]
    fn straight_up_and_down_take_their_up_from_the_cameras_rotation() {
        let eye = DVec3::ZERO;
        let turned = DQuat::from_rotation_y(0.7);
        for (point, hint) in [
            (DVec3::new(0.0, 5.0, 0.0), DQuat::IDENTITY),
            (DVec3::new(0.0, -5.0, 0.0), DQuat::IDENTITY),
            (DVec3::new(0.0, 5.0, 0.0), turned),
        ] {
            let rotation = aim(eye, point, hint).unwrap();
            assert!(rotation.is_finite() && rotation.is_normalized());
            assert!((forward(rotation) - point.normalize()).length() < 1e-9);
            // Every axis is a unit vector at right angles to the others.
            let basis = DMat3::from_quat(rotation);
            assert!((basis.determinant() - 1.0).abs() < 1e-9);
        }
        // Looking up from a camera turned about Y keeps that turn: the top of
        // the picture points where the camera's back pointed.
        let rotation = aim(eye, DVec3::Y, turned).unwrap();
        let up = rotation * DVec3::Y;
        assert!((up - turned * DVec3::Z).length() < 1e-9, "{up}");
    }

    #[test]
    fn a_point_at_the_eye_has_no_aim() {
        assert_eq!(aim(DVec3::ONE, DVec3::ONE, DQuat::IDENTITY), None);
        assert_eq!(
            aim(DVec3::ONE, DVec3::ONE + DVec3::splat(1e-9), DQuat::IDENTITY),
            None
        );
    }

    #[test]
    fn the_offset_turns_with_the_target_and_damping_closes_most_of_the_gap() {
        let mut look = CameraLookAt::new("enemy".into());
        look.offset = [0.0, 0.0, -2.0];
        let point = look.aim_point(DVec3::new(1.0, 0.0, 0.0), DQuat::from_rotation_y(FRAC));
        assert!(
            (point - DVec3::new(-1.0, 0.0, 0.0)).length() < 1e-9,
            "{point}"
        );
        assert_eq!(look.blend(1.0 / 60.0), 1.0);
        look.damping = 0.5;
        assert!((look.blend(0.5) - 0.95).abs() < 0.01);
        assert_eq!(look.blend(0.0), 0.0);
    }

    const FRAC: f64 = std::f64::consts::FRAC_PI_2;

    #[test]
    fn written_only_when_set_and_refused_out_of_range() {
        let look = CameraLookAt::new("enemy".into());
        assert_eq!(
            serde_json::to_value(&look).unwrap(),
            serde_json::json!({"target": "enemy"})
        );
        assert!(look.validate("lens").is_ok());
        for bad in [
            CameraLookAt {
                damping: -1.0,
                ..look.clone()
            },
            CameraLookAt {
                damping: 11.0,
                ..look.clone()
            },
            CameraLookAt {
                offset: [f32::NAN, 0.0, 0.0],
                ..look.clone()
            },
            CameraLookAt {
                offset: [0.0, 20_000.0, 0.0],
                ..look.clone()
            },
            CameraLookAt::new(String::new()),
        ] {
            assert!(bad.validate("lens").is_err(), "{bad:?}");
        }
        assert!(serde_json::from_value::<CameraLookAt>(
            serde_json::json!({"target": "enemy", "speed": 1})
        )
        .is_err());
    }
}
