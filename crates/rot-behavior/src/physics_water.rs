//! Water lifts Dynamic bodies. Before each fixed step, a body whose centre
//! of mass is over a Water with Buoyancy above 0 floats on nine points:
//! its colliders' bounds, in the body's own space, are cut into three by
//! three cells, and each cell is lifted for the part of it below the
//! waves at that cell, at that cell. A tilted body gets more lift on its
//! lower side, so it turns back toward level; a long one tilts with the
//! waves under it. Drag acts against its velocity and spin while it is in
//! the water. At Buoyancy 1 any body floats half submerged; below 0.5 it
//! sinks.
//!
//! The forces go through the same per-step force list as script forces, so
//! they are cleared after the step and covered by the rollback clone.
use glam::{DMat4, DVec3};
use rapier3d_f64::math::Vector;
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::water::Water;
use rot_scene::RigidBodyType;

use super::PhysicsState;

/// Cells along each of the two cut axes: nine points a body.
const CUTS: usize = 3;
const CELLS: usize = CUTS * CUTS;

/// A Water that lifts bodies this tick, with its placement.
struct Pond<'a> {
    water: &'a Water,
    /// The surface's rest height in the world.
    level: f64,
    /// Into the water object's own space, for the rectangle test.
    inverse: DMat4,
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

/// The water whose rectangle covers world point `at`, if any: the one
/// whose surface there is highest. The test is in each water object's own
/// space, so a moved, turned or scaled pond works.
fn pond_at<'a>(ponds: &'a [Pond<'a>], at: DVec3, time: f32) -> Option<&'a Pond<'a>> {
    let mut best: Option<(f64, &Pond)> = None;
    for pond in ponds {
        let local = pond.inverse.transform_point3(at);
        let [width, depth] = pond.water.size.map(|side| f64::from(side) * 0.5);
        if !(local.x.abs() <= width && local.z.abs() <= depth) {
            continue;
        }
        let height = pond.surface(at.x, at.z, time);
        if best.is_none_or(|(best, _)| height > best) {
            best = Some((height, pond));
        }
    }
    best.map(|(_, pond)| pond)
}

impl Pond<'_> {
    /// The surface's world height over `x`, `z`.
    fn surface(&self, x: f64, z: f64, time: f32) -> f64 {
        self.level + f64::from(self.water.height_at(x as f32, z as f32, time))
    }
}

/// The axes, in the body's own space, that the bounds are cut along: the
/// two longest. The shortest stays whole; on a tie Y stays whole first,
/// then Z, so a cube or a ball is cut in X and Z like a flat box.
fn cut_axes(half: Vector) -> [usize; 2] {
    let whole = if half.y <= half.x && half.y <= half.z {
        1
    } else if half.z <= half.x {
        2
    } else {
        0
    };
    match whole {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    }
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
        // Read every tick, so a Buoyancy changed during Play counts at once.
        let ponds: Vec<Pond> = self
            .waters
            .iter()
            .filter_map(|&owner| {
                let water = water_of(scene, owner)?;
                let matrix = world_matrices.get(owner)?;
                Some(Pond {
                    water,
                    level: matrix.w_axis.y,
                    inverse: matrix.inverse(),
                })
            })
            .collect();
        if ponds.is_empty() {
            return;
        }
        let gravity = self.world.gravity;
        let up = -gravity;
        let axes = [Vector::X, Vector::Y, Vector::Z];
        for slot in &self.body_slots {
            if slot.body_type != RigidBodyType::Dynamic || slot.driven {
                continue;
            }
            let Some(body) = self.world.bodies.get(slot.handle) else {
                continue;
            };
            let mass = body.mass();
            if mass.is_nan() || mass <= 0.0 {
                continue;
            }
            // A sleeping body is tested too: one that slept on the bottom
            // while Buoyancy was 0 rises when it is raised. Lift wakes it.
            let centre = body.center_of_mass();
            let Some(pond) = pond_at(&ponds, DVec3::new(centre.x, centre.y, centre.z), time) else {
                continue;
            };
            // The colliders' bounds in the body's own space.
            let (mut low, mut high) = (
                Vector::splat(f64::INFINITY),
                Vector::splat(f64::NEG_INFINITY),
            );
            for &handle in body.colliders() {
                let Some(collider) = self.world.colliders.get(handle) else {
                    continue;
                };
                let Some(placed) = collider.position_wrt_parent() else {
                    continue;
                };
                if collider.is_sensor() {
                    continue;
                }
                let aabb = collider.shape().compute_aabb(placed);
                low = low.min(aabb.mins);
                high = high.max(aabb.maxs);
            }
            if !(high.y > low.y && high.x >= low.x && high.z >= low.z) {
                continue;
            }
            let pose = body.position();
            let middle = (low + high) * 0.5;
            let half = (high - low) * 0.5;
            let cut = cut_axes(half);
            let mut cell_half = half;
            cell_half[cut[0]] /= CUTS as f64;
            cell_half[cut[1]] /= CUTS as f64;
            // How far a cell reaches above and below its centre in the
            // world, as turned: its full height when the body is level or
            // upside down.
            let reach: f64 = axes
                .iter()
                .enumerate()
                .map(|(axis, &direction)| (pose.rotation * direction).y.abs() * cell_half[axis])
                .sum();
            let reach = reach.max(f64::EPSILON);
            let share =
                body.gravity_scale() * f64::from(pond.water.buoyancy) * 2.0 * mass / CELLS as f64;
            let (mut force, mut torque, mut submerged) = (Vector::ZERO, Vector::ZERO, 0.0);
            for a in 0..CUTS {
                for b in 0..CUTS {
                    let mut local = middle;
                    local[cut[0]] += (a as f64 - 1.0) * 2.0 * cell_half[cut[0]];
                    local[cut[1]] += (b as f64 - 1.0) * 2.0 * cell_half[cut[1]];
                    let at = pose.transform_point(local);
                    let surface = pond.surface(at.x, at.z, time);
                    let under = ((surface - (at.y - reach)) / (2.0 * reach)).clamp(0.0, 1.0);
                    if under <= 0.0 {
                        continue;
                    }
                    submerged += under;
                    let lift = up * (share * under);
                    force += lift;
                    torque += (at - centre).cross(lift);
                }
            }
            if submerged <= 0.0 {
                continue;
            }
            // Drag as before: by the share of the body under water.
            let slow = f64::from(pond.water.drag) * submerged / CELLS as f64;
            force -= body.linvel() * (slow * mass);
            // Torque through the body's inertia, so spin slows at the same
            // rate as speed whatever the body's shape and size.
            torque += body.mass_properties().effective_angular_inertia() * body.angvel() * -slow;
            let Some(body) = self.world.bodies.get_mut(slot.handle) else {
                continue;
            };
            body.add_force(force, true);
            body.add_torque(torque, true);
            self.bodies_with_forces.push(slot.handle);
        }
    }
}

#[cfg(test)]
#[path = "physics_water_tests.rs"]
mod tests;
