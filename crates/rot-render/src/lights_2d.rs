//! Light 2Ds in one view: which lights reach which Lit draws, the texture
//! their light is added up in, and the Lit draws multiplied by it.
//!
//! Lit draws keep their place among the other blended draws; only their
//! pipeline and lighting group differ. A view without one does nothing here.
use super::*;
use crate::profiler::{GpuPass, PassTimer};
use glam::Vec2;
use rot_scene::light_2d::{DrawLight2d, Light2d, Light2dKind};
use std::collections::HashMap;

/// Light adds up without clamping, so a bright one can light a picture past
/// its own colours.
const LIGHT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Sets of Point lights a view keeps apart. Sorting Orders past these take
/// the set with the fewest lights different.
pub(super) const MAX_LAYERS: usize = 8;
/// A view with more pixels than this adds light up at half its size.
const FULL_SIZE_PIXELS: u64 = 1280 * 720;

/// One light's vertex stream in `lights_2d.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Lamp {
    center_outer: [f32; 4],
    right_inner: [f32; 4],
    up_cone: [f32; 4],
    color: [f32; 4],
}

impl Lamp {
    fn new(light: &DrawLight2d) -> Self {
        let all_round = light.angle >= *Light2d::ANGLE.end();
        let half_cone = if all_round {
            -1.0
        } else {
            0.5 * light.angle.to_radians()
        };
        let [r, g, b] = light.color;
        Self {
            center_outer: light.center.extend(light.outer_radius).to_array(),
            right_inner: light.right.extend(light.inner_radius).to_array(),
            up_cone: light.up.extend(half_cone).to_array(),
            color: [r, g, b, 0.0],
        }
    }
}

/// The lights of one view, ready for the GPU.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ViewLights2d {
    /// The Point lights of every layer, one layer after another.
    lamps: Vec<Lamp>,
    layers: Vec<Range<u32>>,
    /// Point lights in view past the limit, which draw nothing.
    pub dropped: usize,
}

/// What each Sorting Order of a view's Lit draws is lit by.
pub(super) struct Lanes {
    /// By sort key, as `light` in `lit_sprites.wgsl`.
    lanes: BTreeMap<i32, [f32; 4]>,
    pub lights: ViewLights2d,
}

impl Lanes {
    /// What lights the Lit draws with these sort keys. None without one.
    pub fn plan(
        draw: &DrawScene<'_>,
        view_projection: Mat4,
        keys: impl Iterator<Item = i32>,
    ) -> Option<Self> {
        let mut lanes: BTreeMap<i32, [f32; 4]> = keys.map(|key| (key, [0.0; 4])).collect();
        if lanes.is_empty() {
            return None;
        }
        let Some(lights) = draw.lights_2d else {
            // Nothing says what lights this picture, so it shows its own
            // colours.
            for lane in lanes.values_mut() {
                *lane = [1.0, 1.0, 1.0, 0.0];
            }
            return Some(Self {
                lanes,
                lights: Default::default(),
            });
        };
        let reaching = || {
            lights.iter().filter(|light| {
                !draw.skips(&light.owner_id) && lanes.keys().any(|key| light.reaches(*key))
            })
        };
        let mut points: Vec<(f32, &DrawLight2d)> = reaching()
            .filter(|light| light.kind == Light2dKind::Point)
            .map(|light| (coverage(light, view_projection), light))
            .filter(|(covered, _)| *covered > 0.0)
            .collect();
        // The sort is stable, so equal lights keep Hierarchy order.
        points.sort_by(|a, b| b.0.total_cmp(&a.0));
        let dropped = points.len().saturating_sub(Light2d::MAX_IN_VIEW);
        points.truncate(Light2d::MAX_IN_VIEW);
        let globals: Vec<_> = reaching()
            .filter(|light| light.kind == Light2dKind::Global)
            .collect();
        let mut sets: Vec<u64> = Vec::new();
        for (key, lane) in &mut lanes {
            for light in globals.iter().filter(|light| light.reaches(*key)) {
                for (sum, part) in lane.iter_mut().zip(light.color) {
                    *sum += part;
                }
            }
            let mut set = 0u64;
            for (bit, (_, light)) in points.iter().enumerate() {
                set |= u64::from(light.reaches(*key)) << bit;
            }
            lane[3] = layer_of(&mut sets, set).map_or(0.0, |layer| (layer + 1) as f32);
        }
        let mut lights = ViewLights2d {
            dropped,
            ..Default::default()
        };
        for set in sets {
            let first = lights.lamps.len() as u32;
            lights.lamps.extend(
                (points.iter().enumerate())
                    .filter(|(bit, _)| set & (1 << bit) != 0)
                    .map(|(_, (_, light))| Lamp::new(light)),
            );
            lights.layers.push(first..lights.lamps.len() as u32);
        }
        Some(Self { lanes, lights })
    }

    /// The light of one draw's Sorting Order, for its instance.
    pub fn lane(&self, key: i32) -> [f32; 4] {
        self.lanes.get(&key).copied().unwrap_or_default()
    }
}

/// The layer that holds these lights, or none for no light.
fn layer_of(sets: &mut Vec<u64>, set: u64) -> Option<usize> {
    if set == 0 {
        return None;
    }
    if let Some(found) = sets.iter().position(|known| *known == set) {
        return Some(found);
    }
    if sets.len() < MAX_LAYERS {
        sets.push(set);
        return Some(sets.len() - 1);
    }
    (0..sets.len()).min_by_key(|index| (sets[*index] ^ set).count_ones())
}

/// How much of the view the square around a light covers, 0 to 4; 0 for one
/// outside it.
fn coverage(light: &DrawLight2d, view_projection: Mat4) -> f32 {
    let (right, up) = (
        light.right * light.outer_radius,
        light.up * light.outer_radius,
    );
    let corners = [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]]
        .map(|[x, y]| view_projection * (light.center + right * x + up * y).extend(1.0));
    if corners.iter().all(|corner| corner.z < 0.0)
        || corners.iter().all(|corner| corner.z > corner.w)
    {
        return 0.0;
    }
    // Partly behind a perspective camera: its outline has no bounds.
    if corners.iter().any(|corner| corner.w <= 1e-6) {
        return 4.0;
    }
    let (mut low, mut high) = (Vec2::splat(1.0), Vec2::splat(-1.0));
    let points = corners.map(|corner| corner.truncate().truncate() / corner.w);
    let least = points.into_iter().reduce(Vec2::min).expect("four corners");
    let most = points.into_iter().reduce(Vec2::max).expect("four corners");
    low = low.min(least).max(Vec2::splat(-1.0));
    high = high.max(most).min(Vec2::splat(1.0));
    let covered = high - low;
    if covered.x <= 0.0 || covered.y <= 0.0 {
        return 0.0;
    }
    covered.x * covered.y
}

/// The size light is added up at for a view of `size` pixels.
fn light_size(size: [u32; 2]) -> [u32; 2] {
    if u64::from(size[0]) * u64::from(size[1]) > FULL_SIZE_PIXELS {
        size.map(|edge| edge.div_ceil(2))
    } else {
        size
    }
}

/// Pipelines and layouts every view shares, made for the first Lit draw.
pub(super) struct Shared {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    lamps: wgpu::RenderPipeline,
    sprites_layout: wgpu::PipelineLayout,
    sprites_shader: wgpu::ShaderModule,
    sprites: HashMap<SpritesKey, wgpu::RenderPipeline>,
}

/// Target format, samples, whether the mesh has UVs and whether it bends.
type SpritesKey = (wgpu::TextureFormat, u32, bool, bool);

fn sprites_key((format, samples): (wgpu::TextureFormat, u32), mesh: &GpuMesh) -> SpritesKey {
    (format, samples, mesh.uvs.is_some(), mesh.skin.is_some())
}

/// `View` in `lit_sprites.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct ViewPacket {
    depth_row: [f32; 4],
    pixel_fog: [f32; 4],
}

impl Shared {
    fn new(
        device: &wgpu::Device,
        camera: &wgpu::BindGroupLayout,
        materials: &wgpu::BindGroupLayout,
    ) -> Self {
        let uniform = |binding, size: u64| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(size),
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Lit sprites"),
            entries: &[
                uniform(0, size_of::<ViewPacket>() as u64),
                uniform(1, size_of::<ibl_gpu::IblUniform>() as u64),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let shader = device.create_shader_module(wgpu::include_wgsl!("lights_2d.wgsl"));
        let lamps = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("2D lights"),
            layout: Some(&pipeline_layout("2D lights", &[Some(camera)])),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Lamp>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: LIGHT,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("2D lights"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            lamps,
            sprites_layout: pipeline_layout(
                "Lit sprites",
                &[Some(camera), Some(materials), Some(&layout)],
            ),
            sprites_shader: device.create_shader_module(wgpu::include_wgsl!("lit_sprites.wgsl")),
            sprites: HashMap::new(),
            layout,
        }
    }

    fn sprites(&self, device: &wgpu::Device, key: SpritesKey) -> wgpu::RenderPipeline {
        const SKIN: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![4 => Uint16x4, 5 => Float32x4];
        let (format, samples, uvs, skin) = key;
        let mut buffers = vec![
            Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3],
            }),
            Some(wgpu::VertexBufferLayout {
                // A mesh without UVs reads one zero for them all.
                array_stride: if uvs { size_of::<[f32; 2]>() as u64 } else { 0 },
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![1 => Float32x2],
            }),
        ];
        if skin {
            buffers.push(Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<SkinVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &SKIN,
            }));
        }
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Lit sprites"),
            layout: Some(&self.sprites_layout),
            vertex: wgpu::VertexState {
                module: &self.sprites_shader,
                entry_point: Some(if skin { "vs_skin" } else { "vs" }),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.sprites_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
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
}

/// One view's light texture and buffers.
pub(super) struct View {
    packet: wgpu::Buffer,
    lamps: wgpu::Buffer,
    /// The lights in `lamps`.
    drawn: ViewLights2d,
    size: [u32; 2],
    layers: Vec<wgpu::TextureView>,
    bind: wgpu::BindGroup,
    /// The scene target the Lit draws' pipelines fit.
    target: (wgpu::TextureFormat, u32),
}

impl View {
    fn new(
        device: &wgpu::Device,
        shared: &Shared,
        ibl: &wgpu::Buffer,
        size: [u32; 2],
        layers: usize,
        target: (wgpu::TextureFormat, u32),
    ) -> Self {
        let packet = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Lit sprites view"),
            size: size_of::<ViewPacket>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lamps = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("2D lights"),
            size: (layers.max(1) * Light2d::MAX_IN_VIEW * size_of::<Lamp>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Global lights alone need no pixels, but the group needs a texture.
        let [width, height] = if layers == 0 { [1, 1] } else { size };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("2D lights"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: layers.max(1) as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LIGHT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let all = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Lit sprites"),
            layout: &shared.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: packet.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: ibl.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&all),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&shared.sampler),
                },
            ],
        });
        let layers = (0..layers as u32)
            .map(|layer| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        Self {
            packet,
            lamps,
            drawn: Default::default(),
            size,
            layers,
            bind,
            target,
        }
    }

    /// Bytes of the light texture.
    pub fn bytes(&self) -> u64 {
        format_target_bytes(self.size, 1, LIGHT) * self.layers.len() as u64
    }

    /// Draw a group of Lit sprites or tiles. It leaves its own lighting
    /// group bound.
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        r: &SharedResources,
        group: &DrawGroup,
        range: Range<u32>,
    ) -> crate::terrain_draw::Drawn {
        let mesh = r.builtins.group_mesh(group, &r.meshes);
        let shared = r.lights_2d.as_ref().expect("made for the view");
        pass.set_pipeline(&shared.sprites[&sprites_key(self.target, mesh)]);
        pass.set_bind_group(1, r.materials.bind(&group.binding), &[]);
        pass.set_bind_group(2, &self.bind, &[]);
        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
        pass.set_vertex_buffer(1, mesh.uvs.as_ref().unwrap_or(&r.zero_uv).slice(..));
        if let Some(skin) = &mesh.skin {
            pass.set_vertex_buffer(2, skin.slice(..));
        }
        pass.set_index_buffer(
            group.index_buffer(mesh).slice(..),
            wgpu::IndexFormat::Uint32,
        );
        group.draw_in_view(pass, mesh, range)
    }
}

/// What the Lit draws of one frame are drawn into.
pub(super) struct Target {
    pub size: [u32; 2],
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    pub view: Mat4,
    /// Surface HDR draws the scene's fog; Legacy SDR has none.
    pub fog: bool,
}

/// Make what the frame's Lit draws need and send the lights that changed.
/// Returns whether the light differs from the last frame's. A frame without
/// a Lit draw, `lights` none, gives back what the view held.
pub(super) fn prepare(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    r: &mut SharedResources,
    view: &mut ViewResources,
    lights: Option<&ViewLights2d>,
    groups: &[DrawGroup],
    target: Target,
) -> bool {
    let Some(lights) = lights else {
        return view.lights_2d.take().is_some();
    };
    let kind = (target.format, target.samples);
    let mut shared = (r.lights_2d.take())
        .unwrap_or_else(|| Shared::new(device, &r.camera_layout, &r.materials.layout));
    for group in groups.iter().filter(|group| group.binding.lit_2d) {
        let mesh = r.builtins.group_mesh(group, &r.meshes);
        let key = sprites_key(kind, mesh);
        if !shared.sprites.contains_key(&key) {
            let pipeline = shared.sprites(device, key);
            shared.sprites.insert(key, pipeline);
        }
    }
    let size = light_size(target.size);
    let fits = view.lights_2d.as_ref().is_some_and(|held| {
        held.size == size && held.layers.len() >= lights.layers.len() && held.target == kind
    });
    if !fits {
        view.lights_2d = Some(View::new(
            device,
            &shared,
            &view.ibl.uniform_buffer,
            size,
            lights.layers.len(),
            kind,
        ));
    }
    r.lights_2d = Some(shared);
    let held = view.lights_2d.as_mut().expect("just made");
    let [width, height] = target.size.map(|edge| 1.0 / edge.max(1) as f32);
    queue.write_buffer(
        &held.packet,
        0,
        bytemuck::bytes_of(&ViewPacket {
            depth_row: target.view.row(2).to_array(),
            pixel_fog: [width, height, f32::from(u8::from(target.fog)), 0.0],
        }),
    );
    if held.drawn == *lights {
        return !fits;
    }
    if !lights.lamps.is_empty() {
        queue.write_buffer(&held.lamps, 0, bytemuck::cast_slice(&lights.lamps));
    }
    held.drawn.clone_from(lights);
    true
}

/// Add the frame's Point lights up, a pass for each layer. Returns the draws.
pub(super) fn render(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    r: &SharedResources,
    view: &ViewResources,
    mut debugger: Option<&mut frame_debugger::Builder>,
    timer: &mut PassTimer<'_>,
) -> usize {
    let (Some(shared), Some(held)) = (&r.lights_2d, &view.lights_2d) else {
        return 0;
    };
    for (target, range) in held.layers.iter().zip(&held.drawn.layers) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("2D lights"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            timestamp_writes: timer.render(GpuPass::Lights2d),
            ..Default::default()
        });
        pass.set_pipeline(&shared.lamps);
        pass.set_bind_group(0, &view.camera_bind, &[]);
        pass.set_vertex_buffer(0, held.lamps.slice(..));
        pass.draw(0..6, range.clone());
        drop(pass);
        if let Some(debugger) = debugger.as_deref_mut() {
            let event = frame_debugger::Event {
                vertices: 6,
                instances: range.len() as u32,
                ..frame_debugger::Event::new(
                    frame_debugger::Pass::Lights2d,
                    frame_debugger::Kind::Pass,
                    held.size,
                )
            };
            debugger.snapshot(
                device,
                encoder,
                event,
                target,
                frame_debugger::Preview::Color,
            );
        }
    }
    held.drawn.layers.len()
}

#[cfg(test)]
#[path = "lights_2d_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "atlas_probe.rs"]
mod atlas_probe;
#[cfg(test)]
#[path = "lights_2d_probe.rs"]
mod probe;
#[cfg(test)]
#[path = "rig2d_probe.rs"]
mod rig2d_probe;
