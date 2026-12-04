//! Component > Create Ragdoll, as Unity's Ragdoll Wizard: on the selected
//! Animator's object, find the main bones by name and give each a Kinematic
//! Rigid Body, a Collider sized to the bone and a limited Joint to its
//! ragdoll parent. One Undo step. A script makes the character go limp by
//! switching the Animator off and the bodies to Dynamic.
use std::collections::HashSet;

use glam::{DMat4, DQuat, DVec3};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::{ColliderRole, ColliderShape, JointKind, RigidBodyType, SceneError};

use super::ComponentWorkspace;
use crate::strings::Text;

/// What Unity's Ragdoll Wizard gives a character by default.
const TOTAL_MASS: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Hips,
    Spine,
    Head,
    UpperArm(Side),
    LowerArm(Side),
    UpperLeg(Side),
    LowerLeg(Side),
}

impl Part {
    const ALL: [Self; 11] = [
        Self::Hips,
        Self::Spine,
        Self::Head,
        Self::UpperArm(Side::Left),
        Self::LowerArm(Side::Left),
        Self::UpperArm(Side::Right),
        Self::LowerArm(Side::Right),
        Self::UpperLeg(Side::Left),
        Self::LowerLeg(Side::Left),
        Self::UpperLeg(Side::Right),
        Self::LowerLeg(Side::Right),
    ];

    pub(super) fn label(self) -> Text {
        match self {
            Self::Hips => Text::RagdollHips,
            Self::Spine => Text::RagdollSpine,
            Self::Head => Text::RagdollHead,
            Self::UpperArm(Side::Left) => Text::RagdollLeftUpperArm,
            Self::LowerArm(Side::Left) => Text::RagdollLeftLowerArm,
            Self::UpperArm(Side::Right) => Text::RagdollRightUpperArm,
            Self::LowerArm(Side::Right) => Text::RagdollRightLowerArm,
            Self::UpperLeg(Side::Left) => Text::RagdollLeftUpperLeg,
            Self::LowerLeg(Side::Left) => Text::RagdollLeftLowerLeg,
            Self::UpperLeg(Side::Right) => Text::RagdollRightUpperLeg,
            Self::LowerLeg(Side::Right) => Text::RagdollRightLowerLeg,
        }
    }

    /// Share of the total mass, as a body's parts weigh roughly.
    fn mass_share(self) -> f32 {
        match self {
            Self::Hips => 0.16,
            Self::Spine => 0.30,
            Self::Head => 0.08,
            Self::UpperArm(_) => 0.03,
            Self::LowerArm(_) => 0.02,
            Self::UpperLeg(_) => 0.10,
            Self::LowerLeg(_) => 0.055,
        }
    }

    /// Collider radius as a share of the bone's length.
    fn thickness(self) -> f64 {
        match self {
            Self::Hips => 0.45,
            Self::Spine => 0.25,
            Self::Head => 0.4,
            Self::UpperArm(_) | Self::UpperLeg(_) => 0.2,
            Self::LowerArm(_) | Self::LowerLeg(_) => 0.17,
        }
    }

    /// The Ball limit on every axis, in radians; elbows and knees hinge.
    fn ball_limit(self) -> f32 {
        match self {
            Self::Spine => 0.5,
            Self::Head => 0.6,
            Self::UpperArm(_) => 1.2,
            _ => 0.9,
        }
    }

    fn limb(self) -> bool {
        !matches!(self, Self::Hips | Self::Spine | Self::Head)
    }

    /// The part whose bone this part's collider reaches toward.
    fn next(self) -> Option<Self> {
        match self {
            Self::Hips => Some(Self::Spine),
            Self::Spine => Some(Self::Head),
            Self::UpperArm(side) => Some(Self::LowerArm(side)),
            Self::UpperLeg(side) => Some(Self::LowerLeg(side)),
            _ => None,
        }
    }
}

/// The part a bone name stands for, in the spellings common rigs use:
/// Mixamo (`mixamorig:LeftUpLeg`), Unreal (`thigh_l`, `spine_01`), Blender
/// (`upper_arm.L`), Unity Humanoid (`LeftUpperArm`) and plain names.
pub(super) fn part_of(name: &str) -> Option<Part> {
    let lower = name.to_ascii_lowercase();
    let lower = lower.rsplit(':').next().unwrap_or_default();
    let mut side = None;
    let mut core = String::new();
    for token in lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
    {
        match token {
            "l" | "left" => side = Some(Side::Left),
            "r" | "right" => side = Some(Side::Right),
            "mixamorig" | "bip01" | "bip001" | "def" => {}
            _ => core.push_str(token),
        }
    }
    if side.is_none() {
        for (prefix, which) in [("left", Side::Left), ("right", Side::Right)] {
            if let Some(rest) = core.strip_prefix(prefix) {
                side = Some(which);
                core = rest.to_owned();
            }
        }
    }
    let core = core.trim_end_matches(|c: char| c.is_ascii_digit());
    let part = match (side, core) {
        (None, "hips" | "hip" | "pelvis") => Part::Hips,
        (None, "spine" | "chest" | "upperchest" | "torso") => Part::Spine,
        (None, "head") => Part::Head,
        (Some(side), "arm" | "upperarm" | "uparm") => Part::UpperArm(side),
        (Some(side), "forearm" | "lowerarm") => Part::LowerArm(side),
        (Some(side), "upleg" | "upperleg" | "thigh") => Part::UpperLeg(side),
        (Some(side), "leg" | "lowerleg" | "shin" | "calf") => Part::LowerLeg(side),
        _ => return None,
    };
    Some(part)
}

/// What Create Ragdoll would change.
#[derive(Debug)]
pub(super) struct Ragdoll {
    /// The bones it used, edited.
    pub(super) objects: Vec<ObjectNode>,
    pub(super) used: Vec<(Part, String)>,
    pub(super) missing: Vec<Part>,
}

/// Plan a ragdoll for the rig under `root`. `Err` lists the missing parts
/// when there are fewer than the hips and one arm or leg bone.
pub(super) fn plan(scene: &ComponentScene, root: &str) -> Result<Ragdoll, Vec<Part>> {
    let hierarchy = scene.validate().map_err(|_| Part::ALL.to_vec())?;
    let Some(root) = scene.objects.iter().position(|object| object.id == root) else {
        return Err(Part::ALL.to_vec());
    };
    let under_root = |index: usize| {
        std::iter::successors(Some(index), |&row| hierarchy.parents[row]).any(|row| row == root)
    };
    // The first bone in hierarchy order wins, so the spine nearest the hips
    // is the torso.
    let mut bones: Vec<(Part, usize)> = Vec::new();
    for &index in &hierarchy.order {
        if !under_root(index) {
            continue;
        }
        if let Some(part) = part_of(&scene.objects[index].name) {
            if !bones.iter().any(|(found, _)| *found == part) {
                bones.push((part, index));
            }
        }
    }
    let missing: Vec<Part> = Part::ALL
        .into_iter()
        .filter(|part| !bones.iter().any(|(found, _)| found == part))
        .collect();
    let has = |part: Part| bones.iter().any(|(found, _)| *found == part);
    if !has(Part::Hips) || !bones.iter().any(|(part, _)| part.limb()) {
        return Err(missing);
    }
    let local: Vec<_> = scene
        .objects
        .iter()
        .map(|object| object.transform.clone())
        .collect();
    let mut world = Vec::new();
    let mut rotations = Vec::new();
    scene
        .resolve_world_matrices_into(&hierarchy, &local, &mut world)
        .map_err(|_| missing.clone())?;
    scene.resolve_world_rotations_into(&hierarchy, &local, &mut rotations);

    let mut taken: HashSet<String> = scene
        .objects
        .iter()
        .flat_map(|object| object.components.iter().map(|part| part.id.clone()))
        .collect();
    let mut fresh = |base: String| {
        let mut id = base.clone();
        let mut count = 2;
        while !taken.insert(id.clone()) {
            id = format!("{base}-{count}");
            count += 1;
        }
        id
    };
    let share: f32 = bones.iter().map(|(part, _)| part.mass_share()).sum();
    let bone_of = |part: Part| bones.iter().find(|(found, _)| *found == part).map(|b| b.1);
    let mut objects = Vec::new();
    for &(part, index) in &bones {
        let mut object = scene.objects[index].clone();
        // Like the Ragdoll Wizard, replace what an earlier ragdoll left.
        object.components.retain(|component| {
            !matches!(
                component.kind,
                Component::RigidBody { .. } | Component::Collider { .. } | Component::Joint { .. }
            )
        });
        let toward = part
            .next()
            .and_then(bone_of)
            .or_else(|| first_child(&hierarchy.parents, index));
        let collider = collider(part, index, toward, &world, &hierarchy.parents);
        object.components.push(ComponentInstance {
            id: fresh(format!("{}-ragdoll-collider", object.id)),
            enabled: true,
            kind: collider,
        });
        object.components.push(ComponentInstance {
            id: fresh(format!("{}-ragdoll-body", object.id)),
            enabled: true,
            kind: Component::RigidBody {
                body_type: RigidBodyType::Kinematic,
                mass: TOTAL_MASS * part.mass_share() / share,
                linear_damping: 0.05,
                angular_damping: 0.8,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
            },
        });
        let parent = std::iter::successors(hierarchy.parents[index], |&row| hierarchy.parents[row])
            .find(|row| bones.iter().any(|(_, bone)| bone == row));
        if let Some(parent) = parent {
            object.components.push(ComponentInstance {
                id: fresh(format!("{}-ragdoll-joint", object.id)),
                enabled: true,
                kind: joint(part, index, parent, scene, &world, &rotations),
            });
        }
        objects.push(object);
    }
    let used = bones
        .iter()
        .map(|&(part, index)| (part, scene.objects[index].name.clone()))
        .collect();
    Ok(Ragdoll {
        objects,
        used,
        missing,
    })
}

fn first_child(parents: &[Option<usize>], index: usize) -> Option<usize> {
    parents.iter().position(|parent| *parent == Some(index))
}

/// A collider from the bone to `toward`, in the bone's own units: a capsule
/// when the bone runs along its Y, otherwise a box. A bone with nothing
/// below it gets a small box a quarter of the way to its parent.
fn collider(
    part: Part,
    index: usize,
    toward: Option<usize>,
    world: &[DMat4],
    parents: &[Option<usize>],
) -> Component {
    let local_of = |other: usize| {
        world[index]
            .inverse()
            .transform_point3(world[other].w_axis.truncate())
    };
    let (offset, shape) = match toward.map(local_of).filter(|v| v.length() > 1e-4) {
        Some(reach) => {
            let length = reach.length();
            let radius = (length * part.thickness()).max(0.002);
            if reach.y.abs() > 0.9 * length {
                let height = reach.y.abs().max(2.0 * radius + 0.001);
                (
                    DVec3::new(0.0, reach.y / 2.0, 0.0),
                    ColliderShape::Capsule {
                        radius: radius as f32,
                        height: height as f32,
                    },
                )
            } else {
                let half = (reach.abs() / 2.0).max(DVec3::splat(radius));
                (
                    reach / 2.0,
                    ColliderShape::Box {
                        half_extents: half.as_vec3().to_array(),
                    },
                )
            }
        }
        None => {
            let back = parents[index].map_or(0.1, |parent| local_of(parent).length());
            let half = (back * 0.25).max(0.002) as f32;
            (
                DVec3::ZERO,
                ColliderShape::Box {
                    half_extents: [half; 3],
                },
            )
        }
    };
    Component::Collider {
        role: ColliderRole::Blocker,
        offset: offset.as_vec3().to_array(),
        shape,
        friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
        bounciness: 0.0,
        one_way: None,
    }
}

/// A joint from the bone to its ragdoll parent at the bone's origin: a
/// Hinge about the bone's X for elbows and knees, bending the way the rest
/// pose already bends, and a Ball elsewhere.
fn joint(
    part: Part,
    index: usize,
    parent: usize,
    scene: &ComponentScene,
    world: &[DMat4],
    rotations: &[DQuat],
) -> Component {
    let parent_rotation = rotations[parent].normalize();
    let at = world[index].w_axis.truncate() - world[parent].w_axis.truncate();
    let connected_anchor = (parent_rotation.inverse() * at).as_vec3().to_array();
    let (kind, limits) = match part {
        Part::LowerArm(_) | Part::LowerLeg(_) => {
            let mut turn = (parent_rotation.inverse() * rotations[index].normalize()).normalize();
            if turn.w < 0.0 {
                turn = -turn;
            }
            let rest = (2.0 * turn.x.atan2(turn.w)) as f32;
            let limits = if rest >= -0.02 {
                [rest.min(0.0) - 0.05, (rest + 0.05).max(2.4)]
            } else {
                [(rest - 0.05).min(-2.4), rest.max(0.0) + 0.05]
            };
            (JointKind::Hinge, limits)
        }
        _ => {
            let limit = part.ball_limit();
            (JointKind::Ball, [-limit, limit])
        }
    };
    Component::Joint {
        kind,
        connected_body: Some(scene.objects[parent].id.clone()),
        anchor: [0.0; 3],
        connected_anchor,
        axis: [1.0, 0.0, 0.0],
        limits: Some(limits),
        rest_length: 1.0,
        stiffness: 10.0,
        damping: 1.0,
        collide_connected: false,
        motor: None,
    }
}

impl ComponentWorkspace {
    /// The selected object, when it has an Animator and the scene can change.
    pub(super) fn ragdoll_root(&self) -> Option<String> {
        if self.runtime.in_play_mode() || self.selection.len() != 1 {
            return None;
        }
        let object = &self.session.scene().objects[self.selected_index?];
        object
            .components
            .iter()
            .any(|component| matches!(component.kind, Component::Animator { .. }))
            .then(|| object.id.clone())
    }

    pub(super) fn create_ragdoll_from_ui(&mut self) {
        let Some(root) = self.ragdoll_root() else {
            self.error = Some(Text::RagdollNeedsAnimator.plain().into());
            return;
        };
        let names = |parts: &[Part]| {
            parts
                .iter()
                .map(|part| part.label().plain())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let ragdoll = match plan(self.session.scene(), &root) {
            Ok(ragdoll) => ragdoll,
            Err(missing) => {
                self.console.push(
                    crate::console::Level::Warning,
                    Text::LabelCreateRagdoll.plain(),
                    format!(
                        "{} {}: {}",
                        Text::RagdollTooFew.plain(),
                        Text::RagdollMissing.plain(),
                        names(&missing)
                    ),
                );
                return;
            }
        };
        let revision = self.session.revision();
        let result: Result<u64, SceneError> = self.session.put_objects(revision, ragdoll.objects);
        if let Err(error) = result {
            self.error = Some(error.to_string());
            return;
        }
        self.refresh();
        let used = ragdoll
            .used
            .iter()
            .map(|(part, name)| format!("{} ({name})", part.label().plain()))
            .collect::<Vec<_>>()
            .join(", ");
        let mut message = format!("{}: {used}.", Text::RagdollUsed.plain());
        if !ragdoll.missing.is_empty() {
            message.push_str(&format!(
                " {}: {}.",
                Text::RagdollMissing.plain(),
                names(&ragdoll.missing)
            ));
        }
        self.console.push(
            crate::console::Level::Info,
            Text::LabelCreateRagdoll.plain(),
            message,
        );
    }
}

#[cfg(test)]
#[path = "component_ragdoll_tests.rs"]
mod tests;
