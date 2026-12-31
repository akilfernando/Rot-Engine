//! Depth of field, motion blur and auto exposure, run in that order on the
//! resolved HDR scene colour before bloom and the composite. Each records
//! nothing while off.
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use std::time::{Duration, Instant};

const HALF_FORMAT: wgpu::TextureFormat = super::HDR_COLOR;
const EXPOSURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const EXPOSURE_STATE_BYTES: u64 = 16 + 256 * size_of::<f32>() as u64;
/// The longest frame step adaptation takes, so a view that was idle does not
/// jump on its next frame.
const MAX_STEP_SECONDS: f32 = 0.1;

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct DofUniform {
    inv_projection: [f32; 16],
    focus: [f32; 4],
    sizes: [f32; 4],
}

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct ExposureUniform {
    params: [f32; 4],
}

#[derive(Clone)]
pub(super) struct LensShared {
    neutral_exposure: wgpu::TextureView,
    dof_layout: wgpu::BindGroupLayout,
    depth_1x_layout: wgpu::BindGroupLayout,
    depth_msaa_layout: wgpu::BindGroupLayout,
    prefilter_1x: wgpu::RenderPipeline,
    prefilter_msaa: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    combine_1x: wgpu::RenderPipeline,
    combine_msaa: wgpu::RenderPipeline,
    exposure_layout: wgpu::BindGroupLayout,
    exposure: wgpu::ComputePipeline,
    motion: super::post_motion::MotionShared,
}

struct DofTargets {
    size: [u32; 2],
    prefilter: wgpu::TextureView,
    far: wgpu::TextureView,
    near: wgpu::TextureView,
    output: wgpu::TextureView,
}

struct DofBinds {
    key: (usize, usize, u32, [u32; 2]),
    blur: wgpu::BindGroup,
    layers: wgpu::BindGroup,
    depth: wgpu::BindGroup,
}

struct ExposureState {
    texture: wgpu::TextureView,
    state: wgpu::Buffer,
    bind: Option<(usize, wgpu::BindGroup)>,
    last_frame: Option<Instant>,
    adapted: bool,
}

pub(super) struct Lens {
    sampler: wgpu::Sampler,
    dof_uniform: wgpu::Buffer,
    dof_targets: Option<DofTargets>,
    dof_binds: Option<DofBinds>,
    exposure_uniform: wgpu::Buffer,
    exposure: Option<ExposureState>,
    motion: super::post_motion::Motion,
    settle: Settle,
    /// Probes step adaptation by a fixed time instead of the wall clock.
    #[cfg(test)]
    pub(super) fixed_step: Option<f32>,
}

/// How long auto exposure keeps the view drawing. Without reading the result
/// back, it draws for as long as the widest adaptation the settings allow
/// could take after a change.
#[derive(Default)]
struct Settle {
    until: Option<Instant>,
    last_inputs: Option<([f32; 16], u64)>,
}

impl Settle {
    /// Whether to ask for another frame. A change of camera, of what is drawn
    /// or of the exposure settings restarts the window; a redraw for anything
    /// else, pointer movement included, neither restarts nor extends it.
    fn frame(
        &mut self,
        signature: [f32; 16],
        content: u64,
        changed: bool,
        now: Instant,
        travel: Duration,
    ) -> bool {
        let inputs = Some((signature, content));
        if changed || self.last_inputs != inputs {
            self.until = Some(now + travel);
        }
        self.last_inputs = inputs;
        self.until.is_some_and(|until| now < until)
    }
}

/// The exposure settings folded into a frame's content key.
fn with_settings(content: u64, settings: &rot_scene::AutoExposureSettings) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    content.hash(&mut hasher);
    [settings.min_stops, settings.max_stops, settings.speed]
        .map(f32::to_bits)
        .hash(&mut hasher);
    hasher.finish()
}

/// What this frame's lens passes changed.
pub(super) struct LensFrame {
    /// Whether the view must draw again to keep adapting.
    pub repaint: bool,
    /// Whether bloom and the composite must bind different images.
    pub rebind: bool,
}

/// Everything the lens passes read from one frame.
pub(super) struct LensInput<'a> {
    pub size: [u32; 2],
    pub samples: u32,
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    pub projection: Mat4,
    pub depth_of_field: Option<rot_scene::DepthOfFieldSettings>,
    /// Motion blur with this frame's place in game time; None while off.
    pub motion_blur: Option<(
        rot_scene::post_effects::MotionBlurSettings,
        super::post_motion::Frame,
    )>,
    /// The vectors of draws that moved, for motion blur.
    pub velocity: super::post_velocity::Vectors<'a>,
    pub auto_exposure: Option<rot_scene::AutoExposureSettings>,
    /// Changes when what the camera sees may have changed.
    pub scene_signature: [f32; 16],
    /// Changes when what is drawn changes: materials, meshes and textures.
    pub scene_content: u64,
    pub scene_changed: bool,
}

pub(super) fn fullscreen(
    device: &wgpu::Device,
    label: &str,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    entry: &str,
    targets: usize,
) -> wgpu::RenderPipeline {
    let target = Some(wgpu::ColorTargetState {
        format: HALF_FORMAT,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    });
    let targets = vec![target; targets];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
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
            targets: &targets,
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

pub(super) fn texture_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub(super) fn uniform_entry(binding: u32, bytes: usize) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(bytes as u64),
        },
        count: None,
    }
}

pub(super) fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

impl LensShared {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let neutral_exposure = Self::neutral_exposure(device, queue);
        let dof_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post depth of field layout"),
            entries: &[
                uniform_entry(0, size_of::<DofUniform>()),
                texture_entry(1, true),
                sampler_entry(2),
                texture_entry(3, true),
                texture_entry(4, true),
            ],
        });
        let depth_layout = |multisampled| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("post depth of field depth layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled,
                    },
                    count: None,
                }],
            })
        };
        let depth_1x_layout = depth_layout(false);
        let depth_msaa_layout = depth_layout(true);
        let source = include_str!("post_dof.wgsl");
        let shader_1x = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post depth of field 1x shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let shader_msaa = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post depth of field msaa shader"),
            source: wgpu::ShaderSource::Wgsl(
                source
                    .replace("texture_depth_2d", "texture_depth_multisampled_2d")
                    .into(),
            ),
        });
        let layout = |depth: Option<&wgpu::BindGroupLayout>| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("post depth of field pipeline layout"),
                bind_group_layouts: &[Some(&dof_layout), depth],
                immediate_size: 0,
            })
        };
        let layout_1x = layout(Some(&depth_1x_layout));
        let layout_msaa = layout(Some(&depth_msaa_layout));
        let layout_blur = layout(None);
        let exposure_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post auto exposure layout"),
            entries: &[
                uniform_entry(0, size_of::<ExposureUniform>()),
                texture_entry(1, true),
                sampler_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(EXPOSURE_STATE_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: EXPOSURE_FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let exposure_shader =
            device.create_shader_module(wgpu::include_wgsl!("post_exposure.wgsl"));
        let exposure = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("post auto exposure"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("post auto exposure pipeline layout"),
                    bind_group_layouts: &[Some(&exposure_layout)],
                    immediate_size: 0,
                }),
            ),
            module: &exposure_shader,
            entry_point: Some("meter"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            neutral_exposure,
            prefilter_1x: fullscreen(
                device,
                "post depth of field prefilter",
                &shader_1x,
                &layout_1x,
                "fs_prefilter",
                1,
            ),
            prefilter_msaa: fullscreen(
                device,
                "post depth of field prefilter msaa",
                &shader_msaa,
                &layout_msaa,
                "fs_prefilter",
                1,
            ),
            blur: fullscreen(
                device,
                "post depth of field blur",
                &shader_1x,
                &layout_blur,
                "fs_blur",
                2,
            ),
            combine_1x: fullscreen(
                device,
                "post depth of field combine",
                &shader_1x,
                &layout_1x,
                "fs_combine",
                1,
            ),
            combine_msaa: fullscreen(
                device,
                "post depth of field combine msaa",
                &shader_msaa,
                &layout_msaa,
                "fs_combine",
                1,
            ),
            dof_layout,
            depth_1x_layout,
            depth_msaa_layout,
            exposure_layout,
            exposure,
            motion: super::post_motion::MotionShared::new(device),
        }
    }

    /// A 1 x 1 exposure of 0 stops, bound while Auto Exposure is off.
    fn neutral_exposure(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        use wgpu::util::DeviceExt;
        device
            .create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("neutral 1x1 exposure"),
                    size: wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: EXPOSURE_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &0.0_f32.to_ne_bytes(),
            )
            .create_view(&Default::default())
    }
}

impl Lens {
    pub fn new(device: &wgpu::Device, sampler: wgpu::Sampler) -> Self {
        let buffer = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            sampler,
            dof_uniform: buffer(
                "post depth of field uniform",
                size_of::<DofUniform>() as u64,
            ),
            dof_targets: None,
            dof_binds: None,
            exposure_uniform: buffer(
                "post auto exposure uniform",
                size_of::<ExposureUniform>() as u64,
            ),
            exposure: None,
            motion: Default::default(),
            settle: Settle::default(),
            #[cfg(test)]
            fixed_step: None,
        }
    }

    pub fn invalidate_views(&mut self) {
        self.dof_binds = None;
        self.motion.invalidate_views();
        if let Some(exposure) = &mut self.exposure {
            exposure.bind = None;
        }
    }

    /// The blurred scene colour, while depth of field or motion blur runs.
    pub fn color(&self) -> Option<&wgpu::TextureView> {
        self.motion
            .output()
            .or(self.dof_targets.as_ref().map(|t| &t.output))
    }

    #[cfg(test)]
    pub fn motion_allocated(&self) -> bool {
        self.motion.allocated()
    }

    /// Until when auto exposure keeps the view drawing.
    #[cfg(test)]
    pub(super) fn adapts_until(&self) -> Option<Instant> {
        self.settle.until
    }

    /// The adapted exposure the composite adds, 0 stops while off.
    pub fn exposure<'a>(&'a self, shared: &'a LensShared) -> &'a wgpu::TextureView {
        self.exposure
            .as_ref()
            .map_or(&shared.neutral_exposure, |e| &e.texture)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        shared: &LensShared,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: LensInput<'_>,
        mut debugger: Option<&mut crate::frame_debugger::Builder>,
        timer: &mut crate::profiler::PassTimer<'_>,
    ) -> LensFrame {
        use crate::frame_debugger::{Event, Kind, Pass, Preview};
        use crate::profiler::GpuPass;
        let mut rebind = false;
        let half = [(input.size[0] / 2).max(1), (input.size[1] / 2).max(1)];

        // --- Depth of field ---
        let dof = input
            .depth_of_field
            .filter(|dof| dof.enabled && dof.blur > 0.0);
        if let Some(dof) = dof {
            if self
                .dof_targets
                .as_ref()
                .is_none_or(|t| t.size != input.size)
            {
                let make = |label, size: [u32; 2]| {
                    device
                        .create_texture(&wgpu::TextureDescriptor {
                            label: Some(label),
                            size: wgpu::Extent3d {
                                width: size[0],
                                height: size[1],
                                depth_or_array_layers: 1,
                            },
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: HALF_FORMAT,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                                | wgpu::TextureUsages::TEXTURE_BINDING,
                            view_formats: &[],
                        })
                        .create_view(&Default::default())
                };
                self.dof_targets = Some(DofTargets {
                    size: input.size,
                    prefilter: make("post depth of field prefilter", half),
                    far: make("post depth of field far layer", half),
                    near: make("post depth of field near layer", half),
                    output: make("post depth of field output", input.size),
                });
                self.dof_binds = None;
                rebind = true;
            }
            let targets = self.dof_targets.as_ref().expect("allocated");
            let key = (
                input.color as *const wgpu::TextureView as usize,
                input.depth as *const wgpu::TextureView as usize,
                input.samples,
                input.size,
            );
            if self.dof_binds.as_ref().is_none_or(|b| b.key != key) {
                let group = |a: &wgpu::TextureView, b: &wgpu::TextureView| {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("post depth of field bind"),
                        layout: &shared.dof_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: self.dof_uniform.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(input.color),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Sampler(&self.sampler),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::TextureView(a),
                            },
                            wgpu::BindGroupEntry {
                                binding: 4,
                                resource: wgpu::BindingResource::TextureView(b),
                            },
                        ],
                    })
                };
                let depth = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("post depth of field depth bind"),
                    layout: if input.samples > 1 {
                        &shared.depth_msaa_layout
                    } else {
                        &shared.depth_1x_layout
                    },
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(input.depth),
                    }],
                });
                self.dof_binds = Some(DofBinds {
                    key,
                    blur: group(&targets.prefilter, &targets.prefilter),
                    layers: group(&targets.far, &targets.near),
                    depth,
                });
            }
            let half_range = dof.focus_range * 0.5;
            let uniform = DofUniform {
                inv_projection: input.projection.inverse().to_cols_array(),
                focus: [
                    (dof.focus_distance - half_range).max(0.0),
                    dof.focus_distance + half_range,
                    dof.blur * 0.015 * input.size[1] as f32,
                    0.0,
                ],
                sizes: [
                    1.0 / input.size[0] as f32,
                    1.0 / input.size[1] as f32,
                    1.0 / half[0] as f32,
                    1.0 / half[1] as f32,
                ],
            };
            queue.write_buffer(&self.dof_uniform, 0, bytemuck::bytes_of(&uniform));
            let binds = self.dof_binds.as_ref().expect("created");
            let multisampled = input.samples > 1;
            let attachment = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            for (label, pass, attachments, size) in [
                (
                    "post depth of field prefilter pass",
                    Pass::DofPrefilter,
                    vec![attachment(&targets.prefilter)],
                    half,
                ),
                (
                    "post depth of field blur pass",
                    Pass::DofBlur,
                    vec![attachment(&targets.far), attachment(&targets.near)],
                    half,
                ),
                (
                    "post depth of field combine pass",
                    Pass::DofComposite,
                    vec![attachment(&targets.output)],
                    input.size,
                ),
            ] {
                let mut render = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &attachments,
                    timestamp_writes: timer.render(GpuPass::DepthOfField),
                    ..Default::default()
                });
                match pass {
                    Pass::DofPrefilter => {
                        render.set_pipeline(if multisampled {
                            &shared.prefilter_msaa
                        } else {
                            &shared.prefilter_1x
                        });
                        render.set_bind_group(0, &binds.layers, &[]);
                        render.set_bind_group(1, &binds.depth, &[]);
                    }
                    Pass::DofBlur => {
                        render.set_pipeline(&shared.blur);
                        render.set_bind_group(0, &binds.blur, &[]);
                    }
                    _ => {
                        render.set_pipeline(if multisampled {
                            &shared.combine_msaa
                        } else {
                            &shared.combine_1x
                        });
                        render.set_bind_group(0, &binds.layers, &[]);
                        render.set_bind_group(1, &binds.depth, &[]);
                    }
                }
                render.draw(0..3, 0..1);
                drop(render);
                if let Some(debugger) = debugger.as_deref_mut() {
                    let view = match pass {
                        Pass::DofPrefilter => &targets.prefilter,
                        Pass::DofBlur => &targets.far,
                        _ => &targets.output,
                    };
                    debugger.fullscreen(device, encoder, pass, size, view, Preview::Color);
                }
            }
        } else if self.dof_targets.take().is_some() {
            self.dof_binds = None;
            rebind = true;
        }
        // --- Motion blur, on the image after depth of field ---
        let dof_output = self.dof_targets.as_ref().map(|t| &t.output);
        let motion = input
            .motion_blur
            .map(|(settings, frame)| super::post_motion::MotionInput {
                size: input.size,
                samples: input.samples,
                color: dof_output.unwrap_or(input.color),
                depth: input.depth,
                projection: input.projection,
                view_projection: Mat4::from_cols_array(&input.scene_signature),
                settings,
                frame,
                velocity: input.velocity,
            });
        if self.motion.run(
            &shared.motion,
            &self.sampler,
            device,
            queue,
            encoder,
            motion,
            debugger.as_deref_mut(),
            timer,
        ) {
            if let Some(exposure) = &mut self.exposure {
                exposure.bind = None;
            }
            rebind = true;
        }
        // --- Auto exposure ---
        let mut repaint = false;
        if let Some(settings) = input.auto_exposure.filter(|a| a.enabled) {
            let now = rot_scene::presentation_clock::now();
            if self.exposure.is_none() {
                let texture = device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("post auto exposure 1x1"),
                        size: wgpu::Extent3d {
                            width: 1,
                            height: 1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: EXPOSURE_FORMAT,
                        usage: wgpu::TextureUsages::STORAGE_BINDING
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&Default::default());
                let state = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("post auto exposure state"),
                    size: EXPOSURE_STATE_BYTES,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                });
                self.exposure = Some(ExposureState {
                    texture,
                    state,
                    bind: None,
                    last_frame: None,
                    adapted: false,
                });
                rebind = true;
            }
            let exposure = self.exposure.as_mut().expect("allocated");
            let source = self
                .motion
                .output()
                .or(self.dof_targets.as_ref().map(|t| &t.output))
                .unwrap_or(input.color);
            let source_key = source as *const wgpu::TextureView as usize;
            if exposure
                .bind
                .as_ref()
                .is_none_or(|(key, _)| *key != source_key)
            {
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("post auto exposure bind"),
                    layout: &shared.exposure_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.exposure_uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(source),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: exposure.state.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::TextureView(&exposure.texture),
                        },
                    ],
                });
                exposure.bind = Some((source_key, bind));
            }
            // A held clock steps by the picture's own time, however long.
            let most = if rot_scene::presentation_clock::is_held() {
                f32::INFINITY
            } else {
                MAX_STEP_SECONDS
            };
            let seconds = exposure.last_frame.map_or(0.0, |last| {
                now.saturating_duration_since(last).as_secs_f32().min(most)
            });
            #[cfg(test)]
            let seconds = self.fixed_step.unwrap_or(seconds);
            exposure.last_frame = Some(now);
            let uniform = ExposureUniform {
                params: [
                    settings.min_stops,
                    settings.max_stops,
                    settings.speed * seconds,
                    f32::from(u8::from(!exposure.adapted)),
                ],
            };
            exposure.adapted = true;
            queue.write_buffer(&self.exposure_uniform, 0, bytemuck::bytes_of(&uniform));
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("post auto exposure pass"),
                    timestamp_writes: timer.compute(GpuPass::Exposure),
                });
                pass.set_pipeline(&shared.exposure);
                pass.set_bind_group(0, &exposure.bind.as_ref().expect("created").1, &[]);
                // One workgroup owns the scratch in this view's exposure state.
                pass.dispatch_workgroups(1, 1, 1);
            }
            if let Some(debugger) = debugger {
                let mut event = Event::new(Pass::Exposure, Kind::Dispatch, [1, 1]);
                event.dispatch = Some([1, 1, 1]);
                debugger.event(event);
            }
            let travel = (settings.max_stops - settings.min_stops) / settings.speed;
            repaint = self.settle.frame(
                input.scene_signature,
                with_settings(input.scene_content, &settings),
                input.scene_changed,
                now,
                Duration::from_secs_f32(travel + 2.0 * MAX_STEP_SECONDS),
            );
        } else if self.exposure.take().is_some() {
            self.settle = Settle::default();
            rebind = true;
        }

        LensFrame { repaint, rebind }
    }
}

#[cfg(test)]
mod tests {
    use super::{with_settings, Settle, EXPOSURE_STATE_BYTES};
    use std::time::{Duration, Instant};
    use wgpu::naga::{self, AddressSpace, StorageAccess, TypeInner};

    #[test]
    fn exposure_meter_matches_storage_layout_without_workgroup_arrays() {
        let source = include_str!("post_exposure.wgsl");
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("exposure WGSL validates");

        let state = module
            .global_variables
            .iter()
            .map(|(_, global)| global)
            .find(|global| {
                global
                    .binding
                    .as_ref()
                    .is_some_and(|binding| binding.group == 0 && binding.binding == 3)
            })
            .expect("exposure state at group 0, binding 3");
        assert_eq!(
            state.space,
            AddressSpace::Storage {
                access: StorageAccess::LOAD | StorageAccess::STORE,
            },
        );
        let mut layouts = naga::proc::Layouter::default();
        layouts
            .update(module.to_ctx())
            .expect("exposure type layout");
        assert_eq!(u64::from(layouts[state.ty].size), EXPOSURE_STATE_BYTES);

        // Naga's Vulkan backend decorates arrays with ArrayStride, which is
        // invalid for ordinary Workgroup storage (VUID-StandaloneSpirv-None-10684).
        assert!(
            module.global_variables.iter().all(|(_, global)| {
                global.space != AddressSpace::WorkGroup
                    || !matches!(module.types[global.ty].inner, TypeInner::Array { .. })
            }),
            "the exposure reduction must not use a workgroup array"
        );
    }

    #[test]
    fn a_change_after_auto_exposure_settles_restarts_adaptation() {
        let travel = Duration::from_secs(4);
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let camera = [1.0; 16];
        let (scene, edited) = (7, 8);
        let mut settle = Settle::default();
        assert!(
            settle.frame(camera, scene, false, at(0), travel),
            "the first frame"
        );
        assert!(
            settle.frame(camera, scene, false, at(2), travel),
            "still adapting"
        );
        assert!(
            !settle.frame(camera, scene, false, at(5), travel),
            "settled"
        );
        // A material edit alone: same camera, nothing uploaded, but what is
        // drawn changed. Adaptation resumes.
        assert!(settle.frame(camera, edited, false, at(30), travel));
        assert!(settle.frame(camera, edited, false, at(33), travel));
        assert!(
            !settle.frame(camera, edited, false, at(35), travel),
            "settles again"
        );
        // So does a camera move.
        assert!(settle.frame([2.0; 16], edited, false, at(36), travel));
        assert!(!settle.frame([2.0; 16], edited, false, at(41), travel));
        // A detected change restarts the window inside it, too.
        assert!(settle.frame(camera, edited, true, at(50), travel));
        assert!(settle.frame(camera, edited, true, at(53), travel));
        assert!(settle.frame(camera, edited, false, at(56), travel));
        assert!(!settle.frame(camera, edited, false, at(58), travel));
    }

    #[test]
    fn new_exposure_settings_restart_adaptation() {
        let settings = rot_scene::AutoExposureSettings::default();
        let slower = rot_scene::AutoExposureSettings {
            speed: settings.speed / 2.0,
            ..settings
        };
        assert_ne!(with_settings(7, &settings), with_settings(7, &slower));
        assert_eq!(with_settings(7, &settings), with_settings(7, &settings));
    }

    /// Pointer movement over a settled Game view: forty redraws with the
    /// same camera, scene and settings ask for no repaint.
    #[test]
    fn a_settled_view_redrawn_for_pointer_movement_asks_for_no_repaints() {
        let travel = Duration::from_secs(4);
        let start = Instant::now();
        let at = |millis: u64| start + Duration::from_millis(millis);
        let camera = [1.0; 16];
        let mut settle = Settle::default();
        let mut requests = 0;
        let mut time = 0;
        while settle.frame(camera, 7, false, at(time), travel) {
            requests += 1;
            time += 16;
        }
        assert_eq!(requests, 250, "adapts for its window, one frame per 16 ms");
        let mut pointer_requests = 0;
        for redraw in 0..40 {
            if settle.frame(camera, 7, false, at(10_000 + 50 * redraw), travel) {
                pointer_requests += 1;
            }
        }
        assert_eq!(pointer_requests, 0, "pointer redraws restarted adaptation");
    }
}

#[cfg(test)]
mod gpu_probe {
    use crate::{
        allocate_viewport, particle_probe::Harness, render_viewport_draw_frame, FrameReceipt,
        NavigationOptions, ViewKey,
    };
    use eframe::egui;
    use rot_scene::component_scene::{CameraClip, TransformCameraPose, TransformProjection};
    use rot_scene::{
        AutoExposureSettings, DepthOfFieldSettings, DisplayProfile, PostProcess, Scene,
        SceneDrawFrame,
    };
    use std::collections::BTreeMap;

    /// An editor's Scene view draws without depth of field or auto exposure,
    /// grid included; the Game view beside it keeps both.
    #[test]
    #[ignore = "requires a Vulkan adapter for viewport readback"]
    fn scene_view_lens_effects_gpu_probe() {
        let harness = Harness::new([256, 96], 1);
        let render = |lens: bool| {
            let mut scene = Scene::demo();
            scene.display = DisplayProfile::surface_hdr();
            scene.post_process = Some(PostProcess {
                depth_of_field: DepthOfFieldSettings {
                    enabled: lens,
                    focus_distance: 0.5,
                    focus_range: 0.1,
                    blur: 1.0,
                },
                auto_exposure: AutoExposureSettings {
                    enabled: lens,
                    min_stops: -4.0,
                    max_stops: 4.0,
                    speed: 2.0,
                },
                ..Default::default()
            });
            let frame = SceneDrawFrame::new(scene, None);
            let mut receipts = [FrameReceipt::default(), FrameReceipt::default()];
            let pixels = harness.composite(true, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    for (index, view_key) in [ViewKey::Scene, ViewKey::Game].into_iter().enumerate()
                    {
                        let scene_view = view_key == ViewKey::Scene;
                        let mut navigation = NavigationOptions {
                            view_key,
                            show_controls: false,
                            show_editor_grid: scene_view,
                            lens_effects: !scene_view,
                            player_view: !scene_view,
                            ..Default::default()
                        };
                        let bounds = egui::Rect::from_min_size(
                            egui::pos2((index * 128) as f32, 0.),
                            egui::vec2(128., 96.),
                        );
                        let mut view =
                            ui.new_child(egui::UiBuilder::new().id_salt(index).max_rect(bounds));
                        view.set_clip_rect(bounds);
                        let mut surface =
                            allocate_viewport(&mut view, frame.scene(), &[], &mut navigation);
                        if !scene_view {
                            surface.set_transform_camera(Some(TransformCameraPose {
                                eye: [0., 0.5, 6.],
                                forward: [0., 0., -1.],
                                up: [0., 1., 0.],
                                projection: TransformProjection::Perspective {
                                    vertical_fov_degrees: 45.,
                                },
                                aspect_ratio: None,
                                clip: None,
                            }));
                        }
                        receipts[index] = render_viewport_draw_frame(
                            &mut view,
                            &frame,
                            &[],
                            &BTreeMap::new(),
                            &BTreeMap::new(),
                            &mut navigation,
                            surface,
                        )
                        .receipt;
                    }
                });
            });
            assert!(receipts.iter().all(FrameReceipt::is_fresh_painted));
            pixels
        };
        let off = render(false);
        let on = render(true);
        let half = |image: &[u8], game: bool| -> Vec<u8> {
            image
                .as_chunks::<1024>()
                .0
                .iter()
                .flat_map(|row| if game { &row[512..] } else { &row[..512] })
                .copied()
                .collect()
        };
        assert!(
            half(&off, false).iter().any(|&v| v > 0),
            "the Scene view drew something"
        );
        assert!(
            half(&off, false) == half(&on, false),
            "the Scene view ignores depth of field and auto exposure"
        );
        let changed = half(&off, true)
            .iter()
            .zip(half(&on, true))
            .filter(|(a, b)| **a != *b)
            .count();
        assert!(changed > 100, "the Game view keeps both: {changed} bytes");
    }

    /// P5B-129: a Game view through an orthographic camera draws with depth
    /// of field and auto exposure: each frame is painted fresh, with no
    /// renderer error, and the lens effects change the image.
    #[test]
    #[ignore = "requires a Vulkan adapter for viewport readback"]
    fn orthographic_game_view_lens_effects_gpu_probe() {
        let harness = Harness::new([128, 96], 1);
        let render = |lens: bool| {
            let mut scene = Scene::demo();
            scene.display = DisplayProfile::surface_hdr();
            scene.post_process = Some(PostProcess {
                depth_of_field: DepthOfFieldSettings {
                    enabled: lens,
                    focus_distance: 0.5,
                    focus_range: 0.1,
                    blur: 1.0,
                },
                auto_exposure: AutoExposureSettings {
                    enabled: lens,
                    min_stops: -4.0,
                    max_stops: 4.0,
                    speed: 2.0,
                },
                ..Default::default()
            });
            let frame = SceneDrawFrame::new(scene, None);
            let mut receipt = FrameReceipt::default();
            let pixels = harness.composite(true, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    let mut navigation = NavigationOptions {
                        view_key: ViewKey::Game,
                        show_controls: false,
                        show_editor_grid: false,
                        lens_effects: true,
                        player_view: true,
                        ..Default::default()
                    };
                    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(128., 96.));
                    let mut view = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
                    view.set_clip_rect(bounds);
                    let mut surface =
                        allocate_viewport(&mut view, frame.scene(), &[], &mut navigation);
                    surface.set_transform_camera(Some(TransformCameraPose {
                        eye: [0., 0.5, 6.],
                        forward: [0., 0., -1.],
                        up: [0., 1., 0.],
                        projection: TransformProjection::Orthographic { vertical_size: 4. },
                        aspect_ratio: None,
                        clip: Some(CameraClip {
                            near: 0.1,
                            far: Some(100.),
                        }),
                    }));
                    receipt = render_viewport_draw_frame(
                        &mut view,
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
            assert!(receipt.is_fresh_painted(), "lens {lens}: {receipt:?}");
            pixels
        };
        let off = render(false);
        let on = render(true);
        assert!(off.iter().any(|&v| v > 0), "the orthographic view drew");
        let changed = off.iter().zip(&on).filter(|(a, b)| a != b).count();
        assert!(changed > 100, "the lens effects apply: {changed} bytes");
    }
}
