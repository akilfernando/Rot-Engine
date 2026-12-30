//! Presentation-local camera targets and material bindings.
use super::*;
use lod_memory::Place;
use material_gpu::RenderTargetId;
use post_velocity::hash_id;
use rot_scene::camera_output::{CameraOutput, RenderTextureName};

pub(super) struct TexturePackets {
    scene_id: Arc<str>,
    producers: Vec<Producer>,
}

struct Producer {
    name: RenderTextureName,
    camera: Arc<str>,
    size: [u32; 2],
    scene: SceneCallback,
}

impl TexturePackets {
    pub fn build(
        draw: DrawScene<'_>,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
        navigation: &NavigationOptions,
        context: &egui::Context,
        has_readers: bool,
    ) -> Option<Self> {
        if !has_readers && draw.camera_outputs.is_empty() {
            return None;
        }
        let start = Instant::now();
        let producers: Vec<_> = draw
            .camera_outputs
            .iter()
            .filter_map(|output| {
                let CameraOutput::Texture {
                    name,
                    size,
                    excluded_objects,
                    ..
                } = output.output.as_ref()
                else {
                    return None;
                };
                let [width, height] = *size;
                let matrices =
                    transform_camera_matrices_at_aspect(output.pose, width as f32 / height as f32)?;
                // The producer is a gameplay camera, even when a Scene shading
                // mode displays the monitor. Editor particle previews are transient.
                // Screen color is applied by the consuming view at final display.
                // Material shaders keep the consuming view's clock, so a
                // monitor shows the same moment as the view around it.
                let navigation = NavigationOptions {
                    view_key: navigation.view_key,
                    view_content_epoch: navigation.view_content_epoch,
                    shader_time: navigation.shader_time,
                    quality: navigation.quality,
                    lod_switching: navigation.lod_switching,
                    world_ui: navigation.world_ui.clone(),
                    atlases: navigation.atlases.clone(),
                    ..Default::default()
                };
                let scene = camera_presentation::scene_packet(
                    DrawScene {
                        excluded_objects,
                        lod_place: Place::Texture(hash_id(&output.component_id)),
                        particles: draw.prepared.and(draw.particles),
                        ..draw
                    }
                    .for_camera(Some(&output.component_id)),
                    meshes,
                    textures,
                    &navigation,
                    context,
                    egui::vec2(width as f32, height as f32),
                    matrices,
                    transform_camera_eye_mode(output.pose),
                    start,
                );
                // Post effects after the tonemapper belong to the screen,
                // as the screen colour shader does.
                let scene = SceneCallback {
                    motion: None,
                    velocity: None,
                    post_extras: Default::default(),
                    // Debug shapes are for the screen, not render textures.
                    debug_lines: None,
                    ..scene
                };
                Some(Producer {
                    name: name.clone(),
                    camera: output.component_id.clone(),
                    size: *size,
                    scene,
                })
            })
            .collect();
        (has_readers || !producers.is_empty()).then(|| Self {
            scene_id: draw.scene.id.as_str().into(),
            producers,
        })
    }

    pub fn scenes(&self) -> impl Iterator<Item = &SceneCallback> + Clone {
        self.producers.iter().map(|producer| &producer.scene)
    }
}

struct Target {
    camera: Arc<str>,
    scene: ViewResources,
    color: wgpu::TextureView,
    size: [u32; 2],
    generation: u64,
    ready: bool,
}

struct CachedBinding {
    binding: wgpu::BindGroup,
    target_generation: u64,
    source_generation: u64,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Diagnostic {
    Budget,
    Unavailable,
}

pub(super) struct CameraTextureBank {
    scene_id: Arc<str>,
    epoch: u64,
    pipeline: wgpu::RenderPipeline,
    targets: BTreeMap<RenderTextureName, Target>,
    bindings: BTreeMap<BindingKey, CachedBinding>,
    used_bindings: BTreeSet<BindingKey>,
    diagnostics: BTreeSet<(RenderTextureName, Diagnostic)>,
}

impl CameraTextureBank {
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        slot: &mut Option<Self>,
        packets: &TexturePackets,
        key: ViewKey,
        epoch: u64,
        next_generation: &mut u64,
        shared: &mut SharedResources,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        budget: u64,
        assets_pending: bool,
    ) {
        let bank = slot.get_or_insert_with(|| Self {
            scene_id: packets.scene_id.clone(),
            epoch,
            pipeline: camera_presentation::display_to_color_pipeline(device, shared),
            targets: BTreeMap::new(),
            bindings: BTreeMap::new(),
            used_bindings: BTreeSet::new(),
            diagnostics: BTreeSet::new(),
        });
        if bank.epoch != epoch || bank.scene_id != packets.scene_id {
            bank.epoch = epoch;
            bank.scene_id = packets.scene_id.clone();
            bank.targets.clear();
            bank.bindings.clear();
            bank.diagnostics.clear();
        }
        bank.used_bindings.clear();
        bank.diagnostics.retain(|(name, cause)| {
            *cause != Diagnostic::Budget
                || packets
                    .producers
                    .iter()
                    .any(|producer| producer.name == *name)
        });
        let mut remaining = budget;
        let mut admitted = BTreeSet::new();
        for producer in &packets.producers {
            // The scene uses its regular MSAA attachments and resolves before
            // display conversion writes the published single-sample texture.
            let (_, format, samples) = producer.scene.target_mode(shared);
            let cost = format_target_bytes(producer.scene.scaled(producer.size), samples, format)
                + color_bytes(producer.size);
            if cost > remaining
                || producer
                    .size
                    .iter()
                    .any(|&edge| edge > device.limits().max_texture_dimension_2d)
            {
                bank.report(&producer.name, Diagnostic::Budget);
                continue;
            }
            remaining -= cost;
            admitted.insert(&producer.name);
            bank.diagnostics
                .remove(&(producer.name.clone(), Diagnostic::Budget));
        }
        bank.targets.retain(|name, target| {
            target.ready = false;
            admitted.contains(name)
        });
        if assets_pending {
            return;
        }
        for producer in &packets.producers {
            if !admitted.contains(&producer.name) {
                continue;
            }
            let start = Instant::now();
            bank.prepare_materials(device, &mut shared.materials, &producer.scene);
            let target = bank
                .targets
                .entry(producer.name.clone())
                .or_insert_with(|| {
                    let generation = *next_generation;
                    *next_generation += 1;
                    Target::new(producer, generation, shared, device, queue, key)
                });
            if target.size != producer.size || target.camera != producer.camera {
                let generation = *next_generation;
                *next_generation += 1;
                *target = Target::new(producer, generation, shared, device, queue, key);
            }
            producer.scene.encode(
                device,
                queue,
                screen,
                encoder,
                shared,
                &mut target.scene,
                false,
                start,
                Some(producer.size),
            );
            shared.materials.camera_bindings.clear();
            if producer
                .scene
                .prepared
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                let source = target
                    .scene
                    .target
                    .as_ref()
                    .expect("encoded producer color");
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("camera render texture"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target.color,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&bank.pipeline);
                pass.set_bind_group(0, &source.bind, &[]);
                pass.draw(0..3, 0..1);
                target.ready = true;
            }
        }
    }

    pub fn prepare_materials(
        &mut self,
        device: &wgpu::Device,
        materials: &mut material_gpu::MaterialGpu,
        scene: &SceneCallback,
    ) {
        for group in &scene.groups {
            let (key, inputs) = group.material_inputs();
            let Some(RenderTargetId(name)) = key.render_texture.as_ref().filter(|_| !key.missing)
            else {
                continue;
            };
            if materials.camera_bindings.contains_key(key) {
                continue;
            }
            let name = RenderTextureName(name.clone());
            let Some(target) = self.targets.get(&name).filter(|target| target.ready) else {
                // A budget diagnostic already explains this target's fallback.
                if !self
                    .diagnostics
                    .contains(&(name.clone(), Diagnostic::Budget))
                {
                    self.report(&name, Diagnostic::Unavailable);
                }
                continue;
            };
            self.diagnostics.remove(&(name, Diagnostic::Unavailable));
            let binding = self
                .bindings
                .entry(key.clone())
                .or_insert_with(|| CachedBinding {
                    binding: materials.camera_binding(device, key, inputs, &target.color),
                    target_generation: target.generation,
                    source_generation: materials.source_generation,
                });
            if binding.target_generation != target.generation
                || binding.source_generation != materials.source_generation
            {
                *binding = CachedBinding {
                    binding: materials.camera_binding(device, key, inputs, &target.color),
                    target_generation: target.generation,
                    source_generation: materials.source_generation,
                };
            }
            self.used_bindings.insert(key.clone());
            materials
                .camera_bindings
                .insert(key.clone(), binding.binding.clone());
        }
    }

    pub fn finish_frame(&mut self) {
        self.bindings
            .retain(|key, _| self.used_bindings.contains(key));
    }

    fn report(&mut self, name: &RenderTextureName, diagnostic: Diagnostic) {
        if self.diagnostics.insert((name.clone(), diagnostic)) {
            match diagnostic {
                Diagnostic::Budget => log::warn!(
                    "Render texture {} exceeds the camera target budget or device size limit. Materials use the missing texture.",
                    name.0
                ),
                Diagnostic::Unavailable => log::warn!(
                    "Render texture {} has no available camera output. Materials use the missing texture.",
                    name.0
                ),
            }
        }
    }
}

impl Target {
    fn new(
        producer: &Producer,
        generation: u64,
        shared: &SharedResources,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: ViewKey,
    ) -> Self {
        let mut scene = ViewResources::new(shared, device, queue, key);
        scene.metrics = MetricsHandle::default();
        scene.timestamps = None;
        scene.generation = generation;
        Self {
            camera: producer.camera.clone(),
            scene,
            color: color_target(device, producer.size, "camera render texture"),
            size: producer.size,
            generation,
            ready: false,
        }
    }
}

pub(super) fn color_bytes([width, height]: [u32; 2]) -> u64 {
    u64::from(width) * u64::from(height) * 4
}

pub(super) fn color_target(
    device: &wgpu::Device,
    [width, height]: [u32; 2],
    label: &str,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rot_scene::camera_output::RenderTextureFormat;
    use rot_scene::component_scene::{
        CameraView, Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
        OrthographicClip, TransformLens, TransformOrthographic,
    };
    use rot_scene::{ComponentDrawPlan, OpaqueMaterial, Session, Transform};

    fn object(id: &str, x: f32, z: f32, scale: [f32; 3], kind: Component) -> ObjectNode {
        ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            transform: Transform {
                translation: [x, 0., z],
                scale,
                ..Default::default()
            },
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            components: vec![ComponentInstance {
                id: format!("{id}-component"),
                enabled: true,
                kind,
            }],
        }
    }

    fn camera(id: &str, x: f32, output: CameraOutput) -> ObjectNode {
        object(
            id,
            x,
            5.,
            [1.; 3],
            Component::Camera {
                view: CameraView::Transform(TransformLens::Orthographic(
                    TransformOrthographic::new(
                        2.,
                        None,
                        OrthographicClip {
                            near: 0.1,
                            far: 100.,
                        },
                    ),
                )),
                priority: 0,
                output: Some(output),
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        )
    }

    fn texture_output(name: &str, excludes: &[&str]) -> CameraOutput {
        CameraOutput::Texture {
            name: RenderTextureName(name.into()),
            size: [93, 49],
            format: RenderTextureFormat::Rgba8Srgb,
            excluded_objects: excludes.iter().map(|s| (*s).into()).collect(),
        }
    }

    fn panel(id: &str, x: f32) -> ObjectNode {
        object(
            id,
            x,
            0.,
            [1.9, 1.9, 0.2],
            Component::MeshRenderer {
                geometry: Geometry::Cube,
                material: Some(id.into()),
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                tint: [1.; 4],
                cast_shadows: Default::default(),
                is_static: false,
            },
        )
    }

    /// Red follows the fraction of the seconds of Play.
    const BY_TIME: &str =
        "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {
    return vec3(fract(time), 0.25, 0.0);
}";

    /// A time-driven panel at x -1 and, at x 1, a monitor showing what a
    /// texture camera above the panel sees. Two screen cameras at x 0 split
    /// the Game view and each see both.
    fn timed_scene() -> ComponentScene {
        shaded_scene(BY_TIME)
    }

    /// [`timed_scene`] with another surface function on its panel.
    fn shaded_scene(source: &str) -> ComponentScene {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("timed")).unwrap()).unwrap();
        let screen = |x, primary| CameraOutput::Viewport {
            rect: [x, 0., 0.5, 1.],
            primary,
            order: 0,
        };
        scene.objects.extend([
            camera("game", 0., screen(0., true)),
            camera("secondary", 0., screen(0.5, false)),
            camera("feed-camera", -1., texture_output("feed", &["monitor"])),
            panel("timed", -1.),
            panel("monitor", 1.),
        ]);
        // Material surface functions run on the HDR path.
        scene.display = rot_scene::DisplayProfile::SurfaceHdr { exposure_stops: 0. };
        scene.materials.insert(
            "timed".into(),
            OpaqueMaterial {
                response: rot_scene::MaterialResponse::Unlit,
                surface_shader: Some(source.into()),
                ..Default::default()
            },
        );
        scene.materials.insert(
            "monitor".into(),
            OpaqueMaterial {
                response: rot_scene::MaterialResponse::Unlit,
                base_color_render_texture: Some(RenderTextureName("feed".into())),
                ..Default::default()
            },
        );
        scene
    }

    #[test]
    fn secondary_and_texture_cameras_share_the_material_shader_clock() {
        let scene = timed_scene();
        let mut frame =
            ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
        let context = egui::Context::default();
        let (meshes, textures) = (BTreeMap::new(), BTreeMap::new());
        let view = Mat4::look_at_rh(Vec3::new(0., 0., 5.), Vec3::ZERO, Vec3::Y);
        let projection = Mat4::orthographic_rh(-2., 2., -2., 2., 0.1, 100.);
        for (play, editor) in [(0.2, None), (0.7, None), (0.7, Some(3.5_f32))] {
            frame.set_shader_time(play);
            let expected = editor.unwrap_or(play);
            let draw = DrawScene::from_frame(&frame);
            let navigation = NavigationOptions {
                view_key: ViewKey::Game,
                shader_time: editor,
                ..Default::default()
            };
            // Secondary Game cameras (and the split primary) draw this packet.
            let packet = camera_presentation::scene_packet(
                draw,
                &meshes,
                &textures,
                &navigation,
                &context,
                egui::vec2(96., 97.),
                (view, projection, projection),
                [0., 0., 5., 1.],
                Instant::now(),
            );
            assert!(packet.groups.iter().any(|g| g.binding.surface.is_some()));
            assert_eq!(
                packet.lighting.uniform.ambient[3], expected,
                "a Game camera packet at {play} s, editor clock {editor:?}"
            );
            let producers =
                TexturePackets::build(draw, &meshes, &textures, &navigation, &context, true)
                    .unwrap();
            assert_eq!(producers.scenes().count(), 1);
            for scene in producers.scenes() {
                assert_eq!(
                    scene.lighting.uniform.ambient[3], expected,
                    "a render texture at {play} s, editor clock {editor:?}"
                );
            }
        }
    }

    #[test]
    #[ignore = "requires a Vulkan adapter for camera texture readback"]
    fn camera_paths_advance_material_time_gpu_probe() {
        let harness = crate::particle_probe::Harness::new([193, 97], 1);
        let scene = timed_scene();
        let (meshes, textures) = (BTreeMap::new(), BTreeMap::new());
        // Game draws the split presentation; CameraPreview draws the primary
        // camera alone through the single-view path.
        let draw_once = |seconds: f32, key: ViewKey| {
            let mut frame =
                ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
            frame.set_shader_time(seconds);
            let mut receipt = FrameReceipt::default();
            let pixels = harness.composite(true, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    let mut navigation = NavigationOptions {
                        view_key: key,
                        player_view: true,
                        show_controls: false,
                        ..Default::default()
                    };
                    let surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                    let render = if key == ViewKey::Game {
                        render_game_draw_frame
                    } else {
                        render_viewport_draw_frame
                    };
                    receipt = render(
                        ui,
                        &frame,
                        &[],
                        &meshes,
                        &textures,
                        &mut navigation,
                        surface,
                    )
                    .receipt;
                });
            });
            assert!(receipt.is_fresh_painted());
            pixels
        };
        // A new material shader compiles on a worker; wait for it. The next
        // prepare promotes it, so the frame after that shows it.
        let draw = |seconds: f32, key: ViewKey| {
            draw_once(seconds, key);
            harness
                .render
                .renderer
                .write()
                .callback_resources
                .get_mut::<Resources>()
                .unwrap()
                .surface_banks
                .finish_pending();
            draw_once(seconds, key);
            draw_once(seconds, key)
        };
        let red = |pixels: &[u8], x: usize| i32::from(pixels[4 * (48 * 193 + x)]);
        // About 44 pixels a unit: the full view centres x 0 at pixel 96 and
        // each half of the split at 48 and 144. Panel at x -1, monitor at 1.
        let samples = [
            ("main viewport, panel", ViewKey::CameraPreview, 48),
            ("main viewport, render texture", ViewKey::CameraPreview, 144),
            ("primary Game camera, panel", ViewKey::Game, 20),
            ("primary Game camera, render texture", ViewKey::Game, 84),
            ("secondary Game camera, panel", ViewKey::Game, 116),
            ("secondary Game camera, render texture", ViewKey::Game, 180),
        ];
        let early = [ViewKey::CameraPreview, ViewKey::Game].map(|key| draw(0.2, key));
        let late = [ViewKey::CameraPreview, ViewKey::Game].map(|key| draw(0.7, key));
        fn image(images: &[Vec<u8>; 2], key: ViewKey) -> &[u8] {
            &images[usize::from(key == ViewKey::Game)]
        }
        // fract(time) in red: about 124 at 0.2 s and 218 at 0.7 s in sRGB.
        let frozen: Vec<_> = samples
            .iter()
            .filter_map(|&(label, key, x)| {
                let (before, after) = (red(image(&early, key), x), red(image(&late, key), x));
                eprintln!("{label}: red {before} -> {after}");
                (after <= before + 40).then(|| format!("{label}: red {before} -> {after}"))
            })
            .collect();
        assert!(
            frozen.is_empty(),
            "the material advances from 0.2 s to 0.7 s on every camera path: {frozen:#?}"
        );
        // Every camera path shows the same clock.
        for images in [&early, &late] {
            let main = red(image(images, ViewKey::CameraPreview), 48);
            for (label, key, x) in samples {
                let other = red(image(images, key), x);
                assert!(
                    (main - other).abs() <= 3,
                    "{label}: red {other}, main viewport {main}"
                );
            }
        }
    }

    /// A Shader Value reaches a single camera, both halves of a split and a
    /// render texture, in the first frame after it changes.
    #[test]
    #[ignore = "requires a Vulkan adapter for camera texture readback"]
    fn camera_paths_read_shader_values_gpu_probe() {
        use rot_scene::shader_values::{ShaderValue, ShaderValueKind, ShaderValues};
        const SOURCE: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return vec3(LEVEL, 0.25, 0.0); }";
        let harness = crate::particle_probe::Harness::new([193, 97], 1);
        let (meshes, textures) = (BTreeMap::new(), BTreeMap::new());
        let draw = |scene: &ComponentScene, level: f32, key: ViewKey| {
            let mut frame =
                ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
            frame.set_shader_values(Some(Arc::new(ShaderValues::new(&[ShaderValue {
                name: "level".into(),
                kind: ShaderValueKind::Number,
                default: [level, 0., 0., 0.],
            }]))));
            harness.composite(true, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    let mut navigation = NavigationOptions {
                        view_key: key,
                        player_view: true,
                        show_controls: false,
                        ..Default::default()
                    };
                    let surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                    let render = if key == ViewKey::Game {
                        render_game_draw_frame
                    } else {
                        render_viewport_draw_frame
                    };
                    render(
                        ui,
                        &frame,
                        &[],
                        &meshes,
                        &textures,
                        &mut navigation,
                        surface,
                    );
                });
            })
        };
        let settle = || {
            let mut renderer = harness.render.renderer.write();
            let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
            resources.surface_banks.finish_pending();
        };
        let shared = shaded_scene(&SOURCE.replace("LEVEL", "shared.level"));
        let written = shaded_scene(&SOURCE.replace("LEVEL", "0.7"));
        for (key, samples) in [
            (ViewKey::CameraPreview, &[48, 144][..]),
            (ViewKey::Game, &[20, 84, 116, 180][..]),
        ] {
            for scene in [&shared, &written] {
                draw(scene, 0.2, key);
                settle();
                draw(scene, 0.2, key);
            }
            // The panel's own texture camera is redrawn with its view.
            let dim = draw(&shared, 0.2, key);
            let bright = draw(&shared, 0.7, key);
            let expected = draw(&written, 0.7, key);
            let red = |pixels: &[u8], x: usize| i32::from(pixels[4 * (48 * 193 + x)]);
            for &x in samples {
                let [dim, bright, expected] =
                    [&dim, &bright, &expected].map(|pixels| red(pixels, x));
                eprintln!("{key:?} at {x}: {dim} -> {bright}, written in {expected}");
                assert!(bright > dim + 40, "{key:?} at {x}");
            }
            assert!(bright == expected, "{key:?} matches the number written in");
        }
    }

    #[test]
    #[ignore = "requires a Vulkan adapter for camera texture readback"]
    fn named_camera_texture_gpu_probe() {
        let harness = crate::particle_probe::Harness::new([193, 97], 4);
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("camera-monitor")).unwrap())
                .unwrap();
        let screen = |x, primary| CameraOutput::Viewport {
            rect: [x, 0., 0.5, 1.],
            primary,
            order: 0,
        };
        scene.objects.extend([
            camera("game", -8., screen(0., true)),
            camera("secondary", 8., screen(0.5, false)),
            // The relay sorts before the source by name. Dependency order wins.
            camera("relay-camera", -16., texture_output("relay", &["monitor"])),
            camera(
                "source-camera",
                0.,
                texture_output("source", &["monitor", "relay-panel", "excluded"]),
            ),
            panel("monitor", -8.),
            panel("relay-panel", -16.),
            panel("red", 0.),
            panel("blue", 4.),
            panel("green", 8.),
            panel("excluded", 0.),
        ]);
        scene.objects.last_mut().unwrap().transform.translation[2] = 2.;
        for (id, tint, render_texture) in [
            ("monitor", [1.; 3], Some("relay")),
            ("relay-panel", [1.; 3], Some("source")),
            ("red", [1., 0., 0.], None),
            ("blue", [0., 0., 1.], None),
            ("green", [0., 1., 0.], None),
            ("excluded", [1., 1., 0.], None),
        ] {
            scene.materials.insert(
                id.into(),
                OpaqueMaterial {
                    tint,
                    base_color_render_texture: render_texture
                        .map(|name| RenderTextureName(name.into())),
                    ..Default::default()
                },
            );
        }
        let draw = |scene: &ComponentScene, key: ViewKey| {
            let frame =
                ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
            let authored =
                (key == ViewKey::Scene).then(|| component_preview::project(scene).unwrap());
            let mut receipt = FrameReceipt::default();
            let pixels = harness.composite(true, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    let mut navigation = NavigationOptions {
                        view_key: key,
                        player_view: true,
                        show_controls: false,
                        shading_mode: ShadingMode::Unlit,
                        ..Default::default()
                    };
                    let surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                    let meshes = BTreeMap::new();
                    let textures = BTreeMap::new();
                    receipt = if let Some(authored) = &authored {
                        authored.render(ui, &[], &meshes, &textures, &mut navigation, surface)
                    } else if key == ViewKey::Game {
                        render_game_draw_frame(
                            ui,
                            &frame,
                            &[],
                            &meshes,
                            &textures,
                            &mut navigation,
                            surface,
                        )
                    } else {
                        render_viewport_draw_frame(
                            ui,
                            &frame,
                            &[],
                            &meshes,
                            &textures,
                            &mut navigation,
                            surface,
                        )
                    }
                    .receipt;
                });
            });
            assert!(receipt.is_fresh_painted());
            pixels
        };
        let pixel = |pixels: &[u8], x: usize, y: usize| {
            let i = 4 * (y * 193 + x);
            <[u8; 4]>::try_from(&pixels[i..i + 4]).unwrap()
        };
        let target = |key: ViewKey, name: &str| {
            let renderer = harness.render.renderer.read();
            let resources = renderer.callback_resources.get::<Resources>().unwrap();
            resources.camera_textures[key.index()]
                .as_ref()
                .unwrap()
                .targets
                .get(&RenderTextureName(name.into()))
                .map(|target| (target.size, target.generation))
        };

        let first = draw(&scene, ViewKey::Game);
        let baseline = pixel(&first, 145, 48);
        let red = pixel(&first, 48, 48);
        assert!(red[0] > 75 && red[2] < 25, "source red {red:?}");
        assert!(
            baseline[1] > 150 && baseline[0] < 25,
            "static green {baseline:?}"
        );
        let initial_target = target(ViewKey::Game, "source").unwrap();
        assert_eq!(initial_target.0, [93, 49]);
        {
            let renderer = harness.render.renderer.read();
            let resources = renderer.callback_resources.get::<Resources>().unwrap();
            let source = &resources.camera_textures[ViewKey::Game.index()]
                .as_ref()
                .unwrap()
                .targets[&RenderTextureName("source".into())];
            let expected_samples =
                supported_samples(&harness.render.adapter, &harness.render.device, 4);
            let intermediate = source.scene.target.as_ref().unwrap();
            assert_eq!(intermediate.samples, expected_samples);
            assert_eq!(
                intermediate.depth.texture().sample_count(),
                expected_samples
            );
            assert_eq!(source.color.texture().sample_count(), 1);
            eprintln!("camera render texture intermediate uses {expected_samples}× MSAA");
        }

        scene.objects[3].transform.translation[0] = 4.;
        let moved = draw(&scene, ViewKey::Game);
        let blue = pixel(&moved, 48, 48);
        assert!(blue[2] > 75 && blue[0] < 25, "source blue {blue:?}");
        assert_eq!(pixel(&moved, 145, 48), baseline);
        assert_eq!(target(ViewKey::Game, "source"), Some(initial_target));

        let authored = draw(&scene, ViewKey::Scene);
        assert_eq!(
            pixel(&authored, 96, 48),
            blue,
            "the authored Scene samples the texture"
        );
        let preview = draw(&scene, ViewKey::CameraPreview);
        assert_eq!(
            pixel(&preview, 96, 48),
            blue,
            "the camera preview samples the texture without splitting"
        );
        if let Component::Camera {
            output: Some(CameraOutput::Texture { size, .. }),
            ..
        } = &mut scene.objects[3].components[0].kind
        {
            *size = [97, 51];
        }
        let resized = draw(&scene, ViewKey::Game);
        assert_eq!(pixel(&resized, 48, 48), blue);
        let resized_target = target(ViewKey::Game, "source").unwrap();
        assert_eq!(resized_target.0, [97, 51]);
        assert!(resized_target.1 > initial_target.1);
        assert_eq!(
            target(ViewKey::CameraPreview, "source").unwrap().0,
            [93, 49]
        );

        // Disable the relay whose result is drawn directly by the monitor;
        // the fallback should be the ordinary visible missing Base Color.
        scene.objects[2].enabled = false;
        let disabled = draw(&scene, ViewKey::Game);
        let fallback = pixel(&disabled, 48, 48);
        assert!(
            fallback[0] > 150 && fallback[2] > 150 && fallback[1] < 25,
            "{fallback:?}"
        );
        assert!(target(ViewKey::Game, "relay").is_none());
        assert_eq!(pixel(&disabled, 145, 48), baseline);
    }

    /// A Post Process Volume box around the camera position `x, 0, 5`.
    fn volume(id: &str, x: f32, weight: f32, saturation: f32) -> ObjectNode {
        object(
            id,
            x,
            5.,
            [1.; 3],
            Component::PostProcessVolume(saturation_volume(weight, saturation)),
        )
    }

    pub(crate) fn saturation_volume(
        weight: f32,
        saturation: f32,
    ) -> rot_scene::post_volume::PostProcessVolume {
        use rot_scene::post_effects::{PostValue, POST_FIELDS};
        let mut volume = rot_scene::post_volume::PostProcessVolume {
            size: [4.; 3],
            weight,
            ..Default::default()
        };
        let index = POST_FIELDS
            .iter()
            .position(|field| field.path() == "grading.saturation")
            .unwrap();
        volume
            .overrides
            .set(index, Some(PostValue::Number(saturation)));
        volume
    }

    fn volume_packet(draw: DrawScene<'_>, x: f32) -> SceneCallback {
        let view = Mat4::look_at_rh(Vec3::new(x, 0., 5.), Vec3::new(x, 0., 0.), Vec3::Y);
        let projection = Mat4::orthographic_rh(-2., 2., -2., 2., 0.1, 100.);
        camera_presentation::scene_packet(
            draw,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &NavigationOptions {
                view_key: ViewKey::Game,
                ..Default::default()
            },
            &egui::Context::default(),
            egui::vec2(64., 64.),
            (view, projection, projection),
            // An orthographic camera packs a direction here, not its eye.
            [0., 0., 1., 0.],
            Instant::now(),
        )
    }

    fn volume_scene(objects: Vec<ObjectNode>) -> ComponentScene {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("volumes")).unwrap()).unwrap();
        scene.display = rot_scene::DisplayProfile::SurfaceHdr { exposure_stops: 0. };
        scene.post_process = Some(rot_scene::PostProcess {
            grading: rot_scene::ColorGradingSettings {
                contrast: 1.2,
                ..Default::default()
            },
            ..Default::default()
        });
        scene.objects.extend(objects);
        scene
    }

    #[test]
    fn each_view_resolves_its_own_volumes_and_none_leaves_the_scene_settings() {
        let own = volume_scene(vec![panel("a", 0.)]);
        let frame = ComponentDrawPlan::build_initial_frame(&own, 1, &Default::default()).unwrap();
        let packet = volume_packet(DrawScene::from_frame(&frame), -8.);
        assert_eq!(packet.post_process, own.post_process);

        // Two split-screen views, each standing in its own volume.
        let split = volume_scene(vec![
            volume("grey", -8., 1., 0.),
            volume("vivid", 8., 1., 2.),
        ]);
        let frame = ComponentDrawPlan::build_initial_frame(&split, 1, &Default::default()).unwrap();
        let draw = DrawScene::from_frame(&frame);
        assert_eq!(draw.post_volumes.len(), 2);
        let saturation = |x| {
            volume_packet(draw, x)
                .post_process
                .unwrap()
                .grading
                .saturation
        };
        assert_eq!(saturation(-8.), 0.);
        assert_eq!(saturation(8.), 2.);
        let outside = volume_packet(draw, 0.).post_process.unwrap();
        assert_eq!(Some(outside), split.post_process, "between the volumes");
        assert_eq!(
            frame.post_process(),
            split.post_process.as_ref(),
            "the frame keeps its own settings"
        );
    }

    #[test]
    fn a_camera_feed_resolves_its_volume_once_for_its_own_camera() {
        // The feed camera stands in a half-weight volume; the screen camera
        // is far outside it.
        let scene = volume_scene(vec![
            camera("feed-camera", -8., texture_output("feed", &[])),
            volume("half", -8., 0.5, 0.),
            panel("monitor", 30.),
        ]);
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
        let draw = DrawScene::from_frame(&frame);
        let screen = volume_packet(draw, 30.);
        assert_eq!(screen.post_process, scene.post_process);
        let navigation = NavigationOptions {
            view_key: ViewKey::Game,
            ..Default::default()
        };
        let producers = TexturePackets::build(
            draw,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &navigation,
            &egui::Context::default(),
            true,
        )
        .unwrap();
        let feeds: Vec<_> = producers.scenes().collect();
        assert_eq!(feeds.len(), 1);
        let feed = feeds[0].post_process.as_ref().unwrap();
        assert_eq!(feed.grading.saturation, 0.5, "half once, not a quarter");
        assert_eq!(feed.grading.contrast, 1.2);
    }
}
