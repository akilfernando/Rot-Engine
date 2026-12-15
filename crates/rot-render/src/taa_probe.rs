//! Temporal anti-aliasing through the Game entry point and the composite:
//! the first frame, the still average against 4x MSAA, the hold, a cut, a
//! slow pan, the Scene view, the pass order and what is allocated.
use super::{particle_probe::Harness, *};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    AntiAliasing, DepthOfFieldSettings, DisplayProfile, Lighting, OpaqueMaterial, PostProcess,
    SceneDrawFrame,
};
use std::sync::atomic::{AtomicUsize, Ordering};

const SIZE: [u32; 2] = [320, 180];
const TICK: f32 = 1.0 / 60.0;

/// A thin tilted bar and a hairline, lit, in front of a dark wall.
fn scene(anti_aliasing: AntiAliasing) -> Scene {
    let mut scene = Scene::empty("temporal-aa");
    scene.lighting = Lighting::Authored {
        ambient: rot_scene::Ambient {
            color: [1.0; 3],
            intensity: 0.3,
        },
        lights: BTreeMap::new(),
    };
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = Some(PostProcess {
        anti_aliasing,
        ..Default::default()
    });
    scene.materials.insert(
        "line".into(),
        OpaqueMaterial {
            tint: [1.0; 3],
            emission_color: [1.0; 3],
            emission_intensity: 1.5,
            ..Default::default()
        },
    );
    scene.materials.insert(
        "wall".into(),
        OpaqueMaterial {
            tint: [0.05; 3],
            ..Default::default()
        },
    );
    // About 31 pixels a metre at the bar: the bar is just over a pixel
    // wide and the hairline under half of one.
    let mut bar = Object::cube("bar", None);
    bar.transform.translation = [0.0, 0.0, -5.0];
    bar.transform.rotation = [0.0, 0.0, 0.2];
    bar.transform.scale = [0.04, 8.0, 0.04];
    bar.material = Some("line".into());
    scene.objects.push(bar);
    let mut hairline = Object::cube("hairline", None);
    hairline.transform.translation = [0.0, -1.0, -5.0];
    hairline.transform.rotation = [0.0, 0.0, 0.03];
    hairline.transform.scale = [8.0, 0.015, 0.015];
    hairline.material = Some("line".into());
    scene.objects.push(hairline);
    let mut wall = Object::cube("wall", None);
    wall.transform.translation = [0.0, 0.0, -12.0];
    wall.transform.scale = [80.0, 40.0, 0.2];
    wall.material = Some("wall".into());
    scene.objects.push(wall);
    scene
}

/// The game camera at the origin, turned `yaw` degrees to the left.
fn pose(yaw: f32) -> TransformCameraPose {
    let yaw = yaw.to_radians();
    TransformCameraPose {
        eye: [0.0, 0.0, 0.0],
        forward: [-yaw.sin(), 0.0, -yaw.cos()],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 60.0,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

#[derive(Clone)]
struct Shot {
    key: ViewKey,
    /// Seconds of Play.
    time: f32,
    /// Degrees turned left.
    yaw: f32,
    /// The camera the view draws, by component ID.
    camera: Option<&'static str>,
    debugger: Option<frame_debugger::Request>,
}

fn game(time: f32, yaw: f32) -> Shot {
    Shot {
        key: ViewKey::Game,
        time,
        yaw,
        camera: None,
        debugger: None,
    }
}

struct Probe {
    harness: Harness,
    repaints: Arc<AtomicUsize>,
}

impl Probe {
    fn new() -> Self {
        let harness = Harness::new(SIZE, 4);
        let repaints = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&repaints);
        harness.context.set_repaint_observer(move |_| {
            observed.fetch_add(1, Ordering::Relaxed);
        });
        Self { harness, repaints }
    }

    /// Draw one view of `scene` once, as the editor's Game and Scene views
    /// do, and return its pixels and the repaints it asked for.
    fn draw(&self, scene: &Scene, shot: Shot) -> (Vec<u8>, usize) {
        let mut frame = SceneDrawFrame::new(scene.clone(), None);
        frame.set_shader_time(shot.time);
        maintain_assets(&self.harness.render, &self.harness.context).unwrap();
        let before = self.repaints.load(Ordering::Relaxed);
        let mut receipt = FrameReceipt::default();
        let pixels = self.harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let game = shot.key == ViewKey::Game;
                let mut navigation = NavigationOptions {
                    view_key: shot.key,
                    show_controls: false,
                    player_view: game,
                    lens_effects: game,
                    // As the hosts set it: the Game view keeps a history.
                    temporal_aa: game,
                    camera: (!game).then_some(CameraState {
                        target: [0.0, 0.0, -5.0],
                        yaw: shot.yaw.to_radians(),
                        pitch: 0.0,
                        distance: 5.0,
                        orthographic: false,
                    }),
                    frame_debugger: shot.debugger.clone(),
                    ..Default::default()
                };
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                surface.set_transform_camera(Some(pose(shot.yaw)));
                surface.set_view_camera(shot.camera);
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
        // One draw is one step of the history: every draw here must paint.
        assert!(receipt.is_fresh_painted(), "the view did not paint");
        (pixels, self.repaints.load(Ordering::Relaxed) - before)
    }

    fn image(&self, scene: &Scene, shot: Shot) -> Vec<u8> {
        self.draw(scene, shot).0
    }

    fn metrics(&self, key: ViewKey) -> Metrics {
        view_metrics(&self.harness.render, key)
            .unwrap()
            .lock()
            .unwrap()
            .clone()
    }

    /// Whether the view holds TAA history images.
    fn allocated(&self, key: ViewKey) -> bool {
        let renderer = self.harness.render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        resources.views[key.index()]
            .as_ref()
            .is_some_and(|view| view.post.taa_allocated())
    }
}

fn luma(pixels: &[u8], x: u32, y: u32) -> f32 {
    let at = ((y * SIZE[0] + x) * 4) as usize;
    0.2126 * f32::from(pixels[at])
        + 0.7152 * f32::from(pixels[at + 1])
        + 0.0722 * f32::from(pixels[at + 2])
}

/// The mean difference in luma, 0 to 255, over the whole image.
fn error(a: &[u8], b: &[u8]) -> f32 {
    let mut total = 0.0;
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            total += (luma(a, x, y) - luma(b, x, y)).abs();
        }
    }
    total / (SIZE[0] * SIZE[1]) as f32
}

/// How many pixels of the middle row the bar lights.
fn bar_width(pixels: &[u8]) -> u32 {
    let y = SIZE[1] / 2;
    (0..SIZE[0]).filter(|&x| luma(pixels, x, y) > 60.0).count() as u32
}

/// Write the image as a PPM when `ROT_TAA_DUMP` names a folder.
fn dump(name: &str, pixels: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_TAA_DUMP") else {
        return;
    };
    let mut bytes = format!("P6\n{} {}\n255\n", SIZE[0], SIZE[1]).into_bytes();
    bytes.extend(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]),
    );
    std::fs::write(
        std::path::Path::new(&folder).join(format!("{name}.ppm")),
        bytes,
    )
    .unwrap();
}

/// What culling and occlusion decided for the last Game draw.
fn visibility(metrics: &Metrics) -> [usize; 4] {
    [
        metrics.culled_objects,
        metrics.occlusion_candidates,
        metrics.occlusion_culled,
        metrics.color_submitted_instances,
    ]
}

#[test]
#[ignore = "offscreen Vulkan temporal anti-aliasing through the Game view"]
fn taa_gpu_probe() {
    let probe = Probe::new();
    let taa = scene(AntiAliasing::Taa);
    let (off, fxaa, msaa) = (
        scene(AntiAliasing::Off),
        scene(AntiAliasing::Fxaa),
        scene(AntiAliasing::Msaa4x),
    );

    // Nothing is allocated while TAA is not chosen.
    let reference = probe.image(&msaa, game(1.0, 0.0));
    assert_eq!(probe.metrics(ViewKey::Game).sample_count, 4, "4x MSAA");
    dump("msaa4x", &reference);
    let fxaa_image = probe.image(&fxaa, game(1.0, 0.0));
    let (aliased, off_repaints) = probe.draw(&off, game(1.0, 0.0));
    let off_visibility = visibility(&probe.metrics(ViewKey::Game));
    dump("off", &aliased);
    assert!(!probe.allocated(ViewKey::Game));
    assert_ne!(aliased, reference);

    // The first frame equals TAA off.
    let (first, first_repaints) = probe.draw(&taa, game(1.0, 0.0));
    assert_eq!(probe.metrics(ViewKey::Game).sample_count, 1, "one sample");
    assert!(probe.allocated(ViewKey::Game));
    assert!(
        first == aliased,
        "the first frame is not the image without AA"
    );
    assert!(
        first_repaints > off_repaints,
        "the first frame asks for more"
    );

    // Seven more still draws, each moved by its offset; the culling and
    // occlusion results stay those of the camera without it.
    let mut settled = first;
    for draw in 2..=post_taa::STILL_DRAWS {
        let (image, repaints) = probe.draw(&taa, game(1.0, 0.0));
        assert_eq!(
            visibility(&probe.metrics(ViewKey::Game)),
            off_visibility,
            "draw {draw}: culling followed the offset"
        );
        if draw < post_taa::STILL_DRAWS {
            assert!(repaints > off_repaints, "draw {draw} asks for the next");
        } else {
            assert_eq!(repaints, off_repaints, "the eighth draw settles");
        }
        settled = image;
    }
    dump("taa-settled", &settled);
    let (taa_error, off_error) = (error(&settled, &reference), error(&aliased, &reference));
    eprintln!(
        "error against 4x MSAA: TAA {taa_error:.4}, off {off_error:.4}, FXAA {:.4}",
        error(&fxaa_image, &reference)
    );
    assert!(
        taa_error < 0.5 * off_error,
        "TAA {taa_error} against off {off_error}"
    );

    // Draws 9 to 12 hold: identical, and they ask for nothing.
    for draw in 9..=12 {
        let (held, repaints) = probe.draw(&taa, game(1.0, 0.0));
        assert!(held == settled, "draw {draw} changed");
        assert_eq!(repaints, off_repaints, "draw {draw} asked for a repaint");
    }

    // A camera cut starts again from the first-frame image.
    let cut = probe.image(
        &taa,
        Shot {
            camera: Some("other-camera"),
            ..game(1.0, 0.0)
        },
    );
    assert!(cut == aliased, "a cut is not the first-frame image");

    // The pass sits before depth of field, after the scene.
    let mut focused = taa.clone();
    focused.post_process.as_mut().unwrap().depth_of_field = DepthOfFieldSettings {
        enabled: true,
        focus_distance: 5.0,
        ..Default::default()
    };
    let request = frame_debugger::Request::default();
    probe.image(
        &focused,
        Shot {
            debugger: Some(request.clone()),
            ..game(1.0, 0.0)
        },
    );
    let capture = request
        .take()
        .expect("the capture finished")
        .expect("the capture succeeded");
    let passes: Vec<_> = capture.events.iter().map(|event| event.pass).collect();
    let at = |pass| passes.iter().position(|p| *p == pass);
    let temporal = at(frame_debugger::Pass::TemporalAa).expect("a Temporal AA pass");
    assert!(at(frame_debugger::Pass::Color).unwrap() < temporal);
    assert!(temporal < at(frame_debugger::Pass::DofPrefilter).expect("depth of field"));

    // A slow pan, a fifth of a pixel a tick: the bar keeps its width
    // within 2 pixels of the same frame without AA.
    let steps = 40;
    let turn = |step: u32| step as f32 * 0.07;
    let checked = [10, 20, 30, 40];
    let widths: Vec<u32> = checked
        .iter()
        .map(|&step| bar_width(&probe.image(&off, game(2.0, turn(step)))))
        .collect();
    let msaa_widths: Vec<u32> = checked
        .iter()
        .map(|&step| bar_width(&probe.image(&msaa, game(2.0, turn(step)))))
        .collect();
    let mut panned = Vec::new();
    for step in 0..=steps {
        let image = probe.image(&taa, game(2.0 + step as f32 * TICK, turn(step)));
        if checked.contains(&step) {
            panned.push(bar_width(&image));
            if step == steps {
                dump("taa-panned", &image);
            }
        }
    }
    eprintln!("bar width without AA {widths:?}, 4x MSAA {msaa_widths:?}, TAA {panned:?}");
    for (without, with) in widths.iter().zip(&panned) {
        assert!(
            without.abs_diff(*with) <= 2,
            "panning: {without} pixels without AA, {with} with TAA"
        );
    }

    // The Scene view draws FXAA in its place and keeps no history.
    let scene_view = Shot {
        key: ViewKey::Scene,
        ..game(1.0, 0.0)
    };
    let scene_fxaa = probe.image(&fxaa, scene_view.clone());
    let scene_taa = probe.image(&taa, scene_view.clone());
    assert!(scene_taa == scene_fxaa, "the Scene view is not FXAA");
    assert!(probe.image(&taa, scene_view) == scene_fxaa);
    assert!(!probe.allocated(ViewKey::Scene));

    // Choosing another mode drops the history.
    assert!(probe.allocated(ViewKey::Game));
    probe.image(&fxaa, game(3.0, 0.0));
    assert!(!probe.allocated(ViewKey::Game));
}

/// GPU time of one TAA step at 1920x1080, from a timestamp before it to one
/// after it, both written by empty marker passes.
fn timed_step(
    harness: &Harness,
    taa: &mut post_taa::Taa,
    shared: &post_taa::TaaShared,
    sampler: &wgpu::Sampler,
    targets: (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView),
    velocity: crate::post_velocity::Vectors<'_>,
    plan: post_taa::Plan,
) -> f64 {
    let (device, queue) = (&harness.render.device, &harness.render.queue);
    let (color, depth, marker) = targets;
    let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("TAA timestamps"),
        ty: wgpu::QueryType::Timestamp,
        count: 2,
    });
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("TAA timestamps"),
            size: 16,
            usage,
            mapped_at_creation: false,
        })
    };
    let resolve = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    let mut encoder = device.create_command_encoder(&Default::default());
    let mark = |encoder: &mut wgpu::CommandEncoder, start: bool| {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("TAA timing marker"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: marker,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            timestamp_writes: Some(wgpu::RenderPassTimestampWrites {
                query_set: &queries,
                beginning_of_pass_write_index: start.then_some(0),
                end_of_pass_write_index: (!start).then_some(1),
            }),
            ..Default::default()
        });
    };
    mark(&mut encoder, true);
    taa.run(
        device,
        queue,
        &mut encoder,
        post_taa::TaaInput {
            shared,
            sampler,
            plan,
            size: [1920, 1080],
            color,
            depth,
            velocity,
        },
        None,
        &mut crate::profiler::PassTimer::off(),
    );
    mark(&mut encoder, false);
    encoder.resolve_query_set(&queries, 0..2, &resolve, 0);
    encoder.copy_buffer_to_buffer(&resolve, 0, &read, 0, Some(16));
    queue.submit([encoder.finish()]);
    let slice = read.slice(..);
    let (send, recv) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        send.send(result).unwrap()
    });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    recv.recv().unwrap().unwrap();
    let values: Vec<u64> = bytemuck::cast_slice(&slice.get_mapped_range().unwrap()).to_vec();
    read.unmap();
    (values[1] - values[0]) as f64 * f64::from(queue.get_timestamp_period()) / 1000.0
}

#[test]
#[ignore = "release benchmark: the TAA pass at 1920x1080, offscreen Vulkan timestamps"]
fn bench_taa_pass() {
    const WARMUP: usize = 10;
    const SAMPLES: usize = 60;
    let harness = Harness::new([64, 64], 1);
    let device = &harness.render.device;
    assert!(
        device.features().contains(wgpu::Features::TIMESTAMP_QUERY),
        "the adapter has no timestamps"
    );
    let texture = |format, usage, size: [u32; 2]| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("TAA bench"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    let color = texture(
        HDR_COLOR,
        usage | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        [1920, 1080],
    );
    let depth = texture(wgpu::TextureFormat::Depth32Float, usage, [1920, 1080]);
    let marker = texture(HDR_COLOR, usage, [1, 1]);
    // Every pixel holds a moving draw's vector: the most the resolve reads.
    let velocity = texture(crate::post_velocity::FORMAT, usage, [1920, 1080]);
    {
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("TAA bench velocity"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &velocity,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.004,
                        g: 0.0,
                        b: 0.0,
                        a: 0.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        harness.render.queue.submit([encoder.finish()]);
    }
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let shared = post_taa::TaaShared::new(device);
    let mut taa = post_taa::Taa::default();
    let turn = Mat4::from_rotation_y(0.002);
    let adapter = harness.render.adapter.get_info();
    for (name, step, set) in [
        ("moving", post_taa::Step::Moving { reproject: turn }, false),
        (
            "moving object",
            post_taa::Step::Moving {
                reproject: Mat4::IDENTITY,
            },
            true,
        ),
        ("still", post_taa::Step::Still { weight: 0.25 }, false),
        ("held", post_taa::Step::Hold, false),
    ] {
        let plan = post_taa::Plan {
            step,
            jitter: glam::Vec2::ZERO,
            repaint: false,
        };
        let mut times: Vec<f64> = (0..WARMUP + SAMPLES)
            .map(|_| {
                timed_step(
                    &harness,
                    &mut taa,
                    &shared,
                    &sampler,
                    (&color, &depth, &marker),
                    crate::post_velocity::Vectors {
                        view: &velocity,
                        set,
                    },
                    plan,
                )
            })
            .skip(WARMUP)
            .collect();
        times.sort_by(f64::total_cmp);
        eprintln!(
            "{:?} {} ({}) · TAA {name} at 1920×1080 · {SAMPLES} samples after {WARMUP} \
             warm-up · p50 {:.3} ms, p95 {:.3} ms",
            adapter.backend,
            adapter.name,
            adapter.driver_info,
            times[SAMPLES / 2] / 1000.0,
            times[SAMPLES * 95 / 100] / 1000.0,
        );
    }
}
