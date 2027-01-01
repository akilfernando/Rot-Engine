//! Joints that let go past their Break Force or Break Torque. A broken joint
//! leaves the solver and stays gone for the rest of Play, over every rebuild
//! of the world; its component stays on the object.
use std::collections::BTreeMap;

use rapier3d_f64::dynamics::{GenericJoint, RigidBodyHandle};
use rot_scene::RigidBodyType;

use super::joint_load::LoadedJoint;
use super::{ImpulseJointHandle, JointAuthoring, PhysicsState};

/// One joint of the built world, in scene order from parents to children.
#[derive(Clone, Debug)]
pub(super) struct JointSlot {
    component_id: String,
    owner: usize,
    connected: Option<usize>,
    /// Bodies by slot; `None` is the world.
    bodies: [Option<usize>; 2],
    force: f64,
    torque: f64,
    handle: ImpulseJointHandle,
}

/// What puts a broken joint back when a save made before it broke is
/// restored.
#[derive(Clone, Copy, Debug)]
struct Removed {
    bodies: [RigidBodyHandle; 2],
    data: GenericJoint,
}

/// A joint that let go in the last step, for the scripts on both objects.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JointBreakEvent {
    pub(crate) component_id: String,
    pub(crate) owner: usize,
    /// `None` for a joint to the world.
    pub(crate) connected: Option<usize>,
    /// The mean pull over the step, in newtons.
    pub(crate) force: f64,
    /// The mean twist about the anchor, in newton metres.
    pub(crate) torque: f64,
}

#[derive(Clone, Debug, Default)]
pub(super) struct JointBreaks {
    slots: Vec<JointSlot>,
    /// Broken joints by component ID. `None` when the world was built without
    /// the bodies to put it back between.
    broken: BTreeMap<String, Option<Removed>>,
    /// Unbroken joints that can break and those they hang with, by their index
    /// in `slots`; empty in a scene where none can break.
    loaded: Vec<(usize, LoadedJoint)>,
    pub(super) pending: Vec<JointBreakEvent>,
}

impl JointBreaks {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn add(
        &mut self,
        joint: &JointAuthoring,
        connected: Option<usize>,
        bodies: [Option<usize>; 2],
        handle: ImpulseJointHandle,
    ) {
        let limit = |value: Option<f32>| value.map_or(f64::INFINITY, f64::from);
        self.slots.push(JointSlot {
            component_id: joint.component_id.clone(),
            owner: joint.owner_index,
            connected,
            bodies,
            force: limit(joint.break_force),
            torque: limit(joint.break_torque),
            handle,
        });
    }
}

impl JointBreaks {
    pub(super) fn loaded(&self) -> &[(usize, LoadedJoint)] {
        &self.loaded
    }

    /// The joints on object `owner` to another object: their component IDs,
    /// what they connect to and their handles.
    pub(super) fn joints_of(
        &self,
        owner: usize,
    ) -> impl Iterator<Item = (&str, usize, ImpulseJointHandle)> {
        self.slots
            .iter()
            .filter(move |slot| slot.owner == owner)
            .filter_map(|slot| Some((slot.component_id.as_str(), slot.connected?, slot.handle)))
    }

    /// A broken joint as it would be put back.
    pub(super) fn removed_mut(&mut self, component_id: &str) -> Option<&mut GenericJoint> {
        let removed = self.broken.get_mut(component_id)?.as_mut()?;
        Some(&mut removed.data)
    }
}

impl JointSlot {
    fn can_break(&self) -> bool {
        self.force.is_finite() || self.torque.is_finite()
    }
}

impl PhysicsState {
    /// Find the joints to measure: every one that can break, with those joined
    /// to it through moving bodies, since they share its loads.
    pub(super) fn find_loaded_joints(&mut self) {
        let breaks = &self.joint_breaks;
        let whole = |slot: &JointSlot| !breaks.broken.contains_key(&slot.component_id);
        if !breaks
            .slots
            .iter()
            .any(|slot| slot.can_break() && whole(slot))
        {
            self.joint_breaks.loaded.clear();
            return;
        }
        // Bodies that hang together share a group number.
        let mut group: Vec<usize> = (0..self.body_slots.len()).collect();
        fn root(group: &mut [usize], mut body: usize) -> usize {
            while group[body] != body {
                group[body] = group[group[body]];
                body = group[body];
            }
            body
        }
        let moving = |body: Option<usize>| {
            body.filter(|&body| self.body_slots[body].body_type == RigidBodyType::Dynamic)
        };
        let mut wanted = vec![false; self.body_slots.len()];
        for slot in breaks.slots.iter().filter(|slot| whole(slot)) {
            if let [Some(a), Some(b)] = slot.bodies.map(moving) {
                let (a, b) = (root(&mut group, a), root(&mut group, b));
                group[a.max(b)] = a.min(b);
            }
        }
        for slot in breaks
            .slots
            .iter()
            .filter(|slot| slot.can_break() && whole(slot))
        {
            for body in slot.bodies.into_iter().filter_map(moving) {
                wanted[root(&mut group, body)] = true;
            }
        }
        let loaded = breaks
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| whole(slot))
            .filter(|(_, slot)| {
                slot.bodies
                    .into_iter()
                    .filter_map(moving)
                    .any(|body| wanted[root(&mut group, body)])
            })
            .filter_map(|(index, slot)| {
                let joint = self.world.impulse_joints.get(slot.handle)?;
                let known = breaks.loaded.iter().find(|(known, _)| *known == index);
                Some((
                    index,
                    LoadedJoint {
                        handle: slot.handle,
                        spring: joint.data.locked_axes.is_empty()
                            && !joint.data.coupled_axes.is_empty(),
                        carried: known.map_or_else(Default::default, |(_, joint)| joint.carried),
                    },
                ))
            })
            .collect();
        self.joint_breaks.loaded = loaded;
    }

    /// Whether any joint can break, so its load has to be worked out.
    pub(super) fn measures_joints(&self) -> bool {
        !self.joint_breaks.loaded.is_empty()
    }

    /// Break what the step just taken pulled too hard.
    pub(super) fn break_joints(&mut self, before: &[super::joint_load::Before], dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let mut loaded = std::mem::take(&mut self.joint_breaks.loaded);
        self.measure_joint_loads(&mut loaded, before, dt);
        let mut gone = Vec::new();
        for (index, joint) in &loaded {
            let slot = &self.joint_breaks.slots[*index];
            let (force, torque) = (joint.carried.0.length() / dt, joint.carried.1.length() / dt);
            // The game that controls an object is the one that breaks it off.
            let driven = slot
                .bodies
                .iter()
                .flatten()
                .any(|&body| self.body_slots[body].driven);
            if !driven && (force > slot.force || torque > slot.torque) {
                gone.push(JointBreakEvent {
                    component_id: slot.component_id.clone(),
                    owner: slot.owner,
                    connected: slot.connected,
                    force,
                    torque,
                });
            }
        }
        self.joint_breaks.loaded = loaded;
        if gone.is_empty() {
            return;
        }
        for event in gone {
            self.remove_joint(event.component_id.clone());
            if self.collect_events {
                self.joint_breaks.pending.push(event);
            }
        }
        self.find_loaded_joints();
    }

    /// Take a joint out of the solver for the rest of Play.
    fn remove_joint(&mut self, component_id: String) {
        let slot = self
            .joint_breaks
            .slots
            .iter()
            .find(|slot| slot.component_id == component_id);
        let removed = slot
            .and_then(|slot| self.world.impulse_joints.remove(slot.handle, true))
            .map(|joint| Removed {
                bodies: [joint.body1(), joint.body2()],
                data: joint.data,
            });
        self.joint_breaks.broken.insert(component_id, removed);
    }

    /// Joints broken before the world was rebuilt stay broken in the new one,
    /// also when their object is switched off and on again.
    pub(super) fn adopt_joint_breaks(&mut self, previous: &Self) {
        for component_id in previous.joint_breaks.broken.keys() {
            self.remove_joint(component_id.clone());
        }
        for event in &previous.joint_breaks.pending {
            let slot = self
                .joint_breaks
                .slots
                .iter()
                .find(|slot| slot.component_id == event.component_id);
            if let Some(slot) = slot {
                let event = JointBreakEvent {
                    owner: slot.owner,
                    connected: slot.connected,
                    ..event.clone()
                };
                self.joint_breaks.pending.push(event);
            }
        }
        // Rebuilding changes no load.
        for (index, joint) in &previous.joint_breaks.loaded {
            let id = &previous.joint_breaks.slots[*index].component_id;
            let Some(index) = self
                .joint_breaks
                .slots
                .iter()
                .position(|slot| &slot.component_id == id)
            else {
                continue;
            };
            self.joint_breaks.loaded.push((index, joint.clone()));
        }
        self.find_loaded_joints();
    }

    /// Drop what is kept by ID of components that left the scene for good,
    /// so that new ones with the same IDs start afresh.
    pub(crate) fn forget_components(&mut self, ids: &[String]) {
        for id in ids {
            self.joint_breaks.broken.remove(id);
            self.force_volumes.forget(id);
        }
    }

    pub(super) fn has_broken_joints(&self) -> bool {
        !self.joint_breaks.broken.is_empty()
    }

    /// Whether the joint has let go this Play.
    pub(crate) fn joint_broken(&self, component_id: &str) -> bool {
        self.joint_breaks.broken.contains_key(component_id)
    }

    pub(crate) fn pending_joint_breaks(&self) -> &[JointBreakEvent] {
        &self.joint_breaks.pending
    }

    /// Set joints as a save had them: broken, or whole again. No script hears
    /// of either.
    pub(crate) fn apply_joint_restores(&mut self, writes: &[(String, bool)]) {
        for (component_id, broken) in writes {
            if *broken == self.joint_broken(component_id) {
                continue;
            }
            if *broken {
                self.remove_joint(component_id.clone());
            } else if let Some(Some(removed)) = self.joint_breaks.broken.remove(component_id) {
                let [body1, body2] = removed.bodies;
                let handle = self
                    .world
                    .impulse_joints
                    .insert(body1, body2, removed.data, true);
                if let Some(slot) = self
                    .joint_breaks
                    .slots
                    .iter_mut()
                    .find(|slot| &slot.component_id == component_id)
                {
                    slot.handle = handle;
                }
                if let Some(motor) = self.motorized_joints.get_mut(component_id) {
                    motor.handle = handle;
                }
            }
        }
        if !writes.is_empty() {
            self.find_loaded_joints();
        }
    }
}

#[cfg(test)]
impl PhysicsState {
    /// Impulses, force then twist, a measured joint carried last step.
    pub(crate) fn joint_impulse(&self, component_id: &str) -> Option<([f64; 3], [f64; 3])> {
        let breaks = &self.joint_breaks;
        breaks
            .loaded
            .iter()
            .find(|(index, _)| breaks.slots[*index].component_id == component_id)
            .map(|(_, joint)| (joint.carried.0.to_array(), joint.carried.1.to_array()))
    }

    pub(crate) fn set_solver_iterations(&mut self, count: usize) {
        self.world.integration_parameters.num_solver_iterations = count;
    }
}

#[cfg(test)]
#[path = "physics_joint_break_tests.rs"]
pub(crate) mod tests;
