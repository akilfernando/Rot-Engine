//! Screen-space reflections: polished surfaces mirror what the picture shows,
//! over the baked reflection of the sky and the Reflection Probes.
//!
//! It runs between the opaque draws and the blended ones, so glass, water,
//! particles and world UI are drawn over a finished mirror and are not seen
//! in one. In order: a pass of its own finds what each surface mirrors
//! ([`surfaces`]); the opaque picture is made smaller a few times, for rough
//! surfaces; one ray for each pixel, or each four, is followed over the
//! scene's depth; and the light found is added to the scene's own colour
//! while the baked light it covers is taken away.
//!
//! Every picture it reads is of the frame being drawn. A camera cut, another
//! size or a frame that was never shown cannot leave anything behind, and a
//! view with nothing to mirror makes no picture, buffer or pass.
use crate::post_lens::{sampler_entry, texture_entry, uniform_entry};
use crate::{profiler, HDR_COLOR};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec4};
use rot_scene::{ReflectionQuality, ScreenReflectionSettings};
use std::collections::BTreeMap;

pub(super) mod surfaces;

/// How often the opaque picture is halved for rough surfaces.
const LEVELS: u32 = 5;

/// The pixels one ray stands for each way, and its steps.
fn detail(quality: ReflectionQuality) -> [u32; 2] {
    match quality {
        ReflectionQuality::Low => [2, 32],
        ReflectionQuality::Medium => [2, 64],
        ReflectionQuality::High => [1, 96],
    }
}

/// `Mirror` in `screen_reflections.wgsl`.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Packet {
    view: [f32; 16],
    projection: [f32; 16],
    inverse_projection: [f32; 16],
    size: [f32; 4],
    look: [f32; 4],
    counts: [u32; 4],
}

impl Packet {
    fn new(
        look: ScreenReflectionSettings,
        quality: ReflectionQuality,
        view: Mat4,
        projection: Mat4,
        size: [u32; 2],
    ) -> Self {
        let inverse = projection.inverse();
        let near = inverse * Vec4::new(0.0, 0.0, 0.0, 1.0);
        let [scale, steps] = detail(quality);
        Self {
            view: view.to_cols_array(),
            projection: projection.to_cols_array(),
            inverse_projection: inverse.to_cols_array(),
            size: [size[0] as f32, size[1] as f32, -near.z / near.w, 0.0],
            look: [
                look.distance,
                look.thickness,
                look.roughness_limit,
                look.intensity,
            ],
            counts: [scale, steps, LEVELS, u32::from(projection.w_axis.w == 1.0)],
        }
    }
}

const SOFTEN_MARK: &str = "//#soften";

fn source(samples: u32) -> String {
    let own = include_str!("screen_reflections.wgsl");
    let (own, _) = own.split_once(SOFTEN_MARK).expect("the softening's mark");
    if samples > 1 {
        let single = "var scene_depth: texture_depth_2d;";
        assert!(own.contains(single), "the shader reads the depth");
        own.replacen(single, "var scene_depth: texture_depth_multisampled_2d;", 1)
    } else {
        own.to_owned()
    }
}

fn soften_source() -> &'static str {
    let own = include_str!("screen_reflections.wgsl");
    own.split_once(SOFTEN_MARK).expect("the softening's mark").1
}

/// The layouts and pipelines every view shares, made with the first view that
/// mirrors something.
#[derive(Default)]
pub(super) struct Shared {
    pub surfaces: surfaces::Shared,
    soften: Option<Soften>,
    /// For single-sample and multisampled scenes.
    draws: [Option<Draws>; 2],
}

struct Soften {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    smooth: wgpu::Sampler,
}

struct Draws {
    layout: wgpu::BindGroupLayout,
    shader: wgpu::ShaderModule,
    trace: wgpu::RenderPipeline,
    /// By the scene's sample count.
    join: BTreeMap<u32, wgpu::RenderPipeline>,
}

fn pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::BindGroupLayout,
    entry: &str,
    blend: Option<wgpu::BlendState>,
    samples: u32,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Screen Reflections"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Screen Reflections"),
        layout: Some(&layout),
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
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_COLOR,
                blend,
                // The scene's alpha marks the editor's selection.
                write_mask: if blend.is_some() {
                    wgpu::ColorWrites::COLOR
                } else {
                    wgpu::ColorWrites::ALL
                },
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

impl Shared {
    fn ready(&mut self, device: &wgpu::Device, samples: u32) {
        let module = |source: String| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Screen Reflections"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        if self.soften.is_none() {
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Screen Reflections softening"),
                entries: &[texture_entry(0, true), sampler_entry(1)],
            });
            let shader = module(soften_source().to_owned());
            self.soften = Some(Soften {
                pipeline: pipeline(device, &shader, &layout, "soften", None, 1),
                layout,
                smooth: device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("Screen Reflections"),
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    mipmap_filter: wgpu::MipmapFilterMode::Linear,
                    ..Default::default()
                }),
            });
        }
        let many = samples > 1;
        let draws = self.draws[usize::from(many)].get_or_insert_with(|| {
            let read = |binding, sample_type, multisampled| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled,
                },
                count: None,
            };
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Screen Reflections"),
                entries: &[
                    uniform_entry(0, size_of::<Packet>()),
                    read(1, wgpu::TextureSampleType::Uint, false),
                    read(2, wgpu::TextureSampleType::Depth, many),
                    texture_entry(3, true),
                    texture_entry(4, true),
                    sampler_entry(5),
                ],
            });
            let shader = module(source(samples));
            Draws {
                trace: pipeline(device, &shader, &layout, "trace", None, 1),
                layout,
                shader,
                join: BTreeMap::new(),
            }
        });
        draws.join.entry(samples).or_insert_with(|| {
            let add = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            };
            pipeline(
                device,
                &draws.shader,
                &draws.layout,
                "join",
                Some(wgpu::BlendState {
                    color: add,
                    alpha: add,
                }),
                samples,
            )
        });
    }
}

struct Targets {
    size: [u32; 2],
    scale: u32,
    surfaces: wgpu::TextureView,
    /// What each ray saw.
    rays: wgpu::TextureView,
    /// The opaque picture at a half of its size and less: all levels, then
    /// each.
    softer: wgpu::TextureView,
    levels: Vec<wgpu::TextureView>,
    uniform: wgpu::Buffer,
}

impl Targets {
    fn new(device: &wgpu::Device, size: [u32; 2], scale: u32) -> Self {
        let texture = |label, size: [u32; 2], format, mip_level_count| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let half = size.map(|edge| (edge / 2).max(1));
        // A small view has fewer halves.
        let levels = LEVELS.min(half[0].max(half[1]).ilog2() + 1);
        let softer = texture("Screen Reflections softer", half, HDR_COLOR, levels);
        let whole = |texture: wgpu::Texture| texture.create_view(&Default::default());
        Self {
            size,
            scale,
            surfaces: whole(texture(
                "Screen Reflections surfaces",
                size,
                surfaces::FORMAT,
                1,
            )),
            rays: whole(texture(
                "Screen Reflections rays",
                size.map(|edge| edge.div_ceil(scale).max(1)),
                HDR_COLOR,
                1,
            )),
            levels: (0..levels)
                .map(|level| {
                    softer.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: level,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect(),
            softer: whole(softer),
            uniform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Screen Reflections uniform"),
                size: size_of::<Packet>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        }
    }
}

/// One view's pictures: nothing until the view mirrors something, and nothing
/// again once it does not.
#[derive(Default)]
pub(super) struct View {
    targets: Option<Targets>,
    /// What the last frame mirrored with.
    chosen: Option<Chosen>,
}

/// What a frame's mirrors are drawn with, but for its camera.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Chosen {
    pub look: ScreenReflectionSettings,
    /// The scene's choice under the quality level's limit.
    pub quality: ReflectionQuality,
    /// The draw groups that mirror, by index.
    pub groups: Vec<usize>,
}

/// What a view mirrors with this frame.
pub(super) struct Request {
    pub chosen: Chosen,
    /// World to view, and view to clip with the draw's own offset.
    pub view: Mat4,
    pub projection: Mat4,
    pub size: [u32; 2],
    pub samples: u32,
}

impl View {
    pub fn release(&mut self) {
        *self = Self::default();
    }

    /// Whether this frame mirrors otherwise than the last did, so that what
    /// was averaged over frames must begin again.
    pub fn differs(&self, chosen: Option<&Chosen>) -> bool {
        self.chosen.as_ref() != chosen.filter(|chosen| !chosen.groups.is_empty())
    }

    /// The size of this view's pictures and of its rays, while it has them.
    #[cfg(test)]
    pub fn allocated(&self) -> Option<([u32; 2], u32)> {
        self.targets
            .as_ref()
            .map(|targets| (targets.size, targets.scale))
    }

    /// Make ready what [`Self::run`] draws with. False, and nothing kept,
    /// when no surface in view would mirror anything.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shared: &mut Shared,
        request: Request,
    ) -> bool {
        let mut packet = Packet::new(
            request.chosen.look,
            request.chosen.quality,
            request.view,
            request.projection,
            request.size,
        );
        if request.chosen.groups.is_empty() || !request.projection.inverse().is_finite() {
            self.release();
            return false;
        }
        shared.ready(device, request.samples);
        let scale = packet.counts[0];
        if self
            .targets
            .as_ref()
            .is_none_or(|had| (had.size, had.scale) != (request.size, scale))
        {
            self.targets = Some(Targets::new(device, request.size, scale));
        }
        let targets = self.targets.as_ref().expect("made above");
        packet.counts[2] = targets.levels.len() as u32;
        queue.write_buffer(&targets.uniform, 0, bytemuck::bytes_of(&packet));
        self.chosen = Some(request.chosen);
        true
    }

    /// What [`surfaces::Shared::record`] draws, and where.
    pub fn surfaces(&self) -> Option<(&[usize], &wgpu::TextureView)> {
        Some((
            &self.chosen.as_ref()?.groups,
            &self.targets.as_ref()?.surfaces,
        ))
    }

    /// What each ray saw, for the Frame Debugger.
    pub fn rays(&self) -> Option<(&wgpu::TextureView, [u32; 2])> {
        let targets = self.targets.as_ref()?;
        Some((
            &targets.rays,
            targets.size.map(|edge| edge.div_ceil(targets.scale)),
        ))
    }

    /// After the surfaces: soften the opaque picture, follow the rays and put
    /// what they saw into the scene's colour.
    pub fn run(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        shared: &Shared,
        scene: Scene<'_>,
        timer: &mut profiler::PassTimer<'_>,
    ) {
        let targets = self.targets.as_ref().expect("prepared for this frame");
        let soften = shared.soften.as_ref().expect("ready for this frame");
        let draws = shared.draws[usize::from(scene.samples > 1)]
            .as_ref()
            .expect("ready for this frame");
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let texture = |binding, view| entry(binding, wgpu::BindingResource::TextureView(view));
        let smooth = |binding| entry(binding, wgpu::BindingResource::Sampler(&soften.smooth));
        let mut draw = |view, pipeline: &wgpu::RenderPipeline, bind: &wgpu::BindGroup, load| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Screen Reflections"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: timer.render(profiler::GpuPass::Reflections),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        let mut larger = scene.picture;
        for level in &targets.levels {
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Screen Reflections softening"),
                layout: &soften.layout,
                entries: &[texture(0, larger), smooth(1)],
            });
            draw(level, &soften.pipeline, &bind, clear);
            larger = level;
        }
        let bind = |picture| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Screen Reflections"),
                layout: &draws.layout,
                entries: &[
                    entry(0, targets.uniform.as_entire_binding()),
                    texture(1, &targets.surfaces),
                    texture(2, scene.depth),
                    texture(3, picture),
                    texture(4, &targets.softer),
                    smooth(5),
                ],
            })
        };
        draw(&targets.rays, &draws.trace, &bind(scene.picture), clear);
        draw(
            scene.color,
            &draws.join[&scene.samples],
            &bind(&targets.rays),
            wgpu::LoadOp::Load,
        );
    }
}

/// The opaque scene of a frame.
#[derive(Clone, Copy)]
pub(super) struct Scene<'a> {
    pub samples: u32,
    /// What the scene pass draws into, with its samples.
    pub color: &'a wgpu::TextureView,
    /// The same resolved to one sample.
    pub picture: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
}

#[cfg(test)]
mod input_bench;
#[cfg(test)]
mod probe;
#[cfg(test)]
mod reference;
#[cfg(test)]
mod tests;
