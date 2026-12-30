//! Force Volumes push Dynamic bodies. Before each fixed step, every
//! enabled volume pushes each Dynamic body whose centre of mass is inside
//! its box, tested in the volume object's own space so a turned or scaled
//! box works. The push is along the volume's own axes (its rotation; its
//! scale changes the box, not the push). With Force Is Acceleration the
//! push is the same for every mass; without it a body gets Force over its
//! mass. Falloff fades push and drag from the middle of the box to its
//! faces. Overlapping volumes add.
//!
//! Drag takes the body's speed down by `1 / (1 + drag * dt)` a step, the
//! form Rapier's own linear damping uses, so no Drag and no step length
//! can reverse a body.
//!
//! The forces go through the same per-step force list as script forces, so
//! they are cleared after the step and copied by the physics state's clone.
//! Values a script sets are kept here, by component ID, and carried over a
//! rebuild of the world. A scene without a Force Volume returns at once.
use std::collections::BTreeMap;

use glam::{DMat4, DQuat, DVec3};
use rapier3d_f64::math::Vector;
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};
use rot_scene::RigidBodyType;

use super::PhysicsState;

/// A change a script made to one volume. Applied at the step, in call order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum VolumeCommand {
    Enabled(bool),
    Force([f32; 3]),
    Drag(f32),
}

/// The values scripts have set on one volume this Play. A field left
/// `None` follows the component.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct VolumeOverride {
    pub(crate) enabled: Option<bool>,
    pub(crate) force: Option<[f32; 3]>,
    pub(crate) drag: Option<f32>,
}

/// The objects holding a Force Volume, and what scripts set on them.
#[derive(Clone, Debug, Default)]
pub(crate) struct ForceVolumes {
    /// Objects with a Force Volume, enabled or not, in scene order, so a
    /// volume switched on during Play pushes on the next step.
    owners: Vec<usize>,
    overrides: BTreeMap<String, VolumeOverride>,
}

impl ForceVolumes {
    pub(crate) fn of(scene: &ComponentScene) -> Self {
        let owners = scene
            .objects
            .iter()
            .enumerate()
            .filter(|(_, object)| {
                object
                    .components
                    .iter()
                    .any(|component| matches!(component.kind, Component::ForceVolume(_)))
            })
            .map(|(owner, _)| owner)
            .collect();
        Self {
            owners,
            overrides: BTreeMap::new(),
        }
    }

    /// Drop what scripts set on a volume that left for good.
    pub(super) fn forget(&mut self, id: &str) {
        self.overrides.remove(id);
    }
}

/// One volume as it pushes this step.
struct Placed {
    /// Into the volume object's own space.
    inverse: DMat4,
    half: DVec3,
    /// Force in the world, at full strength.
    push: DVec3,
    acceleration: bool,
    falloff: f64,
    drag: f64,
}

impl Placed {
    /// The strength at world point `at`, 1 at the middle and `1 - falloff`
    /// at the faces, or `None` outside the box.
    fn weight(&self, at: DVec3) -> Option<f64> {
        let local = self.inverse.transform_point3(at).abs() / self.half;
        let reach = local.max_element();
        // NaN from a damaged pose fails the test too.
        (reach <= 1.0).then_some(1.0 - self.falloff * reach)
    }
}

/// A volume's values now: what a script set, else the component's.
pub(crate) struct Current {
    pub(crate) enabled: bool,
    pub(crate) force: [f32; 3],
    pub(crate) drag: f32,
}

impl PhysicsState {
    /// Applies scripts' volume changes, in call order.
    pub(crate) fn apply_force_volume_writes(&mut self, writes: &[(String, VolumeCommand)]) {
        for (id, command) in writes {
            let entry = self.force_volumes.overrides.entry(id.clone()).or_default();
            match *command {
                VolumeCommand::Enabled(on) => entry.enabled = Some(on),
                VolumeCommand::Force(force) => entry.force = Some(force),
                VolumeCommand::Drag(drag) => entry.drag = Some(drag),
            }
        }
    }

    /// Keep what scripts set over a rebuild of the world.
    pub(super) fn adopt_force_volumes(&mut self, previous: &Self) {
        self.force_volumes
            .overrides
            .clone_from(&previous.force_volumes.overrides);
    }

    /// The volume `id`'s values now, given its component's.
    pub(crate) fn force_volume_values(
        &self,
        id: &str,
        enabled: bool,
        volume: &rot_scene::force_volume::ForceVolume,
    ) -> Current {
        let set = self
            .force_volumes
            .overrides
            .get(id)
            .copied()
            .unwrap_or_default();
        Current {
            enabled: set.enabled.unwrap_or(enabled),
            force: set.force.unwrap_or(volume.force),
            drag: set.drag.unwrap_or(volume.drag),
        }
    }

    /// The volumes that push this step, read from the scene each step so a
    /// value changed during Play counts at once.
    fn placed_volumes(
        &self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        world_matrices: &[DMat4],
        world_rotations: &[DQuat],
    ) -> Vec<Placed> {
        let mut placed = Vec::new();
        for &owner in &self.force_volumes.owners {
            if !hierarchy
                .effectively_enabled
                .get(owner)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            let (Some(object), Some(matrix), Some(rotation)) = (
                scene.objects.get(owner),
                world_matrices.get(owner),
                world_rotations.get(owner),
            ) else {
                continue;
            };
            // A zero scale on any axis leaves no box to be inside.
            if !matrix.determinant().is_normal() {
                continue;
            }
            for component in &object.components {
                let Component::ForceVolume(volume) = &component.kind else {
                    continue;
                };
                let now = self.force_volume_values(&component.id, component.enabled, volume);
                if !now.enabled || (now.force == [0.0; 3] && now.drag <= 0.0) {
                    continue;
                }
                placed.push(Placed {
                    inverse: matrix.inverse(),
                    half: DVec3::from_array(volume.size.map(f64::from)) * 0.5,
                    push: *rotation * DVec3::from_array(now.force.map(f64::from)),
                    acceleration: volume.force_is_acceleration,
                    falloff: f64::from(volume.falloff),
                    drag: f64::from(now.drag),
                });
            }
        }
        placed
    }

    /// Adds this step's volume forces for a step of `dt` seconds. Costs
    /// nothing without a Force Volume.
    pub(crate) fn apply_force_volumes(
        &mut self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        world_matrices: &[DMat4],
        world_rotations: &[DQuat],
        dt: f64,
    ) {
        if self.force_volumes.owners.is_empty() {
            return;
        }
        let volumes = self.placed_volumes(scene, hierarchy, world_matrices, world_rotations);
        if volumes.is_empty() || dt.is_nan() || dt <= 0.0 {
            return;
        }
        for slot in &self.body_slots {
            if slot.body_type != RigidBodyType::Dynamic || slot.driven {
                continue;
            }
            let Some(body) = self.world.bodies.get(slot.handle) else {
                continue;
            };
            let mass = body.mass();
            if mass.is_nan() || mass <= 0.0 || mass.is_infinite() {
                continue;
            }
            // A sleeping body is tested too, and the push wakes it.
            let centre = body.center_of_mass();
            let centre = DVec3::new(centre.x, centre.y, centre.z);
            let (mut force, mut acceleration, mut slow, mut inside) =
                (DVec3::ZERO, DVec3::ZERO, 0.0, false);
            for volume in &volumes {
                let Some(weight) = volume.weight(centre) else {
                    continue;
                };
                inside = true;
                if volume.acceleration {
                    acceleration += volume.push * weight;
                } else {
                    force += volume.push * weight;
                }
                slow += volume.drag * weight;
            }
            if !inside {
                continue;
            }
            let mut total = force + acceleration * mass;
            if slow > 0.0 {
                // The speed change that leaves 1 / (1 + slow * dt) of it.
                let velocity = body.linvel();
                let velocity = DVec3::new(velocity.x, velocity.y, velocity.z);
                let k = slow * dt;
                total -= velocity * (mass * k / ((1.0 + k) * dt));
            }
            if total == DVec3::ZERO || !total.is_finite() {
                continue;
            }
            let Some(body) = self.world.bodies.get_mut(slot.handle) else {
                continue;
            };
            body.add_force(Vector::new(total.x, total.y, total.z), true);
            self.bodies_with_forces.push(slot.handle);
        }
    }

    /// The enabled volumes as they apply now, for Debug Draw: each box's
    /// world corners and the world push at its middle.
    pub(crate) fn debug_force_volumes(
        &self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        world_matrices: &[DMat4],
        world_rotations: &[DQuat],
        snapshot: &mut crate::physics_debug::Snapshot,
    ) -> bool {
        for &owner in &self.force_volumes.owners {
            if !hierarchy
                .effectively_enabled
                .get(owner)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            let (Some(object), Some(matrix), Some(rotation)) = (
                scene.objects.get(owner),
                world_matrices.get(owner),
                world_rotations.get(owner),
            ) else {
                continue;
            };
            for component in &object.components {
                let Component::ForceVolume(volume) = &component.kind else {
                    continue;
                };
                let now = self.force_volume_values(&component.id, component.enabled, volume);
                if !now.enabled {
                    continue;
                }
                if snapshot.force_volumes.len() >= crate::physics_debug::Snapshot::NAV_LIMIT {
                    return true;
                }
                let half = DVec3::from_array(volume.size.map(f64::from)) * 0.5;
                let corners = std::array::from_fn(|corner| {
                    let sign = |bit: usize| if corner & bit == 0 { -1.0 } else { 1.0 };
                    matrix
                        .transform_point3(DVec3::new(
                            sign(1) * half.x,
                            sign(2) * half.y,
                            sign(4) * half.z,
                        ))
                        .to_array()
                });
                snapshot
                    .force_volumes
                    .push(crate::physics_debug::ForceVolume {
                        object: object.id.clone(),
                        corners,
                        centre: matrix.w_axis.truncate().to_array(),
                        push: (*rotation * DVec3::from_array(now.force.map(f64::from))).to_array(),
                    });
            }
        }
        false
    }
}

#[cfg(test)]
#[path = "physics_force_volume_tests.rs"]
mod tests;
