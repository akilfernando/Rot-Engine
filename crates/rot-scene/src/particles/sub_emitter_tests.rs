//! Noise and sub emitters in files, validation, and the object reference a
//! sub emitter holds through duplicate, prefabs and delete.
use super::*;
use crate::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, ObjectNode, PrefabSource,
};
use crate::{Scene, Session, Transform};
use serde_json::json;

fn node(id: &str, parent: Option<&str>, systems: Vec<(&str, ParticleSystem)>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform::default(),
        components: systems
            .into_iter()
            .map(|(id, system)| ComponentInstance {
                id: id.into(),
                enabled: true,
                kind: Component::ParticleSystem(system),
            })
            .collect(),
    }
}

fn bursting(target: &str) -> ParticleSystem {
    ParticleSystem {
        sub_emitters: vec![SubEmitter {
            trigger: SubEmitterTrigger::Death,
            target: target.into(),
            count: 30,
        }],
        ..Default::default()
    }
}

/// A rocket and its burst under one root.
fn pair() -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("fireworks")).unwrap()).unwrap();
    scene.objects = vec![
        node("show", None, Vec::new()),
        node(
            "rocket",
            Some("show"),
            vec![("rocket-system", bursting("burst"))],
        ),
        node(
            "burst",
            Some("show"),
            vec![("burst-system", ParticleSystem::default())],
        ),
    ];
    scene
}

fn error(scene: &ComponentScene) -> String {
    scene.validate().unwrap_err().to_string()
}

fn sub_target(scene: &ComponentScene, object: &str) -> String {
    let object = scene.objects.iter().find(|o| o.id == object).unwrap();
    let Component::ParticleSystem(system) = &object.components[0].kind else {
        panic!("a Particle System");
    };
    system.sub_emitters[0].target.clone()
}

#[test]
fn noise_and_sub_emitters_are_absent_from_files_until_set() {
    let read = |wire| serde_json::from_value::<ParticleSystem>(wire).unwrap();
    let old = read(json!({}));
    assert_eq!((old.noise, old.sub_emitters.len()), (None, 0));
    assert_eq!(serde_json::to_value(&old).unwrap(), json!({}));
    let on = read(json!({"noise": {}}));
    assert_eq!(on.noise, Some(ParticleNoise::default()));
    assert_eq!(
        serde_json::to_value(&on).unwrap(),
        json!({"noise": {"strength": 1.0, "frequency": 0.5, "scroll_speed": 0.0}})
    );
    let sub = read(json!({"sub_emitters": [{"target": "burst"}]}));
    assert_eq!(
        sub.sub_emitters,
        [SubEmitter {
            trigger: SubEmitterTrigger::Death,
            target: "burst".into(),
            count: 1
        }]
    );
    assert_eq!(
        serde_json::to_value(&sub).unwrap(),
        json!({"sub_emitters": [{"trigger": "death", "target": "burst", "count": 1}]})
    );
    let hit = read(json!({"sub_emitters": [{"trigger": "collision", "target": "b", "count": 4}]}));
    assert_eq!(hit.sub_emitters[0].trigger, SubEmitterTrigger::Collision);
    for bad in [
        json!({"noise": {"octaves": 2}}),
        json!({"sub_emitters": [{"target": "b", "inherit": "color"}]}),
        json!({"sub_emitters": [{"trigger": "birth", "target": "b"}]}),
        json!({"sub_emitters": [{"count": 2}]}),
    ] {
        assert!(
            serde_json::from_value::<ParticleSystem>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn noise_and_sub_emitter_values_are_checked() {
    let reject = |field: &str, system: ParticleSystem| {
        let error = system.validate("smoke").unwrap_err().to_string();
        assert!(
            error.contains(&format!("smoke has invalid {field}")),
            "{error}"
        );
    };
    let noise = |strength, frequency, scroll_speed| ParticleSystem {
        noise: Some(ParticleNoise {
            strength,
            frequency,
            scroll_speed,
        }),
        ..Default::default()
    };
    noise(0.0, 0.001, 0.0).validate("smoke").unwrap();
    noise(1_000.0, 100.0, 100.0).validate("smoke").unwrap();
    reject("noise strength", noise(-0.1, 1.0, 0.0));
    reject("noise strength", noise(1_000.5, 1.0, 0.0));
    reject("noise strength", noise(f32::NAN, 1.0, 0.0));
    reject("noise frequency", noise(1.0, 0.0, 0.0));
    reject("noise frequency", noise(1.0, 101.0, 0.0));
    reject("noise scroll speed", noise(1.0, 1.0, -1.0));
    reject("noise scroll speed", noise(1.0, 1.0, f32::INFINITY));
    let mut many = bursting("b");
    many.sub_emitters = vec![many.sub_emitters[0].clone(); 5];
    reject("sub emitters", many);
    let mut none = bursting("b");
    none.sub_emitters[0].count = 0;
    reject("sub emitter count", none);
    let mut huge = bursting("b");
    huge.sub_emitters[0].count = 1_000_001;
    reject("sub emitter count", huge);
    assert!(bursting("bad id").validate("smoke").is_err());
    bursting("b").validate("smoke").unwrap();
}

#[test]
fn a_missing_target_a_self_target_and_a_cycle_are_refused() {
    pair().validate().unwrap();

    let mut missing = pair();
    missing.objects.remove(2);
    assert!(error(&missing).contains("target burst is missing"));

    let mut itself = pair();
    itself.objects[1].components[0].kind = Component::ParticleSystem(bursting("rocket"));
    assert!(error(&itself).contains("cannot be its own sub emitter"));

    // Burst targets the rocket, which targets the burst.
    let mut cycle = pair();
    cycle.objects[2].components[0].kind = Component::ParticleSystem(bursting("rocket"));
    assert!(error(&cycle).contains("lead back"), "{}", error(&cycle));

    // A longer loop through a third system is a cycle too.
    let mut longer = pair();
    longer.objects[2].components[0].kind = Component::ParticleSystem(bursting("sparks"));
    longer.objects.push(node(
        "sparks",
        Some("show"),
        vec![("sparks-system", bursting("rocket"))],
    ));
    assert!(error(&longer).contains("lead back"));

    // A target object without a Particle System is allowed; it emits nothing.
    let mut empty = pair();
    empty.objects[2].components.clear();
    empty.validate().unwrap();

    // A chain without a loop is fine: rocket to burst to sparks.
    let mut chain = pair();
    chain.objects[2].components[0].kind = Component::ParticleSystem(bursting("sparks"));
    chain.objects.push(node(
        "sparks",
        None,
        vec![("sparks-system", ParticleSystem::default())],
    ));
    chain.validate().unwrap();
}

#[test]
fn duplicating_a_pair_retargets_the_copy_and_prefabs_keep_the_reference() {
    let scene = pair();
    // A prefab of the rocket alone would burst outside itself.
    let outside = PrefabSource::from_selection(&scene, "rocket")
        .unwrap_err()
        .to_string();
    assert!(outside.contains("outside the prefab"), "{outside}");
    let prefab = PrefabSource::from_selection(&scene, "show").unwrap();

    let mut session = ComponentSession::new(scene).unwrap();
    let revision = session.revision();
    let copy = session.duplicate_selection(revision, &["show"]).unwrap();
    let rocket = &copy.object_ids["rocket"];
    assert_eq!(
        &sub_target(session.scene(), rocket),
        &copy.object_ids["burst"]
    );
    // The original still bursts into its own.
    assert_eq!(sub_target(session.scene(), "rocket"), "burst");
    // Duplicating the rocket alone keeps its burst.
    let revision = session.revision();
    let alone = session.duplicate_selection(revision, &["rocket"]).unwrap();
    assert_eq!(
        sub_target(session.scene(), &alone.object_ids["rocket"]),
        "burst"
    );

    let revision = session.revision();
    session
        .place_prefab(
            revision,
            "fireworks-prefab".into(),
            "ab".repeat(32),
            &prefab,
            "placed",
            Transform::default(),
            None,
        )
        .unwrap();
    let parts = &session.scene().prefabs["placed"].parts;
    assert_eq!(
        sub_target(session.scene(), &parts["rocket"].object),
        parts["burst"].object
    );

    // Deleting a target is refused, as for other object references.
    let revision = session.revision();
    let refused = session.remove_subtrees(revision, &["burst"]).unwrap_err();
    assert!(refused.to_string().contains("missing"), "{refused}");
    assert!(session.scene().objects.iter().any(|o| o.id == "burst"));
    // The pair goes together.
    let revision = session.revision();
    session.remove_subtrees(revision, &["show"]).unwrap();
}
