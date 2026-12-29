// A Canvas in the world: its picture made ready for the scene, and the
// surface that shows it. The Game UI is painted into `painted` with egui's
// own shader and blending, so its bytes are the ones the screen would get.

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
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var picture_sampler: sampler;
@group(2) @binding(4) var<uniform> ibl: IblUniform;

@group(0) @binding(0) var painted: texture_2d<f32>;

@vertex
fn vs_fill(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((vertex << 1u) & 2u), f32(vertex & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn linear_from_gamma(value: vec3<f32>) -> vec3<f32> {
    let low = value / 12.92;
    let high = pow((value + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, value <= vec3<f32>(0.04045));
}

// egui multiplies a gamma colour by its alpha. The scene blends light, so
// the colour is made linear first and then multiplied. The target stores it
// with the sRGB curve, which keeps dark steps apart.
@fragment
fn fs_light(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = textureLoad(painted, vec2<i32>(position.xy), 0);
    let alpha = select(1.0, texel.a, texel.a > 0.0);
    return vec4<f32>(linear_from_gamma(min(texel.rgb / alpha, vec3<f32>(1.0))) * alpha, texel.a);
}

// Each texel is the mean of the four under it, in linear light.
@fragment
fn fs_halve(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy) * 2;
    return (textureLoad(painted, at, 0)
        + textureLoad(painted, at + vec2<i32>(1, 0), 0)
        + textureLoad(painted, at + vec2<i32>(0, 1), 0)
        + textureLoad(painted, at + vec2<i32>(1, 1), 0)) * 0.25;
}

struct Surface {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) world: vec3<f32>,
};

@vertex
fn vs_surface(
    @builtin(vertex_index) vertex: u32,
    @location(0) center: vec3<f32>,
    @location(1) right: vec3<f32>,
    @location(2) up: vec3<f32>,
) -> Surface {
    let quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let corner = quad[vertex];
    let world = center + right * corner.x + up * corner.y;
    return Surface(
        camera.view_projection * vec4<f32>(world, 1.0),
        vec2<f32>(corner.x, -corner.y) * 0.5 + vec2<f32>(0.5),
        world,
    );
}

// Match the surface shader's fog using the same scene lighting packet: how
// much of the fog colour stands in front of this point.
fn fog_amount(world_pos: vec3<f32>, view_depth: f32) -> f32 {
    let mode = ibl.fog_color_mode.w;
    if mode < 0.5 {
        return 0.0;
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
    return clamp(factor, 0.0, clamp(ibl.fog_extra.x, 0.0, 1.0));
}

@fragment
fn fs_surface(in: Surface) -> @location(0) vec4<f32> {
    let texel = textureSample(picture, picture_sampler, in.at);
    let depth = -dot(camera.view_z, vec4<f32>(in.world, 1.0));
    let fog = fog_amount(in.world, depth);
    return vec4<f32>(mix(texel.rgb, ibl.fog_color_mode.rgb * texel.a, fog), texel.a);
}
