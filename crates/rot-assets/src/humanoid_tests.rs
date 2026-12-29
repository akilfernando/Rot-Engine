//! The humanoid bone map: names from common rigs, the Runner's skeleton and
//! the named error for a missing bone.
use super::humanoid::{auto_map, bone_of, map, HumanBone, Humanoid};
use super::*;

/// A model whose nodes are `(name, parent name)` in order, every one a
/// skin joint except the first (the scene root).
pub(crate) fn rig(bones: &[(&str, Option<&str>)]) -> ModelInfo {
    let mut nodes = BTreeMap::new();
    let mut paths: BTreeMap<&str, String> = BTreeMap::new();
    for &(name, parent) in bones {
        let parent = parent.map(|parent| paths[parent].clone());
        let path = match &parent {
            Some(parent) => format!("{parent}/{name}"),
            None => name.to_owned(),
        };
        paths.insert(name, path.clone());
        nodes.insert(
            path,
            ModelNode {
                name: name.into(),
                parent,
                translation: [0.0; 3],
                rotation: [0.0; 3],
                scale: [1.0; 3],
                mesh_id: None,
                material: None,
                light: None,
                camera: None,
                skin: None,
                lod_mesh_ids: Vec::new(),
                shape_weights: Default::default(),
            },
        );
    }
    let joints = bones
        .iter()
        .skip(1)
        .map(|(name, _)| paths[name].clone())
        .collect::<Vec<_>>();
    ModelInfo {
        id: "rig".into(),
        source: "Assets/rig.glb".into(),
        hash: String::new(),
        nodes,
        materials: BTreeMap::new(),
        warnings: Vec::new(),
        clips: BTreeMap::new(),
        skins: vec![ModelSkin {
            name: String::new(),
            skeleton: None,
            inverse_bind_matrices: vec![[0.0; 16]; joints.len()],
            joints,
        }],
        import_scale: None,
        lods: Vec::new(),
        retarget_from: Vec::new(),
        humanoid: BTreeMap::new(),
        retarget_problems: Vec::new(),
    }
}

/// Bone to node name, for comparing maps by name.
fn names(model: &ModelInfo, map: &humanoid::HumanoidMap) -> Vec<(HumanBone, String)> {
    map.iter()
        .map(|(bone, path)| (*bone, model.nodes[path].name.clone()))
        .collect()
}

/// The UE4 mannequin's names, with the twist and IK bones it carries.
pub(crate) const UNREAL: &[(&str, Option<&str>)] = &[
    ("root", None),
    ("pelvis", Some("root")),
    ("spine_01", Some("pelvis")),
    ("spine_02", Some("spine_01")),
    ("spine_03", Some("spine_02")),
    ("clavicle_l", Some("spine_03")),
    ("upperarm_l", Some("clavicle_l")),
    ("upperarm_twist_01_l", Some("upperarm_l")),
    ("lowerarm_l", Some("upperarm_l")),
    ("lowerarm_twist_01_l", Some("lowerarm_l")),
    ("hand_l", Some("lowerarm_l")),
    ("clavicle_r", Some("spine_03")),
    ("upperarm_r", Some("clavicle_r")),
    ("lowerarm_r", Some("upperarm_r")),
    ("hand_r", Some("lowerarm_r")),
    ("neck_01", Some("spine_03")),
    ("head", Some("neck_01")),
    ("thigh_l", Some("pelvis")),
    ("calf_l", Some("thigh_l")),
    ("calf_twist_01_l", Some("calf_l")),
    ("foot_l", Some("calf_l")),
    ("ball_l", Some("foot_l")),
    ("thigh_r", Some("pelvis")),
    ("calf_r", Some("thigh_r")),
    ("foot_r", Some("calf_r")),
    ("ball_r", Some("foot_r")),
    ("ik_foot_root", Some("root")),
    ("ik_foot_l", Some("ik_foot_root")),
];

const BLENDER: &[(&str, Option<&str>)] = &[
    ("Armature", None),
    ("DEF-hips", Some("Armature")),
    ("DEF-spine", Some("DEF-hips")),
    ("DEF-spine.001", Some("DEF-spine")),
    ("DEF-spine.002", Some("DEF-spine.001")),
    ("DEF-shoulder.L", Some("DEF-spine.002")),
    ("DEF-upper_arm.L", Some("DEF-shoulder.L")),
    ("DEF-forearm.L", Some("DEF-upper_arm.L")),
    ("DEF-hand.L", Some("DEF-forearm.L")),
    ("DEF-shoulder.R", Some("DEF-spine.002")),
    ("DEF-upper_arm.R", Some("DEF-shoulder.R")),
    ("DEF-forearm.R", Some("DEF-upper_arm.R")),
    ("DEF-hand.R", Some("DEF-forearm.R")),
    ("DEF-neck", Some("DEF-spine.002")),
    ("DEF-head", Some("DEF-neck")),
    ("DEF-thigh.L", Some("DEF-hips")),
    ("DEF-shin.L", Some("DEF-thigh.L")),
    ("DEF-foot.L", Some("DEF-shin.L")),
    ("DEF-toe.L", Some("DEF-foot.L")),
    ("DEF-thigh.R", Some("DEF-hips")),
    ("DEF-shin.R", Some("DEF-thigh.R")),
    ("DEF-foot.R", Some("DEF-shin.R")),
    ("DEF-toe.R", Some("DEF-foot.R")),
];

#[test]
fn bone_names_from_common_rigs_read_as_standard_bones() {
    use HumanBone::*;
    for (name, bone) in [
        ("Hips", Hips),
        ("mixamorig:Hips", Hips),
        ("pelvis", Hips),
        ("Bip01 Pelvis", Hips),
        ("spine_01", Spine),
        ("Spine2", Spine),
        ("spine.002", Spine),
        ("Chest", Chest),
        ("UpperChest", UpperChest),
        ("neck_01", Neck),
        ("HEAD", Head),
        ("LeftShoulder", LeftShoulder),
        ("clavicle_r", RightShoulder),
        ("Bip01 L Clavicle", LeftShoulder),
        ("LeftArm", LeftUpperArm),
        ("upper_arm.R", RightUpperArm),
        ("RightUpperArm", RightUpperArm),
        ("mixamorig:LeftForeArm", LeftLowerArm),
        ("lowerarm_r", RightLowerArm),
        ("LeftHand", LeftHand),
        ("hand.R", RightHand),
        ("LeftUpLeg", LeftUpperLeg),
        ("thigh_r", RightUpperLeg),
        ("RightLeg", RightLowerLeg),
        ("calf_l", LeftLowerLeg),
        ("shin.L", LeftLowerLeg),
        ("LeftFoot", LeftFoot),
        ("foot_r", RightFoot),
        ("mixamorig:LeftToeBase", LeftToes),
        ("ball_l", LeftToes),
        ("Bip01 R Toe0", RightToes),
    ] {
        assert_eq!(bone_of(name), Some(bone), "{name}");
    }
    for name in [
        "HipsCtrl",
        "LeftFootIK",
        "LeftKneeCtrl",
        "Head_end",
        "LeftToes_end",
        "LeftHandIndex3_end",
        "LeftHandIndex4",
        "index_metacarpal_l",
        "Finger0",
        "upperarm_twist_01_l",
        "ik_foot_l",
        "Arm",
        "Leg",
        "Root",
    ] {
        assert_eq!(bone_of(name), None, "{name}");
    }
}

#[test]
fn the_runner_maps_every_standard_bone() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/runner-wave/Assets/Runner.glb");
    let runner = glb::decode("runner", "Assets/Runner.glb", &fs::read(path).unwrap())
        .unwrap()
        .info;
    let mut found = map(&runner).unwrap();
    // Two thumb and three index bones on each hand.
    let fingers: Vec<(HumanBone, String)> = names(&runner, &found)
        .into_iter()
        .filter(|(bone, _)| bone.finger().is_some())
        .collect();
    use HumanBone::*;
    assert_eq!(
        fingers,
        [
            (LeftThumbProximal, "LeftHandThumb1"),
            (LeftThumbIntermediate, "LeftHandThumb2"),
            (LeftIndexProximal, "LeftHandIndex1"),
            (LeftIndexIntermediate, "LeftHandIndex2"),
            (LeftIndexDistal, "LeftHandIndex3"),
            (RightThumbProximal, "RightHandThumb1"),
            (RightThumbIntermediate, "RightHandThumb2"),
            (RightIndexProximal, "RightHandIndex1"),
            (RightIndexIntermediate, "RightHandIndex2"),
            (RightIndexDistal, "RightHandIndex3"),
        ]
        .map(|(bone, name)| (bone, name.to_owned()))
    );
    found.retain(|bone, _| bone.finger().is_none());
    assert_eq!(found.len(), 22, "{found:?}");
    let expected = [
        "Hips",
        "Spine",
        "Chest",
        "UpperChest",
        "Neck",
        "Head",
        "LeftShoulder",
        "LeftArm",
        "LeftForeArm",
        "LeftHand",
        "RightShoulder",
        "RightArm",
        "RightForeArm",
        "RightHand",
        "LeftUpLeg",
        "LeftLeg",
        "LeftFoot",
        "LeftToes",
        "RightUpLeg",
        "RightLeg",
        "RightFoot",
        "RightToes",
    ];
    let got: Vec<String> = names(&runner, &found)
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(got, expected);
    let required = HumanBone::ALL.iter().filter(|bone| bone.required()).count();
    assert_eq!(required, 15);
}

#[test]
fn finger_names_from_common_rigs_read_as_finger_bones() {
    use HumanBone::*;
    for (name, bone) in [
        ("LeftHandIndex1", LeftIndexProximal),
        ("mixamorig:RightHandThumb2", RightThumbIntermediate),
        ("mixamorig:LeftHandPinky3", LeftLittleDistal),
        ("index_03_r", RightIndexDistal),
        ("pinky_01_l", LeftLittleProximal),
        ("ring_02_r", RightRingIntermediate),
        ("f_middle.02.L", LeftMiddleIntermediate),
        ("DEF-thumb.01.R", RightThumbProximal),
        ("Bip01 L Finger0", LeftThumbProximal),
        ("Bip01 R Finger12", RightIndexDistal),
        ("Bip01 L Finger42", LeftLittleDistal),
        ("LeftRingProximal", LeftRingProximal),
        ("Left Little Distal", LeftLittleDistal),
        ("RightMiddleIntermediate", RightMiddleIntermediate),
    ] {
        assert_eq!(bone_of(name), Some(bone), "{name}");
        assert!(!bone.required(), "{bone:?} is optional");
    }
    assert_eq!(HumanBone::ALL.len(), 52);
    for bone in HumanBone::ALL {
        if let Some((finger, segment)) = bone.finger() {
            assert_eq!(
                HumanBone::of_finger(bone.side().unwrap(), finger, segment),
                Some(bone)
            );
        }
    }
    assert_eq!(LeftLittleDistal.label(), "Left Little Distal");
    assert_eq!(
        RightThumbProximal.side(),
        Some(humanoid::Side::Right),
        "fingers keep their hand's side"
    );
}

#[test]
fn an_empty_edited_entry_maps_the_bone_to_no_node() {
    let mut model = rig(UNREAL);
    model.humanoid.insert(HumanBone::LeftToes, String::new());
    let report = Humanoid::of(&model);
    assert!(!report.bones.contains_key(&HumanBone::LeftToes));
    assert!(report.missing.is_empty() && report.problems.is_empty());
    model.humanoid.insert(HumanBone::LeftHand, String::new());
    let message = map(&model).unwrap_err().to_string();
    assert!(message.contains("Left Hand"), "{message}");
}

#[test]
fn unreal_and_blender_rigs_map_every_required_bone() {
    use HumanBone::*;
    let unreal = rig(UNREAL);
    let found = map(&unreal).unwrap();
    assert_eq!(
        names(&unreal, &found),
        [
            (Hips, "pelvis"),
            (Spine, "spine_01"),
            (Chest, "spine_02"),
            (UpperChest, "spine_03"),
            (Neck, "neck_01"),
            (Head, "head"),
            (LeftShoulder, "clavicle_l"),
            (LeftUpperArm, "upperarm_l"),
            (LeftLowerArm, "lowerarm_l"),
            (LeftHand, "hand_l"),
            (RightShoulder, "clavicle_r"),
            (RightUpperArm, "upperarm_r"),
            (RightLowerArm, "lowerarm_r"),
            (RightHand, "hand_r"),
            (LeftUpperLeg, "thigh_l"),
            (LeftLowerLeg, "calf_l"),
            (LeftFoot, "foot_l"),
            (LeftToes, "ball_l"),
            (RightUpperLeg, "thigh_r"),
            (RightLowerLeg, "calf_r"),
            (RightFoot, "foot_r"),
            (RightToes, "ball_r"),
        ]
        .map(|(bone, name)| (bone, name.to_owned()))
    );
    let blender = rig(BLENDER);
    let found = map(&blender).unwrap();
    assert_eq!(found.len(), 22);
    for (bone, name) in [
        (Hips, "DEF-hips"),
        (Spine, "DEF-spine"),
        (Chest, "DEF-spine.001"),
        (UpperChest, "DEF-spine.002"),
        (LeftUpperArm, "DEF-upper_arm.L"),
        (RightLowerLeg, "DEF-shin.R"),
        (LeftToes, "DEF-toe.L"),
    ] {
        assert_eq!(blender.nodes[&found[&bone]].name, name, "{bone:?}");
    }
    // Without the DEF- prefix too.
    let plain: Vec<(String, Option<String>)> = BLENDER
        .iter()
        .map(|(name, parent)| {
            let strip = |name: &str| name.trim_start_matches("DEF-").to_owned();
            (strip(name), parent.map(strip))
        })
        .collect();
    let plain: Vec<(&str, Option<&str>)> = plain
        .iter()
        .map(|(name, parent)| (name.as_str(), parent.as_deref()))
        .collect();
    assert_eq!(map(&rig(&plain)).unwrap().len(), 22);
}

#[test]
fn the_first_match_in_hierarchy_order_wins_and_only_joints_count() {
    let mut model = rig(&[
        ("Armature", None),
        ("Hips", Some("Armature")),
        ("Spine", Some("Hips")),
        ("Spine1", Some("Spine")),
        ("Spine2", Some("Spine1")),
        ("Spine3", Some("Spine2")),
        ("Neck", Some("Spine3")),
        ("Neck1", Some("Neck")),
    ]);
    let found = auto_map(&model);
    let name = |bone| model.nodes[&found[&bone]].name.as_str();
    assert_eq!(name(HumanBone::Spine), "Spine");
    assert_eq!(name(HumanBone::Chest), "Spine1");
    assert_eq!(name(HumanBone::UpperChest), "Spine2");
    assert_eq!(name(HumanBone::Neck), "Neck");
    // A node that is not a skin joint is not a bone.
    let hips = found[&HumanBone::Hips].clone();
    model.skins[0].joints.retain(|joint| *joint != hips);
    assert!(!auto_map(&model).contains_key(&HumanBone::Hips));
}

#[test]
fn a_missing_required_bone_is_named() {
    let without: Vec<(&str, Option<&str>)> = UNREAL
        .iter()
        .copied()
        .filter(|(name, _)| *name != "lowerarm_l" && *name != "foot_r")
        .map(|(name, parent)| match name {
            "lowerarm_twist_01_l" | "hand_l" => (name, Some("upperarm_l")),
            "ball_r" => (name, Some("calf_r")),
            _ => (name, parent),
        })
        .collect();
    let model = rig(&without);
    let report = Humanoid::of(&model);
    assert_eq!(
        report.missing,
        [HumanBone::LeftLowerArm, HumanBone::RightFoot]
    );
    let message = map(&model).unwrap_err().to_string();
    assert!(message.contains("Left Lower Arm, Right Foot"), "{message}");
}

#[test]
fn edited_entries_replace_found_bones_and_must_name_a_node() {
    let mut model = rig(UNREAL);
    let twist = model
        .nodes
        .iter()
        .find(|(_, node)| node.name == "upperarm_twist_01_l")
        .unwrap()
        .0
        .clone();
    model
        .humanoid
        .insert(HumanBone::LeftUpperArm, twist.clone());
    assert_eq!(map(&model).unwrap()[&HumanBone::LeftUpperArm], twist);
    model
        .humanoid
        .insert(HumanBone::LeftHand, "root/nowhere".into());
    let message = map(&model).unwrap_err().to_string();
    assert!(
        message.contains("Left Hand") && message.contains("root/nowhere"),
        "{message}"
    );
}
