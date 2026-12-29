//! Retargeting: a model onto itself, a second skeleton with other names,
//! axes and proportions, and the same bytes from the same input.
use super::glb::{ClipFile, ClipTrack};
use super::glb_retarget::Skeleton;
use super::humanoid::{map, HumanBone};
use super::humanoid_tests::rig;
use super::*;
use glam::{DQuat, DVec3, EulerRot};

fn runner() -> glb::DecodedModel {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/runner-wave/Assets/Runner.glb");
    glb::decode("runner", "Assets/Runner.glb", &fs::read(path).unwrap()).unwrap()
}

/// Model-space rotation and position of every node with `clip` sampled at
/// `time`, by node path.
fn posed(model: &ModelInfo, clip: &[u8], time: f32) -> BTreeMap<String, (DQuat, DVec3)> {
    let file: ClipFile = serde_json::from_slice(clip).unwrap();
    let skeleton = Skeleton::new(model);
    let tracks = skeleton.tracks(&file.tracks).unwrap();
    let world = skeleton.world(&skeleton.sampled(&tracks, time));
    skeleton
        .paths
        .iter()
        .zip(world)
        .map(|(path, (rotation, matrix))| {
            ((*path).to_owned(), (rotation, matrix.w_axis.truncate()))
        })
        .collect()
}

fn key_times(clip: &[u8]) -> Vec<f32> {
    let file: ClipFile = serde_json::from_slice(clip).unwrap();
    let mut times: Vec<f32> = file
        .tracks
        .iter()
        .flat_map(|track: &ClipTrack| track.times.clone())
        .collect();
    times.sort_by(f32::total_cmp);
    times.dedup();
    times
}

#[test]
fn retargeting_the_runner_onto_itself_reproduces_each_clip() {
    let runner = runner();
    let model = &runner.info;
    let bones = map(model).unwrap();
    assert!(!model.clips.is_empty());
    for (name, clip) in &model.clips {
        let source = &runner.clips[&clip.id];
        let copy = retarget_clip(name, model, source, &bones, model, &bones).unwrap();
        assert_eq!(copy.duration, clip.duration, "{name}");
        let times = key_times(source);
        assert!(times.len() > 2, "{name}");
        let mut worst: f64 = 0.0;
        for &time in &times {
            let (want, got) = (posed(model, source, time), posed(model, &copy.bytes, time));
            for path in bones.values() {
                let (a, b) = (want[path], got[path]);
                worst = worst.max(a.0.angle_between(b.0)).max(a.1.distance(b.1));
            }
        }
        assert!(worst < 1e-5, "{name}: {worst}");
    }
}

#[test]
fn the_same_input_bakes_the_same_bytes() {
    let runner = runner();
    let model = &runner.info;
    let bones = map(model).unwrap();
    let (name, clip) = model.clips.iter().next().unwrap();
    let source = &runner.clips[&clip.id];
    let first = retarget_clip(name, model, source, &bones, model, &bones).unwrap();
    let second = retarget_clip(name, model, source, &bones, model, &bones).unwrap();
    assert_eq!(first.bytes, second.bytes);
    let (source_model, target_model, clip) = (mixamo(), unreal(), swing());
    let (a, b) = (map(&source_model).unwrap(), map(&target_model).unwrap());
    let first = retarget_clip("Swing", &source_model, &clip, &a, &target_model, &b).unwrap();
    let second = retarget_clip("Swing", &source_model, &clip, &a, &target_model, &b).unwrap();
    assert_eq!(first.bytes, second.bytes);
}

/// A model built from model-space rest positions and rotations.
fn built(bones: &[(&str, Option<&str>, DVec3, DQuat)]) -> ModelInfo {
    let names: Vec<(&str, Option<&str>)> = bones
        .iter()
        .map(|(name, parent, ..)| (*name, *parent))
        .collect();
    let mut model = rig(&names);
    let mut world: BTreeMap<&str, (DVec3, DQuat)> = BTreeMap::new();
    for &(name, parent, at, rotation) in bones {
        let (parent_at, parent_rotation) = parent
            .map(|parent| world[parent])
            .unwrap_or((DVec3::ZERO, DQuat::IDENTITY));
        world.insert(name, (at, rotation));
        let translation = parent_rotation.inverse() * (at - parent_at);
        let (z, y, x) = (parent_rotation.inverse() * rotation).to_euler(EulerRot::ZYX);
        let node = model
            .nodes
            .values_mut()
            .find(|node| node.name == name)
            .unwrap();
        node.translation = translation.to_array().map(|n| n as f32);
        node.rotation = [x, y, z].map(|n| n as f32);
    }
    model
}

/// Rest positions of a T-posed figure with its hips 1 m up, facing +Z.
fn figure() -> Vec<(&'static str, Option<&'static str>, DVec3)> {
    let v = DVec3::new;
    let mut bones = vec![
        ("Armature", None, v(0.0, 0.0, 0.0)),
        ("Hips", Some("Armature"), v(0.0, 1.0, 0.0)),
        ("Spine", Some("Hips"), v(0.0, 1.1, 0.0)),
        ("Chest", Some("Spine"), v(0.0, 1.25, 0.0)),
        ("UpperChest", Some("Chest"), v(0.0, 1.4, 0.0)),
        ("Neck", Some("UpperChest"), v(0.0, 1.55, 0.0)),
        ("Head", Some("Neck"), v(0.0, 1.65, 0.0)),
    ];
    for (side, x) in [("Left", 1.0), ("Right", -1.0)] {
        let name = |bone: &str| -> &'static str { format!("{side}{bone}").leak() };
        bones.extend([
            (name("Shoulder"), Some("UpperChest"), v(0.05 * x, 1.5, 0.0)),
            (name("Arm"), Some(name("Shoulder")), v(0.15 * x, 1.5, 0.0)),
            (name("ForeArm"), Some(name("Arm")), v(0.4 * x, 1.5, 0.0)),
            (name("Hand"), Some(name("ForeArm")), v(0.65 * x, 1.5, 0.0)),
            (name("UpLeg"), Some("Hips"), v(0.1 * x, 0.95, 0.0)),
            (name("Leg"), Some(name("UpLeg")), v(0.1 * x, 0.5, 0.0)),
            (name("Foot"), Some(name("Leg")), v(0.1 * x, 0.05, 0.0)),
            (name("Toes"), Some(name("Foot")), v(0.1 * x, 0.0, 0.1)),
        ]);
    }
    bones
}

/// The figure with Mixamo-style names and unrotated bone axes.
fn mixamo() -> ModelInfo {
    let bones: Vec<_> = figure()
        .into_iter()
        .map(|(name, parent, at)| (name, parent, at, DQuat::IDENTITY))
        .collect();
    built(&bones)
}

/// The figure with Unreal names, a turned axis on every bone, an extra
/// spine bone, half the height and arms at 0.7 of their length.
fn unreal() -> ModelInfo {
    let rename = |name: &str| -> &'static str {
        let renamed = match name {
            "Armature" => "root".to_owned(),
            "Hips" => "pelvis".to_owned(),
            "Spine" => "spine_01".to_owned(),
            "Chest" => "spine_02".to_owned(),
            "UpperChest" => "spine_03".to_owned(),
            "Neck" => "neck_01".to_owned(),
            "Head" => "head".to_owned(),
            _ => {
                let (side, bone) = name
                    .strip_prefix("Left")
                    .map(|bone| ("l", bone))
                    .or_else(|| name.strip_prefix("Right").map(|bone| ("r", bone)))
                    .unwrap();
                let bone = match bone {
                    "Shoulder" => "clavicle",
                    "Arm" => "upperarm",
                    "ForeArm" => "lowerarm",
                    "Hand" => "hand",
                    "UpLeg" => "thigh",
                    "Leg" => "calf",
                    "Foot" => "foot",
                    "Toes" => "ball",
                    _ => unreachable!(),
                };
                format!("{bone}_{side}")
            }
        };
        renamed.leak()
    };
    let mut bones = Vec::new();
    let figure = figure();
    let shoulder = |name: &str| {
        let side = if name.starts_with("Left") {
            "Left"
        } else {
            "Right"
        };
        figure
            .iter()
            .find(|(bone, ..)| *bone == format!("{side}Arm"))
            .unwrap()
            .2
    };
    for (row, (name, parent, at)) in figure.iter().enumerate() {
        let arm = ["Arm", "ForeArm", "Hand"]
            .iter()
            .any(|bone| name.ends_with(bone) && name.len() > bone.len() + 3);
        let at = if arm {
            // Arms keep their shoulder joint and are 0.7 as long.
            let base = shoulder(name);
            base * 0.5 + (*at - base) * 0.7
        } else {
            *at * 0.5
        };
        let turn = row as f64;
        let rotation = if row == 0 {
            DQuat::IDENTITY
        } else {
            DQuat::from_euler(
                EulerRot::XYZ,
                0.3 * turn,
                1.1 - 0.2 * turn,
                -0.7 + 0.15 * turn,
            )
        };
        let parent = parent.map(|parent| match parent {
            // The extra spine bone sits between the upper chest and the
            // neck and shoulders.
            "UpperChest" => "spine_04",
            other => rename(other),
        });
        bones.push((rename(name), parent, at, rotation));
        if *name == "UpperChest" {
            let extra = at + DVec3::new(0.0, 0.03, 0.0);
            bones.push((
                "spine_04",
                Some("spine_03"),
                extra,
                DQuat::from_rotation_y(2.0),
            ));
        }
    }
    built(&bones)
}

fn path(model: &ModelInfo, name: &str) -> String {
    model
        .nodes
        .iter()
        .find(|(_, node)| node.name == name)
        .unwrap()
        .0
        .clone()
}

/// The left upper arm swings 90 degrees up about +Z over one second while
/// the hips travel 2 m forward and rise 0.1 m.
fn swing() -> Vec<u8> {
    let source = mixamo();
    let rest = source.nodes[&path(&source, "Hips")].translation;
    let lifted = [rest[0], rest[1] + 0.1, rest[2] + 2.0];
    let raise = |angle: f64| DQuat::from_rotation_z(angle).to_array().map(|n| n as f32);
    serde_json::to_vec(&serde_json::json!({
        "format": "rot-clip", "version": 1, "duration": 1.0,
        "tracks": [
            {"node": path(&source, "Hips"), "property": "translation", "interpolation": "linear",
             "times": [0.0, 1.0], "values": [rest, lifted]},
            {"node": path(&source, "LeftArm"), "property": "rotation", "interpolation": "linear",
             "times": [0.0, 0.5, 1.0],
             "values": [raise(0.0), raise(std::f64::consts::FRAC_PI_4), raise(std::f64::consts::FRAC_PI_2)]},
        ]
    }))
    .unwrap()
}

#[test]
fn a_second_skeleton_gets_the_same_world_motion_in_its_own_proportions() {
    let (source, target, clip) = (mixamo(), unreal(), swing());
    let (source_bones, target_bones) = (map(&source).unwrap(), map(&target).unwrap());
    assert!(!target_bones.values().any(|path| path.ends_with("spine_04")));
    let copy = retarget_clip(
        "Swing",
        &source,
        &clip,
        &source_bones,
        &target,
        &target_bones,
    )
    .unwrap();
    // Only the target's own bones move, and the extra spine bone stays at rest.
    assert!(copy
        .targets
        .iter()
        .all(|target_track| target.nodes.contains_key(&target_track.node)));
    assert!(!copy
        .targets
        .iter()
        .any(|track| track.node.ends_with("spine_04")));
    let (rest_source, rest_target) = (
        posed(&source, &clip, -1.0),
        posed(&target, &copy.bytes, -1.0),
    );
    let source_rest = |name: &str| rest_source[&path(&source, name)];
    let target_rest = |name: &str| rest_target[&path(&target, name)];
    // At rest the copy holds the target's own pose: time -1 samples the first keys.
    assert!(target_rest("upperarm_l").0.angle_between(DQuat::IDENTITY) > 0.1);
    for (time, angle) in [(0.5, 45.0_f64), (1.0, 90.0)] {
        let (a, b) = (
            posed(&source, &clip, time),
            posed(&target, &copy.bytes, time),
        );
        let change = |pose: &BTreeMap<String, (DQuat, DVec3)>,
                      model: &ModelInfo,
                      rest: (DQuat, DVec3),
                      name| { pose[&path(model, name)].0 * rest.0.inverse() };
        let source_change = change(&a, &source, source_rest("LeftArm"), "LeftArm");
        let target_change = change(&b, &target, target_rest("upperarm_l"), "upperarm_l");
        assert!(
            (target_change.angle_between(DQuat::IDENTITY).to_degrees() - angle).abs() < 1e-3,
            "{time}"
        );
        assert!(source_change.angle_between(target_change) < 1e-5, "{time}");
        // Both arms point the same way.
        let direction = |pose: &BTreeMap<String, (DQuat, DVec3)>, model, from, to| {
            (pose[&path(model, to)].1 - pose[&path(model, from)].1).normalize()
        };
        let pointing = direction(&a, &source, "LeftArm", "LeftForeArm");
        assert!(
            pointing.distance(direction(&b, &target, "upperarm_l", "lowerarm_l")) < 1e-5,
            "{time}"
        );
        // Half the hips height: half the travel.
        let travel_source = a[&path(&source, "Hips")].1 - source_rest("Hips").1;
        let travel_target = b[&path(&target, "pelvis")].1 - target_rest("pelvis").1;
        assert!(
            (travel_target - travel_source * 0.5).length() < 1e-5,
            "{time}: {travel_target} for {travel_source}"
        );
    }
    let up = {
        let end = posed(&target, &copy.bytes, 1.0);
        (end[&path(&target, "lowerarm_l")].1 - end[&path(&target, "upperarm_l")].1).normalize()
    };
    assert!(up.distance(DVec3::Y) < 1e-5, "{up}");
    assert_eq!(
        map(&target).unwrap()[&HumanBone::UpperChest],
        path(&target, "spine_03")
    );
}

/// The Mixamo figure with three index bones on the left hand, named as
/// `names` gives them, each bone's axes turned by `turn` radians a row.
fn with_fingers(names: [&'static str; 3], turn: f64) -> ModelInfo {
    let v = DVec3::new;
    let mut bones = figure();
    bones.extend([
        (names[0], Some("LeftHand"), v(0.72, 1.5, 0.0)),
        (names[1], Some(names[0]), v(0.76, 1.5, 0.0)),
        (names[2], Some(names[1]), v(0.79, 1.5, 0.0)),
    ]);
    let bones: Vec<_> = bones
        .into_iter()
        .enumerate()
        .map(|(row, (name, parent, at))| {
            (name, parent, at, DQuat::from_rotation_y(turn * row as f64))
        })
        .collect();
    built(&bones)
}

/// The left arm swings 45 degrees and the left index finger curls 60, 40
/// and 20 degrees, all about +Z, over one second.
fn curl(source: &ModelInfo) -> Vec<u8> {
    let track = |name: &str, degrees: f64| {
        let bent = DQuat::from_rotation_z(degrees.to_radians());
        serde_json::json!({"node": path(source, name), "property": "rotation",
            "interpolation": "linear", "times": [0.0, 1.0],
            "values": [DQuat::IDENTITY.to_array().map(|n| n as f32), bent.to_array().map(|n| n as f32)]})
    };
    serde_json::to_vec(&serde_json::json!({
        "format": "rot-clip", "version": 1, "duration": 1.0,
        "tracks": [
            track("LeftArm", 45.0),
            track("LeftHandIndex1", 60.0),
            track("LeftHandIndex2", 40.0),
            track("LeftHandIndex3", 20.0),
        ]
    }))
    .unwrap()
}

#[test]
fn a_finger_curl_is_carried_to_a_skeleton_with_other_finger_names_and_axes() {
    let source = with_fingers(["LeftHandIndex1", "LeftHandIndex2", "LeftHandIndex3"], 0.0);
    let target = with_fingers(["index_01_l", "index_02_l", "index_03_l"], 0.3);
    let (a, b) = (map(&source).unwrap(), map(&target).unwrap());
    assert_eq!(
        b[&HumanBone::LeftIndexDistal],
        path(&target, "index_03_l"),
        "Unreal finger names map automatically"
    );
    let clip = curl(&source);
    let copy = retarget_clip("Curl", &source, &clip, &a, &target, &b).unwrap();
    assert!(copy
        .targets
        .iter()
        .any(|track| track.node == path(&target, "index_02_l")));
    let rest = (
        posed(&source, &clip, -1.0),
        posed(&target, &copy.bytes, -1.0),
    );
    let end = (posed(&source, &clip, 1.0), posed(&target, &copy.bytes, 1.0));
    let change =
        |pose: &BTreeMap<String, (DQuat, DVec3)>,
         rest: &BTreeMap<String, (DQuat, DVec3)>,
         model: &ModelInfo,
         name: &str| { pose[&path(model, name)].0 * rest[&path(model, name)].0.inverse() };
    // The arm's swing and each joint's curl add up along the finger.
    for (from, to, degrees) in [
        ("LeftHandIndex1", "index_01_l", 105.0_f64),
        ("LeftHandIndex2", "index_02_l", 145.0),
        ("LeftHandIndex3", "index_03_l", 165.0),
    ] {
        let source_change = change(&end.0, &rest.0, &source, from);
        let target_change = change(&end.1, &rest.1, &target, to);
        assert!(
            (source_change.angle_between(DQuat::IDENTITY).to_degrees() - degrees).abs() < 1e-3,
            "{from}"
        );
        assert!(source_change.angle_between(target_change) < 1e-5, "{to}");
    }
}

#[test]
fn a_target_without_fingers_bakes_the_same_bytes_as_before_fingers_mapped() {
    let without_fingers = |map: &humanoid::HumanoidMap| {
        let mut map = map.clone();
        map.retain(|bone, _| bone.finger().is_none());
        map
    };
    // A source whose finger curls, onto the fingerless Unreal figure.
    let source = with_fingers(["LeftHandIndex1", "LeftHandIndex2", "LeftHandIndex3"], 0.0);
    let target = unreal();
    let (a, b) = (map(&source).unwrap(), map(&target).unwrap());
    assert!(a.keys().any(|bone| bone.finger().is_some()));
    assert!(b.keys().all(|bone| bone.finger().is_none()));
    let clip = curl(&source);
    let now = retarget_clip("Curl", &source, &clip, &a, &target, &b).unwrap();
    let before = retarget_clip("Curl", &source, &clip, &without_fingers(&a), &target, &b).unwrap();
    assert_eq!(now.bytes, before.bytes);
    // The Runner's own clips, whose fingers now map, onto the same figure.
    let runner = runner();
    let model = &runner.info;
    let bones = map(model).unwrap();
    assert!(bones.keys().any(|bone| bone.finger().is_some()));
    for (name, clip) in &model.clips {
        let source = &runner.clips[&clip.id];
        let now = retarget_clip(name, model, source, &bones, &target, &b).unwrap();
        let before =
            retarget_clip(name, model, source, &without_fingers(&bones), &target, &b).unwrap();
        assert_eq!(now.bytes, before.bytes, "{name}");
    }
}
