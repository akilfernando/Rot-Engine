//! Simulate on GPU without a graphics device: what the game counts, what it
//! tells the renderer and what it says in the Console.
use super::super::*;
use crate::{Engine, Limits, Runtime, ScriptLogLevel};
use rot_scene::{
    component_scene::ObjectNode,
    particles::{ParticleTrail, SubEmitter},
    Scene, Session, Transform,
};

fn object(id: &str, system: ParticleSystem) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform::default(),
        components: vec![ComponentInstance {
            id: format!("{id}-system"),
            enabled: true,
            kind: Component::ParticleSystem(system),
        }],
    }
}

fn scene(objects: Vec<ObjectNode>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("gpu")).unwrap()).unwrap();
    scene.objects = objects;
    scene
}

fn on_gpu() -> ParticleSystem {
    ParticleSystem {
        simulate_on_gpu: true,
        ..Default::default()
    }
}

fn warnings(runtime: &Runtime) -> Vec<String> {
    runtime
        .script_logs()
        .iter()
        .filter(|log| log.level == ScriptLogLevel::Warning)
        .map(|log| log.message.clone())
        .collect()
}

#[test]
fn play_names_each_left_out_setting_once() {
    let mut off = object("Mist", on_gpu());
    off.enabled = false;
    if let Component::ParticleSystem(mist) = &mut off.components[0].kind {
        mist.trail = Some(ParticleTrail::default());
    }
    let scene = scene(vec![
        object(
            "Snow",
            ParticleSystem {
                collision: Some(Default::default()),
                ..on_gpu()
            },
        ),
        object(
            "Rocket",
            ParticleSystem {
                sub_emitters: vec![SubEmitter {
                    trigger: SubEmitterTrigger::Death,
                    target: "Snow".into(),
                    count: 2,
                }],
                ..Default::default()
            },
        ),
        off,
    ]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut seen = warnings(&runtime);
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
        seen.extend(warnings(&runtime));
    }
    assert_eq!(
        seen,
        [
            "Snow: Simulate on GPU leaves out Collision.",
            "Rocket: Sub Emitters cannot fire Snow, which simulates on the GPU.",
        ]
    );
}
