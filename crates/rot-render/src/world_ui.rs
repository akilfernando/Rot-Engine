//! Canvases in the world: painted with egui's own renderer into a texture
//! each, and drawn as a flat surface among the scene's transparent draws.
//!
//! The host's painter says when a canvas changed. Only then is it painted
//! again: every changed canvas of a frame goes into one shared scratch
//! picture in one pass, is made linear and halved into smaller levels
//! there, and is copied to its own texture. An unchanged canvas uploads and
//! paints nothing, and a canvas no view shows for a while loses its texture.
use super::particles::Camera;
use eframe::{egui, egui_wgpu};
use glam::{DVec3, Mat4, Vec3};
use rot_scene::game_ui::world::{
    UiFaceCamera, UiWorldFrame, UiWorldSurface, UiWorldView, MAX_CANVAS_PIXELS,
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
};

/// The most canvases one view draws; the nearest ones are kept.
pub const MAX_VIEW_CANVASES: usize = 512;
/// The most texture memory canvases hold; a canvas over it is not drawn.
pub const MAX_CANVAS_BYTES: u64 = 256 * 1024 * 1024;
/// Frames a canvas keeps its texture after a view last showed it.
const KEEP_FRAMES: u64 = 120;
/// Smaller levels stop here, so the shared picture packs well: the smallest
/// level of the largest canvas is 16 pixels.
const MAX_LEVELS: u32 = 8;
/// The longest side of the shared picture.
const MAX_SCRATCH: u32 = 4096;

/// Where to paint one canvas of a frame, in pixels.
#[derive(Clone, Copy, Debug)]
pub struct WorldUiCell {
    /// Its index in the frame.
    pub canvas: usize,
    pub rect: egui::Rect,
}

/// What a painter made: meshes at one pixel per point, and its new font and
/// image texels.
#[derive(Default)]
pub struct WorldUiMeshes {
    pub primitives: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
}

/// Paints canvases for the renderer. The host has one for each set of
/// canvases it shows, such as the running game or the Scene view.
pub trait WorldUiPainter: Send {
    /// A number that changes when what the canvas shows at this size has
    /// changed. Called once a frame for every canvas a view shows.
    fn revision(&mut self, frame: &UiWorldFrame, canvas: usize, pixels: [u32; 2]) -> u64;

    /// Paint canvases, each inside its own cell.
    fn paint(&mut self, frame: &UiWorldFrame, cells: &[WorldUiCell]) -> WorldUiMeshes;
}

/// A shared painter, given to every view that shows its canvases.
#[derive(Clone)]
pub struct WorldUi(Arc<Mutex<dyn WorldUiPainter>>);

impl WorldUi {
    pub fn new(painter: Arc<Mutex<dyn WorldUiPainter>>) -> Self {
        Self(painter)
    }
}

impl std::fmt::Debug for WorldUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WorldUi")
    }
}

/// One canvas in one view.
#[derive(Clone, Copy)]
pub(super) struct Draw {
    /// Its index in the frame.
    canvas: usize,
    /// As a mesh's, for the order among transparent draws.
    pub depth: f32,
    pub sort_order: i32,
    instance: Instance,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    center: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
}

/// The canvases one view draws.
pub(super) struct ViewDraws {
    frame: Arc<UiWorldFrame>,
    painter: WorldUi,
    pub draws: Vec<Draw>,
    /// What the drawn canvases show, once they are painted: TAA's still
    /// test and the image a view keeps read it.
    shown: AtomicU64,
}

/// The camera of a view, from its matrix.
fn world_view(view_projection: Mat4, eye_mode: [f32; 4]) -> Option<UiWorldView> {
    let [x, y, z, perspective] = eye_mode;
    let perspective = perspective > 0.5;
    // Depth grows along the view direction: in W with perspective, in Z
    // without.
    let row = |index| view_projection.row(index).truncate().as_dvec3();
    UiWorldView::new(
        DVec3::new(x.into(), y.into(), z.into()),
        row(if perspective { 3 } else { 2 }),
        row(1),
        perspective,
    )
}

/// The camera of a view whose eye is not at hand, as when picking.
fn view_of(view_projection: Mat4) -> Option<UiWorldView> {
    // Every ray of a perspective view meets at the eye, where W is 0.
    let perspective = view_projection.row(3).truncate() != Vec3::ZERO;
    let eye = view_projection.as_dmat4().inverse() * glam::DVec4::Z;
    let eye = if perspective {
        (eye.truncate() / eye.w).as_vec3()
    } else {
        Vec3::ZERO
    };
    world_view(
        view_projection,
        eye.extend(f32::from(u8::from(perspective))).to_array(),
    )
}

/// The nearest canvas a ray meets on a side that shows, and how far along
/// it: what a click in the Scene view selects.
pub(super) fn picked<'a>(
    draw: &super::DrawScene<'a>,
    view_projection: Mat4,
    origin: DVec3,
    direction: DVec3,
) -> Option<(&'a str, f64)> {
    let frame = draw.ui_world?;
    let view = view_of(view_projection)?;
    frame
        .shown()
        .filter(|(_, canvas, _)| {
            draw.unpickable
                .is_none_or(|ids| !ids.contains(&canvas.object))
        })
        .filter_map(|(_, canvas, object)| {
            let hit = canvas
                .settings
                .surface(object, &view)?
                .meet(origin, direction)?;
            let shows = hit.inside() && (hit.front || canvas.settings.double_sided);
            shows.then_some((canvas.object.as_str(), hit.distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Points around the canvases of `selected` objects, to frame them by.
pub(super) fn fit_points(
    frame: Option<&UiWorldFrame>,
    selected: impl Fn(&str) -> bool,
) -> Vec<DVec3> {
    let any = UiWorldView::new(DVec3::ZERO, DVec3::NEG_Z, DVec3::Y, false);
    let mut points = Vec::new();
    let shown = frame.into_iter().flat_map(UiWorldFrame::shown);
    for (_, canvas, object) in shown.filter(|(_, canvas, _)| selected(&canvas.object)) {
        let Some(surface) = any.and_then(|view| canvas.settings.surface(object, &view)) else {
            continue;
        };
        if canvas.settings.face_camera == UiFaceCamera::Off {
            points.extend(corners(&surface));
        } else {
            // It may turn any way.
            let reach = surface.right.length().hypot(surface.up.length());
            points
                .extend([DVec3::splat(-reach), DVec3::splat(reach)].map(|at| surface.center + at));
        }
    }
    points
}

/// Where the edges of the canvases of `selected` objects are in a view drawn
/// in `rect`.
pub fn edges(
    frame: &UiWorldFrame,
    view_projection: Mat4,
    rect: egui::Rect,
    selected: impl Fn(&str) -> bool,
) -> Vec<[egui::Pos2; 2]> {
    let Some(view) = view_of(view_projection) else {
        return Vec::new();
    };
    let mut edges = Vec::new();
    for (_, canvas, object) in frame.shown() {
        let Some(surface) = selected(&canvas.object)
            .then(|| canvas.settings.surface(object, &view))
            .flatten()
        else {
            continue;
        };
        let corners = corners(&surface).map(|at| view_projection.as_dmat4() * at.extend(1.0));
        for index in 0..4 {
            // Only the part in front of the eye.
            let (a, b) = (corners[index], corners[(index + 1) % 4]);
            let near = 1e-3;
            if a.w < near && b.w < near {
                continue;
            }
            let cut = |from: glam::DVec4, to: glam::DVec4| {
                if from.w >= near {
                    from
                } else {
                    from.lerp(to, (near - from.w) / (to.w - from.w))
                }
            };
            edges.push([cut(a, b), cut(b, a)].map(|at| {
                let (x, y) = ((at.x / at.w) as f32, (at.y / at.w) as f32);
                rect.min + egui::vec2(x + 1.0, 1.0 - y) * 0.5 * rect.size()
            }));
        }
    }
    edges
}

fn corners(surface: &UiWorldSurface) -> [DVec3; 4] {
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(x, y)| surface.center + surface.right * x + surface.up * y)
}

/// Whether a view may see any of the surface: its corners are not all
/// outside one side of the picture.
fn in_view(view_projection: Mat4, surface: &UiWorldSurface) -> bool {
    let clips = corners(surface).map(|corner| view_projection * corner.as_vec3().extend(1.0));
    let outside: [fn(glam::Vec4) -> bool; 6] = [
        |p| p.x < -p.w,
        |p| p.x > p.w,
        |p| p.y < -p.w,
        |p| p.y > p.w,
        |p| p.z < 0.0,
        |p| p.z > p.w,
    ];
    !outside
        .iter()
        .any(|out| clips.iter().all(|clip| out(*clip)))
}

/// The canvases a view shows, farthest first. None without any.
pub(super) fn draws(
    frame: Option<&Arc<UiWorldFrame>>,
    painter: Option<&WorldUi>,
    view_projection: Mat4,
    eye_mode: [f32; 4],
    skip_owner: impl Fn(&str) -> bool,
    depth: impl Fn(Vec3) -> f32,
) -> Option<ViewDraws> {
    let (frame, painter) = (frame?, painter?);
    let view = world_view(view_projection, eye_mode)?;
    let mut draws: Vec<_> = frame
        .shown()
        .filter(|(_, canvas, _)| !skip_owner(&canvas.object))
        .filter_map(|(index, canvas, object)| {
            let surface = canvas.settings.surface(object, &view)?;
            if !(canvas.settings.double_sided || surface.faces(&view))
                || !in_view(view_projection, &surface)
            {
                return None;
            }
            Some(Draw {
                canvas: index,
                depth: depth(surface.center.as_vec3()),
                sort_order: canvas.sort_order,
                instance: Instance {
                    center: surface.center.as_vec3().to_array(),
                    right: surface.right.as_vec3().to_array(),
                    up: surface.up.as_vec3().to_array(),
                },
            })
        })
        .collect();
    draws.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    if draws.len() > MAX_VIEW_CANVASES {
        warn_once(&format!(
            "More than {MAX_VIEW_CANVASES} Canvases are in view; the farthest are not drawn"
        ));
        draws.drain(..draws.len() - MAX_VIEW_CANVASES);
    }
    (!draws.is_empty()).then(|| ViewDraws {
        frame: Arc::clone(frame),
        painter: painter.clone(),
        draws,
        shown: AtomicU64::new(0),
    })
}

/// Each limit is reported once, not every frame.
fn warn_once(message: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    if let Ok(mut said) = SAID.lock() {
        if !said.iter().any(|old| old == message) {
            log::warn!("{message}");
            said.push(message.to_owned());
        }
    }
}

impl ViewDraws {
    /// The canvases' places and pictures, for a view that keeps its image
    /// while nothing changes.
    pub(super) fn hash(&self, hasher: &mut impl std::hash::Hasher) {
        for draw in &self.draws {
            hasher.write(bytemuck::bytes_of(&draw.instance));
        }
        hasher.write_u64(self.shown.load(Ordering::Relaxed));
    }

    pub(super) fn object(&self, draw: usize) -> &str {
        &self.frame.plan.canvases[self.draws[draw].canvas].object
    }
}

struct Picture {
    size: [u32; 2],
    levels: u32,
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
    revision: u64,
    seen: u64,
}

impl Picture {
    fn bytes(&self) -> u64 {
        picture_bytes(self.size, self.levels)
    }
}

fn picture_bytes([width, height]: [u32; 2], levels: u32) -> u64 {
    (0..levels)
        .map(|level| u64::from(width >> level) * u64::from(height >> level) * 4)
        .sum()
}

/// Levels down to a short side of one pixel, at most [`MAX_LEVELS`].
fn level_count([width, height]: [u32; 2]) -> u32 {
    (width.min(height).ilog2() + 1).min(MAX_LEVELS)
}

/// One painter's fonts, images and pictures on the GPU.
struct Source {
    painter: Weak<Mutex<dyn WorldUiPainter>>,
    renderer: egui_wgpu::Renderer,
    pictures: HashMap<String, Picture>,
}

struct Scratch {
    size: [u32; 2],
    painted: wgpu::TextureView,
    painted_bind: wgpu::BindGroup,
    linear: wgpu::Texture,
    /// Each level, to draw into and to read the next one from.
    levels: Vec<(wgpu::TextureView, wgpu::BindGroup)>,
    used: u64,
}

/// What painting canvases did since the renderer started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldUiStats {
    /// Canvases painted, and the passes and vertices that took.
    pub painted: u64,
    pub batches: u64,
    pub vertices: u64,
    /// Pictures held now, and their bytes with the shared picture's.
    pub pictures: usize,
    pub bytes: u64,
}

/// What every view shares: the pictures, and how to make and draw them.
pub(super) struct Shared {
    sources: Vec<Source>,
    scratch: Option<Scratch>,
    frame: u64,
    camera_layout: wgpu::BindGroupLayout,
    picture_layout: wgpu::BindGroupLayout,
    read_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    shader: wgpu::ShaderModule,
    light: wgpu::RenderPipeline,
    halve: wgpu::RenderPipeline,
    /// For single-sample and multisampled targets, as particles have.
    layouts: [wgpu::PipelineLayout; 2],
    surfaces: HashMap<(wgpu::TextureFormat, u32), wgpu::RenderPipeline>,
    stats: WorldUiStats,
}

const PAINTED: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const LINEAR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

fn texture_entry(filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl Shared {
    pub(super) fn new(device: &wgpu::Device, lighting: &[wgpu::BindGroupLayout; 2]) -> Self {
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let camera_layout = layout(
            "World canvas camera",
            &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size_of::<Camera>() as u64),
                },
                count: None,
            }],
        );
        let picture_layout = layout(
            "World canvas picture",
            &[
                texture_entry(true),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        );
        let read_layout = layout("World canvas level", &[texture_entry(false)]);
        let shader = device.create_shader_module(wgpu::include_wgsl!("world_ui.wgsl"));
        let read = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("World canvas level"),
            bind_group_layouts: &[Some(&read_layout)],
            immediate_size: 0,
        });
        let fill = |entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("World canvas level"),
                layout: Some(&read),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_fill"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(LINEAR.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            sources: Vec::new(),
            scratch: None,
            frame: 0,
            light: fill("fs_light"),
            halve: fill("fs_halve"),
            layouts: lighting.each_ref().map(|lighting| {
                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("World canvas surface"),
                    bind_group_layouts: &[
                        Some(&camera_layout),
                        Some(&picture_layout),
                        Some(lighting),
                    ],
                    immediate_size: 0,
                })
            }),
            camera_layout,
            picture_layout,
            read_layout,
            // Text stays readable at a slant: anisotropic filtering picks
            // the level of the short way across a pixel's footprint.
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("World canvas"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 16,
                ..Default::default()
            }),
            shader,
            surfaces: HashMap::new(),
            stats: WorldUiStats::default(),
        }
    }

    /// Paint what changed on the canvases these views show. Runs before any
    /// of them draws, and submits its own work.
    pub(super) fn prepare<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        views: impl Iterator<Item = &'a ViewDraws>,
    ) {
        self.frame += 1;
        for view in views {
            self.prepare_view(device, queue, view);
        }
        let frame = self.frame;
        self.sources.retain_mut(|source| {
            source
                .pictures
                .retain(|_, picture| picture.seen + KEEP_FRAMES > frame);
            source.painter.strong_count() > 0
        });
        if self
            .scratch
            .as_ref()
            .is_some_and(|scratch| scratch.used + KEEP_FRAMES <= frame)
        {
            self.scratch = None;
        }
        self.stats.pictures = self
            .sources
            .iter()
            .map(|source| source.pictures.len())
            .sum();
        self.stats.bytes = self.picture_bytes()
            + self
                .scratch
                .as_ref()
                .map_or(0, |scratch| picture_bytes(scratch.size, 1) * 7 / 3);
    }

    fn picture_bytes(&self) -> u64 {
        self.sources
            .iter()
            .flat_map(|source| source.pictures.values())
            .map(Picture::bytes)
            .sum()
    }

    /// Let go of every picture. The painters' fonts and images stay: a
    /// painter sends them only once.
    pub(super) fn release(&mut self) {
        for source in &mut self.sources {
            source.pictures.clear();
        }
        self.scratch = None;
    }

    pub(super) fn stats(&self) -> WorldUiStats {
        self.stats
    }

    fn prepare_view(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, view: &ViewDraws) {
        let index = self
            .sources
            .iter()
            .position(|source| {
                std::ptr::addr_eq(source.painter.as_ptr(), Arc::as_ptr(&view.painter.0))
            })
            .unwrap_or_else(|| {
                self.sources.push(Source {
                    painter: Arc::downgrade(&view.painter.0),
                    renderer: egui_wgpu::Renderer::new(
                        device,
                        PAINTED,
                        // Dithering would paint a still canvas differently
                        // from place to place.
                        egui_wgpu::RendererOptions {
                            dithering: false,
                            ..Default::default()
                        },
                    ),
                    pictures: HashMap::new(),
                });
                self.sources.len() - 1
            });
        let Ok(mut painter) = view.painter.0.lock() else {
            return;
        };
        let mut held = self.picture_bytes();
        let mut dirty = Vec::new();
        let mut shown = 0u64;
        // Nearest first: when memory runs out it is the far ones that go.
        for draw in view.draws.iter().rev() {
            let canvas = &view.frame.plan.canvases[draw.canvas];
            let size = canvas.settings.pixels();
            let revision = painter.revision(&view.frame, draw.canvas, size);
            shown = shown.wrapping_mul(0x100_0000_01b3).wrapping_add(revision);
            let pictures = &mut self.sources[index].pictures;
            let picture = pictures.get_mut(&canvas.object);
            if let Some(picture) = picture.filter(|picture| picture.size == size) {
                picture.seen = self.frame;
                if picture.revision != revision {
                    picture.revision = revision;
                    dirty.push((draw.canvas, size));
                }
                continue;
            }
            let levels = level_count(size);
            let bytes = picture_bytes(size, levels);
            if held + bytes > MAX_CANVAS_BYTES {
                // Textures no view shows now make room first.
                for source in &mut self.sources {
                    source.pictures.retain(|_, old| old.seen == self.frame);
                }
                held = self.picture_bytes();
                if held + bytes > MAX_CANVAS_BYTES {
                    warn_once(&format!(
                        "Canvases in view need over {} MiB; some are not drawn",
                        MAX_CANVAS_BYTES / (1024 * 1024)
                    ));
                    self.sources[index].pictures.remove(&canvas.object);
                    continue;
                }
            }
            held += bytes;
            let picture = self.picture(device, size, levels, revision);
            self.sources[index]
                .pictures
                .insert(canvas.object.clone(), picture);
            dirty.push((draw.canvas, size));
        }
        view.shown.store(shown, Ordering::Relaxed);
        while !dirty.is_empty() {
            let (batch, [width, height]) = pack(&mut dirty);
            self.paint(
                device,
                queue,
                index,
                &view.frame,
                &mut *painter,
                &batch,
                [width, height],
            );
        }
    }

    fn picture(
        &self,
        device: &wgpu::Device,
        size: [u32; 2],
        levels: u32,
        revision: u64,
    ) -> Picture {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("World canvas picture"),
            size: extent(size),
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LINEAR,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("World canvas picture"),
            layout: &self.picture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Picture {
            size,
            levels,
            texture,
            bind,
            revision,
            seen: self.frame,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source: usize,
        frame: &UiWorldFrame,
        painter: &mut dyn WorldUiPainter,
        cells: &[WorldUiCell],
        size: [u32; 2],
    ) {
        let mut made = painter.paint(frame, cells);
        if self
            .scratch
            .as_ref()
            .is_none_or(|scratch| scratch.size[0] < size[0] || scratch.size[1] < size[1])
        {
            let old = self.scratch.as_ref().map_or([256; 2], |old| old.size);
            let size = std::array::from_fn(|axis| {
                size[axis]
                    .next_power_of_two()
                    .max(old[axis])
                    .min(MAX_SCRATCH)
            });
            self.scratch = Some(Scratch::new(device, &self.read_layout, size));
        }
        let scratch = self.scratch.as_mut().expect("made above");
        scratch.used = self.frame;
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: scratch.size,
            pixels_per_point: 1.0,
        };
        let source = &mut self.sources[source];
        for (id, deltas) in &made.textures.set {
            for delta in deltas {
                source.renderer.update_texture(device, queue, *id, delta);
            }
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("World canvases"),
        });
        let extra =
            source
                .renderer
                .update_buffers(device, queue, &mut encoder, &made.primitives, &screen);
        let attach = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("World canvases"),
                color_attachments: &[attach(&scratch.painted)],
                ..Default::default()
            })
            .forget_lifetime();
        source.renderer.render(&mut pass, &made.primitives, &screen);
        drop(pass);
        let pictures: Vec<_> = cells
            .iter()
            .filter_map(|cell| {
                let object = &frame.plan.canvases[cell.canvas].object;
                Some((cell, source.pictures.get(object)?))
            })
            .collect();
        let levels = pictures
            .iter()
            .map(|(_, picture)| picture.levels)
            .max()
            .unwrap_or(0);
        let mut read = &scratch.painted_bind;
        for (level, (view, bind)) in scratch.levels.iter().take(levels as usize).enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("World canvas level"),
                color_attachments: &[attach(view)],
                ..Default::default()
            });
            pass.set_pipeline(if level == 0 { &self.light } else { &self.halve });
            pass.set_bind_group(0, read, &[]);
            pass.set_scissor_rect(0, 0, (size[0] >> level).max(1), (size[1] >> level).max(1));
            pass.draw(0..3, 0..1);
            read = bind;
        }
        for (cell, picture) in pictures {
            let origin = [cell.rect.min.x as u32, cell.rect.min.y as u32];
            for level in 0..picture.levels {
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &scratch.linear,
                        mip_level: level,
                        origin: wgpu::Origin3d {
                            x: origin[0] >> level,
                            y: origin[1] >> level,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &picture.texture,
                        mip_level: level,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    extent(picture.size.map(|side| (side >> level).max(1))),
                );
            }
        }
        queue.submit(extra.into_iter().chain([encoder.finish()]));
        for id in &made.textures.free {
            source.renderer.free_texture(id);
        }
        self.stats.painted += cells.len() as u64;
        self.stats.batches += 1;
        self.stats.vertices += made
            .primitives
            .iter()
            .map(|primitive| match &primitive.primitive {
                egui::epaint::Primitive::Mesh(mesh) => mesh.vertices.len() as u64,
                egui::epaint::Primitive::Callback(_) => 0,
            })
            .sum::<u64>();
        // egui asks that a delta is emptied once it is used.
        made.textures.clear();
    }

    fn surface(&mut self, device: &wgpu::Device, target: (wgpu::TextureFormat, u32)) {
        let (format, samples) = target;
        self.surfaces.entry(target).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("World canvas surface"),
                layout: Some(&self.layouts[usize::from(samples > 1)]),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_surface"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Instance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            0 => Float32x3, 1 => Float32x3, 2 => Float32x3
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs_surface"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                // Which side shows is decided before the draw.
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: super::DEPTH,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: samples,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        });
    }
}

impl Scratch {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, size: [u32; 2]) -> Self {
        let texture = |label, format, levels, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent(size),
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | usage,
                view_formats: &[],
            })
        };
        let bind = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("World canvas level"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                }],
            })
        };
        let painted = texture(
            "World canvases as painted",
            PAINTED,
            1,
            wgpu::TextureUsages::empty(),
        )
        .create_view(&Default::default());
        let levels = level_count(size);
        let linear = texture(
            "World canvases as light",
            LINEAR,
            levels,
            wgpu::TextureUsages::COPY_SRC,
        );
        Self {
            size,
            painted_bind: bind(&painted),
            painted,
            levels: (0..levels)
                .map(|level| {
                    let view = linear.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: level,
                        mip_level_count: Some(1),
                        ..Default::default()
                    });
                    let bind = bind(&view);
                    (view, bind)
                })
                .collect(),
            linear,
            used: 0,
        }
    }
}

/// Place as many canvases as fit in one shared picture, tallest first, and
/// take them off the list. Each starts at a multiple of its smallest
/// level's texel, so halving the picture halves each canvas on its own.
fn pack(dirty: &mut Vec<(usize, [u32; 2])>) -> (Vec<WorldUiCell>, [u32; 2]) {
    dirty.sort_by_key(|(canvas, [width, height])| {
        (
            std::cmp::Reverse(*height),
            std::cmp::Reverse(*width),
            *canvas,
        )
    });
    let taken =
        |size: [u32; 2]| size.map(|side| side.next_multiple_of(1 << (level_count(size) - 1)));
    let area: u64 = dirty
        .iter()
        .map(|(_, size)| taken(*size).map(u64::from).iter().product::<u64>())
        .sum();
    let widest = dirty
        .iter()
        .map(|(_, size)| taken(*size)[0])
        .max()
        .unwrap_or(1);
    let width = (area.isqrt() as u32)
        .max(widest)
        .next_power_of_two()
        .min(MAX_SCRATCH);
    let mut cells = Vec::with_capacity(dirty.len());
    // The shelf being filled: its top, its height and how far it is used.
    let (mut top, mut shelf, mut left) = (0u32, 0u32, 0u32);
    let mut used = [0; 2];
    dirty.retain(|&(canvas, size)| {
        let [wide, tall] = taken(size);
        if left + wide > width {
            top += shelf;
            (shelf, left) = (0, 0);
        }
        // Shelves are as tall as their first canvas, whose own alignment is
        // the coarsest on it, so every top stays aligned.
        let step = 1 << (level_count(size) - 1);
        let y = top.next_multiple_of(step);
        let x = left.next_multiple_of(step);
        if x + wide > width || y + tall > MAX_SCRATCH {
            return true;
        }
        cells.push(WorldUiCell {
            canvas,
            rect: egui::Rect::from_min_size(
                egui::pos2(x as f32, y as f32),
                egui::vec2(size[0] as f32, size[1] as f32),
            ),
        });
        left = x + wide;
        shelf = shelf.max(y + tall - top);
        used = [used[0].max(x + size[0]), used[1].max(y + size[1])];
        false
    });
    (cells, used)
}

/// One view's camera, surfaces and the pictures they show.
#[derive(Default)]
pub(super) struct View {
    buffers: Option<(wgpu::Buffer, wgpu::BindGroup, wgpu::Buffer)>,
    pictures: Vec<Option<wgpu::BindGroup>>,
}

impl View {
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shared: &mut Shared,
        draws: &ViewDraws,
        camera: Camera,
        target: (wgpu::TextureFormat, u32),
    ) {
        shared.surface(device, target);
        let bytes = (draws.draws.len() * size_of::<Instance>()) as u64;
        if self
            .buffers
            .as_ref()
            .is_none_or(|(_, _, instances)| instances.size() < bytes)
        {
            let buffer = |label, size, usage| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size,
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
            let camera = buffer(
                "World canvas camera",
                size_of::<Camera>() as u64,
                wgpu::BufferUsages::UNIFORM,
            );
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("World canvas camera"),
                layout: &shared.camera_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                }],
            });
            let instances = buffer(
                "World canvas surfaces",
                bytes.next_power_of_two(),
                wgpu::BufferUsages::VERTEX,
            );
            self.buffers = Some((camera, bind, instances));
        }
        let (uniform, _, instances) = self.buffers.as_ref().expect("made above");
        queue.write_buffer(uniform, 0, bytemuck::bytes_of(&camera));
        let surfaces: Vec<_> = draws.draws.iter().map(|draw| draw.instance).collect();
        queue.write_buffer(instances, 0, bytemuck::cast_slice(&surfaces));
        let source = shared.sources.iter().find(|source| {
            std::ptr::addr_eq(source.painter.as_ptr(), Arc::as_ptr(&draws.painter.0))
        });
        self.pictures.clear();
        self.pictures.extend(
            (0..draws.draws.len())
                .map(|draw| Some(source?.pictures.get(draws.object(draw))?.bind.clone())),
        );
    }

    /// Draw one canvas. False when it has no picture: over the memory limit.
    pub(super) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        shared: &Shared,
        index: usize,
        lighting: &wgpu::BindGroup,
        target: (wgpu::TextureFormat, u32),
    ) -> bool {
        let Some((_, camera, instances)) = &self.buffers else {
            return false;
        };
        let Some(Some(picture)) = self.pictures.get(index) else {
            return false;
        };
        pass.set_pipeline(&shared.surfaces[&target]);
        pass.set_bind_group(0, camera, &[]);
        pass.set_bind_group(1, picture, &[]);
        pass.set_bind_group(2, lighting, &[]);
        pass.set_vertex_buffer(0, instances.slice(..));
        pass.draw(0..6, index as u32..index as u32 + 1);
        true
    }
}

const _: () = assert!(MAX_CANVAS_PIXELS <= MAX_SCRATCH);

fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

#[cfg(test)]
#[path = "world_ui_tests.rs"]
mod tests;
