//! Opt-in Vulkan readback of Affects Layers from component scenes: which
//! objects each kind of light reaches, and whose shadows it draws.
use super::tests::{frame, HERO};
use crate::shadow_controls_probe::{at, floor, harness, node, renderer, scene, shoot_frame};
use crate::shadow_controls_probe::{Shot, View};
use crate::*;
use rot_scene::component_scene::{Component, ComponentInstance, Geometry, ObjectNode};
use rot_scene::{CastShadows, DisplayProfile, Light, LightKind, LocalShadow, SunShadow, Transform};
use rot_scene::{AFFECTS_ALL_LAYERS, MAX_POINT_LIGHTS};

const ALL: u32 = AFFECTS_ALL_LAYERS;
const ONLY_HERO: u32 = 1 << HERO;
const NOT_HERO: u32 = !ONLY_HERO;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Point,
    Spot,
    Sun,
}
const KINDS: [Kind; 3] = [Kind::Point, Kind::Spot, Kind::Sun];

/// A light with shadows. The Point and the Spot sit left of the origin and
/// shine toward it; the Sun comes from the right and the front.
fn lamp(kind: Kind, affects_layers: u32) -> ObjectNode {
    let local = LocalShadow {
        enabled: true,
        ..LocalShadow::default()
    };
    let (transform, kind, intensity) = match kind {
        Kind::Point | Kind::Spot => (
            Transform {
                translation: [-3.0, 4.0, 0.0],
                // Local -Z aimed at the origin: down and toward +X.
                rotation: [-(0.8_f32).asin(), -std::f32::consts::FRAC_PI_2, 0.0],
                ..Transform::default()
            },
            if kind == Kind::Point {
                LightKind::Point {
                    range: 14.0,
                    shadow: local,
                }
            } else {
                LightKind::Spot {
                    range: 14.0,
                    inner_degrees: 30.0,
                    outer_degrees: 40.0,
                    shadow: local,
                }
            },
            16.0,
        ),
        Kind::Sun => (
            Light::directional(None).transform,
            LightKind::Directional {
                shadow: SunShadow {
                    enabled: true,
                    ..SunShadow::default()
                },
            },
            0.6,
        ),
    };
    node(
        if matches!(kind, LightKind::Directional { .. }) {
            "sun"
        } else {
            "lamp"
        },
        transform,
        vec![ComponentInstance {
            id: format!("light-{intensity}"),
            enabled: true,
            kind: Component::Light {
                color: [1.0; 3],
                intensity,
                kind,
                affects_layers,
                cookie: None,
                light_shafts: false,
            },
        }],
    )
}

fn cube(id: &str, x: f32, layer: u8) -> ObjectNode {
    let mut cube = node(
        id,
        at([x, 0.5, 0.0], [1.0; 3]),
        vec![renderer(
            &format!("{id}-mesh"),
            Geometry::Cube,
            [0.7, 0.7, 0.7, 1.0],
            CastShadows::On,
        )],
    );
    cube.layer = layer;
    cube
}

fn view() -> View {
    View {
        eye: Vec3::new(0.0, 6.0, 7.0),
        target: Vec3::new(0.0, 0.4, 0.0),
    }
}

const SURFACE: DisplayProfile = DisplayProfile::SurfaceHdr {
    exposure_stops: 0.0,
};

fn shoot(
    harness: &particle_probe::Harness,
    display: DisplayProfile,
    nodes: Vec<ObjectNode>,
) -> Shot {
    let mut scene = scene(nodes);
    scene.display = display;
    shoot_frame(harness, &frame(&scene), view())
}

/// Two cubes side by side, the left on the Hero layer: each kind of light
/// lights whichever its Affects Layers names and leaves the other as dark
/// as with no light, in both display profiles.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn affects_layers_shading_gpu_probe() {
    let harness = harness();
    // The tops of the cubes; the floor is on Default.
    let hero = Vec3::new(-1.0, 1.0, 0.0);
    let prop = Vec3::new(1.0, 1.0, 0.0);
    let ground = Vec3::new(0.0, 0.0, 1.6);
    for display in [SURFACE, DisplayProfile::LegacySdr] {
        let shot = |lights: Vec<ObjectNode>| {
            let mut nodes = vec![
                floor([40.0, 40.0], [0.0, 0.0]),
                cube("hero", -1.0, HERO),
                cube("prop", 1.0, 0),
            ];
            nodes.extend(lights);
            let shot = shoot(&harness, display, nodes);
            [hero, prop, ground].map(|at| shot.brightness(at))
        };
        // Disabled, so the scene still has authored lighting.
        let mut off = lamp(Kind::Point, ALL);
        off.components[0].enabled = false;
        let dark = shot(vec![off]);
        for kind in KINDS {
            let all = shot(vec![lamp(kind, ALL)]);
            let only = shot(vec![lamp(kind, ONLY_HERO)]);
            let not = shot(vec![lamp(kind, NOT_HERO)]);
            eprintln!(
                "GPU probe: Affects Layers {display:?} {kind:?} [hero, prop, floor]: \
                 none {dark:?}, all {all:?}, only Hero {only:?}, all but Hero {not:?}"
            );
            for (lit, dark) in all.iter().zip(dark) {
                assert!(lit - dark >= 60, "{kind:?} lights all three: {all:?}");
            }
            assert_eq!(only, [all[0], dark[1], dark[2]], "{kind:?} only Hero");
            // The hero no longer shades the floor or the prop.
            assert_eq!(not[0], dark[0], "{kind:?} leaves Hero dark");
            assert!(not[1] >= all[1] && not[2] >= all[2], "{kind:?}: {not:?}");
        }
    }
}

/// One cube on the Hero layer over a Default floor, under two lights: the
/// one that leaves Hero out draws no shadow of it, the other still does.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn affects_layers_shadow_gpu_probe() {
    let harness = harness();
    // Beside the cube's base: the Sun's shadow falls left and the lamp's
    // falls right.
    let sun_side = Vec3::new(-0.62, 0.0, 0.0);
    let lamp_side = Vec3::new(0.9, 0.0, 0.0);
    let shot = |display: DisplayProfile, lights: [ObjectNode; 2], with_cube: bool| {
        let mut nodes = vec![floor([40.0, 40.0], [0.0, 0.0])];
        if with_cube {
            nodes.push(cube("hero", 0.0, HERO));
        }
        nodes.extend(lights);
        let shot = shoot(&harness, display, nodes);
        let sides = [sun_side, lamp_side].map(|at| shot.brightness(at));
        (sides, shot.shadow_draw_calls)
    };
    for kind in [Kind::Spot, Kind::Point] {
        let lights = |sun: u32, local: u32| [lamp(Kind::Sun, sun), lamp(kind, local)];
        let (open, _) = shot(SURFACE, lights(ALL, ALL), false);
        // One renderer draws every shot, so each mask change must redraw
        // the maps the shot before it left.
        let (both, both_draws) = shot(SURFACE, lights(ALL, ALL), true);
        let (no_sun, no_sun_draws) = shot(SURFACE, lights(NOT_HERO, ALL), true);
        let (no_local, no_local_draws) = shot(SURFACE, lights(ALL, NOT_HERO), true);
        let (again, _) = shot(SURFACE, lights(ALL, ALL), true);
        eprintln!(
            "GPU probe: Affects Layers shadows, Sun and {kind:?} [sun side, lamp side]: \
             no cube {open:?}, both {both:?}, Sun leaves it out {no_sun:?}, \
             {kind:?} leaves it out {no_local:?}; \
             shadow draws {both_draws}, {no_sun_draws}, {no_local_draws}"
        );
        assert!(open[0] - both[0] >= 30, "the Sun's shadow: {both:?}");
        assert!(open[1] - both[1] >= 30, "the {kind:?}'s shadow: {both:?}");
        assert_eq!(no_sun, [open[0], both[1]], "only the {kind:?} shades");
        assert_eq!(no_local, [both[0], open[1]], "only the Sun shades");
        assert_eq!(again, both, "the shadows come back");
        assert!(no_sun_draws < both_draws && no_local_draws < both_draws);
    }
    // Legacy SDR has one Sun map and no local shadows.
    let sdr = |sun: u32, cube: bool| {
        let lights = [lamp(Kind::Sun, sun), lamp(Kind::Point, ALL)];
        shot(DisplayProfile::LegacySdr, lights, cube).0[0]
    };
    let [open, shaded, left_out] = [sdr(ALL, false), sdr(ALL, true), sdr(NOT_HERO, true)];
    eprintln!(
        "GPU probe: Legacy SDR Sun side: no cube {open}, shadow {shaded}, left out {left_out}"
    );
    assert!(open - shaded >= 30, "the Sun's shadow: {shaded} vs {open}");
    assert_eq!(left_out, open);
}

/// An object keeps every other light and shadow when one light leaves it
/// out, past the first [`MAX_POINT_LIGHTS`] local lights too, and lighting
/// that names no layer draws the same bytes with and without layers.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn affects_layers_many_lights_gpu_probe() {
    let harness = harness();
    let hero = Vec3::new(-1.0, 1.0, 0.0);
    let prop = Vec3::new(1.0, 1.0, 0.0);
    let count = MAX_POINT_LIGHTS + 4;
    let shot = |masks: &dyn Fn(usize) -> u32, layer: u8| {
        let mut nodes = vec![
            floor([40.0, 40.0], [0.0, 0.0]),
            cube("hero", -1.0, layer),
            cube("prop", 1.0, 0),
        ];
        for index in 0..count {
            let mut lamp = lamp(Kind::Point, masks(index));
            lamp.id = format!("lamp-{index}");
            lamp.components[0].id = format!("light-{index}");
            if let Component::Light { intensity, .. } = &mut lamp.components[0].kind {
                *intensity = 1.5;
            }
            nodes.push(lamp);
        }
        shoot(&harness, SURFACE, nodes)
    };
    let all = shot(&|_| ALL, HERO);
    let plain = shot(&|_| ALL, 0);
    assert!(all.image == plain.image, "layers alone change no pixel");
    let first = shot(&|index| if index < 4 { NOT_HERO } else { ALL }, HERO);
    let last = shot(&|index| if index < 4 { ALL } else { NOT_HERO }, HERO);
    let none = shot(&|_| NOT_HERO, HERO);
    let read = |shot: &Shot| [hero, prop].map(|at| shot.brightness(at));
    let [a, f, l, n] = [&all, &first, &last, &none].map(read);
    eprintln!(
        "GPU probe: Affects Layers over {count} lights [hero, prop]: all {a:?}, \
         first four leave Hero out {f:?}, the rest leave it out {l:?}, none reach it {n:?}"
    );
    assert_eq!(f[0], l[0], "half the light either way");
    assert!(a[0] - f[0] >= 30 && f[0] - n[0] >= 30, "{a:?} {f:?} {n:?}");
    assert!(f[1] >= a[1] && l[1] >= a[1] && n[1] >= a[1]);
}
