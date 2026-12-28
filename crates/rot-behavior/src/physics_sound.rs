//! The ray an occluded Audio Source casts toward the listener. It only
//! reads the query structures: no body wakes, moves or changes.
use glam::DVec3;
use rapier3d_f64::dynamics::RigidBodyHandle;
use rapier3d_f64::geometry::Ray;
use rapier3d_f64::math::Vector;
use rapier3d_f64::pipeline::QueryFilter;

use super::PhysicsState;

impl PhysicsState {
    /// The body an object moves with: its own Rigid Body or Character
    /// Controller, or its nearest ancestor's.
    fn carrying_body(&self, owner: usize, parents: &[Option<usize>]) -> Option<RigidBodyHandle> {
        let mut at = Some(owner);
        while let Some(index) = at {
            if let Some(slot) = self.owner_to_body.get(index).copied().flatten() {
                return self.body_slots.get(slot).map(|slot| slot.handle);
            }
            if let Some(cc) = self.cc_slots.iter().find(|cc| cc.owner_index == index) {
                return Some(cc.body_handle);
            }
            at = parents.get(index).copied().flatten();
        }
        None
    }

    /// Whether a solid collider on one of `layers` lies between `from` and
    /// `to`. Sensors never block, nor do colliders of the `skip` objects
    /// or of the bodies those objects move with, so a source's own car or
    /// the listener's own capsule is not a wall. The ray is cast hollow:
    /// from inside a collider it stops only where it leaves, so a listener
    /// and a source in the same collider are not blocked by it.
    pub(crate) fn sound_blocked(
        &self,
        from: [f32; 3],
        to: [f32; 3],
        layers: u32,
        skip: [Option<usize>; 2],
        parents: &[Option<usize>],
    ) -> bool {
        let from = DVec3::from_array(from.map(f64::from));
        let span = DVec3::from_array(to.map(f64::from)) - from;
        let distance = span.length();
        if layers == 0 || !distance.is_finite() || distance < 1e-3 || !from.is_finite() {
            return false;
        }
        let bodies = skip.map(|owner| owner.and_then(|owner| self.carrying_body(owner, parents)));
        let predicate = |_, collider: &rapier3d_f64::geometry::Collider| {
            let owner = collider.user_data as usize;
            collider.collision_groups().memberships.bits() & layers != 0
                && !skip.contains(&Some(owner))
                && collider
                    .parent()
                    .is_none_or(|body| !bodies.contains(&Some(body)))
        };
        let filter = QueryFilter::default()
            .exclude_sensors()
            .predicate(&predicate);
        let ray = Ray::new(
            Vector::from_array(from.to_array()),
            Vector::from_array((span / distance).to_array()),
        );
        self.queries(filter)
            .cast_ray(&ray, distance, false)
            .is_some()
    }
}
