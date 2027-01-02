//! Game-only presentation of multiple cameras in one renderer slot.
use super::*;
use camera_texture::{color_bytes, color_target, CameraTextureBank};
use lod_memory::Place;
use post_velocity::hash_id;
use render_views::RegisteredCallback;
use rot_scene::camera_output::CameraOutput;
use rot_scene::component_scene::TransformCameraPose;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PixelRect {
    min: [u32; 2],
    max: [u32; 2],
}

impl PixelRect {
    fn size(self) -> [u32; 2] {
        std::array::from_fn(|axis| self.max[axis] - self.min[axis])
    }

    fn points(self, origin: [f64; 2], dpi: f32) -> egui::Rect {
        let point = |pixel: [u32; 2]| {
            let [x, y] = std::array::from_fn(|axis| {
                ((origin[axis] + f64::from(pixel[axis])) / f64::from(dpi)) as f32
            });
            egui::pos2(x, y)
        };
        egui::Rect::from_min_max(point(self.min), point(self.max))
    }

    fn set_viewport(self, pass: &mut wgpu::RenderPass<'_>) {
        let [width, height] = self.size();
        pass.set_viewport(
            self.min[0] as f32,
            self.min[1] as f32,
            width as f32,
            height as f32,
            0.,
            1.,
        );
    }

    fn letterbox(self, aspect: Option<f32>) -> Self {
        let [x, y, w, h] = camera_content_pixels(self.size(), aspect);
        Self {
            min: [self.min[0] + x, self.min[1] + y],
            max: [self.min[0] + x + w, self.min[1] + y + h],
        }
    }
}

fn snap_rect(rect: egui::Rect, dpi: f32) -> ([f64; 2], [u32; 2]) {
    let snap = |p: egui::Pos2| [p.x, p.y].map(|v| f64::from((v * dpi).round()));
    let min = snap(rect.min);
    let max = snap(rect.max);
    (
        min,
        std::array::from_fn(|axis| (max[axis] - min[axis]) as u32),
    )
}

fn viewport_pixels(size: [u32; 2], rect: [f32; 4]) -> Option<PixelRect> {
    // Lua's screen conversions use the same rounding.
    rot_scene::camera_screen::viewport_pixels(size, rect).map(|[x0, y0, x1, y1]| PixelRect {
        min: [x0, y0],
        max: [x1, y1],
    })
}

fn parent_content(rect: egui::Rect, dpi: f32, camera: Option<TransformCameraPose>) -> egui::Rect {
    camera
        .and_then(|camera| camera.aspect_ratio)
        .and_then(|aspect| transform_camera_viewport(rect, dpi, aspect))
        .map_or(rect, |(content, _)| content)
}

/// Where a viewport camera's picture is drawn inside the Game image.
pub(super) fn viewport_rect(
    rect: egui::Rect,
    dpi: f32,
    gameplay: Option<TransformCameraPose>,
    viewport: [f32; 4],
    aspect: Option<f32>,
) -> Option<egui::Rect> {
    let (origin, size) = snap_rect(parent_content(rect, dpi, gameplay), dpi);
    let pixels = viewport_pixels(size, viewport)?.letterbox(aspect);
    Some(pixels.points(origin, dpi))
}

/// Resolve the same primary region used by the Game image. An auxiliary-only
/// frame has no gameplay pointer region, but still has a presentation surface.
pub fn game_camera_content(
    frame: &rot_scene::SceneDrawFrame,
    rect: egui::Rect,
    dpi: f32,
    camera: Option<TransformCameraPose>,
) -> Option<egui::Rect> {
    let rect = parent_content(rect, dpi, camera);
    if !frame.has_screen_camera_outputs() {
        return Some(rect);
    }
    if camera.is_none()
        && frame
            .hierarchy()
            .map_or(frame.scene().player_view.is_none(), |draw| {
                draw.player_view().is_none()
            })
    {
        return None;
    }
    let (origin, size) = snap_rect(rect, dpi);
    let normalized = frame
        .primary_viewport()
        .map_or([0., 0., 1., 1.], |(rect, _)| rect);
    viewport_pixels(size, normalized).map(|pixels| pixels.points(origin, dpi))
}

pub fn render_game_draw_frame(
    ui: &mut egui::Ui,
    frame: &rot_scene::SceneDrawFrame,
    selected: &[&str],
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    navigation: &mut NavigationOptions,
    surface: ViewportSurface,
) -> ViewportInteraction {
    render_game_draw_frame_to(
        ui,
        frame,
        selected,
        meshes,
        textures,
        navigation,
        surface,
        game_capture::DrawOutput::Window,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_game_draw_frame_to(
    ui: &mut egui::Ui,
    frame: &rot_scene::SceneDrawFrame,
    selected: &[&str],
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    navigation: &mut NavigationOptions,
    surface: ViewportSurface,
    output_target: game_capture::DrawOutput<'_>,
) -> ViewportInteraction {
    if !frame.has_screen_camera_outputs() {
        return render_viewport_draw_frame_to(
            ui,
            frame,
            selected,
            meshes,
            textures,
            navigation,
            surface,
            output_target,
        );
    }
    let camera = surface.transform_camera.or(frame.transform_camera());
    let rect = surface.rect;
    let context = output_target.render_context(ui.ctx());
    let dpi = ui.ctx().pixels_per_point();
    let parent = parent_content(rect, dpi, camera);
    let (origin, size) = snap_rect(parent, dpi);
    let player_content = game_camera_content(frame, rect, dpi, camera);
    let start = Instant::now();
    let draw = DrawScene::from_frame(frame);
    let mut regions = Vec::new();
    let mut primary_matrices = (Mat4::IDENTITY, Mat4::IDENTITY, Mat4::IDENTITY);
    // Where each view's debug labels go, and its camera.
    let mut label_views = Vec::new();
    // Snap to Pixels uses the pixels each region is drawn at: a fixed
    // resolution's, as the presentation draws it, or the screen's.
    let drawn_ppp = navigation
        .fixed_resolution
        .filter(|_| rect.is_positive())
        .map_or(dpi, |[width, _]| width as f32 / rect.width());
    let drawn = |points: egui::Vec2| {
        let pixels = (points * drawn_ppp).round();
        (pixels.x >= 1.0 && pixels.y >= 1.0).then_some([pixels.x as u32, pixels.y as u32])
    };
    let snaps = |id: &str| {
        rot_scene::camera_screen::snaps_to_pixels(
            frame
                .hierarchy()
                .map_or(&[], |hierarchy| hierarchy.pixel_snap()),
            Some(id),
        )
    };
    let snap = |pose: TransformCameraPose, id: &str, points: egui::Vec2| match drawn(points) {
        Some(pixels) if snaps(id) => rot_scene::camera_screen::snap_to_pixels(pose, pixels),
        _ => pose,
    };

    if let Some(content) = player_content {
        let orbit = || {
            draw.prepared.map_or_else(
                || draw.scene.resolve_player_view().ok().flatten(),
                |h| h.player_view(),
            )
        };
        let aspect = content.aspect_ratio();
        let active = frame
            .active_camera()
            .map_or("", |camera| camera.component_id.as_str());
        let resolved = if let Some(camera) = camera {
            transform_camera_matrices(
                TransformCameraPose {
                    aspect_ratio: None,
                    ..snap(camera, active, content.size())
                },
                aspect,
            )
            .map(|matrices| (matrices, transform_camera_eye_mode(camera)))
        } else {
            orbit().and_then(|orbit| {
                player_matrices(orbit, aspect)
                    .map(|matrices| (matrices, player_view_camera(orbit).eye_mode()))
            })
        };
        if let Some((matrices, eye)) = resolved {
            primary_matrices = matrices;
            label_views.push((content, matrices.1 * matrices.0));
            let (normalized, order) = frame.primary_viewport().unwrap_or(([0., 0., 1., 1.], 0));
            let id = frame
                .active_camera()
                .map_or("", |camera| camera.component_id.as_str());
            regions.push(Region {
                id: id.into(),
                order,
                normalized,
                aspect: None,
                primary: true,
                scene: scene_packet(
                    draw.for_camera(Some(id)),
                    meshes,
                    textures,
                    navigation,
                    context,
                    content.size(),
                    matrices,
                    eye,
                    start,
                ),
            });
        }
    }
    for output in frame.camera_outputs() {
        let CameraOutput::Viewport { rect, order, .. } = output.output.as_ref() else {
            continue;
        };
        let Some(pixels) = viewport_pixels(size, *rect) else {
            continue;
        };
        // Shake moves only the drawn view.
        let pose = frame.shaken_pose(&output.component_id, output.pose);
        let content = pixels.letterbox(pose.aspect_ratio);
        let [width, height] = content.size();
        let drawn_pose = snap(
            pose,
            &output.component_id,
            content.points(origin, dpi).size(),
        );
        let Some(matrices) = transform_camera_matrices(drawn_pose, width as f32 / height as f32)
        else {
            continue;
        };
        label_views.push((content.points(origin, dpi), matrices.1 * matrices.0));
        regions.push(Region {
            id: output.component_id.clone(),
            order: *order,
            normalized: *rect,
            aspect: output.pose.aspect_ratio,
            primary: false,
            scene: scene_packet(
                DrawScene {
                    lod_place: Place::Region(hash_id(&output.component_id)),
                    ..draw.for_camera(Some(&output.component_id))
                },
                meshes,
                textures,
                navigation,
                context,
                content.points(origin, dpi).size(),
                matrices,
                transform_camera_eye_mode(pose),
                start,
            ),
        });
    }
    regions.sort_unstable_by(|a, b| (a.order, &a.id).cmp(&(b.order, &b.id)));
    let parent = PixelRect {
        min: [0, 0],
        max: size,
    }
    .points(origin, dpi);
    ui.painter().rect_filled(rect, 0., egui::Color32::BLACK);
    let receipt = FrameReceipt(Arc::new(FrameEvidence {
        view_key: navigation.view_key,
        view_content_epoch: navigation.view_content_epoch,
        scene_callback_queued: parent.is_positive(),
        ..Default::default()
    }));
    if parent.is_positive() {
        let callback = RegisteredCallback::Presentation(Arc::new(Presentation {
            receipt: receipt.clone(),
            context: context.clone(),
            scene_id: draw.scene.id.as_str().into(),
            size: parent.size(),
            pixels_per_point: navigation
                .fixed_resolution
                .filter(|_| rect.is_positive())
                .map(|[width, _]| width as f32 / rect.width()),
            textures: camera_texture::TexturePackets::build(
                draw,
                meshes,
                textures,
                navigation,
                context,
                regions.iter().any(|region| {
                    region
                        .scene
                        .groups
                        .iter()
                        .any(|group| group.binding.render_texture.is_some())
                }),
            ),
            regions,
        }));
        let window = output_target.is_window();
        output_target.submit(ui.painter(), parent, callback);
        if let Some(shapes) = draw.debug_shapes.filter(|_| window) {
            for (rect, view_projection) in label_views {
                crate::debug_lines::paint_labels(ui.painter(), rect, view_projection, shapes);
            }
        }
    }
    let (view, projection, gizmo_projection) = primary_matrices;
    ViewportInteraction {
        receipt,
        rect,
        player_content,
        response: surface.response,
        picked: None,
        box_selection: None,
        fit_attempted: false,
        fit_error: None,
        view: view.to_cols_array_2d(),
        projection: projection.to_cols_array_2d(),
        gizmo_projection: gizmo_projection.to_cols_array_2d(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn scene_packet(
    draw: DrawScene<'_>,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    navigation: &NavigationOptions,
    context: &egui::Context,
    size: egui::Vec2,
    (view, projection, _): (Mat4, Mat4, Mat4),
    camera_eye_mode: [f32; 4],
    start: Instant,
) -> SceneCallback {
    let scene = draw.scene;
    let (mut lighting, shadow, _) = pack_view_lighting(draw, textures);
    let camera = projection * view;
    let view_post = crate::post_volumes::for_view(&draw, view);
    let post = view_post.as_ref().or(draw.post_process);
    let screen_color = crate::post_volumes::screen_color(&draw, navigation, view);
    let draw = DrawScene {
        shader_time: material_shader::view_time(navigation.shader_time, draw.shader_time),
        motion_vectors: crate::post_velocity::wanted(post, navigation),
        lod_bias: navigation.quality.lod_bias.get(),
        pixels: [
            draw.pixels[0].max(size.x * context.pixels_per_point()),
            draw.pixels[1].max(size.y * context.pixels_per_point()),
        ],
        world_ui: navigation.world_ui.as_ref(),
        atlases: navigation.atlases.as_deref(),
        ..draw
    };
    let lod_memory = crate::lod_memory::begin(context, navigation, &draw, camera, camera_eye_mode);
    let PreparedDraws {
        mut groups,
        particles,
        culled_objects,
        baked_starts,
        velocity,
        shapes,
        lights_2d,
        ..
    } = build_draw_groups::<false>(
        &DrawScene {
            lod_memory: lod_memory.as_ref(),
            ..draw
        },
        scene,
        meshes,
        textures,
        &[],
        false,
        camera,
        camera_eye_mode,
        shadow.is_some() || !lighting.local_shadow_casters.is_empty(),
    );
    if let Some(memory) = lod_memory {
        memory.finish();
    }
    for group in &mut groups {
        group.qualify_assets();
    }
    material_shader::set_view_values(&mut lighting, &groups, navigation, &draw);
    lighting.lights_2d = lights_2d.map(Arc::new);
    SceneCallback {
        motion: draw.motion_frame(navigation),
        flares: crate::flares::ViewFlares::new(
            &draw,
            textures,
            (view, projection),
            material_shader::view_time(navigation.shader_time, draw.shader_time),
            true,
        ),
        underwater: crate::underwater::ViewWater::new(
            &draw,
            (view, projection),
            material_shader::view_time(navigation.shader_time, draw.shader_time),
        ),
        velocity,
        receipt: FrameReceipt(Arc::new(FrameEvidence {
            view_key: navigation.view_key,
            view_content_epoch: navigation.view_content_epoch,
            picture: navigation.picture,
            ..Default::default()
        })),
        groups,
        particles,
        skin_matrices: crate::shape_gpu::matrices(draw.skin_matrices, &shapes),
        camera: camera.to_cols_array(),
        inv_camera: camera.inverse().to_cols_array(),
        cluster_camera: ClusterCamera::from_matrices(view, projection),
        camera_view: view.to_cols_array(),
        camera_projection: projection.to_cols_array(),
        show_editor_grid: false,
        camera_eye_mode,
        display: scene.display,
        background: scene.background,
        sky: scene.sky,
        sky_image: resolve_sky_image(scene, textures),
        reflection_probes: local_reflections::Plan::new(draw.reflection_probes, textures),
        light_probes: crate::light_probes::Plan::with_volumes(
            draw.light_probes,
            draw.light_probe_volumes,
            textures,
        ),
        baked_lighting: draw.baked_lighting(textures, baked_starts),
        fog: scene.fog,
        post_process: post.cloned(),
        post_extras: crate::post_extras::Input::new(
            post,
            textures,
            material_shader::view_time(navigation.shader_time, draw.shader_time),
        ),
        shading_mode: navigation.shading_mode,
        screen_color,
        lighting,
        size,
        cpu_us: start.elapsed().as_secs_f64() * 1.0e6,
        culled_objects,
        shadow,
        context: context.clone(),
        prepared: std::sync::atomic::AtomicBool::new(false),
        quality: navigation.quality,
        fixed_size: None,
        debug_lines: crate::debug_lines::with_pieces(draw.debug_shapes),
        shadow_distance: scene.shadow_distance,
        wind: crate::foliage_wind::uniform(
            draw.wind,
            material_shader::view_time(navigation.shader_time, draw.shader_time),
        ),
    }
}

struct Region {
    id: Arc<str>,
    order: i32,
    normalized: [f32; 4],
    aspect: Option<f32>,
    primary: bool,
    scene: SceneCallback,
}

pub(super) struct Presentation {
    pub receipt: FrameReceipt,
    pub context: egui::Context,
    scene_id: Arc<str>,
    size: egui::Vec2,
    /// A fixed Game resolution as pixels per point for the whole view, so
    /// the split views and the composed image draw at that resolution.
    pixels_per_point: Option<f32>,
    regions: Vec<Region>,
    textures: Option<camera_texture::TexturePackets>,
}

pub(super) struct PresentationGpu {
    generation: u64,
    epoch: u64,
    scene_id: Arc<str>,
    views: BTreeMap<Arc<str>, ViewResources>,
    pipelines: PresentationPipelines,
    target: Option<PresentationTarget>,
}

struct PresentationTarget {
    color: wgpu::TextureView,
    bind: wgpu::BindGroup,
    size: [u32; 2],
    receipt: Weak<FrameEvidence>,
    layout: Vec<RegionLayout>,
}

struct RegionLayout {
    id: Arc<str>,
    screen_color: Option<PreparedScreenColor>,
    normalized: [f32; 4],
    aspect: Option<f32>,
}

impl From<&Region> for RegionLayout {
    fn from(region: &Region) -> Self {
        Self {
            id: region.id.clone(),
            screen_color: region.scene.screen_color().cloned(),
            normalized: region.normalized,
            aspect: region.aspect,
        }
    }
}

pub(super) fn display_to_color_pipeline(
    device: &wgpu::Device,
    r: &SharedResources,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::include_wgsl!("composite.wgsl"));
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("camera display conversion"),
        bind_group_layouts: &[Some(&r.composite_layout)],
        immediate_size: 0,
    });
    composite_pipeline(device, &shader, "fs_display", COLOR, Some(&layout))
}

pub(super) fn composite_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    entry: &str,
    format: wgpu::TextureFormat,
    layout: Option<&wgpu::PipelineLayout>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("camera presentation"),
        layout,
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

struct PresentationPipelines {
    region: wgpu::RenderPipeline,
    black: wgpu::RenderPipeline,
    screen: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}

impl PresentationPipelines {
    fn new(device: &wgpu::Device, r: &SharedResources) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("composite.wgsl"));
        Self {
            region: display_to_color_pipeline(device, r),
            black: composite_pipeline(device, &shader, "fs_black", COLOR, None),
            screen: composite_pipeline(
                device,
                &shader,
                if r.output_format.is_srgb() {
                    "fs"
                } else {
                    "fs_gamma"
                },
                r.output_format,
                None,
            ),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor::default()),
        }
    }

    fn target(&self, device: &wgpu::Device, size: [u32; 2]) -> PresentationTarget {
        let color = color_target(device, size, "game presentation");
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("game presentation color"),
            layout: &self.screen.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        PresentationTarget {
            color,
            bind,
            size,
            receipt: Weak::new(),
            layout: Vec::new(),
        }
    }
}

impl Presentation {
    fn matches_layout(&self, layout: &[RegionLayout]) -> bool {
        self.regions.len() == layout.len()
            && self.regions.iter().zip(layout).all(|(region, layout)| {
                region.id == layout.id
                    && region.normalized == layout.normalized
                    && region.aspect == layout.aspect
                    && screen_color::same(region.scene.screen_color(), layout.screen_color.as_ref())
            })
    }

    pub(super) fn scenes(&self) -> impl Iterator<Item = &SceneCallback> + Clone {
        self.textures
            .iter()
            .flat_map(camera_texture::TexturePackets::scenes)
            .chain(self.regions.iter().map(|region| &region.scene))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode(
        &self,
        resources: &mut Resources,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        pending: bool,
        start: Instant,
    ) {
        let key = self.receipt.view_key();
        let index = key.index();
        if resources.retired[index].is_some() {
            return;
        }
        let fixed_screen;
        let screen = match self.pixels_per_point {
            Some(pixels_per_point) => {
                fixed_screen = egui_wgpu::ScreenDescriptor {
                    size_in_pixels: screen.size_in_pixels,
                    pixels_per_point,
                };
                &fixed_screen
            }
            None => screen,
        };
        // The scene path owns a different camera/target configuration for
        // this public slot. Release it when the presentation takes over.
        resources.views[index] = None;
        let epoch = self.receipt.0.view_content_epoch;
        let shared = &mut resources.shared;
        let slot = &mut resources.presentations[index];
        let gpu = slot.get_or_insert_with(|| {
            let generation = resources.next_generation;
            resources.next_generation += 1;
            PresentationGpu {
                generation,
                epoch,
                scene_id: self.scene_id.clone(),
                views: BTreeMap::new(),
                pipelines: PresentationPipelines::new(device, shared),
                target: None,
            }
        });
        if gpu.epoch != epoch || gpu.scene_id != self.scene_id {
            gpu.epoch = epoch;
            gpu.scene_id = self.scene_id.clone();
            gpu.views.clear();
            gpu.target = None;
        }
        let max_edge = device.limits().max_texture_dimension_2d;
        let size = format_target_size(self.size, screen.pixels_per_point, max_edge, 1, COLOR);
        let mut budget = MAX_TARGET_BYTES.saturating_sub(color_bytes(size));
        let mut admitted = BTreeSet::new();
        // Keep the primary target when overlaps fill the private target budget.
        for region in self
            .regions
            .iter()
            .filter(|region| region.primary)
            .chain(self.regions.iter().filter(|region| !region.primary))
        {
            let (_, format, samples) = region.scene.target_mode(shared);
            let size = region.scene.scaled(format_target_size(
                region.scene.size,
                screen.pixels_per_point,
                max_edge,
                samples,
                format,
            ));
            let cost = format_target_bytes(size, samples, format);
            if cost <= budget {
                admitted.insert(region.id.as_ref());
                budget -= cost;
            }
        }
        let camera_bank = &mut resources.camera_textures[index];
        if let Some(packets) = &self.textures {
            CameraTextureBank::encode(
                camera_bank,
                packets,
                key,
                epoch,
                &mut resources.next_generation,
                shared,
                device,
                queue,
                screen,
                encoder,
                budget,
                pending,
            );
        } else {
            *camera_bank = None;
        }
        gpu.views.retain(|id, _| admitted.contains(id.as_ref()));
        let mut ready = !pending;
        for region in self
            .regions
            .iter()
            .filter(|region| admitted.contains(region.id.as_ref()))
        {
            if let Some(bank) = camera_bank.as_mut().filter(|_| !pending) {
                bank.prepare_materials(device, &mut shared.materials, &region.scene);
            }
            let view = gpu.views.entry(region.id.clone()).or_insert_with(|| {
                let mut view = ViewResources::new(shared, device, queue, key);
                view.generation = gpu.generation;
                if !region.primary {
                    view.metrics = MetricsHandle::default();
                    view.timestamps = None;
                }
                view
            });
            region.scene.encode(
                device, queue, screen, encoder, shared, view, pending, start, None,
            );
            shared.materials.camera_bindings.clear();
            ready &= region
                .scene
                .prepared
                .load(std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(bank) = camera_bank {
            bank.finish_frame();
        }
        if !ready {
            if let Some(target) = gpu
                .target
                .as_mut()
                .filter(|target| target.size == size && self.matches_layout(&target.layout))
            {
                target.receipt = Arc::downgrade(&self.receipt.0);
                self.receipt.retained(gpu.generation, 0);
            }
            return;
        }
        if gpu.target.as_ref().is_none_or(|target| target.size != size) {
            gpu.target = Some(gpu.pipelines.target(device, size));
        }
        let target = gpu.target.as_mut().expect("game presentation target");
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("game camera composition"),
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
            for region in &self.regions {
                let Some(rect) = viewport_pixels(size, region.normalized) else {
                    continue;
                };
                let content = rect.letterbox(region.aspect);
                let camera = gpu
                    .views
                    .get(&region.id)
                    .and_then(|view| view.target.as_ref());
                if rect != content || camera.is_none() {
                    rect.set_viewport(&mut pass);
                    pass.set_pipeline(&gpu.pipelines.black);
                    pass.draw(0..3, 0..1);
                }
                if let Some(camera) = camera {
                    content.set_viewport(&mut pass);
                    let view = gpu.views.get(&region.id).expect("the region's view");
                    let (pipeline, groups) = crate::composite_draw(
                        shared,
                        region.scene.screen_color(),
                        view,
                        Some(&gpu.pipelines.region),
                    );
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &camera.bind, &[]);
                    crate::set_composite_groups(&mut pass, groups);
                    pass.draw(0..3, 0..1);
                }
            }
        }
        if !self.matches_layout(&target.layout) {
            target.layout = self.regions.iter().map(RegionLayout::from).collect();
        }
        target.receipt = Arc::downgrade(&self.receipt.0);
        self.receipt.encoded(gpu.generation, 0);
    }
}

impl Presentation {
    pub(super) fn composite(&self, pass: &mut wgpu::RenderPass<'static>, resources: &Resources) {
        let receipt = &self.receipt;
        let Some(gpu) = &resources.presentations[receipt.view_key().index()] else {
            return;
        };
        if let Some(target) = &gpu.target {
            if target.receipt.as_ptr() == Arc::as_ptr(&receipt.0)
                && receipt.matches_configuration(gpu.generation, 0)
            {
                pass.set_pipeline(&gpu.pipelines.screen);
                pass.set_bind_group(0, &target.bind, &[]);
                pass.draw(0..3, 0..1);
                receipt.painted();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::component_scene::{
        CameraView, Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
        OrthographicClip, TransformLens, TransformOrthographic,
    };
    use rot_scene::{ComponentDrawPlan, OpaqueMaterial, Session};

    #[test]
    fn split_edges_are_shared_at_fractional_dpi() {
        let dpi = 1.25;
        let rect = egui::Rect::from_min_max(egui::pos2(3.4, 5.6), egui::pos2(84.4, 66.4));
        let (origin, size) = snap_rect(rect, dpi);
        assert_eq!(size, [102, 76]);
        let odd_size = [size[0] - 1, size[1] - 1];
        let left = viewport_pixels(odd_size, [0., 0., 0.5, 1.]).unwrap();
        let right = viewport_pixels(odd_size, [0.5, 0., 0.5, 1.]).unwrap();
        assert_eq!(left.max[0], 51);
        assert_eq!(
            left.points(origin, dpi).max.x,
            right.points(origin, dpi).min.x
        );
        let bottom = viewport_pixels(odd_size, [0., 0., 1., 0.5]).unwrap();
        let top = viewport_pixels(odd_size, [0., 0.5, 1., 0.5]).unwrap();
        assert_eq!(top.max[1], 37);
        assert_eq!(top.max[1], bottom.min[1]);
        let clipped = viewport_pixels(odd_size, [0.8, 0., 0.25, 1.]).unwrap();
        assert_eq!(clipped.max, odd_size);
        assert!(viewport_pixels(odd_size, [0., 0., 0.001, 1.]).is_none());

        let first = viewport_pixels([5, 5], [0.1, 0.1, 0.6, 0.6]).unwrap();
        let following = viewport_pixels([5, 5], [0.7, 0.7, 0.3, 0.3]).unwrap();
        assert_eq!(first.max[0], following.min[0]);
        assert_eq!(first.min[1], following.max[1]);
    }

    fn node(id: &str, translation: [f32; 3], scale: [f32; 3], kind: Component) -> ObjectNode {
        ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            transform: rot_scene::Transform {
                translation,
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

    #[test]
    #[ignore = "requires a Vulkan adapter for viewport readback"]
    fn split_screen_fixed_resolution_gpu_probe() {
        let harness = crate::particle_probe::Harness::new([193, 97], 1);
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("split")).unwrap()).unwrap();
        for (id, x, rect, primary) in [
            ("a-camera", -8., [0., 0., 0.5, 1.], true),
            ("z-camera", 8., [0.5, 0., 0.5, 1.], false),
        ] {
            scene.objects.push(node(
                id,
                [x, 0., 5.],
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
                    output: Some(CameraOutput::Viewport {
                        rect,
                        primary,
                        order: 0,
                    }),
                    post_processing: Default::default(),
                    hidden_layers: 0,
                },
            ));
        }
        scene.objects.push(node(
            "cube",
            [-8., 0., 0.],
            [1.5, 1.5, 1.],
            Component::MeshRenderer {
                geometry: Geometry::Cube,
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                tint: [1.; 4],
                cast_shadows: Default::default(),
                is_static: false,
            },
        ));
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
        // The primary half's scene target with and without a fixed size of
        // four times the view's pixels.
        let draw = |fixed: Option<[u32; 2]>| {
            for _ in 0..8 {
                let mut receipt = FrameReceipt::default();
                harness.composite(false, |ui| {
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        let mut navigation = NavigationOptions {
                            view_key: ViewKey::Game,
                            show_controls: false,
                            fixed_resolution: fixed,
                            ..Default::default()
                        };
                        let surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                        receipt = render_game_draw_frame(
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
                if receipt.is_fresh_painted() {
                    return view_metrics(&harness.render, ViewKey::Game)
                        .unwrap()
                        .lock()
                        .unwrap()
                        .target_size;
                }
            }
            panic!("the split Game view never painted");
        };
        let free = draw(None);
        let fixed = draw(Some([772, 388]));
        let back = draw(None);
        eprintln!("GPU probe: split screen fixed resolution: primary half {free:?} free, {fixed:?} at 772 x 388");
        assert_eq!(fixed, free.map(|edge| edge * 4));
        assert_eq!(back, free);
    }

    #[test]
    #[ignore = "requires a Vulkan adapter for viewport readback"]
    fn game_camera_presentation_gpu_probe() {
        let harness = crate::particle_probe::Harness::new([193, 97], 1);
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("split")).unwrap()).unwrap();
        // Insert the later camera first so authored object order cannot
        // accidentally determine which camera owns the overlapping pixels.
        for (id, x, primary, first) in [("z-camera", 8., false, 0.45), ("a-camera", -8., true, 0.)]
        {
            scene.objects.push(node(
                id,
                [x, 0., 5.],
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
                    output: Some(CameraOutput::Viewport {
                        rect: [first, 0.1, 0.55, 0.8],
                        primary,
                        order: 0,
                    }),
                    post_processing: Default::default(),
                    hidden_layers: 0,
                },
            ));
        }
        for (id, x, tint) in [("red", -8., [1., 0., 0.]), ("green", 8., [0., 1., 0.])] {
            scene.materials.insert(
                id.into(),
                OpaqueMaterial {
                    tint,
                    ..Default::default()
                },
            );
            scene.objects.push(node(
                id,
                [x, 0., 0.],
                [3.2, 3.2, 1.],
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
            ));
        }
        let draw =
            |scene: &ComponentScene, shading_mode, screen_color: Option<PreparedScreenColor>| {
                let frame =
                    ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
                let mut receipt = FrameReceipt::default();
                let pixels = harness.composite(true, |ui| {
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        let mut navigation = NavigationOptions {
                            view_key: ViewKey::Game,
                            show_controls: false,
                            // Exercise the explicit Game entry point independently of
                            // the navigation's legacy single-camera switch.
                            player_view: false,
                            shading_mode,
                            screen_color: screen_color.clone(),
                            ..Default::default()
                        };
                        let surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                        let result = render_game_draw_frame(
                            ui,
                            &frame,
                            &[],
                            &BTreeMap::new(),
                            &BTreeMap::new(),
                            &mut navigation,
                            surface,
                        );
                        assert_eq!(
                            result.player_content.is_some(),
                            frame.active_camera().is_some()
                        );
                        receipt = result.receipt;
                    });
                });
                assert!(receipt.is_fresh_painted());
                pixels
            };
        let editor_baseline = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                ui.painter()
                    .rect_filled(ui.max_rect(), 0., egui::Color32::MAGENTA);
            });
        });
        let capture = |scene: Option<&ComponentScene>,
                       shading_mode,
                       screen_color: Option<PreparedScreenColor>,
                       tint: Option<egui::Color32>,
                       layout: Option<crate::GameCaptureOverlayLayout>| {
            let frame = scene.map(|scene| {
                ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap()
            });
            let meshes = BTreeMap::new();
            let textures = BTreeMap::new();
            let (sender, receiver) = std::sync::mpsc::channel();
            let editor_pixels = harness.composite(true, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    ui.painter()
                        .rect_filled(ui.max_rect(), 0., egui::Color32::MAGENTA);
                    let sender = sender.clone();
                    if tint.is_some() {
                        let mut style = (*ui.ctx().global_style()).clone();
                        style.spacing.interact_size.y = 32.;
                        ui.ctx().set_global_style(style);
                    }
                    let mut paint = |painter: &egui::Painter, content: egui::Rect| {
                        let color = tint.expect("overlay has a test texture");
                        assert_eq!(painter.ctx().global_style().spacing.interact_size.y, 32.);
                        let texture = painter.ctx().load_texture(
                            "capture swatch",
                            egui::ColorImage::filled([2, 2], color),
                            egui::TextureOptions::NEAREST,
                        );
                        if scene.is_none() {
                            assert_eq!(content.min, egui::Pos2::ZERO);
                            assert_eq!(
                                content.size(),
                                layout.map_or(egui::vec2(193., 97.), |layout| {
                                    let [width, height] = layout.size_in_pixels;
                                    egui::vec2(width as f32, height as f32)
                                        / layout.pixels_per_point
                                }),
                            );
                        }
                        let corner = content.left_top();
                        painter.image(
                            texture.id(),
                            egui::Rect::from_min_size(
                                corner + egui::vec2(8., 8.),
                                egui::vec2(20., 12.),
                            ),
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            egui::Color32::WHITE,
                        );
                        painter.rect_filled(
                            egui::Rect::from_min_size(
                                corner - egui::vec2(8., 8.),
                                egui::vec2(12., 12.),
                            ),
                            0.,
                            egui::Color32::YELLOW,
                        );
                        painter.rect_filled(
                            egui::Rect::from_min_size(
                                corner + egui::vec2(34., 32.),
                                egui::vec2(14., 12.),
                            ),
                            0.,
                            egui::Color32::from_white_alpha(128),
                        );
                        painter.text(
                            corner + egui::vec2(35., 50.),
                            egui::Align2::LEFT_TOP,
                            "Game HUD",
                            egui::FontId::proportional(12.),
                            egui::Color32::WHITE,
                        );
                        if let Some(layout) = layout {
                            let dpi = painter.ctx().pixels_per_point();
                            assert_eq!(dpi, layout.pixels_per_point);
                            // Match a script's placement in source physical pixels.
                            let position = corner + egui::vec2(620., 300.) / dpi;
                            painter.rect_filled(
                                egui::Rect::from_center_size(position, egui::Vec2::splat(16.)),
                                0.,
                                egui::Color32::GREEN,
                            );
                            let hud = egui::Rect::from_min_size(
                                content.left_bottom() + egui::vec2(24., -70.),
                                egui::vec2(50., 24.),
                            );
                            painter
                                .with_clip_rect(egui::Rect::from_min_size(
                                    hud.min,
                                    egui::vec2(30., 24.),
                                ))
                                .rect_filled(hud, 0., egui::Color32::RED);
                        }
                    };
                    queue_game_capture(
                        ui,
                        GameCaptureInput {
                            world: frame.as_ref().map(|frame| crate::GameCaptureWorld {
                                frame,
                                meshes: &meshes,
                                textures: &textures,
                                camera: frame.transform_camera(),
                                navigation: NavigationOptions {
                                    shading_mode,
                                    screen_color: screen_color.clone(),
                                    ..Default::default()
                                },
                            }),
                            size: [193, 97],
                            overlay: tint.map(|_| crate::GameCaptureOverlay {
                                fonts: egui::FontDefinitions::default(),
                                paint: &mut paint,
                                layout,
                            }),
                        },
                        Arc::new(std::sync::atomic::AtomicBool::new(false)),
                        move |result| sender.send(result).unwrap(),
                    )
                    .unwrap();
                });
            });
            assert!(
                editor_pixels == editor_baseline,
                "capture painted into the editor instead of the private target",
            );
            let image = receiver
                .try_recv()
                .expect("ready private readback")
                .unwrap();
            assert_eq!(image.image.size, [193, 97]);
            assert_eq!(image.matrices.is_some(), scene.is_some());
            if scene.is_none() {
                assert!(image.player_content.is_none());
            }
            image
                .image
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_array())
                .collect::<Vec<_>>()
        };
        let pixels = draw(&scene, ShadingMode::Unlit, None);
        assert!(
            pixels == capture(Some(&scene), ShadingMode::Unlit, None, None, None),
            "capture and visible split Game output differ",
        );
        let pixel = |pixels: &[u8], x: usize, y: usize| {
            let i = 4 * (y * 193 + x);
            <[u8; 4]>::try_from(&pixels[i..i + 4]).unwrap()
        };
        let red = pixel(&pixels, 40, 48);
        let green = pixel(&pixels, 150, 48);
        assert!(red[0] > 150 && red[1] < 25, "{red:?}");
        assert!(green[1] > 150 && green[0] < 25, "{green:?}");
        assert_eq!(
            pixel(&pixels, 96, 48),
            green,
            "stable-ID tie breaks overlap"
        );
        assert_eq!(pixel(&pixels, 96, 0), [0, 0, 0, 255], "gaps render black");
        // Each capture has independent managed textures even when egui
        // assigns the same IDs. Neither capture changes the live editor image.
        for color in [egui::Color32::BLUE, egui::Color32::from_rgb(240, 50, 210)] {
            let composed = capture(Some(&scene), ShadingMode::Unlit, None, Some(color), None);
            let swatch = pixel(&composed, 13, 22);
            assert!(
                swatch
                    .into_iter()
                    .zip(color.to_array())
                    .all(|(actual, expected)| actual.abs_diff(expected) <= 2),
                "capture texture {swatch:?} should match {color:?}"
            );
            assert_eq!(pixel(&composed, 2, 6), pixel(&pixels, 2, 6));
            assert_eq!(pixel(&composed, 150, 48), green);
            let blended = pixel(&composed, 40, 48);
            assert!(blended[0] > 150 && blended[1] > 50, "{blended:?}");
            assert!(
                (61..73).any(|y| (35..95).any(|x| {
                    let color = pixel(&composed, x, y);
                    color[..3].iter().all(|channel| *channel > 230) && pixel(&pixels, x, y) != color
                })),
                "authored overlay text must use the private font atlas"
            );
        }
        let canvas = capture(
            None,
            ShadingMode::Unlit,
            None,
            Some(egui::Color32::BLUE),
            None,
        );
        let black = [0, 0, 0, 255];
        assert_eq!(pixel(&canvas, 150, 48), black);
        assert_eq!(pixel(&canvas, 96, 0), black);
        assert_eq!(pixel(&canvas, 13, 15), egui::Color32::BLUE.to_array());
        assert_eq!(pixel(&canvas, 2, 2), egui::Color32::YELLOW.to_array());
        assert!((50..64).any(|y| (35..95).any(|x| {
            pixel(&canvas, x, y)[..3]
                .iter()
                .all(|channel| *channel > 230)
        })));
        let source_layout = capture(
            None,
            ShadingMode::Unlit,
            None,
            Some(egui::Color32::BLUE),
            Some(crate::GameCaptureOverlayLayout {
                size_in_pixels: [800, 440],
                pixels_per_point: 2.0,
            }),
        );
        assert_eq!(pixel(&source_layout, 9, 6), egui::Color32::BLUE.to_array());
        assert_eq!(
            pixel(&source_layout, 149, 66),
            egui::Color32::GREEN.to_array(),
        );
        assert_eq!(pixel(&source_layout, 22, 71), egui::Color32::RED.to_array());
        assert_eq!(pixel(&source_layout, 29, 71), black);
        let effect = prepare_screen_color(
            &harness.render,
            "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
                return vec3(select(0.0, 1.0, uv.x >= 0.5), rgb.g, rgb.b + 0.25);
            }",
        )
        .unwrap();
        assert_eq!(
            pixels,
            draw(&scene, ShadingMode::Unlit, Some(effect.clone())),
            "diagnostic shading bypasses the effect"
        );
        let mut empty = scene.clone();
        empty.objects.truncate(2);
        empty.background = Some(rot_scene::BackgroundColor::new([0.04; 3]).unwrap());
        let affected = draw(&empty, ShadingMode::Lit, Some(effect.clone()));
        assert!(
            affected == capture(Some(&empty), ShadingMode::Lit, Some(effect), None, None),
            "private capture uses the current split output and its effect",
        );
        for (x, r) in [(25, 0), (75, 255), (110, 0), (165, 255)] {
            let actual = pixel(&affected, x, 48);
            assert_eq!(
                actual[0], r,
                "split UV must start over for each camera at {x}"
            );
            // The background's blue channel goes from .04 to .29, which is
            // about 147 in sRGB. A second application would be about 194.
            assert!(
                actual[2].abs_diff(147) <= 2,
                "split effect applied once at {x}: {actual:?}"
            );
        }
        assert_eq!(pixel(&affected, 96, 0), [0, 0, 0, 255], "gaps stay black");
        scene.objects.swap(0, 1);
        if let Component::Camera {
            output: Some(CameraOutput::Viewport { order, .. }),
            ..
        } = &mut scene.objects[0].components[0].kind
        {
            *order = 1;
        }
        let pixels = draw(&scene, ShadingMode::Unlit, None);
        assert_eq!(
            pixel(&pixels, 96, 48),
            red,
            "authored order takes precedence"
        );
        if let Component::Camera {
            view: CameraView::Transform(TransformLens::Orthographic(lens)),
            output: Some(CameraOutput::Viewport { order, .. }),
            ..
        } = &mut scene.objects[1].components[0].kind
        {
            lens.aspect_ratio = Some(0.5);
            *order = 2;
        }
        let pixels = draw(&scene, ShadingMode::Unlit, None);
        assert_eq!(
            pixel(&pixels, 96, 48),
            [0, 0, 0, 255],
            "upper camera bars are opaque"
        );
        scene.objects.remove(0);
        let pixels = draw(&scene, ShadingMode::Unlit, None);
        assert_eq!(pixel(&pixels, 40, 48), [0, 0, 0, 255]);
        assert_eq!(
            pixel(&pixels, 150, 48),
            green,
            "auxiliary-only scenes still render"
        );
        let index = ViewKey::Game.index();
        {
            let renderer = harness.render.renderer.read();
            let resources = renderer.callback_resources.get::<Resources>().unwrap();
            assert_eq!(
                resources.presentations[index].as_ref().unwrap().views.len(),
                1
            );
        }
        maintain_views(&harness.render, &harness.context, &[]).unwrap();
        harness
            .render
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        assert!(!maintain_views(&harness.render, &harness.context, &[]).unwrap());
        let renderer = harness.render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        assert!(resources.presentations[index].is_none() && resources.retired[index].is_none());
    }
}
