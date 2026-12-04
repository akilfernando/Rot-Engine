//! What a ragdoll needs from the physics world: Ball joints whose limits are
//! measured from the authored pose, and a write-back that poses a Dynamic
//! body under another Dynamic body from its parent's new pose.
use glam::{DMat4, DQuat};
use rapier3d_f64::dynamics::GenericJoint;
use rapier3d_f64::math::{Pose, Rotation};
use rot_scene::component_scene::ComponentScene;
use rot_scene::Transform;

use super::super::two_bone_ik::rotation_of;

/// The world rotation an object has as authored, from the scene's own
/// transforms. Rotations compose as the hierarchy composes them.
fn authored_rotation(scene: &ComponentScene, parents: &[Option<usize>], index: usize) -> DQuat {
    let mut rotation = rotation_of(&scene.objects[index].transform);
    let mut parent = parents[index];
    while let Some(row) = parent {
        rotation = rotation_of(&scene.objects[row].transform) * rotation;
        parent = parents[row];
    }
    rotation.normalize()
}

/// Measure a limited Ball joint from the authored pose: the connected
/// body's joint frame turns so the two frames line up when both objects
/// are where the scene places them. Without this the limits would be
/// measured from the two bodies' axes being parallel, which a bone's rest
/// pose rarely is.
pub(super) fn measure_from_authored_pose(
    joint: &mut GenericJoint,
    scene: &ComponentScene,
    parents: &[Option<usize>],
    owner: usize,
    connected: Option<usize>,
) {
    let owner_rotation = authored_rotation(scene, parents, owner);
    let connected_rotation = connected.map_or(DQuat::IDENTITY, |index| {
        authored_rotation(scene, parents, index)
    });
    let relative = (connected_rotation.inverse() * owner_rotation).normalize();
    let frame = joint.local_frame2;
    joint.set_local_frame2(Pose::from_parts(
        frame.translation,
        Rotation::from_array(relative.to_array()),
    ));
}

/// A world frame as the write-back sees it: matrix, rotation and whether
/// physics moved it (or an ancestor of it) this step.
pub(super) type Frame = (DMat4, DQuat, bool);

/// The post-step world frame of `index`: a Dynamic body already written
/// back has its new frame in `posed`; any other object follows its parent.
/// Objects whose ancestors did not move keep their pre-step frame.
pub(super) fn posed_frame(
    posed: &mut [Option<Frame>],
    index: usize,
    parents: &[Option<usize>],
    world_matrices: &[DMat4],
    world_rotations: &[DQuat],
    local: &[Transform],
) -> Frame {
    if let Some(frame) = posed[index] {
        return frame;
    }
    let unmoved = (
        world_matrices[index],
        world_rotations[index].normalize(),
        false,
    );
    let frame = match parents[index] {
        None => unmoved,
        Some(parent) => {
            let (matrix, rotation, moved) = posed_frame(
                posed,
                parent,
                parents,
                world_matrices,
                world_rotations,
                local,
            );
            if moved {
                (
                    matrix * local[index].affine_matrix(),
                    (rotation * rotation_of(&local[index])).normalize(),
                    true,
                )
            } else {
                unmoved
            }
        }
    };
    posed[index] = Some(frame);
    frame
}

#[cfg(test)]
impl super::PhysicsState {
    /// The type a body was built with, by Rigid Body component ID.
    pub(crate) fn body_type(&self, component_id: &str) -> Option<rot_scene::RigidBodyType> {
        let &slot = self.component_to_body.get(component_id)?;
        Some(self.body_slots[slot].body_type)
    }
}

#[cfg(test)]
#[path = "physics_ragdoll_tests.rs"]
pub(crate) mod tests;
