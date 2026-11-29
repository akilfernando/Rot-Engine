struct Camera {
    view_projection: mat4x4<f32>,
    eye_mode: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    view_z: vec4<f32>,
};
struct IblUniform {
    // Matches the scene lighting buffer. The first fifteen vectors store sky and IBL.
    sky_and_ibl: array<vec4<f32>, 15>,
    fog_color_mode: vec4<f32>,
    fog_params: vec4<f32>,
    fog_extra: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var base_color_texture: texture_2d<f32>;
@group(1) @binding(1) var base_color_sampler: sampler;
@group(2) @binding(4) var<uniform> ibl: IblUniform;

struct Billboard {
    @builtin(position) position: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) world: vec3<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
};

@vertex
fn vs(
    @builtin(vertex_index) vertex: u32,
    @location(0) position_size: vec4<f32>,
    @location(1) color: vec4<f32>,
) -> Billboard {
    let quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let corner = quad[vertex];
    let world = position_size.xyz
        + (camera.right.xyz * corner.x + camera.up.xyz * corner.y) * (position_size.w * 0.5);
    return Billboard(camera.view_projection * vec4<f32>(world, 1.0), corner, world, color);
}

// Match the surface shader's fog using the same scene lighting packet.
fn apply_fog(color: vec3<f32>, world_pos: vec3<f32>, view_depth: f32) -> vec3<f32> {
    let mode = ibl.fog_color_mode.w;
    if mode < 0.5 {
        return color;
    }
    let persp = camera.eye_mode.w > 0.5;
    let ray = world_pos - camera.eye_mode.xyz;
    let dist = select(max(view_depth, 0.0), length(ray), persp);
    var factor = 0.0;
    if mode < 1.5 {
        factor = clamp(
            (dist - ibl.fog_params.x) / max(ibl.fog_params.y - ibl.fog_params.x, 1e-4),
            0.0,
            1.0,
        );
    } else {
        var height_scale = 1.0;
        let falloff = ibl.fog_params.z;
        if falloff > 1e-5 {
            if persp {
                let y0 = camera.eye_mode.y - ibl.fog_params.w;
                let a = clamp(falloff * y0, -40.0, 40.0);
                let b = falloff * ray.y;
                if abs(b) < 1e-4 {
                    height_scale = exp(-a);
                } else {
                    height_scale = exp(-a) * (1.0 - exp(-clamp(b, -40.0, 40.0))) / b;
                }
            } else {
                let y = world_pos.y - ibl.fog_params.w;
                height_scale = exp(-clamp(falloff * y, -40.0, 40.0));
            }
        }
        let optical = max(ibl.fog_params.x * dist * max(height_scale, 0.0), 0.0);
        if mode < 2.5 {
            factor = 1.0 - exp(-optical);
        } else {
            factor = 1.0 - exp(-(optical * optical));
        }
    }
    let clamped = clamp(factor, 0.0, clamp(ibl.fog_extra.x, 0.0, 1.0));
    return mix(color, ibl.fog_color_mode.rgb, clamped);
}

fn shade(in: Billboard, base: vec4<f32>) -> vec4<f32> {
    let tint = in.color * base;
    let depth = -dot(camera.view_z, vec4<f32>(in.world, 1.0));
    return vec4<f32>(apply_fog(tint.rgb, in.world, depth), tint.a);
}

@fragment
fn fs_textured(in: Billboard) -> @location(0) vec4<f32> {
    let uv = vec2<f32>(in.corner.x, -in.corner.y) * 0.5 + vec2<f32>(0.5);
    return shade(in, textureSample(base_color_texture, base_color_sampler, uv));
}

@fragment
fn fs_soft(in: Billboard) -> @location(0) vec4<f32> {
    let mask = 1.0 - smoothstep(0.15, 1.0, dot(in.corner, in.corner));
    return shade(in, vec4<f32>(1.0, 1.0, 1.0, mask));
}
