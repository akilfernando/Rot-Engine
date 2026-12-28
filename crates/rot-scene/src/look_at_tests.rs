use super::*;
use crate::component_scene::{ComponentInstance, ComponentScene, ComponentSession, PrefabSource};
use crate::two_bone_ik::{StickToGround, TwoBoneIk};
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

fn with(object: &mut ObjectNode, id: &str, kind: Component) {
    object.components.push(ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    });
}

/// rig > hips > (neck > head) and (thigh > shin > foot), with a ball.
fn body(look: LookAt, ground: Option<StickToGround>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("body")).unwrap()).unwrap();
    scene.objects.push(node("rig", None));
    scene.objects.push(node("hips", Some("rig")));
    scene.objects.push(node("neck", Some("hips")));
    let mut head = node("head", Some("neck"));
    with(&mut head, "look", Component::LookAt(look));
    scene.objects.push(head);
    scene.objects.push(node("thigh", Some("hips")));
    scene.objects.push(node("shin", Some("thigh")));
    let mut foot = node("foot", Some("shin"));
    with(
        &mut foot,
        "foot-ik",
        Component::TwoBoneIk(TwoBoneIk {
            stick_to_ground: ground,
            ..TwoBoneIk::default()
        }),
    );
    scene.objects.push(foot);
    scene.objects.push(node("ball", Some("rig")));
    scene
}

fn turning() -> LookAt {
    LookAt {
        target: Some("ball".into()),
        forward_axis: BoneAxis::NegX,
        weight: 0.5,
        left_right_limit: 50.0,
        up_down_limit: 20.0,
        speed: 45.0,
        parent_share: 0.3,
    }
}

fn planted() -> StickToGround {
    StickToGround {
        reach_up: 0.3,
        reach_down: 0.6,
        lifted_above: 0.1,
        hips: Some("hips".into()),
    }
}

fn find<'a, T>(
    scene: &'a ComponentScene,
    object: &str,
    pick: impl Fn(&'a Component) -> Option<&'a T>,
) -> &'a T {
    let object = scene.objects.iter().find(|item| item.id == object).unwrap();
    object
        .components
        .iter()
        .find_map(|component| pick(&component.kind))
        .unwrap()
}

fn look_of<'a>(scene: &'a ComponentScene, object: &str) -> &'a LookAt {
    find(scene, object, |kind| match kind {
        Component::LookAt(look) => Some(look),
        _ => None,
    })
}

fn ground_of<'a>(scene: &'a ComponentScene, object: &str) -> &'a StickToGround {
    find(scene, object, |kind| match kind {
        Component::TwoBoneIk(ik) => ik.stick_to_ground.as_ref(),
        _ => None,
    })
}

#[test]
fn look_at_and_stick_to_ground_round_trip_and_defaults_are_omitted() {
    let plain = body(LookAt::default(), None);
    plain.validate().unwrap();
    let mut bytes = Vec::new();
    plain.write_json(&mut bytes).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("\"type\": \"look_at\""), "{text}");
    for field in [
        "target",
        "forward_axis",
        "weight",
        "left_right_limit",
        "up_down_limit",
        "speed",
        "parent_share",
        "stick_to_ground",
    ] {
        assert!(!text.contains(&format!("\"{field}\"")), "{field}: {text}");
    }
    assert_eq!(ComponentScene::read_json(bytes.as_slice()).unwrap(), plain);

    // Stick to Ground with its defaults writes only the empty object.
    let mut bytes = Vec::new();
    let on = body(LookAt::default(), Some(StickToGround::default()));
    on.validate().unwrap();
    on.write_json(&mut bytes).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("\"stick_to_ground\": {}"), "{text}");
    for field in ["reach_up", "reach_down", "lifted_above", "hips"] {
        assert!(!text.contains(&format!("\"{field}\":")), "{field}: {text}");
    }

    let full = body(turning(), Some(planted()));
    full.validate().unwrap();
    let mut bytes = Vec::new();
    full.write_json(&mut bytes).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("\"forward_axis\": \"-x\""));
    let back = ComponentScene::read_json(bytes.as_slice()).unwrap();
    assert_eq!(back, full);
    assert_eq!(look_of(&back, "head"), &turning());
    assert_eq!(ground_of(&back, "foot"), &planted());
}

#[test]
fn look_at_and_stick_to_ground_validation_names_what_is_wrong() {
    let error = |scene: ComponentScene| scene.validate().unwrap_err().to_string();
    let bad = |change: fn(&mut LookAt)| {
        let mut look = turning();
        change(&mut look);
        error(body(look, None))
    };
    assert!(bad(|look| look.weight = 1.5).contains("weight"));
    assert!(bad(|look| look.weight = f32::NAN).contains("weight"));
    assert!(bad(|look| look.left_right_limit = 181.0).contains("left_right_limit"));
    assert!(bad(|look| look.up_down_limit = -1.0).contains("up_down_limit"));
    assert!(bad(|look| look.speed = 0.0).contains("speed"));
    assert!(bad(|look| look.parent_share = 2.0).contains("parent_share"));
    assert!(bad(|look| look.target = Some("ghost".into())).contains("missing target ghost"));
    assert!(bad(|look| look.target = Some("head".into())).contains("cannot be the bone"));
    // The neck shares the turn, so it cannot be the target either.
    assert!(bad(|look| look.target = Some("neck".into())).contains("cannot be the bone"));
    let mut neck_target = turning();
    neck_target.parent_share = 0.0;
    neck_target.target = Some("neck".into());
    body(neck_target, None).validate().unwrap();

    let mut twice = body(LookAt::default(), None);
    with(
        &mut twice.objects[3],
        "look2",
        Component::LookAt(LookAt::default()),
    );
    assert!(error(twice).contains("more than one Look At"));
    let mut rootless = body(LookAt::default(), None);
    with(
        &mut rootless.objects[0],
        "root-look",
        Component::LookAt(LookAt {
            parent_share: 0.5,
            ..LookAt::default()
        }),
    );
    assert!(error(rootless).contains("has none"));

    let ground = |change: fn(&mut StickToGround)| {
        let mut ground = planted();
        change(&mut ground);
        error(body(LookAt::default(), Some(ground)))
    };
    assert!(ground(|ground| ground.reach_up = -0.1).contains("reach_up"));
    assert!(ground(|ground| ground.reach_down = 101.0).contains("reach_down"));
    assert!(ground(|ground| ground.lifted_above = f32::NAN).contains("lifted_above"));
    assert!(ground(|ground| ground.hips = Some("ghost".into())).contains("missing hips ghost"));
    // The hips sit above the leg, not in it or beside it.
    for id in ["thigh", "foot", "neck"] {
        let mut wrong = planted();
        wrong.hips = Some(id.into());
        let message = error(body(LookAt::default(), Some(wrong)));
        assert!(message.contains("above the chain"), "{id}: {message}");
    }
}

#[test]
fn look_at_target_and_hips_follow_prefab_placement_and_duplication() {
    let scene = body(turning(), Some(planted()));
    let prefab = PrefabSource::from_selection(&scene, "rig").unwrap();
    // The head alone would turn toward a ball it does not hold.
    let error = PrefabSource::from_selection(&scene, "neck")
        .unwrap_err()
        .to_string();
    assert!(error.contains("outside the prefab"), "{error}");

    let mut session = ComponentSession::new(scene).unwrap();
    session
        .place_prefab(
            0,
            "body-prefab".into(),
            "ab".repeat(32),
            &prefab,
            "placed",
            Transform::default(),
            None,
        )
        .unwrap();
    let parts = &session.scene().prefabs["placed"].parts;
    let look = look_of(session.scene(), &parts["head"].object);
    assert_eq!(look.target.as_deref(), Some(parts["ball"].object.as_str()));
    let ground = ground_of(session.scene(), &parts["foot"].object);
    assert_eq!(ground.hips.as_deref(), Some(parts["hips"].object.as_str()));

    let revision = session.revision();
    let copy = session.duplicate_selection(revision, &["rig"]).unwrap();
    let look = look_of(session.scene(), &copy.object_ids["head"]);
    assert_eq!(look.target.as_ref(), Some(&copy.object_ids["ball"]));
    let ground = ground_of(session.scene(), &copy.object_ids["foot"]);
    assert_eq!(ground.hips.as_ref(), Some(&copy.object_ids["hips"]));
}
