//! Frozen axes for velocities written by scripts or carried over a rebuild.
//!
//! Rapier masks forces and impulses on locked axes but not `set_linvel` or
//! `set_angvel`, so those writes pass through here first.

use rapier3d_f64::dynamics::LockedAxes;
use rapier3d_f64::math::Vector;

fn pick(axes: LockedAxes, locked: LockedAxes, value: f64) -> f64 {
    if axes.contains(locked) {
        0.0
    } else {
        value
    }
}

/// `linear` with the components of frozen translation axes set to zero.
pub(super) fn mask_linear(axes: LockedAxes, linear: Vector) -> Vector {
    Vector::new(
        pick(axes, LockedAxes::TRANSLATION_LOCKED_X, linear.x),
        pick(axes, LockedAxes::TRANSLATION_LOCKED_Y, linear.y),
        pick(axes, LockedAxes::TRANSLATION_LOCKED_Z, linear.z),
    )
}

/// `angular` with the components of frozen rotation axes set to zero.
pub(super) fn mask_angular(axes: LockedAxes, angular: Vector) -> Vector {
    Vector::new(
        pick(axes, LockedAxes::ROTATION_LOCKED_X, angular.x),
        pick(axes, LockedAxes::ROTATION_LOCKED_Y, angular.y),
        pick(axes, LockedAxes::ROTATION_LOCKED_Z, angular.z),
    )
}
