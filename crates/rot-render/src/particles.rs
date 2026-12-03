//! Shared instanced billboard drawing for runtime and Scene preview.
use super::material_gpu::{BindingKey, MaterialGpu, MaterialTextureInputs};
use glam::{Mat4, Vec3};
use rot_scene::particles::{ParticleBlend, ParticleFrame};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::{Arc, Weak},
};

#[derive(Clone, Copy)]
pub(super) enum TransparentDraw {
    Mesh(usize),
    Particles(usize),
}

pub(super) struct Draw {
    pub depth: f32,
    pub range: Range<u32>,
    blend: ParticleBlend,
    key: BindingKey,
    texture: Option<Arc<rot_assets::Texture>>,
}

pub(super) fn draws(
    frame: Option<&ParticleFrame>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    excluded_objects: &[String],
    depth: impl Fn(Vec3) -> f32,
) -> Vec<Draw> {
    let Some(frame) = frame else {
        return Vec::new();
    };
    let mut draws: Vec<_> = frame
        .systems
        .iter()
        .filter_map(|system| {
            if system
                .owner_id
                .as_deref()
                .is_some_and(|owner| excluded_objects.iter().any(|excluded| excluded == owner))
            {
                return None;
            }
            let end = system.start.checked_add(system.count)?;
            if system.count == 0 || end > frame.particles.len() {
                return None;
            }
            let range = u32::try_from(system.start).ok()?..u32::try_from(end).ok()?;
            let texture = system
                .texture
                .as_deref()
                .and_then(|id| textures.get(id))
                .filter(|texture| texture.role == rot_assets::TextureRole::BaseColor);
            let mut texture_key =
                texture.and_then(|_| system.texture.as_deref().map(str::to_owned));
            super::qualify_asset_id(&mut texture_key, texture);
            Some(Draw {
                depth: depth(Vec3::from_array(system.center)),
                range,
                blend: system.blend,
                key: BindingKey {
                    texture: texture_key,
                    sampling: 3, // Linear filtering and clamp addressing.
                    ..Default::default()
                },
                texture: texture.cloned(),
            })
        })
        .collect();
    // Stable ties preserve the order within the particle snapshot.
    draws.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    draws
}

impl Draw {
    pub(super) fn material_inputs(&self) -> (&BindingKey, MaterialTextureInputs<'_>) {
        (
            &self.key,
            MaterialTextureInputs {
                texture: self.texture.as_ref(),
                ..Default::default()
            },
        )
    }

    fn variant(&self) -> usize {
        usize::from(self.blend == ParticleBlend::Additive) * 2 + usize::from(self.texture.is_some())
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    position_size: [f32; 4],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Camera {
    view_projection: [f32; 16],
    eye_mode: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    view_z: [f32; 4],
}

impl Camera {
    pub(super) fn from_view(view: Mat4, view_projection: [f32; 16], eye_mode: [f32; 4]) -> Self {
        let inverse_view = view.inverse();
        Self {
            view_projection,
            eye_mode,
            right: inverse_view.x_axis.to_array(),
            up: inverse_view.y_axis.to_array(),
            view_z: [view.x_axis.z, view.y_axis.z, view.z_axis.z, view.w_axis.z],
        }
    }
}

pub(super) struct ParticleGpuShared {
    camera_layout: wgpu::BindGroupLayout,
    /// For single-sample and multisampled targets: the lighting group's
    /// scene depth binding differs.
    layouts: [wgpu::PipelineLayout; 2],
    shader: wgpu::ShaderModule,
    pipelines: HashMap<(wgpu::TextureFormat, u32, usize), wgpu::RenderPipeline>,
}

pub(super) struct ParticleGpu {
    camera: wgpu::Buffer,
    camera_bind: wgpu::BindGroup,
    instances: wgpu::Buffer,
    staging: Vec<Instance>,
    uploaded: Weak<ParticleFrame>,
}

impl ParticleGpuShared {
    pub(super) fn new(
        device: &wgpu::Device,
        material: &wgpu::BindGroupLayout,
        lighting: &[wgpu::BindGroupLayout; 2],
    ) -> Self {
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Particle billboard camera"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size_of::<Camera>() as u64),
                },
                count: None,
            }],
        });
        let layouts = lighting.each_ref().map(|lighting| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Particle billboard"),
                bind_group_layouts: &[Some(&camera_layout), Some(material), Some(lighting)],
                immediate_size: 0,
            })
        });
        Self {
            camera_layout,
            layouts,
            shader: device.create_shader_module(wgpu::include_wgsl!("particles.wgsl")),
            pipelines: HashMap::new(),
        }
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        draws: &[Draw],
        target: (wgpu::TextureFormat, u32),
    ) {
        let (format, samples) = target;
        for draw in draws {
            self.pipelines
                .entry((format, samples, draw.variant()))
                .or_insert_with(|| {
                    pipeline(
                        device,
                        &self.layouts[usize::from(samples > 1)],
                        &self.shader,
                        draw.blend,
                        draw.texture.is_some(),
                        target,
                    )
                });
        }
    }
}

impl ParticleGpu {
    pub(super) fn new(device: &wgpu::Device, shared: &ParticleGpuShared) -> Self {
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Particle billboard camera"),
            size: size_of::<Camera>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Particle billboard camera"),
            layout: &shared.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        Self {
            camera,
            camera_bind,
            instances: instance_buffer(device, size_of::<Instance>() as u64),
            staging: Vec::new(),
            uploaded: Weak::new(),
        }
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &Arc<ParticleFrame>,
        camera: Camera,
    ) -> bool {
        let bytes = frame.particles.len() as u64 * size_of::<Instance>() as u64;
        let max_bytes = device.limits().max_buffer_size;
        if bytes > max_bytes {
            return false;
        }

        if !std::ptr::eq(self.uploaded.as_ptr(), Arc::as_ptr(frame)) {
            if bytes > self.instances.size() {
                self.instances = instance_buffer(device, bytes.next_power_of_two().min(max_bytes));
            }
            self.staging.clear();
            self.staging.extend(frame.particles.iter().map(|particle| {
                let [x, y, z] = particle.position;
                Instance {
                    position_size: [x, y, z, particle.size],
                    color: particle.color,
                }
            }));
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.staging));
            self.uploaded = Arc::downgrade(frame);
        }

        queue.write_buffer(&self.camera, 0, bytemuck::bytes_of(&camera));
        true
    }

    pub(super) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        shared: &ParticleGpuShared,
        draw: &Draw,
        materials: &MaterialGpu,
        lighting: &wgpu::BindGroup,
        target: (wgpu::TextureFormat, u32),
    ) {
        let (format, samples) = target;
        pass.set_pipeline(&shared.pipelines[&(format, samples, draw.variant())]);
        pass.set_bind_group(0, &self.camera_bind, &[]);
        pass.set_bind_group(1, materials.bind(&draw.key), &[]);
        pass.set_bind_group(2, lighting, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..6, draw.range.clone());
    }
}

fn instance_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Particle billboard instances"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    blend: ParticleBlend,
    textured: bool,
    (format, samples): (wgpu::TextureFormat, u32),
) -> wgpu::RenderPipeline {
    let blend = match blend {
        ParticleBlend::Alpha => wgpu::BlendState::ALPHA_BLENDING,
        ParticleBlend::Additive => wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        },
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Depth-tested particle billboards"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Instance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(if textured { "fs_textured" } else { "fs_soft" }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: super::DEPTH,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Less),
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
}
