//! Fixed authored-diffuse uniform packet + clustered local-light storage packing.
use super::{light_layers, light_shapes};
use bytemuck::{Pod, Zeroable};
use glam::{EulerRot, Quat, Vec3};
use rot_scene::{Light, LightKind, Lighting, SceneError};
use wgpu::util::DeviceExt;

pub(super) const LIGHTING_BYTES: u64 = size_of::<LightingPacket>() as u64;
const LOCAL_LIGHTS: usize = rot_scene::MAX_POINT_LIGHTS;

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub(super) struct LocalLightGpu {
    pub position_range: [f32; 4],
    pub color_inv_range_sq: [f32; 4],
    pub spot_axis_outer: [f32; 4],
    /// x: spot inverse width for a spot, 0 for a point, and for an area light
    /// minus one more than the row of its shape (`light_shapes`). y: shadow
    /// slot (-1 for none). z: a spot's outer cos, or 2 and the row of its
    /// cookie (`light_cookies`), or 2 for an area light with one shadow tile.
    pub params: [f32; 3],
    /// Bit `n`: objects on layer `n` get no light from it (`light_layers`).
    pub excluded_layers: u32,
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct PointPacket {
    pub position_inverse_range_squared: [f32; 4],
    pub color_intensity: [f32; 4],
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct LightingPacket {
    /// x:legacy/authored, y:enabled local count, z:enabled sun, w:has spots.
    pub mode_counts: [u32; 4],
    pub ambient: [f32; 4],
    pub direction_to_light: [f32; 4],
    pub directional_color_intensity: [f32; 4],
    pub points: [PointPacket; LOCAL_LIGHTS],
    /// Local +Z (toward the spot source) and squared chord at the outer edge.
    pub spot_cones: [[f32; 4]; LOCAL_LIGHTS],
    /// The layers each of `points` leaves out, for the Legacy SDR shader.
    pub point_excluded_layers: [u32; LOCAL_LIGHTS],
    /// x: the layers the Sun leaves out; yzw are zero.
    pub sun_excluded_layers: [u32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LocalShadowCaster {
    pub light_index: usize,
    /// One tile around `incoming_axis`, against a point's six.
    pub is_spot: bool,
    pub position: Vec3,
    pub incoming_axis: Vec3,
    pub range: f32,
    pub outer_degrees: f32,
    pub depth_bias_texels: f32,
    pub normal_bias_texels: f32,
    pub softness: f32,
    /// Objects on these layers cast no shadow from it.
    pub excluded_layers: u32,
}

/// The lighting group's binding for the project's Shader Values.
pub(super) const SHARED_BINDING: u32 = 15;
/// One row of four numbers per Shader Value, in the project's order.
pub(super) type SharedRows = [[f32; 4]; rot_scene::shader_values::MAX_SHADER_VALUES];
pub(super) const SHARED_BYTES: u64 = size_of::<SharedRows>() as u64;

#[derive(Clone, Debug)]
pub(super) struct PackedLighting {
    pub uniform: LightingPacket,
    /// What each Shader Value holds in this view; zero while no material
    /// drawn reads one.
    pub shared_values: SharedRows,
    pub local_lights: Vec<LocalLightGpu>,
    pub local_shadow_casters: Vec<LocalShadowCaster>,
    pub shapes: light_shapes::Shapes,
    /// The Light 2Ds of the view, once its draws are known; none while it
    /// draws no Lit sprite.
    pub lights_2d: Option<std::sync::Arc<crate::lights_2d::ViewLights2d>>,
    /// Places in `local_lights` of the lights with Light Shafts on.
    pub shaft_lights: Vec<u32>,
}

fn pack_spot_cone(rotation: [f32; 3], inner_degrees: f32, outer_degrees: f32) -> (Vec3, f32, f32) {
    let axis = incoming_direction(rotation);
    let chord_squared = |degrees: f32| 4.0 * (0.5 * f64::from(degrees).to_radians()).sin().powi(2);
    let outer = chord_squared(outer_degrees);
    let width = outer - chord_squared(inner_degrees);
    let outer = (outer as f32).max(f32::MIN_POSITIVE);
    // A floor keeps nearly coincident cones finite. The
    // chord form avoids subtracting two cosines near one.
    let inverse_width = (width as f32)
        .max((outer * f32::EPSILON).max(f32::MIN_POSITIVE))
        .recip();
    (axis, outer, inverse_width)
}

pub(super) struct PackedLocalLight {
    pub gpu: LocalLightGpu,
    pub spot_cone: Option<[f32; 4]>,
    pub inv_range_sq: f32,
    pub inv_width: f32,
    /// Whether one tile holds it, along which axis and how wide.
    shadow_caster: Option<(bool, Vec3, f32, rot_scene::LocalShadow)>,
    /// The row of an area light's shape.
    shape: Option<LocalLightGpu>,
}

/// A spot's `params.z` is this and its cookie's row; without a cookie it is
/// its outer cos, at most one.
const COOKIE_ROW: f32 = 2.0;

/// Half the angle a one-sided area light's shadow covers, in degrees.
pub(super) const AREA_SHADOW_DEGREES: f32 = 75.0;

fn pack_area_light(light: &Light) -> Option<PackedLocalLight> {
    let LightKind::Area {
        shape,
        range,
        two_sided,
        shadow,
    } = &light.kind
    else {
        return None;
    };
    let color = Vec3::from(light.color) * light.intensity;
    let axis = incoming_direction(light.transform.rotation);
    // Range counts from the nearest point of the shape.
    let reach = range + shape.reach();
    let inv_range_sq = range.recip().powi(2);
    Some(PackedLocalLight {
        gpu: LocalLightGpu {
            position_range: Vec3::from(light.transform.translation)
                .extend(reach)
                .to_array(),
            color_inv_range_sq: color.extend(inv_range_sq).to_array(),
            spot_axis_outer: axis.extend(0.0).to_array(),
            params: [0.0, -1.0, if *two_sided { 0.0 } else { 2.0 }],
            excluded_layers: light_layers::excluded(light.affects_layers),
        },
        // The Legacy SDR shader draws a one-sided light as a wide spot and a
        // two-sided one as a point.
        spot_cone: (!two_sided).then(|| axis.extend(2.0).to_array()),
        inv_range_sq,
        inv_width: if *two_sided { 0.0 } else { 0.5 },
        shadow_caster: shadow
            .enabled
            .then_some((!two_sided, axis, AREA_SHADOW_DEGREES, *shadow)),
        shape: Some(light_shapes::area_row(&light.transform, shape, *two_sided)),
    })
}

pub(super) fn pack_local_light(light: &Light) -> PackedLocalLight {
    if let Some(area) = pack_area_light(light) {
        return area;
    }
    let color = (Vec3::from(light.color) * light.intensity).to_array();
    let (range, spot, shadow) = match light.kind {
        LightKind::Point { range, shadow } => (range, None, shadow),
        LightKind::Spot {
            range,
            inner_degrees,
            outer_degrees,
            shadow,
        } => {
            let (axis, outer_chord_sq, inverse_width) =
                pack_spot_cone(light.transform.rotation, inner_degrees, outer_degrees);
            let outer_cos = outer_degrees.to_radians().cos();
            (
                range,
                Some((
                    axis,
                    outer_chord_sq,
                    inverse_width,
                    outer_cos,
                    outer_degrees,
                )),
                shadow,
            )
        }
        LightKind::Area { .. } => unreachable!("packed above"),
        LightKind::Directional { .. } => unreachable!("caller checks local light kind"),
    };
    let inv_range_sq = range.recip().powi(2);
    let (spot_axis_outer, spot_inv_width, outer_cos, is_spot, outer_degrees) = match spot {
        Some((axis, outer_chord_sq, inverse_width, outer_cos, outer_deg)) => (
            axis.extend(outer_chord_sq).to_array(),
            inverse_width,
            outer_cos,
            true,
            outer_deg,
        ),
        None => ([0.0; 4], 0.0, 0.0, false, 0.0),
    };
    let [px, py, pz] = light.transform.translation;
    let gpu = LocalLightGpu {
        position_range: [px, py, pz, range],
        color_inv_range_sq: [color[0], color[1], color[2], inv_range_sq],
        spot_axis_outer,
        params: [spot_inv_width, -1.0, outer_cos],
        excluded_layers: light_layers::excluded(light.affects_layers),
    };
    PackedLocalLight {
        gpu,
        spot_cone: spot.map(|_| spot_axis_outer),
        inv_range_sq,
        inv_width: spot_inv_width,
        shadow_caster: shadow.enabled.then(|| {
            let axis = if is_spot {
                Vec3::from_slice(&spot_axis_outer[..3])
            } else {
                Vec3::Y
            };
            (is_spot, axis, outer_degrees, shadow)
        }),
        shape: None,
    }
}

impl LightingPacket {
    pub fn legacy() -> Self {
        Self::zeroed()
    }

    pub fn authored_dark() -> Self {
        Self {
            mode_counts: [1, 0, 0, 0],
            ..Self::zeroed()
        }
    }

    /// Ingestion validation is primary. Recheck this at-most-four-local-light input
    /// because public viewport callers can bypass validated Session/Content.
    #[cfg(test)]
    pub fn try_pack(lighting: &Lighting) -> Result<Self, SceneError> {
        lighting.validate()?;
        let Lighting::Authored { ambient, lights } = lighting else {
            return Ok(Self::legacy());
        };
        let mut packet = Self::authored_dark();
        packet.ambient[..3]
            .copy_from_slice(&(Vec3::from(ambient.color) * ambient.intensity).to_array());
        for light in lights.values().filter(|light| light.enabled) {
            let color = (Vec3::from(light.color) * light.intensity).to_array();
            match light.kind {
                LightKind::Directional { .. } => {
                    let incoming = incoming_direction(light.transform.rotation);
                    packet.direction_to_light[..3].copy_from_slice(&incoming.to_array());
                    packet.directional_color_intensity[..3].copy_from_slice(&color);
                    packet.sun_excluded_layers[0] = light_layers::excluded(light.affects_layers);
                    packet.mode_counts[2] = 1;
                }
                LightKind::Point { .. } | LightKind::Spot { .. } | LightKind::Area { .. } => {
                    let index = packet.mode_counts[1] as usize;
                    let packed = pack_local_light(light);
                    let point = &mut packet.points[index];
                    point.position_inverse_range_squared = [
                        packed.gpu.position_range[0],
                        packed.gpu.position_range[1],
                        packed.gpu.position_range[2],
                        packed.inv_range_sq,
                    ];
                    point.color_intensity = [color[0], color[1], color[2], packed.inv_width];
                    packet.point_excluded_layers[index] = packed.gpu.excluded_layers;
                    if let Some(cone) = packed.spot_cone {
                        packet.spot_cones[index] = cone;
                        packet.mode_counts[3] = 1;
                    }
                    packet.mode_counts[1] += 1;
                }
            }
        }
        Ok(packet)
    }
}

impl PackedLighting {
    pub fn legacy() -> Self {
        Self {
            uniform: LightingPacket::legacy(),
            shared_values: Default::default(),
            local_lights: Vec::new(),
            local_shadow_casters: Vec::new(),
            shapes: Default::default(),
            lights_2d: None,
            shaft_lights: Vec::new(),
        }
    }

    pub fn authored_dark() -> Self {
        Self {
            uniform: LightingPacket::authored_dark(),
            shared_values: Default::default(),
            local_lights: Vec::new(),
            local_shadow_casters: Vec::new(),
            shapes: Default::default(),
            lights_2d: None,
            shaft_lights: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn from_packet(packet: LightingPacket) -> Self {
        let mut local_lights = Vec::new();
        if packet.mode_counts[0] != 0 {
            let count = (packet.mode_counts[1] as usize).min(LOCAL_LIGHTS);
            for i in 0..count {
                let point = packet.points[i];
                let inv_range_sq = point.position_inverse_range_squared[3];
                let range = if inv_range_sq > 0.0 && inv_range_sq.is_finite() {
                    inv_range_sq.sqrt().recip()
                } else {
                    0.0
                };
                let spot_inv_width = if packet.mode_counts[3] != 0 {
                    point.color_intensity[3]
                } else {
                    0.0
                };
                let spot_axis_outer = if spot_inv_width > 0.0 {
                    packet.spot_cones[i]
                } else {
                    [0.0; 4]
                };
                local_lights.push(LocalLightGpu {
                    position_range: [
                        point.position_inverse_range_squared[0],
                        point.position_inverse_range_squared[1],
                        point.position_inverse_range_squared[2],
                        range,
                    ],
                    color_inv_range_sq: [
                        point.color_intensity[0],
                        point.color_intensity[1],
                        point.color_intensity[2],
                        inv_range_sq,
                    ],
                    spot_axis_outer,
                    params: [spot_inv_width, -1.0, 0.0],
                    excluded_layers: packet.point_excluded_layers[i],
                });
            }
        }
        Self {
            uniform: packet,
            shared_values: Default::default(),
            local_lights,
            local_shadow_casters: Vec::new(),
            shapes: Default::default(),
            lights_2d: None,
            shaft_lights: Vec::new(),
        }
    }

    pub fn try_pack(lighting: &Lighting) -> Result<Self, SceneError> {
        lighting.validate_clustered()?;
        let Lighting::Authored { ambient, lights } = lighting else {
            return Ok(Self::legacy());
        };
        let mut uniform = LightingPacket::authored_dark();
        uniform.ambient[..3]
            .copy_from_slice(&(Vec3::from(ambient.color) * ambient.intensity).to_array());
        let mut local_lights = Vec::new();
        let mut local_shadow_casters = Vec::new();
        let mut shaft_lights = Vec::new();
        let mut shapes = light_shapes::Shapes {
            used: lights.values().any(|light| {
                light.cookie.is_some() || matches!(light.kind, LightKind::Area { .. })
            }),
            ..Default::default()
        };
        for light in lights.values().filter(|light| light.enabled) {
            // The row of its cookie, counted from the first after the lights.
            let cookie = shapes.push_cookie(light);
            match light.kind {
                LightKind::Directional { .. } => {
                    uniform.sun_excluded_layers[1] = cookie.map_or(0, |row| row as u32 + 1);
                    let color = (Vec3::from(light.color) * light.intensity).to_array();
                    let incoming = incoming_direction(light.transform.rotation);
                    uniform.direction_to_light[..3].copy_from_slice(&incoming.to_array());
                    uniform.directional_color_intensity[..3].copy_from_slice(&color);
                    uniform.sun_excluded_layers[0] = light_layers::excluded(light.affects_layers);
                    uniform.mode_counts[2] = 1;
                }
                LightKind::Point { .. } | LightKind::Spot { .. } | LightKind::Area { .. } => {
                    let packed = pack_local_light(light);
                    let mut local = packed.gpu;
                    if let Some(shape) = packed.shape {
                        shapes.rows.push(shape);
                        // Counted from the first shape until they are placed.
                        local.params[0] = -(shapes.rows.len() as f32);
                    }
                    if let Some(row) = cookie {
                        local.params[2] = COOKIE_ROW + row as f32;
                    }
                    let spot_cone = packed.spot_cone;
                    let inv_range_sq = packed.inv_range_sq;
                    let inv_width = packed.inv_width;
                    let caster = packed.shadow_caster;
                    let index = local_lights.len();
                    if index < LOCAL_LIGHTS {
                        uniform.points[index] = PointPacket {
                            position_inverse_range_squared: [
                                local.position_range[0],
                                local.position_range[1],
                                local.position_range[2],
                                inv_range_sq,
                            ],
                            color_intensity: [
                                local.color_inv_range_sq[0],
                                local.color_inv_range_sq[1],
                                local.color_inv_range_sq[2],
                                inv_width,
                            ],
                        };
                        uniform.point_excluded_layers[index] = local.excluded_layers;
                        if let Some(cone) = spot_cone {
                            uniform.spot_cones[index] = cone;
                            uniform.mode_counts[3] = 1;
                        }
                    }
                    if index < rot_scene::MAX_CLUSTERED_LOCAL_LIGHTS {
                        local_lights.push(local);
                        if light.light_shafts && light.kind.takes_light_shafts() {
                            shaft_lights.push(index as u32);
                        }
                        if let Some((is_spot, incoming_axis, outer_degrees, shadow)) = caster {
                            local_shadow_casters.push(LocalShadowCaster {
                                light_index: index,
                                is_spot,
                                position: Vec3::from_array(light.transform.translation),
                                incoming_axis,
                                range: local.position_range[3],
                                outer_degrees,
                                depth_bias_texels: shadow.depth_bias_texels,
                                normal_bias_texels: shadow.normal_bias_texels,
                                softness: shadow.softness,
                                excluded_layers: local.excluded_layers,
                            });
                        }
                    }
                }
            }
        }
        // The shapes follow the lights in one buffer.
        let local_count = local_lights.len() as f32;
        for light in &mut local_lights {
            if light.params[0] < 0.0 {
                light.params[0] -= local_count;
            } else if light.params[2] >= COOKIE_ROW {
                light.params[2] += local_count;
            }
        }
        if uniform.sun_excluded_layers[1] > 0 {
            uniform.sun_excluded_layers[1] += local_lights.len() as u32;
        }
        uniform.mode_counts[1] = local_lights.len() as u32;
        Ok(Self {
            uniform,
            shared_values: Default::default(),
            local_lights,
            local_shadow_casters,
            shapes,
            lights_2d: None,
            shaft_lights,
        })
    }

    /// Let every light reach every layer. Probe captures draw the scene
    /// this way: a bake does not read Affects Layers.
    pub fn light_every_layer(&mut self) {
        self.uniform.point_excluded_layers = [0; LOCAL_LIGHTS];
        self.uniform.sun_excluded_layers[0] = 0;
        for light in &mut self.local_lights {
            light.excluded_layers = 0;
        }
        for caster in &mut self.local_shadow_casters {
            caster.excluded_layers = 0;
        }
    }
}

pub(crate) fn incoming_direction([x, y, z]: [f32; 3]) -> Vec3 {
    // Transform's fixed-axis XYZ is Rz*Ry*Rx. Local -Z is the emitted ray.
    (Quat::from_euler(EulerRot::ZYX, z, y, x) * Vec3::Z).normalize()
}

/// The lighting group's two layouts, for single-sample and multisampled
/// targets (they differ only in the scene depth binding), and a one-texel
/// far depth of each kind for draws that do not see the scene's depth.
#[derive(Clone)]
pub(super) struct LightingLayouts {
    pub layouts: [wgpu::BindGroupLayout; 2],
    far: [wgpu::TextureView; 2],
}

impl LightingLayouts {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let far = [1, 4].map(|samples| {
            let view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("far scene depth"),
                    size: wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format: super::DEPTH,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            let mut encoder = device.create_command_encoder(&Default::default());
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("far scene depth clear"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            }));
            queue.submit([encoder.finish()]);
            view
        });
        Self {
            layouts: [false, true]
                .map(|multisampled| LightingGpu::group_layout(device, multisampled)),
            far,
        }
    }
}

pub(super) struct LightingGpu {
    layouts: LightingLayouts,
    /// Whether `bind` is for a multisampled target.
    multisampled: bool,
    /// The group with the far depth, for every draw that does not see the
    /// scene's depth.
    pub bind: wgpu::BindGroup,
    /// The group with the scene depth of a split frame, and that depth.
    scene_depth: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    buffer: wgpu::Buffer,
    current: LightingPacket,
    /// The Shader Values, which the view's shadow passes read too.
    pub shared_values: wgpu::Buffer,
    current_shared: SharedRows,
}

impl LightingGpu {
    fn create_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        (buffer, shared_values): (&wgpu::Buffer, &wgpu::Buffer),
        ibl: &super::ibl_gpu::IblGpu,
        cluster: &super::cluster_gpu::ClusterGpu,
        depth: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene lighting, ibl, and clusters"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(ibl.cube_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(ibl.lut_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&ibl.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: ibl.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: cluster.params_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: cluster.lights_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: cluster.counts_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: cluster.indices_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::TextureView(ibl.local.cube_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: ibl.local.buffer().as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: ibl.light.buffer().as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: ibl.static_light.rows_buffer().as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 14,
                    resource: ibl.static_light.values_buffer().as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: SHARED_BINDING,
                    resource: shared_values.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 16,
                    resource: wgpu::BindingResource::Sampler(&ibl.cookie_sampler),
                },
            ],
        })
    }

    /// The group's layout. Binding 11, the scene depth, is the sixteenth
    /// sampled texture of the scene pipeline's fragment stage: wgpu's
    /// default limit, which the editor requests, is 16.
    pub fn group_layout(device: &wgpu::Device, multisampled: bool) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("authored lighting, IBL, and clustered lights ABI"),
            entries: &[
                // `vertex_offset` reads the seconds of Play in `ambient.w`.
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(LIGHTING_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::Cube,
                        multisampled: false,
                    },
                    count: None,
                },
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
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(super::ibl_gpu::IBL_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            super::cluster_gpu::CLUSTER_PARAMS_BYTES,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<LocalLightGpu>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(4),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(4),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 10,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            super::local_reflections::PACKET_BYTES,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 11,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 12,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(super::light_probes::ROW_BYTES),
                    },
                    count: None,
                },
                // Baked lighting: rows per instance and lightmap, read by the
                // vertex stage of static scenery, and the values, which the
                // fragment stage also reads to blend lightmap texels: the
                // eighth storage buffer of that stage, wgpu's default limit.
                wgpu::BindGroupLayoutEntry {
                    binding: 13,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(4),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 14,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(8),
                    },
                    count: None,
                },
                // Shader Values. Only a material that reads one declares it.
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
                // Only the variant with cookies declares it.
                wgpu::BindGroupLayoutEntry {
                    binding: 16,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        })
    }

    pub fn new_view(
        device: &wgpu::Device,
        ibl: &super::ibl_gpu::IblGpu,
        cluster: &super::cluster_gpu::ClusterGpu,
        layouts: &LightingLayouts,
        samples: u32,
    ) -> Self {
        let layouts = layouts.clone();
        let multisampled = samples > 1;
        let current = LightingPacket::legacy();
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scene light packet"),
            contents: bytemuck::bytes_of(&current),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let shared_values = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shader Values"),
            size: SHARED_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let index = usize::from(multisampled);
        let bind = Self::create_bind_group(
            device,
            &layouts.layouts[index],
            (&buffer, &shared_values),
            ibl,
            cluster,
            &layouts.far[index],
        );
        Self {
            layouts,
            multisampled,
            bind,
            scene_depth: None,
            buffer,
            current,
            shared_values,
            current_shared: Default::default(),
        }
    }

    /// The layout `bind` was made with.
    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.layouts.layouts[usize::from(self.multisampled)]
    }

    pub fn rebuild_bind(
        &mut self,
        device: &wgpu::Device,
        ibl: &super::ibl_gpu::IblGpu,
        cluster: &super::cluster_gpu::ClusterGpu,
    ) {
        let index = usize::from(self.multisampled);
        self.bind = Self::create_bind_group(
            device,
            &self.layouts.layouts[index],
            (&self.buffer, &self.shared_values),
            ibl,
            cluster,
            &self.layouts.far[index],
        );
        self.scene_depth = None;
    }

    /// Match the groups to a target of `samples`.
    pub fn ensure_samples(
        &mut self,
        device: &wgpu::Device,
        ibl: &super::ibl_gpu::IblGpu,
        cluster: &super::cluster_gpu::ClusterGpu,
        samples: u32,
    ) {
        if self.multisampled != (samples > 1) {
            self.multisampled = samples > 1;
            self.rebuild_bind(device, ibl, cluster);
        }
    }

    /// The group that shows blended draws `depth`, the scene's depth of
    /// this frame, made once per depth texture. `depth` must have the
    /// sample kind of the last `ensure_samples`.
    pub fn scene_depth_bind(
        &mut self,
        device: &wgpu::Device,
        ibl: &super::ibl_gpu::IblGpu,
        cluster: &super::cluster_gpu::ClusterGpu,
        depth: &wgpu::TextureView,
    ) -> &wgpu::BindGroup {
        if self
            .scene_depth
            .as_ref()
            .is_none_or(|(known, _)| known != depth)
        {
            let bind = Self::create_bind_group(
                device,
                &self.layouts.layouts[usize::from(self.multisampled)],
                (&self.buffer, &self.shared_values),
                ibl,
                cluster,
                depth,
            );
            self.scene_depth = Some((depth.clone(), bind));
        }
        &self.scene_depth.as_ref().expect("just made").1
    }

    /// The group made by the last `scene_depth_bind`.
    pub fn scene_depth_group(&self) -> Option<&wgpu::BindGroup> {
        self.scene_depth.as_ref().map(|(_, bind)| bind)
    }

    /// Includes only an actual queue write; initial legacy payload creation is
    /// counted by Resources alongside the other initial GPU payloads.
    pub fn prepare(&mut self, queue: &wgpu::Queue, packet: &LightingPacket) -> bool {
        if bytemuck::bytes_of(&self.current) == bytemuck::bytes_of(packet) {
            return false;
        }
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(packet));
        self.current = *packet;
        true
    }

    /// Upload the Shader Values when one changed. Returns whether it did.
    pub fn prepare_shared(&mut self, queue: &wgpu::Queue, rows: &SharedRows) -> bool {
        if bytemuck::bytes_of(&self.current_shared) == bytemuck::bytes_of(rows) {
            return false;
        }
        queue.write_buffer(&self.shared_values, 0, bytemuck::bytes_of(rows));
        self.current_shared = *rows;
        true
    }
}
