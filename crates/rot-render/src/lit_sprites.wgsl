// A Lit sprite or tilemap: what surface.wgsl draws for an unlit one, times
// the Light 2Ds that reach its Sorting Order.
struct Camera { view_projection: mat4x4<f32>, eye_mode: vec4<f32>, wind: vec4<f32> };
struct Instance {
    model0: vec4<f32>,
    model1: vec4<f32>,
    model2: vec4<f32>,
    model3: vec4<f32>,
    normal0: vec4<f32>,
    normal1: vec4<f32>,
    normal2: vec4<f32>,
    color: vec4<f32>,
    base_color: vec4<f32>,
    response: vec4<f32>,
    // The Global lights' sum, and one more than the layer of the light
    // texture that holds its Point lights; 0 for none.
    light: vec4<f32>,
    uv_transform: vec4<f32>,
    pbr_params: vec4<f32>,
    pbr_maps: vec4<f32>,
};
struct IblUniform {
    // Matches the scene lighting buffer. The first fifteen vectors store sky and IBL.
    sky_and_ibl: array<vec4<f32>, 15>,
    fog_color_mode: vec4<f32>,
    fog_params: vec4<f32>,
    fog_extra: vec4<f32>,
};
struct View {
    // The view matrix's third row, for the depth fog reads.
    depth_row: vec4<f32>,
    // One over the view's size in pixels; z > 0.5 draws the scene's fog.
    pixel_fog: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(0) @binding(2) var<storage, read> skin_matrices: array<mat4x4<f32>>;
@group(1) @binding(0) var base_color_texture: texture_2d<f32>;
@group(1) @binding(1) var base_color_sampler: sampler;
@group(2) @binding(0) var<uniform> view: View;
@group(2) @binding(1) var<uniform> ibl: IblUniform;
@group(2) @binding(2) var light_texture: texture_2d_array<f32>;
@group(2) @binding(3) var light_sampler: sampler;

struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) base_color: vec4<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) @interpolate(flat) light: vec4<f32>,
    @location(4) @interpolate(flat) selection: f32,
};

@vertex
fn vs(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @builtin(instance_index) instance: u32,
) -> Output {
    let inst = instances[instance];
    let model = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);
    return placed(inst, (model * vec4<f32>(position, 1.0)).xyz, uv);
}

// A sprite with a 2D rig, bent by its bones as surface.wgsl bends a skin.
@vertex
fn vs_skin(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
    @builtin(instance_index) instance: u32,
) -> Output {
    let inst = instances[instance];
    let count = bitcast<u32>(inst.normal1.w) & 1023u;
    var model = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);
    if count > 0u {
        let base = bitcast<u32>(inst.normal0.w);
        let limit = count - 1u;
        model = skin_matrices[base + min(joints.x, limit)] * weights.x
            + skin_matrices[base + min(joints.y, limit)] * weights.y
            + skin_matrices[base + min(joints.z, limit)] * weights.z
            + skin_matrices[base + min(joints.w, limit)] * weights.w;
    }
    return placed(inst, (model * vec4<f32>(position, 1.0)).xyz, uv);
}

fn placed(inst: Instance, world: vec3<f32>, uv: vec2<f32>) -> Output {
    var o: Output;
    o.position = camera.view_projection * vec4<f32>(world, 1.0);
    o.uv = vec2<f32>(uv.x, 1.0 - uv.y) * inst.uv_transform.xy + inst.uv_transform.zw;
    o.base_color = vec4<f32>(inst.base_color.rgb, inst.pbr_params.w);
    o.world_position = world;
    o.light = inst.light;
    o.selection = select(inst.base_color.a, 0.0, inst.response.w > 0.5);
    return o;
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

@fragment
fn fs(v: Output) -> @location(0) vec4<f32> {
    let sampled = textureSample(base_color_texture, base_color_sampler, v.uv);
    let alpha = clamp(sampled.a * v.base_color.a, 0.0, 1.0);
    var light = v.light.rgb;
    if v.light.w > 0.5 {
        let at = v.position.xy * view.pixel_fog.xy;
        light += textureSampleLevel(light_texture, light_sampler, at, i32(v.light.w) - 1, 0.0).rgb;
    }
    let lit = sampled.rgb * v.base_color.rgb * light;
    var color = mix(lit, vec3<f32>(1.0), v.selection);
    if view.pixel_fog.z > 0.5 {
        let depth = max(-dot(view.depth_row, vec4<f32>(v.world_position, 1.0)), 0.0);
        color = apply_fog(color, v.world_position, depth);
    }
    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(65504.0)), alpha);
}
