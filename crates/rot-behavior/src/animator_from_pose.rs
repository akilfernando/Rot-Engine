//! `Animator:play_from_pose`: an Animator that starts from the pose its
//! bones have now, whoever wrote it, and blends to the state it enters.
//!
//! The pose is the one last drawn: the committed local poses, after physics
//! wrote its Dynamic bones. The tick of the call draws it again unchanged.
//! Each bone then keeps its difference from the clip's first pose, and the
//! difference fades to nothing over the given time. The difference is fixed
//! when the blend starts, at most half a turn the short way, so a bone never
//! turns faster than 180 degrees over the blend plus what the clip itself
//! turns, and never changes the way it turns on the way.
//!
//! The bones are those the Animator's clips move and every object under it
//! with a Kinematic Rigid Body: a ragdoll has bodies on bones no clip keys,
//! and those go back to where the scene places them.
use std::sync::Arc;

use glam::{DQuat, DVec3};
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};
use rot_scene::{RigidBodyType, Transform};

use super::animator::ResolvedComponentAnimation;
use super::two_bone_ik::{rotation_of, staged_world, with_rotation};
use super::{same_transform, Diagnostic};

pub(super) const DEFAULT_SECONDS: f64 = 0.5;

/// A script's call for one Animator, applied at the tick's commit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Request {
    /// The state to enter; the entry state when left out.
    pub(super) state: Option<usize>,
    pub(super) seconds: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Bone {
    object: usize,
    /// The pose the blend starts from.
    start: Transform,
    /// Where the scene places the bone, for channels no clip keys.
    rest: Transform,
    /// What the start has over the clip's first pose, in the parent's space.
    turn: DQuat,
    shift: DVec3,
    grow: DVec3,
}

/// A running blend from a captured pose.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FromPose {
    bones: Arc<[Bone]>,
    elapsed: f64,
    duration: f64,
}

fn vector(value: [f32; 3]) -> DVec3 {
    DVec3::from_array(value.map(f64::from))
}

fn narrow(value: DVec3) -> [f32; 3] {
    value.to_array().map(|value| value as f32)
}

impl FromPose {
    /// Step the blend and put the bones where the scene places them, so the
    /// clip sampled next leaves no channel as the last tick drew it.
    pub(super) fn before_sample(&mut self, dt: f64, transforms: &mut [Transform]) {
        self.elapsed += dt;
        for bone in self.bones.iter() {
            transforms[bone.object].clone_from(&bone.rest);
        }
    }

    /// Lay what is left of the start pose over the sampled one.
    pub(super) fn apply(&self, transforms: &mut [Transform]) {
        let left = 1.0 - self.alpha();
        if left <= 0.0 {
            return;
        }
        for bone in self.bones.iter() {
            let transform = &mut transforms[bone.object];
            if left >= 1.0 {
                transform.clone_from(&bone.start);
                continue;
            }
            let turn = DQuat::IDENTITY.slerp(bone.turn, left);
            let mut next = with_rotation(transform, turn * rotation_of(transform));
            next.translation = narrow(vector(transform.translation) + bone.shift * left);
            next.scale = narrow(vector(transform.scale) + bone.grow * left);
            *transform = next;
        }
    }

    /// How far the clip has taken over, from 0 to 1.
    pub(super) fn alpha(&self) -> f64 {
        if self.finished() {
            1.0
        } else {
            (self.elapsed / self.duration).clamp(0.0, 1.0)
        }
    }

    pub(super) fn finished(&self) -> bool {
        // Ticks summed to the duration may fall a rounding short of it.
        self.elapsed >= self.duration - 1e-9
    }

    pub(super) fn holds(&self, object: usize) -> bool {
        self.bones.iter().any(|bone| bone.object == object)
    }

    /// Where the scene places a bone of the blend.
    pub(super) fn rest(&self, object: usize) -> Option<&Transform> {
        let bone = self.bones.iter().find(|bone| bone.object == object)?;
        Some(&bone.rest)
    }

    pub(super) fn remap(&mut self, remap: &[Option<usize>]) {
        self.bones = self
            .bones
            .iter()
            .filter_map(|bone| {
                Some(Bone {
                    object: remap[bone.object]?,
                    ..bone.clone()
                })
            })
            .collect();
    }
}

/// The poses last drawn, and the population they belong to.
pub(super) struct Drawn<'a> {
    pub(super) local: &'a [Transform],
    pub(super) parents: &'a [Option<usize>],
}

/// The bones of `animation` in hierarchy order: what its clips move and the
/// objects below its own with a Kinematic body.
fn bones(
    animation: &ResolvedComponentAnimation,
    scene: &ComponentScene,
    hierarchy: &ObjectHierarchy,
) -> Vec<usize> {
    let mut moved = vec![false; scene.objects.len()];
    animation.for_each_target_index(|index| moved[index] = true);
    let mut below = vec![false; scene.objects.len()];
    let mut bones = Vec::new();
    for &index in &hierarchy.order {
        below[index] = hierarchy.parents[index]
            .is_some_and(|parent| below[parent] || scene.objects[parent].id == animation.object_id);
        let kinematic = || body(scene, index) == Some(RigidBodyType::Kinematic);
        if moved[index] || (below[index] && kinematic()) {
            bones.push(index);
        }
    }
    bones
}

fn body(scene: &ComponentScene, object: usize) -> Option<RigidBodyType> {
    scene.objects[object]
        .components
        .iter()
        .find_map(|part| match part.kind {
            Component::RigidBody { body_type, .. } if part.enabled => Some(body_type),
            _ => None,
        })
}

/// Start `animation` from the drawn pose: sample its first pose with
/// `sample` into `local`, keep each bone's difference from it, and leave the
/// drawn pose in `local`. An object above the bones that moved this tick,
/// such as the character placed where its body lies, does not take the
/// bones along: they stay where they were drawn. `drawn_index` finds an
/// object of `scene` in the drawn population.
pub(super) fn begin(
    animation: &ResolvedComponentAnimation,
    seconds: f64,
    (scene, hierarchy): (&ComponentScene, &ObjectHierarchy),
    drawn: &Drawn,
    drawn_index: impl Fn(usize) -> Option<usize>,
    local: &mut [Transform],
    sample: impl FnOnce(&mut [Transform]) -> Result<(), Diagnostic>,
) -> Result<Option<FromPose>, Diagnostic> {
    let bones = bones(animation, scene, hierarchy);
    let mut taken = vec![false; scene.objects.len()];
    let mut starts = Vec::with_capacity(bones.len());
    for &index in &bones {
        let Some(old) = drawn_index(index) else {
            continue;
        };
        let above =
            || std::iter::successors(hierarchy.parents[index], |&row| hierarchy.parents[row]);
        let mut start = drawn.local[old].clone();
        let moved = !above().any(|row| taken[row])
            && above().any(|row| {
                drawn_index(row).is_none_or(|old| !same_transform(&drawn.local[old], &local[row]))
            });
        if let Some(parent) = hierarchy.parents[index].filter(|_| moved) {
            let (world, turned) = staged_world(drawn.local, drawn.parents, old);
            let (parent_world, parent_turned) = staged_world(local, &hierarchy.parents, parent);
            let at = parent_world
                .inverse()
                .transform_point3(world.w_axis.truncate());
            if at.is_finite() {
                start = with_rotation(&start, parent_turned.inverse() * turned);
                start.translation = narrow(at);
            }
        }
        taken[index] = true;
        starts.push((index, start));
    }
    for (index, _) in &starts {
        local[*index].clone_from(&scene.objects[*index].transform);
    }
    sample(local)?;
    if seconds <= 0.0 {
        return Ok(None);
    }
    let bones = starts
        .into_iter()
        .map(|(object, start)| {
            let first = &local[object];
            let turn = (rotation_of(&start) * rotation_of(first).inverse()).normalize();
            let bone = Bone {
                object,
                rest: scene.objects[object].transform.clone(),
                turn: if turn.w < 0.0 { -turn } else { turn },
                shift: vector(start.translation) - vector(first.translation),
                grow: vector(start.scale) - vector(first.scale),
                start,
            };
            local[object].clone_from(&bone.start);
            bone
        })
        .collect();
    Ok(Some(FromPose {
        bones,
        elapsed: 0.0,
        duration: seconds,
    }))
}

/// The topmost object with a Rigid Body under the Animator `component_id`
/// when physics still holds it: a Dynamic hips body keeps the whole
/// character limp under the blend.
pub(super) fn still_limp<'a>(
    scene: &'a ComponentScene,
    hierarchy: &ObjectHierarchy,
    component_id: &str,
) -> Option<(&'a str, &'a str)> {
    let owner = scene
        .objects
        .iter()
        .position(|object| object.components.iter().any(|part| part.id == component_id))?;
    let depth = |index: usize| {
        std::iter::successors(hierarchy.parents[index], |&row| hierarchy.parents[row])
            .position(|row| row == owner)
    };
    let (_, index, kind) = hierarchy
        .order
        .iter()
        .filter_map(|&index| Some((depth(index)?, index, body(scene, index)?)))
        .min_by_key(|(depth, ..)| *depth)?;
    (kind == RigidBodyType::Dynamic).then(|| {
        (
            scene.objects[owner].id.as_str(),
            scene.objects[index].id.as_str(),
        )
    })
}
