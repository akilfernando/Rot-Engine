//! Follow in saved files and in the draw frame's table of followed points.
use super::*;
use crate::component_scene::{Component, ComponentInstance, ObjectNode};
use crate::game_ui::{UiCanvas, UiRect};

fn node(id: &str, parent: Option<&str>, at: [f32; 3], kinds: Vec<Component>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        enabled: true,
        transform: crate::Transform {
            translation: at,
            ..Default::default()
        },
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: kinds
            .into_iter()
            .enumerate()
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect(),
    }
}

fn rect(follow: Option<UiFollow>) -> Component {
    Component::UiRect(UiRect {
        follow,
        ..UiRect::default()
    })
}

#[test]
fn follow_saves_only_what_differs_from_its_defaults_and_reads_back() {
    let plain = UiFollow::new("cart");
    assert_eq!(
        serde_json::to_value(&plain).unwrap(),
        serde_json::json!({ "object": "cart" })
    );
    let full = UiFollow {
        offset: [0.0, 1.5, 0.0],
        hide_behind_camera: false,
        ..UiFollow::new("cart")
    };
    let json = serde_json::to_value(&full).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "object": "cart", "offset": [0.0, 1.5, 0.0], "hide_behind_camera": false })
    );
    assert_eq!(serde_json::from_value::<UiFollow>(json).unwrap(), full);
    // A rect without it saves and prints as before.
    let without = serde_json::to_value(UiRect::default()).unwrap();
    assert!(without.get("follow").is_none());
    assert!(!format!("{:?}", UiRect::default()).contains("follow"));
    let with = UiRect {
        follow: Some(plain),
        ..UiRect::default()
    };
    assert!(format!("{with:?}").contains("follow"));
}

#[test]
fn an_offset_out_of_range_is_refused_and_a_missing_object_is_not() {
    let session = crate::Session::new(crate::Scene::empty("follow")).unwrap();
    let mut scene = crate::component_scene::ComponentScene::from_legacy(&session).unwrap();
    let with = |follow: UiFollow| {
        vec![
            node(
                "hud",
                None,
                [0.0; 3],
                vec![Component::UiCanvas(UiCanvas::default())],
            ),
            node("bar", Some("hud"), [0.0; 3], vec![rect(Some(follow))]),
        ]
    };
    scene.objects = with(UiFollow::new("nobody"));
    scene.validate().unwrap();
    for offset in [[f32::NAN, 0.0, 0.0], [0.0, 2.0e6, 0.0]] {
        scene.objects = with(UiFollow {
            offset,
            ..UiFollow::new("cart")
        });
        assert!(scene.validate().is_err(), "{offset:?}");
    }
    scene.objects = with(UiFollow::new("bad id!"));
    assert!(scene.validate().is_err());
}

#[test]
fn the_frame_table_names_each_top_level_follower_and_its_point_now() {
    let session = crate::Session::new(crate::Scene::empty("follow")).unwrap();
    let mut scene = crate::component_scene::ComponentScene::from_legacy(&session).unwrap();
    let above = UiFollow {
        offset: [0.0, 1.0, 0.0],
        ..UiFollow::new("cart")
    };
    scene.objects = vec![
        node("cart", None, [2.0, 0.0, -3.0], Vec::new()),
        node(
            "hud",
            None,
            [0.0; 3],
            vec![Component::UiCanvas(UiCanvas::default())],
        ),
        // 0: follows the cart; 1: its child's Follow does nothing.
        node(
            "bar",
            Some("hud"),
            [0.0; 3],
            vec![rect(Some(above.clone()))],
        ),
        node(
            "inner",
            Some("bar"),
            [0.0; 3],
            vec![rect(Some(above.clone()))],
        ),
        // 2: follows nothing.
        node("plain", Some("hud"), [0.0; 3], vec![rect(None)]),
    ];
    let hierarchy = scene.validate().unwrap();
    let plan = UiDrawPlan::new(&scene, &hierarchy).unwrap();
    let follow = UiFollowPlan::new(&scene, &hierarchy, &plan).unwrap();
    let mut world = Vec::new();
    let local: Vec<_> = scene.objects.iter().map(|o| o.transform.clone()).collect();
    scene
        .resolve_world_matrices_into(&hierarchy, &local, &mut world)
        .unwrap();
    let none = BTreeMap::new();
    let frame = follow.frame(&world, None, &none).unwrap();
    assert_eq!(
        frame.points,
        [UiFollowPoint {
            layer: 0,
            row: 0,
            point: Some([2.0, 1.0, -3.0]),
            hide_behind_camera: true
        }]
    );
    // Moved this frame: the point moves with it.
    world[0] = DMat4::from_translation(glam::DVec3::new(-1.0, 0.0, 4.0));
    let frame = follow.frame(&world, None, &none).unwrap();
    assert_eq!(frame.points[0].point, Some([-1.0, 1.0, 4.0]));
    // Disabled now: no point.
    let mut enabled = vec![true; scene.objects.len()];
    enabled[0] = false;
    let frame = follow.frame(&world, Some(&enabled), &none).unwrap();
    assert_eq!(frame.points[0].point, None);
    // A script follows from the plain row and stops the bar.
    let mut overrides = BTreeMap::new();
    overrides.insert(
        "bar-0".to_owned(),
        UiOverride {
            follow: Some(None),
            ..Default::default()
        },
    );
    overrides.insert(
        "plain-0".to_owned(),
        UiOverride {
            follow: Some(Some(UiFollow::new("cart"))),
            ..Default::default()
        },
    );
    let frame = follow.frame(&world, None, &overrides).unwrap();
    assert_eq!(frame.points.len(), 1);
    assert_eq!(
        (frame.points[0].row, frame.points[0].point),
        (2, Some([-1.0, 0.0, 4.0]))
    );
    overrides.remove("plain-0");
    assert!(follow.frame(&world, None, &overrides).is_none());
}

#[test]
fn a_followed_object_is_remapped_with_its_prefab_and_its_copy() {
    use crate::component_scene::{ComponentSession, PrefabSource};
    let session = crate::Session::new(crate::Scene::empty("follow")).unwrap();
    let mut scene = crate::component_scene::ComponentScene::from_legacy(&session).unwrap();
    let canvas = Component::UiCanvas(UiCanvas::default());
    let on = |object: &str| vec![rect(Some(UiFollow::new(object)))];
    scene.objects = vec![
        node("unit", None, [0.0; 3], Vec::new()),
        node("body", Some("unit"), [0.0; 3], Vec::new()),
        node("hud", Some("unit"), [0.0; 3], vec![canvas]),
        node("bar", Some("hud"), [0.0; 3], on("body")),
        node("far", Some("hud"), [0.0; 3], on("elsewhere")),
        node("elsewhere", None, [0.0; 3], Vec::new()),
    ];
    let prefab = PrefabSource::from_selection(&scene, "unit").unwrap();
    let mut session = ComponentSession::new(scene).unwrap();
    let hash = "ab".repeat(32);
    let at = crate::Transform::default();
    session
        .place_prefab(0, "unit-prefab".into(), hash, &prefab, "placed", at, None)
        .unwrap();
    let followed = |session: &ComponentSession, id: &str| {
        let objects = &session.scene().objects;
        let object = objects.iter().find(|object| object.id == id).unwrap();
        match &object.components[0].kind {
            Component::UiRect(rect) => rect.follow.clone().unwrap().object,
            other => panic!("{other:?}"),
        }
    };
    let parts = session.scene().prefabs["placed"].parts.clone();
    assert_eq!(
        followed(&session, &parts["bar"].object),
        parts["body"].object
    );
    assert_eq!(followed(&session, &parts["far"].object), "elsewhere");
    let copy = session
        .duplicate_selection(session.revision(), &["unit"])
        .unwrap();
    assert_eq!(
        followed(&session, &copy.object_ids["bar"]),
        copy.object_ids["body"]
    );
    assert_eq!(followed(&session, &copy.object_ids["far"]), "elsewhere");
}
