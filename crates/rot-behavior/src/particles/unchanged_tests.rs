//! Effects authored before sprite sheets, spin and trails simulate and draw
//! exactly as they did. The fingerprints were recorded on the code before
//! those features existed (f6542d53).
use super::*;
use crate::{Engine, Limits};
use rot_scene::{
    component_scene::{ComponentInstance, ObjectNode},
    particles::{Burst, ColorKey, ParticleBlend},
    Scene, Session, Transform,
};

struct Fingerprint(u64);

impl Fingerprint {
    fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
        }
    }

    fn floats(&mut self, values: &[f32]) {
        for value in values {
            self.bytes(&value.to_bits().to_le_bytes());
        }
    }

    /// Everything a frame hands the renderer.
    fn frame(&mut self, frame: Option<&Arc<ParticleFrame>>) {
        let Some(frame) = frame else {
            self.bytes(b"none");
            return;
        };
        for particle in &frame.particles {
            self.floats(&particle.position);
            self.floats(&[particle.size]);
            self.floats(&particle.color);
        }
        // Nothing beyond the plain billboards is drawn or uploaded.
        assert!(frame.looks.is_empty() && frame.trail_points.is_empty());
        for system in &frame.systems {
            assert!(system.looks.is_none() && !system.sheet && system.trail.is_none());
            self.bytes(system.owner_id.as_deref().unwrap_or("-").as_bytes());
            self.bytes(&(system.start as u64).to_le_bytes());
            self.bytes(&(system.count as u64).to_le_bytes());
            self.floats(&system.center);
            self.bytes(system.texture.as_deref().unwrap_or("-").as_bytes());
            self.bytes(&[u8::from(system.blend == ParticleBlend::Additive)]);
        }
    }
}

/// Three effects that use every field that existed before this package.
fn existing_effects() -> ComponentScene {
    let plain = ComponentInstance {
        id: "plain".into(),
        enabled: true,
        kind: Component::ParticleSystem(ParticleSystem::default()),
    };
    let fountain = ComponentInstance {
        id: "fountain".into(),
        enabled: true,
        kind: Component::ParticleSystem(ParticleSystem {
            max_particles: 600,
            start_lifetime: [3.0; 2],
            start_speed: [5.0, 7.0],
            start_size: [0.12, 0.18],
            start_color: [1.0, 0.75, 0.3, 1.0],
            gravity_modifier: 1.0,
            simulation_space: SimulationSpace::World,
            emission_rate: 120.0,
            shape: ParticleShape::Cone {
                angle_degrees: 20.0,
                radius: 0.1,
            },
            ..Default::default()
        }),
    };
    let smoke = ComponentInstance {
        id: "smoke".into(),
        enabled: true,
        kind: Component::ParticleSystem(ParticleSystem {
            duration: 2.0,
            max_particles: 200,
            start_lifetime: [1.0, 3.0],
            start_speed: [0.5, 2.0],
            start_size: [0.5, 2.0],
            drag: 1.5,
            force: [0.5, 2.0, -3.0],
            emission_rate: 20.0,
            bursts: vec![Burst {
                time: 0.5,
                count: 10,
            }],
            shape: ParticleShape::Sphere { radius: 2.0 },
            color_over_lifetime: vec![
                ColorKey {
                    time: 0.0,
                    color: [0.5, 1.0, 0.0, 1.0],
                },
                ColorKey {
                    time: 0.5,
                    color: [1.0, 1.0, 0.5, 0.75],
                },
                ColorKey {
                    time: 1.0,
                    color: [1.0, 0.0, 0.0, 0.0],
                },
            ],
            size_over_lifetime: [1.5, 0.2],
            texture: Some("spark".into()),
            blend: ParticleBlend::Additive,
            ..Default::default()
        }),
    };
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("unchanged")).unwrap()).unwrap();
    let mut emitter = ObjectNode {
        id: "emitter".into(),
        name: "Emitter".into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform::default(),
        components: vec![plain, fountain, smoke],
    };
    emitter.transform.translation = [1.0, 2.0, -3.0];
    emitter.transform.rotation = [0.4, -0.2, 0.3];
    scene.objects.push(emitter);
    scene
}

fn game_fingerprint() -> u64 {
    let scene = existing_effects();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut print = Fingerprint(0xcbf29ce484222325);
    for _ in 0..240 {
        engine.step(&mut runtime).unwrap();
        print.frame(runtime.draw_frame().particles());
    }
    print.0
}

fn preview_fingerprint() -> u64 {
    let scene = existing_effects();
    let object = &scene.objects[0];
    let mut preview = ParticlePreview::new(&object.components).unwrap();
    let pose = glam::DMat4::from_scale_rotation_translation(
        glam::DVec3::ONE,
        glam::DQuat::from_euler(glam::EulerRot::XYZ, 0.4, -0.2, 0.3),
        glam::DVec3::new(1.0, 2.0, -3.0),
    );
    let mut print = Fingerprint(0xcbf29ce484222325);
    for tick in 0..240 {
        if tick == 120 {
            preview.restart();
        }
        print.frame(preview.advance(pose, None, 1.0 / 60.0).as_ref());
    }
    print.0
}

#[test]
fn existing_effects_simulate_and_draw_as_before() {
    let (game, preview) = (game_fingerprint(), preview_fingerprint());
    assert_eq!(game, game_fingerprint(), "the same seed replays the same");
    assert_eq!(game, GAME, "game {game:#018x}");
    assert_eq!(preview, PREVIEW, "preview {preview:#018x}");
}

const GAME: u64 = 0xf90596b298906363;
const PREVIEW: u64 = 0x232a12418ac79f99;

/// Two colliding effects that shrink over their lives, one local and turned,
/// one in world space, over a floor and beside a sensor.
fn colliding_effects() -> ComponentScene {
    use rot_scene::{component_scene::Component as Kind, ColliderRole, ColliderShape};
    let system = |space| ParticleSystem {
        max_particles: 300,
        start_lifetime: [1.5, 2.5],
        start_speed: [1.0, 4.0],
        start_size: [0.1, 0.4],
        gravity_modifier: 1.0,
        simulation_space: space,
        emission_rate: 90.0,
        shape: ParticleShape::Sphere { radius: 0.5 },
        size_over_lifetime: [1.0, 0.4],
        collision: Some(rot_scene::particles::ParticleCollision {
            bounce: 0.6,
            lifetime_loss: 0.2,
            radius_scale: 0.75,
        }),
        ..Default::default()
    };
    let instance = |id: &str, kind| ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    };
    let object = |id: &str, components, translation| {
        let mut object = ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            transform: Transform::default(),
            components,
        };
        object.transform.translation = translation;
        object
    };
    let collider = |id: &str, role, half_extents| {
        instance(
            id,
            Kind::Collider {
                role,
                offset: [0.0; 3],
                shape: ColliderShape::Box { half_extents },
                friction: 0.5,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        )
    };
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("colliding")).unwrap()).unwrap();
    let mut local = object(
        "local",
        vec![instance(
            "local-sparks",
            Kind::ParticleSystem(system(SimulationSpace::Local)),
        )],
        [0.0, 2.0, 0.0],
    );
    local.transform.rotation = [0.6, 0.3, -0.4];
    local.transform.scale = [1.5; 3];
    scene.objects.push(local);
    scene.objects.push(object(
        "world",
        vec![instance(
            "world-sparks",
            Kind::ParticleSystem(system(SimulationSpace::World)),
        )],
        [1.0, 3.0, 0.0],
    ));
    scene.objects.push(object(
        "floor",
        vec![collider(
            "floor-collider",
            ColliderRole::Blocker,
            [6.0, 0.5, 6.0],
        )],
        [0.0, -0.5, 0.0],
    ));
    scene.objects.push(object(
        "sensor",
        vec![collider("sensor-collider", ColliderRole::Sensor, [1.0; 3])],
        [0.0, 1.0, 0.0],
    ));
    scene
}

#[test]
fn existing_colliding_effects_simulate_and_draw_as_before() {
    let scene = colliding_effects();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut print = Fingerprint(0xcbf29ce484222325);
    for _ in 0..240 {
        engine.step(&mut runtime).unwrap();
        print.frame(runtime.draw_frame().particles());
    }
    assert_eq!(print.0, COLLIDING, "colliding {:#018x}", print.0);
}

/// Recorded before size curves, preview collision and hit callbacks
/// (P5B-214).
const COLLIDING: u64 = 0x86b1a011af11de9c;
