//! Lens flares through the Game entry point: how much of the source shows,
//! the fade over game time, the edge of the view, two sources, both sample
//! counts, both cameras, a lower Render Scale, and what they cost.
//!
//! Each flare here is one ghost, thrown to the other side of the middle of
//! the view from its source, where nothing but the black background is. Its
//! brightness is how much of the source the view saw.
use super::*;
use crate::particle_probe::Harness;
use crate::shadow_controls_probe::{at, node, renderer, scene};
use crate::*;
use rot_scene::component_scene::{
    CameraClip, Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
    TransformCameraPose, TransformProjection,
};
use rot_scene::lens_flare::{FlareElement, FlarePreset};
use rot_scene::{CastShadows, LightKind, OpaqueMaterial, Transform};

const SIZE: [u32; 2] = [320, 180];
const TICK: f32 = 1.0 / 60.0;
/// The source: a metre right of the view's middle line, five away.
const LAMP: [f32; 3] = [1.0, 0.0, -5.0];

/// One flat ghost of `color` opposite its source.
fn ghost(color: [f32; 3]) -> LensFlare {
    LensFlare {
        source_radius: 0.2,
        elements: vec![FlareElement {
            position: 2.0,
            size: 0.1,
            color,
            brightness: 0.5,
            softness: 0.0,
            ..Default::default()
        }],
        ..FlarePreset::Lamp.flare()
    }
}

fn flare(id: &str, translation: [f32; 3], flare: LensFlare) -> ObjectNode {
    node(
        id,
        at(translation, [1.0; 3]),
        vec![ComponentInstance {
            id: format!("{id}-flare"),
            enabled: true,
            kind: Component::LensFlare(flare),
        }],
    )
}

/// A black unlit wall between x `from` and `to`, three metres away.
fn wall(from: f32, to: f32) -> ObjectNode {
    let mut wall = renderer("wall-mesh", Geometry::Cube, [1.0; 4], CastShadows::Off);
    if let Component::MeshRenderer { material, .. } = &mut wall.kind {
        *material = Some("black".into());
    }
    node(
        "wall",
        at([(from + to) / 2.0, 0.0, -3.0], [to - from, 4.0, 0.1]),
        vec![wall],
    )
}

fn level(objects: Vec<ObjectNode>) -> ComponentScene {
    let mut scene = scene(objects);
    scene.background = Some(rot_scene::BackgroundColor::new([0.0; 3]).unwrap());
    scene.materials.insert(
        "black".into(),
        OpaqueMaterial {
            response: rot_scene::MaterialResponse::Unlit,
            tint: [0.0; 3],
            ..Default::default()
        },
    );
    scene
}

fn pose(projection: TransformProjection) -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0; 3],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection,
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

const PERSPECTIVE: TransformProjection = TransformProjection::Perspective {
    vertical_fov_degrees: 60.0,
};

struct Shot {
    time: f32,
    projection: TransformProjection,
    render_scale: f64,
    receipt: Option<profiler::Receipt>,
}

fn shot(time: f32) -> Shot {
    Shot {
        time,
        projection: PERSPECTIVE,
        render_scale: 1.0,
        receipt: None,
    }
}

/// Draw the Game view until it paints, and return its pixels.
fn draw(harness: &Harness, scene: &ComponentScene, shot: &Shot) -> Vec<u8> {
    let mut frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
    frame.set_shader_time(shot.time);
    for _ in 0..200 {
        maintain_assets(&harness.render, &harness.context).unwrap();
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(shot.receipt.is_none(), |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    profiler: shot.receipt.clone(),
                    ..Default::default()
                };
                if shot.render_scale != 1.0 {
                    navigation.quality = rot_scene::quality::ResolvedQuality {
                        render_scale: rot_scene::quality::RenderScale::new(shot.render_scale)
                            .unwrap(),
                        ..navigation.quality
                    };
                }
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                surface.set_transform_camera(Some(pose(shot.projection)));
                receipt = render_viewport_draw_frame(
                    ui,
                    &frame,
                    &[],
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &mut navigation,
                    surface,
                )
                .receipt;
            });
        });
        let waited = harness
            .render
            .renderer
            .write()
            .callback_resources
            .get_mut::<Resources>()
            .is_some_and(|resources| resources.surface_banks.finish_pending());
        if receipt.is_fresh_painted() && !waited {
            return pixels;
        }
    }
    panic!("the Game view never painted a fresh scene image");
}

/// The colour where a source at `position` throws its ghost, as light: 0 to
/// 1 a channel.
fn ghost_of(pixels: &[u8], position: [f32; 3], projection: TransformProjection) -> [f32; 3] {
    let half = match projection {
        TransformProjection::Orthographic { vertical_size } => vertical_size / 2.0,
        TransformProjection::Perspective { .. } => -position[2] * 30_f32.to_radians().tan(),
    };
    let aspect = SIZE[0] as f32 / SIZE[1] as f32;
    let x = (0.5 - 0.5 * position[0] / (half * aspect)) * SIZE[0] as f32;
    let y = (0.5 + 0.5 * position[1] / half) * SIZE[1] as f32;
    let index = 4 * (y as usize * SIZE[0] as usize + x as usize);
    [0, 1, 2].map(|channel| (f32::from(pixels[index + channel]) / 255.0).powf(2.2))
}

/// The red ghost's light next to a source that shows whole.
fn seen(harness: &Harness, objects: Vec<ObjectNode>, shot: &Shot) -> f32 {
    let lamp = || flare("lamp", LAMP, ghost([1.0, 0.0, 0.0]));
    let whole = Shot {
        time: shot.time + 50.0,
        projection: shot.projection,
        ..self::shot(0.0)
    };
    let whole = ghost_of(
        &draw(harness, &level(vec![lamp()]), &whole),
        LAMP,
        shot.projection,
    )[0];
    assert!(whole > 0.1, "an uncovered lamp throws its ghost: {whole}");
    let mut all = vec![lamp()];
    all.extend(objects);
    ghost_of(&draw(harness, &level(all), shot), LAMP, shot.projection)[0] / whole
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_flare_shows_as_much_as_its_source_does_gpu_probe() {
    let flat = TransformProjection::Orthographic { vertical_size: 4.0 };
    for (samples, projection, render_scale) in [
        (1, PERSPECTIVE, 1.0),
        (4, PERSPECTIVE, 1.0),
        (1, flat, 1.0),
        (4, PERSPECTIVE, 0.5),
    ] {
        let harness = Harness::new(SIZE, samples);
        let shot = Shot {
            projection,
            render_scale,
            ..shot(1.0)
        };
        // The wall is nearer than the lamp, so in perspective its edge at
        // 0.6 m is over the lamp's middle at 1 m.
        let middle = match projection {
            TransformProjection::Orthographic { .. } => 1.0,
            TransformProjection::Perspective { .. } => 0.6,
        };
        let covered = seen(&harness, vec![wall(middle - 0.3, middle + 0.3)], &shot);
        let half = seen(&harness, vec![wall(middle, middle + 0.4)], &shot);
        let beside = seen(&harness, vec![wall(middle + 0.3, middle + 0.6)], &shot);
        // A wall behind the lamp hides nothing.
        let mut back = wall(-9.0, 9.0);
        back.transform.translation[2] = -8.0;
        let behind = seen(&harness, vec![back], &shot);
        eprintln!(
            "GPU probe: {samples}x {projection:?} scale {render_scale}: covered {covered:.3}, half \
             {half:.3}, wall beside {beside:.3}, wall behind {behind:.3}"
        );
        assert!(covered < 0.01, "{covered}");
        assert!((0.3..0.7).contains(&half), "{half}");
        assert!((beside - 1.0).abs() < 0.03 && (behind - 1.0).abs() < 0.03);
    }
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_flare_fades_over_game_time_and_holds_while_paused_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let lamp = || flare("lamp", LAMP, ghost([1.0, 0.0, 0.0]));
    let open = level(vec![lamp()]);
    let shut = level(vec![lamp(), wall(0.3, 0.9)]);
    let at = |scene: &ComponentScene, time: f32| draw(&harness, scene, &shot(time));
    let light = |pixels: &[u8]| ghost_of(pixels, LAMP, PERSPECTIVE)[0];
    let whole = light(&at(&open, 1.0));
    let first = at(&shut, 1.0 + TICK);
    let paused = at(&shut, 1.0 + TICK);
    assert!(first == paused, "a redraw of the same moment is the same");
    let mut fade = vec![light(&first) / whole];
    for tick in 2..=30 {
        fade.push(light(&at(&shut, 1.0 + tick as f32 * TICK)) / whole);
    }
    let back = light(&at(&open, 1.0 + 31.0 * TICK)) / whole;
    let cut = light(&at(&open, 9.0)) / whole;
    let cut_shut = light(&at(&shut, 20.0)) / whole;
    eprintln!(
        "GPU probe: covered at tick 1: {:.3}, 5: {:.3}, 10: {:.3}, 30: {:.3}; uncovered: {back:.3} \
         after a tick, {cut:.3} after a cut; covered after a cut {cut_shut:.3}",
        fade[0], fade[4], fade[9], fade[29]
    );
    assert!((0.6..0.95).contains(&fade[0]), "{fade:?}");
    assert!(fade.windows(2).all(|pair| pair[1] <= pair[0] + 0.005));
    assert!(fade[29] < 0.01, "{fade:?}");
    assert!((0.02..0.4).contains(&back), "{back}");
    assert!((cut - 1.0).abs() < 0.02 && cut_shut < 0.01);
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn flares_fade_at_the_edge_and_two_sources_keep_apart_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let edge = 5.0 * 30_f32.to_radians().tan() * SIZE[0] as f32 / SIZE[1] as f32;
    let at_edge = |share: f32| {
        let place = [edge * share, 0.0, -5.0];
        let scene = level(vec![flare("lamp", place, ghost([1.0, 0.0, 0.0]))]);
        ghost_of(
            &draw(&harness, &scene, &shot(share)),
            [place[0] * 0.98, 0.0, -5.0],
            PERSPECTIVE,
        )[0]
    };
    let (inside, near, out) = (at_edge(0.8), at_edge(0.94), at_edge(1.02));
    // Red on the left is covered; green above is not.
    let above = [0.0, 1.5, -5.0];
    let two = level(vec![
        flare("lamp", LAMP, ghost([1.0, 0.0, 0.0])),
        flare("moon", above, ghost([0.0, 1.0, 0.0])),
        wall(0.3, 0.9),
    ]);
    let two = draw(&harness, &two, &shot(5.0));
    let red = ghost_of(&two, LAMP, PERSPECTIVE);
    let green = ghost_of(&two, above, PERSPECTIVE);
    eprintln!(
        "GPU probe: at 80% of the way to the edge {inside:.3}, 94% {near:.3}, outside {out:.3}; \
         covered red {red:?}, open green {green:?}"
    );
    assert!(inside > 0.1 && near < inside * 0.6 && out == 0.0);
    assert!(red.iter().all(|channel| *channel < 0.005), "{red:?}");
    assert!(green[1] > 0.1 && green[0] < green[1] / 2.0, "{green:?}");
}

/// A Directional light's flare shows against the open sky and is gone
/// behind anything, and a view whose flares are all out of it draws the very
/// pixels of a scene without one and makes nothing for them.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_sun_flare_needs_open_sky_and_no_flare_makes_nothing_gpu_probe() {
    let harness = Harness::new(SIZE, 4);
    let made = || {
        let mut renderer = harness.render.renderer.write();
        let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
        resources.flares.is_some()
    };
    let block = || {
        node(
            "block",
            at([0.0, 0.0, -50.0], [90.0, 90.0, 1.0]),
            vec![renderer(
                "block-mesh",
                Geometry::Cube,
                [0.4, 0.4, 0.4, 1.0],
                CastShadows::Off,
            )],
        )
    };
    let plain = draw(&harness, &level(vec![block()]), &shot(1.0));
    let away = flare("lamp", [0.0, 0.0, 5.0], ghost([1.0; 3]));
    let unseen = draw(&harness, &level(vec![block(), away]), &shot(1.0));
    assert!(plain == unseen, "a flare behind the camera changes nothing");
    assert!(!made(), "and nothing is made for it");
    let sun = || {
        let mut sun = flare("sun", [0.0; 3], ghost([1.0; 3]));
        // Its light comes from ten degrees to the right of straight ahead.
        sun.transform = Transform {
            rotation: [0.0, 170_f32.to_radians(), 0.0],
            ..Transform::default()
        };
        sun.components.push(ComponentInstance {
            id: "sun-light".into(),
            enabled: true,
            kind: Component::Light {
                color: [1.0, 0.5, 0.5],
                intensity: 1.0,
                kind: LightKind::Directional {
                    shadow: Default::default(),
                },
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        });
        sun
    };
    // The same way, one metre off.
    let toward = [10_f32.to_radians().tan(), 0.0, -1.0];
    let open = ghost_of(
        &draw(&harness, &level(vec![sun()]), &shot(1.0)),
        toward,
        PERSPECTIVE,
    );
    let hidden = level(vec![sun(), wall(0.3, 0.8)]);
    let hidden = ghost_of(&draw(&harness, &hidden, &shot(5.0)), toward, PERSPECTIVE);
    eprintln!("GPU probe: sun over open sky {open:?}, behind a wall {hidden:?}");
    assert!(made());
    assert!(
        open[0] > 0.1 && open[1] < open[0],
        "the light's colour: {open:?}"
    );
    assert!(hidden.iter().all(|channel| *channel < 0.005), "{hidden:?}");
}

/// GPU time of the flares and the whole frame at 1080p, and the frame's time
/// on the CPU, with none, 1 and 8 flares of the Sun preset in view.
#[ignore = "benchmark: lens flares at 1920x1080 on a GPU"]
#[test]
fn lens_flare_cost_timing() {
    let harness = Harness::new([1920, 1080], 1);
    let info = harness.render.adapter.get_info();
    eprintln!(
        "{:?} {} ({}), 1920x1080, 1x; load {}",
        info.backend,
        info.name,
        info.driver_info,
        std::fs::read_to_string("/proc/loadavg")
            .unwrap_or_default()
            .trim()
    );
    let median = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
    };
    for count in [0, 1, 8, 32] {
        let mut objects = vec![wall(-4.0, -1.0)];
        for index in 0..count {
            let turn = index as f32 * 0.8;
            objects.push(flare(
                &format!("lamp-{index:02}"),
                [turn.cos(), turn.sin(), -5.0],
                FlarePreset::Sun.flare(),
            ));
        }
        let scene = level(objects);
        let (mut flares, mut span, mut wall) = (Vec::new(), Vec::new(), Vec::new());
        for step in 0..80 {
            let receipt = profiler::Receipt::default();
            let start = Instant::now();
            draw(
                &harness,
                &scene,
                &Shot {
                    receipt: Some(receipt.clone()),
                    ..shot(1.0 + step as f32 * TICK)
                },
            );
            harness
                .render
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            if step < 20 {
                continue;
            }
            wall.push(start.elapsed().as_secs_f64() * 1e6);
            let passes = receipt.sample().passes;
            flares.extend(passes.get(profiler::GpuPass::Flares));
            span.extend(passes.span_us);
        }
        eprintln!(
            "{count:>3} flares: flare passes {:.1} us, all passes {:.1} us, frame to idle {:.1} us",
            median(flares),
            median(span),
            median(wall)
        );
    }
}
