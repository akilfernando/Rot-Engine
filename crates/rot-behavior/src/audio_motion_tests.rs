//! The Doppler shift the runtime works out each tick from how sources and
//! the listener moved, read from the draw frame it goes out in.
use rot_scene::component_audio::{AudioSource, SPEED_OF_SOUND};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime};

fn source(doppler: f32) -> Component {
    Component::AudioSource(AudioSource {
        clip: Some("tone".into()),
        looping: true,
        spatial_blend: 1.0,
        max_distance: 1000.0,
        doppler,
        ..AudioSource::default()
    })
}

/// A listener at the origin; a car 40 m away on X, driven at 20 m/s by a
/// script that also sets its Doppler on some ticks; a still post 5 m away.
fn scene() -> ComponentScene {
    let mut scene = empty_component_scene("doppler");
    let mut listener = simple_object("listener", None);
    listener.components.push(ComponentInstance {
        id: "ears".into(),
        enabled: true,
        kind: Component::AudioListener,
    });
    let mut car = simple_object("car", None);
    car.transform.translation = [-40.0, 0.0, -0.5];
    car.components.push(ComponentInstance {
        id: "car-source".into(),
        enabled: true,
        kind: source(1.0),
    });
    let mut post = simple_object("post", None);
    post.transform.translation = [0.0, 0.0, -5.0];
    post.components.push(ComponentInstance {
        id: "post-source".into(),
        enabled: true,
        kind: source(1.0),
    });
    scene.objects.extend([listener, car, post]);
    attach_file_script(
        &mut scene,
        "car",
        "car-script",
        "drive",
        "Assets/Drive.lua",
        r#"
        local sound
        return {
            on_start = function(_, _, h) sound = h.self:component("AudioSource") end,
            on_update = function(transform, _, dt, h)
                local frame = h.frame()
                if frame == 10 then
                    assert(sound.doppler == 1)
                    sound:set_doppler(0)
                elseif frame == 11 then
                    assert(sound.doppler == 0)
                    sound:set_doppler(2)
                elseif frame == 12 then
                    assert(sound.doppler == 2)
                end
                transform.translation[1] = transform.translation[1] + 20 * dt
                h.self:set_transform(transform)
            end,
        }
        "#,
        Default::default(),
    );
    scene
}

/// Each source's shift in the draw frame now, by component ID.
fn shifts(runtime: &Runtime) -> Vec<(String, f32)> {
    runtime
        .draw_frame()
        .audio_motion()
        .map(|motion| {
            motion
                .sources
                .iter()
                .map(|(id, motion)| (id.clone(), motion.doppler))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn doppler_comes_from_movement_and_never_from_a_first_tick_or_a_still_pair() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_sound_durations([("tone".to_owned(), 1.0)].into());
    let mut runtime = engine.reset_component(&scene(), 0).unwrap();
    // Reset is a first sight: no shift for anything.
    assert_eq!(
        shifts(&runtime),
        [("car-source".into(), 1.0), ("post-source".into(), 1.0)]
    );
    let mut seen = Vec::new();
    for _ in 0..13 {
        engine.step(&mut runtime).unwrap();
        seen.push(shifts(&runtime));
    }
    eprintln!("shifts by tick: {seen:?}");
    let c = SPEED_OF_SOUND;
    let coming = c / (c - 20.0);
    for (tick, shifts) in seen.iter().enumerate().take(8) {
        let car = shifts[0].1;
        // Half a metre off the line at 40 m: within 0.01% of full speed.
        assert!((car / coming - 1.0).abs() < 1e-3, "tick {tick}: {car}");
        assert_eq!(shifts[1], ("post-source".into(), 1.0), "a still pair");
    }
    // Doppler 0 from a script leaves the car out; back at 2 it is first
    // seen again, then measured at twice its speed.
    let off = seen
        .iter()
        .position(|shifts| shifts.len() == 1)
        .expect("Doppler 0 leaves the car out");
    assert_eq!(seen[off], [("post-source".into(), 1.0)]);
    assert_eq!(seen[off + 1][0], ("car-source".into(), 1.0));
    let doubled = seen[off + 2][0].1;
    assert!((doubled / (c / (c - 40.0)) - 1.0).abs() < 1e-3, "{doubled}");
}
