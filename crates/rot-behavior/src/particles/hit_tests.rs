//! Size curves, collision in the Scene preview, and `on_particle_hit`.
use super::*;
use crate::{Engine, Limits, Runtime};
use rot_scene::{
    component_scene::{ComponentInstance, ObjectNode, ScriptFile, ScriptMovement},
    particles::{Burst, ParticleCollision},
    BehaviorBinding, BindingTarget, ColliderRole, ColliderShape, Curve, CurveEase, CurveKey, Scene,
    Session, Transform,
};

fn object(id: &str, components: Vec<ComponentInstance>, translation: [f32; 3]) -> ObjectNode {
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
}

fn collider(id: &str, role: ColliderRole, half_extents: [f32; 3]) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Collider {
            role,
            offset: [0.0; 3],
            shape: ColliderShape::Box { half_extents },
            friction: 0.5,
            bounciness: 0.0,
            one_way: None,
            material: None,
        },
    }
}

/// A pop: swells to 1.5 times the start size by a quarter of its life, then
/// shrinks to a fifth.
fn pop() -> Curve {
    Curve {
        keys: vec![
            CurveKey::new(0.0, 0.5, CurveEase::EaseOut),
            CurveKey::new(0.25, 1.5, CurveEase::Smooth),
            CurveKey::new(1.0, 0.2, CurveEase::Linear),
        ],
    }
}

/// `count` particles of size 0.4 dropped from `height` onto a floor whose
/// top is at 0, with a sensor box between them and the floor.
fn drop_scene(count: u32, height: f32, collision: ParticleCollision) -> ComponentScene {
    let system = ParticleSystem {
        max_particles: count,
        gravity_modifier: 1.0,
        simulation_space: SimulationSpace::World,
        start_lifetime: [4.0; 2],
        start_speed: [0.0; 2],
        start_size: [0.4; 2],
        emission_rate: 0.0,
        bursts: vec![Burst { time: 0.0, count }],
        shape: ParticleShape::Box {
            size: [3.0, 0.0, 3.0],
        },
        collision: Some(collision),
        ..Default::default()
    };
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("hits")).unwrap()).unwrap();
    scene.objects.push(object(
        "emitter",
        vec![ComponentInstance {
            id: "drops".into(),
            enabled: true,
            kind: Component::ParticleSystem(system),
        }],
        [0.0, height, 0.0],
    ));
    scene.objects.push(object(
        "floor",
        vec![collider(
            "floor-collider",
            ColliderRole::Blocker,
            [5.0, 0.5, 5.0],
        )],
        [0.0, -0.5, 0.0],
    ));
    scene.objects.push(object(
        "sensor",
        vec![collider(
            "sensor-collider",
            ColliderRole::Sensor,
            [5.0, 0.25, 5.0],
        )],
        [0.0, 1.0, 0.0],
    ));
    scene
}

fn resting() -> ParticleCollision {
    ParticleCollision {
        bounce: 0.0,
        lifetime_loss: 0.0,
        radius_scale: 1.0,
    }
}

fn system_mut(scene: &mut ComponentScene) -> &mut ParticleSystem {
    let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
        panic!("a Particle System");
    };
    system
}

fn with_script(mut scene: ComponentScene, text: &str) -> ComponentScene {
    scene.script_files.insert(
        "hits".into(),
        ScriptFile {
            asset_id: "hits".into(),
            path: "Assets/hits.lua".into(),
            text: text.into(),
        },
    );
    scene.objects[0].components.push(ComponentInstance {
        id: "hits-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("emitter".into()),
                source_id: "hits".into(),
                enabled: true,
                properties: Default::default(),
                state_defaults: Default::default(),
                commands: Default::default(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene
}

fn particles(runtime: &Runtime) -> Vec<rot_scene::particles::DrawParticle> {
    runtime
        .draw_frame()
        .particles()
        .map(|frame| frame.particles.clone())
        .unwrap_or_default()
}

fn hit_log(runtime: &Runtime) -> &HitLog {
    runtime
        .component_world
        .as_ref()
        .unwrap()
        .particles
        .hit_log()
}

fn logs(runtime: &Runtime) -> Vec<String> {
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

#[test]
fn the_drawn_size_and_the_collision_radius_follow_the_size_curve() {
    let mut scene = drop_scene(1, 2.0, resting());
    system_mut(&mut scene).size_curve = Some(pop());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for tick in 1..=200 {
        engine.step(&mut runtime).unwrap();
        let [drop] = particles(&runtime)[..] else {
            panic!("one drop on tick {tick}");
        };
        // The age drawn is the one after this tick's step.
        let progress = tick as f64 / 60.0 / 4.0;
        let multiplier = pop().evaluate(progress) as f32;
        assert!(
            (drop.size - 0.4 * multiplier).abs() < 1e-5,
            "tick {tick}: {} against {}",
            drop.size,
            0.4 * multiplier
        );
        // Once landed and past the swell, its edge rests on the floor as it
        // shrinks. A particle that grows while resting sinks into a
        // surface: collision casts only along its step.
        if tick > 90 {
            let radius = drop.size * 0.5;
            let height = drop.position[1];
            assert!(
                height >= radius - 0.01 && height <= radius + 0.03,
                "tick {tick}: {height} with radius {radius}"
            );
        }
    }
}

#[test]
fn a_size_curve_of_the_start_and_end_sizes_draws_as_size_over_lifetime() {
    let line = |curve: bool| {
        let mut scene = drop_scene(4, 2.0, resting());
        let system = system_mut(&mut scene);
        system.size_over_lifetime = [1.0, 0.25];
        if curve {
            system.size_curve = Some(Curve {
                keys: vec![
                    CurveKey::new(0.0, 1.0, CurveEase::Linear),
                    CurveKey::new(1.0, 0.25, CurveEase::Linear),
                ],
            });
            // Ignored while the curve is on.
            system.size_over_lifetime = [9.0, 9.0];
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        (0..120)
            .map(|_| {
                engine.step(&mut runtime).unwrap();
                particles(&runtime)
            })
            .collect::<Vec<_>>()
    };
    let (before, after) = (line(false), line(true));
    for (tick, (before, after)) in before.iter().zip(&after).enumerate() {
        for (before, after) in before.iter().zip(after) {
            assert!((before.size - after.size).abs() < 1e-5, "tick {tick}");
            assert!((before.position[1] - after.position[1]).abs() < 1e-4);
        }
    }
}

/// The preview of the emitter, with the scene's colliders, drawn tick by tick.
fn previewed(scene: &ComponentScene, ticks: usize) -> Vec<Vec<rot_scene::particles::DrawParticle>> {
    let colliders = PreviewColliders::build(scene, &crate::CollisionMeshes::default()).unwrap();
    let mut preview = ParticlePreview::for_object(scene, 0, |_| true).unwrap();
    assert!(preview.collides());
    let pose = glam::DMat4::from_translation(glam::DVec3::new(
        0.0,
        f64::from(scene.objects[0].transform.translation[1]),
        0.0,
    ));
    preview.advance_objects(&[pose], None, 0.0, Some(&colliders), None);
    (0..ticks)
        .map(|_| {
            preview
                .advance_objects(&[pose], None, 1.0 / 60.0, Some(&colliders), None)
                .map(|frame| frame.particles.clone())
                .unwrap_or_default()
        })
        .collect()
}

#[test]
fn play_and_the_preview_draw_a_colliding_curved_effect_the_same_tick_by_tick() {
    let mut scene = drop_scene(
        40,
        3.0,
        ParticleCollision {
            bounce: 0.5,
            lifetime_loss: 0.0,
            radius_scale: 0.8,
        },
    );
    system_mut(&mut scene).size_curve = Some(pop());
    system_mut(&mut scene).start_speed = [0.5, 2.0];
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let preview = previewed(&scene, 200);
    for (tick, shown) in preview.iter().enumerate() {
        engine.step(&mut runtime).unwrap();
        assert_eq!(particles(&runtime), *shown, "tick {tick}");
    }
    assert!(preview[150].len() > 10, "drops are still bouncing");
}

#[test]
fn previewed_particles_stop_at_a_floor_and_pass_through_a_sensor() {
    let scene = drop_scene(25, 2.0, resting());
    let shown = previewed(&scene, 120);
    for (tick, drops) in shown.iter().enumerate() {
        assert_eq!(drops.len(), 25, "tick {tick}");
        for drop in drops {
            assert!(drop.position[1] >= 0.19, "tick {tick}: {:?}", drop.position);
        }
    }
    // Past the sensor, which spans 0.75 to 1.25, and onto the floor.
    for drop in &shown[119] {
        assert!((drop.position[1] - 0.2).abs() < 0.01, "{:?}", drop.position);
    }
    // Without colliders they fall through, as before.
    let mut preview = ParticlePreview::for_object(&scene, 0, |_| true).unwrap();
    let pose = glam::DMat4::from_translation(glam::DVec3::new(0.0, 2.0, 0.0));
    let mut frame = None;
    for _ in 0..120 {
        frame = preview.advance_objects(&[pose], None, 1.0 / 60.0, None, None);
    }
    assert!(frame
        .unwrap()
        .particles
        .iter()
        .all(|drop| drop.position[1] < -5.0));
}

const REPORT: &str = r#"
local function round(v) return math.floor(v * 1000 + 0.5) / 1000 end
return {
  on_particle_hit = function(transform, properties, hit, host)
    host.log(string.format("hit %s %s %.3f %.3f %.3f n %.3f %.3f %.3f",
      hit.object_id, hit.object.id, round(hit.position[1]), round(hit.position[2]),
      round(hit.position[3]), round(hit.normal[1]), round(hit.normal[2]), round(hit.normal[3])))
  end,
}
"#;

#[test]
fn on_particle_hit_hears_the_position_normal_and_object_in_the_same_order_each_run() {
    let scene = with_script(
        drop_scene(
            6,
            2.0,
            ParticleCollision {
                bounce: 0.5,
                lifetime_loss: 0.0,
                radius_scale: 0.0,
            },
        ),
        REPORT,
    );
    let run = || {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut heard = Vec::new();
        for tick in 0..90 {
            engine.step(&mut runtime).unwrap();
            heard.extend(logs(&runtime).into_iter().map(|log| (tick, log)));
        }
        heard
    };
    let heard = run();
    assert!(heard.len() >= 6, "every drop hit at least once: {heard:?}");
    for (tick, log) in &heard {
        let words: Vec<&str> = log.split(' ').collect();
        assert_eq!(&words[..3], ["hit", "floor", "floor"], "tick {tick}: {log}");
        let numbers: Vec<f64> = words[3..]
            .iter()
            .filter(|word| **word != "n")
            .map(|word| word.parse().unwrap())
            .collect();
        // On the floor's top, inside the emitter's box, facing up.
        assert!(numbers[1].abs() < 0.01, "{log}");
        assert!(numbers[0].abs() <= 1.5 && numbers[2].abs() <= 1.5, "{log}");
        assert_eq!(&numbers[3..], [0.0, 1.0, 0.0], "{log}");
    }
    // Free fall from 2 units lands after about 0.64 s; hits are heard the
    // tick after they happen.
    assert!(
        (38..=42).contains(&heard[0].0),
        "first heard on tick {}",
        heard[0].0
    );
    assert_eq!(heard, run(), "the same hits in the same order");
}

const COUNT: &str = r#"
local calls = 0
return {
  on_particle_hit = function(transform, properties, hit, host)
    calls = calls + 1
  end,
  on_update = function(transform, properties, dt, host)
    host.log("calls " .. calls)
    calls = 0
  end,
}
"#;

#[test]
fn hits_over_the_cap_are_dropped_counted_and_warned_about_once() {
    let mut scene = with_script(drop_scene(5_000, 0.5, resting()), COUNT);
    // Resting on the floor, every drop hits it every tick.
    system_mut(&mut scene).start_lifetime = [60.0; 2];
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut warnings = 0;
    let mut most = 0;
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
        for log in logs(&runtime) {
            if let Some(calls) = log.strip_prefix("calls ") {
                most = most.max(calls.parse::<usize>().unwrap());
            } else if log.contains("on_particle_hit heard only") {
                warnings += 1;
            }
        }
    }
    assert_eq!(most, hits::MAX_PARTICLE_HITS);
    assert_eq!(warnings, 1, "one Console warning a Play");
    let dropped = hit_log(&runtime).dropped();
    assert!(
        dropped > 0 && dropped.is_multiple_of(5_000 - 4_096),
        "{dropped}"
    );
}

#[test]
fn a_system_whose_object_has_no_hit_function_logs_no_hits() {
    let scene = with_script(
        drop_scene(50, 1.0, resting()),
        "return { on_update = function(t, p, dt, h) end }",
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
        assert!(hit_log(&runtime).hits().is_empty());
    }
    // The drops did hit: they rest on the floor.
    assert!(particles(&runtime)
        .iter()
        .all(|drop| (drop.position[1] - 0.2).abs() < 0.01));
    // And the same scene with the function logs them.
    let scene = with_script(drop_scene(50, 1.0, resting()), COUNT);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(hit_log(&runtime).hits().len(), 50);
}
