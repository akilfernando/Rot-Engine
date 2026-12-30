//! Root motion in Play: the ground travel an Animator takes out of its root
//! bone, and its rise with Include Height, moves the Root Motion target,
//! through its Character Controller when it has one. Runs after the
//! Animators pose and before scripts, so a script's `controller:move` in the
//! same tick adds to it.
use std::collections::HashMap;

use glam::{DMat3, DQuat, DVec3, EulerRot};
use rot_scene::{yaw_of, Planar, RootClip, Transform};

use super::lua_component::CallbackWrites;
use super::physics::{CharacterMoveWrite, PhysicsState};
use super::{Diagnostic, DiagnosticCode, Phase};

/// Where an Animator's root travel comes from and what it moves.
#[derive(Clone, Debug)]
pub(super) struct ResolvedRootMotion {
    /// Object index of the root bone.
    pub(super) node: usize,
    /// Object index of the object moved.
    pub(super) target: usize,
    /// The target's Character Controller component, when it has one.
    pub(super) controller: Option<String>,
    /// The root tracks of a single clip; a state machine keeps them per clip.
    pub(super) single: Option<RootClip>,
    /// Include Height: the root's rise moves the target too.
    pub(super) height: bool,
}

/// A root move over one tick, or where the bone is held: the move on the
/// ground and the change in height (or the height itself, for a hold).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct RootMove {
    pub(super) ground: Planar,
    pub(super) rise: f64,
}

impl RootMove {
    pub(super) const IDENTITY: Self = Self {
        ground: Planar::IDENTITY,
        rise: 0.0,
    };

    pub(super) fn new((ground, rise): (Planar, f64)) -> Self {
        Self { ground, rise }
    }

    /// Add a weighted move, for blending moves by pose weight.
    pub(super) fn add_weighted(&mut self, other: Self, weight: f64) {
        self.add_channels(other, weight, weight);
    }

    /// Add `other`, its travel and rise scaled by `translation` and its turn
    /// by `rotation`, as an additive layer adds its channels.
    pub(super) fn add_channels(&mut self, other: Self, translation: f64, rotation: f64) {
        self.ground.x += other.ground.x * translation;
        self.ground.z += other.ground.z * translation;
        self.rise += other.rise * translation;
        self.ground.yaw += other.ground.yaw * rotation;
    }

    /// Move toward `other`, its travel and rise by `translation` and its turn
    /// by `rotation`, as an override layer moves the channels it keys.
    pub(super) fn blend_toward(&mut self, other: Self, translation: f64, rotation: f64) {
        let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
        self.ground.x = mix(self.ground.x, other.ground.x, translation);
        self.ground.z = mix(self.ground.z, other.ground.z, translation);
        self.rise = mix(self.rise, other.rise, translation);
        self.ground.yaw = mix(self.ground.yaw, other.ground.yaw, rotation);
    }
}

impl ResolvedRootMotion {
    pub(super) fn remap(&mut self, remap: &[Option<usize>]) -> bool {
        match (remap[self.node], remap[self.target]) {
            (Some(node), Some(target)) => {
                self.node = node;
                self.target = target;
                true
            }
            _ => false,
        }
    }
}

/// Character moves made by root motion in one tick, handed to the script
/// writes so a later `controller:move` starts from them and physics commits
/// them with the tick.
#[derive(Default)]
pub(super) struct RootMotionWrites {
    moves: Vec<CharacterMoveWrite>,
    poses: HashMap<usize, Transform>,
}

impl RootMotionWrites {
    pub(super) fn is_empty(&self) -> bool {
        self.moves.is_empty()
    }

    /// Put the moves ahead of any script's in this tick. Returns whether
    /// anything was staged.
    pub(super) fn stage(&mut self, writes: &mut CallbackWrites) -> bool {
        if self.moves.is_empty() {
            return false;
        }
        writes.character_moves.splice(0..0, self.moves.drain(..));
        writes.cc_staged_transforms.extend(self.poses.drain());
        true
    }
}

fn rotation(transform: &Transform) -> DQuat {
    let [x, y, z] = transform.rotation.map(f64::from);
    DQuat::from_euler(EulerRot::ZYX, z, y, x).normalize()
}

pub(super) struct Frames<'a> {
    pub(super) parents: &'a [Option<usize>],
    pub(super) committed: &'a [Transform],
    pub(super) world_matrices: &'a [glam::DMat4],
    pub(super) world_rotations: &'a [DQuat],
    pub(super) physics: Option<&'a PhysicsState>,
    pub(super) dt: f64,
}

fn invalid(error: impl std::fmt::Display) -> Diagnostic {
    Diagnostic::plain(
        DiagnosticCode::InvalidOutput,
        Phase::Update,
        &error.to_string(),
    )
}

/// Move `root.target` by the bone's move `delta`, which is expressed in the
/// bone's ground frame. The bone keeps its place under the target, so the
/// target travels and turns about the bone as the clip moved the bone. With
/// Include Height the bone's rise, along its parent's Y axis, moves the
/// target up or down too.
pub(super) fn apply(
    root: &ResolvedRootMotion,
    delta: RootMove,
    frames: &Frames<'_>,
    staged: &mut Option<Vec<Transform>>,
    writes: &mut RootMotionWrites,
) -> Result<(), Diagnostic> {
    let rise = if root.height { delta.rise } else { 0.0 };
    let delta = delta.ground.wrapped();
    if delta == Planar::IDENTITY && rise == 0.0 {
        return Ok(());
    }
    let Some(bone_parent) = frames.parents[root.node] else {
        return Ok(());
    };
    let current = staged
        .as_deref()
        .unwrap_or(frames.committed)
        .get(root.target)
        .cloned()
        .expect("resolved target index");
    let (parent_matrix, parent_rotation) =
        frames.parents[root.target].map_or((glam::DMat4::IDENTITY, DQuat::IDENTITY), |parent| {
            (
                frames.world_matrices[parent],
                frames.world_rotations[parent].normalize(),
            )
        });
    let position =
        parent_matrix.transform_point3(DVec3::from_array(current.translation.map(f64::from)));
    let world_rotation = (parent_rotation * rotation(&current)).normalize();

    // The bone's ground frame in the world: its parent's axes and scale,
    // turned by the bone's own yaw.
    let bone_yaw = yaw_of(rotation(&frames.committed[root.node]));
    let axes = DMat3::from_mat4(frames.world_matrices[bone_parent]);
    let travel = axes * (DQuat::from_rotation_y(bone_yaw) * DVec3::new(delta.x, rise, delta.z));
    let turn = DQuat::from_rotation_y(delta.yaw);
    let bone = frames.world_matrices[root.node].w_axis.truncate();
    let mut around = position - bone;
    around.y = 0.0;
    let desired = travel + turn * around - around;
    let next_rotation = (turn * world_rotation).normalize();

    let mut step = None;
    let next_position = match (&root.controller, frames.physics) {
        (Some(controller), Some(physics)) => {
            let result = physics
                .move_character(
                    controller,
                    position.to_array(),
                    next_rotation.to_array(),
                    desired.to_array(),
                    frames.dt,
                )
                .map_err(invalid)?;
            step = Some(CharacterMoveWrite {
                component_id: controller.clone(),
                world_translation: result.next_world_translation,
                world_rotation: next_rotation.to_array(),
                grounded: result.grounded,
                is_sliding: result.is_sliding,
                collisions: result.collisions,
            });
            DVec3::from_array(result.next_world_translation)
        }
        _ => position + desired,
    };
    let mut next = current;
    next.translation = parent_matrix
        .inverse()
        .transform_point3(next_position)
        .as_vec3()
        .to_array();
    let (z, y, x) = (parent_rotation.inverse() * next_rotation)
        .normalize()
        .to_euler(EulerRot::ZYX);
    next.rotation = [x as f32, y as f32, z as f32];
    next.validate().map_err(invalid)?;
    writes.moves.extend(step);
    if root.controller.is_some() && frames.physics.is_some() {
        writes.poses.insert(root.target, next.clone());
    }
    staged.get_or_insert_with(|| frames.committed.to_vec())[root.target] = next;
    Ok(())
}
