//! The ground under a foot, for Two Bone IK's Stick to Ground: one ray
//! straight down against the committed colliders, skipping sensors and the
//! colliders of the character whose foot it is.
use glam::DVec3;
use rapier3d_f64::geometry::Ray;
use rapier3d_f64::math::Vector;
use rapier3d_f64::pipeline::QueryFilter;

use super::PhysicsState;

impl PhysicsState {
    /// The first solid a ray straight down from `top` meets within
    /// `length`, as its distance and surface normal. `skip` names the
    /// objects whose colliders the ray passes through. A ray that starts
    /// inside a solid finds nothing.
    pub(crate) fn ground_below(
        &self,
        top: DVec3,
        length: f64,
        skip: &dyn Fn(usize) -> bool,
    ) -> Option<(f64, DVec3)> {
        if !top.is_finite() || !length.is_finite() || length <= 0.0 {
            return None;
        }
        let ray = Ray::new(
            Vector::from_array(top.to_array()),
            Vector::new(0.0, -1.0, 0.0),
        );
        let predicate =
            |_, collider: &rapier3d_f64::geometry::Collider| !skip(collider.user_data as usize);
        let filter = QueryFilter::default()
            .exclude_sensors()
            .predicate(&predicate);
        let (_, hit) = self
            .queries(filter)
            .cast_ray_and_get_normal(&ray, length, true)?;
        let normal = DVec3::new(hit.normal.x, hit.normal.y, hit.normal.z);
        (hit.time_of_impact > 1e-9 && normal.is_finite()).then_some((hit.time_of_impact, normal))
    }
}
