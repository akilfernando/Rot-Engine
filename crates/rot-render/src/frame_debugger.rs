//! One-shot readback of the exact viewport callback that was drawn and submitted.
pub(super) mod replay;

use eframe::{egui, egui_wgpu};
use std::sync::{Arc, Mutex, Weak};

const MAX_FINAL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SCRATCH_BYTES: u64 = 256 * 1024 * 1024;
const MAX_EVENTS: usize = 4096;
const MAX_IMAGES: u64 = 160;
const MAX_MATERIALS: usize = 16;
const TILE_EDGE: u32 = 224;
const TILE_PITCH: u32 = (TILE_EDGE * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
const TILE_BYTES: u64 = TILE_PITCH as u64 * TILE_EDGE as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    Brdf,
    Environment { mip: u32, face: u32 },
    Shadow,
    ShadowCascade(usize),
    LocalShadows,
    Cluster,
    Lights2d,
    Color,
    Selection,
    Reflections,
    Velocity,
    Occlusion,
    OcclusionBlur,
    BloomDown(usize),
    BloomUp(usize),
    Underwater,
    LightShafts,
    TemporalAa,
    DofPrefilter,
    DofBlur,
    DofComposite,
    MotionBlur,
    Exposure,
    Flares,
    Composite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pass,
    Clear,
    Mesh,
    Sky,
    Grid,
    Particles,
    /// A Canvas in the world.
    WorldUi,
    Fullscreen,
    Dispatch,
}

#[derive(Clone, Debug)]
pub struct Image {
    pub size: [u32; 2],
    pub rgba: Arc<[u8]>,
}

#[derive(Clone, Debug)]
pub struct Event {
    pub pass: Pass,
    pub kind: Kind,
    pub size: [u32; 2],
    pub mesh: Option<String>,
    pub texture: Option<String>,
    pub materials: Vec<Option<Arc<str>>>,
    pub owner: Option<Arc<str>>,
    pub sources_limited: bool,
    pub indices: u32,
    pub vertices: u32,
    pub instances: u32,
    pub dispatch: Option<[u32; 3]>,
    pub image: Option<Image>,
}

impl Event {
    pub(super) fn new(pass: Pass, kind: Kind, size: [u32; 2]) -> Self {
        Self {
            pass,
            kind,
            size,
            mesh: None,
            texture: None,
            materials: Vec::new(),
            owner: None,
            sources_limited: false,
            indices: 0,
            vertices: 0,
            instances: 0,
            dispatch: None,
            image: None,
        }
    }
}

#[derive(Debug)]
pub(super) struct InstanceSource {
    pub object: Arc<str>,
    pub material: Option<Arc<str>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    NoImage,
    TooLarge,
    UnsupportedFormat,
    Readback,
}

#[derive(Debug)]
pub struct Capture {
    pub frame: u64,
    pub viewport_size: [u32; 2],
    pub render_size: [u32; 2],
    pub samples: u32,
    pub events: Vec<Event>,
    pub omitted_events: usize,
}

#[derive(Debug, Default)]
struct State {
    frame: Option<u64>,
    submitted: bool,
    cancelled: bool,
    complete: Option<Result<Capture, Failure>>,
}

#[derive(Clone, Debug, Default)]
pub struct Request(Arc<Mutex<State>>);

impl Request {
    pub fn armed(&self) -> bool {
        let state = self.0.lock().expect("frame debugger request");
        state.frame.is_none() && !state.cancelled
    }

    pub fn cancel(&self) {
        let mut state = self.0.lock().expect("frame debugger request");
        state.cancelled = true;
        state.complete = None;
    }

    /// No finished pixels are published until paint's own command buffer executes.
    pub fn take(&self) -> Option<Result<Capture, Failure>> {
        let mut state = self.0.lock().expect("frame debugger request");
        if state.submitted || matches!(state.complete, Some(Err(_))) {
            state.complete.take()
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub(super) struct Invocation {
    pub request: Request,
    pub frame: u64,
    pub rect: egui::Rect,
    pub clip: egui::Rect,
    pub sources: Option<Arc<[InstanceSource]>>,
}

impl Invocation {
    fn claim(&self) -> bool {
        let mut state = self.request.0.lock().expect("frame debugger request");
        if state.frame.is_some() || state.cancelled {
            return false;
        }
        state.frame = Some(self.frame);
        true
    }

    fn fail(&self, failure: Failure, context: &egui::Context) {
        let mut state = self.request.0.lock().expect("frame debugger request");
        if !state.cancelled {
            state.complete = Some(Err(failure));
            drop(state);
            context.request_repaint();
        }
    }

    pub fn submitted(&self, pass: &wgpu::RenderPass<'_>, context: &egui::Context) {
        let state = self.request.0.lock().expect("frame debugger request");
        if state.cancelled || state.frame != Some(self.frame) {
            return;
        }
        drop(state);
        let weak = Arc::downgrade(&self.request.0);
        let context = context.clone();
        pass.on_submitted_work_done(move || {
            if let Some(request) = weak.upgrade() {
                let mut state = request.lock().expect("frame debugger request");
                if !state.cancelled {
                    state.submitted = true;
                    drop(state);
                    context.request_repaint();
                }
            }
        });
    }
}

pub(super) struct Trace<T> {
    pub ops: Vec<T>,
    pub omitted: usize,
}

impl<T> Default for Trace<T> {
    fn default() -> Self {
        Self {
            ops: Vec::new(),
            omitted: 0,
        }
    }
}

impl<T> Trace<T> {
    pub fn push(&mut self, op: T) {
        if self.ops.len() < MAX_EVENTS {
            self.ops.push(op);
        } else {
            self.omitted += 1;
        }
    }
}

pub(super) struct Builder {
    viewport: [u32; 2],
    clip: [u32; 4],
    format: wgpu::TextureFormat,
    render_size: [u32; 2],
    samples: u32,
    events: Vec<Event>,
    image_slots: Vec<Option<Tile>>,
    omitted_events: usize,
    atlas: Option<Atlas>,
    scratch_bytes: u64,
    failure: Option<Failure>,
    shadow_scratch: Vec<([u32; 2], wgpu::TextureView)>,
    sources: Option<Arc<[InstanceSource]>>,
    preview_groups: [u64; 5],
    lease: Arc<()>,
}

#[derive(Clone, Copy)]
struct Tile {
    offset: u64,
    size: [u32; 2],
}

impl Builder {
    pub fn begin(
        invocation: &Invocation,
        screen: &egui_wgpu::ScreenDescriptor,
        output: wgpu::TextureFormat,
        render_size: [u32; 2],
        samples: u32,
        context: &egui::Context,
        in_flight: &mut Weak<()>,
    ) -> Option<Self> {
        if in_flight.strong_count() != 0 || !invocation.claim() {
            return None;
        }
        use egui::epaint::ViewportInPixels;
        let viewport = ViewportInPixels::from_points(
            &invocation.rect,
            screen.pixels_per_point,
            screen.size_in_pixels,
        );
        let clip = ViewportInPixels::from_points(
            &invocation.rect.intersect(invocation.clip),
            screen.pixels_per_point,
            screen.size_in_pixels,
        );
        let size = [viewport.width_px as u32, viewport.height_px as u32];
        if clip.width_px == 0 || clip.height_px == 0 {
            invocation.fail(Failure::NoImage, context);
            return None;
        }
        if !matches!(
            output,
            wgpu::TextureFormat::Rgba8Unorm
                | wgpu::TextureFormat::Rgba8UnormSrgb
                | wgpu::TextureFormat::Bgra8Unorm
                | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            invocation.fail(Failure::UnsupportedFormat, context);
            return None;
        }
        if u64::from(pitch(size[0])) * u64::from(size[1]) > MAX_FINAL_BYTES {
            invocation.fail(Failure::TooLarge, context);
            return None;
        }
        let lease = Arc::new(());
        *in_flight = Arc::downgrade(&lease);
        Some(Self {
            viewport: size,
            clip: [
                (clip.left_px - viewport.left_px) as u32,
                (clip.top_px - viewport.top_px) as u32,
                clip.width_px as u32,
                clip.height_px as u32,
            ],
            format: output,
            render_size,
            samples,
            events: Vec::new(),
            image_slots: Vec::new(),
            omitted_events: 0,
            atlas: None,
            scratch_bytes: u64::from(pitch(size[0])) * u64::from(size[1]) * 2
                + TILE_BYTES * MAX_IMAGES,
            failure: None,
            shadow_scratch: Vec::new(),
            sources: invocation.sources.clone(),
            preview_groups: [0; 5],
            lease,
        })
    }

    pub fn mesh_event(
        &self,
        pass: Pass,
        size: [u32; 2],
        group: &super::DrawGroup,
        indices: u32,
        range: std::ops::Range<u32>,
    ) -> Event {
        let mut event = Event {
            mesh: Some(
                group
                    .key
                    .as_deref()
                    .map(crate::authored_asset_id)
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        group
                            .primitive
                            .map_or_else(|| "Cube".to_owned(), |primitive| format!("{primitive:?}"))
                    }),
            ),
            texture: group
                .binding
                .texture
                .as_deref()
                .map(crate::authored_asset_id)
                .map(str::to_owned),
            indices,
            instances: range.end - range.start,
            ..Event::new(pass, Kind::Mesh, size)
        };
        if let Some(sources) = &self.sources {
            let first = range.start as usize;
            let end = range.end as usize;
            event.sources_limited = end > sources.len();
            if let Some(sources) = sources.get(first..end.min(sources.len())) {
                if range.len() == 1 {
                    event.owner = sources.first().map(|source| source.object.clone());
                }
                for source in sources {
                    if !event.materials.contains(&source.material) {
                        if event.materials.len() == MAX_MATERIALS {
                            event.sources_limited = true;
                            break;
                        }
                        event.materials.push(source.material.clone());
                    }
                }
            }
        }
        event
    }

    pub fn reserve_scratch(&mut self, bytes: u64) -> bool {
        if self.scratch_bytes.saturating_add(bytes) > MAX_SCRATCH_BYTES {
            self.failure = Some(Failure::TooLarge);
            return false;
        }
        self.scratch_bytes += bytes;
        true
    }

    pub fn omitted(&mut self, count: usize) {
        self.omitted_events += count;
    }

    pub fn shadow_scratch(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
    ) -> Option<wgpu::TextureView> {
        if let Some((_, view)) = self.shadow_scratch.iter().find(|(seen, _)| *seen == size) {
            return Some(view.clone());
        }
        if !self.reserve_scratch(u64::from(size[0]) * u64::from(size[1]) * 4) {
            return None;
        }
        let view = texture(
            device,
            size,
            crate::DEPTH,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            1,
        )
        .create_view(&Default::default());
        self.shadow_scratch.push((size, view.clone()));
        Some(view)
    }

    pub fn event(&mut self, event: Event) {
        self.record(event, None);
    }

    fn record(&mut self, event: Event, tile: Option<Tile>) {
        if self.events.len() < MAX_EVENTS - 1 {
            self.events.push(event);
            self.image_slots.push(tile);
        } else {
            self.omitted_events += 1;
        }
    }

    pub fn has_preview_space(&self, pass: Pass) -> bool {
        let (group, quota) = preview_group(pass);
        self.failure.is_none()
            && self.events.len() < MAX_EVENTS - 1
            && self.preview_groups[group] < quota
    }

    pub fn pass_end(&mut self, pass: Pass, size: [u32; 2]) {
        let tile = self
            .events
            .last()
            .filter(|event| event.pass == pass)
            .and_then(|_| self.image_slots.last().copied().flatten());
        self.record(Event::new(pass, Kind::Pass, size), tile);
    }

    pub fn fullscreen(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        stage: Pass,
        size: [u32; 2],
        view: &wgpu::TextureView,
        mode: Preview,
    ) {
        let event = Event {
            vertices: 3,
            instances: 1,
            ..Event::new(stage, Kind::Fullscreen, size)
        };
        self.snapshot(device, encoder, event, view, mode);
    }

    pub fn snapshot(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        event: Event,
        view: &wgpu::TextureView,
        mode: Preview,
    ) {
        let tile = if self.has_preview_space(event.pass) {
            self.preview_groups[preview_group(event.pass).0] += 1;
            let atlas = self.atlas.get_or_insert_with(|| Atlas::new(device));
            Some(atlas.record(device, encoder, event.size, view, mode))
        } else {
            None
        };
        self.record(event, tile);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish(
        mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        binding: &wgpu::BindGroup,
        groups: [Option<&wgpu::BindGroup>; 2],
        invocation: &Invocation,
        ctx: &egui::Context,
    ) {
        // Retire even a partial command buffer after its real queue execution.
        let lease = self.lease.clone();
        encoder.on_submitted_work_done(move || drop(lease));
        if let Some(failure) = self.failure {
            invocation.fail(failure, ctx);
            return;
        }
        let texture = texture(
            device,
            self.viewport,
            self.format,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            1,
        );
        let view = texture.create_view(&Default::default());
        {
            let mut pass = color_pass(encoder, &view, "Frame Debugger final composite");
            pass.set_scissor_rect(self.clip[0], self.clip[1], self.clip[2], self.clip[3]);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, binding, &[]);
            for (index, group) in groups.into_iter().flatten().enumerate() {
                pass.set_bind_group(1 + index as u32, group, &[]);
            }
            pass.draw(0..3, 0..1);
        }
        let mut event = Event::new(Pass::Composite, Kind::Fullscreen, self.viewport);
        event.vertices = 3;
        event.instances = 1;
        self.events.push(event);
        let row_pitch = pitch(self.viewport[0]);
        let final_buffer = buffer(device, u64::from(row_pitch) * u64::from(self.viewport[1]));
        copy(
            encoder,
            &texture,
            &final_buffer,
            0,
            row_pitch,
            self.viewport,
        );

        let publication = Arc::new(Mutex::new(Publication {
            capture: Some(Capture {
                frame: invocation.frame,
                viewport_size: self.viewport,
                render_size: self.render_size,
                samples: self.samples,
                events: self.events,
                omitted_events: self.omitted_events,
            }),
            left: 1 + usize::from(self.atlas.is_some()),
            failed: false,
        }));
        let weak = Arc::downgrade(&invocation.request.0);
        let context = ctx.clone();
        let publish = {
            let publication = publication.clone();
            move |read: Option<&[u8]>, apply: &dyn Fn(&mut Capture, &[u8])| {
                let mut publication = publication.lock().expect("frame debugger readback");
                if let Some(bytes) = read {
                    if let Some(capture) = publication.capture.as_mut() {
                        apply(capture, bytes);
                    }
                } else {
                    publication.failed = true;
                }
                publication.left -= 1;
                if publication.left == 0 {
                    if let Some(request) = weak.upgrade() {
                        let result = if publication.failed {
                            Err(Failure::Readback)
                        } else {
                            Ok(publication.capture.take().expect("capture completed"))
                        };
                        let mut state = request.lock().expect("frame debugger request");
                        if !state.cancelled {
                            state.complete = Some(result);
                            drop(state);
                            context.request_repaint();
                        }
                    }
                }
            }
        };
        if let Some(atlas) = self.atlas {
            let publish = publish.clone();
            let slots = self.image_slots;
            map(encoder, atlas.buffer, move |read| {
                publish(read, &|capture, bytes| {
                    let mut images = std::collections::BTreeMap::new();
                    for (event, tile) in capture.events.iter_mut().zip(&slots) {
                        if let Some(tile) = tile {
                            let image = images.entry(tile.offset).or_insert_with(|| {
                                unpack(&bytes[tile.offset as usize..], tile.size, TILE_PITCH, false)
                            });
                            event.image = Some(image.clone());
                        }
                    }
                });
            });
        }
        let size = self.viewport;
        let bgra = matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        map(encoder, final_buffer, move |read| {
            publish(read, &|capture, bytes| {
                capture.events.last_mut().expect("final image event").image =
                    Some(unpack(bytes, size, row_pitch, bgra));
            });
        });
    }
}

struct Publication {
    capture: Option<Capture>,
    left: usize,
    failed: bool,
}

fn pitch(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

fn buffer(device: &wgpu::Device, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Frame Debugger readback"),
        size: bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    })
}

pub(super) fn texture(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    sample_count: u32,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Frame Debugger attachment"),
        size: extent(size),
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn extent(size: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: size[0],
        height: size[1],
        depth_or_array_layers: 1,
    }
}

fn copy(
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    buffer: &wgpu::Buffer,
    offset: u64,
    bytes_per_row: u32,
    size: [u32; 2],
) {
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(size[1]),
            },
        },
        extent(size),
    );
}

fn map(
    encoder: &mut wgpu::CommandEncoder,
    buffer: wgpu::Buffer,
    receive: impl FnOnce(Option<&[u8]>) + Send + 'static,
) {
    let read = buffer.clone();
    encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., move |result| {
        if result.is_ok() {
            let data = read
                .slice(..)
                .get_mapped_range()
                .expect("completed frame debugger map");
            receive(Some(&data));
            drop(data);
            read.unmap();
        } else {
            receive(None);
        }
    });
}

fn unpack(bytes: &[u8], size: [u32; 2], pitch: u32, bgra: bool) -> Image {
    let line = size[0] as usize * 4;
    let mut rgba = Vec::with_capacity(line * size[1] as usize);
    for row in bytes.chunks_exact(pitch as usize).take(size[1] as usize) {
        rgba.extend_from_slice(&row[..line]);
    }
    if bgra {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    Image {
        size,
        rgba: rgba.into(),
    }
}

fn color_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    label: &str,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

// Independent budgets keep shadow cascades and cubemap bakes from using
// all the tiles before the viewport's color or post passes start.
fn preview_group(pass: Pass) -> (usize, u64) {
    match pass {
        Pass::Brdf | Pass::Environment { .. } => (0, 32),
        Pass::Shadow | Pass::ShadowCascade(_) | Pass::LocalShadows => (1, 48),
        Pass::Color => (2, 52),
        Pass::Selection => (3, 12),
        _ => (4, 16),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Preview {
    Color,
    Mask,
    Depth,
    /// Motion vectors: unset pixels black, offsets as red and green.
    Velocity,
}

struct Atlas {
    buffer: wgpu::Buffer,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    color: wgpu::RenderPipeline,
    mask: wgpu::RenderPipeline,
    depth: wgpu::RenderPipeline,
    velocity: wgpu::RenderPipeline,
    count: u64,
}

impl Atlas {
    fn new(device: &wgpu::Device) -> Self {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let texture = texture(
            device,
            [TILE_EDGE; 2],
            format,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            1,
        );
        let view = texture.create_view(&Default::default());
        let shader = device.create_shader_module(wgpu::include_wgsl!("frame_debugger.wgsl"));
        let make = |entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Frame Debugger attachment preview"),
                layout: None,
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
            buffer: buffer(device, TILE_BYTES * MAX_IMAGES),
            texture,
            view,
            color: make("color"),
            mask: make("mask"),
            depth: make("depth"),
            velocity: make("velocity"),
            count: 0,
        }
    }

    fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: [u32; 2],
        input: &wgpu::TextureView,
        mode: Preview,
    ) -> Tile {
        let scale = (TILE_EDGE as f64 / f64::from(source[0].max(source[1]))).min(1.0);
        let size = source.map(|value| (f64::from(value) * scale).round().max(1.0) as u32);
        let pipeline = match mode {
            Preview::Color => &self.color,
            Preview::Mask => &self.mask,
            Preview::Depth => &self.depth,
            Preview::Velocity => &self.velocity,
        };
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Frame Debugger attachment preview binding"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(input),
            }],
        });
        {
            let mut pass = color_pass(encoder, &self.view, "Frame Debugger preview tile");
            pass.set_viewport(0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &binding, &[]);
            pass.draw(0..3, 0..1);
        }
        let offset = self.count * TILE_BYTES;
        copy(
            encoder,
            &self.texture,
            &self.buffer,
            offset,
            TILE_PITCH,
            size,
        );
        self.count += 1;
        Tile { offset, size }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_debugger_readback_waits_for_the_matching_submission() {
        let request = Request::default();
        let invocation = Invocation {
            request: request.clone(),
            frame: 8,
            rect: egui::Rect::ZERO,
            clip: egui::Rect::ZERO,
            sources: None,
        };
        assert!(invocation.claim());
        assert!(
            !invocation.claim(),
            "only one source callback can claim a request"
        );
        let capture = Capture {
            frame: 8,
            viewport_size: [1, 1],
            render_size: [1, 1],
            samples: 1,
            events: Vec::new(),
            omitted_events: 0,
        };
        request.0.lock().unwrap().complete = Some(Ok(capture));
        assert!(request.take().is_none());
        request.0.lock().unwrap().submitted = true;
        assert_eq!(request.take().unwrap().unwrap().frame, 8);
        assert!(request.take().is_none());
        let old = Request::default();
        let stale = Invocation {
            request: old.clone(),
            ..invocation
        };
        old.cancel();
        assert!(
            !stale.claim(),
            "cancellation invalidates already queued callbacks"
        );
    }
}
