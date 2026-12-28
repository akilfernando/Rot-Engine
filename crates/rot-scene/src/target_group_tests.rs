use super::*;
use crate::component_scene::{ComponentScene, ObjectNode};
use crate::{Scene, Session, Transform};

fn node(id: &str, parent: Option<&str>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform: Transform::default(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: Vec::new(),
    }
}

fn group(members: &[&str]) -> TargetGroup {
    TargetGroup {
        members: members
            .iter()
            .map(|id| GroupMember::new((*id).into()))
            .collect(),
    }
}

/// a, b and a "pair" object holding `kind`, under `parent` when given.
fn scene_with(kind: Component, parent: Option<&str>, extra: Option<Component>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("group")).unwrap()).unwrap();
    scene.objects.push(node("a", None));
    scene.objects.push(node("b", None));
    let mut pair = node("pair", parent);
    pair.components.push(ComponentInstance {
        id: "pair-group".into(),
        enabled: true,
        kind,
    });
    if let Some(extra) = extra {
        pair.components.push(ComponentInstance {
            id: "pair-extra".into(),
            enabled: true,
            kind: extra,
        });
    }
    scene.objects.push(pair);
    scene
}

#[test]
fn the_centre_is_weighted_and_the_sphere_and_box_hold_every_member() {
    let frame = GroupFrame::of([
        (DVec3::new(0.0, 0.0, 0.0), 1.0, 1.0),
        (DVec3::new(9.0, 0.0, 0.0), 2.0, 0.5),
    ])
    .unwrap();
    // Twice the pull toward the second: 2/3 of the way.
    assert!((frame.centre - DVec3::new(6.0, 0.0, 0.0)).length() < 1e-12);
    // The first member is 6 from the centre with a radius of 1.
    assert!((frame.radius - 7.0).abs() < 1e-12, "{}", frame.radius);
    assert_eq!(frame.min, DVec3::new(-1.0, -1.0, -1.0));
    assert_eq!(frame.max, DVec3::new(9.5, 1.0, 1.0));
    assert_eq!(frame.members.len(), 2);
    // A weight of 0 leaves a member out; none left is no frame.
    let one = GroupFrame::of([
        (DVec3::new(0.0, 0.0, 0.0), 0.0, 1.0),
        (DVec3::new(4.0, 2.0, 0.0), 1.0, 0.0),
    ])
    .unwrap();
    assert_eq!(one.centre, DVec3::new(4.0, 2.0, 0.0));
    assert_eq!(one.members.len(), 1);
    assert!(GroupFrame::of([(DVec3::ZERO, 0.0, 1.0)]).is_none());
    assert!(GroupFrame::of([]).is_none());
}

#[test]
fn a_group_round_trips_and_writes_only_what_differs() {
    let instance = ComponentInstance {
        id: "pair-group".into(),
        enabled: true,
        kind: Component::TargetGroup(TargetGroup {
            members: vec![
                GroupMember::new("a".into()),
                GroupMember {
                    object: "b".into(),
                    weight: 2.0,
                    radius: 0.5,
                },
            ],
        }),
    };
    let text = serde_json::to_string(&instance).unwrap();
    assert_eq!(
        text,
        r#"{"id":"pair-group","enabled":true,"type":"target_group","members":[{"object":"a"},{"object":"b","weight":2.0,"radius":0.5}]}"#
    );
    let back: ComponentInstance = serde_json::from_str(&text).unwrap();
    assert_eq!(back, instance);
    let bare: ComponentInstance =
        serde_json::from_str(r#"{"id":"g","enabled":true,"type":"target_group"}"#).unwrap();
    assert_eq!(bare.kind, Component::TargetGroup(TargetGroup::default()));
    assert!(serde_json::from_str::<ComponentInstance>(
        r#"{"id":"g","enabled":true,"type":"target_group","members":[{"object":"a","speed":1}]}"#
    )
    .is_err());
}

#[test]
fn validation_refuses_a_parent_physics_repeats_itself_and_out_of_range_values() {
    let fine = scene_with(Component::TargetGroup(group(&["a", "b"])), None, None);
    fine.validate().unwrap();
    // A member not in the scene is left out at run time, not refused.
    scene_with(Component::TargetGroup(group(&["a", "gone"])), None, None)
        .validate()
        .unwrap();
    let body: Component = serde_json::from_value(serde_json::json!({
        "type": "rigid_body"
    }))
    .unwrap();
    let mut too_many = group(&[]);
    for index in 0..=MAX_MEMBERS {
        too_many.members.push(GroupMember::new(format!("m{index}")));
    }
    let heavy = TargetGroup {
        members: vec![GroupMember {
            object: "a".into(),
            weight: 101.0,
            radius: 1.0,
        }],
    };
    let broken = [
        (
            "parent",
            scene_with(Component::TargetGroup(group(&["b"])), Some("a"), None),
        ),
        (
            "rigid body",
            scene_with(Component::TargetGroup(group(&["a"])), None, Some(body)),
        ),
        (
            "own object",
            scene_with(Component::TargetGroup(group(&["a", "pair"])), None, None),
        ),
        (
            "twice",
            scene_with(Component::TargetGroup(group(&["a", "a"])), None, None),
        ),
        (
            "too many",
            scene_with(Component::TargetGroup(too_many), None, None),
        ),
        (
            "weight",
            scene_with(Component::TargetGroup(heavy), None, None),
        ),
        (
            "second group",
            scene_with(
                Component::TargetGroup(group(&["a"])),
                None,
                Some(Component::TargetGroup(group(&["b"]))),
            ),
        ),
    ];
    for (what, scene) in broken {
        let error = scene.validate().expect_err(what).to_string();
        assert!(
            error.contains("Target Group") || error.contains("pair"),
            "{what}: {error}"
        );
    }
}
