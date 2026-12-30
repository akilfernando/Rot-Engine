//! One-way platforms: colliders bodies land on from one side and pass
//! through from the others.
//!
//! Only one-way colliders turn on Rapier's contact hook, so a scene
//! without them steps exactly as before and the hook is never called.
//! Each contact between a one-way collider and a body is decided once,
//! when it begins, from the contact normal: within 45 degrees of the
//! platform's landing side it lands, otherwise it passes through until the
//! two are apart again. That depends only on the simulation state, so the
//! same scene steps the same way every run.
//!
//! The Character Controller does not use contacts: its moves skip a one-way
//! collider unless the character's lowest point is at or above the
//! platform's landing face.
//!
//! A script drops a body or character through every platform for a time
//! with `drop_through`; the drop is kept by component ID, so it survives a
//! rebuild.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};

use glam::{DQuat, DVec3};
use rapier3d_f64::dynamics::RigidBodyHandle;
use rapier3d_f64::geometry::{Collider, ColliderHandle};
use rapier3d_f64::pipeline::{ContactModificationContext, EventHandler, PhysicsHooks};
use rot_scene::OneWay;

use super::PhysicsState;

const UNDECIDED: u32 = 0;
const LANDING: u32 = 1;
const PASSING: u32 = 2;
/// cos 45 degrees: how far off the landing side a contact may be and land.
const LANDING_COS: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// How far below a platform's face a character's feet may be and still
/// stand on it, in scene units.
const CHARACTER_TOLERANCE: f64 = 0.05;
/// How long `drop_through` lasts without a time, in seconds.
pub(crate) const DEFAULT_DROP_SECONDS: f64 = 0.25;
/// The longest drop a script may ask for, in seconds.
pub(crate) const MAX_DROP_SECONDS: f64 = 5.0;

#[derive(Clone, Debug, Default)]
pub(crate) struct OneWayPlatforms {
    /// The landing side in each one-way collider's own axes.
    sides: HashMap<ColliderHandle, DVec3>,
    /// Rigid Bodies and Character Controllers falling through every
    /// platform, by component ID, with the seconds left.
    dropping: BTreeMap<String, f64>,
    /// Contact pairs the hook has decided since this state was built.
    hook_calls: u64,
}

impl OneWayPlatforms {
    pub(super) fn add(&mut self, handle: ColliderHandle, side: OneWay) {
        self.sides
            .insert(handle, DVec3::from_array(side.direction()));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.sides.is_empty()
    }

    /// Keep the drops a script started before a rebuild.
    pub(super) fn adopt(&mut self, previous: &Self) {
        self.dropping = previous.dropping.clone();
    }

    fn advance(&mut self, dt: f64) {
        self.dropping.retain(|_, left| {
            *left -= dt;
            *left > 0.0
        });
    }
}

/// The landing side in world axes.
fn world_side(collider: &Collider, local: DVec3) -> DVec3 {
    DQuat::from_array(collider.rotation().to_array()) * local
}

struct Hooks<'a> {
    sides: &'a HashMap<ColliderHandle, DVec3>,
    dropping: Vec<RigidBodyHandle>,
    calls: AtomicU64,
}

impl PhysicsHooks for Hooks<'_> {
    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let (platform, first, other) = if self.sides.contains_key(&context.collider1) {
            (context.collider1, true, context.rigid_body2)
        } else {
            (context.collider2, false, context.rigid_body1)
        };
        let Some(&local) = self.sides.get(&platform) else {
            return;
        };
        let side = world_side(&context.colliders[platform], local);
        let dropping = other.is_some_and(|body| self.dropping.contains(&body));
        let Some(rigid) = context.rigid_mut() else {
            return;
        };
        if dropping {
            rigid.solver_contacts.clear();
            *rigid.user_data = PASSING;
            return;
        }
        // The normal points out of collider 1.
        let normal = DVec3::from_array(rigid.normal.to_array());
        let outward = if first { normal } else { -normal };
        let lands = outward.dot(side) >= LANDING_COS;
        match *rigid.user_data {
            LANDING => {
                if rigid.solver_contacts.is_empty() {
                    *rigid.user_data = UNDECIDED;
                }
            }
            PASSING => {
                if lands && rigid.solver_contacts.iter().all(|c| c.dist > 0.0) {
                    *rigid.user_data = LANDING;
                } else {
                    rigid.solver_contacts.clear();
                }
            }
            _ => {
                if lands {
                    *rigid.user_data = LANDING;
                } else {
                    rigid.solver_contacts.clear();
                    // A zero normal, when two shapes touch at one point,
                    // decides nothing: wait for the next step.
                    if normal.length_squared() > 0.1 {
                        *rigid.user_data = PASSING;
                    }
                }
            }
        }
    }
}

impl PhysicsState {
    /// Step the world, with the one-way hook only when a one-way collider
    /// exists.
    pub(super) fn step_world(&mut self, events: &dyn EventHandler) {
        if self.one_way.is_empty() {
            self.loose.step(&mut self.world, &(), events);
        } else {
            let dropping = self
                .one_way
                .dropping
                .keys()
                .filter_map(|id| self.dropping_body(id))
                .collect();
            let hooks = Hooks {
                sides: &self.one_way.sides,
                dropping,
                calls: AtomicU64::new(0),
            };
            self.loose.step(&mut self.world, &hooks, events);
            self.one_way.hook_calls += hooks.calls.into_inner();
        }
        let dt = self.world.integration_parameters.dt;
        self.one_way.advance(dt);
    }

    fn dropping_body(&self, component_id: &str) -> Option<RigidBodyHandle> {
        if let Some(&slot) = self.component_to_body.get(component_id) {
            return Some(self.body_slots[slot].handle);
        }
        let &slot = self.component_to_cc.get(component_id)?;
        Some(self.cc_slots[slot].body_handle)
    }

    /// Let a Rigid Body or Character Controller fall through every one-way
    /// platform for `seconds`. False for an unknown component.
    pub(crate) fn drop_through(&mut self, component_id: &str, seconds: f64) -> bool {
        let Some(handle) = self.dropping_body(component_id) else {
            return false;
        };
        // A body asleep on a platform has no contacts to drop.
        if let Some(body) = self.world.bodies.get_mut(handle) {
            body.wake_up(true);
        }
        self.one_way.dropping.insert(
            component_id.to_owned(),
            seconds.clamp(0.0, MAX_DROP_SECONDS),
        );
        true
    }

    /// Whether a component is dropping through platforms now.
    pub(crate) fn is_dropping(&self, component_id: &str) -> bool {
        self.one_way.dropping.contains_key(component_id)
    }

    /// Contact pairs the one-way hook decided since this state was built:
    /// 0 in a scene without one-way colliders.
    #[cfg(test)]
    pub(crate) fn one_way_hook_calls(&self) -> u64 {
        self.one_way.hook_calls
    }

    /// Whether a character whose capsule is posed at `center` may stand on
    /// the collider: always for ordinary colliders, and for a one-way one
    /// only when its lowest point along the landing side is at or above the
    /// platform's face and it is not dropping.
    pub(super) fn character_blocked_by(
        &self,
        handle: ColliderHandle,
        collider: &Collider,
        character: CharacterShape,
    ) -> bool {
        let Some(&local) = self.one_way.sides.get(&handle) else {
            return true;
        };
        if character.dropping {
            return false;
        }
        let side = world_side(collider, local);
        let aabb = collider.compute_aabb();
        let (mins, maxs) = (aabb.mins.to_array(), aabb.maxs.to_array());
        let face: f64 = (0..3)
            .map(|axis| (mins[axis] * side[axis]).max(maxs[axis] * side[axis]))
            .sum();
        let reach = character.radius + character.half_height * character.axis.dot(side).abs();
        character.center.dot(side) - reach >= face - CHARACTER_TOLERANCE
    }
}

/// A Character Controller's capsule, for `character_blocked_by`.
#[derive(Clone, Copy)]
pub(super) struct CharacterShape {
    pub(super) center: DVec3,
    /// The capsule's long axis in world axes.
    pub(super) axis: DVec3,
    pub(super) radius: f64,
    pub(super) half_height: f64,
    pub(super) dropping: bool,
}
