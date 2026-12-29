//! `Animator:body_pose`: where a character's body lies and which way up it
//! is, so a script can place the character there and pick a get-up clip.
//!
//! The hips' front, up and left are read from the pose the scene places the
//! bones in, where the character stands: up runs from the hips to the spine,
//! left from the right leg to the left, front is square to both. Bone axes
//! differ between models, so no axis of the hips itself is assumed.
use glam::{DMat4, DQuat, DVec3};
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::humanoid::{bone_of, HumanBone};
use rot_scene::Transform;

use super::two_bone_ik::staged_world;

/// How far below the hips the ground is looked for, in units.
pub(super) const GROUND_REACH: f64 = 100.0;

/// The bones that tell a body's front from its back, as object indices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Body {
    pub(super) hips: usize,
    /// The nearest found bone up the spine.
    above: Option<usize>,
    legs: Option<(usize, usize)>,
}

/// Where the body is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct BodyPose {
    pub(super) hips: DVec3,
    /// The upright world rotation that turns the character the way the body
    /// would face if it stood up the shortest way.
    pub(super) rotation: DQuat,
    /// The body's front is turned up rather than down.
    pub(super) on_back: bool,
    /// The body leans more than 45 degrees from upright.
    pub(super) lying: bool,
}

impl Body {
    /// Find the body under object `owner` by bone names, else by its
    /// topmost Rigid Body.
    pub(super) fn find(
        scene: &ComponentScene,
        parents: &[Option<usize>],
        owner: usize,
    ) -> Option<Self> {
        let depth = |index: usize| {
            std::iter::successors(parents[index], |&row| parents[row]).position(|row| row == owner)
        };
        let mut named: Vec<(HumanBone, usize)> = Vec::new();
        let mut physical: Option<(usize, usize)> = None;
        for (index, object) in scene.objects.iter().enumerate() {
            let Some(depth) = depth(index) else {
                continue;
            };
            if let Some(bone) = bone_of(&object.name) {
                if !named.iter().any(|(other, _)| *other == bone) {
                    named.push((bone, index));
                }
            }
            let has_body = object
                .components
                .iter()
                .any(|part| matches!(part.kind, Component::RigidBody { .. }));
            if has_body && physical.is_none_or(|(least, _)| depth < least) {
                physical = Some((depth, index));
            }
        }
        let bone = |wanted: HumanBone| {
            named
                .iter()
                .find(|(bone, _)| *bone == wanted)
                .map(|(_, index)| *index)
        };
        Some(Self {
            hips: bone(HumanBone::Hips).or(physical.map(|(_, index)| index))?,
            above: [
                HumanBone::Spine,
                HumanBone::Chest,
                HumanBone::UpperChest,
                HumanBone::Neck,
                HumanBone::Head,
            ]
            .into_iter()
            .find_map(bone),
            legs: bone(HumanBone::LeftUpperLeg).zip(bone(HumanBone::RightUpperLeg)),
        })
    }

    /// The pose of the body in `world`, for the character object `moved`.
    pub(super) fn pose(
        self,
        scene: &ComponentScene,
        parents: &[Option<usize>],
        world: &[DMat4],
        rotations: &[DQuat],
        moved: usize,
    ) -> BodyPose {
        let placed: Vec<Transform> = scene
            .objects
            .iter()
            .map(|object| object.transform.clone())
            .collect();
        let at = |index: usize| {
            let (matrix, _) = staged_world(&placed, parents, index);
            matrix.w_axis.truncate()
        };
        let (_, standing) = staged_world(&placed, parents, moved);
        let (_, hips) = staged_world(&placed, parents, self.hips);
        let up = self
            .above
            .and_then(|above| (at(above) - at(self.hips)).try_normalize())
            .unwrap_or(DVec3::Y);
        let front = self
            .legs
            .and_then(|(left, right)| (at(left) - at(right)).cross(up).try_normalize())
            .unwrap_or(standing * DVec3::Z);
        let turned = rotations[self.hips] * hips.inverse();
        let (up_now, front_now) = (turned * up, turned * front);
        let raised = DQuat::from_rotation_arc(up_now.normalize(), DVec3::Y) * front_now;
        let heading = |direction: DVec3| direction.x.atan2(direction.z);
        BodyPose {
            hips: world[self.hips].w_axis.truncate(),
            rotation: (DQuat::from_rotation_y(heading(raised) - heading(front)) * standing)
                .normalize(),
            on_back: front_now.y >= 0.0,
            lying: up_now.y < std::f64::consts::FRAC_1_SQRT_2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A character whose hips axes are turned oddly, as imported rigs' are.
    fn scene(hips: [f32; 3]) -> (ComponentScene, Vec<Option<usize>>) {
        let object = |id: &str, name: &str, parent: Option<&str>, at: [f32; 3], turn: [f32; 3]| {
            json!({"id": id, "name": name, "enabled": true, "parent": parent, "components": [],
                "transform": {"translation": at, "rotation": turn, "scale": [1.0, 1.0, 1.0]}})
        };
        // The children's places in the odd hips frame.
        let frame = super::super::two_bone_ik::rotation_of(&Transform {
            rotation: hips,
            ..Default::default()
        });
        let place = |at: DVec3| (frame.inverse() * at).to_array().map(|v| v as f32);
        let file = json!({"format": "rot-scene", "format_version": 23, "scene": {"id": "body", "objects": [
            object("rig", "Runner", None, [0.0; 3], [0.0; 3]),
            object("hips", "Hips", Some("rig"), [0.0, 1.0, 0.0], hips),
            object("spine", "Spine", Some("hips"), place(DVec3::Y * 0.2), [0.0; 3]),
            object("l", "LeftUpLeg", Some("hips"), place(DVec3::X * 0.1), [0.0; 3]),
            object("r", "RightUpLeg", Some("hips"), place(DVec3::X * -0.1), [0.0; 3])
        ]}});
        let scene =
            ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap();
        let parents = scene.validate().unwrap().parents.clone();
        (scene, parents)
    }

    /// The pose after the whole body turned by `turn` about the hips.
    fn turned(turn: DQuat) -> BodyPose {
        let (scene, parents) = scene([1.1, 0.4, -0.7]);
        let body = Body::find(&scene, &parents, 0).unwrap();
        assert_eq!(
            (body.hips, body.above, body.legs),
            (1, Some(2), Some((3, 4)))
        );
        let placed: Vec<_> = scene.objects.iter().map(|o| o.transform.clone()).collect();
        let (mut world, mut rotations): (Vec<_>, Vec<_>) = (0..placed.len())
            .map(|index| staged_world(&placed, &parents, index))
            .unzip();
        rotations[1] = turn * rotations[1];
        world[1].w_axis = DVec3::new(3.0, 0.2, 4.0).extend(1.0);
        body.pose(&scene, &parents, &world, &rotations, 0)
    }

    #[test]
    fn front_and_back_come_from_the_placed_pose_whatever_the_bone_axes() {
        use std::f64::consts::{FRAC_PI_2, PI};
        let near = |pose: BodyPose, direction: DVec3| {
            let faced = pose.rotation * DVec3::Z;
            assert!(faced.distance(direction) < 1e-5, "{faced} not {direction}");
            assert!((pose.rotation * DVec3::Y).distance(DVec3::Y) < 1e-6);
        };
        let standing = turned(DQuat::IDENTITY);
        assert!(!standing.lying);
        near(standing, DVec3::Z);
        assert_eq!(standing.hips, DVec3::new(3.0, 0.2, 4.0));
        // Fell forward: face down, the head points along +Z, as it faced.
        let front = turned(DQuat::from_rotation_x(FRAC_PI_2));
        assert!(front.lying && !front.on_back);
        near(front, DVec3::Z);
        // Fell backward: face up; sitting up faces the feet, +Z again.
        let back = turned(DQuat::from_rotation_x(-FRAC_PI_2));
        assert!(back.lying && back.on_back);
        near(back, DVec3::Z);
        // Turned a half turn first, both face -Z.
        let half = DQuat::from_rotation_y(PI);
        near(
            turned(half * DQuat::from_rotation_x(FRAC_PI_2)),
            DVec3::NEG_Z,
        );
        // Leaning a little is not lying.
        assert!(!turned(DQuat::from_rotation_x(0.5)).lying);
    }
}
