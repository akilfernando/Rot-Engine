//! Shared instanced billboard drawing for runtime and Scene preview.
use super::material_gpu::{BindingKey, MaterialGpu, MaterialTextureInputs};
use super::particles_gpu::{shows_looks, GpuParticles};
use glam::{Mat4, Vec3};
use rot_scene::particles::{gpu_run::GpuRun, ParticleBlend, ParticleFrame};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::{Arc, Weak},
};

#[derive(Clone, Copy)]
pub(super) enum TransparentDraw {
    Mesh(usize),
    Particles(usize),
    /// A Canvas in the world.
    WorldUi(usize),
}

pub(super) struct Draw {
    pub depth: f32,
    pub range: Range<u32>,
    blend: ParticleBlend,
    key: BindingKey,
    texture: Option<Arc<rot_assets::Texture>>,
    /// The first of this system's looks, for systems that rotate or use a sheet.
    looks: Option<u32>,
    sheet: bool,
    /// This system's trail points, two or more, drawn before its billboards.
    trail: Option<Range<u32>>,
    /// `trail` shows `texture`: where its points start among
    /// [`ParticleFrame::trail_alongs`], and whether the texture repeats.
    picture: Option<(u32, bool)>,
    /// `trail` is a loop.
    looped: bool,
    /// The system Simulates on GPU, and its billboards are on the card. A
    /// view that is not drawn again keeps its draws, but not the billboards.
    simulated: Option<Weak<GpuRun>>,
}

/// What a pipeline draws, beyond its blend and texture.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Plain billboards from the particle stream alone.
    Plain,
    /// Billboards that also read a look: a rotation and a sheet frame.
    Look,
    /// [`Self::Look`] showing one frame of a textured sheet.
    Sheet,
    /// Trail ribbons, one segment between each two points.
    Trail,
    /// [`Self::Trail`] with a texture that ends with the ribbon.
    Picture,
    /// [`Self::Trail`] with a texture that repeats.
    Tiled,
    /// [`Self::Trail`] of a loop, whose edges stop where its corners meet.
    Loop,
    /// [`Self::Loop`] with a texture, which always repeats.
    TiledLoop,
}

const LINEAR_CLAMP: u8 = 3;

pub(super) fn draws(
    frame: Option<&ParticleFrame>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    skip_owner: impl Fn(&str) -> bool,
    depth: impl Fn(Vec3) -> f32,
) -> Vec<Draw> {
    let Some(frame) = frame else {
        return Vec::new();
    };
    let mut draws: Vec<_> = frame
        .systems
        .iter()
        .filter_map(|system| {
            // A render texture's exclusion or a camera's hidden layer.
            if system.owner_id.as_deref().is_some_and(&skip_owner) {
                return None;
            }
            let end = system.start.checked_add(system.count)?;
            if end > frame.particles.len() {
                return None;
            }
            let looks = match system.looks {
                Some(first) if first.checked_add(system.count)? > frame.looks.len() => {
                    return None;
                }
                Some(first) => Some(u32::try_from(first).ok()?),
                None => None,
            };
            // A bad trail range drops the trail, not the particles.
            let trail = system
                .trail
                .clone()
                .filter(|trail| trail.len() >= 2 && trail.end <= frame.trail_points.len())
                .and_then(|trail| {
                    Some(u32::try_from(trail.start).ok()?..u32::try_from(trail.end).ok()?)
                });
            // A system with neither particles nor a ribbon draws nothing. A
            // ribbon alone (a Line or Trail Renderer) is one draw.
            if system.count == 0 && trail.is_none() {
                return None;
            }
            let range = u32::try_from(system.start).ok()?..u32::try_from(end).ok()?;
            let picture = system.trail_picture.and_then(|picture| {
                let end = picture.first.checked_add(system.trail.as_ref()?.len())?;
                let first = u32::try_from(picture.first).ok()?;
                (end <= frame.trail_alongs.len()).then_some((first, picture.repeats))
            });
            let sampling = match picture {
                Some((_, true)) => super::material_gpu::RIBBON,
                _ => LINEAR_CLAMP,
            };
            let (texture, key) = shown_texture(system.texture.as_deref(), textures, sampling);
            // Without its texture a ribbon is plain.
            let picture = picture.filter(|_| texture.is_some());
            Some(Draw {
                depth: depth(Vec3::from_array(system.center)),
                range,
                blend: system.blend,
                key,
                texture,
                looks,
                sheet: system.sheet && looks.is_some(),
                trail,
                picture,
                looped: system.looped,
                simulated: None,
            })
        })
        .collect();
    draws.extend(frame.gpu.iter().filter_map(|system| {
        if system.owner_id.as_deref().is_some_and(&skip_owner) || system.held() == 0 {
            return None;
        }
        let id = system.texture.as_deref();
        let (texture, key) = shown_texture(id, textures, LINEAR_CLAMP);
        Some(Draw {
            depth: depth(Vec3::from_array(system.center)),
            range: 0..system.held(),
            blend: system.settings.blend,
            key,
            texture,
            looks: shows_looks(&system.settings).then_some(0),
            sheet: system.settings.sheet_frames() > 1,
            trail: None,
            picture: None,
            looped: false,
            simulated: Some(Arc::downgrade(&system.run)),
        })
    }));
    // Stable ties preserve the order within the particle snapshot.
    draws.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    draws
}

/// A system's texture where it can be drawn, and how its material binds it.
fn shown_texture(
    id: Option<&str>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    sampling: u8,
) -> (Option<Arc<rot_assets::Texture>>, BindingKey) {
    let texture = id
        .and_then(|id| textures.get(id))
        .filter(|texture| texture.role == rot_assets::TextureRole::BaseColor);
    let mut key = texture.and_then(|_| id.map(str::to_owned));
    super::qualify_asset_id(&mut key, texture);
    let key = BindingKey {
        texture: key,
        sampling,
        ..Default::default()
    };
    (texture.cloned(), key)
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

    fn kind(&self) -> Kind {
        match self.looks {
            None => Kind::Plain,
            Some(_) if self.sheet && self.texture.is_some() => Kind::Sheet,
            Some(_) => Kind::Look,
        }
    }

    /// Plain billboards keep the variants 0 to 3 they always had.
    fn variant(&self) -> usize {
        self.kind() as usize * 4
            + usize::from(self.blend == ParticleBlend::Additive) * 2
            + usize::from(self.texture.is_some())
    }

    fn trail_kind(&self) -> Kind {
        match self.picture {
            None if self.looped => Kind::Loop,
            Some(_) if self.looped => Kind::TiledLoop,
            None => Kind::Trail,
            Some((_, false)) => Kind::Picture,
            Some((_, true)) => Kind::Tiled,
        }
    }

    /// A particle system's trail ribbons share its blend and nothing else.
    fn trail_variant(&self) -> usize {
        self.trail_kind() as usize * 4 + usize::from(self.blend == ParticleBlend::Additive) * 2
    }

    /// Instances drawn: one quad per particle.
    pub(super) fn instances(&self) -> u32 {
        self.range.end - self.range.start
    }

    /// Ribbon segments drawn before the billboards, including the empty ones
    /// between two trails.
    pub(super) fn trail_segments(&self) -> u32 {
        self.trail
            .as_ref()
            .map_or(0, |trail| trail.end - trail.start - 1)
    }

    /// Triangles: two a billboard and two a ribbon segment.
    pub(super) fn triangles(&self) -> u64 {
        2 * (u64::from(self.instances()) + u64::from(self.trail_segments()))
    }

    /// One draw for the billboards if there are any, and one for the trails.
    pub(super) fn calls(&self) -> usize {
        usize::from(self.instances() > 0) + usize::from(self.trail.is_some())
    }
}

/// One trail point on the GPU, as [`rot_scene::particles::DrawTrailPoint`].
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct TrailPoint {
    position_half_width: [f32; 4],
    tangent_fade: [f32; 4],
    color: [f32; 4],
}

/// One particle's look on the GPU: its rotation and packed sheet frame.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Look {
    rotation: f32,
    cell: u32,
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
    /// The particles of systems that Simulate on GPU, for every view.
    pub(super) simulated: GpuParticles,
}

pub(super) struct ParticleGpu {
    camera: wgpu::Buffer,
    camera_bind: wgpu::BindGroup,
    instances: wgpu::Buffer,
    staging: Vec<Instance>,
    /// Created on the first frame with looks, so plain effects upload none.
    looks: Option<wgpu::Buffer>,
    look_staging: Vec<Look>,
    /// Created on the first frame with trails.
    trails: Option<wgpu::Buffer>,
    trail_staging: Vec<TrailPoint>,
    /// Created on the first frame with a textured ribbon.
    alongs: Option<wgpu::Buffer>,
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
            simulated: GpuParticles::default(),
        }
    }

    /// Draws from now on with `source`, which has the same bindings.
    #[cfg(test)]
    pub(super) fn replace_shader(&mut self, device: &wgpu::Device, source: &str) {
        self.shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Particle billboard under test"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        self.pipelines.clear();
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        draws: &[Draw],
        target: (wgpu::TextureFormat, u32),
    ) {
        let (format, samples) = target;
        for draw in draws {
            if draw.instances() > 0 {
                self.pipelines
                    .entry((format, samples, draw.variant()))
                    .or_insert_with(|| {
                        pipeline(
                            device,
                            &self.layouts[usize::from(samples > 1)],
                            &self.shader,
                            draw.blend,
                            (draw.kind(), draw.texture.is_some()),
                            target,
                        )
                    });
            }
            if draw.trail.is_some() {
                self.pipelines
                    .entry((format, samples, draw.trail_variant()))
                    .or_insert_with(|| {
                        pipeline(
                            device,
                            &self.layouts[usize::from(samples > 1)],
                            &self.shader,
                            draw.blend,
                            (draw.trail_kind(), draw.picture.is_some()),
                            target,
                        )
                    });
            }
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
            looks: None,
            look_staging: Vec::new(),
            trails: None,
            trail_staging: Vec::new(),
            alongs: None,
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
        let look_bytes = frame.looks.len() as u64 * size_of::<Look>() as u64;
        let trail_bytes = frame.trail_points.len() as u64 * size_of::<TrailPoint>() as u64;
        let max_bytes = device.limits().max_buffer_size;
        if bytes > max_bytes || look_bytes > max_bytes || trail_bytes > max_bytes {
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
            if !frame.looks.is_empty() {
                let looks = match &mut self.looks {
                    Some(buffer) if buffer.size() >= look_bytes => buffer,
                    slot => slot.insert(look_buffer(
                        device,
                        look_bytes.next_power_of_two().min(max_bytes),
                    )),
                };
                self.look_staging.clear();
                self.look_staging
                    .extend(frame.looks.iter().map(|look| Look {
                        rotation: look.rotation,
                        cell: look.cell,
                    }));
                queue.write_buffer(looks, 0, bytemuck::cast_slice(&self.look_staging));
            }
            if !frame.trail_points.is_empty() {
                let trails = match &mut self.trails {
                    Some(buffer) if buffer.size() >= trail_bytes => buffer,
                    slot => slot.insert(trail_buffer(
                        device,
                        trail_bytes.next_power_of_two().min(max_bytes),
                    )),
                };
                self.trail_staging.clear();
                self.trail_staging
                    .extend(frame.trail_points.iter().map(|point| {
                        let [x, y, z] = point.position;
                        let [tx, ty, tz] = point.tangent;
                        TrailPoint {
                            position_half_width: [x, y, z, point.half_width],
                            tangent_fade: [tx, ty, tz, point.fade],
                            color: point.color,
                        }
                    }));
                queue.write_buffer(trails, 0, bytemuck::cast_slice(&self.trail_staging));
            }
            if !frame.trail_alongs.is_empty() {
                // Never more than the trail points, whose size was checked.
                let bytes = size_of_val(frame.trail_alongs.as_slice()) as u64;
                let alongs = match &mut self.alongs {
                    Some(buffer) if buffer.size() >= bytes => buffer,
                    slot => slot.insert(trail_buffer(
                        device,
                        bytes.next_power_of_two().min(max_bytes),
                    )),
                };
                queue.write_buffer(alongs, 0, bytemuck::cast_slice(&frame.trail_alongs));
            }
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
        pass.set_bind_group(0, &self.camera_bind, &[]);
        pass.set_bind_group(1, materials.bind(&draw.key), &[]);
        pass.set_bind_group(2, lighting, &[]);
        if let (Some(trail), Some(trails)) = (&draw.trail, &self.trails) {
            // Segment i joins point i to point i + 1: the same buffer twice,
            // one point apart.
            let stride = size_of::<TrailPoint>() as u64;
            let first = u64::from(trail.start) * stride;
            pass.set_pipeline(&shared.pipelines[&(format, samples, draw.trail_variant())]);
            pass.set_vertex_buffer(0, trails.slice(first..));
            pass.set_vertex_buffer(1, trails.slice(first + stride..));
            if let (Some((first, _)), Some(alongs)) = (draw.picture, &self.alongs) {
                let stride = size_of::<f32>() as u64;
                let first = u64::from(first) * stride;
                pass.set_vertex_buffer(2, alongs.slice(first..));
                pass.set_vertex_buffer(3, alongs.slice(first + stride..));
            }
            pass.draw(0..6, 0..draw.trail_segments());
        }
        if draw.instances() == 0 {
            return;
        }
        pass.set_pipeline(&shared.pipelines[&(format, samples, draw.variant())]);
        if let Some(run) = &draw.simulated {
            shared.simulated.draw(pass, run, draw.looks.is_some());
            return;
        }
        match (draw.looks, &self.looks) {
            (Some(first), Some(looks)) => {
                // Both streams start at this system, so instance 0 is its first.
                let start = u64::from(draw.range.start) * size_of::<Instance>() as u64;
                let first = u64::from(first) * size_of::<Look>() as u64;
                pass.set_vertex_buffer(0, self.instances.slice(start..));
                pass.set_vertex_buffer(1, looks.slice(first..));
                pass.draw(0..6, 0..draw.instances());
            }
            _ => {
                pass.set_vertex_buffer(0, self.instances.slice(..));
                pass.draw(0..6, draw.range.clone());
            }
        }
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

fn trail_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Particle trail points"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn look_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Particle looks"),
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
    (kind, textured): (Kind, bool),
    (format, samples): (wgpu::TextureFormat, u32),
) -> wgpu::RenderPipeline {
    let particle = wgpu::VertexBufferLayout {
        array_stride: size_of::<Instance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4],
    };
    let look = wgpu::VertexBufferLayout {
        array_stride: size_of::<Look>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![2=>Float32,3=>Uint32],
    };
    let trail = |attributes| wgpu::VertexBufferLayout {
        array_stride: size_of::<TrailPoint>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes,
    };
    let first_point = wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4];
    let second_point = wgpu::vertex_attr_array![3=>Float32x4,4=>Float32x4,5=>Float32x4];
    let along = |attributes| wgpu::VertexBufferLayout {
        array_stride: size_of::<f32>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes,
    };
    let first_along = wgpu::vertex_attr_array![6=>Float32];
    let second_along = wgpu::vertex_attr_array![7=>Float32];
    let segment = [Some(trail(&first_point)), Some(trail(&second_point))];
    let pictured = [
        Some(trail(&first_point)),
        Some(trail(&second_point)),
        Some(along(&first_along)),
        Some(along(&second_along)),
    ];
    let plain = [Some(particle.clone())];
    let looked = [Some(particle), Some(look)];
    let (vertex, buffers, fragment): (_, &[Option<wgpu::VertexBufferLayout>], _) = match kind {
        Kind::Plain => (
            "vs",
            &plain,
            if textured { "fs_textured" } else { "fs_soft" },
        ),
        Kind::Look => (
            "vs_look",
            &looked,
            if textured { "fs_textured" } else { "fs_soft" },
        ),
        Kind::Sheet => ("vs_look", &looked, "fs_sheet"),
        Kind::Trail => ("vs_trail", &segment, "fs_trail"),
        Kind::Picture => ("vs_trail_picture", &pictured, "fs_trail_picture"),
        Kind::Tiled => ("vs_trail_picture", &pictured, "fs_trail_tiled"),
        Kind::Loop => ("vs_loop", &segment, "fs_trail"),
        Kind::TiledLoop => ("vs_loop_picture", &pictured, "fs_loop_picture"),
    };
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
            entry_point: Some(vertex),
            compilation_options: Default::default(),
            buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment),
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

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::particles::{DrawLook, DrawParticle, DrawParticleSystem};

    fn frame(looks: bool) -> ParticleFrame {
        ParticleFrame {
            particles: vec![
                DrawParticle {
                    position: [0.0; 3],
                    size: 1.0,
                    color: [1.0; 4],
                };
                4
            ],
            systems: vec![
                DrawParticleSystem {
                    count: 2,
                    blend: ParticleBlend::Additive,
                    ..Default::default()
                },
                DrawParticleSystem {
                    start: 2,
                    count: 2,
                    looks: looks.then_some(0),
                    sheet: looks,
                    ..Default::default()
                },
            ],
            looks: if looks {
                vec![DrawLook::default(); 2]
            } else {
                Vec::new()
            },
            ..Default::default()
        }
    }

    /// A view keeps its draws until it is drawn again, which for a hidden one
    /// may be never. They do not keep an ended system's memory.
    #[test]
    fn draws_do_not_hold_an_ended_system() {
        let settings = rot_scene::particles::ParticleSystem::default();
        let mut system = rot_scene::particles::gpu_run::GpuSystem::new(1, &settings);
        system.emit(3, Mat4::IDENTITY);
        let frame = ParticleFrame {
            gpu: vec![system.frame(None, None, Mat4::IDENTITY).unwrap()],
            ..Default::default()
        };
        let run = Arc::downgrade(&frame.gpu[0].run);
        let draws = super::draws(Some(&frame), &Default::default(), |_| false, |_| 0.0);
        assert_eq!(draws.len(), 1);
        drop((system, frame));
        assert_eq!(run.strong_count(), 0);
    }

    #[test]
    fn a_trail_adds_one_draw_and_two_triangles_a_segment() {
        let mut trailed = frame(false);
        trailed.trail_points = vec![Default::default(); 5];
        trailed.systems[0].trail = Some(0..5);
        // Out of range: the particles still draw, without the trail.
        trailed.systems[1].trail = Some(3..9);
        let drawn = draws(Some(&trailed), &BTreeMap::new(), |_| false, |_| 0.0);
        assert_eq!(drawn[0].trail, Some(0..5));
        assert_eq!(drawn[0].trail_segments(), 4);
        assert_eq!(drawn[0].triangles(), 2 * (2 + 4));
        assert_eq!(drawn[0].calls(), 2);
        assert_eq!(drawn[1].trail, None);
        assert_eq!(drawn[1].calls(), 1);
        assert_eq!(drawn[1].triangles(), 4);
        assert_eq!(size_of::<TrailPoint>(), 48);
        assert!(drawn[0].trail_variant() >= 12);
    }

    #[test]
    fn a_ribbon_without_particles_is_one_draw() {
        let mut ribbons = frame(false);
        ribbons.trail_points = vec![Default::default(); 3];
        ribbons.systems.push(DrawParticleSystem {
            start: 4,
            count: 0,
            trail: Some(0..3),
            ..Default::default()
        });
        // Neither particles nor a ribbon: nothing to draw.
        ribbons.systems.push(DrawParticleSystem {
            start: 4,
            count: 0,
            ..Default::default()
        });
        let drawn = draws(Some(&ribbons), &BTreeMap::new(), |_| false, |_| 0.0);
        assert_eq!(drawn.len(), 3);
        let ribbon = drawn.iter().find(|draw| draw.trail.is_some()).unwrap();
        assert_eq!(ribbon.instances(), 0);
        assert_eq!(ribbon.calls(), 1);
        assert_eq!(ribbon.trail_segments(), 2);
        assert_eq!(ribbon.triangles(), 4);
    }

    #[test]
    fn a_ribbons_texture_picks_its_pipeline_and_a_plain_one_keeps_its_own() {
        use rot_scene::particles::TrailPicture;
        let texture = Arc::new(rot_assets::Texture {
            sampling: Default::default(),
            role: rot_assets::TextureRole::BaseColor,
            format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
            width: 1,
            height: 1,
            mips: vec![rot_assets::TextureMip {
                width: 1,
                height: 1,
                bytes: vec![255; 4],
            }],
        });
        let textures = BTreeMap::from([("rope".to_owned(), texture)]);
        let shown = |id: &str, alongs: usize, repeats: Option<bool>, looped: bool| {
            let frame = ParticleFrame {
                trail_points: vec![Default::default(); 3],
                trail_alongs: vec![0.0; alongs],
                systems: vec![DrawParticleSystem {
                    texture: Some(id.into()),
                    trail: Some(0..3),
                    trail_picture: repeats.map(|repeats| TrailPicture { first: 1, repeats }),
                    looped,
                    ..Default::default()
                }],
                ..Default::default()
            };
            let draw = draws(Some(&frame), &textures, |_| false, |_| 0.0).remove(0);
            (draw.trail_variant(), draw.picture)
        };
        let drawn = |id: &str, alongs, repeats| shown(id, alongs, repeats, false);
        let plain = drawn("rope", 0, None);
        assert_eq!(plain, (Kind::Trail as usize * 4, None));
        let once = drawn("rope", 4, Some(false));
        assert_eq!(once, (Kind::Picture as usize * 4, Some((1, false))));
        let tiled = drawn("rope", 4, Some(true));
        assert_eq!(tiled, (Kind::Tiled as usize * 4, Some((1, true))));
        // Not loaded, or too short: the plain ribbon rather than none.
        assert_eq!(drawn("gone", 4, Some(true)), plain);
        assert_eq!(drawn("rope", 3, Some(true)), plain);
        // A loop has its own, with and without its texture.
        let kind = |id: &str, repeats| shown(id, 4, repeats, true).0;
        assert_eq!(kind("rope", None), Kind::Loop as usize * 4);
        assert_eq!(kind("gone", Some(true)), Kind::Loop as usize * 4);
        assert_eq!(kind("rope", Some(true)), Kind::TiledLoop as usize * 4);
    }

    #[test]
    fn the_particle_shader_is_valid() {
        use wgpu::naga;
        let source = include_str!("particles.wgsl");
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("the particle shader validates");
    }

    #[test]
    fn plain_billboards_keep_their_pipelines_and_upload_only_particles() {
        // 32 bytes a particle, as before; nothing else for a plain system.
        assert_eq!(size_of::<Instance>(), 32);
        let draws = draws(Some(&frame(false)), &BTreeMap::new(), |_| false, |_| 0.0);
        let variants: Vec<_> = draws.iter().map(Draw::variant).collect();
        assert_eq!(variants, [2, 0]);
        assert!(draws.iter().all(|draw| draw.looks.is_none()));
    }

    #[test]
    fn a_sheet_reads_its_looks_and_bad_ranges_are_skipped() {
        assert_eq!(size_of::<Look>(), 8);
        let drawn = draws(Some(&frame(true)), &BTreeMap::new(), |_| false, |_| 0.0);
        assert_eq!(drawn[1].looks, Some(0));
        assert!(drawn[1].variant() >= 4, "its own pipeline");
        let mut short = frame(true);
        short.looks.pop();
        let drawn = draws(Some(&short), &BTreeMap::new(), |_| false, |_| 0.0);
        assert_eq!(drawn.len(), 1, "a system with too few looks is not drawn");
    }
}
