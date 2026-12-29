//! What stands between the camera and a Canvas in the world. The pointer
//! moves between ticks, on the thread that draws, so each frame carries the
//! colliders it may meet: only those within a canvas's Reach, and none in a
//! scene without a canvas that takes the pointer.
use glam::DVec3;
use rapier3d_f64::geometry::{Aabb, BoundingVolume, Ray, SharedShape};
use rapier3d_f64::math::{Pose, Vector};
use rapier3d_f64::parry::query::RayCast;
use rot_scene::game_ui::world::{UiRayBlocker, UiWorldFrame};
use std::sync::Arc;

use super::PhysicsState;

struct Solid {
    shape: SharedShape,
    pose: Pose,
    bounds: Aabb,
    layers: u32,
}

/// The solid colliders near this frame's canvases, where the tick left them.
struct Solids(Vec<Solid>);

impl std::fmt::Debug for Solids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} colliders", self.0.len())
    }
}

impl UiRayBlocker for Solids {
    fn blocks(&self, origin: DVec3, direction: DVec3, distance: f64, layers: u32) -> bool {
        let start = Vector::from_array(origin.to_array());
        let ray = Ray::new(start, Vector::from_array(direction.to_array()));
        self.0.iter().any(|solid| {
            solid.layers & layers != 0
                && solid.bounds.intersects_local_ray(&ray, distance)
                && !solid.shape.contains_point(&solid.pose, start)
                && solid
                    .shape
                    .cast_ray(&solid.pose, &ray, distance, true)
                    .is_some()
        })
    }
}

impl PhysicsState {
    /// The colliders between any camera and the canvases it may reach.
    pub(crate) fn ui_blocker(&self, canvases: &UiWorldFrame) -> Option<Arc<dyn UiRayBlocker>> {
        // The pointer's ray starts within Reach of where it meets a canvas,
        // so all of it is within that of the canvas's box.
        let near: Vec<Aabb> = canvases
            .shown()
            .filter(|(_, canvas, _)| canvas.takes_pointer() && canvas.settings.blocked_by != 0)
            .map(|(_, canvas, object)| {
                let center = object.w_axis.truncate();
                let scale = object
                    .x_axis
                    .truncate()
                    .length()
                    .max(object.y_axis.truncate().length());
                let [width, height] = canvas.settings.size.map(f64::from);
                let far = f64::from(canvas.settings.reach) + width.hypot(height) * 0.5 * scale;
                Aabb::from_half_extents(
                    Vector::from_array(center.to_array()),
                    Vector::new(far, far, far),
                )
            })
            .collect();
        if near.is_empty() {
            return None;
        }
        let solids: Vec<_> = self
            .world
            .colliders
            .iter()
            .map(|(_, collider)| collider)
            .filter(|collider| collider.is_enabled() && !collider.is_sensor())
            .filter_map(|collider| {
                let bounds = collider.compute_aabb();
                near.iter()
                    .any(|near| near.intersects(&bounds))
                    .then(|| Solid {
                        shape: collider.shared_shape().clone(),
                        pose: *collider.position(),
                        bounds,
                        layers: collider.collision_groups().memberships.bits(),
                    })
            })
            .collect();
        (!solids.is_empty()).then(|| Arc::new(Solids(solids)) as Arc<dyn UiRayBlocker>)
    }
}

#[cfg(test)]
#[path = "physics_ui_tests.rs"]
mod tests;
