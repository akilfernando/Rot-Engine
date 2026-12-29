//! One Game image composited offscreen during the ordinary renderer pass.
use super::*;
use render_views::RegisteredCallback;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_CAPTURE_EDGE: u32 = 1024;
type CaptureResult = Result<GameCaptureImage, &'static str>;
type Complete = Box<dyn FnOnce(CaptureResult) + Send>;

pub struct GameCaptureInput<'a> {
    pub world: Option<GameCaptureWorld<'a>>,
    pub size: [u32; 2],
    pub overlay: Option<GameCaptureOverlay<'a>>,
}

pub struct GameCaptureWorld<'a> {
    pub frame: &'a rot_scene::SceneDrawFrame,
    pub meshes: &'a BTreeMap<String, Arc<rot_assets::Mesh>>,
    pub textures: &'a BTreeMap<String, Arc<rot_assets::Texture>>,
    pub camera: Option<rot_scene::component_scene::TransformCameraPose>,
    pub navigation: NavigationOptions,
}

pub struct GameCaptureOverlay<'a> {
    pub fonts: egui::FontDefinitions,
    pub paint: &'a mut dyn FnMut(&egui::Painter, egui::Rect),
    /// Lay out the overlay at its Game view size before scaling into the capture.
    pub layout: Option<GameCaptureOverlayLayout>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameCaptureOverlayLayout {
    pub size_in_pixels: [u32; 2],
    pub pixels_per_point: f32,
}

#[derive(Debug)]
pub struct GameCaptureImage {
    pub image: egui::ColorImage,
    pub matrices: Option<CameraMatrices>,
    /// The primary camera content rectangle in local output pixels.
    pub player_content: Option<egui::Rect>,
}

pub(super) enum DrawOutput<'a> {
    Window,
    Capture {
        context: &'a egui::Context,
        packet: &'a mut Option<(egui::Rect, RegisteredCallback)>,
    },
}

impl DrawOutput<'_> {
    pub(super) fn is_window(&self) -> bool {
        matches!(self, Self::Window)
    }

    pub(super) fn render_context<'a>(&'a self, window: &'a egui::Context) -> &'a egui::Context {
        match self {
            Self::Window => window,
            Self::Capture { context, .. } => context,
        }
    }

    pub(super) fn submit(
        self,
        painter: &egui::Painter,
        rect: egui::Rect,
        draw: RegisteredCallback,
    ) {
        match self {
            Self::Window => {
                painter.add(egui_wgpu::Callback::new_paint_callback(rect, draw));
            }
            Self::Capture { packet, .. } => {
                *packet = Some((rect, draw));
            }
        }
    }
}

/// Queue one private Game image on the final editor UI pass.
/// An overlay paints into the Game content rectangle in an input-free context.
/// With no world, the overlay fills the output over opaque black.
pub fn queue_game_capture(
    ui: &egui::Ui,
    input: GameCaptureInput<'_>,
    cancelled: Arc<AtomicBool>,
    completion: impl FnOnce(CaptureResult) + Send + 'static,
) -> Result<(), &'static str> {
    if input
        .size
        .into_iter()
        .any(|edge| edge == 0 || edge > MAX_CAPTURE_EDGE)
    {
        return Err("capture_size_limit");
    }
    if input.world.is_none() && input.overlay.is_none() {
        return Err("game_camera_unavailable");
    }
    let context = ui.ctx().clone();
    let clip = ui.clip_rect().intersect(context.viewport_rect());
    if !clip.is_positive() || !clip.is_finite() {
        return Err("viewport_unavailable");
    }
    let capture_rect = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(input.size[0] as f32, input.size[1] as f32),
    );
    let world = input
        .world
        .map(|world| prepare_world(world, capture_rect, &context))
        .transpose()?;
    let content = world
        .as_ref()
        .and_then(|world| world.player_content)
        .unwrap_or(capture_rect);
    let overlay = match input.overlay {
        Some(overlay) => paint_overlay(overlay, capture_rect, content, &context)?,
        None => None,
    };
    let job = GameCaptureCallback(Arc::new(GameCapture {
        context: context.clone(),
        world,
        size: input.size,
        overlay,
        cancelled,
        completion: Mutex::new(Some(Box::new(completion))),
    }));
    // The real renderer needs one visible paint anchor for prepare callbacks.
    // This callback allocates no editor layout, takes no input and paints nothing.
    let anchor = egui::Rect::from_min_size(clip.min, egui::Vec2::splat(2.)).intersect(clip);
    ui.painter()
        .with_clip_rect(clip)
        .add(egui_wgpu::Callback::new_paint_callback(anchor, job));
    context.request_repaint();
    Ok(())
}

struct WorldPaint {
    draw: RegisteredCallback,
    receipt: FrameReceipt,
    rect: egui::Rect,
    matrices: CameraMatrices,
    player_content: Option<egui::Rect>,
}

fn prepare_world(
    world: GameCaptureWorld<'_>,
    capture_rect: egui::Rect,
    context: &egui::Context,
) -> Result<WorldPaint, &'static str> {
    let mut packet = None;
    let mut observation = None;
    // Packet building uses ordinary Game camera and aspect logic. Keep its
    // virtual layout and interactions in a private input-free egui context.
    let virtual_ui = egui::Context::default();
    let mut navigation = NavigationOptions {
        view_key: ViewKey::Game,
        player_view: true,
        enabled: false,
        keyboard_enabled: false,
        focusable: false,
        show_controls: false,
        show_stats: false,
        show_colliders: false,
        show_editor_grid: false,
        selection_feedback: false,
        profiler: None,
        frame_debugger: None,
        // A capture draws FXAA in place of TAA and leaves the history alone.
        temporal_aa: false,
        // It takes each level of detail from the object's height alone, so
        // it does not depend on the frames drawn before it.
        lod_switching: LodSwitching::Plain,
        ..world.navigation
    };
    let mut virtual_output = virtual_ui.run_ui(
        egui::RawInput {
            screen_rect: Some(capture_rect),
            ..Default::default()
        },
        |root| {
            let mut viewport = root.new_child(
                egui::UiBuilder::new()
                    .id_salt("game-capture-layout")
                    .max_rect(capture_rect)
                    .disabled(),
            );
            viewport.set_clip_rect(capture_rect);
            let mut surface =
                allocate_viewport(&mut viewport, world.frame.scene(), &[], &mut navigation);
            surface.set_transform_camera(world.camera);
            observation = Some(camera_presentation::render_game_draw_frame_to(
                &mut viewport,
                world.frame,
                &[],
                world.meshes,
                world.textures,
                &mut navigation,
                surface,
                DrawOutput::Capture {
                    context,
                    packet: &mut packet,
                },
            ));
        },
    );
    // The private context contributes only world packets, never its textures.
    virtual_output.textures_delta.clear();
    let (rect, draw) = packet.ok_or("game_camera_unavailable")?;
    let observed = observation.ok_or("game_camera_unavailable")?;
    Ok(WorldPaint {
        draw,
        receipt: observed.receipt,
        rect,
        matrices: (observed.view, observed.projection),
        player_content: observed.player_content,
    })
}

struct OverlayPaint {
    primitives: Vec<egui::ClippedPrimitive>,
    textures: Vec<(egui::TextureId, egui::epaint::ImageDelta)>,
}

impl OverlayPaint {
    fn encode(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        screen: &egui_wgpu::ScreenDescriptor,
        format: wgpu::TextureFormat,
    ) {
        let mut renderer = egui_wgpu::Renderer::new(device, format, Default::default());
        for (id, delta) in &self.textures {
            renderer.update_texture(device, queue, *id, delta);
        }
        let auxiliary = renderer.update_buffers(device, queue, encoder, &self.primitives, screen);
        debug_assert!(auxiliary.is_empty(), "Game overlays have only meshes");
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Game capture overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            })
            .forget_lifetime();
        renderer.render(&mut pass, &self.primitives, screen);
        // Command buffers retain their texture references until execution.
        // Leave texture destruction to wgpu instead of free_texture, which
        // explicitly destroys before this encoder has been submitted.
    }
}

fn paint_overlay(
    overlay: GameCaptureOverlay<'_>,
    screen: egui::Rect,
    content: egui::Rect,
    window: &egui::Context,
) -> Result<Option<OverlayPaint>, &'static str> {
    // World presentation can paint black bars in its virtual UI. Keep only
    // the authored overlay in this separate frame.
    let context = egui::Context::default();
    context.set_fonts(overlay.fonts);
    context.set_global_style(window.global_style());
    let mut input = egui::RawInput {
        screen_rect: Some(screen),
        max_texture_side: Some(window.input(|input| input.max_texture_side)),
        ..Default::default()
    };
    let (source, output_scale) = if let Some(layout) = overlay.layout {
        let [width, height] = layout.size_in_pixels;
        if !layout.pixels_per_point.is_finite() || layout.pixels_per_point <= 0.0 {
            return Err("invalid_capture_size");
        }
        let size = egui::vec2(width as f32, height as f32) / layout.pixels_per_point;
        let scale = content.size() / size;
        if !size.is_finite()
            || size.min_elem() <= 0.0
            || !scale.is_finite()
            || scale.min_elem() <= 0.0
        {
            return Err("invalid_capture_size");
        }
        let source = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        input.screen_rect = Some(source);
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(layout.pixels_per_point);
        (source, Some(scale))
    } else {
        (content, None)
    };
    let mut output = context.run_ui(input, |ui| {
        (overlay.paint)(&ui.painter().with_clip_rect(source), source);
    });
    let mut primitives = context.tessellate(output.shapes, output.pixels_per_point);
    for primitive in &mut primitives {
        let egui::epaint::Primitive::Mesh(mesh) = &mut primitive.primitive else {
            return Err("unsupported_capture_overlay");
        };
        if let Some(scale) = output_scale {
            // Resize the already laid-out overlay without allocating a source-size target.
            let to_output = |pos: egui::Pos2| content.min + pos.to_vec2() * scale;
            primitive.clip_rect = egui::Rect::from_min_max(
                to_output(primitive.clip_rect.min),
                to_output(primitive.clip_rect.max),
            );
            for vertex in &mut mesh.vertices {
                vertex.pos = to_output(vertex.pos);
            }
        }
    }
    let textures = std::mem::take(&mut output.textures_delta.set)
        .into_iter()
        .flat_map(|(id, updates)| updates.into_iter().map(move |update| (id, update)))
        .collect();
    output.textures_delta.clear();
    Ok((!primitives.is_empty()).then_some(OverlayPaint {
        primitives,
        textures,
    }))
}

#[derive(Clone)]
pub(super) struct GameCaptureCallback(Arc<GameCapture>);

struct GameCapture {
    context: egui::Context,
    world: Option<WorldPaint>,
    size: [u32; 2],
    overlay: Option<OverlayPaint>,
    cancelled: Arc<AtomicBool>,
    completion: Mutex<Option<Complete>>,
}

impl GameCaptureCallback {
    pub(super) fn context(&self) -> &egui::Context {
        &self.0.context
    }

    pub(super) fn draw(&self) -> Option<&RegisteredCallback> {
        self.0.world.as_ref().map(|world| &world.draw)
    }

    pub(super) fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    fn finish(&self, result: CaptureResult) {
        let completion = self
            .0
            .completion
            .lock()
            .expect("Game capture completion")
            .take();
        if let Some(completion) = completion.filter(|_| !self.cancelled()) {
            completion(result);
        }
    }

    pub(super) fn fail(&self, reason: &'static str) {
        self.finish(Err(reason));
    }

    pub(super) fn encode(
        self,
        resources: &mut Resources,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        assets_pending: bool,
        start: Instant,
    ) {
        if self.cancelled() {
            self.fail("capture_cancelled");
            return;
        }
        let world = self.0.world.as_ref();
        if world.is_some() && assets_pending {
            self.fail("render_pending");
            return;
        }
        let format = resources.shared.output_format;
        let bgra = match format {
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => true,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => false,
            _ => {
                self.fail("unsupported_capture_format");
                return;
            }
        };
        let [width, height] = self.0.size;
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: self.0.size,
            pixels_per_point: 1.0,
        };
        if let Some(world) = world {
            world.draw.reset();
            resources.encode_callback(&world.draw, device, queue, &screen, encoder, false, start);
            // The split output can label a retained image with this packet's
            // receipt. Only an exact newly encoded image can satisfy this request.
            if world.draw.has_pending_surface_shaders() || !world.receipt.is_fresh_encoded() {
                self.fail("render_pending");
                return;
            }
        }
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Game capture output"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Game capture composite"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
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
            if let Some(world) = world {
                let viewport = egui::PaintCallbackInfo {
                    viewport: world.rect,
                    clip_rect: world.rect,
                    pixels_per_point: 1.0,
                    screen_size_px: self.0.size,
                }
                .viewport_in_pixels();
                if viewport.width_px <= 0 || viewport.height_px <= 0 {
                    self.fail("viewport_unavailable");
                    return;
                }
                pass.set_viewport(
                    viewport.left_px as f32,
                    viewport.top_px as f32,
                    viewport.width_px as f32,
                    viewport.height_px as f32,
                    0.,
                    1.,
                );
                world.draw.composite(&mut pass, resources);
            }
        }
        if world.is_some_and(|world| !world.receipt.is_fresh_painted()) {
            self.fail("render_pending");
            return;
        }
        if let Some(overlay) = &self.0.overlay {
            overlay.encode(device, queue, encoder, &view, &screen, format);
        }
        let pitch = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Game capture staging"),
            size: u64::from(pitch) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(height),
                },
            },
            extent,
        );
        let read = buffer.clone();
        let pending = Mapping::begin(resources.game_capture_readback.clone());
        encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., move |status| {
            let _pending = pending;
            if status.is_err() {
                self.fail("gpu_readback_failed");
                self.context().request_repaint();
                return;
            }
            if !self.cancelled() {
                let image = unpack(&read, self.0.size, pitch, bgra);
                self.finish(image.map(|image| GameCaptureImage {
                    image,
                    matrices: self.0.world.as_ref().map(|world| world.matrices),
                    player_content: self.0.world.as_ref().and_then(|world| world.player_content),
                }));
            } else {
                self.fail("capture_cancelled");
            }
            read.unmap();
            self.context().request_repaint();
        });
    }
}

impl egui_wgpu::CallbackTrait for GameCaptureCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if self.cancelled() {
            self.fail("capture_cancelled");
        } else if let Some(resources) = resources.get_mut::<Resources>() {
            resources.register_game_capture(self.clone(), screen);
        } else {
            self.fail("renderer_unavailable");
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
        _pass: &mut wgpu::RenderPass<'static>,
        _resources: &egui_wgpu::CallbackResources,
    ) {
    }
}

struct Mapping(Arc<AtomicBool>);

impl Mapping {
    fn begin(flag: Arc<AtomicBool>) -> Self {
        flag.store(true, Ordering::Release);
        Self(flag)
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn unpack(
    buffer: &wgpu::Buffer,
    [width, height]: [u32; 2],
    pitch: u32,
    bgra: bool,
) -> Result<egui::ColorImage, &'static str> {
    let mapped = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|_| "gpu_readback_failed")?;
    let line = width as usize * 4;
    let mut rgba = Vec::with_capacity(line * height as usize);
    for row in mapped.chunks_exact(pitch as usize).take(height as usize) {
        rgba.extend_from_slice(&row[..line]);
    }
    if bgra {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        &rgba,
    ))
}
