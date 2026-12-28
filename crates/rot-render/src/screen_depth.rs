//! The scene depth a Screen Color Shader reads through `scene_depth` and
//! `scene_position`. Only an effect that calls one of them binds the
//! view's depth, in a bind group of its own after the composite's, so
//! every other composite draws exactly as before.
use glam::{Mat4, Vec4};

/// What the sky reads with a camera that has no far limit, in metres.
pub const UNLIMITED_FAR: f32 = 100_000.0;

/// The bind group layouts of the view's depth at one sample and under
/// MSAA, made with the renderer and cloned by compiler workers.
#[derive(Clone, Debug)]
pub(crate) struct Layouts([wgpu::BindGroupLayout; 2]);

impl Layouts {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let layout = |multisampled: bool| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(if multisampled {
                    "screen color depth, multisampled"
                } else {
                    "screen color depth"
                }),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(PACKET_BYTES),
                        },
                        count: None,
                    },
                ],
            })
        };
        Self([layout(false), layout(true)])
    }

    pub(crate) fn get(&self, multisampled: bool) -> &wgpu::BindGroupLayout {
        &self.0[usize::from(multisampled)]
    }
}

/// Two matrices and one row of four.
const PACKET_BYTES: u64 = 36 * 4;
type Packet = [f32; 36];

/// The depth functions for a composite whose depth sits in bind group
/// `group`, read as a multisampled texture under MSAA.
pub(crate) fn wgsl(multisampled: bool, group: u32) -> String {
    let texture = if multisampled {
        "texture_depth_multisampled_2d"
    } else {
        "texture_depth_2d"
    };
    format!(
        "
// The view's depth for scene_depth and scene_position.
struct RotDepthView {{
    inv_projection: mat4x4<f32>,
    inv_view: mat4x4<f32>,
    params: vec4<f32>, // x: far distance, y: 1 for an orthographic camera
}};
@group({group}) @binding(0) var rot_depth_texture: {texture};
@group({group}) @binding(1) var<uniform> rot_depth_view: RotDepthView;

// The point in view space drawn at `uv`, held to the image's edge texels.
// The sky, where nothing wrote depth, is at the far distance.
fn rot_depth_point(uv: vec2<f32>) -> vec3<f32> {{
    let size = vec2<i32>(textureDimensions(rot_depth_texture));
    let texel = clamp(vec2<i32>(floor(uv * vec2<f32>(size))), vec2<i32>(0), size - vec2<i32>(1));
    let depth = textureLoad(rot_depth_texture, texel, 0);
    let at = (vec2<f32>(texel) + vec2<f32>(0.5)) / vec2<f32>(size);
    let ndc = vec2<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
    let far = rot_depth_view.params.x;
    if depth >= 1.0 {{
        let near = rot_depth_view.inv_projection * vec4<f32>(ndc, 0.0, 1.0);
        let on_near = near.xyz / near.w;
        if rot_depth_view.params.y > 0.5 {{
            return vec3<f32>(on_near.xy, -far);
        }}
        return on_near * (far / max(-on_near.z, 1e-6));
    }}
    let point = rot_depth_view.inv_projection * vec4<f32>(ndc, depth, 1.0);
    return point.xyz / point.w;
}}

// Metres from the camera along its view direction.
fn rot_scene_depth(uv: vec2<f32>) -> f32 {{
    return min(-rot_depth_point(uv).z, rot_depth_view.params.x);
}}

// The world position drawn at `uv`.
fn rot_scene_position(uv: vec2<f32>) -> vec3<f32> {{
    return (rot_depth_view.inv_view * vec4<f32>(rot_depth_point(uv), 1.0)).xyz;
}}
"
    )
}

/// The far distance a projection draws to: its far clip, or
/// [`UNLIMITED_FAR`] when it has none.
pub(crate) fn far_distance(projection: Mat4) -> f32 {
    let far = projection.inverse() * Vec4::new(0.0, 0.0, 1.0, 1.0);
    let distance = -far.z / far.w;
    if distance.is_finite() && distance > 0.0 {
        distance.min(UNLIMITED_FAR)
    } else {
        UNLIMITED_FAR
    }
}

fn packet(projection: Mat4, view: Mat4) -> Packet {
    let mut packet = [0.0; 36];
    packet[..16].copy_from_slice(&projection.inverse().to_cols_array());
    packet[16..32].copy_from_slice(&view.inverse().to_cols_array());
    // An orthographic projection keeps w at 1 for every depth.
    let orthographic = projection.w_axis.w == 1.0 && projection.z_axis.w == 0.0;
    packet[32] = far_distance(projection);
    packet[33] = f32::from(u8::from(orthographic));
    packet
}

/// One view's depth binding, while its effect reads depth.
pub(crate) struct ViewDepth {
    uniform: wgpu::Buffer,
    pub(crate) bind: wgpu::BindGroup,
    /// The target allocation the bind group reads.
    allocation: u64,
    multisampled: bool,
    packet: Packet,
}

impl ViewDepth {
    /// Bind `depth` and the camera for this frame. Returns whether the
    /// camera changed what the effect reads, so the view's image must be
    /// drawn again.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        slot: &mut Option<Self>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layouts: &Layouts,
        depth: &wgpu::TextureView,
        allocation: u64,
        samples: u32,
        projection: Mat4,
        view: Mat4,
    ) -> bool {
        let packet = packet(projection, view);
        let multisampled = samples > 1;
        if let Some(existing) = slot
            .as_mut()
            .filter(|existing| existing.allocation == allocation)
            .filter(|existing| existing.multisampled == multisampled)
        {
            if existing.packet == packet {
                return false;
            }
            queue.write_buffer(&existing.uniform, 0, bytemuck::cast_slice(&packet));
            existing.packet = packet;
            return true;
        }
        let uniform = match slot.take() {
            Some(existing) => existing.uniform,
            None => device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("screen color depth camera"),
                size: PACKET_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        };
        queue.write_buffer(&uniform, 0, bytemuck::cast_slice(&packet));
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("screen color depth"),
            layout: layouts.get(multisampled),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        *slot = Some(Self {
            uniform,
            bind,
            allocation,
            multisampled,
            packet,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_distance_is_the_far_clip_or_the_limit_without_one() {
        let perspective = Mat4::perspective_rh(1.0, 1.5, 0.1, 250.0);
        assert!((far_distance(perspective) - 250.0).abs() < 0.5);
        let orthographic = Mat4::orthographic_rh(-2.0, 2.0, -1.0, 1.0, 0.5, 40.0);
        assert!((far_distance(orthographic) - 40.0).abs() < 1e-3);
        let infinite = Mat4::perspective_infinite_rh(1.0, 1.5, 0.1);
        assert_eq!(far_distance(infinite), UNLIMITED_FAR);
        let packet = packet(orthographic, Mat4::IDENTITY);
        assert_eq!(packet[33], 1.0);
        assert_eq!(super::packet(perspective, Mat4::IDENTITY)[33], 0.0);
    }
}
