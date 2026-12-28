//! The standard humanoid skeleton: 22 body bones and 30 finger bones, named
//! as Unity's Humanoid avatar names them, and an automatic map from the bone
//! names common rigs use. Clip retargeting reads a model's whole map; Create
//! Ragdoll reads single names through [`bone_of`].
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
    LeftThumbProximal,
    LeftThumbIntermediate,
    LeftThumbDistal,
    LeftIndexProximal,
    LeftIndexIntermediate,
    LeftIndexDistal,
    LeftMiddleProximal,
    LeftMiddleIntermediate,
    LeftMiddleDistal,
    LeftRingProximal,
    LeftRingIntermediate,
    LeftRingDistal,
    LeftLittleProximal,
    LeftLittleIntermediate,
    LeftLittleDistal,
    RightThumbProximal,
    RightThumbIntermediate,
    RightThumbDistal,
    RightIndexProximal,
    RightIndexIntermediate,
    RightIndexDistal,
    RightMiddleProximal,
    RightMiddleIntermediate,
    RightMiddleDistal,
    RightRingProximal,
    RightRingIntermediate,
    RightRingDistal,
    RightLittleProximal,
    RightLittleIntermediate,
    RightLittleDistal,
}

/// A finger of a hand, thumb first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Finger {
    Thumb,
    Index,
    Middle,
    Ring,
    Little,
}

/// Standard bone to node path, as a model's `humanoid` map stores it.
pub type HumanoidMap = BTreeMap<HumanBone, String>;

impl HumanBone {
    pub const ALL: [Self; 52] = [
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
        Self::LeftThumbProximal,
        Self::LeftThumbIntermediate,
        Self::LeftThumbDistal,
        Self::LeftIndexProximal,
        Self::LeftIndexIntermediate,
        Self::LeftIndexDistal,
        Self::LeftMiddleProximal,
        Self::LeftMiddleIntermediate,
        Self::LeftMiddleDistal,
        Self::LeftRingProximal,
        Self::LeftRingIntermediate,
        Self::LeftRingDistal,
        Self::LeftLittleProximal,
        Self::LeftLittleIntermediate,
        Self::LeftLittleDistal,
        Self::RightThumbProximal,
        Self::RightThumbIntermediate,
        Self::RightThumbDistal,
        Self::RightIndexProximal,
        Self::RightIndexIntermediate,
        Self::RightIndexDistal,
        Self::RightMiddleProximal,
        Self::RightMiddleIntermediate,
        Self::RightMiddleDistal,
        Self::RightRingProximal,
        Self::RightRingIntermediate,
        Self::RightRingDistal,
        Self::RightLittleProximal,
        Self::RightLittleIntermediate,
        Self::RightLittleDistal,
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
            Self::LeftThumbProximal => "Left Thumb Proximal",
            Self::LeftThumbIntermediate => "Left Thumb Intermediate",
            Self::LeftThumbDistal => "Left Thumb Distal",
            Self::LeftIndexProximal => "Left Index Proximal",
            Self::LeftIndexIntermediate => "Left Index Intermediate",
            Self::LeftIndexDistal => "Left Index Distal",
            Self::LeftMiddleProximal => "Left Middle Proximal",
            Self::LeftMiddleIntermediate => "Left Middle Intermediate",
            Self::LeftMiddleDistal => "Left Middle Distal",
            Self::LeftRingProximal => "Left Ring Proximal",
            Self::LeftRingIntermediate => "Left Ring Intermediate",
            Self::LeftRingDistal => "Left Ring Distal",
            Self::LeftLittleProximal => "Left Little Proximal",
            Self::LeftLittleIntermediate => "Left Little Intermediate",
            Self::LeftLittleDistal => "Left Little Distal",
            Self::RightThumbProximal => "Right Thumb Proximal",
            Self::RightThumbIntermediate => "Right Thumb Intermediate",
            Self::RightThumbDistal => "Right Thumb Distal",
            Self::RightIndexProximal => "Right Index Proximal",
            Self::RightIndexIntermediate => "Right Index Intermediate",
            Self::RightIndexDistal => "Right Index Distal",
            Self::RightMiddleProximal => "Right Middle Proximal",
            Self::RightMiddleIntermediate => "Right Middle Intermediate",
            Self::RightMiddleDistal => "Right Middle Distal",
            Self::RightRingProximal => "Right Ring Proximal",
            Self::RightRingIntermediate => "Right Ring Intermediate",
            Self::RightRingDistal => "Right Ring Distal",
            Self::RightLittleProximal => "Right Little Proximal",
            Self::RightLittleIntermediate => "Right Little Intermediate",
            Self::RightLittleDistal => "Right Little Distal",
        }
    }

    /// The fifteen bones Unity's Humanoid avatar requires. Every finger
    /// bone is optional.
    pub fn required(self) -> bool {
        self.finger().is_none()
            && !matches!(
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

    /// A finger bone's finger and segment, 0 nearest the hand.
    pub fn finger(self) -> Option<(Finger, u8)> {
        let finger = (self as usize).checked_sub(22)? % 15;
        let which = [
            Finger::Thumb,
            Finger::Index,
            Finger::Middle,
            Finger::Ring,
            Finger::Little,
        ][finger / 3];
        Some((which, (finger % 3) as u8))
    }

    /// The finger bone of `side`, `finger` and `segment` (0 to 2).
    pub fn of_finger(side: Side, finger: Finger, segment: u8) -> Option<Self> {
        if segment > 2 {
            return None;
        }
        let hand = match side {
            Side::Left => 22,
            Side::Right => 37,
        };
        Some(Self::ALL[hand + finger as usize * 3 + usize::from(segment)])
    }

    pub fn side(self) -> Option<Side> {
        if self.finger().is_some() {
            return Some(if (self as usize) < 37 {
                Side::Left
            } else {
                Side::Right
            });
        }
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
    if let Some(side) = side {
        if let Some((finger, segment)) = finger_of(&core) {
            return HumanBone::of_finger(side, finger, segment);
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

/// A finger and segment from a name's core, its side already taken off:
/// Mixamo `HandIndex1`, Unreal `index_01`, Blender `f_index.01` and
/// `thumb.01`, 3ds Max Biped `Finger0`, `Finger01` and `Finger12` (finger,
/// then segment), and Unity `IndexProximal`. Segments count from 1 except
/// in Biped names; a fourth segment or an `_end` node is not a bone.
fn finger_of(core: &str) -> Option<(Finger, u8)> {
    let rest = core.strip_prefix("hand").unwrap_or(core);
    if let Some(digits) = rest.strip_prefix("finger") {
        let digits = digits.as_bytes();
        if !(1..=2).contains(&digits.len()) || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let finger = [
            Finger::Thumb,
            Finger::Index,
            Finger::Middle,
            Finger::Ring,
            Finger::Little,
        ]
        .get(usize::from(digits[0] - b'0'))
        .copied()?;
        let segment = digits.get(1).map_or(0, |digit| digit - b'0');
        return (segment <= 2).then_some((finger, segment));
    }
    const WORDS: [(&str, Finger); 7] = [
        ("thumb", Finger::Thumb),
        ("index", Finger::Index),
        ("middle", Finger::Middle),
        ("ring", Finger::Ring),
        ("pinky", Finger::Little),
        ("pinkie", Finger::Little),
        ("little", Finger::Little),
    ];
    let rest = rest
        .strip_prefix('f')
        .filter(|after| WORDS.iter().any(|(word, _)| after.starts_with(word)))
        .unwrap_or(rest);
    let (finger, segment) = WORDS
        .iter()
        .find_map(|(word, finger)| rest.strip_prefix(word).map(|segment| (*finger, segment)))?;
    let segment = match segment {
        "proximal" => 0,
        "intermediate" => 1,
        "distal" => 2,
        digits if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
            match digits.parse::<u8>().ok()? {
                number @ 1..=3 => number - 1,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some((finger, segment))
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
    let mut map = HumanoidMap::new();
    for path in candidates(info) {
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
/// entry was not used. An edited entry with an empty path maps the bone to
/// no node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Humanoid {
    pub bones: HumanoidMap,
    pub missing: Vec<HumanBone>,
    pub problems: Vec<String>,
}

/// The nodes a bone can map to, in hierarchy order: the skin's joints in a
/// skinned model, else every node.
pub fn candidates(info: &ModelInfo) -> Vec<&str> {
    let joints: Vec<&str> = info
        .skins
        .iter()
        .flat_map(|skin| skin.joints.iter().map(String::as_str))
        .collect();
    hierarchy_order(info)
        .into_iter()
        .filter(|path| joints.is_empty() || joints.contains(path))
        .collect()
}

/// Check edited entries for `info` before they are written: each names a
/// node of the model, or is empty for no node.
pub fn validate_edits(info: &ModelInfo, edits: &HumanoidMap) -> Result<(), AssetError> {
    for (bone, path) in edits {
        if !path.is_empty() && !info.nodes.contains_key(path) {
            return Err(error(format!(
                "Humanoid {} names {path:?}, which is not a node of this model.",
                bone.label()
            )));
        }
    }
    Ok(())
}

impl Humanoid {
    pub fn of(info: &ModelInfo) -> Self {
        let mut bones = auto_map(info);
        let mut problems = Vec::new();
        for (bone, path) in &info.humanoid {
            if path.is_empty() {
                bones.remove(bone);
            } else if info.nodes.contains_key(path) {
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
