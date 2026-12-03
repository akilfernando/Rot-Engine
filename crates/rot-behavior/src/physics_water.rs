//! Water lifts Dynamic bodies. Before each fixed step, a body whose centre
//! of mass is over a Water with Buoyancy above 0 gets an upward force for
//! the fraction of its height below the surface, and a drag against its
//! velocity and spin while it is in the water. At Buoyancy 1 any body
//! floats half submerged; below 0.5 it sinks.
//!
//! The forces go through the same per-step force list as script forces, so
//! they are cleared after the step and covered by the rollback clone.
use glam::{DMat4, DVec3};
use rapier3d_f64::math::Vector;
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::water::Water;
use rot_scene::RigidBodyType;

use super::PhysicsState;

/// The water a body's centre is over: the highest surface wins.
struct Surface {
    height: f64,
    buoyancy: f64,
    drag: f64,
}

fn water_of(scene: &ComponentScene, owner: usize) -> Option<&Water> {
    scene
        .objects
        .get(owner)?
        .components
        .iter()
        .find_map(|c| match (&c.kind, c.enabled) {
            (Component::Water(water), true) if water.buoyancy > 0.0 => Some(water),
            _ => None,
        })
}

/// The surface over world point `at`, if any Water covers it. The test is
/// in each water object's own space, so a moved, turned or scaled pond
/// works.
fn surface_at(
    scene: &ComponentScene,
    world_matrices: &[DMat4],
    owners: &[usize],
    at: DVec3,
    time: f32,
) -> Option<Surface> {
    let mut best: Option<Surface> = None;
    for &owner in owners {
        let (Some(water), Some(matrix)) = (water_of(scene, owner), world_matrices.get(owner))
        else {
            continue;
        };
        let local = matrix.inverse().transform_point3(at);
        let [width, depth] = water.size.map(|side| f64::from(side) * 0.5);
        if !(local.x.abs() <= width && local.z.abs() <= depth) {
            continue;
        }
        let height = matrix.w_axis.y + f64::from(water.height_at(at.x as f32, at.z as f32, time));
        if best.as_ref().is_none_or(|best| height > best.height) {
            best = Some(Surface {
                height,
                buoyancy: f64::from(water.buoyancy),
                drag: f64::from(water.drag),
            });
        }
    }
    best
}

impl PhysicsState {
    /// Adds this step's water forces. `time` is the Play clock the water
    /// shader draws with this tick. Costs nothing without a buoyant Water.
    pub(crate) fn apply_water(
        &mut self,
        scene: &ComponentScene,
        world_matrices: &[DMat4],
        time: f32,
    ) {
        if self.waters.is_empty() {
            return;
        }
        let gravity = self.world.gravity;
        for slot in &self.body_slots {
            if slot.body_type != RigidBodyType::Dynamic || slot.driven {
                continue;
            }
            let Some(body) = self.world.bodies.get(slot.handle) else {
                continue;
            };
            let mass = body.mass();
            if body.is_sleeping() || mass.is_nan() || mass <= 0.0 {
                continue;
            }
            let (mut bottom, mut top) = (f64::INFINITY, f64::NEG_INFINITY);
            for &handle in body.colliders() {
                let Some(collider) = self.world.colliders.get(handle) else {
                    continue;
                };
                if collider.is_sensor() {
                    continue;
                }
                let aabb = collider.compute_aabb();
                bottom = bottom.min(aabb.mins.y);
                top = top.max(aabb.maxs.y);
            }
            if top <= bottom {
                continue;
            }
            let centre = body.center_of_mass();
            let Some(surface) = surface_at(
                scene,
                world_matrices,
                &self.waters,
                DVec3::new(centre.x, centre.y, centre.z),
                time,
            ) else {
                continue;
            };
            let submerged = ((surface.height - bottom) / (top - bottom)).clamp(0.0, 1.0);
            if submerged <= 0.0 {
                continue;
            }
            let lift =
                -gravity * (body.gravity_scale() * surface.buoyancy * 2.0 * mass * submerged);
            let slow = surface.drag * submerged;
            let force = lift - body.linvel() * (slow * mass);
            // Torque through the body's inertia, so spin slows at the same
            // rate as speed whatever the body's shape and size.
            let torque = body.mass_properties().effective_angular_inertia() * body.angvel() * -slow;
            let Some(body) = self.world.bodies.get_mut(slot.handle) else {
                continue;
            };
            body.add_force(Vector::new(force.x, force.y, force.z), true);
            body.add_torque(torque, true);
            self.bodies_with_forces.push(slot.handle);
        }
    }
}

#[cfg(test)]
#[path = "physics_water_tests.rs"]
mod tests;
