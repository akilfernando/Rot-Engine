//! Single-map Sun, 4-cascade CSM, and Spot/Point shadow atlas resources.
use super::*;
#[path = "shadow_gpu/frame_debugger.rs"]
mod capture;
use crate::frustum::{skinned_world_aabb, world_aabb, Frustum};
use crate::lighting_gpu::{LocalLightGpu, LocalShadowCaster, SHARED_BYTES};
use crate::shadow_math::{
    fit_cascaded_directional_shadows_within, fit_directional_shadow, fit_point_shadow_faces,
    fit_spot_shadow, point_depth_scale, ShadowFitError, MAX_CSM_CASCADES,
};
use rot_scene::SunShadow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

pub(super) const UNIFORM_BYTES: u64 = 80;
/// The depth passes' binding for the project's Shader Values.
pub(super) const SHARED_BINDING: u32 = 1;
pub(super) const CSM_UNIFORM_BYTES: u64 = size_of::<CsmShadowUniform>() as u64;
pub(super) const LOCAL_SHADOW_ENTRY_BYTES: u64 = size_of::<LocalShadowEntry>() as u64;
pub(super) const ATLAS_SIZE: u32 = 2048;
const ATLAS_GRID: u32 = 4;
pub(super) const ATLAS_TILE_SIZE: u32 = ATLAS_SIZE / ATLAS_GRID;
pub(super) const MAX_ATLAS_TILES: usize = (ATLAS_GRID * ATLAS_GRID) as usize;
const MAX_DEPTH_SLOTS: usize = MAX_CSM_CASCADES + MAX_ATLAS_TILES + 4;

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct Packet {
    matrix: [f32; 16],
    parameters: [f32; 4],
}

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(super) struct CsmShadowUniform {
    matrices: [[f32; 16]; MAX_CSM_CASCADES],
    split_depths: [f32; 4],
    bias_params: [[f32; 4]; MAX_CSM_CASCADES],
    /// x: enabled (>0.5), y: cascade count, z: max distance, w: cascade blend fraction.
    csm_flags: [f32; 4],
    /// x: atlas enabled (>0.5), y: inv atlas size, z: active tile count, w: reserved.
    atlas_info: [f32; 4],
    /// x: Sun filter radius in texels (0 keeps the 3x3 filter), y: view depth
    /// where the fade to unshadowed starts (0 keeps the cut at the reach).
    soft: [f32; 4],
}

impl Default for CsmShadowUniform {
    fn default() -> Self {
        Self {
            matrices: [Mat4::IDENTITY.to_cols_array(); MAX_CSM_CASCADES],
            split_depths: [0.0; 4],
            bias_params: [[0.0; 4]; MAX_CSM_CASCADES],
            csm_flags: [0.0; 4],
            atlas_info: [0.0, 1.0 / ATLAS_SIZE as f32, 0.0, 0.0],
            soft: [0.0; 4],
        }
    }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(super) struct LocalShadowEntry {
    view_projection: [f32; 16],
    /// u0, v0, du, dv in normalized [0, 1] atlas UV space.
    atlas_rect: [f32; 4],
    /// x: depth bias, y: world normal bias, z: inv atlas size, w: kind (1 spot, 0 point).
    bias_params: [f32; 4],
    /// x: filter radius in atlas texels (0 keeps the 3x3 filter), y: one
    /// texel's width per metre from the light, z: a Point Light's
    /// `point_depth_scale` a texel (0 for others).
    soft: [f32; 4],
}

impl Default for LocalShadowEntry {
    fn default() -> Self {
        Self {
            view_projection: Mat4::IDENTITY.to_cols_array(),
            atlas_rect: [0.0; 4],
            bias_params: [0.0, 0.0, 1.0 / ATLAS_SIZE as f32, 0.0],
            soft: [0.0; 4],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShadowStatus {
    #[default]
    Disabled,
    Ready,
    Pending,
    NoGeometry,
    InvalidCoverage,
    UnsupportedDevice,
    CustomShader,
    MultipleViewports,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Frame {
    pub status: ShadowStatus,
    pub rendered: bool,
    pub requested_size: u32,
    pub pending: bool,
    pub map_size: u32,
    pub live_bytes: u64,
    pub retiring_bytes: u64,
    pub allocations: u64,
    pub passes: u64,
    pub uniform_uploads: u64,
    pub draw_calls: usize,
    pub units_per_texel: Option<f64>,
    pub detail_limited: bool,
    pub precision_limited: bool,
}

#[derive(Clone)]
struct Map {
    id: u64,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: u32,
}

impl Map {
    fn bytes(&self) -> u64 {
        u64::from(self.size).pow(2) * 4
    }
}

#[derive(Clone)]
struct CsmMap {
    id: u64,
    _texture: wgpu::Texture,
    array_view: wgpu::TextureView,
    layer_views: Vec<wgpu::TextureView>,
    size: u32,
}

impl CsmMap {
    fn bytes(&self) -> u64 {
        u64::from(self.size).pow(2) * 4 * MAX_CSM_CASCADES as u64
    }
}

#[derive(Clone)]
struct AtlasMap {
    id: u64,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: u32,
}

impl AtlasMap {
    fn bytes(&self) -> u64 {
        u64::from(self.size).pow(2) * 4
    }
}

struct RetiredSlot<T> {
    resource: T,
    completed: Arc<AtomicBool>,
}

fn retire_slot<T>(
    slot: &mut Option<T>,
    retiring: &mut Option<RetiredSlot<T>>,
    queue: &wgpu::Queue,
    context: &egui::Context,
) {
    if retiring.is_none() {
        if let Some(resource) = slot.take() {
            let completed = Arc::new(AtomicBool::new(false));
            let flag = completed.clone();
            let context = context.clone();
            queue.on_submitted_work_done(move || {
                flag.store(true, Ordering::Release);
                context.request_repaint();
            });
            *retiring = Some(RetiredSlot {
                resource,
                completed,
            });
        }
    }
}

fn reap_slot<T>(retiring: &mut Option<RetiredSlot<T>>) {
    if retiring
        .as_ref()
        .is_some_and(|r| r.completed.load(Ordering::Acquire))
    {
        *retiring = None;
    }
}

pub(super) struct Geometry<'a> {
    pub groups: &'a [DrawGroup],
    pub meshes: &'a BTreeMap<String, GpuMesh>,
    pub builtins: &'a BuiltinMeshes,
    pub instance_bind: &'a wgpu::BindGroup,
    pub materials: &'a super::MaterialGpu,
    pub zero_uv: &'a wgpu::Buffer,
    pub default_skin: &'a wgpu::Buffer,
    pub skin_matrices: &'a [Mat4],
    /// Cutout pipelines of Mask materials whose shader declares `alpha`.
    pub masks: Option<&'a MaskBanks>,
}

impl Geometry<'_> {
    fn mesh(&self, group: &DrawGroup) -> &GpuMesh {
        self.builtins.group_mesh(group, self.meshes)
    }

    fn shadow_groups(&self) -> impl Iterator<Item = &DrawGroup> + '_ {
        self.groups.iter().filter(|group| casts(group))
    }

    /// World bounds of one cast instance at rest; callers add
    /// [`vertex_pad`] for vertices its material moves.
    fn instance_world_bounds(
        &self,
        group: &DrawGroup,
        mesh: &GpuMesh,
        instance: &Instance,
    ) -> (Vec3, Vec3) {
        let skin_base = instance.normal[0][3].to_bits() as usize;
        let skin_count = shape_gpu::joint_count(instance);
        let shapes = shape_gpu::instance_pad(instance, self.skin_matrices);
        if skin_count > 0
            && !mesh.joint_bounds.is_empty()
            && skin_base
                .checked_add(skin_count)
                .is_some_and(|end| end <= self.skin_matrices.len())
        {
            let padded = shapes.map(|pad| shape_gpu::pad_joints(&mesh.joint_bounds, pad));
            if let Some(skinned) = skinned_world_aabb(
                padded.as_deref().unwrap_or(&mesh.joint_bounds),
                &self.skin_matrices[skin_base..skin_base + skin_count],
            ) {
                return skinned;
            }
        }
        let [lo, hi] = group.lod_bounds.unwrap_or(mesh.bounds);
        let m = Mat4::from_cols_array_2d(&instance.model);
        let extents = (hi - lo) * 0.5 + shapes.unwrap_or_default();
        world_aabb(m, (lo + hi) * 0.5, extents)
    }

    fn collect_corners(&self) -> Vec<Vec3> {
        let mut corners = Vec::new();
        for group in self.shadow_groups() {
            let mesh = self.mesh(group);
            if mesh.count == 0 {
                continue;
            }
            let [lo, hi] = group.lod_bounds.unwrap_or(mesh.bounds);
            let pad = Vec3::splat(vertex_pad(group));
            for instance in &group.instances {
                let skin_count = shape_gpu::joint_count(instance);
                if pad != Vec3::ZERO
                    || shape_gpu::row_of(instance).is_some()
                    || (skin_count > 0 && !mesh.joint_bounds.is_empty())
                {
                    let (center, extents) = self.instance_world_bounds(group, mesh, instance);
                    let extents = extents + pad;
                    let wlo = center - extents;
                    let whi = center + extents;
                    for x in [wlo.x, whi.x] {
                        for y in [wlo.y, whi.y] {
                            for z in [wlo.z, whi.z] {
                                corners.push(Vec3::new(x, y, z));
                            }
                        }
                    }
                } else {
                    let m = Mat4::from_cols_array_2d(&instance.model);
                    for x in [lo.x, hi.x] {
                        for y in [lo.y, hi.y] {
                            for z in [lo.z, hi.z] {
                                corners.push(m.transform_point3(Vec3::new(x, y, z)));
                            }
                        }
                    }
                }
            }
        }
        corners
    }

    fn smallest_feature(&self) -> f64 {
        let mut smallest = f64::INFINITY;
        for group in self.shadow_groups() {
            let mesh = self.mesh(group);
            let [lo, hi] = group.lod_bounds.unwrap_or(mesh.bounds);
            let extent = hi - lo;
            for instance in &group.instances {
                let skin_count = shape_gpu::joint_count(instance);
                if skin_count > 0 && !mesh.joint_bounds.is_empty() {
                    let (_, extents) = self.instance_world_bounds(group, mesh, instance);
                    for size in (extents * 2.0).to_array() {
                        if size > 0. {
                            smallest = smallest.min(f64::from(size));
                        }
                    }
                } else {
                    let m = Mat4::from_cols_array_2d(&instance.model);
                    for size in [
                        extent.x * m.x_axis.truncate().length(),
                        extent.y * m.y_axis.truncate().length(),
                        extent.z * m.z_axis.truncate().length(),
                    ] {
                        if size > 0. {
                            smallest = smallest.min(f64::from(size));
                        }
                    }
                }
            }
        }
        smallest
    }
}

/// How far a group's material may move its vertices on each axis: the
/// room its bounds need in every culling test.
pub(super) fn vertex_pad(group: &DrawGroup) -> f32 {
    if group
        .binding
        .surface
        .as_deref()
        .is_some_and(crate::material_shader::moves_vertices)
    {
        crate::material_shader::MAX_VERTEX_OFFSET
    } else {
        0.0
    }
}

/// Blended surfaces and renderers with Cast Shadows Off leave the shadow passes.
fn casts(group: &DrawGroup) -> bool {
    group.casts_shadows && group.alpha_mode != rot_scene::AlphaMode::Blend
}

pub(super) struct Request<'a> {
    pub settings: Option<SunShadow>,
    pub direction: Vec3,
    pub builtin: bool,
    pub applied_hdr: bool,
    pub camera_view: Mat4,
    pub camera_projection: Mat4,
    pub local_casters: &'a [LocalShadowCaster],
    pub context: &'a egui::Context,
    /// The seconds of Play the frame's material shaders see.
    pub shader_time: f32,
    /// The wind Foliage sways in now (`foliage_wind::uniform`).
    pub wind: [f32; 4],
    /// Objects on these layers cast no shadow from the Sun.
    pub sun_excluded: u32,
    /// The largest Sun shadow map the player's quality level allows.
    pub max_sun_size: Option<u32>,
    /// The scene's Shadow Distance in metres; None keeps the automatic reach.
    pub reach: Option<f32>,
}

/// The view depth where Sun shadows start to fade: the last
/// [`rot_scene::SHADOW_FADE_FRACTION`] of an authored Shadow Distance. The
/// automatic reach keeps its cut, so scenes at defaults draw as before.
pub(super) fn fade_start(reach: Option<f32>, max_dist: f32) -> f32 {
    match reach {
        Some(_) => max_dist * (1.0 - rot_scene::SHADOW_FADE_FRACTION),
        None => 0.0,
    }
}

/// Softness for a Spot or Point Light tile whose view spans `fov` radians:
/// the filter radius in texels and one texel's width per metre.
pub(super) fn local_soft(caster: &LocalShadowCaster, fov: f32) -> [f32; 4] {
    if caster.softness <= 0.0 {
        return [0.0; 4];
    }
    let fov = fov.clamp(0.05, std::f32::consts::PI - 0.02);
    [
        caster.softness * rot_scene::MAX_SOFTNESS_TEXELS,
        2.0 * (0.5 * fov).tan() / ATLAS_TILE_SIZE as f32,
        0.0,
        0.0,
    ]
}

/// A Sun map size no larger than the quality level's cap.
pub(super) fn capped_size(desired: u32, cap: Option<u32>) -> u32 {
    cap.map_or(desired, |cap| desired.min(cap.max(1)))
}

/// One depth pass: a cascade, a tile of the local atlas or the whole map.
struct DepthView<'a> {
    slot: usize,
    /// Casters outside are not drawn; None draws every one.
    frustum: Option<&'a Frustum>,
    /// Objects on the layers its light leaves out are not drawn either.
    excluded: u32,
}

pub(super) struct ShadowGpuShared {
    pub layout: wgpu::BindGroupLayout,
    depth_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    neutral: Map,
    neutral_csm: CsmMap,
    neutral_atlas: AtlasMap,
    pipelines: [wgpu::RenderPipeline; 2],
    mask_pipelines: [[wgpu::RenderPipeline; 2]; 2],
    mask_layout: wgpu::PipelineLayout,
}

pub(super) struct ShadowGpu {
    pub layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    current: Packet,
    csm_uniform: wgpu::Buffer,
    current_csm: CsmShadowUniform,
    local_shadows_buffer: wgpu::Buffer,
    current_local_entries: Vec<LocalShadowEntry>,
    dynamic_uniform: wgpu::Buffer,
    slot_stride: u64,
    sampler: wgpu::Sampler,
    neutral: Map,
    neutral_csm: CsmMap,
    neutral_atlas: AtlasMap,
    sample_bind: wgpu::BindGroup,
    bound_ids: (u64, u64, u64),
    next_id: u64,
    depth_bind: wgpu::BindGroup,
    pipelines: [wgpu::RenderPipeline; 2],
    mask_pipelines: [[wgpu::RenderPipeline; 2]; 2],
    active: Option<Map>,
    retiring: Option<RetiredSlot<Map>>,
    csm_active: Option<CsmMap>,
    csm_retiring: Option<RetiredSlot<CsmMap>>,
    atlas_active: Option<AtlasMap>,
    atlas_retiring: Option<RetiredSlot<AtlasMap>>,
    enabled: bool,
    allocations: u64,
    passes: u64,
    uniform_uploads: u64,
    /// The seconds of Play written with each depth slot.
    shader_time: f32,
    /// The wind written with each depth slot, so plants cast swaying shadows.
    wind: [f32; 4],
    #[cfg(test)]
    last_frame: Option<u64>,
    frame: Frame,
}

impl ShadowGpu {
    /// Bytes of the shadow maps in use and of those waiting to be freed.
    pub fn bytes(&self) -> (u64, u64) {
        let live = self.active.as_ref().map_or(0, Map::bytes)
            + self.csm_active.as_ref().map_or(0, CsmMap::bytes)
            + self.atlas_active.as_ref().map_or(0, AtlasMap::bytes);
        let retiring = self.retiring.as_ref().map_or(0, |r| r.resource.bytes())
            + self.csm_retiring.as_ref().map_or(0, |r| r.resource.bytes())
            + self
                .atlas_retiring
                .as_ref()
                .map_or(0, |r| r.resource.bytes());
        (live, retiring)
    }

    #[cfg(test)]
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instance_layout: &wgpu::BindGroupLayout,
        material_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shared = Self::shared(device, queue, instance_layout, material_layout);
        let shared_values = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shader Values"),
            size: SHARED_BYTES,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        Self::new_view(device, queue, &shared, &shared_values)
    }
    pub fn shared(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instance_layout: &wgpu::BindGroupLayout,
        material_layout: &wgpu::BindGroupLayout,
    ) -> ShadowGpuShared {
        let entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES),
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Sun CSM and local shadow atlas ABI"),
            entries: &[
                entry,
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(CSM_UNIFORM_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(LOCAL_SHADOW_ENTRY_BYTES),
                    },
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nearest Sun comparison; fixed3x3 PCF"),
            compare: Some(wgpu::CompareFunction::LessEqual),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let neutral = Self::map(device, 1, 0);
        let neutral_csm = Self::csm_map(device, 1, 0);
        let neutral_atlas = Self::atlas_map(device, 1, 0);

        let mut encoder = device.create_command_encoder(&Default::default());
        for view in [&neutral.view, &neutral_atlas.view]
            .into_iter()
            .chain(neutral_csm.layer_views.iter())
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("neutral1pixel shadow initialization"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
        }
        queue.submit([encoder.finish()]);

        let depth_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES),
            },
            count: None,
        };
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow depth-only dynamic uniform"),
            entries: &[
                depth_entry,
                // Shader Values. Only a material's own shadow shader that
                // reads one declares it.
                wgpu::BindGroupLayoutEntry {
                    binding: SHARED_BINDING,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(SHARED_BYTES),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Sun depth ABI without sampled attachment"),
            bind_group_layouts: &[Some(&depth_layout), Some(instance_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("shadow_depth.wgsl"));
        let skin_attributes = wgpu::vertex_attr_array![4 => Uint16x4, 5 => Float32x4];
        let pipelines = [0_u64, size_of::<SkinVertex>() as u64].map(|skin_stride| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("retained opaque Sun depth pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(wgpu::VertexBufferLayout {
                            array_stride: size_of::<Vertex>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &wgpu::vertex_attr_array![0=>Float32x3],
                        }),
                        Some(wgpu::VertexBufferLayout {
                            array_stride: skin_stride,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &skin_attributes,
                        }),
                    ],
                },
                fragment: None,
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });
        let mask_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Sun depth mask ABI"),
            bind_group_layouts: &[
                Some(&depth_layout),
                Some(instance_layout),
                Some(material_layout),
            ],
            immediate_size: 0,
        });
        let mask_shader =
            device.create_shader_module(wgpu::include_wgsl!("shadow_depth_mask.wgsl"));
        let mask_pipelines = mask_pipelines(device, &mask_pipeline_layout, &mask_shader, false);

        ShadowGpuShared {
            layout,
            depth_layout,
            sampler,
            neutral,
            neutral_csm,
            neutral_atlas,
            pipelines,
            mask_pipelines,
            mask_layout: mask_pipeline_layout,
        }
    }
    /// `shared_values` is the view's buffer of Shader Values.
    pub fn new_view(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shared: &ShadowGpuShared,
        shared_values: &wgpu::Buffer,
    ) -> Self {
        let layout = shared.layout.clone();
        let depth_layout = shared.depth_layout.clone();
        let sampler = shared.sampler.clone();
        let neutral = shared.neutral.clone();
        let neutral_csm = shared.neutral_csm.clone();
        let neutral_atlas = shared.neutral_atlas.clone();
        let pipelines = shared.pipelines.clone();
        let mask_pipelines = shared.mask_pipelines.clone();
        let current = Packet {
            matrix: Mat4::IDENTITY.to_cols_array(),
            parameters: [0.; 4],
        };
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fixed80byte Sun shadow packet"),
            contents: bytemuck::bytes_of(&current),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let current_csm = CsmShadowUniform::default();
        let csm_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("CSM and shadow atlas uniform"),
            contents: bytemuck::bytes_of(&current_csm),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let initial_local_entry = [LocalShadowEntry::default()];
        let local_shadows_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("local shadow entries"),
            size: (MAX_ATLAS_TILES as u64) * LOCAL_SHADOW_ENTRY_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(
            &local_shadows_buffer,
            0,
            bytemuck::bytes_of(&initial_local_entry[0]),
        );

        let align = u64::from(device.limits().min_uniform_buffer_offset_alignment.max(16));
        let slot_stride = UNIFORM_BYTES.next_multiple_of(align);
        let dynamic_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow pass dynamic depth transforms"),
            size: MAX_DEPTH_SLOTS as u64 * slot_stride,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sample_bind = Self::create_sample_bind(
            device,
            &layout,
            &uniform,
            &sampler,
            &csm_uniform,
            &local_shadows_buffer,
            &neutral.view,
            &neutral_csm.array_view,
            &neutral_atlas.view,
        );

        let depth_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("dynamic shadow depth projection"),
            layout: &depth_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &dynamic_uniform,
                        offset: 0,
                        size: wgpu::BufferSize::new(UNIFORM_BYTES),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: SHARED_BINDING,
                    resource: shared_values.as_entire_binding(),
                },
            ],
        });
        Self {
            layout,
            uniform,
            current,
            csm_uniform,
            current_csm,
            local_shadows_buffer,
            current_local_entries: Vec::new(),
            dynamic_uniform,
            slot_stride,
            sampler,
            neutral,
            neutral_csm,
            neutral_atlas,
            sample_bind,
            bound_ids: (0, 0, 0),
            next_id: 1,
            depth_bind,
            pipelines,
            mask_pipelines,
            active: None,
            retiring: None,
            csm_active: None,
            csm_retiring: None,
            atlas_active: None,
            atlas_retiring: None,
            enabled: false,
            allocations: 0,
            passes: 0,
            uniform_uploads: 1,
            shader_time: 0.0,
            wind: [0.0; 4],
            #[cfg(test)]
            last_frame: None,
            frame: Frame::default(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn create_sample_bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        csm_uniform: &wgpu::Buffer,
        local_shadows_buffer: &wgpu::Buffer,
        sun_view: &wgpu::TextureView,
        csm_view: &wgpu::TextureView,
        atlas_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Sun CSM and local shadow sampling bundle"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(sun_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: csm_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(csm_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: local_shadows_buffer.as_entire_binding(),
                },
            ],
        })
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn map(device: &wgpu::Device, size: u32, id: u64) -> Map {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bounded single-sample Sun depth"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        Map {
            id,
            _texture: texture,
            view,
            size,
        }
    }

    fn csm_map(device: &wgpu::Device, size: u32, id: u64) -> CsmMap {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("4-cascade CSM depth array"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: MAX_CSM_CASCADES as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let array_view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layer_views = (0..MAX_CSM_CASCADES as u32)
            .map(|layer| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        CsmMap {
            id,
            _texture: texture,
            array_view,
            layer_views,
            size,
        }
    }

    fn atlas_map(device: &wgpu::Device, size: u32, id: u64) -> AtlasMap {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("local spot/point shadow atlas"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        AtlasMap {
            id,
            _texture: texture,
            view,
            size,
        }
    }

    fn write(&mut self, queue: &wgpu::Queue, packet: Packet) {
        if packet != self.current {
            queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&packet));
            self.current = packet;
            self.uniform_uploads += 1;
        }
    }

    fn write_csm(&mut self, queue: &wgpu::Queue, csm: CsmShadowUniform) {
        if csm != self.current_csm {
            queue.write_buffer(&self.csm_uniform, 0, bytemuck::bytes_of(&csm));
            self.current_csm = csm;
        }
    }

    fn write_slot(&self, queue: &wgpu::Queue, slot: usize, matrix: Mat4) {
        // A material's alpha function reads the seconds of Play from w;
        // foliage reads the wind from x, y and z.
        let [x, z, turns, _] = self.wind;
        let packet = Packet {
            matrix: matrix.to_cols_array(),
            parameters: [x, z, turns, self.shader_time],
        };
        queue.write_buffer(
            &self.dynamic_uniform,
            slot as u64 * self.slot_stride,
            bytemuck::bytes_of(&packet),
        );
    }

    pub fn bind(&self) -> &wgpu::BindGroup {
        &self.sample_bind
    }

    #[cfg(test)]
    pub fn claim_frame(&mut self, context: &egui::Context) -> bool {
        // Claim before any instance/camera/uniform writes or transitions, so a
        // second callback cannot alter data already encoded in this frame.
        let frame = context.cumulative_frame_nr();
        if self.last_frame == Some(frame) {
            self.frame.status = ShadowStatus::MultipleViewports;
            false
        } else {
            self.last_frame = Some(frame);
            true
        }
    }

    fn bind_shadow_slot(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        geometry: &Geometry<'_>,
        slot: usize,
    ) {
        let offset = (slot as u64 * self.slot_stride) as u32;
        pass.set_bind_group(0, &self.depth_bind, &[offset]);
        pass.set_bind_group(1, geometry.instance_bind, &[]);
    }

    fn bind_shadow_mesh(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        geometry: &Geometry<'_>,
        group: &DrawGroup,
        mesh: &GpuMesh,
    ) {
        let has_skin = mesh.skin.is_some();
        // A shader's alpha function cuts a Mask shadow, and its
        // vertex_offset moves an Opaque or Mask caster, once it has
        // compiled; until then, and without either, the stock pipelines cast.
        let material = group
            .binding
            .surface
            .as_deref()
            .filter(|source| {
                group.alpha_mode == rot_scene::AlphaMode::Mask
                    || crate::material_shader::moves_vertices(source)
            })
            .and_then(|source| geometry.masks?.get(source));
        if group.alpha_mode == rot_scene::AlphaMode::Mask || material.is_some() {
            let pipelines = material.unwrap_or(&self.mask_pipelines);
            pass.set_pipeline(&pipelines[usize::from(mesh.uvs.is_some())][usize::from(has_skin)]);
            pass.set_bind_group(2, geometry.materials.bind(&group.binding), &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_vertex_buffer(1, mesh.uvs.as_ref().unwrap_or(geometry.zero_uv).slice(..));
            pass.set_vertex_buffer(
                2,
                mesh.skin
                    .as_ref()
                    .unwrap_or(geometry.default_skin)
                    .slice(..),
            );
        } else {
            pass.set_pipeline(&self.pipelines[usize::from(has_skin)]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_vertex_buffer(
                1,
                mesh.skin
                    .as_ref()
                    .unwrap_or(geometry.default_skin)
                    .slice(..),
            );
        }
        pass.set_index_buffer(
            group.index_buffer(mesh).slice(..),
            wgpu::IndexFormat::Uint32,
        );
    }

    fn draw_shadow_groups(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        geometry: &Geometry<'_>,
        view: DepthView<'_>,
        mut trace: Option<&mut frame_debugger::Trace<capture::Draw>>,
        tile: Option<[u32; 4]>,
    ) -> usize {
        let DepthView {
            slot,
            frustum,
            excluded,
        } = view;
        self.bind_shadow_slot(pass, geometry, slot);
        let mut draw_calls = 0;
        for (index, group) in geometry
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| casts(group))
        {
            let mesh = geometry.mesh(group);
            if mesh.count == 0 || group.instances.is_empty() {
                continue;
            }
            self.bind_shadow_mesh(pass, geometry, group, mesh);
            let parts = group.parts_in_light(mesh, frustum);
            let mut draw = |pass: &mut wgpu::RenderPass<'_>, range: std::ops::Range<u32>| {
                let calls = crate::terrain_draw::draw_parts(pass, &parts, range.clone()).calls;
                if calls == 0 {
                    return;
                }
                draw_calls += calls;
                if let Some(trace) = &mut trace {
                    trace.push(capture::Draw {
                        group: index,
                        slot,
                        tile,
                        range,
                        parts: parts.clone(),
                    });
                }
            };
            if frustum.is_some() || excluded != 0 {
                let mut cursor = 0_usize;
                let visible = &group.instances;
                let pad = Vec3::splat(vertex_pad(group));
                let mut hits = |inst: &Instance| {
                    light_layers::reaches(excluded, inst)
                        && frustum.is_none_or(|frustum| {
                            let (c, e) = geometry.instance_world_bounds(group, mesh, inst);
                            frustum.intersects_aabb(c, e + pad)
                        })
                };
                while cursor < visible.len() {
                    let Some(rel_start) = visible[cursor..].iter().position(&mut hits) else {
                        break;
                    };
                    let start = cursor + rel_start;
                    let len = visible[start..]
                        .iter()
                        .position(|inst| !hits(inst))
                        .unwrap_or(visible.len() - start);
                    let base = group.range.start;
                    draw(pass, base + start as u32..base + (start + len) as u32);
                    cursor = start + len;
                }
            } else {
                draw(pass, group.range.clone());
            }
        }
        draw_calls
    }

    fn sync_sample_bind(&mut self, device: &wgpu::Device) {
        let single_id = if self.enabled {
            self.active.as_ref().map_or(0, |m| m.id)
        } else {
            0
        };
        let csm_id = if self.current_csm.csm_flags[0] > 0.5 {
            self.csm_active.as_ref().map_or(0, |m| m.id)
        } else {
            0
        };
        let atlas_id = if self.current_csm.atlas_info[0] > 0.5 {
            self.atlas_active.as_ref().map_or(0, |m| m.id)
        } else {
            0
        };
        let target_ids = (single_id, csm_id, atlas_id);
        if target_ids != self.bound_ids {
            let sun_view = if single_id != 0 {
                &self.active.as_ref().unwrap().view
            } else {
                &self.neutral.view
            };
            let csm_view = if csm_id != 0 {
                &self.csm_active.as_ref().unwrap().array_view
            } else {
                &self.neutral_csm.array_view
            };
            let atlas_view = if atlas_id != 0 {
                &self.atlas_active.as_ref().unwrap().view
            } else {
                &self.neutral_atlas.view
            };
            self.sample_bind = Self::create_sample_bind(
                device,
                &self.layout,
                &self.uniform,
                &self.sampler,
                &self.csm_uniform,
                &self.local_shadows_buffer,
                sun_view,
                csm_view,
                atlas_view,
            );
            self.bound_ids = target_ids;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        geometry: Geometry<'_>,
        request: Request<'_>,
        local_lights_out: &mut [LocalLightGpu],
        mut debugger: Option<&mut frame_debugger::Builder>,
        timer: &mut crate::profiler::PassTimer<'_>,
    ) -> Frame {
        reap_slot(&mut self.retiring);
        reap_slot(&mut self.csm_retiring);
        reap_slot(&mut self.atlas_retiring);

        self.enabled = false;
        self.shader_time = request.shader_time;
        self.wind = request.wind;
        let mut frame = Frame::default();
        let requested = request.settings.filter(|s| s.enabled);
        frame.requested_size = requested.map_or(0, |s| s.quality.map_size());
        let settings = if request.builtin {
            requested
        } else {
            if requested.is_some() {
                frame.status = ShadowStatus::CustomShader;
            }
            None
        };
        let settings = settings.filter(|s| s.validate().is_ok());

        let corners = if (settings.is_some() || !request.local_casters.is_empty())
            && geometry.shadow_groups().next().is_some()
        {
            geometry.collect_corners()
        } else {
            Vec::new()
        };

        let mut csm_uniform = CsmShadowUniform::default();

        if request.applied_hdr {
            retire_slot(&mut self.active, &mut self.retiring, queue, request.context);

            // Plan cascades + local shadow atlas tiles upfront to emit timestamps accurately.
            let mut planned_cascades = Vec::new();
            let mut csm_size = 0_u32;
            if let Some(settings) = settings {
                let desired = capped_size(settings.quality.map_size(), request.max_sun_size);
                if desired > device.limits().max_texture_dimension_2d {
                    frame.status = ShadowStatus::UnsupportedDevice;
                    retire_slot(
                        &mut self.csm_active,
                        &mut self.csm_retiring,
                        queue,
                        request.context,
                    );
                } else {
                    if self
                        .csm_active
                        .as_ref()
                        .is_some_and(|map| map.size != desired)
                    {
                        retire_slot(
                            &mut self.csm_active,
                            &mut self.csm_retiring,
                            queue,
                            request.context,
                        );
                    }
                    let size = self.csm_active.as_ref().map_or(desired, |map| map.size);
                    match fit_cascaded_directional_shadows_within(
                        &corners,
                        request.direction,
                        request.camera_view,
                        request.camera_projection,
                        size,
                        request.reach,
                        settings.softness * rot_scene::MAX_SOFTNESS_TEXELS,
                    ) {
                        Ok((cascades, max_dist)) => {
                            if self.csm_active.is_none() && self.csm_retiring.is_none() {
                                let id = self.alloc_id();
                                self.csm_active = Some(Self::csm_map(device, size, id));
                                self.allocations += 1;
                            }
                            if self.csm_active.is_some() {
                                csm_size = size;
                                frame.status = if size == desired {
                                    ShadowStatus::Ready
                                } else {
                                    ShadowStatus::Pending
                                };
                                let first = &cascades[0];
                                frame.units_per_texel = Some(first.world_units_per_texel);
                                csm_uniform.csm_flags =
                                    [1.0, cascades.len() as f32, max_dist, 0.15];
                                csm_uniform.soft = [
                                    settings.softness * rot_scene::MAX_SOFTNESS_TEXELS,
                                    fade_start(request.reach, max_dist),
                                    0.0,
                                    0.0,
                                ];
                                for (i, cascade) in cascades.iter().enumerate() {
                                    csm_uniform.matrices[i] =
                                        cascade.view_projection.to_cols_array();
                                    csm_uniform.split_depths[i] = cascade.split_far;
                                    csm_uniform.bias_params[i] = [
                                        1.0 / size as f32,
                                        (f64::from(settings.depth_bias_texels)
                                            * cascade.world_units_per_texel
                                            / cascade.depth_span)
                                            as f32,
                                        (f64::from(settings.normal_bias_texels)
                                            * cascade.world_units_per_texel)
                                            as f32,
                                        cascade.world_units_per_texel as f32,
                                    ];
                                    self.write_slot(queue, i, cascade.view_projection);
                                }
                                planned_cascades = cascades;
                            } else {
                                frame.status = ShadowStatus::Pending;
                            }
                        }
                        Err(error) => {
                            frame.status = if error == ShadowFitError::EmptyBounds {
                                ShadowStatus::NoGeometry
                            } else {
                                ShadowStatus::InvalidCoverage
                            };
                            retire_slot(
                                &mut self.csm_active,
                                &mut self.csm_retiring,
                                queue,
                                request.context,
                            );
                        }
                    }
                }
            } else {
                retire_slot(
                    &mut self.csm_active,
                    &mut self.csm_retiring,
                    queue,
                    request.context,
                );
            }

            // Plan Spot & Point shadow atlas tiles when casters are present with geometry.
            let mut atlas_entries = Vec::new();
            let mut tile_vps = Vec::new();
            if request.builtin && !request.local_casters.is_empty() && !corners.is_empty() {
                if self.atlas_active.is_none() && self.atlas_retiring.is_none() {
                    let id = self.alloc_id();
                    self.atlas_active = Some(Self::atlas_map(device, ATLAS_SIZE, id));
                    self.allocations += 1;
                }
                if self.atlas_active.is_some() {
                    let inv_atlas = 1.0 / ATLAS_SIZE as f32;
                    let du = 1.0 / ATLAS_GRID as f32;
                    let mut next_tile = 0_usize;
                    for caster in request.local_casters {
                        let needed = if caster.is_spot { 1 } else { 6 };
                        if next_tile + needed > MAX_ATLAS_TILES {
                            continue;
                        }
                        let base_tile = next_tile;
                        let depth_bias = caster.depth_bias_texels * 0.002;
                        let normal_bias = caster.normal_bias_texels
                            * (caster.range / ATLAS_TILE_SIZE as f32)
                            * 2.0;
                        if caster.is_spot {
                            let Some((vp, _)) = fit_spot_shadow(
                                caster.position,
                                caster.incoming_axis,
                                caster.range,
                                caster.outer_degrees,
                            ) else {
                                continue;
                            };
                            if let Some(slot) = local_lights_out.get_mut(caster.light_index) {
                                slot.params[1] = base_tile as f32;
                            }
                            let tx = (base_tile as u32 % ATLAS_GRID) as f32 * du;
                            let ty = (base_tile as u32 / ATLAS_GRID) as f32 * du;
                            atlas_entries.push(LocalShadowEntry {
                                view_projection: vp.to_cols_array(),
                                atlas_rect: [tx, ty, du, du],
                                bias_params: [depth_bias, normal_bias, inv_atlas, 1.0],
                                soft: local_soft(caster, (2.0 * caster.outer_degrees).to_radians()),
                            });
                            tile_vps.push((base_tile, vp, caster.excluded_layers));
                            self.write_slot(queue, MAX_CSM_CASCADES + base_tile, vp);
                            next_tile += 1;
                        } else {
                            let Some(faces) = fit_point_shadow_faces(caster.position, caster.range)
                            else {
                                continue;
                            };
                            if let Some(slot) = local_lights_out.get_mut(caster.light_index) {
                                slot.params[1] = base_tile as f32;
                            }
                            let mut soft = local_soft(caster, std::f32::consts::FRAC_PI_2);
                            soft[2] =
                                point_depth_scale(caster.range) * 2.0 / ATLAS_TILE_SIZE as f32;
                            for (face_idx, (vp, _)) in faces.into_iter().enumerate() {
                                let tile_idx = base_tile + face_idx;
                                let tx = (tile_idx as u32 % ATLAS_GRID) as f32 * du;
                                let ty = (tile_idx as u32 / ATLAS_GRID) as f32 * du;
                                atlas_entries.push(LocalShadowEntry {
                                    view_projection: vp.to_cols_array(),
                                    atlas_rect: [tx, ty, du, du],
                                    bias_params: [depth_bias, normal_bias, inv_atlas, 0.0],
                                    soft,
                                });
                                tile_vps.push((tile_idx, vp, caster.excluded_layers));
                                self.write_slot(queue, MAX_CSM_CASCADES + tile_idx, vp);
                            }
                            next_tile += 6;
                        }
                    }
                    if !atlas_entries.is_empty() {
                        csm_uniform.atlas_info = [1.0, inv_atlas, atlas_entries.len() as f32, 0.0];
                        if atlas_entries != self.current_local_entries {
                            queue.write_buffer(
                                &self.local_shadows_buffer,
                                0,
                                bytemuck::cast_slice(&atlas_entries),
                            );
                            self.current_local_entries = atlas_entries;
                        }
                    }
                }
            } else {
                retire_slot(
                    &mut self.atlas_active,
                    &mut self.atlas_retiring,
                    queue,
                    request.context,
                );
            }

            let has_atlas = !tile_vps.is_empty() && self.atlas_active.is_some();
            // Every cascade and the local atlas are timed as one group.
            use crate::profiler::GpuPass;

            if let Some(csm) = self
                .csm_active
                .as_ref()
                .filter(|_| !planned_cascades.is_empty())
            {
                for (c, cascade) in planned_cascades.iter().enumerate() {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("CSM cascade shadow depth"),
                        color_attachments: &[],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &csm.layer_views[c],
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: timer.render(GpuPass::Shadows),
                        ..Default::default()
                    });
                    let frustum = Frustum::from_view_projection(cascade.view_projection);
                    let mut trace = debugger.as_ref().map(|_| frame_debugger::Trace::default());
                    frame.draw_calls += self.draw_shadow_groups(
                        &mut pass,
                        &geometry,
                        DepthView {
                            slot: c,
                            frustum: frustum.as_ref(),
                            excluded: request.sun_excluded,
                        },
                        trace.as_mut(),
                        None,
                    );
                    drop(pass);
                    if let (Some(builder), Some(trace)) = (debugger.as_deref_mut(), trace) {
                        self.capture_shadow_pass(
                            device,
                            encoder,
                            builder,
                            &geometry,
                            (frame_debugger::Pass::ShadowCascade(c), csm.size),
                            trace,
                        );
                    }
                }
                self.passes += 1;
                frame.rendered = true;
            }

            if has_atlas {
                let atlas = self.atlas_active.as_ref().expect("checked");
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("local spot/point shadow atlas"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &atlas.view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: timer.render(GpuPass::Shadows),
                    ..Default::default()
                });
                let mut trace = debugger.as_ref().map(|_| frame_debugger::Trace::default());
                for (tile_idx, vp, excluded) in tile_vps {
                    let tx = (tile_idx as u32 % ATLAS_GRID) * ATLAS_TILE_SIZE;
                    let ty = (tile_idx as u32 / ATLAS_GRID) * ATLAS_TILE_SIZE;
                    pass.set_viewport(
                        tx as f32,
                        ty as f32,
                        ATLAS_TILE_SIZE as f32,
                        ATLAS_TILE_SIZE as f32,
                        0.0,
                        1.0,
                    );
                    pass.set_scissor_rect(tx, ty, ATLAS_TILE_SIZE, ATLAS_TILE_SIZE);
                    let frustum = Frustum::from_view_projection(vp);
                    frame.draw_calls += self.draw_shadow_groups(
                        &mut pass,
                        &geometry,
                        DepthView {
                            slot: MAX_CSM_CASCADES + tile_idx,
                            frustum: frustum.as_ref(),
                            excluded,
                        },
                        trace.as_mut(),
                        Some([tx, ty, ATLAS_TILE_SIZE, ATLAS_TILE_SIZE]),
                    );
                }
                drop(pass);
                if let (Some(builder), Some(trace)) = (debugger.as_deref_mut(), trace) {
                    self.capture_shadow_pass(
                        device,
                        encoder,
                        builder,
                        &geometry,
                        (frame_debugger::Pass::LocalShadows, atlas.size),
                        trace,
                    );
                }
                self.passes += 1;
                frame.rendered = true;
            }

            self.write(
                queue,
                Packet {
                    matrix: Mat4::IDENTITY.to_cols_array(),
                    parameters: [0.; 4],
                },
            );
            self.write_csm(queue, csm_uniform);
            frame.map_size = if csm_size != 0 {
                csm_size
            } else {
                self.csm_active.as_ref().map_or_else(
                    || self.atlas_active.as_ref().map_or(0, |a| a.size),
                    |c| c.size,
                )
            };
        } else {
            // Legacy SDR single-map directional shadow path (preserves existing probes verbatim).
            retire_slot(
                &mut self.csm_active,
                &mut self.csm_retiring,
                queue,
                request.context,
            );
            retire_slot(
                &mut self.atlas_active,
                &mut self.atlas_retiring,
                queue,
                request.context,
            );
            self.write_csm(queue, csm_uniform);

            if let Some(settings) = settings {
                let desired = capped_size(settings.quality.map_size(), request.max_sun_size);
                if desired > device.limits().max_texture_dimension_2d {
                    frame.status = ShadowStatus::UnsupportedDevice;
                    retire_slot(&mut self.active, &mut self.retiring, queue, request.context);
                } else {
                    if self.active.as_ref().is_some_and(|map| map.size != desired) {
                        retire_slot(&mut self.active, &mut self.retiring, queue, request.context);
                    }
                    let size = self.active.as_ref().map_or(desired, |map| map.size);
                    match fit_directional_shadow(corners.iter().copied(), request.direction, size) {
                        Ok(fit) => {
                            if self.active.is_none() {
                                let id = self.alloc_id();
                                self.active = Some(Self::map(device, size, id));
                                self.allocations += 1;
                            }
                            frame.status = if size == desired {
                                ShadowStatus::Ready
                            } else {
                                ShadowStatus::Pending
                            };
                            frame.units_per_texel = Some(fit.world_units_per_texel);
                            frame.precision_limited =
                                fit.numeric_padding_world > fit.world_units_per_texel * 0.5;
                            frame.detail_limited = fit.world_units_per_texel * 3.
                                > geometry.smallest_feature()
                                || frame.precision_limited;
                            let packet = Packet {
                                matrix: fit.view_projection.to_cols_array(),
                                parameters: [
                                    1.,
                                    1. / fit.map_size as f32,
                                    (f64::from(settings.depth_bias_texels)
                                        * fit.world_units_per_texel
                                        / fit.depth_span)
                                        as f32,
                                    (f64::from(settings.normal_bias_texels)
                                        * fit.world_units_per_texel)
                                        as f32,
                                ],
                            };
                            self.write(queue, packet);
                            queue.write_buffer(
                                &self.dynamic_uniform,
                                0,
                                bytemuck::bytes_of(&packet),
                            );
                            let ts = timer.render(crate::profiler::GpuPass::Shadows);
                            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: Some("opaque Sun shadow depth"),
                                color_attachments: &[],
                                depth_stencil_attachment: Some(
                                    wgpu::RenderPassDepthStencilAttachment {
                                        view: &self.active.as_ref().unwrap().view,
                                        depth_ops: Some(wgpu::Operations {
                                            load: wgpu::LoadOp::Clear(1.),
                                            store: wgpu::StoreOp::Store,
                                        }),
                                        stencil_ops: None,
                                    },
                                ),
                                timestamp_writes: ts,
                                ..Default::default()
                            });
                            let mut trace =
                                debugger.as_ref().map(|_| frame_debugger::Trace::default());
                            frame.draw_calls += self.draw_shadow_groups(
                                &mut pass,
                                &geometry,
                                DepthView {
                                    slot: 0,
                                    frustum: None,
                                    excluded: request.sun_excluded,
                                },
                                trace.as_mut(),
                                None,
                            );
                            drop(pass);
                            if let (Some(builder), Some(trace)) = (debugger, trace) {
                                self.capture_shadow_pass(
                                    device,
                                    encoder,
                                    builder,
                                    &geometry,
                                    (
                                        frame_debugger::Pass::Shadow,
                                        self.active.as_ref().unwrap().size,
                                    ),
                                    trace,
                                );
                            }
                            self.enabled = true;
                            self.passes += 1;
                            frame.rendered = true;
                        }
                        Err(error) => {
                            frame.status = if error == ShadowFitError::EmptyBounds {
                                ShadowStatus::NoGeometry
                            } else {
                                ShadowStatus::InvalidCoverage
                            };
                            retire_slot(
                                &mut self.active,
                                &mut self.retiring,
                                queue,
                                request.context,
                            );
                        }
                    }
                }
            } else {
                retire_slot(&mut self.active, &mut self.retiring, queue, request.context);
            }
            if !self.enabled {
                self.write(
                    queue,
                    Packet {
                        matrix: Mat4::IDENTITY.to_cols_array(),
                        parameters: [0.; 4],
                    },
                );
            }
            frame.map_size = self.active.as_ref().map_or(0, |m| m.size);
        }

        self.sync_sample_bind(device);
        (frame.live_bytes, frame.retiring_bytes) = self.bytes();
        frame.allocations = self.allocations;
        frame.passes = self.passes;
        frame.uniform_uploads = self.uniform_uploads;
        frame.pending = self.retiring.is_some()
            || self.csm_retiring.is_some()
            || self.atlas_retiring.is_some()
            || frame.status == ShadowStatus::Pending;
        if frame.pending {
            request.context.request_repaint();
        }
        self.frame = frame;
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::lighting_gpu::PackedLighting;
    use crate::material_gpu::BindingKey;
    use rot_assets::{Texture, TextureMip, TextureRole};
    use rot_scene::{
        AlphaMode, Ambient, BackgroundColor, DisplayProfile, Light, LightKind, Lighting,
        LocalShadow, ShadowQuality, SunShadow,
    };
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    #[ignore = "requires GPU Vulkan adapter"]
    #[test]
    fn csm_and_local_shadow_atlas_gpu_probe() {
        let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
        configure_setup(&mut setup);
        let instance = wgpu::Instance::new(setup.instance_descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("Vulkan adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
                .expect("Vulkan device");
        let (device, queue) = (&device, &queue);
        let mut r = Resources::new(device, queue, COLOR, 1);
        r.enable_hdr(device, 1);
        let mut resources = egui_wgpu::CallbackResources::default();
        resources.insert(r);
        let context = egui::Context::default();

        let width = 320_u32;
        let height = 240_u32;

        let make_instance = |model: Mat4, base_color: [f32; 4], pbr_map_w: f32| Instance {
            model: model.to_cols_array_2d(),
            normal: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
            color: [1.; 4],
            base_color,
            response: [1., 0.9, 0., 0.],
            emission_color: [0.; 4],
            uv_transform: [1., 1., 0., 0.],
            pbr_params: [0., 1., 1., 1.],
            pbr_maps: [0., 0., 0., pbr_map_w],
        };

        let opaque_group = |instances: Vec<Instance>| {
            let count = instances.len() as u32;
            DrawGroup {
                alpha_mode: AlphaMode::Opaque,
                double_sided: false,
                key: None,
                primitive: None,
                binding: BindingKey::default(),
                texture: None,
                roughness: None,
                metallic: None,
                normal: None,
                emissive: None,
                occlusion: None,
                layers: Default::default(),
                layer_normals: Default::default(),
                mesh: None,
                range: 0..count,
                visible_range: 0..count,
                lod_bounds: None,
                occluder_hint: Default::default(),
                instances,
                casts_shadows: true,
                fade: Default::default(),
                terrain: None,
            }
        };

        let project_pixel = |vp: Mat4, world: Vec3| -> (usize, usize) {
            let clip = vp * world.extend(1.0);
            let ndc = clip.truncate() / clip.w;
            assert!(
                ndc.x.abs() <= 0.99 && ndc.y.abs() <= 0.99 && ndc.z >= 0.0 && ndc.z <= 1.0,
                "world point {world:?} out of view: ndc={ndc:?}"
            );
            let px = ((ndc.x * 0.5 + 0.5) * width as f32).clamp(0.0, (width - 1) as f32) as usize;
            let py = ((0.5 - ndc.y * 0.5) * height as f32).clamp(0.0, (height - 1) as f32) as usize;
            (px, py)
        };
        let sample = |bytes: &[u8], (x, y): (usize, usize)| -> u16 {
            let off = (y * width as usize + x) * 4;
            u16::from(bytes[off]) + u16::from(bytes[off + 1]) + u16::from(bytes[off + 2])
        };

        let render_once = |resources: &mut egui_wgpu::CallbackResources,
                           view: Mat4,
                           proj: Mat4,
                           eye: Vec3,
                           packed: &PackedLighting,
                           sun_shadow: Option<SunShadow>,
                           groups: Vec<DrawGroup>| {
            context
                .run_pass(egui::RawInput::default(), |_| {})
                .drop_without_applying_deltas();
            let cb = SceneCallback {
                motion: None,
                flares: None,
                underwater: None,
                velocity: None,
                particles: None,
                background: Some(BackgroundColor::new([0., 0., 0.]).unwrap()),
                skin_matrices: Vec::new(),
                sky: None,
                sky_image: None,
                reflection_probes: Default::default(),
                light_probes: Default::default(),
                baked_lighting: Default::default(),
                fog: None,
                post_process: None,
                post_extras: Default::default(),
                shading_mode: ShadingMode::Lit,
                screen_color: None,
                camera: (proj * view).to_cols_array(),
                inv_camera: (proj * view).inverse().to_cols_array(),
                cluster_camera: ClusterCamera::from_matrices(view, proj),
                camera_view: view.to_cols_array(),
                camera_projection: proj.to_cols_array(),
                show_editor_grid: false,
                camera_eye_mode: eye.extend(1.0).to_array(),
                display: DisplayProfile::SurfaceHdr { exposure_stops: 0. },
                lighting: packed.clone(),
                groups,
                size: egui::vec2(width as f32, height as f32),
                cpu_us: 0.,
                culled_objects: 0,
                shadow: sun_shadow,
                context: context.clone(),
                receipt: FrameReceipt::default(),
                prepared: AtomicBool::new(false),
                debug_lines: None,
                quality: Default::default(),
                fixed_size: None,
                shadow_distance: None,
                wind: [0.0; 4],
            };
            let bytes = selection_probe::render_sized(
                device,
                queue,
                resources,
                &cb,
                COLOR,
                [width, height],
            );
            let frame = resources
                .get::<Resources>()
                .unwrap()
                .primary()
                .shadows
                .frame;
            (bytes, frame)
        };

        // --- A. 4-cascade CSM across near, mid, and far depths ---
        let mut sun_lights = BTreeMap::new();
        let mut sun = Light::directional(None);
        sun.intensity = 2.0;
        // Tilt +Y incoming light toward +X so pillars at x=0 cast shadows toward -X.
        sun.transform.rotation = [
            -std::f32::consts::FRAC_PI_2,
            0.0,
            -std::f32::consts::FRAC_PI_4,
        ];
        sun_lights.insert("sun".into(), sun);
        let sun_packed = PackedLighting::try_pack(&Lighting::Authored {
            ambient: Ambient {
                color: [1.0; 3],
                intensity: 0.03,
            },
            lights: sun_lights,
        })
        .unwrap();

        let eye_csm = Vec3::new(0.0, 6.0, 4.0);
        let view_csm = Mat4::look_at_rh(eye_csm, Vec3::new(0.0, 0.0, -20.0), Vec3::Y);
        let proj_csm = Mat4::perspective_rh(
            55.0_f32.to_radians(),
            width as f32 / height as f32,
            0.5,
            200.0,
        );
        let vp_csm = proj_csm * view_csm;

        let csm_groups = vec![opaque_group(vec![
            make_instance(
                Mat4::from_scale_rotation_translation(
                    Vec3::new(30.0, 0.2, 90.0),
                    Quat::IDENTITY,
                    Vec3::new(0.0, -0.1, -35.0),
                ),
                [1., 1., 1., 0.],
                -1.0,
            ),
            // Near pillar (~10m)
            make_instance(
                Mat4::from_scale_rotation_translation(
                    Vec3::new(1.0, 2.4, 2.0),
                    Quat::IDENTITY,
                    Vec3::new(0.0, 1.2, -4.5),
                ),
                [1., 1., 1., 0.],
                -1.0,
            ),
            // Mid pillar (~25m)
            make_instance(
                Mat4::from_scale_rotation_translation(
                    Vec3::new(1.5, 3.6, 3.0),
                    Quat::IDENTITY,
                    Vec3::new(0.0, 1.8, -20.0),
                ),
                [1., 1., 1., 0.],
                -1.0,
            ),
            // Far pillar (~54m)
            make_instance(
                Mat4::from_scale_rotation_translation(
                    Vec3::new(2.5, 5.0, 4.0),
                    Quat::IDENTITY,
                    Vec3::new(0.0, 2.5, -50.0),
                ),
                [1., 1., 1., 0.],
                -1.0,
            ),
        ])];
        let sun_settings = SunShadow {
            enabled: true,
            quality: ShadowQuality::Standard,
            depth_bias_texels: 1.0,
            normal_bias_texels: 1.0,
            softness: 0.0,
        };
        let (img_csm, frame_csm) = render_once(
            &mut resources,
            view_csm,
            proj_csm,
            eye_csm,
            &sun_packed,
            Some(sun_settings),
            csm_groups,
        );
        let csm_flags = resources
            .get::<Resources>()
            .unwrap()
            .primary()
            .shadows
            .current_csm
            .csm_flags;
        assert!(frame_csm.rendered && frame_csm.passes >= 1);
        assert_eq!(csm_flags[1], 4.0);
        for (label, z, sx, lx) in [
            ("near", -4.5_f32, -1.1_f32, 2.2_f32),
            ("mid", -20.0, -1.6, 3.0),
            ("far", -50.0, -2.3, 4.0),
        ] {
            let dark = sample(&img_csm, project_pixel(vp_csm, Vec3::new(sx, 0.0, z)));
            let bright = sample(&img_csm, project_pixel(vp_csm, Vec3::new(lx, 0.0, z)));
            assert!(
                bright > dark + 60,
                "CSM {label} depth must shadow behind pillar (dark={dark}, bright={bright})"
            );
        }

        // --- B. Spot shadow atlas + runtime disable toggle ---
        let mut spot_light = Light::spot(None);
        spot_light.transform.translation = [0.0, 3.5, 0.0];
        spot_light.transform.rotation = [-std::f32::consts::FRAC_PI_2, 0.0, 0.0];
        spot_light.intensity = 4.0;
        spot_light.color = [1.0; 3];
        spot_light.kind = LightKind::Spot {
            range: 12.0,
            inner_degrees: 15.0,
            outer_degrees: 40.0,
            shadow: LocalShadow {
                enabled: true,
                depth_bias_texels: 0.25,
                normal_bias_texels: 0.0,
                softness: 0.0,
            },
        };
        let make_spot_packed = |shadow_enabled: bool| {
            let mut l = spot_light.clone();
            if let LightKind::Spot { shadow, .. } = &mut l.kind {
                shadow.enabled = shadow_enabled;
            }
            let mut lights = BTreeMap::new();
            lights.insert("spot".into(), l);
            PackedLighting::try_pack(&Lighting::Authored {
                ambient: Ambient {
                    color: [0.0; 3],
                    intensity: 0.0,
                },
                lights,
            })
            .unwrap()
        };

        let eye_local = Vec3::new(0.0, 6.0, 5.5);
        let view_local = Mat4::look_at_rh(eye_local, Vec3::ZERO, Vec3::Y);
        let proj_local = Mat4::perspective_rh(
            48.0_f32.to_radians(),
            width as f32 / height as f32,
            0.2,
            50.0,
        );
        let vp_local = proj_local * view_local;

        let make_spot_groups = || {
            vec![opaque_group(vec![
                make_instance(
                    Mat4::from_scale_rotation_translation(
                        Vec3::new(10.0, 0.2, 10.0),
                        Quat::IDENTITY,
                        Vec3::new(0.0, -0.1, 0.0),
                    ),
                    [1., 1., 1., 0.],
                    -1.0,
                ),
                make_instance(
                    Mat4::from_scale_rotation_translation(
                        Vec3::new(1.2, 0.3, 1.2),
                        Quat::IDENTITY,
                        Vec3::new(-0.4, 1.6, 0.0),
                    ),
                    [1., 1., 1., 0.],
                    -1.0,
                ),
            ])]
        };
        let (img_spot_on, _) = render_once(
            &mut resources,
            view_local,
            proj_local,
            eye_local,
            &make_spot_packed(true),
            None,
            make_spot_groups(),
        );
        let spot_shadow_px = project_pixel(vp_local, Vec3::new(-0.74, 0.0, 0.0));
        let spot_lit_px = project_pixel(vp_local, Vec3::new(1.0, 0.0, 0.0));
        let spot_dark = sample(&img_spot_on, spot_shadow_px);
        let spot_bright = sample(&img_spot_on, spot_lit_px);
        assert!(
            spot_bright > spot_dark + 80,
            "Spot shadow must darken behind occluder (dark={spot_dark}, bright={spot_bright})"
        );
        let (img_spot_off, _) = render_once(
            &mut resources,
            view_local,
            proj_local,
            eye_local,
            &make_spot_packed(false),
            None,
            make_spot_groups(),
        );
        let spot_unshadowed = sample(&img_spot_off, spot_shadow_px);
        assert!(
            spot_unshadowed > spot_dark + 80,
            "Disabling spot shadow must restore light (dark={spot_dark}, off={spot_unshadowed})"
        );

        // --- C. Point light 6-face atlas across multiple cubemap faces ---
        let mut pt = Light::point(None);
        pt.transform.translation = [0.0, 1.5, 0.0];
        pt.intensity = 4.0;
        pt.color = [1.0; 3];
        pt.kind = LightKind::Point {
            range: 10.0,
            shadow: LocalShadow {
                enabled: true,
                depth_bias_texels: 0.25,
                normal_bias_texels: 0.0,
                softness: 0.0,
            },
        };
        let mut pt_lights = BTreeMap::new();
        pt_lights.insert("pt".into(), pt);
        let pt_packed = PackedLighting::try_pack(&Lighting::Authored {
            ambient: Ambient {
                color: [0.0; 3],
                intensity: 0.0,
            },
            lights: pt_lights,
        })
        .unwrap();

        let eye_pt = Vec3::new(0.0, 11.0, 6.0);
        let view_pt = Mat4::look_at_rh(eye_pt, Vec3::new(0.0, 0.0, -1.0), Vec3::Y);
        let proj_pt = Mat4::perspective_rh(
            48.0_f32.to_radians(),
            width as f32 / height as f32,
            0.2,
            50.0,
        );
        let vp_pt = proj_pt * view_pt;
        let pt_groups = vec![opaque_group(vec![
            make_instance(
                Mat4::from_scale_rotation_translation(
                    Vec3::new(12.0, 0.2, 12.0),
                    Quat::IDENTITY,
                    Vec3::new(0.0, -0.1, 0.0),
                ),
                [1., 1., 1., 0.],
                -1.0,
            ),
            // +X face occluder
            make_instance(
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.6, 1.5, 1.0),
                    Quat::IDENTITY,
                    Vec3::new(1.2, 0.75, 0.0),
                ),
                [1., 1., 1., 0.],
                -1.0,
            ),
            // -Z face occluder
            make_instance(
                Mat4::from_scale_rotation_translation(
                    Vec3::new(1.0, 1.5, 0.6),
                    Quat::IDENTITY,
                    Vec3::new(0.0, 0.75, -1.2),
                ),
                [1., 1., 1., 0.],
                -1.0,
            ),
        ])];
        let (img_pt, _) = render_once(
            &mut resources,
            view_pt,
            proj_pt,
            eye_pt,
            &pt_packed,
            None,
            pt_groups,
        );
        let pt_dark_px = sample(&img_pt, project_pixel(vp_pt, Vec3::new(2.4, 0.0, 0.0)));
        let pt_dark_nz = sample(&img_pt, project_pixel(vp_pt, Vec3::new(0.0, 0.0, -3.6)));
        let pt_lit_nx = sample(&img_pt, project_pixel(vp_pt, Vec3::new(-2.0, 0.0, 0.0)));
        let pt_lit_pz = sample(&img_pt, project_pixel(vp_pt, Vec3::new(0.0, 0.0, 2.0)));
        assert!(
            pt_lit_nx > pt_dark_px + 60 && pt_lit_pz > pt_dark_nz + 60,
            "Point cubemap faces must cast shadows (+X dark={pt_dark_px}, -X lit={pt_lit_nx}, -Z dark={pt_dark_nz}, +Z lit={pt_lit_pz})"
        );

        // --- D. Alpha Mask cutout vs Blend exclusion in local shadow atlas ---
        let cutout = Arc::new(Texture {
            sampling: Default::default(),
            role: TextureRole::BaseColor,
            format: rot_assets::TextureFormat::for_role(TextureRole::BaseColor),
            width: 2,
            height: 2,
            mips: vec![
                TextureMip {
                    width: 2,
                    height: 2,
                    bytes: vec![
                        255, 255, 255, 255, 255, 255, 255, 0, 255, 255, 255, 255, 255, 255, 255, 0,
                    ],
                },
                TextureMip {
                    width: 1,
                    height: 1,
                    bytes: vec![255, 255, 255, 128],
                },
            ],
        });
        let quad_mesh = Arc::new(
            rot_assets::parse_obj(
                b"v -1 1.5 -0.5\nv 1 1.5 -0.5\nv 1 1.5 0.5\nv -1 1.5 0.5\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
            )
            .unwrap(),
        );
        let mask_key = BindingKey {
            texture: Some("cutout-tex".into()),
            sampling: 2,
            ..Default::default()
        };
        let make_cutout_groups = |mode: AlphaMode| {
            let pbr_w = if mode == AlphaMode::Mask { 0.5 } else { -2.0 };
            vec![
                opaque_group(vec![make_instance(
                    Mat4::from_scale_rotation_translation(
                        Vec3::new(10.0, 0.2, 10.0),
                        Quat::IDENTITY,
                        Vec3::new(0.0, -0.1, 0.0),
                    ),
                    [1., 1., 1., 0.],
                    -1.0,
                )]),
                DrawGroup {
                    alpha_mode: mode,
                    double_sided: true,
                    key: Some("cutout-quad".into()),
                    primitive: None,
                    binding: mask_key.clone(),
                    texture: Some(Arc::clone(&cutout)),
                    roughness: None,
                    metallic: None,
                    normal: None,
                    emissive: None,
                    occlusion: None,
                    layers: Default::default(),
                    layer_normals: Default::default(),
                    mesh: Some(Arc::clone(&quad_mesh)),
                    range: 1..2,
                    visible_range: 1..2,
                    lod_bounds: None,
                    occluder_hint: Default::default(),
                    instances: vec![make_instance(Mat4::IDENTITY, [1., 1., 1., 0.], pbr_w)],
                    casts_shadows: true,
                    fade: Default::default(),
                    terrain: None,
                },
            ]
        };
        let spot_on_packed = make_spot_packed(true);
        let (img_mask, _) = render_once(
            &mut resources,
            view_local,
            proj_local,
            eye_local,
            &spot_on_packed,
            None,
            make_cutout_groups(AlphaMode::Mask),
        );
        let left_floor = sample(
            &img_mask,
            project_pixel(vp_local, Vec3::new(-0.8, 0.0, 0.0)),
        );
        let right_floor = sample(&img_mask, project_pixel(vp_local, Vec3::new(0.8, 0.0, 0.0)));
        assert!(
            right_floor > left_floor + 60,
            "Spot atlas Mask opaque half must shadow (left={left_floor}) while discarded half stays lit (right={right_floor})"
        );
        let (img_blend, _) = render_once(
            &mut resources,
            view_local,
            proj_local,
            eye_local,
            &spot_on_packed,
            None,
            make_cutout_groups(AlphaMode::Blend),
        );
        let blend_left = sample(
            &img_blend,
            project_pixel(vp_local, Vec3::new(-0.8, 0.0, 0.0)),
        );
        assert!(
            blend_left > left_floor + 60,
            "Spot atlas must exclude Blend casters (left={left_floor}, blend_left={blend_left})"
        );

        // --- E. Combined 60-frame timing pass (4-cascade CSM + Spot + Point) ---
        let mut all_lights = BTreeMap::new();
        let mut sun2 = Light::directional(None);
        sun2.intensity = 2.0;
        sun2.transform.rotation = [
            -std::f32::consts::FRAC_PI_2,
            0.0,
            -std::f32::consts::FRAC_PI_4,
        ];
        all_lights.insert("sun".into(), sun2);
        all_lights.insert("spot".into(), spot_light);
        let mut pt2 = Light::point(None);
        pt2.transform.translation = [2.0, 1.5, 0.0];
        pt2.intensity = 3.0;
        pt2.kind = LightKind::Point {
            range: 8.0,
            shadow: LocalShadow {
                enabled: true,
                ..Default::default()
            },
        };
        all_lights.insert("pt".into(), pt2);
        let all_packed = PackedLighting::try_pack(&Lighting::Authored {
            ambient: Ambient {
                color: [1.0; 3],
                intensity: 0.03,
            },
            lights: all_lights,
        })
        .unwrap();
        let make_bench_groups = || {
            vec![opaque_group(vec![
                make_instance(
                    Mat4::from_scale_rotation_translation(
                        Vec3::new(30.0, 0.2, 90.0),
                        Quat::IDENTITY,
                        Vec3::new(0.0, -0.1, -35.0),
                    ),
                    [1., 1., 1., 0.],
                    -1.0,
                ),
                make_instance(
                    Mat4::from_scale_rotation_translation(
                        Vec3::new(1.0, 2.4, 2.0),
                        Quat::IDENTITY,
                        Vec3::new(0.0, 1.2, -1.0),
                    ),
                    [1., 1., 1., 0.],
                    -1.0,
                ),
            ])]
        };
        let _ = render_once(
            &mut resources,
            view_csm,
            proj_csm,
            eye_csm,
            &all_packed,
            Some(sun_settings),
            make_bench_groups(),
        );
        let mut frame_ms = Vec::with_capacity(60);
        for _ in 0..60 {
            let t0 = Instant::now();
            let _ = render_once(
                &mut resources,
                view_csm,
                proj_csm,
                eye_csm,
                &all_packed,
                Some(sun_settings),
                make_bench_groups(),
            );
            frame_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        frame_ms.sort_by(f64::total_cmp);
        let p50 = frame_ms[frame_ms.len() / 2];
        let p95 = frame_ms[((frame_ms.len() * 95) / 100).min(frame_ms.len() - 1)];
        eprintln!(
            "GPU probe: csm_and_local_shadow_atlas_gpu_probe passed (CSM 4-cascade + Spot + Point 6-face + Mask/Blend 60f p50={p50:.3} ms p95={p95:.3} ms)"
        );
    }

    #[test]
    #[ignore = "requires GPU Vulkan adapter"]
    fn gpu_skinning_probe() {
        let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
        configure_setup(&mut setup);
        let instance = wgpu::Instance::new(setup.instance_descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("Vulkan adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
                .expect("Vulkan device");
        let (device, queue) = (&device, &queue);
        let mut r = Resources::new(device, queue, COLOR, 1);
        r.enable_hdr(device, 1);
        let mut resources = egui_wgpu::CallbackResources::default();
        resources.insert(r);
        let context = egui::Context::default();

        // Single quad in bind pose around X in [-0.6, 0.6], Y = 1.5, Z in [-0.6, 0.6],
        // skinned 100% to bone 1. Moving bone 1 to +X = +2.5 must move rendered color pixels,
        // cast directional shadow, and selection outline from X=0 to X=+2.5.
        let mut quad = rot_assets::parse_obj(
            b"v -0.6 1.5 -0.6\nv 0.6 1.5 -0.6\nv 0.6 1.5 0.6\nv -0.6 1.5 0.6\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
        )
        .unwrap();
        quad.skin_joints = Some(vec![[1, 0, 0, 0]; quad.vertices.len()]);
        quad.skin_weights = Some(vec![[1.0, 0.0, 0.0, 0.0]; quad.vertices.len()]);
        let quad = Arc::new(quad);

        let mut floor_inst = Instance {
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(12.0, 0.2, 12.0),
                Quat::IDENTITY,
                Vec3::new(0.0, -0.1, 0.0),
            )
            .to_cols_array_2d(),
            normal: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
            color: [1.0; 4],
            base_color: [1.0, 1.0, 1.0, 0.0],
            response: [1.0, 0.9, 0.0, 0.0],
            emission_color: [0.0; 4],
            uv_transform: [1.0, 1.0, 0.0, 0.0],
            pbr_params: [0.0, 1.0, 1.0, 1.0],
            pbr_maps: [0.0, 0.0, 0.0, -1.0],
        };
        floor_inst.normal[0][3] = f32::from_bits(0);
        floor_inst.normal[1][3] = f32::from_bits(0);

        let mut skinned_inst = Instance {
            model: Mat4::IDENTITY.to_cols_array_2d(),
            normal: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
            color: [0.2, 0.9, 0.3, 1.0],
            base_color: [0.2, 0.9, 0.3, 0.35],
            response: [1.0, 0.5, 0.0, 1.0],
            emission_color: [0.0; 4],
            uv_transform: [1.0, 1.0, 0.0, 0.0],
            pbr_params: [0.0, 1.0, 1.0, 1.0],
            pbr_maps: [0.0, 0.0, 0.0, -1.0],
        };
        skinned_inst.normal[0][3] = f32::from_bits(0);
        skinned_inst.normal[1][3] = f32::from_bits(2);

        let skin_matrices = vec![
            Mat4::IDENTITY,
            Mat4::from_translation(Vec3::new(2.5, 0.0, 0.0)),
        ];

        let mut sun = Light::directional(None);
        sun.intensity = 3.0;
        sun.transform.rotation = [-0.95, 0.0, 0.0];
        let packed = PackedLighting::try_pack(&Lighting::Authored {
            ambient: Ambient {
                color: [1.0; 3],
                intensity: 0.02,
            },
            lights: BTreeMap::from([("sun".into(), sun)]),
        })
        .unwrap();

        let width = 320_u32;
        let height = 240_u32;
        let eye = Vec3::new(1.25, 4.5, 5.0);
        let view = Mat4::look_at_rh(eye, Vec3::new(1.25, 0.25, 0.0), Vec3::Y);
        let proj =
            Mat4::perspective_rh(45_f32.to_radians(), width as f32 / height as f32, 0.1, 50.0);
        let vp = proj * view;

        let groups = vec![
            DrawGroup {
                alpha_mode: AlphaMode::Opaque,
                double_sided: false,
                key: None,
                primitive: None,
                binding: BindingKey::default(),
                texture: None,
                roughness: None,
                metallic: None,
                normal: None,
                emissive: None,
                occlusion: None,
                layers: Default::default(),
                layer_normals: Default::default(),
                mesh: None,
                range: 0..1,
                visible_range: 0..1,
                lod_bounds: None,
                occluder_hint: Default::default(),
                instances: vec![floor_inst],
                casts_shadows: true,
                fade: Default::default(),
                terrain: None,
            },
            DrawGroup {
                alpha_mode: AlphaMode::Opaque,
                double_sided: true,
                key: Some("skinned-quad".into()),
                primitive: None,
                binding: BindingKey::default(),
                texture: None,
                roughness: None,
                metallic: None,
                normal: None,
                emissive: None,
                occlusion: None,
                layers: Default::default(),
                layer_normals: Default::default(),
                mesh: Some(quad),
                range: 1..2,
                visible_range: 1..2,
                lod_bounds: None,
                occluder_hint: Default::default(),
                instances: vec![skinned_inst],
                casts_shadows: true,
                fade: Default::default(),
                terrain: None,
            },
        ];

        let mut run_probe = |display: DisplayProfile| {
            context
                .run_pass(egui::RawInput::default(), |_| {})
                .drop_without_applying_deltas();
            let cb = SceneCallback {
                motion: None,
                flares: None,
                underwater: None,
                velocity: None,
                fixed_size: None,
                particles: None,
                background: Some(BackgroundColor::new([0., 0., 0.]).unwrap()),
                skin_matrices: skin_matrices.clone(),
                sky: None,
                sky_image: None,
                reflection_probes: Default::default(),
                light_probes: Default::default(),
                baked_lighting: Default::default(),
                fog: None,
                post_process: None,
                post_extras: Default::default(),
                shading_mode: ShadingMode::Lit,
                screen_color: None,
                inv_camera: vp.inverse().to_cols_array(),
                show_editor_grid: false,
                groups: groups.clone(),
                camera: vp.to_cols_array(),
                cluster_camera: ClusterCamera::from_matrices(view, proj),
                camera_view: view.to_cols_array(),
                camera_projection: proj.to_cols_array(),
                camera_eye_mode: eye.extend(1.0).to_array(),
                display,
                lighting: packed.clone(),
                size: egui::vec2(width as f32, height as f32),
                cpu_us: 0.,
                culled_objects: 0,
                shadow: Some(SunShadow {
                    enabled: true,
                    ..SunShadow::default()
                }),
                context: context.clone(),
                receipt: FrameReceipt::default(),
                prepared: AtomicBool::new(false),
                debug_lines: None,
                quality: Default::default(),
                shadow_distance: None,
                wind: [0.0; 4],
            };
            selection_probe::render_sized(
                device,
                queue,
                &mut resources,
                &cb,
                COLOR,
                [width, height],
            )
        };

        let sample_rgb = |pixels: &[u8], world: Vec3| -> [u8; 3] {
            let clip = vp * world.extend(1.0);
            let ndc = clip.truncate() / clip.w;
            let px = ((ndc.x * 0.5 + 0.5) * width as f32) as usize;
            let py = ((0.5 - ndc.y * 0.5) * height as f32) as usize;
            let off = (py * width as usize + px) * 4;
            [pixels[off], pixels[off + 1], pixels[off + 2]]
        };

        // Run in HDR mode (first frame settles shadows/assets, second reads settled output).
        let hdr = DisplayProfile::SurfaceHdr {
            exposure_stops: 0.0,
        };
        let _ = run_probe(hdr);
        let img = run_probe(hdr);
        // Posed quad center at (2.5, 1.5, 0.0) should show green-tinted skinned geometry,
        // while bind-pose (0.0, 1.5, 0.0) sees lit floor and shadow at (2.5, 0.0, -1.07).
        let posed_rgb = sample_rgb(&img, Vec3::new(2.5, 1.5, 0.0));
        let bind_floor_rgb = sample_rgb(&img, Vec3::new(0.0, 0.0, -1.07));
        let posed_shadow_rgb = sample_rgb(&img, Vec3::new(2.5, 0.0, -1.07));
        assert!(
            i32::from(posed_rgb[1]) > i32::from(posed_rgb[0]) + 20
                && i32::from(posed_rgb[1]) > i32::from(posed_rgb[2]) + 20,
            "Skinned quad did not render at posed X=+2.5: posed_rgb={posed_rgb:?}"
        );
        assert!(
            i32::from(bind_floor_rgb[0]) > i32::from(posed_shadow_rgb[0]) + 40
                && i32::from(bind_floor_rgb[2]) > i32::from(posed_shadow_rgb[2]) + 40,
            "Skinned quad shadow must darken posed floor (bind_floor={bind_floor_rgb:?}, posed_shadow={posed_shadow_rgb:?})"
        );
        // Verify Rot red selection outline halo appears around the posed edge at X=+3.1, not bind pose X=+0.6.
        let mut red_outline_posed = false;
        let clip_edge = vp * Vec3::new(3.1, 1.5, 0.0).extend(1.0);
        let ndc_edge = clip_edge.truncate() / clip_edge.w;
        let ex = ((ndc_edge.x * 0.5 + 0.5) * width as f32) as usize;
        let ey = ((0.5 - ndc_edge.y * 0.5) * height as f32) as usize;
        for dx in -5_isize..=5 {
            let x = (ex as isize + dx).clamp(0, width as isize - 1) as usize;
            let p = &img[(ey * width as usize + x) * 4..];
            if p[0] > 180 && p[1] < 90 && p[2] < 90 {
                red_outline_posed = true;
            }
        }
        assert!(
            red_outline_posed,
            "Selection outline halo did not track posed skinned edge at X=+3.1"
        );
        eprintln!(
            "GPU skinning probe HDR passed: posed={posed_rgb:?}, bind_floor={bind_floor_rgb:?}, posed_shadow={posed_shadow_rgb:?}"
        );
    }
}

/// The four cutout depth pipelines of one mask shader, by whether the mesh
/// has UVs and whether it is skinned. `normal` adds the mesh normal, which
/// a material's shadow pass reads.
fn mask_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    normal: bool,
) -> [[wgpu::RenderPipeline; 2]; 2] {
    let skin_attributes = wgpu::vertex_attr_array![4 => Uint16x4, 5 => Float32x4];
    let with_normal = [
        MESH_POSITION_ATTRIBUTE,
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: std::mem::offset_of!(Vertex, normal) as u64,
            shader_location: 1,
        },
        MESH_COLOR_ATTRIBUTE,
    ];
    let without_normal = [MESH_POSITION_ATTRIBUTE, MESH_COLOR_ATTRIBUTE];
    let mesh_attributes: &[wgpu::VertexAttribute] = if normal {
        &with_normal
    } else {
        &without_normal
    };
    [0_u64, size_of::<[f32; 2]>() as u64].map(|uv_stride| {
        [0_u64, size_of::<SkinVertex>() as u64].map(|skin_stride| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("retained cutout Sun depth pipeline"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(wgpu::VertexBufferLayout {
                            array_stride: size_of::<Vertex>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: mesh_attributes,
                        }),
                        Some(wgpu::VertexBufferLayout {
                            array_stride: uv_stride,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &wgpu::vertex_attr_array![2=>Float32x2],
                        }),
                        Some(wgpu::VertexBufferLayout {
                            array_stride: skin_stride,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &skin_attributes,
                        }),
                    ],
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        })
    })
}

/// A mask shader's pipelines: compiling on a worker, or settled. `None`
/// marks a source without an alpha function or one that failed, which
/// casts with the built-in cutout.
enum MaskSlot {
    Pending(Arc<OnceLock<Option<[[wgpu::RenderPipeline; 2]; 2]>>>),
    Ready(Option<[[wgpu::RenderPipeline; 2]; 2]>),
}

/// Shadow cutout pipelines for Mask materials whose shader declares
/// `alpha`, by source, shared by every view. Like the surface banks, a new
/// source compiles on a worker so no frame waits for it.
#[derive(Default)]
pub(super) struct MaskBanks {
    slots: BTreeMap<String, MaskSlot>,
    pub(super) workers: crate::GpuWorkers,
}

impl MaskBanks {
    /// Start compiling `source`'s shadow pipelines if it is new, and
    /// collect them once they are done. Returns whether it is still pending.
    pub fn ensure(
        &mut self,
        device: &wgpu::Device,
        shared: &ShadowGpuShared,
        source: &str,
        repaint: &egui::Context,
    ) -> bool {
        if let Some(slot) = self.slots.get_mut(source) {
            if let MaskSlot::Pending(cell) = slot {
                if let Some(pipelines) = cell.get() {
                    *slot = MaskSlot::Ready(pipelines.clone());
                } else if Arc::strong_count(cell) == 1 {
                    *slot = MaskSlot::Ready(None);
                }
            }
            return matches!(slot, MaskSlot::Pending(_));
        }
        if self.slots.len() >= 64 {
            self.slots.clear();
        }
        let Some(shader) = crate::material_shader::shadow_mask_shader(source) else {
            self.slots.insert(source.to_owned(), MaskSlot::Ready(None));
            return false;
        };
        let cell = Arc::new(OnceLock::new());
        let worker = {
            let cell = Arc::clone(&cell);
            let (device, layout, repaint) =
                (device.clone(), shared.mask_layout.clone(), repaint.clone());
            std::thread::Builder::new()
                .name("rot-shadow-mask".into())
                .spawn(move || {
                    let _ = cell.set(compile_mask(&device, &layout, &shader));
                    drop(cell);
                    repaint.request_repaint();
                })
        };
        let slot = match worker {
            Ok(worker) => {
                self.workers.track(worker);
                match cell.get() {
                    Some(pipelines) => MaskSlot::Ready(pipelines.clone()),
                    None => MaskSlot::Pending(cell),
                }
            }
            Err(_) => MaskSlot::Ready(
                crate::material_shader::shadow_mask_shader(source)
                    .and_then(|shader| compile_mask(device, &shared.mask_layout, &shader)),
            ),
        };
        let pending = matches!(slot, MaskSlot::Pending(_));
        self.slots.insert(source.to_owned(), slot);
        pending
    }

    /// The pipelines for `source`, once compiled. While they compile, those
    /// of the same shader with the nearest other switches, so a changed
    /// switch keeps the shadow it had.
    pub fn get(&self, source: &str) -> Option<&[[wgpu::RenderPipeline; 2]; 2]> {
        match self.slots.get(source)? {
            MaskSlot::Ready(pipelines) => pipelines.as_ref(),
            MaskSlot::Pending(_) => shader_variant::nearest(
                source,
                self.slots.iter().filter_map(|(known, slot)| match slot {
                    MaskSlot::Ready(Some(pipelines)) => Some((known.as_str(), pipelines)),
                    _ => None,
                }),
            ),
        }
    }

    /// How many sources the store holds.
    #[cfg(test)]
    pub fn sources(&self) -> usize {
        self.slots.len()
    }

    /// Promote all outstanding results. Workers may still be cleaning up.
    /// Returns whether any was still compiling.
    #[cfg(test)]
    pub fn finish_pending(&mut self) -> bool {
        let mut waited = false;
        for slot in self.slots.values_mut() {
            if let MaskSlot::Pending(cell) = slot {
                while cell.get().is_none() && Arc::strong_count(cell) > 1 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                *slot = MaskSlot::Ready(cell.get().cloned().flatten());
                waited = true;
            }
        }
        waited
    }
}

/// Check the composed module with Naga first, so a shader the checks
/// missed is logged and casts with the built-in cutout instead of raising
/// a device error.
fn compile_mask(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &str,
) -> Option<[[wgpu::RenderPipeline; 2]; 2]> {
    let module = wgpu::naga::front::wgsl::parse_str(shader)
        .map_err(|error| error.emit_to_string(shader))
        .and_then(|module| {
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .map(drop)
            .map_err(|error| error.emit_to_string(shader))
        });
    if let Err(error) = module {
        log::warn!("material shadow cutout: {error}");
        return None;
    }
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("material shadow cutout"),
        source: wgpu::ShaderSource::Wgsl(shader.into()),
    });
    Some(mask_pipelines(device, layout, &module, true))
}
