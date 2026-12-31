//! Breakables: which objects a step hit hard enough to break, and how their
//! pieces set off. The step that finds a hit hands the hitting body back what
//! the object could not take; the next tick swaps the object for its pieces
//! (`component_breaks.rs`).
use std::collections::{BTreeMap, HashMap, VecDeque};

use rapier3d_f64::dynamics::RigidBodyHandle;
use rapier3d_f64::geometry::ColliderHandle;
use rapier3d_f64::math::Vector;
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};

use super::{contact_details, ContactDetails, PhysicsState};

/// An enabled Breakable on an active object, in scene order.
#[derive(Clone, Debug)]
struct Slot {
    component_id: String,
    owner: usize,
    strength: f64,
    body: Option<usize>,
    /// The Colliders that break it: its object's and its children's, up to
    /// the next Rigid Body.
    colliders: Vec<ColliderHandle>,
}

/// What broke an object, as its scripts hear it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hit {
    /// Its normal points into the object that breaks.
    pub(crate) contact: ContactDetails,
    /// The object that hit it, unless that has gone.
    pub(crate) other: Option<usize>,
}

/// An object that breaks in the next tick with room for its pieces.
#[derive(Clone, Debug)]
pub(crate) struct Break {
    pub(crate) component_id: String,
    pub(crate) owner: usize,
    /// `None` when a script broke it.
    pub(crate) hit: Option<Hit>,
    /// How it moved and spun before the hit; as it moves now without one.
    before: Option<(Vector, Vector)>,
}

/// How the pieces of one object set off, by their Rigid Body component IDs.
pub(crate) struct Launch {
    pub(crate) bodies: Vec<String>,
    /// The broken object's own motion and what it turned about, or `None`
    /// for pieces that start still.
    pub(crate) motion: Option<Motion>,
    /// Where it was hit, and the impulse it took: its Strength.
    pub(crate) push: Option<([f64; 3], [f64; 3])>,
}

#[derive(Clone, Copy)]
pub(crate) struct Motion {
    linear: Vector,
    angular: Vector,
    centre: Vector,
}

/// What one tick did about breaks, applied when it commits.
#[derive(Default)]
pub(crate) struct BreakPlan {
    /// The Breakables dealt with, by component ID.
    pub(crate) taken: Vec<String>,
    pub(crate) launches: Vec<Launch>,
    /// When each new set of pieces goes, in game seconds, and its root.
    pub(crate) lasts: Vec<(f64, String)>,
    /// Pieces that went this tick.
    pub(crate) expired: Vec<String>,
}

impl BreakPlan {
    pub(crate) fn is_empty(&self) -> bool {
        self.taken.is_empty() && self.expired.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Breakables {
    slots: Vec<Slot>,
    /// In the order they broke; those of one step in scene order.
    waiting: VecDeque<Break>,
    lasts: Vec<(f64, String)>,
}

impl PhysicsState {
    pub(super) fn find_breakables(&mut self, scene: &ComponentScene, hierarchy: &ObjectHierarchy) {
        let mut slots = Vec::new();
        let mut by_owner = HashMap::new();
        for (owner, object) in scene.objects.iter().enumerate() {
            if !hierarchy.effectively_enabled[owner] {
                continue;
            }
            for component in object.components.iter().filter(|part| part.enabled) {
                if let Component::Breakable(breakable) = &component.kind {
                    by_owner.insert(owner, slots.len());
                    slots.push(Slot {
                        component_id: component.id.clone(),
                        owner,
                        strength: f64::from(breakable.strength),
                        body: None,
                        colliders: Vec::new(),
                    });
                    break;
                }
            }
        }
        if slots.is_empty() {
            return;
        }
        let mut colliders: Vec<_> = self
            .collider_to_owner
            .iter()
            .filter(|(handle, _)| {
                self.world
                    .colliders
                    .get(**handle)
                    .is_some_and(|collider| !collider.is_sensor())
            })
            .map(|(&handle, &owner)| (owner, handle.into_raw_parts(), handle))
            .collect();
        colliders.sort_unstable_by_key(|&(owner, raw, _)| (owner, raw));
        for (owner, _, handle) in colliders {
            let mut at = Some(owner);
            while let Some(object) = at {
                if let Some(&slot) = by_owner.get(&object) {
                    slots[slot].colliders.push(handle);
                    break;
                }
                if self.owner_to_body[object].is_some() {
                    break;
                }
                at = hierarchy.parents[object];
            }
        }
        for slot in &mut slots {
            let mut at = Some(slot.owner);
            while let Some(object) = at {
                slot.body = self.owner_to_body[object];
                if slot.body.is_some() {
                    break;
                }
                at = hierarchy.parents[object];
            }
        }
        self.breakables.slots = slots;
    }

    pub(super) fn has_breakables(&self) -> bool {
        !self.breakables.slots.is_empty()
    }

    /// Whether something waits to break, or pieces wait to go, whatever the
    /// time.
    pub(crate) fn holds_breaks(&self) -> bool {
        !self.breakables.waiting.is_empty() || !self.breakables.lasts.is_empty()
    }

    /// Whether the tick that starts at `time` has something to break or
    /// pieces to take away.
    pub(crate) fn breaks_due(&self, time: f64) -> bool {
        !self.breakables.waiting.is_empty()
            || self.breakables.lasts.iter().any(|(due, _)| *due <= time)
    }

    pub(crate) fn waiting_breaks(&self) -> impl ExactSizeIterator<Item = &Break> {
        self.breakables.waiting.iter()
    }

    /// Pieces whose time is up, in the order they were made.
    pub(crate) fn expired_pieces(&self, time: f64) -> Vec<String> {
        self.breakables
            .lasts
            .iter()
            .filter(|(due, _)| *due <= time)
            .map(|(_, root)| root.clone())
            .collect()
    }

    /// Whether this Breakable can still break: it is on and not broken yet.
    pub(crate) fn can_break(&self, component_id: &str) -> bool {
        self.breakables
            .slots
            .iter()
            .any(|slot| slot.component_id == component_id)
            && !self.is_waiting(component_id)
    }

    fn is_waiting(&self, component_id: &str) -> bool {
        self.breakables
            .waiting
            .iter()
            .any(|waiting| waiting.component_id == component_id)
    }

    /// `Breakable:break_now()`: break without a hit.
    pub(crate) fn request_breaks(&mut self, component_ids: &[String]) {
        for id in component_ids {
            if !self.can_break(id) {
                continue;
            }
            let slot = self
                .breakables
                .slots
                .iter()
                .find(|slot| slot.component_id == *id)
                .expect("checked Breakable");
            let owner = slot.owner;
            self.breakables.waiting.push_back(Break {
                component_id: id.clone(),
                owner,
                hit: None,
                before: None,
            });
        }
    }

    /// How each Breakable's body moves before a step, by slot.
    pub(super) fn breakables_before(&self) -> Vec<Option<(Vector, Vector)>> {
        self.breakables
            .slots
            .iter()
            .map(|slot| {
                let body = self.world.bodies.get(self.body_slots[slot.body?].handle)?;
                Some((body.linvel(), body.angvel()))
            })
            .collect()
    }

    /// Find what the step just taken broke: the strongest contact of each
    /// Breakable, resting ones too, against its Strength.
    pub(super) fn find_breaks(&mut self, before: &[Option<(Vector, Vector)>]) {
        struct Found {
            slot: usize,
            hit: Hit,
            other: Option<RigidBodyHandle>,
        }
        let mut found = Vec::new();
        for (index, slot) in self.breakables.slots.iter().enumerate() {
            // The game that controls an object is the one that breaks it.
            if slot.body.is_some_and(|body| self.body_slots[body].driven)
                || self.is_waiting(&slot.component_id)
            {
                continue;
            }
            let mut strongest: Option<(f64, usize, ColliderHandle, ColliderHandle)> = None;
            for &own in &slot.colliders {
                for pair in self.world.narrow_phase.contact_pairs_with(own) {
                    let impulse = pair.total_impulse_magnitude();
                    if impulse <= slot.strength {
                        continue;
                    }
                    let other = if pair.collider1 == own {
                        pair.collider2
                    } else {
                        pair.collider1
                    };
                    let owner = self
                        .collider_to_owner
                        .get(&other)
                        .copied()
                        .unwrap_or(usize::MAX);
                    // The first in scene order of two equal hits.
                    if strongest.is_none_or(|(most, first, ..)| {
                        impulse > most || impulse == most && owner < first
                    }) {
                        strongest = Some((impulse, owner, own, other));
                    }
                }
            }
            let Some((_, _, own, other)) = strongest else {
                continue;
            };
            let Some(pair) = self.world.narrow_phase.contact_pair(own, other) else {
                continue;
            };
            let Some(mut contact) = contact_details(&self.world.colliders, pair) else {
                continue;
            };
            if pair.collider1 != own {
                contact.normal = contact.normal.map(|axis| -axis);
            }
            found.push(Found {
                slot: index,
                hit: Hit {
                    contact,
                    other: self.collider_to_owner.get(&other).copied(),
                },
                other: self
                    .world
                    .colliders
                    .get(other)
                    .and_then(|collider| collider.parent()),
            });
        }
        if found.is_empty() {
            return;
        }
        let breaking: Vec<RigidBodyHandle> = found
            .iter()
            .filter_map(|found| {
                let slot = &self.breakables.slots[found.slot];
                let body = &self.body_slots[slot.body?];
                (body.owner_index == slot.owner).then_some(body.handle)
            })
            .collect();
        for Found {
            slot: index,
            hit,
            other,
        } in found
        {
            let slot = &self.breakables.slots[index];
            // The object took its Strength and gave way: what hit it, and a
            // body it was only a part of, keep the rest.
            let rest =
                Vector::from_array(hit.contact.normal) * (hit.contact.impulse - slot.strength);
            let own = slot.body.map(|body| self.body_slots[body].handle);
            for (handle, rest) in [(other, rest), (own, -rest)] {
                let Some(handle) = handle.filter(|handle| !breaking.contains(handle)) else {
                    continue;
                };
                if let Some(body) = self.world.bodies.get_mut(handle) {
                    if body.is_dynamic() {
                        body.apply_impulse_at_point(
                            rest,
                            Vector::from_array(hit.contact.point),
                            true,
                        );
                    }
                }
            }
            self.breakables.waiting.push_back(Break {
                component_id: slot.component_id.clone(),
                owner: slot.owner,
                hit: Some(hit),
                before: before[index],
            });
        }
        self.stop_broken();
    }

    /// What has been hit too hard stands still and touches nothing until its
    /// pieces take its place.
    fn stop_broken(&mut self) {
        for waiting in self
            .breakables
            .waiting
            .iter()
            .filter(|waiting| waiting.hit.is_some())
        {
            let Some(slot) = self
                .breakables
                .slots
                .iter()
                .find(|slot| slot.component_id == waiting.component_id)
            else {
                continue;
            };
            for &handle in &slot.colliders {
                if let Some(collider) = self.world.colliders.get_mut(handle) {
                    if collider.is_enabled() {
                        self.nav_version = super::next_nav_version();
                    }
                    collider.set_enabled(false);
                }
            }
            let own_body = slot
                .body
                .map(|body| &self.body_slots[body])
                .filter(|body| body.owner_index == slot.owner);
            if let Some(body) = own_body.and_then(|body| self.world.bodies.get_mut(body.handle)) {
                body.set_linvel(Vector::ZERO, false);
                body.set_angvel(Vector::ZERO, false);
                body.set_enabled(false);
            }
        }
    }

    /// Breaks and pieces waiting before the world was rebuilt go on waiting.
    pub(super) fn adopt_breaks(&mut self, previous: &Self) {
        self.breakables.lasts.clone_from(&previous.breakables.lasts);
        for waiting in &previous.breakables.waiting {
            // One switched off or destroyed since does not break.
            let Some(slot) = self
                .breakables
                .slots
                .iter()
                .find(|slot| slot.component_id == waiting.component_id)
            else {
                continue;
            };
            let hit = waiting.hit.map(|hit| Hit {
                other: hit.other.and_then(|other| {
                    previous
                        .component_to_collider
                        .iter()
                        .filter(|(_, handle)| {
                            previous.collider_to_owner.get(handle) == Some(&other)
                        })
                        .find_map(|(id, _)| {
                            let handle = self.component_to_collider.get(id)?;
                            self.collider_to_owner.get(handle).copied()
                        })
                }),
                ..hit
            });
            self.breakables.waiting.push_back(Break {
                owner: slot.owner,
                hit,
                ..waiting.clone()
            });
        }
        self.stop_broken();
    }

    /// How a broken object's pieces set off. `carry` keeps its motion.
    pub(crate) fn launch(&self, broken: &Break, carry: bool, bodies: Vec<String>) -> Launch {
        let slot = self
            .breakables
            .slots
            .iter()
            .find(|slot| slot.component_id == broken.component_id);
        let body = slot
            .and_then(|slot| slot.body)
            .and_then(|body| self.world.bodies.get(self.body_slots[body].handle));
        let motion = body.filter(|_| carry).map(|body| {
            let (linear, angular) = broken.before.unwrap_or((body.linvel(), body.angvel()));
            Motion {
                linear,
                angular,
                centre: body.center_of_mass(),
            }
        });
        let push = broken.hit.zip(slot).map(|(hit, slot)| {
            (
                hit.contact.point,
                hit.contact.normal.map(|axis| axis * slot.strength),
            )
        });
        Launch {
            bodies,
            motion,
            push,
        }
    }

    /// Commit a tick's breaks: set the new pieces moving, and remember when
    /// they go.
    pub(crate) fn finish_breaks(&mut self, plan: BreakPlan) {
        let breaks = &mut self.breakables;
        breaks
            .waiting
            .retain(|waiting| !plan.taken.contains(&waiting.component_id));
        breaks
            .lasts
            .retain(|(_, root)| !plan.expired.contains(root));
        breaks.lasts.extend(plan.lasts);
        for launch in &plan.launches {
            self.set_off(launch);
        }
    }

    fn set_off(&mut self, launch: &Launch) {
        let mut velocities = BTreeMap::new();
        let pieces: Vec<_> = launch
            .bodies
            .iter()
            .filter_map(|id| {
                let slot = &self.body_slots[*self.component_to_body.get(id)?];
                let body = self.world.bodies.get(slot.handle)?;
                body.is_dynamic()
                    .then(|| (id, body.mass(), body.center_of_mass()))
            })
            .collect();
        // Near the hit a piece takes most of it, the furthest none.
        let shares: Vec<f64> = match launch.push {
            Some((point, _)) => {
                let point = Vector::from_array(point);
                let far = pieces
                    .iter()
                    .map(|(_, _, at)| (*at - point).length())
                    .fold(0.0, f64::max);
                let near: Vec<f64> = pieces
                    .iter()
                    .map(|(_, mass, at)| {
                        mass * (1.0 - (*at - point).length() / far.max(1.0e-9)).powi(2)
                    })
                    .collect();
                let whole: f64 = near.iter().sum();
                let mass: f64 = pieces.iter().map(|(_, mass, _)| mass).sum();
                if whole > mass * 1.0e-6 {
                    near.iter().map(|near| near / whole).collect()
                } else {
                    pieces.iter().map(|(_, own, _)| own / mass).collect()
                }
            }
            None => vec![0.0; pieces.len()],
        };
        for ((id, mass, at), share) in pieces.into_iter().zip(shares) {
            let (mut linear, mut angular) = (Vector::ZERO, Vector::ZERO);
            if let Some(motion) = launch.motion {
                linear = motion.linear + motion.angular.cross(at - motion.centre);
                angular = motion.angular;
            }
            if let (Some((_, push)), true) = (launch.push, mass > 0.0) {
                linear += Vector::from_array(push) * (share / mass);
            }
            velocities.insert(
                id.clone(),
                (
                    linear.to_array().map(|axis| axis as f32),
                    angular.to_array().map(|axis| axis as f32),
                ),
            );
        }
        self.set_component_velocities(&velocities);
    }
}

#[cfg(test)]
#[path = "physics_breakable_tests.rs"]
mod tests;
