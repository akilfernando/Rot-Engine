//! Moves and rays for `on_predict`: read-only looks at the physics world
//! that may be repeated any number of times in a tick.
//!
//! They meet what stands still and what is Kinematic, other characters
//! included, where it is now. They go through Dynamic bodies and loose
//! bones, which are somewhere else in every game, and through the object's own colliders,
//! which stay where the object was while its steps run again.
use std::sync::Arc;

use rapier3d_f64::geometry::{Collider, Ray};
use rapier3d_f64::math::Vector;
use rapier3d_f64::pipeline::QueryFilter;
use rot_scene::component_scene::ObjectHierarchy;
use rot_scene::RigidBodyType;

use super::{CharacterMoveResult, PhysicsHit, PhysicsState};

/// Whose steps ask, and what hangs from what.
pub(crate) struct Asker {
    pub(crate) owner: usize,
    pub(crate) hierarchy: Arc<ObjectHierarchy>,
}

impl PhysicsState {
    /// Whether the asker's steps go through a collider: one of its own or
    /// of an object below it, or one on a body authored Dynamic, also where
    /// another game simulates that body.
    fn passes(&self, asker: &Asker, collider: &Collider) -> bool {
        let mut index = Some(collider.user_data as usize);
        while let Some(at) = index {
            if at == asker.owner {
                return true;
            }
            index = asker.hierarchy.parents.get(at).copied().flatten();
        }
        collider
            .parent()
            .and_then(|body| self.world.bodies.get(body))
            // A body's user data is its object's place from 1.
            .and_then(|body| (body.user_data as usize).checked_sub(1))
            .and_then(|owner| self.owner_to_body.get(owner).copied().flatten())
            .is_some_and(|slot| {
                let slot = &self.body_slots[slot];
                slot.body_type == RigidBodyType::Dynamic || slot.loose
            })
    }

    /// The Character Controller in this world on the object `owner`.
    pub(crate) fn controller_of(&self, owner: usize) -> Option<&str> {
        self.cc_slots
            .iter()
            .find(|slot| slot.owner_index == owner)
            .map(|slot| slot.component_id.as_str())
    }

    /// Where a character at `place` gets to by `delta`. Nothing in the
    /// world changes.
    pub(crate) fn predict_move(
        &self,
        component_id: &str,
        place: [f64; 3],
        rotation: [f64; 4],
        delta: [f64; 3],
        dt: f64,
        asker: &Asker,
    ) -> Result<CharacterMoveResult, String> {
        let passes = |collider: &Collider| self.passes(asker, collider);
        self.move_character_past(component_id, place, rotation, delta, dt, Some(&passes))
    }

    /// The first solid a ray meets. `direction` has length 1.
    pub(crate) fn predict_ray(
        &self,
        origin: [f64; 3],
        direction: [f64; 3],
        max_distance: f64,
        asker: &Asker,
    ) -> Option<PhysicsHit> {
        let ray = Ray::new(Vector::from_array(origin), Vector::from_array(direction));
        let solid = |_, collider: &Collider| !self.passes(asker, collider);
        let filter = QueryFilter::default().exclude_sensors().predicate(&solid);
        let (handle, hit) =
            self.queries(filter)
                .cast_ray_and_get_normal(&ray, max_distance, true)?;
        let point = ray.point_at(hit.time_of_impact);
        Some(PhysicsHit {
            owner_index: self.world.colliders.get(handle)?.user_data as usize,
            distance: hit.time_of_impact,
            point: [point.x, point.y, point.z],
            normal: [hit.normal.x, hit.normal.y, hit.normal.z],
            is_sensor: false,
        })
    }
}

#[cfg(test)]
impl PhysicsState {
    /// Everything a move could have changed, to compare before and after.
    pub(crate) fn fingerprint(&self) -> String {
        let bodies = self.world.bodies.iter().map(|(handle, body)| {
            let pose = (*body.position(), *body.next_position());
            format!(
                "{handle:?} {pose:?} {:?} {:?}",
                body.linvel(),
                body.is_sleeping()
            )
        });
        let colliders = self.world.colliders.iter();
        let colliders = colliders.map(|(handle, at)| format!("{handle:?} {:?}", at.position()));
        let characters = self.cc_slots.iter().map(|slot| {
            format!(
                "{} {} {}",
                slot.component_id, slot.grounded, slot.is_sliding
            )
        });
        let lines: Vec<_> = bodies.chain(colliders).chain(characters).collect();
        format!("{} events\n{}", self.pending_events.len(), lines.join("\n"))
    }
}
