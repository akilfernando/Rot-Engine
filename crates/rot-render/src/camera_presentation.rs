//! Game-only presentation of multiple cameras in one renderer slot.
use super::*;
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

fn viewport_pixels(size: [u32; 2], [x, y, w, h]: [f32; 4]) -> Option<PixelRect> {
    let edge = |v: f32, axis: usize| {
        let extent = f64::from(size[axis]);
        // An endpoint computed as start + length can differ from the same
        // authored start by one f32 ulp (for example 0.1 + 0.6 and 0.7).
        // Treat both sides of a half-pixel tie as the upper pixel.
        let precise = (f64::from(v.clamp(0., 1.)) + f64::from(f32::EPSILON)) * extent;
        (precise.round() as u32).min(size[axis])
    };
    // Round vertical edges in the authored bottom-left direction as well so
    // every occurrence of a shared boundary snaps to the same physical pixel.
    let rect = PixelRect {
        min: [edge(x, 0), size[1] - edge(y + h, 1)],
        max: [edge(x + w, 0), size[1] - edge(y, 1)],
    };
    (rect.max[0] > rect.min[0] && rect.max[1] > rect.min[1]).then_some(rect)
}

fn parent_content(rect: egui::Rect, dpi: f32, camera: Option<TransformCameraPose>) -> egui::Rect {
    camera
        .and_then(|camera| camera.aspect_ratio)
        .and_then(|aspect| transform_camera_viewport(rect, dpi, aspect))
        .map_or(rect, |(content, _)| content)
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
    if !frame.has_screen_camera_outputs() {
        return render_viewport_draw_frame(
            ui, frame, selected, meshes, textures, navigation, surface,
        );
    }
    let camera = surface.transform_camera.or(frame.transform_camera());
    let rect = surface.rect;
    let context = ui.ctx();
    let dpi = context.pixels_per_point();
    let parent = parent_content(rect, dpi, camera);
    let (origin, size) = snap_rect(parent, dpi);
    let player_content = game_camera_content(frame, rect, dpi, camera);
    let start = Instant::now();
    let draw = DrawScene::from_frame(frame);
    let mut regions = Vec::new();
    let mut primary_matrices = (Mat4::IDENTITY, Mat4::IDENTITY, Mat4::IDENTITY);

    if let Some(content) = player_content {
        let orbit = || {
            draw.prepared.map_or_else(
                || draw.scene.resolve_player_view().ok().flatten(),
                |h| h.player_view(),
            )
        };
        let aspect = content.aspect_ratio();
        let resolved = if let Some(camera) = camera {
            transform_camera_matrices(
                TransformCameraPose {
                    aspect_ratio: None,
                    ..camera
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
                    draw,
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
        let content = pixels.letterbox(output.pose.aspect_ratio);
        let [width, height] = content.size();
        let Some(matrices) = transform_camera_matrices(output.pose, width as f32 / height as f32)
        else {
            continue;
        };
        regions.push(Region {
            id: output.component_id.clone(),
            order: *order,
            normalized: *rect,
            aspect: output.pose.aspect_ratio,
            primary: false,
            scene: scene_packet(
                draw,
                meshes,
                textures,
                navigation,
                context,
                content.points(origin, dpi).size(),
                matrices,
                transform_camera_eye_mode(output.pose),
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
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            parent,
            RegisteredCallback::Presentation(Arc::new(Presentation {
                receipt: receipt.clone(),
                context: context.clone(),
                scene_id: draw.scene.id.as_str().into(),
                size: parent.size(),
                regions,
            })),
        ));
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
fn scene_packet(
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
    let (lighting, shadow, _) = pack_view_lighting(draw);
    let camera = projection * view;
    let PreparedDraws {
        mut groups,
        particles,
        culled_objects,
        ..
    } = build_draw_groups::<false>(
        &draw,
        scene,
        meshes,
        textures,
        &[],
        false,
        camera,
        camera_eye_mode,
        shadow.is_some() || !lighting.local_shadow_casters.is_empty(),
    );
    for group in &mut groups {
        group.qualify_assets();
    }
    SceneCallback {
        receipt: FrameReceipt(Arc::new(FrameEvidence {
            view_key: navigation.view_key,
            view_content_epoch: navigation.view_content_epoch,
            ..Default::default()
        })),
        groups,
        particles,
        skin_matrices: draw.skin_matrices.to_vec(),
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
        fog: scene.fog,
        post_process: scene.post_process,
        shading_mode: navigation.shading_mode,
        lighting,
        size,
        cpu_us: start.elapsed().as_secs_f64() * 1.0e6,
        culled_objects,
        shadow,
        context: context.clone(),
        prepared: std::sync::atomic::AtomicBool::new(false),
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
    regions: Vec<Region>,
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
    normalized: [f32; 4],
    aspect: Option<f32>,
}

impl From<&Region> for RegionLayout {
    fn from(region: &Region) -> Self {
        Self {
            id: region.id.clone(),
            normalized: region.normalized,
            aspect: region.aspect,
        }
    }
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
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("game presentation"),
            bind_group_layouts: &[Some(&r.composite_layout)],
            immediate_size: 0,
        });
        let pipeline = |entry, format: wgpu::TextureFormat, layout| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("game presentation"),
                layout,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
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
        };
        Self {
            region: pipeline("fs_display", COLOR, Some(&layout)),
            black: pipeline("fs_black", COLOR, None),
            screen: pipeline(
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
        let color = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("game presentation color"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: COLOR,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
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
            })
    }

    pub(super) fn scenes(&self) -> impl Iterator<Item = &SceneCallback> + Clone {
        self.regions.iter().map(|region| &region.scene)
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
        gpu.views
            .retain(|id, _| self.regions.iter().any(|region| &region.id == id));
        let mut ready = !pending;
        for region in &self.regions {
            let view = gpu.views.entry(region.id.clone()).or_insert_with(|| {
                let mut view = ViewResources::new(shared, device, queue, key);
                view.generation = gpu.generation;
                if !region.primary {
                    view.metrics = MetricsHandle::default();
                    view.timestamps = None;
                }
                view
            });
            region
                .scene
                .encode(device, queue, screen, encoder, shared, view, pending, start);
            ready &= region
                .scene
                .prepared
                .load(std::sync::atomic::Ordering::Relaxed);
        }

        let size = format_target_size(
            self.size,
            screen.pixels_per_point,
            device.limits().max_texture_dimension_2d,
            1,
            COLOR,
        );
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
                let view = &gpu.views[&region.id];
                let camera = view.target.as_ref().expect("prepared camera target");
                if rect != content {
                    rect.set_viewport(&mut pass);
                    pass.set_pipeline(&gpu.pipelines.black);
                    pass.draw(0..3, 0..1);
                }
                content.set_viewport(&mut pass);
                pass.set_pipeline(&gpu.pipelines.region);
                pass.set_bind_group(0, &camera.bind, &[]);
                pass.draw(0..3, 0..1);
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
    pub(super) fn paint(
        &self,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        let receipt = &self.receipt;
        let Some(gpu) = resources
            .get::<Resources>()
            .and_then(|r| r.presentations[receipt.view_key().index()].as_ref())
        else {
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
                    tint: [1.; 4],
                },
            ));
        }
        let draw = |scene: &ComponentScene| {
            let frame = ComponentDrawPlan::build_initial_frame(scene, 1).unwrap();
            let mut receipt = FrameReceipt::default();
            let pixels = harness.composite(true, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    let mut navigation = NavigationOptions {
                        view_key: ViewKey::Game,
                        show_controls: false,
                        // Exercise the explicit Game entry point independently of
                        // the navigation's legacy single-camera switch.
                        player_view: false,
                        shading_mode: ShadingMode::Unlit,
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
        let pixels = draw(&scene);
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
        scene.objects.swap(0, 1);
        if let Component::Camera {
            output: Some(CameraOutput::Viewport { order, .. }),
            ..
        } = &mut scene.objects[0].components[0].kind
        {
            *order = 1;
        }
        let pixels = draw(&scene);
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
        let pixels = draw(&scene);
        assert_eq!(
            pixel(&pixels, 96, 48),
            [0, 0, 0, 255],
            "upper camera bars are opaque"
        );
        scene.objects.remove(0);
        let pixels = draw(&scene);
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
