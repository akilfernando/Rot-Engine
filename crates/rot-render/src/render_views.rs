//! GPU state that can differ between callbacks recorded into one submission.
use super::*;
use camera_presentation::{Presentation, PresentationGpu};
use camera_texture::{CameraTextureBank, TexturePackets};
use game_capture::GameCaptureCallback;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Resources {
    pub shared: SharedResources,
    /// Boxed, as is `retired`: a view is large, and this value is built and
    /// moved on the stack, with room for every view that could be open.
    pub views: [Option<Box<ViewResources>>; ViewKey::COUNT],
    pub retired: [Option<Box<RetiredView>>; ViewKey::COUNT],
    callbacks: [Option<RegisteredCallback>; ViewKey::COUNT],
    game_capture: Option<GameCaptureCallback>,
    pub(super) game_capture_readback: Arc<AtomicBool>,
    pub presentations: [Option<PresentationGpu>; ViewKey::COUNT],
    pub camera_textures: [Option<CameraTextureBank>; ViewKey::COUNT],
    pub screen: Option<egui_wgpu::ScreenDescriptor>,
    pub frame: Option<u64>,
    claimed: [bool; ViewKey::COUNT],
    pub(super) next_generation: u64,
}

pub(super) struct RetiredView {
    _view: Option<Box<ViewResources>>,
    _presentation: Option<PresentationGpu>,
    _camera_textures: Option<CameraTextureBank>,
    pub done: Arc<std::sync::atomic::AtomicBool>,
}

impl std::ops::Deref for Resources {
    type Target = SharedResources;
    fn deref(&self) -> &Self::Target {
        &self.shared
    }
}

impl std::ops::DerefMut for Resources {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.shared
    }
}

impl Resources {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        output: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Self {
        let shared = SharedResources::new(device, queue, output, sample_count);
        let mut views = std::array::from_fn(|_| None);
        views[ViewKey::Scene.index()] = Some(Box::new(ViewResources::new(
            &shared,
            device,
            queue,
            ViewKey::Scene,
        )));
        Self {
            shared,
            views,
            retired: std::array::from_fn(|_| None),
            callbacks: std::array::from_fn(|_| None),
            game_capture: None,
            game_capture_readback: Arc::default(),
            presentations: std::array::from_fn(|_| None),
            camera_textures: std::array::from_fn(|_| None),
            screen: None,
            frame: None,
            claimed: [false; ViewKey::COUNT],
            next_generation: 1,
        }
    }

    #[cfg(test)]
    pub fn primary(&self) -> &ViewResources {
        self.views[ViewKey::Scene.index()].as_ref().unwrap()
    }

    #[cfg(test)]
    pub fn primary_mut(&mut self) -> &mut ViewResources {
        self.views[ViewKey::Scene.index()].as_mut().unwrap()
    }

    #[cfg(test)]
    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        samples: u32,
        context: &egui::Context,
    ) -> bool {
        self.views[ViewKey::Scene.index()].as_mut().unwrap().resize(
            &self.shared,
            device,
            queue,
            size,
            format,
            samples,
            context,
        )
    }

    #[cfg(test)]
    pub fn ensure_instance_capacity(&mut self, device: &wgpu::Device, count: usize) {
        self.views[ViewKey::Scene.index()]
            .as_mut()
            .unwrap()
            .ensure_instance_capacity(&self.shared, device, count);
    }
}

pub(super) struct ViewResources {
    pub(super) capture_in_flight: std::sync::Weak<()>,
    pub(super) ibl: ibl_gpu::IblGpu,
    pub(super) cluster: ClusterGpu,
    pub(super) lighting: LightingGpu,
    pub(super) shadows: shadow_gpu::ShadowGpu,
    pub(super) post: post_gpu::PostGpu,
    /// While the view draws pictures of several samples.
    pub(super) samples: Option<crate::accumulate::Accumulator>,
    /// Motion vectors while motion blur or TAA runs; empty otherwise.
    pub(super) velocity: crate::post_velocity::View,
    /// The pictures of a view that mirrors its own; empty otherwise.
    pub(super) reflections: crate::screen_reflections::View,
    pub(super) particles: Option<particles::ParticleGpu>,
    pub(super) world_ui: world_ui::View,
    pub(super) terrains: crate::terrain_draw::IndexBuffers,
    /// While the view draws a Lit sprite or tilemap.
    pub(super) lights_2d: Option<crate::lights_2d::View>,
    /// Made on the first frame with `host.debug` line pieces.
    pub(super) debug_lines: Option<crate::debug_lines::DebugLinesGpu>,
    pub(super) instances: wgpu::Buffer,
    pub(super) instance_uploads: instancing::InstanceUploadTracker,
    pub(super) instance_bind: wgpu::BindGroup,
    pub(super) capacity: usize,
    pub(super) skin_matrices: wgpu::Buffer,
    pub(super) skin_capacity: usize,
    /// The blend shape buffer the bind groups hold.
    shape_generation: u64,
    pub(super) camera: wgpu::Buffer,
    pub(super) camera_bind: wgpu::BindGroup,
    pub(super) target: Option<Target>,
    pub(super) scene_readback: bool,
    pub(super) retiring_target: Option<RetiringTarget>,
    #[cfg(test)]
    pub(super) hold_target_acknowledgement: bool,
    pub(super) target_allocations: u64,
    pub(super) display_uniform: wgpu::Buffer,
    pub(super) display_packet: [[f32; 4]; 5],
    pub(super) image_configuration: u64,
    pub(super) screen_color: Option<PreparedScreenColor>,
    /// The lookup table and uniform while a post effect after the tonemapper is on.
    pub(super) post_extras: Option<crate::post_extras::ViewExtras>,
    /// The depth and camera while this view's Screen Color Shader reads depth.
    pub(super) screen_depth: Option<crate::screen_depth::ViewDepth>,
    pub(super) retained_image_eligible: std::sync::atomic::AtomicBool,
    /// What the image shows, while the host lets an unchanged one stay.
    pub(super) still: Option<crate::still_image::StillImage>,
    pub(super) timestamps: Option<crate::profiler::Timestamps>,
    pub(super) metrics: MetricsHandle,

    pub generation: u64,
    pub content_epoch: u64,
    pub receipt: Weak<FrameEvidence>,
}

impl ViewResources {
    pub fn new(
        shared: &SharedResources,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: ViewKey,
    ) -> Self {
        let ibl = ibl_gpu::IblGpu::new_view(device, &shared.ibl_shared);
        let cluster = ClusterGpu::new_view(device, &shared.cluster_shared);
        let lighting = LightingGpu::new_view(
            device,
            &ibl,
            &cluster,
            &shared.lighting_layouts,
            shared.sample_count,
        );
        let shadows = shadow_gpu::ShadowGpu::new_view(
            device,
            queue,
            &shared.shadows_shared,
            &lighting.shared_values,
        );
        let post = post_gpu::PostGpu::new_view(device, &shared.post_shared);
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene camera"),
            size: 96,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instances = instance_buffer(device, 1);
        let skin_matrices = skin_matrices_buffer(device, 1);
        let camera_bind = camera_bind_group(
            device,
            &shared.camera_layout,
            &camera,
            &instances,
            &skin_matrices,
            shared.shapes.buffer(),
        );
        let instance_bind = instance_bind_group(
            device,
            &shared.instance_layout,
            &instances,
            &skin_matrices,
            shared.shapes.buffer(),
        );
        let display_packet = [[0.; 4]; 5];
        let display_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fixed display packet"),
            contents: bytemuck::cast_slice(&display_packet),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let timestamps = crate::profiler::Timestamps::new(device);
        Self {
            capture_in_flight: std::sync::Weak::new(),
            ibl,
            cluster,
            lighting,
            shadows,
            post,
            samples: None,
            velocity: Default::default(),
            reflections: Default::default(),
            particles: None,
            world_ui: Default::default(),
            terrains: Default::default(),
            lights_2d: None,
            debug_lines: None,
            instances,
            instance_uploads: instancing::InstanceUploadTracker::default(),
            instance_bind,
            capacity: 1,
            skin_matrices,
            skin_capacity: 1,
            shape_generation: shared.shapes.generation(),
            camera,
            camera_bind,
            target: None,
            scene_readback: false,
            retiring_target: None,
            #[cfg(test)]
            hold_target_acknowledgement: false,
            target_allocations: 0,
            display_uniform,
            display_packet,
            image_configuration: 0,
            screen_color: None,
            post_extras: None,
            screen_depth: None,
            retained_image_eligible: std::sync::atomic::AtomicBool::new(false),
            still: None,
            timestamps,
            metrics: shared.metrics[key.index()].clone(),
            generation: 0,
            content_epoch: 0,
            receipt: Weak::new(),
        }
    }
    /// The 2D lights that draw this group, if it is Lit and the view shows
    /// light.
    pub(super) fn lights_for(&self, group: &DrawGroup) -> Option<&crate::lights_2d::View> {
        self.lights_2d.as_ref().filter(|_| group.binding.lit_2d)
    }
    pub(super) fn ensure_instance_capacity(
        &mut self,
        shared: &SharedResources,
        device: &wgpu::Device,
        count: usize,
    ) {
        if count <= self.capacity {
            return;
        }
        self.capacity = count.next_power_of_two();
        self.instances = instance_buffer(device, self.capacity);
        self.instance_uploads.clear();
        self.rebind(shared, device);
    }
    pub(super) fn ensure_skin_capacity(
        &mut self,
        shared: &SharedResources,
        device: &wgpu::Device,
        count: usize,
    ) {
        if count <= self.skin_capacity {
            return;
        }
        self.skin_capacity = count.next_power_of_two();
        self.skin_matrices = skin_matrices_buffer(device, self.skin_capacity);
        self.rebind(shared, device);
    }
    /// Bind the blend shapes again when their buffer was replaced.
    pub(super) fn bind_shapes(&mut self, shared: &SharedResources, device: &wgpu::Device) {
        if self.shape_generation != shared.shapes.generation() {
            self.rebind(shared, device);
        }
    }
    fn rebind(&mut self, shared: &SharedResources, device: &wgpu::Device) {
        self.shape_generation = shared.shapes.generation();
        self.camera_bind = camera_bind_group(
            device,
            &shared.camera_layout,
            &self.camera,
            &self.instances,
            &self.skin_matrices,
            shared.shapes.buffer(),
        );
        self.instance_bind = instance_bind_group(
            device,
            &shared.instance_layout,
            &self.instances,
            &self.skin_matrices,
            shared.shapes.buffer(),
        );
    }
    pub(super) fn invalidate_image(&mut self) {
        self.image_configuration += 1;
        self.still = None;
        self.retained_image_eligible
            .store(false, std::sync::atomic::Ordering::Release);
    }
    pub(super) fn retain_image(&self, receipt: &FrameReceipt) -> bool {
        let eligible = self.target.is_some()
            && self
                .retained_image_eligible
                .load(std::sync::atomic::Ordering::Acquire);
        self.metrics.lock().expect("metrics lock").display_status = if eligible {
            DisplayStatus::Pending
        } else {
            DisplayStatus::PendingUnavailable
        };
        receipt.retained(self.generation, self.image_configuration);
        eligible
    }
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resize(
        &mut self,
        shared: &SharedResources,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        samples: u32,
        context: &egui::Context,
    ) -> bool {
        self.resize_sampled(shared, device, queue, size, format, samples, false, context)
    }

    /// [`Self::resize`], with the composite reading the image without
    /// blending between pixels when `nearest`: a Pixel Size shown in
    /// whole-number steps.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resize_sampled(
        &mut self,
        shared: &SharedResources,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        samples: u32,
        nearest: bool,
        context: &egui::Context,
    ) -> bool {
        use std::sync::atomic::{AtomicBool, Ordering};
        let may_reap = {
            #[cfg(test)]
            {
                !self.hold_target_acknowledgement
            }
            #[cfg(not(test))]
            {
                true
            }
        };
        if may_reap
            && self
                .retiring_target
                .as_ref()
                .is_some_and(|old| old.completed.load(Ordering::Acquire))
        {
            self.retiring_target = None;
        }
        if self.retiring_target.is_some() {
            context.request_repaint();
        }
        if self.target.as_ref().is_some_and(|target| {
            target.size == size
                && target.format == format
                && target.samples == samples
                && target.nearest == nearest
        }) {
            return true;
        }
        // Latest request is re-evaluated on the next callback; never queue target
        // candidates. A full retirement slot applies backpressure before allocation.
        if self.retiring_target.is_some() {
            context.request_repaint();
            return false;
        }
        // A new allocation (including same-size format/sample changes) is
        // unproven until a matching fresh callback actually composites it.
        self.invalidate_image();
        if let Some(target) = self.target.take() {
            let completed = Arc::new(AtomicBool::new(false));
            let flag = completed.clone();
            let completion_context = context.clone();
            // All references to this target were encoded by earlier claimed
            // callbacks and submitted by eframe before this frame began. This
            // fence covers that prior work, not this frame's unfinished encoder.
            queue.on_submitted_work_done(move || {
                flag.store(true, Ordering::Release);
                completion_context.request_repaint();
            });
            self.retiring_target = Some(RetiringTarget { target, completed });
            context.request_repaint();
        }
        let texture = |format, usage, sample_count| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Rot Engine viewport target"),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let mut color_usage =
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        // Temporal anti-aliasing copies the scene colour into its history
        // and the result back; offscreen display studies upload into it.
        if format == HDR_COLOR {
            color_usage |= wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        }
        let color = texture(format, color_usage, 1);
        let multisample =
            (samples > 1).then(|| texture(format, wgpu::TextureUsages::RENDER_ATTACHMENT, samples));
        let selection_mask = texture(
            SELECTION_MASK,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            1,
        );
        let selection_mask_msaa = (samples > 1).then(|| {
            texture(
                SELECTION_MASK,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
                samples,
            )
        });
        let depth = texture(
            DEPTH,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            samples,
        );
        let filter = if nearest {
            wgpu::FilterMode::Nearest
        } else {
            wgpu::FilterMode::Linear
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene sampling"),
            mag_filter: filter,
            min_filter: filter,
            ..Default::default()
        });
        self.post.invalidate_views();
        self.velocity.invalidate_views();
        let initial_post = self.post.initial_outputs();
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene composite"),
            layout: &shared.composite_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.display_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&selection_mask),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(initial_post.bloom_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(initial_post.ao_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(initial_post.exposure_view),
                },
            ],
        });
        self.target = Some(Target {
            color,
            multisample,
            selection_mask,
            selection_mask_msaa,
            depth,
            sampler,
            bind,
            post_generation: initial_post.view_generation,
            size,
            format,
            samples,
            nearest,
        });
        self.target_allocations += 1;
        true
    }
}

#[derive(Clone)]
pub(super) enum RegisteredCallback {
    Scene(Arc<SceneCallback>),
    TexturedScene(Arc<SceneCallback>, Arc<TexturePackets>),
    Presentation(Arc<Presentation>),
}

impl RegisteredCallback {
    fn identity(&self) -> (&FrameReceipt, &egui::Context) {
        match self {
            Self::Scene(callback) | Self::TexturedScene(callback, _) => {
                (&callback.receipt, &callback.context)
            }
            Self::Presentation(callback) => (&callback.receipt, &callback.context),
        }
    }

    pub(super) fn reset(&self) {
        match self {
            Self::Scene(callback) | Self::TexturedScene(callback, _) => callback.reset(),
            Self::Presentation(callback) => callback.receipt.reset(),
        }
    }

    pub(super) fn composite(&self, pass: &mut wgpu::RenderPass<'static>, resources: &Resources) {
        match self {
            Self::Scene(callback) | Self::TexturedScene(callback, _) => {
                callback.composite(pass, resources)
            }
            Self::Presentation(callback) => callback.composite(pass, resources),
        }
    }

    pub(super) fn has_pending_surface_shaders(&self) -> bool {
        self.scenes().any(|scene| {
            scene
                .receipt
                .0
                .pending_surface_shader
                .load(Ordering::Acquire)
        })
    }

    fn scenes(&self) -> impl Iterator<Item = &SceneCallback> + Clone {
        let (scene, presentation, producers) = match self {
            Self::Scene(callback) => (Some(callback.as_ref()), None, None),
            Self::TexturedScene(callback, producers) => {
                (Some(callback.as_ref()), None, Some(producers.as_ref()))
            }
            Self::Presentation(callback) => (None, Some(callback.as_ref()), None),
        };
        producers
            .into_iter()
            .flat_map(TexturePackets::scenes)
            .chain(presentation.into_iter().flat_map(Presentation::scenes))
            .chain(scene)
    }
}

impl egui_wgpu::CallbackTrait for RegisteredCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        self.reset();
        if let Some(resources) = resources.get_mut::<Resources>() {
            resources.register(self.clone(), screen);
        }
        Vec::new()
    }

    fn finish_prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(resources) = resources.get_mut::<Resources>() {
            resources.encode_registered(device, queue, encoder);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(resources) = resources.get::<Resources>() {
            self.composite(pass, resources);
        }
    }
}

impl SceneCallback {
    fn reset(&self) {
        self.receipt.reset();
        self.prepared
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }

    // Existing direct probes drive a single packet without egui tessellation.
    #[cfg(test)]
    pub(super) fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        self.reset();
        if let Some(resources) = resources.get_mut::<Resources>() {
            if resources.claim(&self.receipt, &self.context) {
                let start = Instant::now();
                let pending = resources.shared.prepare_assets(device, queue, [self]);
                resources.encode_view(self, device, queue, screen, encoder, pending, start);
            }
        }
        Vec::new()
    }
}

impl Resources {
    pub fn retire_hidden(&mut self, queue: &wgpu::Queue, ctx: &egui::Context, visible: &[ViewKey]) {
        use std::sync::atomic::{AtomicBool, Ordering};
        for key in ViewKey::ALL {
            let index = key.index();
            if visible.contains(&key) || self.retired[index].is_some() {
                continue;
            }
            let view = self.views[index].take();
            let presentation = self.presentations[index].take();
            let camera_textures = self.camera_textures[index].take();
            if view.is_none() && presentation.is_none() && camera_textures.is_none() {
                continue;
            }
            let done = Arc::new(AtomicBool::new(false));
            let completion = done.clone();
            let ctx = ctx.clone();
            queue.on_submitted_work_done(move || {
                completion.store(true, Ordering::Release);
                ctx.request_repaint();
            });
            self.retired[index] = Some(Box::new(RetiredView {
                _view: view,
                _presentation: presentation,
                _camera_textures: camera_textures,
                done,
            }));
        }
    }

    pub fn reap_retired(&mut self) -> bool {
        use std::sync::atomic::Ordering;
        for (index, retired) in self.retired.iter_mut().enumerate() {
            if retired
                .as_ref()
                .is_some_and(|view| view.done.load(Ordering::Acquire))
            {
                *retired = None;
                let mut m = self.shared.metrics[index].lock().expect("metrics lock");
                m.frames = 0;
                m.kept_frames = 0;
                m.cpu_prepare_us.clear();
                m.gpu_scene_us.clear();
                m.gpu_shadow_us.clear();
                m.gpu_color_us.clear();
                m.last_gpu_scene_us = None;
                m.target_bytes = 0;
                m.target_retiring_bytes = 0;
                m.target_size = [0, 0];
                m.shadow_map_bytes = 0;
                m.shadow_retiring_bytes = 0;
                m.instance_capacity_bytes = 0;
                m.draw_calls = 0;
                m.shadow_draw_calls = 0;
                m.color_submitted_indices = 0;
            }
        }
        self.retired.iter().any(Option::is_some)
    }

    fn begin_frame(&mut self, context: &egui::Context) {
        let frame = context.cumulative_frame_nr();
        if self.frame != Some(frame) {
            self.frame = Some(frame);
            self.claimed.fill(false);
            self.callbacks.fill(None);
            self.game_capture = None;
            self.screen = None;
        }
    }

    fn claim(&mut self, receipt: &FrameReceipt, context: &egui::Context) -> bool {
        self.begin_frame(context);
        let key = receipt.view_key().index();
        if std::mem::replace(&mut self.claimed[key], true) {
            self.shared.metrics[key]
                .lock()
                .expect("metrics lock")
                .shadow_status = ShadowStatus::MultipleViewports;
            return false;
        }
        true
    }

    fn register(&mut self, callback: RegisteredCallback, screen: &egui_wgpu::ScreenDescriptor) {
        let (receipt, context) = callback.identity();
        if self.claim(receipt, context) {
            let key = receipt.view_key();
            self.callbacks[key.index()] = Some(callback);
            self.screen = Some(egui_wgpu::ScreenDescriptor {
                size_in_pixels: screen.size_in_pixels,
                pixels_per_point: screen.pixels_per_point,
            });
        }
    }

    pub(super) fn register_game_capture(
        &mut self,
        capture: GameCaptureCallback,
        screen: &egui_wgpu::ScreenDescriptor,
    ) {
        self.begin_frame(capture.context());
        if self.game_capture.is_some() || self.game_capture_mapping() {
            capture.fail("render_pending");
            return;
        }
        self.game_capture = Some(capture);
        self.screen = Some(egui_wgpu::ScreenDescriptor {
            size_in_pixels: screen.size_in_pixels,
            pixels_per_point: screen.pixels_per_point,
        });
    }

    pub(super) fn game_capture_mapping(&self) -> bool {
        self.game_capture_readback.load(Ordering::Acquire)
    }

    pub(super) fn encode_registered(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let Some(screen) = self.screen.take() else {
            return;
        };
        let callbacks = std::mem::replace(&mut self.callbacks, std::array::from_fn(|_| None));
        let capture = self.game_capture.take().filter(|capture| {
            if capture.cancelled() {
                capture.fail("capture_cancelled");
                return false;
            }
            // The ordinary dock always wins if both packets made this pass.
            if callbacks[ViewKey::Game.index()].is_some() {
                capture.fail("render_pending");
                return false;
            }
            true
        });
        let mut start = Instant::now();
        let pending = self.shared.prepare_assets(
            device,
            queue,
            callbacks
                .iter()
                .flatten()
                .chain(capture.iter().filter_map(GameCaptureCallback::draw))
                .flat_map(RegisteredCallback::scenes),
        );
        self.shared.prepare_world_ui(
            device,
            queue,
            callbacks
                .iter()
                .flatten()
                .chain(capture.iter().filter_map(GameCaptureCallback::draw))
                .flat_map(RegisteredCallback::scenes),
        );
        for callback in callbacks.into_iter().flatten() {
            self.encode_callback(&callback, device, queue, &screen, encoder, pending, start);
            start = Instant::now();
        }
        if let Some(capture) = capture {
            capture.encode(self, device, queue, encoder, pending, start);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_callback(
        &mut self,
        callback: &RegisteredCallback,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        pending: bool,
        start: Instant,
    ) {
        match callback {
            RegisteredCallback::Scene(callback) => {
                let index = callback.receipt.view_key().index();
                self.presentations[index] = None;
                self.camera_textures[index] = None;
                self.encode_view(callback, device, queue, screen, encoder, pending, start);
            }
            RegisteredCallback::TexturedScene(callback, packets) => {
                let key = callback.receipt.view_key();
                let index = key.index();
                self.presentations[index] = None;
                if self.retired[index].is_none() {
                    CameraTextureBank::encode(
                        &mut self.camera_textures[index],
                        packets,
                        key,
                        callback.receipt.0.view_content_epoch,
                        &mut self.next_generation,
                        &mut self.shared,
                        device,
                        queue,
                        screen,
                        encoder,
                        MAX_TARGET_BYTES,
                        pending,
                    );
                    if let Some(bank) = &mut self.camera_textures[index] {
                        if !pending {
                            bank.prepare_materials(device, &mut self.shared.materials, callback);
                        }
                        bank.finish_frame();
                    }
                }
                self.encode_view(callback, device, queue, screen, encoder, pending, start);
                self.shared.materials.camera_bindings.clear();
            }
            RegisteredCallback::Presentation(callback) => {
                callback.encode(self, device, queue, screen, encoder, pending, start);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_view(
        &mut self,
        callback: &SceneCallback,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        pending: bool,
        start: Instant,
    ) {
        let key = callback.receipt.view_key();
        let index = key.index();
        if self.retired[index].is_some() {
            self.shared.metrics[index]
                .lock()
                .expect("metrics lock")
                .display_status = DisplayStatus::PendingUnavailable;
            return;
        }
        let view = self.views[index].get_or_insert_with(|| {
            let mut view = Box::new(ViewResources::new(&self.shared, device, queue, key));
            view.generation = self.next_generation;
            self.next_generation += 1;
            view
        });
        callback.encode(
            device,
            queue,
            screen,
            encoder,
            &mut self.shared,
            view,
            pending,
            start,
            None,
        );
    }
}

impl SharedResources {
    pub fn release_assets(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        ctx: &egui::Context,
    ) {
        self.ibl_shared.local.clear();
        if let Some(world_ui) = &mut self.world_ui {
            world_ui.release();
        }
        if self.meshes.is_empty() && self.materials.bytes() == self.materials.fallback_bytes() {
            return;
        }
        let materials = self.materials.plan(device, std::iter::empty());
        let meshes = self.assets.plan_mesh(&self.meshes, std::iter::empty());
        if materials.changed(&self.materials) || meshes.changed(&self.meshes) {
            self.assets.begin(&self.meshes, &self.materials, ctx);
            self.materials.prepare_plan(device, queue, materials);
            meshes.apply(device, &mut self.meshes);
            // Eviction encodes no GPU work. The last real submission is already
            // on the queue, so the fence can be armed by this maintenance pass.
            let _ = self.arm_assets(queue, ctx);
        }
    }

    /// Paint the Canvases in the world that changed, before any view draws.
    fn prepare_world_ui<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        callbacks: impl Iterator<Item = &'a SceneCallback>,
    ) {
        let mut views = callbacks.filter_map(SceneCallback::world_ui).peekable();
        if views.peek().is_some() || self.world_ui.is_some() {
            self.world_ui
                .get_or_insert_with(|| {
                    world_ui::Shared::new(device, &self.lighting_layouts.layouts)
                })
                .prepare(device, queue, views);
        }
    }

    pub(super) fn prepare_assets<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        callbacks: impl IntoIterator<Item = &'a SceneCallback, IntoIter: Clone>,
    ) -> bool {
        let callbacks = callbacks.into_iter();
        let Some(first) = callbacks.clone().next() else {
            return false;
        };
        // A unique callback in a new frame follows the previous submission.
        // The normal host also arms via owner maintenance when no views draw.
        let maintenance_failed = self.arm_assets(queue, &first.context).is_err();
        let material_plan = self.materials.plan(
            device,
            callbacks.clone().flat_map(|callback| {
                callback
                    .groups
                    .iter()
                    .map(DrawGroup::material_inputs)
                    .chain(callback.particles.iter().flat_map(|particles| {
                        particles.draws.iter().map(particles::Draw::material_inputs)
                    }))
                    .chain((callback.flares.iter()).flat_map(|flares| flares.material_inputs()))
            }),
        );
        let mesh_plan = self.assets.plan_mesh(
            &self.meshes,
            callbacks.flat_map(|callback| callback.groups.iter()),
        );
        let changed = material_plan.changed(&self.materials) || mesh_plan.changed(&self.meshes);
        if maintenance_failed || (changed && self.assets.pending()) {
            return true;
        }
        if changed {
            self.assets
                .begin(&self.meshes, &self.materials, &first.context);
        }
        let textures = self.materials.prepare_plan(device, queue, material_plan);
        let (mesh_uploads, mesh_upload_bytes) = mesh_plan.apply(device, &mut self.meshes);
        self.asset_metrics();
        if mesh_uploads != 0 || textures.count != 0 {
            for handle in &self.metrics {
                let mut metrics = handle.lock().expect("metrics lock");
                metrics.mesh_uploads += mesh_uploads;
                metrics.mesh_upload_bytes += mesh_upload_bytes;
                metrics.texture_uploads += textures.count;
                metrics.texture_upload_bytes += textures.bytes;
            }
        }
        false
    }
}
