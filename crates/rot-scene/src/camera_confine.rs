//! Confine To: a camera whose position never leaves a box. The box is the
//! named object's, centred on it and turned and scaled with it; its size is
//! the camera's own setting. The camera's position is held inside after
//! everything else that moves it, so it still follows, rides and shakes
//! until it reaches a face, then slides along it.
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::SceneError;

/// Keep a camera's position inside an object's box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraConfine {
    /// The object the box belongs to.
    pub object: String,
    /// The box's width, height and depth in the object's own units.
    pub size: [f32; 3],
}

impl CameraConfine {
    pub const MAX_SIZE: f32 = 100_000.0;

    pub fn new(object: String) -> Self {
        // My choice of a starting box: 20 wide, 10 high and 20 deep.
        Self {
            object,
            size: [20.0, 10.0, 20.0],
        }
    }

    pub fn validate(&self, camera: &str) -> Result<(), SceneError> {
        crate::validate_id(&self.object)
            .map_err(|error| SceneError::Invalid(format!("Camera {camera} Confine To: {error}")))?;
        if !self
            .size
            .iter()
            .all(|value| value.is_finite() && (0.0..=Self::MAX_SIZE).contains(value))
        {
            return Err(SceneError::Invalid(format!(
                "Camera {camera} Confine To size must be 0 to 100000 on each axis."
            )));
        }
        Ok(())
    }

    /// The box in world space: the object's matrix with the size as scale,
    /// so it maps the unit cube from -0.5 to 0.5 onto the box.
    pub fn box_matrix(&self, object: DMat4) -> DMat4 {
        object * DMat4::from_scale(DVec3::from_array(self.size.map(f64::from)))
    }

    /// The nearest point to `eye` inside the box of the object at `object`,
    /// measured in the box's own axes. A box flattened by a zero scale or a
    /// zero size along an axis holds the eye on that face.
    pub fn clamp(&self, eye: DVec3, object: DMat4) -> DVec3 {
        let half = DVec3::from_array(self.size.map(f64::from)) * 0.5;
        // Measure in the object's axes without its scale, then scale the
        // half size, so a flat box is still a box.
        let (scale, rotation, translation) = object.to_scale_rotation_translation();
        if !scale.is_finite() || !rotation.is_finite() || !translation.is_finite() {
            return eye;
        }
        let half = (half * scale).abs();
        let local = rotation.inverse() * (eye - translation);
        let held = local.clamp(-half, half);
        if held == local {
            return eye;
        }
        translation + rotation * held
    }

    /// Whether `eye` is inside the box, allowing `slack` world units.
    pub fn holds(&self, eye: DVec3, object: DMat4, slack: f64) -> bool {
        (self.clamp(eye, object) - eye).length() <= slack
    }
}

/// A confined camera's box at the committed tick, for holding the drawn
/// view, shake and all, inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfineBox {
    /// The camera component.
    pub id: Arc<str>,
    /// The box object's world matrix.
    pub matrix: DMat4,
    pub confine: CameraConfine,
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DQuat;

    #[test]
    fn a_point_outside_is_moved_to_the_nearest_face_in_the_boxs_own_axes() {
        let confine = CameraConfine {
            object: "room".into(),
            size: [10.0, 4.0, 2.0],
        };
        let at = DMat4::from_translation(DVec3::new(100.0, 0.0, 0.0));
        assert_eq!(
            confine.clamp(DVec3::new(100.0, 1.0, 0.5), at),
            DVec3::new(100.0, 1.0, 0.5),
            "inside stays"
        );
        assert_eq!(
            confine.clamp(DVec3::new(120.0, 9.0, -3.0), at),
            DVec3::new(105.0, 2.0, -1.0)
        );
        // Turned a quarter about Y and doubled: the 10 wide side runs along Z.
        let turned = DMat4::from_scale_rotation_translation(
            DVec3::splat(2.0),
            DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
            DVec3::ZERO,
        );
        let held = confine.clamp(DVec3::new(50.0, 0.0, 50.0), turned);
        assert!(
            (held - DVec3::new(2.0, 0.0, 10.0)).length() < 1e-9,
            "{held}"
        );
        assert!(confine.holds(held, turned, 1e-9));
        assert!(!confine.holds(DVec3::new(50.0, 0.0, 50.0), turned, 1e-9));
    }

    #[test]
    fn sizes_and_ids_are_checked_and_the_box_maps_the_unit_cube() {
        let mut confine = CameraConfine::new("room".into());
        assert!(confine.validate("c").is_ok());
        for size in [[-1.0, 1.0, 1.0], [f32::NAN, 1.0, 1.0], [2.0e5, 1.0, 1.0]] {
            confine.size = size;
            assert!(confine.validate("c").is_err(), "{size:?}");
        }
        confine.size = [0.0, 1.0, 1.0];
        assert!(confine.validate("c").is_ok(), "a flat box is allowed");
        confine.object = "bad id!".into();
        assert!(confine.validate("c").is_err());
        let room = CameraConfine {
            object: "room".into(),
            size: [4.0, 2.0, 6.0],
        };
        let matrix = room.box_matrix(DMat4::from_translation(DVec3::X));
        assert_eq!(
            matrix.transform_point3(DVec3::splat(0.5)),
            DVec3::new(3.0, 1.0, 3.0)
        );
    }
}
