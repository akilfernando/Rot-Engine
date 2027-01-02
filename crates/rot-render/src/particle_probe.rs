//! Offscreen checks through the runtime viewport, shared scene pass and composite.
use super::*;
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    particles::{
        DrawLook, DrawParticle, DrawParticleSystem, DrawTrailPoint, ParticleBlend, ParticleFrame,
    },
    BackgroundColor, SceneDrawFrame,
};
use std::time::Duration;

pub(super) struct Harness {
    pub render: egui_wgpu::RenderState,
    pub metrics: MetricsHandle,
    pub context: egui::Context,
    pub size: [u32; 2],
    /// Drop the next frame's commands once they are encoded, as egui-wgpu
    /// does when the window has no image to show it in.
    pub drop_next: std::cell::Cell<bool>,
    target: wgpu::Texture,
    view: wgpu::TextureView,
}

impl Harness {
    pub fn new(size: [u32; 2], requested_samples: u32) -> Self {
        Self::with_format(size, requested_samples, COLOR)
    }

    /// [`Self::new`] with the window's format: a real one blends Game UI in
    /// gamma space, in `Rgba8Unorm` or `Bgra8Unorm`.
    pub fn with_format(
        size: [u32; 2],
        requested_samples: u32,
        output: wgpu::TextureFormat,
    ) -> Self {
        let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
        configure_setup(&mut setup);
        let instance = wgpu::Instance::new(setup.instance_descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
                .unwrap();
        let mut renderer = egui_wgpu::Renderer::new(&device, output, Default::default());
        let samples = supported_samples(&adapter, &device, requested_samples);
        let mut resources = Resources::new(&device, &queue, output, samples);
        if let Some(samples) = supported_hdr_sample_counts(&adapter, &device, requested_samples) {
            resources.enable_hdr_counts(&device, samples);
        }
        let metrics = Arc::clone(&resources.primary().metrics);
        renderer.callback_resources.insert(resources);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Particle probe composite"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: output,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        Self {
            render: egui_wgpu::RenderState {
                adapter,
                available_adapters: Vec::new(),
                instance,
                device,
                queue,
                target_format: output,
                renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
            },
            metrics,
            context: egui::Context::default(),
            size,
            drop_next: Default::default(),
            target,
            view,
        }
    }

    /// Install the renderer again, as an editor does after a reset.
    pub(super) fn reinstall(&self) {
        let egui_wgpu::RenderState {
            adapter,
            device,
            queue,
            target_format,
            ..
        } = &self.render;
        let mut resources = Resources::new(device, queue, *target_format, 1);
        if let Some(samples) = supported_hdr_sample_counts(adapter, device, 1) {
            resources.enable_hdr_counts(device, samples);
        }
        let mut renderer = self.render.renderer.write();
        renderer.callback_resources.insert(resources);
    }

    pub(super) fn draw(
        &self,
        frame: &SceneDrawFrame,
        textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
        read_pixels: bool,
    ) -> Vec<u8> {
        let shading = if frame.scene().objects.is_empty() {
            ShadingMode::Lit
        } else {
            ShadingMode::Unlit
        };
        let camera = TransformCameraPose {
            eye: [0.0, 0.0, 5.0],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
            projection: TransformProjection::Orthographic { vertical_size: 3.0 },
            aspect_ratio: None,
            clip: Some(CameraClip {
                near: 0.1,
                far: Some(100.0),
            }),
        };
        self.draw_from(frame, textures, read_pixels, shading, camera)
    }

    /// [`Self::draw`] with its own shading and camera.
    pub(super) fn draw_from(
        &self,
        frame: &SceneDrawFrame,
        textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
        read_pixels: bool,
        shading_mode: ShadingMode,
        camera: TransformCameraPose,
    ) -> Vec<u8> {
        maintain_assets(&self.render, &self.context).unwrap();
        let mut navigation = NavigationOptions {
            show_controls: false,
            player_view: true,
            shading_mode,
            ..Default::default()
        };
        self.composite(read_pixels, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                surface.allow_solid_sdr();
                surface.set_transform_camera(Some(camera));
                render_viewport_draw_frame(
                    ui,
                    frame,
                    &[],
                    &BTreeMap::new(),
                    textures,
                    &mut navigation,
                    surface,
                );
            });
        })
    }

    pub fn composite(&self, read_pixels: bool, mut draw: impl FnMut(&mut egui::Ui)) -> Vec<u8> {
        let Self {
            render,
            context,
            size,
            ..
        } = self;
        let device = &render.device;
        let queue = &render.queue;
        let rect =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            &mut draw,
        );
        let jobs = context.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: *size,
            pixels_per_point: output.pixels_per_point,
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut renderer = render.renderer.write();
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                renderer.update_texture(device, queue, *id, delta);
            }
        }
        let extra = renderer.update_buffers(device, queue, &mut encoder, &jobs, &screen);
        if self.drop_next.take() {
            output.textures_delta.clear();
            queue.submit([]);
            return Vec::new();
        }
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Particle probe composite"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        for id in &output.textures_delta.free {
            renderer.free_texture(id);
        }
        output.textures_delta.clear();
        drop(renderer);

        let row_bytes = size[0] * 4;
        let padded = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let read = read_pixels.then(|| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Particle probe pixels"),
                size: u64::from(padded) * u64::from(size[1]),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                self.target.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded),
                        rows_per_image: Some(size[1]),
                    },
                },
                extent(*size),
            );
            buffer
        });
        let submission = queue.submit(extra.into_iter().chain([encoder.finish()]));
        let receiver = read.as_ref().map(|buffer| {
            let (send, recv) = std::sync::mpsc::channel();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    send.send(result).unwrap()
                });
            recv
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(15)),
            })
            .unwrap();
        let (Some(buffer), Some(receiver)) = (read, receiver) else {
            return Vec::new();
        };
        receiver.recv().unwrap().unwrap();
        let mapped = buffer.slice(..).get_mapped_range().unwrap();
        mapped
            .chunks_exact(padded as usize)
            .flat_map(|row| row[..row_bytes as usize].iter().copied())
            .collect()
    }

    pub(super) fn pixel(&self, image: &[u8], x: f32, y: f32) -> [i32; 3] {
        let [width, height] = self.size;
        let x = (width as f32 * 0.5 + height as f32 * x / 3.0) as usize;
        let y = (height as f32 * (0.5 - y / 3.0)) as usize;
        let index = (y * width as usize + x) * 4;
        std::array::from_fn(|channel| i32::from(image[index + channel]))
    }
}

pub(super) fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn single(
    frame: &mut ParticleFrame,
    position: [f32; 3],
    color: [f32; 4],
    blend: ParticleBlend,
    texture: Option<&str>,
) {
    frame.systems.push(DrawParticleSystem {
        owner_id: None,
        start: frame.particles.len(),
        count: 1,
        center: position,
        texture: texture.map(Arc::from),
        blend,
        ..Default::default()
    });
    frame.particles.push(DrawParticle {
        position,
        size: 0.72,
        color,
    });
}

fn billboard_scene(hdr: bool) -> Scene {
    let mut scene = Scene::empty("particle-probe");
    scene.background = Some(BackgroundColor::new([0.0, 0.25, 0.0]).unwrap());
    if hdr {
        scene.display = rot_scene::DisplayProfile::SurfaceHdr {
            exposure_stops: 0.0,
        };
        scene.post_process = Some(rot_scene::PostProcess {
            anti_aliasing: rot_scene::AntiAliasing::Msaa4x,
            ..Default::default()
        });
    }
    scene.materials.insert(
        "glass".into(),
        rot_scene::OpaqueMaterial {
            alpha_mode: rot_scene::AlphaMode::Blend,
            opacity: 0.5,
            ..Default::default()
        },
    );
    for (id, z) in [("far", -1.0), ("near", 1.0)] {
        let mut mesh = Object::cube(id, None);
        mesh.transform.translation = [0.0, 0.65, z];
        mesh.transform.scale = [0.7, 0.7, 0.12];
        mesh.color = [0.0, 1.0, 0.0, 1.0];
        mesh.material = Some("glass".into());
        scene.objects.push(mesh);
    }
    let mut cover = Object::cube("cover", None);
    cover.transform.translation = [0.0, -0.65, 1.4];
    cover.transform.scale = [0.7, 0.7, 0.12];
    cover.color = [0.0, 0.0, 1.0, 1.0];
    scene.objects.push(cover);
    scene
}

fn comparison_particles(z: f32, occluded: bool) -> Arc<ParticleFrame> {
    let mut frame = ParticleFrame::default();
    let red = [1.0, 0.0, 0.0, 0.5];
    single(
        &mut frame,
        [-1.25, 0.65, 0.0],
        red,
        ParticleBlend::Alpha,
        None,
    );
    single(
        &mut frame,
        [1.25, 0.65, 0.0],
        red,
        ParticleBlend::Additive,
        None,
    );
    single(&mut frame, [0.0, 0.65, z], red, ParticleBlend::Alpha, None);
    if occluded {
        single(
            &mut frame,
            [0.0, -0.65, 0.0],
            [1.0, 0.0, 1.0, 1.0],
            ParticleBlend::Additive,
            None,
        );
    }
    single(
        &mut frame,
        [1.25, -0.65, 0.0],
        [1.0; 4],
        ParticleBlend::Alpha,
        Some("cyan"),
    );
    Arc::new(frame)
}

#[test]
#[ignore = "offscreen Vulkan billboard and transparent ordering readback"]
fn particle_billboard_probe() {
    let texture = Arc::new(rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 1,
        height: 1,
        mips: vec![rot_assets::TextureMip {
            width: 1,
            height: 1,
            bytes: vec![0, 255, 255, 128],
        }],
    });
    let textures = [("cyan".into(), texture)].into();
    for (samples, hdr) in [(1, false), (4, true)] {
        let harness = Harness::new([256, 192], samples);
        let mut frame = SceneDrawFrame::new(billboard_scene(hdr), None);
        frame.set_particles(Some(comparison_particles(0.0, true)));
        let mixed = harness.draw(&frame, &textures, true);
        assert_eq!(
            harness.metrics.lock().unwrap().draw_calls,
            8,
            "opaque mesh, two separated blended meshes, and five particle systems"
        );
        let alpha = harness.pixel(&mixed, -1.25, 0.65);
        let additive = harness.pixel(&mixed, 1.25, 0.65);
        let interleaved = harness.pixel(&mixed, 0.0, 0.65);
        let cyan = harness.pixel(&mixed, 1.25, -0.65);
        assert!(
            alpha[0] > 80 && additive[0] > 80 && additive[1] - alpha[1] > 15,
            "alpha {alpha:?}, additive {additive:?}"
        );
        assert!(
            cyan[0] < 12 && cyan[2] > 80 && cyan[1] > cyan[2],
            "cyan asset and alpha {cyan:?}"
        );

        frame.set_particles(Some(comparison_particles(-1.8, false)));
        let behind = harness.draw(&frame, &textures, true);
        frame.set_particles(Some(comparison_particles(1.8, false)));
        let front = harness.draw(&frame, &textures, true);
        let red_behind = harness.pixel(&behind, 0.0, 0.65)[0];
        let red_front = harness.pixel(&front, 0.0, 0.65)[0];
        eprintln!(
            "{samples}x: alpha {alpha:?} additive {additive:?} interleaved {interleaved:?} \
             cyan {cyan:?} red behind {red_behind} front {red_front} occluded {:?}",
            harness.pixel(&mixed, 0.0, -0.65)
        );
        assert!(
            red_behind + 12 < interleaved[0] && interleaved[0] + 12 < red_front,
            "blended mesh / particle / blended mesh: {red_behind}, {interleaved:?}, {red_front}"
        );
        assert_eq!(
            harness.pixel(&mixed, 0.0, -0.65),
            harness.pixel(&behind, 0.0, -0.65),
            "opaque depth must occlude particle"
        );
    }
}

/// A Base Color texture from its whole mip chain, largest first.
fn base_color(width: u32, height: u32, chain: Vec<Vec<u8>>) -> Arc<rot_assets::Texture> {
    let mut size = (width, height);
    let mips = chain
        .into_iter()
        .map(|bytes| {
            let mip = rot_assets::TextureMip {
                width: size.0,
                height: size.1,
                bytes,
            };
            size = ((size.0 / 2).max(1), (size.1 / 2).max(1));
            mip
        })
        .collect();
    Arc::new(rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width,
        height,
        mips,
    })
}

/// One textured particle with a look, after `single`'s plain ones.
fn looked(frame: &mut ParticleFrame, position: [f32; 3], texture: &str, look: DrawLook) {
    frame.systems.push(DrawParticleSystem {
        start: frame.particles.len(),
        count: 1,
        center: position,
        texture: Some(Arc::from(texture)),
        looks: Some(frame.looks.len()),
        sheet: look.cell >> 16 != 0,
        ..Default::default()
    });
    frame.particles.push(DrawParticle {
        position,
        size: 0.72,
        color: [1.0; 4],
    });
    frame.looks.push(look);
}

fn plain_scene() -> Scene {
    let mut scene = Scene::empty("particle-look-probe");
    scene.background = Some(BackgroundColor::new([0.0, 0.25, 0.0]).unwrap());
    scene
}

#[test]
#[ignore = "offscreen Vulkan sprite sheet frames and edge filtering readback"]
fn particle_sheet_probe() {
    // A two-frame sheet one texel per frame: red, then blue. Linear
    // filtering would blend the two anywhere between their centres, and
    // the smaller level mixes them outright.
    let sheet = base_color(
        2,
        1,
        vec![vec![255, 0, 0, 255, 0, 0, 255, 255], vec![128, 0, 128, 255]],
    );
    let textures = [("sheet".into(), sheet)].into();
    let harness = Harness::new([256, 192], 1);
    let mut scene = SceneDrawFrame::new(plain_scene(), None);
    let mut particles = ParticleFrame::default();
    // A Lifetime sheet of two frames: frame one early, frame two late.
    let early = DrawLook {
        cell: DrawLook::cell(0, 2, 1),
        ..Default::default()
    };
    let late = DrawLook {
        cell: DrawLook::cell(1, 2, 1),
        ..Default::default()
    };
    looked(&mut particles, [-1.0, 0.0, 0.0], "sheet", early);
    looked(&mut particles, [1.0, 0.0, 0.0], "sheet", late);
    // The whole texture on a plain billboard, for comparison.
    single(
        &mut particles,
        [0.0, -0.9, 0.0],
        [1.0; 4],
        ParticleBlend::Alpha,
        Some("sheet"),
    );
    scene.set_particles(Some(Arc::new(particles)));
    let image = harness.draw(&scene, &textures, true);
    assert_eq!(harness.metrics.lock().unwrap().draw_calls, 3);
    let early_centre = harness.pixel(&image, -1.0, 0.0);
    let early_edge = harness.pixel(&image, -1.0 + 0.33, 0.0);
    let late_centre = harness.pixel(&image, 1.0, 0.0);
    let late_edge = harness.pixel(&image, 1.0 - 0.33, 0.0);
    let whole = harness.pixel(&image, 0.0, -0.9);
    eprintln!(
        "early centre {early_centre:?} edge {early_edge:?}; late centre {late_centre:?} \
         edge {late_edge:?}; whole texture centre {whole:?}"
    );
    assert!(
        early_centre[0] > 200 && early_centre[2] < 10,
        "frame one is red: {early_centre:?}"
    );
    assert!(
        late_centre[2] > 200 && late_centre[0] < 10,
        "frame two is blue: {late_centre:?}"
    );
    assert!(
        early_edge[2] < 10 && late_edge[0] < 10,
        "no bleed at the shared edge: {early_edge:?} {late_edge:?}"
    );
    assert!(
        whole[0] > 60 && whole[2] > 60,
        "the plain billboard does filter between them: {whole:?}"
    );
}

#[test]
#[ignore = "offscreen Vulkan particle rotation readback"]
fn particle_spin_probe() {
    let white = base_color(1, 1, vec![vec![255; 4]]);
    let textures = [("white".into(), white)].into();
    let harness = Harness::new([256, 192], 1);
    let mut scene = SceneDrawFrame::new(plain_scene(), None);
    let mut particles = ParticleFrame::default();
    // The same square plain, turned by nothing, and turned an eighth.
    single(
        &mut particles,
        [-1.2, 0.0, 0.0],
        [1.0; 4],
        ParticleBlend::Alpha,
        Some("white"),
    );
    let still = DrawLook::default();
    let turned = DrawLook {
        rotation: std::f32::consts::FRAC_PI_4,
        ..Default::default()
    };
    looked(&mut particles, [0.0, 0.0, 0.0], "white", still);
    looked(&mut particles, [1.2, 0.0, 0.0], "white", turned);
    scene.set_particles(Some(Arc::new(particles)));
    let image = harness.draw(&scene, &textures, true);
    // Inside a corner of the square, and past the middle of its right side.
    let corner = |x: f32| harness.pixel(&image, x + 0.3, 0.3);
    let side = |x: f32| harness.pixel(&image, x + 0.45, 0.0);
    let (plain, still, turned) = (
        [corner(-1.2), side(-1.2)],
        [corner(0.0), side(0.0)],
        [corner(1.2), side(1.2)],
    );
    eprintln!("corner and side: plain {plain:?} unturned {still:?} turned {turned:?}");
    assert_eq!(plain, still, "a look of no rotation draws as before");
    assert!(still[0][0] > 200 && still[1][0] < 10, "{still:?}");
    assert!(
        turned[0][0] < 10 && turned[1][0] > 200,
        "the corner moved off the diagonal and onto the side: {turned:?}"
    );
}

#[test]
#[ignore = "offscreen Vulkan particle trail ribbon readback"]
fn particle_trail_probe() {
    let harness = Harness::new([256, 192], 1);
    let mut scene = SceneDrawFrame::new(plain_scene(), None);
    let mut particles = ParticleFrame::default();
    // Two particles moving along +X, one high and one low, each with a
    // ribbon reaching two units back that fades to its tail. A third
    // particle stands still and has none.
    let heads = [[1.0, 0.8, 0.0], [1.0, -0.8, 0.0], [-1.0, 0.0, 0.0]];
    for head in heads {
        particles.particles.push(DrawParticle {
            position: head,
            size: 0.3,
            color: [1.0; 4],
        });
    }
    for [x, y, _] in &heads[..2] {
        for step in 0..=8 {
            let back = step as f32 * 0.25;
            particles.trail_points.push(DrawTrailPoint {
                position: [x - back, *y, 0.0],
                half_width: if step == 0 { -0.1 } else { 0.1 },
                tangent: [1.0, 0.0, 0.0],
                fade: 1.0 - back / 2.0,
                color: [1.0; 4],
            });
        }
    }
    particles.systems.push(DrawParticleSystem {
        count: 3,
        trail: Some(0..particles.trail_points.len()),
        ..Default::default()
    });
    scene.set_particles(Some(Arc::new(particles)));
    let image = harness.draw(&scene, &BTreeMap::new(), true);
    assert_eq!(
        harness.metrics.lock().unwrap().draw_calls,
        2,
        "one draw for the ribbons, one for the billboards"
    );
    let behind = harness.pixel(&image, 0.3, 0.8);
    let far_behind = harness.pixel(&image, -0.6, 0.8);
    let beside = harness.pixel(&image, 0.3, 0.8 + 0.25);
    let lower = harness.pixel(&image, 0.3, -0.8);
    // A segment joining the first ribbon's tail to the second's head would
    // cross the middle; the still particle sits at the left.
    let between = harness.pixel(&image, 0.0, 0.0);
    let still = harness.pixel(&image, -1.0 + 0.3, 0.0);
    eprintln!(
        "behind {behind:?} far behind {far_behind:?} beside {beside:?} lower {lower:?} \
         between {between:?} beside the still particle {still:?}"
    );
    let background = [0, 137, 0];
    assert!(behind[0] > 150, "pixels behind the particle: {behind:?}");
    assert!(lower[0] > 150, "and behind the second: {lower:?}");
    assert!(
        far_behind[0] > 20 && far_behind[0] + 30 < behind[0],
        "fading towards the tail: {far_behind:?} {behind:?}"
    );
    assert_eq!(beside, background, "the ribbon is its width");
    assert_eq!(between, background, "trails are not joined");
    assert_eq!(still, background, "no trail without one");

    // Through a perspective camera framing the same three units at z = 0,
    // the ribbon still faces the eye.
    let perspective = TransformCameraPose {
        eye: [0.0, 0.0, 5.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 2.0 * 0.3_f32.atan().to_degrees(),
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    };
    let image = harness.draw_from(
        &scene,
        &BTreeMap::new(),
        true,
        ShadingMode::Lit,
        perspective,
    );
    let (behind, beside) = (
        harness.pixel(&image, 0.3, 0.8),
        harness.pixel(&image, 0.3, 0.8 + 0.25),
    );
    eprintln!("perspective: behind {behind:?} beside {beside:?}");
    assert!(behind[0] > 150, "{behind:?}");
    assert_eq!(beside, background);
}

#[test]
#[ignore = "release benchmark: 100,000 visible quads at 1920×1080, offscreen Vulkan"]
fn bench_100k_particle_draw() {
    const COUNT: usize = 100_000;
    const WARMUP: usize = 10;
    const SAMPLES: usize = 60;
    let harness = Harness::new([1920, 1080], 1);
    let adapter = harness.render.adapter.get_info();
    let mut scene = Scene::empty("particle-draw-budget");
    scene.background = Some(BackgroundColor::new([0.0; 3]).unwrap());
    let mut frame = SceneDrawFrame::new(scene, None);
    let vertical_size = 3.0;
    let horizontal_size = vertical_size * (1920.0 / 1080.0);
    frame.set_particles(Some(Arc::new(ParticleFrame {
        particles: (0..COUNT)
            .map(|index| {
                let x = ((index % 400) as f32 + 0.5) / 400.0 - 0.5;
                let y = ((index / 400) as f32 + 0.5) / 250.0 - 0.5;
                DrawParticle {
                    position: [x * horizontal_size, y * vertical_size, 0.0],
                    size: 2.0 * vertical_size / 1080.0,
                    color: [1.0, 0.5, 0.25, 0.85],
                }
            })
            .collect(),
        systems: vec![DrawParticleSystem {
            owner_id: None,
            start: 0,
            count: COUNT,
            center: [0.0; 3],
            texture: None,
            blend: ParticleBlend::Alpha,
            ..Default::default()
        }],
        ..Default::default()
    })));
    for iteration in 0..(WARMUP + SAMPLES) {
        let pixels = harness.draw(&frame, &BTreeMap::new(), iteration == 0);
        if iteration == 0 {
            let covered = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[0] > 32)
                .count();
            assert!(covered >= 80_000, "only {covered} visible pixels");
            eprintln!("100,000 quads covered {covered} pixels above red 32");
        }
    }
    let metrics = harness.metrics.lock().unwrap();
    assert_eq!(metrics.target_size, [1920, 1080]);
    assert_eq!(metrics.draw_calls, 1);
    assert_eq!(metrics.sample_count, 1);
    assert_eq!(
        metrics.gpu_scene_us.len(),
        SAMPLES,
        "one complete scene timestamp per measured frame"
    );
    let mut times = metrics.gpu_scene_us.clone();
    times.sort_by(f64::total_cmp);
    eprintln!(
        "{:?} {} ({}) · 1920×1080 · 1× MSAA · {SAMPLES} samples after {WARMUP} warm-up · p50 {:.3} ms, p95 {:.3} ms",
        adapter.backend, adapter.name, adapter.driver_info,
        times[SAMPLES / 2] / 1000.0,
        times[SAMPLES * 95 / 100] / 1000.0,
    );
}

#[test]
#[ignore = "offscreen Vulkan Line Renderer and Trail Renderer ribbon readback"]
fn ribbon_gpu_probe() {
    use rot_scene::ribbon::{push_ribbon_system, LineRenderer, RibbonPoint, TrailRenderer};
    let harness = Harness::new([256, 192], 1);
    let background = [0, 137, 0];

    // A three-point line, an upturned V, red and 0.2 wide, with no particles.
    let line = LineRenderer {
        points: vec![[-1.5, -0.8, 0.0], [0.0, 0.8, 0.0], [1.5, -0.8, 0.0]],
        start_width: 0.2,
        end_width: 0.2,
        start_color: [1.0, 0.0, 0.0, 1.0],
        end_color: [1.0, 0.0, 0.0, 1.0],
        ..Default::default()
    };
    let mut points = Vec::new();
    line.ribbon(&line.points, glam::Mat4::IDENTITY, &[], &mut points);
    let mut particles = ParticleFrame::default();
    assert!(push_ribbon_system(
        &mut particles,
        None,
        ParticleBlend::Alpha,
        None,
        &points
    ));
    let mut scene = SceneDrawFrame::new(plain_scene(), None);
    scene.set_particles(Some(Arc::new(particles)));
    let image = harness.draw(&scene, &BTreeMap::new(), true);
    assert_eq!(
        harness.metrics.lock().unwrap().draw_calls,
        1,
        "a ribbon without particles is one draw"
    );
    let on = [
        harness.pixel(&image, -0.75, 0.0),
        harness.pixel(&image, 0.0, 0.75),
        harness.pixel(&image, 0.75, 0.0),
    ];
    let off = [
        harness.pixel(&image, 0.0, 0.0),
        harness.pixel(&image, -0.75, 0.4),
        harness.pixel(&image, 0.0, 1.1),
        harness.pixel(&image, 1.8, 0.0),
    ];
    eprintln!("line: on {on:?} off {off:?}");
    for pixel in on {
        assert!(pixel[0] > 200 && pixel[1] < 40, "on the line: {pixel:?}");
    }
    for pixel in off {
        assert_eq!(pixel, background, "beside the line");
    }

    // A trail two units long along +X, head at the right, styled by age as
    // a Trail Renderer is: white, 0.4 wide at the head, clear and thin at
    // the tail.
    let trail = TrailRenderer {
        time: 1.0,
        start_width: 0.4,
        end_width: 0.1,
        ..Default::default()
    };
    let points: Vec<_> = (0..=8)
        .map(|step| {
            let age = f64::from(step) / 8.0;
            let (width, color) = trail.style_at(age);
            RibbonPoint {
                position: glam::Vec3::new(1.0 - 2.0 * age as f32, 0.0, 0.0),
                half_width: width * 0.5,
                fade: 1.0,
                color,
                part: Default::default(),
                along: 0.0,
            }
        })
        .collect();
    let mut particles = ParticleFrame::default();
    assert!(push_ribbon_system(
        &mut particles,
        None,
        ParticleBlend::Alpha,
        None,
        &points
    ));
    scene.set_particles(Some(Arc::new(particles)));
    let image = harness.draw(&scene, &BTreeMap::new(), true);
    let head = harness.pixel(&image, 0.85, 0.0);
    let middle = harness.pixel(&image, 0.0, 0.0);
    let tail = harness.pixel(&image, -0.85, 0.0);
    let beside_head = harness.pixel(&image, 0.85, 0.35);
    eprintln!("trail: head {head:?} middle {middle:?} tail {tail:?} beside {beside_head:?}");
    assert!(head[0] > 200, "bright at the head: {head:?}");
    assert!(
        tail[0] + 60 < middle[0] && middle[0] + 30 < head[0],
        "dimmer towards the tail: {head:?} {middle:?} {tail:?}"
    );
    assert_eq!(beside_head, background, "the ribbon is its width");
}

#[test]
#[ignore = "offscreen Vulkan readback of textures along ribbons"]
fn ribbon_picture_gpu_probe() {
    use rot_scene::ribbon::{push_ribbon_system, LineRenderer, TextureMode};
    let harness = Harness::new([256, 192], 1);
    let background = [0, 137, 0];
    // Red then blue along, with a clear lower half.
    let (red, blue, clear) = ([255, 0, 0, 255], [0, 0, 255, 255], [0; 4]);
    let texture = base_color(
        2,
        2,
        vec![[red, blue, clear, clear].concat(), vec![128, 0, 128, 128]],
    );
    let textures = BTreeMap::from([("bands".to_owned(), texture)]);
    let line = LineRenderer {
        points: vec![[-1.6, 0.0, 0.0], [1.6, 0.0, 0.0]],
        start_width: 0.8,
        end_width: 0.8,
        texture: Some("bands".into()),
        ..Default::default()
    };
    let draw = |line: &LineRenderer, textures: &BTreeMap<_, _>, scrolled: f64| {
        let mut points = Vec::new();
        line.ribbon(&line.points, glam::Mat4::IDENTITY, &[], &mut points);
        let picture = line.picture();
        let mut frame = ParticleFrame::default();
        assert!(push_ribbon_system(
            &mut frame,
            None,
            ParticleBlend::Alpha,
            picture.as_ref().map(|picture| (picture, scrolled)),
            &points
        ));
        let mut scene = SceneDrawFrame::new(plain_scene(), None);
        scene.set_particles(Some(Arc::new(frame)));
        harness.draw(&scene, textures, true)
    };
    let is_red = |pixel: [i32; 3]| pixel[0] > 200 && pixel[2] < 40;
    let is_blue = |pixel: [i32; 3]| pixel[2] > 200 && pixel[0] < 40;

    // Once: red on the left, blue on the right, clear on one side.
    let image = draw(&line, &textures, 0.0);
    let at = |x: f32, y: f32| harness.pixel(&image, x, y);
    let sides = [at(-1.4, 0.25), at(1.4, 0.25), at(-1.4, -0.25)];
    eprintln!("stretched: {sides:?}");
    assert!(is_red(sides[0]) && is_blue(sides[1]), "{sides:?}");
    assert_eq!(sides[2], background, "its alpha shapes the ribbon");

    // Every 0.8: the middle of each half of a copy.
    let tiled = LineRenderer {
        texture_mode: TextureMode::Tile,
        tile_length: 0.8,
        ..line.clone()
    };
    for (scrolled, first, second) in [(0.0, red, blue), (0.5, blue, red)] {
        let image = draw(&tiled, &textures, scrolled);
        for copy in 0..4 {
            let left = -1.6 + 0.8 * copy as f32;
            let pair = [0.2, 0.6].map(|along| harness.pixel(&image, left + along, 0.25));
            eprintln!("tiled, scrolled {scrolled}, copy {copy}: {pair:?}");
            for (pixel, expected) in pair.into_iter().zip([first, second]) {
                let right = if expected == red {
                    is_red(pixel)
                } else {
                    is_blue(pixel)
                };
                assert!(right, "copy {copy}: {pixel:?}");
            }
        }
    }

    // Across the join of two copies the last column mixes with the first, also
    // where the texture's own Edges are Clamp. Each column is 25 pixels wide.
    for edges in [
        rot_assets::TextureEdgeMode::Repeat,
        rot_assets::TextureEdgeMode::Clamp,
    ] {
        let mut texture = Arc::unwrap_or_clone(Arc::clone(&textures["bands"]));
        texture.sampling.edges = edges;
        let textures = BTreeMap::from([("bands".to_owned(), Arc::new(texture))]);
        let image = draw(&tiled, &textures, 0.0);
        for join in [-0.8, 0.0, 0.8] {
            for x in [join - 0.03, join + 0.03] {
                let pixel = harness.pixel(&image, x, 0.25);
                eprintln!("{edges:?}, join {join}, at {x}: {pixel:?}");
                assert!(pixel[0] > 90 && pixel[2] > 90, "a hard join: {pixel:?}");
            }
        }
    }

    // A texture that is not there leaves the plain ribbon, to the pixel.
    let plain = LineRenderer {
        texture: None,
        ..line.clone()
    };
    let missing = draw(&line, &BTreeMap::new(), 0.0);
    assert!(missing == draw(&plain, &textures, 0.0));
}

#[test]
#[ignore = "offscreen Vulkan readback of a looped ribbon and round ends"]
fn ribbon_shape_gpu_probe() {
    use rot_scene::ribbon::{push_ribbon_system, EndCap, LineRenderer};
    let harness = Harness::new([256, 192], 1);
    let background = [0, 137, 0];
    let draw = |line: &LineRenderer| {
        let mut points = Vec::new();
        line.ribbon(&line.points, glam::Mat4::IDENTITY, &[], &mut points);
        let mut frame = ParticleFrame::default();
        assert!(push_ribbon_system(
            &mut frame,
            None,
            ParticleBlend::Alpha,
            None,
            &points
        ));
        let mut scene = SceneDrawFrame::new(plain_scene(), None);
        scene.set_particles(Some(Arc::new(frame)));
        harness.draw(&scene, &BTreeMap::new(), true)
    };
    let shows = |image: &_, x: f32, y: f32| harness.pixel(image, x, y)[0] > 200;

    // The last stretch, from the top left down to the start.
    let mut square = LineRenderer {
        points: vec![
            [-0.8, -0.8, 0.0],
            [0.8, -0.8, 0.0],
            [0.8, 0.8, 0.0],
            [-0.8, 0.8, 0.0],
        ],
        start_width: 0.2,
        end_width: 0.2,
        ..Default::default()
    };
    let open = draw(&square);
    square.looped = true;
    let closed = draw(&square);
    assert_eq!(harness.pixel(&open, -0.8, 0.0), background);
    for (x, y) in [
        (-0.8, 0.0),
        (0.0, -0.8),
        (0.8, 0.0),
        (0.0, 0.8),
        (-0.8, -0.8),
    ] {
        assert!(shows(&closed, x, y), "{x} {y}");
    }
    assert_eq!(harness.pixel(&closed, 0.0, 0.0), background);

    // Wide enough that the ends' shape shows.
    let mut beam = LineRenderer {
        points: vec![[-0.6, 0.0, 0.0], [0.6, 0.0, 0.0]],
        start_width: 1.0,
        end_width: 1.0,
        ..Default::default()
    };
    let flat = draw(&beam);
    beam.end_cap = EndCap::Round;
    let round = draw(&beam);
    for side in [-1.0, 1.0] {
        assert_eq!(harness.pixel(&flat, side * 0.8, 0.0), background);
        assert!(shows(&round, side * 0.8, 0.0));
        // Outside the half circle, inside the square around it.
        assert_eq!(harness.pixel(&round, side * 1.05, 0.42), background);
    }
    // No change between the ends.
    assert_eq!(
        harness.pixel(&flat, 0.0, 0.3),
        harness.pixel(&round, 0.0, 0.3)
    );
}

/// A square with sides of 1 around the middle, closed, as wide as by default.
fn square_loop() -> rot_scene::ribbon::LineRenderer {
    rot_scene::ribbon::LineRenderer {
        points: vec![
            [-0.5, -0.5, 0.0],
            [0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, 0.5, 0.0],
        ],
        looped: true,
        ..Default::default()
    }
}

/// A camera without perspective that looks at the middle from `toward`.
fn looking_from(toward: glam::Vec3) -> TransformCameraPose {
    TransformCameraPose {
        eye: (toward * 5.0).to_array(),
        forward: (-toward).to_array(),
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Orthographic { vertical_size: 3.0 },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

#[test]
#[ignore = "offscreen Vulkan readback of a texture around a loop with sharp corners"]
fn ribbon_loop_picture_gpu_probe() {
    use rot_scene::ribbon::{push_ribbon_system, LineRenderer};
    let harness = Harness::new([256, 192], 1);
    // Red above blue: a ribbon that turned over would swap them.
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let mips = vec![[red, red, blue, blue].concat(), vec![128, 0, 128, 255]];
    let textures = BTreeMap::from([("halves".to_owned(), base_color(2, 2, mips))]);
    // An even triangle, drawn against the clock, so its left is inside.
    let corners = [90.0_f32, 210.0, 330.0].map(|turn| {
        let (y, x) = turn.to_radians().sin_cos();
        glam::Vec3::new(x, y, 0.0) * 1.1
    });
    let line = LineRenderer {
        points: corners.map(|corner| corner.to_array()).to_vec(),
        looped: true,
        start_width: 0.8,
        end_width: 0.8,
        texture: Some("halves".into()),
        ..Default::default()
    };
    let around = |line: &LineRenderer| {
        let mut points = Vec::new();
        line.ribbon(&line.points, glam::Mat4::IDENTITY, &[], &mut points);
        let picture = line.picture().unwrap();
        let mut frame = ParticleFrame::default();
        assert!(push_ribbon_system(
            &mut frame,
            None,
            ParticleBlend::Alpha,
            Some((&picture, 0.0)),
            &points
        ));
        let mut scene = SceneDrawFrame::new(plain_scene(), None);
        scene.set_particles(Some(Arc::new(frame)));
        scene
    };
    let image = harness.draw(&around(&line), &textures, true);
    for side in 0..3 {
        let (from, to) = (corners[side], corners[(side + 1) % 3]);
        let along = (to - from).normalize();
        // A quarter turn left of the way it goes. The sides are 0.4 wide.
        let left = glam::Vec3::new(-along.y, along.x, 0.0) * 0.15;
        for share in [0.2, 0.5, 0.8] {
            let middle = from.lerp(to, share);
            let [inside, outside] =
                [middle + left, middle - left].map(|place| harness.pixel(&image, place.x, place.y));
            eprintln!("side {side} at {share}: inside {inside:?} outside {outside:?}");
            assert!(inside[0] > 200 && inside[2] < 40, "{inside:?}");
            assert!(outside[2] > 200 && outside[0] < 40, "{outside:?}");
        }
    }

    // Almost edge-on, where a corner leans past its stretch. One place on each
    // side, in the order they are drawn: the lower and upper ones show their
    // outer half, the right and left ones their inner half.
    let square = LineRenderer {
        start_width: 0.6,
        end_width: 0.6,
        texture: Some("halves".into()),
        ..square_loop()
    };
    let camera = looking_from(glam::Vec3::new(8.0, 4.0, 1.0) / 9.0);
    let lit = ShadingMode::Lit;
    let image = harness.draw_from(&around(&square), &textures, true, lit, camera);
    for (x, y, [full, none]) in [
        (-0.15, -0.47, [2, 0]),
        (0.02, -0.26, [0, 2]),
        (0.15, 0.47, [2, 0]),
        (-0.02, 0.26, [0, 2]),
    ] {
        let pixel = harness.pixel(&image, x, y);
        eprintln!("from the side at {x} {y}: {pixel:?}");
        assert!(pixel[full] > 200 && pixel[none] < 40, "{pixel:?}");
    }

    // So wide that the inner edges end in the middle. The texture changes along
    // the loop, once over each side: half red and half blue at the corners, red
    // a quarter along and blue three quarters along.
    let mips = vec![[red, blue].concat(), vec![128, 0, 128, 255]];
    let ends = BTreeMap::from([("ends".to_owned(), base_color(2, 1, mips))]);
    let wide = LineRenderer {
        start_width: 2.0,
        end_width: 2.0,
        texture: Some("ends".into()),
        texture_mode: rot_scene::ribbon::TextureMode::Tile,
        tile_length: 1.0,
        ..square_loop()
    };
    let image = harness.draw(&around(&wide), &ends, true);
    for corner in &wide.points {
        let corner = glam::Vec3::from_array(*corner);
        let out = corner.normalize();
        let next = glam::Vec3::new(-out.y, out.x, 0.0) * (1.5 / 64.0);
        // On the inner and the outer half, a pixel or two from the shared line.
        for far in [0.5, 1.4] {
            let sides = [out * far - next, out * far + next]
                .map(|place| harness.pixel(&image, place.x, place.y));
            eprintln!("both sides of {corner}, {far} from the middle: {sides:?}");
            for pixel in sides {
                for channel in [0, 2] {
                    assert!((150..=220).contains(&pixel[channel]), "{sides:?}");
                }
            }
        }
        // On the way to the next corner.
        let along = glam::Vec3::new(-corner.y, corner.x, 0.0) * 2.0;
        for (share, full, none) in [(0.25, 0, 2), (0.75, 2, 0)] {
            let place = corner + along * share;
            let pixel = harness.pixel(&image, place.x, place.y);
            eprintln!("{share} along from {corner}: {pixel:?}");
            assert!(pixel[full] > 200 && pixel[none] < 80, "{pixel:?}");
        }
    }

    // Wide loops whose width changes, so that the two ends of a stretch share
    // the point where its inner edge ends at different heights of the texture.
    // Both sides of the join of the third and fourth sides, the same way out:
    // blue beyond the corner, and towards the middle mostly or all red.
    for (start_width, end_width, blue) in [(0.2, 2.6, 60..=130), (3.6, 0.4, 0..=40)] {
        let uneven = LineRenderer {
            start_width,
            end_width,
            ..square.clone()
        };
        let image = harness.draw(&around(&uneven), &textures, true);
        let out = glam::Vec3::new(-1.0, 1.0, 0.0).normalize();
        let next = glam::Vec3::new(-out.y, out.x, 0.0) * (1.5 / 64.0);
        let [inner, outer] = [0.3, 1.25].map(|far| {
            [out * far - next, out * far + next]
                .map(|place| harness.pixel(&image, place.x, place.y))
        });
        eprintln!("{start_width} to {end_width} wide: inner {inner:?} outer {outer:?}");
        for pixel in inner {
            assert!(pixel[0] > 200 && blue.contains(&pixel[2]), "{inner:?}");
        }
        assert!((inner[0][2] - inner[1][2]).abs() <= 30, "{inner:?}");
        for pixel in outer {
            assert!(pixel[2] > 200 && pixel[0] < 40, "{outer:?}");
        }
    }
}

/// The height of the texture halfway along a long side, through a perspective
/// camera, from five units away and from one. A straight ribbon, which has no
/// corners to get it wrong, shows what each height looks like.
#[test]
#[ignore = "offscreen Vulkan readback of a textured loop through a near camera"]
fn ribbon_loop_perspective_gpu_probe() {
    use rot_scene::ribbon::{push_ribbon_system, LineRenderer};
    let harness = Harness::new([256, 192], 1);
    // From red at the top of the texture to blue at the bottom.
    let mips = [16_u8, 8, 4, 2, 1].map(|rows| {
        let share = |row: u8| ((f32::from(row) + 0.5) / f32::from(rows) * 255.0) as u8;
        (0..rows)
            .flat_map(|row| [255 - share(row), 0, share(row), 255])
            .collect()
    });
    let textures = BTreeMap::from([("ramp".to_owned(), base_color(1, 16, mips.to_vec()))]);
    let draw = |line: LineRenderer, camera: TransformCameraPose| {
        let line = LineRenderer {
            texture: Some("ramp".into()),
            ..line
        };
        let mut points = Vec::new();
        line.ribbon(&line.points, glam::Mat4::IDENTITY, &[], &mut points);
        let picture = line.picture().unwrap();
        let mut frame = ParticleFrame::default();
        assert!(push_ribbon_system(
            &mut frame,
            None,
            ParticleBlend::Alpha,
            Some((&picture, 0.0)),
            &points
        ));
        let mut scene = SceneDrawFrame::new(plain_scene(), None);
        scene.set_particles(Some(Arc::new(frame)));
        harness.draw_from(&scene, &textures, true, ShadingMode::Lit, camera)
    };
    let straight = LineRenderer {
        points: vec![[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
        start_width: 2.0,
        end_width: 2.0,
        ..Default::default()
    };
    let straight = draw(straight, looking_from(glam::Vec3::Z));
    let perspective = |distance: f32| TransformCameraPose {
        eye: [0.0, 0.0, distance],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 2.0 * (1.5 / distance).atan().to_degrees(),
        },
        ..looking_from(glam::Vec3::Z)
    };
    // The size of the loop, its two widths, and for each distance places up
    // from the middle with the height there, from -1 at the outer edge to 1.
    // The side looked at is the upper one, drawn last.
    type View = (f32, [(f32, f32); 3]);
    let cases: [([f32; 2], [f32; 2], [View; 2]); 3] = [
        // Narrow, so that no edge is cut short.
        (
            [2.0, 1.0],
            [0.5, 0.5],
            [
                (5.0, [(0.62, -0.65), (0.38, 0.66), (0.66, -0.91)]),
                (1.0, [(0.62, -0.47), (0.38, 0.57), (0.72, -0.85)]),
            ],
        ),
        // Wide, so that the inner edges end in a point.
        (
            [0.6, 0.5],
            [1.2, 1.2],
            [
                (5.0, [(0.57, -0.75), (0.66, -0.96), (0.10, 0.35)]),
                (1.0, [(0.57, -0.61), (0.66, -0.76), (0.10, 0.35)]),
            ],
        ),
        // The same with a width that changes.
        (
            [0.6, 0.5],
            [0.4, 1.6],
            [
                (5.0, [(0.66, -0.81), (0.72, -0.93), (0.10, 0.30)]),
                (1.0, [(0.66, -0.64), (0.76, -0.76), (0.10, 0.30)]),
            ],
        ),
    ];
    for ([long, short], [start_width, end_width], views) in cases {
        let (x, y) = (long * 0.5, short * 0.5);
        for (distance, places) in views {
            let line = LineRenderer {
                points: vec![[-x, y, 0.0], [-x, -y, 0.0], [x, -y, 0.0], [x, y, 0.0]],
                looped: true,
                start_width,
                end_width,
                ..Default::default()
            };
            let image = draw(line, perspective(distance));
            for (up, height) in places {
                let pixel = harness.pixel(&image, 0.0, up);
                let wanted = harness.pixel(&straight, 0.0, height);
                eprintln!(
                    "{start_width} to {end_width} wide from {distance} at {up}: \
                     {pixel:?}, height {height} is {wanted:?}"
                );
                for channel in [0, 2] {
                    assert!(
                        (pixel[channel] - wanted[channel]).abs() <= 8,
                        "{pixel:?} {wanted:?}"
                    );
                }
            }
        }
    }
}

/// A wide square loop seen from the side. Half see-through, it is the same
/// colour as one layer wherever a stretch that folds over would cover itself.
#[test]
#[ignore = "offscreen Vulkan readback of a wide loop seen from the side"]
fn ribbon_loop_side_view_gpu_probe() {
    use rot_scene::ribbon::{push_ribbon_system, LineRenderer};
    let harness = Harness::new([256, 192], 1);
    let draw = |line: LineRenderer, toward: glam::Vec3| {
        let line = LineRenderer {
            start_color: [1.0, 0.0, 0.0, 0.5],
            end_color: [1.0, 0.0, 0.0, 0.5],
            ..line
        };
        let mut points = Vec::new();
        line.ribbon(&line.points, glam::Mat4::IDENTITY, &[], &mut points);
        let mut frame = ParticleFrame::default();
        let blend = ParticleBlend::Alpha;
        assert!(push_ribbon_system(&mut frame, None, blend, None, &points));
        let mut scene = SceneDrawFrame::new(plain_scene(), None);
        scene.set_particles(Some(Arc::new(frame)));
        let camera = looking_from(toward);
        harness.draw_from(&scene, &BTreeMap::new(), true, ShadingMode::Lit, camera)
    };
    let straight = LineRenderer {
        points: vec![[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
        ..Default::default()
    };
    let once = harness.pixel(&draw(straight, glam::Vec3::Z), 0.0, 0.0);
    let turned = |degrees: f32| {
        let (x, z) = degrees.to_radians().sin_cos();
        glam::Vec3::new(x, 0.0, z)
    };
    // Each place is three pixels or more inside what a fold would cover again.
    for (width, toward, places) in [
        (
            1.2,
            glam::Vec3::new(0.8, 0.0, 0.6),
            [(0.12, -0.22), (-0.12, 0.22)],
        ),
        (0.8, turned(70.0), [(0.1, -0.33), (-0.1, 0.33)]),
    ] {
        let square = LineRenderer {
            start_width: width,
            end_width: width,
            ..square_loop()
        };
        let image = draw(square, toward);
        for (x, y) in places {
            let pixel = harness.pixel(&image, x, y);
            eprintln!("{width} wide at {x} {y}: {pixel:?}, one layer {once:?}");
            for channel in 0..3 {
                assert!((pixel[channel] - once[channel]).abs() <= 3, "{pixel:?}");
            }
        }
    }
}

/// Ribbons without options drawn with today's shader and with the one from
/// before ribbon textures, both on this card, so it holds on any.
#[test]
#[ignore = "offscreen Vulkan readback of plain ribbons against the shader before P5B-311"]
fn plain_ribbon_shader_gpu_probe() {
    use rot_scene::ribbon::{push_ribbon_system, LineRenderer};
    const BEFORE: &str = include_str!("particle_probe/particles_before_p5b_311.wgsl");
    let scene = |blend: ParticleBlend| {
        // Billboards, then a bent ribbon that narrows and fades.
        let mut frame = Arc::into_inner(comparison_particles(0.0, false)).unwrap();
        let line = LineRenderer {
            points: vec![[-1.5, -0.8, 0.0], [0.0, 0.8, 0.5], [1.5, -0.8, 0.0]],
            start_width: 0.5,
            end_width: 0.1,
            start_color: [1.0, 0.3, 0.0, 1.0],
            end_color: [0.0, 0.3, 1.0, 0.2],
            ..Default::default()
        };
        let mut points = Vec::new();
        line.ribbon(&line.points, glam::Mat4::IDENTITY, &[], &mut points);
        assert!(push_ribbon_system(&mut frame, None, blend, None, &points));
        let mut scene = SceneDrawFrame::new(plain_scene(), None);
        scene.set_particles(Some(Arc::new(frame)));
        scene
    };
    let draw = |shader: Option<&str>| {
        let harness = Harness::new([256, 192], 1);
        // The first draw makes the pipelines, which the shader then replaces.
        harness.draw(&scene(ParticleBlend::Alpha), &BTreeMap::new(), true);
        if let Some(shader) = shader {
            let mut renderer = harness.render.renderer.write();
            let resources: &mut Resources = renderer.callback_resources.get_mut().unwrap();
            let particles = resources.shared.particle_pipelines.as_mut();
            particles
                .expect("particles were drawn")
                .replace_shader(&harness.render.device, shader);
        }
        [ParticleBlend::Alpha, ParticleBlend::Additive]
            .map(|blend| harness.draw(&scene(blend), &BTreeMap::new(), true))
    };
    let now = draw(None);
    assert!(now[0] != now[1], "both blends are drawn");
    assert!(now == draw(Some(BEFORE)), "plain ribbons changed");
    // The comparison sees a ribbon that is drawn otherwise.
    let narrower = BEFORE.replace("abs(point.w)", "0.5 * abs(point.w)");
    assert_ne!(narrower, BEFORE);
    assert!(now != draw(Some(&narrower)));
}
