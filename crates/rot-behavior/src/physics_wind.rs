//! The scene's Wind and Wind Zones push Dynamic bodies whose Rigid Body takes
//! wind. The wind is read at a body's centre of mass as a step begins, as a
//! Force Volume is, and speeds a body up whatever its mass. It goes through
//! the same per-step force list, so nothing of it outlasts the step.
use glam::DVec3;
use rapier3d_f64::math::Vector;
use rot_scene::wind_zone::{WindField, PUSH};

use super::PhysicsState;

impl PhysicsState {
    /// Whether any body takes wind. A scene without one asks no further.
    pub(crate) fn feels_wind(&self) -> bool {
        self.body_slots.iter().any(|slot| slot.wind > 0.0)
    }

    pub(crate) fn apply_wind(&mut self, field: &WindField) {
        if field.is_calm() {
            return;
        }
        for slot in &self.body_slots {
            if slot.wind <= 0.0 || !slot.simulated() {
                continue;
            }
            let Some(body) = self.world.bodies.get_mut(slot.handle) else {
                continue;
            };
            let mass = body.mass();
            if !mass.is_normal() {
                continue;
            }
            let centre = body.center_of_mass();
            let wind = field.at([centre.x as f32, centre.y as f32, centre.z as f32]);
            let push = DVec3::from_array(wind.map(f64::from))
                * f64::from(PUSH)
                * f64::from(slot.wind)
                * mass;
            if push == DVec3::ZERO || !push.is_finite() {
                continue;
            }
            // Wakes a body the wind reaches, as a Force Volume does.
            body.add_force(Vector::new(push.x, push.y, push.z), true);
            self.bodies_with_forces.push(slot.handle);
        }
    }
}
