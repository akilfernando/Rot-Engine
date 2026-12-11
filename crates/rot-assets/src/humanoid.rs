//! The standard humanoid skeleton: 22 bones, named as Unity's Humanoid
//! avatar names them, and an automatic map from the bone names common rigs
//! use. Clip retargeting reads a model's whole map; Create Ragdoll reads
//! single names through [`bone_of`].
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{error, AssetError, ModelInfo};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Left,
    Right,
}

/// One standard bone. The order is the Humanoid list's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanBone {
    Hips,
    Spine,
    Chest,
    UpperChest,
    Neck,
    Head,
    LeftShoulder,
    LeftUpperArm,
    LeftLowerArm,
    LeftHand,
    RightShoulder,
    RightUpperArm,
    RightLowerArm,
    RightHand,
    LeftUpperLeg,
    LeftLowerLeg,
    LeftFoot,
    LeftToes,
    RightUpperLeg,
    RightLowerLeg,
    RightFoot,
    RightToes,
}

/// Standard bone to node path, as a model's `humanoid` map stores it.
pub type HumanoidMap = BTreeMap<HumanBone, String>;

impl HumanBone {
    pub const ALL: [Self; 22] = [
        Self::Hips,
        Self::Spine,
        Self::Chest,
        Self::UpperChest,
        Self::Neck,
        Self::Head,
        Self::LeftShoulder,
        Self::LeftUpperArm,
        Self::LeftLowerArm,
        Self::LeftHand,
        Self::RightShoulder,
        Self::RightUpperArm,
        Self::RightLowerArm,
        Self::RightHand,
        Self::LeftUpperLeg,
        Self::LeftLowerLeg,
        Self::LeftFoot,
        Self::LeftToes,
        Self::RightUpperLeg,
        Self::RightLowerLeg,
        Self::RightFoot,
        Self::RightToes,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hips => "Hips",
            Self::Spine => "Spine",
            Self::Chest => "Chest",
            Self::UpperChest => "Upper Chest",
            Self::Neck => "Neck",
            Self::Head => "Head",
            Self::LeftShoulder => "Left Shoulder",
            Self::LeftUpperArm => "Left Upper Arm",
            Self::LeftLowerArm => "Left Lower Arm",
            Self::LeftHand => "Left Hand",
            Self::RightShoulder => "Right Shoulder",
            Self::RightUpperArm => "Right Upper Arm",
            Self::RightLowerArm => "Right Lower Arm",
            Self::RightHand => "Right Hand",
            Self::LeftUpperLeg => "Left Upper Leg",
            Self::LeftLowerLeg => "Left Lower Leg",
            Self::LeftFoot => "Left Foot",
            Self::LeftToes => "Left Toes",
            Self::RightUpperLeg => "Right Upper Leg",
            Self::RightLowerLeg => "Right Lower Leg",
            Self::RightFoot => "Right Foot",
            Self::RightToes => "Right Toes",
        }
    }

    /// The fifteen bones Unity's Humanoid avatar requires.
    pub fn required(self) -> bool {
        !matches!(
            self,
            Self::Chest
                | Self::UpperChest
                | Self::Neck
                | Self::LeftShoulder
                | Self::RightShoulder
                | Self::LeftToes
                | Self::RightToes
        )
    }

    pub fn side(self) -> Option<Side> {
        match self {
            Self::LeftShoulder
            | Self::LeftUpperArm
            | Self::LeftLowerArm
            | Self::LeftHand
            | Self::LeftUpperLeg
            | Self::LeftLowerLeg
            | Self::LeftFoot
            | Self::LeftToes => Some(Side::Left),
            Self::RightShoulder
            | Self::RightUpperArm
            | Self::RightLowerArm
            | Self::RightHand
            | Self::RightUpperLeg
            | Self::RightLowerLeg
            | Self::RightFoot
            | Self::RightToes => Some(Side::Right),
            _ => None,
        }
    }
}

/// The bone a node name stands for, in the spellings common rigs use:
/// Mixamo (`mixamorig:LeftUpLeg`, `Spine1`), Unreal (`thigh_l`,
/// `spine_01`, `clavicle_l`, `ball_l`), Blender (`upper_arm.L`, `shin.L`),
/// 3ds Max Biped (`Bip01 L Thigh`), Unity Humanoid (`LeftUpperArm`) and plain
/// names. Every numbered spine bone reads as Spine; [`auto_map`] gives the
/// ones above it to Chest and Upper Chest.
pub fn bone_of(name: &str) -> Option<HumanBone> {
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
    let sided = |left, right| match side {
        Some(Side::Left) => Some(left),
        Some(Side::Right) => Some(right),
        None => None,
    };
    use HumanBone::*;
    match (side, core) {
        (None, "hips" | "hip" | "pelvis") => Some(Hips),
        (None, "spine" | "torso") => Some(Spine),
        (None, "chest") => Some(Chest),
        (None, "upperchest") => Some(UpperChest),
        (None, "neck") => Some(Neck),
        (None, "head") => Some(Head),
        (Some(_), "shoulder" | "clavicle" | "collar" | "collarbone") => {
            sided(LeftShoulder, RightShoulder)
        }
        (Some(_), "arm" | "upperarm" | "uparm") => sided(LeftUpperArm, RightUpperArm),
        (Some(_), "forearm" | "lowerarm") => sided(LeftLowerArm, RightLowerArm),
        (Some(_), "hand" | "wrist") => sided(LeftHand, RightHand),
        (Some(_), "upleg" | "upperleg" | "thigh") => sided(LeftUpperLeg, RightUpperLeg),
        (Some(_), "leg" | "lowerleg" | "shin" | "calf" | "knee") => {
            sided(LeftLowerLeg, RightLowerLeg)
        }
        (Some(_), "foot" | "ankle") => sided(LeftFoot, RightFoot),
        (Some(_), "toe" | "toes" | "toebase" | "ball") => sided(LeftToes, RightToes),
        _ => None,
    }
}

/// A model's nodes depth first, parents before children and siblings in
/// name order: the order the automatic map reads them in.
pub fn hierarchy_order(info: &ModelInfo) -> Vec<&str> {
    let mut children: BTreeMap<Option<&str>, Vec<&str>> = BTreeMap::new();
    for (path, node) in &info.nodes {
        children
            .entry(node.parent.as_deref())
            .or_default()
            .push(path);
    }
    let mut order = Vec::with_capacity(info.nodes.len());
    let mut stack: Vec<&str> = children
        .get(&None)
        .map(|roots| roots.iter().rev().copied().collect())
        .unwrap_or_default();
    while let Some(path) = stack.pop() {
        order.push(path);
        if let Some(below) = children.get(&Some(path)) {
            stack.extend(below.iter().rev());
        }
    }
    order
}

/// The bones found by name, without the model's edited entries. Only skin
/// joints are read when the model has a skin. The first node in hierarchy
/// order wins each bone; numbered spine bones fill Spine, Chest and Upper
/// Chest in turn.
pub fn auto_map(info: &ModelInfo) -> HumanoidMap {
    let joints: Vec<&str> = info
        .skins
        .iter()
        .flat_map(|skin| skin.joints.iter().map(String::as_str))
        .collect();
    let mut map = HumanoidMap::new();
    for path in hierarchy_order(info) {
        if !joints.is_empty() && !joints.contains(&path) {
            continue;
        }
        let Some(bone) = bone_of(&info.nodes[path].name) else {
            continue;
        };
        let slot = if bone == HumanBone::Spine {
            [HumanBone::Spine, HumanBone::Chest, HumanBone::UpperChest]
                .into_iter()
                .find(|slot| !map.contains_key(slot))
        } else {
            Some(bone).filter(|bone| !map.contains_key(bone))
        };
        if let Some(slot) = slot {
            map.insert(slot, path.to_owned());
        }
    }
    map
}

/// What the Humanoid list shows: the automatic map with the model's edited
/// entries over it, the required bones nothing maps, and why an edited
/// entry was not used.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Humanoid {
    pub bones: HumanoidMap,
    pub missing: Vec<HumanBone>,
    pub problems: Vec<String>,
}

impl Humanoid {
    pub fn of(info: &ModelInfo) -> Self {
        let mut bones = auto_map(info);
        let mut problems = Vec::new();
        for (bone, path) in &info.humanoid {
            if info.nodes.contains_key(path) {
                bones.insert(*bone, path.clone());
            } else {
                problems.push(format!(
                    "Humanoid {} names {path:?}, which is not a node of this model.",
                    bone.label()
                ));
            }
        }
        let missing = HumanBone::ALL
            .into_iter()
            .filter(|bone| bone.required() && !bones.contains_key(bone))
            .collect();
        Self {
            bones,
            missing,
            problems,
        }
    }

    /// The map, or an error naming each required bone it lacks.
    pub fn complete(self) -> Result<HumanoidMap, AssetError> {
        if let Some(problem) = self.problems.into_iter().next() {
            return Err(error(problem));
        }
        if !self.missing.is_empty() {
            let names: Vec<&str> = self.missing.iter().map(|bone| bone.label()).collect();
            return Err(error(format!(
                "No bone found for the humanoid {}.",
                names.join(", ")
            )));
        }
        Ok(self.bones)
    }
}

/// The model's complete humanoid map, or an error naming what is missing.
pub fn map(info: &ModelInfo) -> Result<HumanoidMap, AssetError> {
    Humanoid::of(info).complete()
}
