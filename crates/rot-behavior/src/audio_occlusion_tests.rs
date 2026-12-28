//! Which Audio Sources a wall muffles, worked out by the runtime's rays and
//! read from the draw frame they go out in.
use rot_scene::component_audio::AudioSource;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::{ColliderRole, RigidBodyType};

use super::tests::{base_scene, box_object, rb_component};
use crate::audio_motion::MAX_OCCLUSION_RAYS;
use crate::{Engine, Limits, Runtime};

/// A looping spatial source with Occlusion 0.8, for the fields `source`
/// leaves at their defaults to fill in.
fn base() -> AudioSource {
    AudioSource {
        clip: Some("tone".into()),
        looping: true,
        spatial_blend: 1.0,
        occlusion: 0.8,
        ..AudioSource::default()
    }
}

fn sound(id: &str, source: AudioSource) -> ComponentInstance {
    ComponentInstance {
        id: format!("{id}-sound"),
        enabled: true,
        kind: Component::AudioSource(source),
    }
}

/// An object at `at` with only an Audio Source, named by `id`.
fn source(id: &str, at: [f32; 3], source: AudioSource) -> ObjectNode {
    let mut object = box_object(id, at, [0.1; 3], None);
    object.components = vec![sound(id, source)];
    object
}

/// The listener at the origin inside its own box, a wall at Z = -5 and a
/// sensor at X = -5, and sources around them, each named for what it shows.
fn scene() -> ComponentScene {
    let mut scene = base_scene();
    scene.gravity = Some([0.0; 3]);
    let mut ears = box_object("ears", [0.0; 3], [0.5; 3], None);
    ears.components.push(ComponentInstance {
        id: "ears-listener".into(),
        enabled: true,
        kind: Component::AudioListener,
    });
    scene.objects.push(ears);
    scene
        .objects
        .push(box_object("wall", [0.0, 0.0, -5.0], [3.0, 2.0, 0.1], None));
    let mut glass = box_object("glass", [-5.0, 0.0, 0.0], [0.1, 2.0, 3.0], None);
    if let Component::Collider { role, .. } = &mut glass.components[1].kind {
        *role = ColliderRole::Sensor;
    }
    scene.objects.push(glass);
    let normal = base;
    scene.objects.extend([
        source("behind", [0.0, 0.0, -10.0], normal()),
        source("beside", [10.0, 0.0, 0.0], normal()),
        source("through-sensor", [-10.0, 0.0, 0.0], normal()),
        source(
            "beyond-range",
            [0.0, 0.0, -60.0],
            AudioSource {
                max_distance: 50.0,
                ..normal()
            },
        ),
        source(
            "silent",
            [0.5, 0.0, -10.0],
            AudioSource {
                play_on_start: false,
                ..normal()
            },
        ),
        source(
            "other-layers",
            [-0.5, 0.0, -10.0],
            AudioSource {
                // Every layer but Default, the wall's.
                occlusion_layers: !1,
                ..normal()
            },
        ),
        source(
            "flat",
            [1.0, 0.0, -10.0],
            AudioSource {
                spatial_blend: 0.0,
                ..normal()
            },
        ),
    ]);
    // A source inside its own box, and one riding inside a cart's.
    let mut boxed = box_object("boxed", [0.0, 0.0, 10.0], [1.0; 3], None);
    boxed.components.push(sound("boxed", normal()));
    scene.objects.push(boxed);
    let body = rb_component("cart-body", RigidBodyType::Kinematic);
    scene
        .objects
        .push(box_object("cart", [10.0, 0.0, 10.0], [1.0; 3], Some(body)));
    let mut horn = source("horn", [0.0; 3], normal());
    horn.parent = Some("cart".into());
    scene.objects.push(horn);
    scene
}

fn engine() -> Engine {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_sound_durations([("tone".to_owned(), 1.0)].into());
    engine
}

/// Each source's occlusion in the draw frame now.
fn occlusion(runtime: &Runtime, id: &str) -> Option<f32> {
    let motion = runtime.draw_frame().audio_motion()?;
    motion.sources.get(id).map(|motion| motion.occlusion)
}

#[test]
fn only_a_solid_collider_on_the_blocking_layers_between_them_muffles_a_source() {
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene(), 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let all = [
        "behind",
        "beside",
        "through-sensor",
        "beyond-range",
        "silent",
        "other-layers",
        "flat",
        "boxed",
        "horn",
    ];
    let seen: Vec<_> = all
        .iter()
        .map(|id| (*id, occlusion(&runtime, &format!("{id}-sound"))))
        .collect();
    eprintln!("occlusion after one tick: {seen:?}");
    let at = |id: &str| seen.iter().find(|(name, _)| *name == id).unwrap().1;
    assert_eq!(at("behind"), Some(0.8), "the wall blocks");
    for clear in [
        "beside",
        "through-sensor",
        "beyond-range",
        "silent",
        "other-layers",
        "boxed",
        "horn",
    ] {
        assert_eq!(at(clear), Some(0.0), "{clear}");
    }
    assert_eq!(at("flat"), None, "a 2D source is never muffled");
    // Nothing the rays read was changed by them: the same scene with every
    // Occlusion at 0 reaches the same transforms.
    let mut plain = scene();
    for object in &mut plain.objects {
        for component in &mut object.components {
            if let Component::AudioSource(source) = &mut component.kind {
                source.occlusion = 0.0;
            }
        }
    }
    let mut quiet = engine.reset_component(&plain, 0).unwrap();
    engine.step(&mut quiet).unwrap();
    assert!(quiet.draw_frame().audio_motion().is_none());
    assert_eq!(quiet.component_transforms(), runtime.component_transforms());
}

#[test]
fn rays_stay_within_the_limit_with_two_hundred_sources_and_the_rest_wait() {
    let mut scene = base_scene();
    scene.gravity = Some([0.0; 3]);
    let mut ears = rot_scene::component_scene::ObjectNode {
        components: Vec::new(),
        ..box_object("ears", [0.0; 3], [0.1; 3], None)
    };
    ears.components.push(ComponentInstance {
        id: "ears-listener".into(),
        enabled: true,
        kind: Component::AudioListener,
    });
    scene.objects.push(ears);
    scene
        .objects
        .push(box_object("wall", [0.0, 0.0, -5.0], [30.0, 2.0, 0.1], None));
    for n in 0..200 {
        let x = n as f32 * 0.1 - 10.0;
        scene
            .objects
            .push(source(&format!("s{n:03}"), [x, 0.0, -10.0], base()));
    }
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let blocked = |runtime: &Runtime| {
        let motion = runtime.draw_frame().audio_motion().unwrap();
        motion
            .sources
            .values()
            .filter(|motion| motion.occlusion > 0.0)
            .count()
    };
    let mut counts = vec![(runtime.source_audio.motion.rays(), blocked(&runtime))];
    for _ in 0..8 {
        engine.step(&mut runtime).unwrap();
        counts.push((runtime.source_audio.motion.rays(), blocked(&runtime)));
    }
    eprintln!("(rays, sources found blocked) by tick: {counts:?}");
    assert!(counts.iter().all(|(rays, _)| *rays <= MAX_OCCLUSION_RAYS));
    // Reset casts none; each tick then finds the next 32, and sources not
    // yet tested wait unmuffled.
    assert_eq!(counts[0], (0, 0));
    assert_eq!(counts[1], (MAX_OCCLUSION_RAYS, MAX_OCCLUSION_RAYS));
    assert_eq!(counts[2].1, 2 * MAX_OCCLUSION_RAYS);
    assert_eq!(counts[7].1, 200, "all within seven ticks");
    // Then the rays go round all of them, a limit's worth each tick, and
    // each keeps its last result between its rays.
    assert_eq!(counts[8], (MAX_OCCLUSION_RAYS, 200));
}

#[test]
fn tick_time_with_sixty_four_occluded_sources() {
    // A cost figure, printed, not a limit: the same 64 sources behind a
    // wall with Occlusion and without.
    let scene = |occlusion: f32| {
        let mut scene = base_scene();
        scene.gravity = Some([0.0; 3]);
        let mut ears = box_object("ears", [0.0; 3], [0.1; 3], None);
        ears.components = vec![ComponentInstance {
            id: "ears-listener".into(),
            enabled: true,
            kind: Component::AudioListener,
        }];
        scene.objects.push(ears);
        scene
            .objects
            .push(box_object("wall", [0.0, 0.0, -5.0], [30.0, 2.0, 0.1], None));
        for n in 0..64 {
            let at = [n as f32 * 0.25 - 8.0, 0.0, -10.0];
            let source = AudioSource {
                occlusion,
                ..base()
            };
            scene
                .objects
                .push(self::source(&format!("s{n:02}"), at, source));
        }
        scene
    };
    let mut engine = engine();
    let mut time = |occlusion: f32| {
        let mut runtime = engine.reset_component(&scene(occlusion), 0).unwrap();
        for _ in 0..10 {
            engine.step(&mut runtime).unwrap();
        }
        let start = std::time::Instant::now();
        for _ in 0..300 {
            engine.step(&mut runtime).unwrap();
        }
        start.elapsed().as_secs_f64() / 300.0 * 1e6
    };
    let (off, on) = (time(0.0), time(0.8));
    eprintln!(
        "64 sources behind a wall, mean tick over 300: Occlusion 0 {off:.1} us, \
         Occlusion 0.8 {on:.1} us ({} rays a tick)",
        MAX_OCCLUSION_RAYS
    );
}
