//! Create Ragdoll on the Runner rig and on the root-motion Walker.
use super::*;
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::ComponentSession;

fn editor(folder: &tempfile::TempDir, scene: &[u8], select: &str) -> ComponentWorkspace {
    let path = folder.path().join("scene.scene.json");
    let scene = ComponentScene::read_json(scene).unwrap();
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    editor.select(Some(select.to_owned()));
    editor
}

fn runner(folder: &tempfile::TempDir) -> ComponentWorkspace {
    editor(
        folder,
        include_bytes!("../../../../examples/content/runner-wave/run-and-wave.scene.json"),
        "runner-rig",
    )
}

fn walker(folder: &tempfile::TempDir) -> ComponentWorkspace {
    editor(
        folder,
        include_bytes!("../../../../examples/content/root-motion/route.scene.json"),
        "walker-rig",
    )
}

fn object<'a>(editor: &'a ComponentWorkspace, name: &str) -> &'a ObjectNode {
    editor
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.name == name)
        .unwrap_or_else(|| panic!("{name}"))
}

/// The collider shape, body type and joint (kind, connected name) on `name`.
fn ragdoll_parts(
    editor: &ComponentWorkspace,
    name: &str,
) -> (ColliderShape, RigidBodyType, Option<(JointKind, String)>) {
    let object = object(editor, name);
    let mut shape = None;
    let mut body = None;
    let mut joint = None;
    for component in &object.components {
        match &component.kind {
            Component::Collider { shape: found, .. } => shape = Some(*found),
            Component::RigidBody { body_type, .. } => body = Some(*body_type),
            Component::Joint {
                kind,
                connected_body,
                limits,
                ..
            } => {
                assert!(limits.is_some(), "{name}: the joint is limited");
                let parent = connected_body.as_deref().unwrap();
                let parent = editor
                    .session
                    .scene()
                    .objects
                    .iter()
                    .find(|object| object.id == parent)
                    .unwrap();
                joint = Some((*kind, parent.name.clone()));
            }
            _ => {}
        }
    }
    (
        shape.unwrap_or_else(|| panic!("{name} has a collider")),
        body.unwrap_or_else(|| panic!("{name} has a body")),
        joint,
    )
}

fn capsule(shape: &ColliderShape) -> bool {
    matches!(shape, ColliderShape::Capsule { .. })
}

#[test]
fn the_bone_finder_reads_common_rig_spellings() {
    for (name, part) in [
        ("Hips", Part::Hips),
        ("mixamorig:Hips", Part::Hips),
        ("pelvis", Part::Hips),
        ("spine_01", Part::Spine),
        ("Chest", Part::Spine),
        ("HEAD", Part::Head),
        ("LeftUpLeg", Part::UpperLeg(Side::Left)),
        ("thigh_r", Part::UpperLeg(Side::Right)),
        ("RightLeg", Part::LowerLeg(Side::Right)),
        ("calf_l", Part::LowerLeg(Side::Left)),
        ("shin.L", Part::LowerLeg(Side::Left)),
        ("LeftArm", Part::UpperArm(Side::Left)),
        ("upper_arm.R", Part::UpperArm(Side::Right)),
        ("RightUpperArm", Part::UpperArm(Side::Right)),
        ("mixamorig:LeftForeArm", Part::LowerArm(Side::Left)),
        ("lowerarm_r", Part::LowerArm(Side::Right)),
    ] {
        assert_eq!(part_of(name), Some(part), "{name}");
    }
    for name in [
        "HipsCtrl",
        "LeftFootIK",
        "LeftKneeCtrl",
        "Head_end",
        "LeftShoulder",
        "Arm",
        "Leg",
        "LeftHand",
        "Neck",
    ] {
        assert_eq!(part_of(name), None, "{name}");
    }
}

#[test]
fn the_runner_gets_eleven_kinematic_bones_in_one_undo_step() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = runner(&folder);
    let before = editor.session.scene().clone();
    let revision = editor.session.revision();
    editor.command(Action::CreateRagdoll);
    assert_eq!(editor.session.revision(), revision + 1, "one Undo step");
    editor.session.scene().validate().unwrap();

    let (hips, body, joint) = ragdoll_parts(&editor, "Hips");
    assert_eq!(body, RigidBodyType::Kinematic);
    assert!(joint.is_none(), "the hips are the root");
    assert!(capsule(&hips), "{hips:?}");
    for (name, kind, parent) in [
        ("Spine", JointKind::Ball, "Hips"),
        ("Head", JointKind::Ball, "Spine"),
        ("LeftArm", JointKind::Ball, "Spine"),
        ("RightArm", JointKind::Ball, "Spine"),
        ("LeftForeArm", JointKind::Hinge, "LeftArm"),
        ("RightForeArm", JointKind::Hinge, "RightArm"),
        ("LeftUpLeg", JointKind::Ball, "Hips"),
        ("RightUpLeg", JointKind::Ball, "Hips"),
        ("LeftLeg", JointKind::Hinge, "LeftUpLeg"),
        ("RightLeg", JointKind::Hinge, "RightUpLeg"),
    ] {
        let (shape, body, joint) = ragdoll_parts(&editor, name);
        assert_eq!(body, RigidBodyType::Kinematic, "{name}");
        assert_eq!(joint, Some((kind, parent.to_owned())), "{name}");
        // The Runner's bones run along their own Y.
        assert!(capsule(&shape), "{name}: {shape:?}");
    }
    for name in [
        "HipsCtrl",
        "Chest",
        "LeftShoulder",
        "LeftFoot",
        "LeftKneeCtrl",
    ] {
        assert!(
            object(&editor, name)
                .components
                .iter()
                .all(|component| !matches!(
                    component.kind,
                    Component::RigidBody { .. } | Component::Joint { .. }
                )),
            "{name} is not a ragdoll bone"
        );
    }
    let entry = editor.console.latest().unwrap();
    assert!(
        entry.text.contains("Left Lower Leg (LeftLeg)"),
        "{}",
        entry.text
    );
    assert!(!entry.text.contains("Not found"), "{}", entry.text);

    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before);
}

#[test]
fn a_second_ragdoll_replaces_the_first() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = runner(&folder);
    editor.command(Action::CreateRagdoll);
    let first = editor.session.scene().clone();
    editor.command(Action::CreateRagdoll);
    let count = |name: &str| object(&editor, name).components.len();
    for name in ["Hips", "Spine", "LeftLeg"] {
        let first = first.objects.iter().find(|o| o.name == name).unwrap();
        assert_eq!(count(name), first.components.len(), "{name}");
    }
}

#[test]
fn the_walker_reports_its_missing_forearms_and_uses_boxes_off_axis() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = walker(&folder);
    let revision = editor.session.revision();
    editor.command(Action::CreateRagdoll);
    assert_eq!(editor.session.revision(), revision + 1, "one Undo step");
    for (name, kind, parent) in [
        ("Torso", JointKind::Ball, "Hips"),
        ("Head", JointKind::Ball, "Torso"),
        ("LeftArm", JointKind::Ball, "Torso"),
        ("LeftThigh", JointKind::Ball, "Hips"),
        ("LeftShin", JointKind::Hinge, "LeftThigh"),
        ("RightShin", JointKind::Hinge, "RightThigh"),
    ] {
        let (_, body, joint) = ragdoll_parts(&editor, name);
        assert_eq!(body, RigidBodyType::Kinematic, "{name}");
        assert_eq!(joint, Some((kind, parent.to_owned())), "{name}");
    }
    // The thigh reaches straight down its Y to the shin: a capsule. The
    // torso's head sits on its Y too, but the arm has no child: a box.
    assert!(capsule(&ragdoll_parts(&editor, "LeftThigh").0));
    assert!(!capsule(&ragdoll_parts(&editor, "LeftArm").0));
    let entry = editor.console.latest().unwrap();
    assert!(
        entry
            .text
            .contains("Not found: Left Lower Arm, Right Lower Arm."),
        "{}",
        entry.text
    );
}

#[test]
fn too_few_bones_change_nothing_and_say_what_is_missing() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = walker(&folder);
    let mut scene = editor.session.scene().clone();
    for object in &mut scene.objects {
        if object.name.contains("Arm")
            || object.name.contains("Thigh")
            || object.name.contains("Shin")
        {
            object.name = format!("Part {}", object.id);
        }
    }
    let revision = editor.session.revision();
    let put = editor.session.put_objects(revision, scene.objects).unwrap();
    editor.refresh();
    editor.select(Some("walker-rig".into()));
    editor.command(Action::CreateRagdoll);
    assert_eq!(editor.session.revision(), put, "nothing changed");
    let entry = editor.console.latest().unwrap();
    assert_eq!(entry.level, crate::console::Level::Warning);
    assert!(entry.text.contains("Left Upper Arm"), "{}", entry.text);

    // Without an Animator selected the command is not offered.
    editor.select(Some("floor".into()));
    assert!(editor.ragdoll_root().is_none());
}
