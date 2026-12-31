use super::*;
use crate::component_scene::{ComponentInstance, ObjectNode};
use crate::particles::{tests::non_default_system, ParticleTrail, SubEmitter, SubEmitterTrigger};
use crate::Transform;
use serde_json::json;

fn system(id: &str, system: ParticleSystem) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::ParticleSystem(system),
    }
}

fn object(id: &str, name: &str, components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: name.into(),
        enabled: true,
        parent: None,
        transform: Transform::default(),
        components,
    }
}

fn on_gpu() -> ParticleSystem {
    ParticleSystem {
        simulate_on_gpu: true,
        ..Default::default()
    }
}

fn aimed_at(target: &str) -> Vec<SubEmitter> {
    vec![SubEmitter {
        trigger: SubEmitterTrigger::Death,
        target: target.into(),
        count: 1,
    }]
}

#[test]
fn every_particle_setting_is_listed_once() {
    // Every field away from its default, so the file holds them all.
    let every = ParticleSystem {
        sub_emitters: aimed_at("burst"),
        ..non_default_system()
    };
    let mut saved: Vec<String> = serde_json::to_value(&every)
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
        .filter(|name| *name != "simulate_on_gpu")
        .cloned()
        .collect();
    let mut listed: Vec<String> = GPU_SETTINGS
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect();
    saved.sort();
    listed.sort();
    assert_eq!(listed, saved);
    // Each setting it leaves out is one a system can be asked about.
    let left_out = GPU_SETTINGS
        .iter()
        .filter(|(_, on_gpu)| matches!(on_gpu, OnGpu::LeftOut(_)))
        .count();
    assert_eq!(every.left_out_on_gpu().len(), left_out);
}

#[test]
fn the_switch_is_absent_from_files_until_set() {
    assert_eq!(
        serde_json::to_value(ParticleSystem::default()).unwrap(),
        json!({})
    );
    let wire = serde_json::to_value(on_gpu()).unwrap();
    assert_eq!(wire, json!({"simulate_on_gpu": true}));
    assert_eq!(
        serde_json::from_value::<ParticleSystem>(wire).unwrap(),
        on_gpu()
    );
}

#[test]
fn a_left_out_setting_is_kept_and_named_only_while_the_switch_is_on() {
    let mut smoke = ParticleSystem {
        trail: Some(ParticleTrail::default()),
        collision: Some(Default::default()),
        ..on_gpu()
    };
    smoke.validate("smoke").unwrap();
    assert_eq!(smoke.left_out_on_gpu(), ["Collision", "Trails"]);
    smoke.simulate_on_gpu = false;
    assert!(smoke.left_out_on_gpu().is_empty());
    assert!(on_gpu().left_out_on_gpu().is_empty());
}

#[test]
fn a_scene_names_each_left_out_setting_and_each_blocked_sub_emitter() {
    let mut scene =
        ComponentScene::from_legacy(&crate::Session::new(crate::Scene::empty("yard")).unwrap())
            .unwrap();
    scene.objects = vec![
        object(
            "snow",
            "Snow",
            vec![system(
                "flakes",
                ParticleSystem {
                    collision: Some(Default::default()),
                    mesh: Some(Default::default()),
                    ..on_gpu()
                },
            )],
        ),
        object(
            "rocket",
            "Rocket",
            vec![system(
                "trail",
                ParticleSystem {
                    sub_emitters: [aimed_at("snow"), aimed_at("snow")].concat(),
                    ..Default::default()
                },
            )],
        ),
        object("sparks", "Sparks", vec![system("spark", on_gpu())]),
    ];
    scene.validate().unwrap();
    assert_eq!(
        gpu_warnings(&scene),
        [
            (
                "flakes",
                "Snow: Simulate on GPU leaves out Collision, Render As Mesh.".to_owned()
            ),
            (
                "trail",
                "Rocket: Sub Emitters cannot fire Snow, which simulates on the GPU.".to_owned()
            ),
        ]
    );
    // A system that is off says nothing.
    scene.objects[0].components[0].enabled = false;
    assert!(gpu_warnings(&scene).is_empty());
}
