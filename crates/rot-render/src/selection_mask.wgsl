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
    emission_color: vec4<f32>,
    uv_transform: vec4<f32>,
    pbr_params: vec4<f32>,
    pbr_maps: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(0) @binding(2) var<storage, read> skin_matrices: array<mat4x4<f32>>;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
};

// Foliage wind. A Foliage instance with a Wind Response carries -1 in
// color.w, the response in color.x and its mesh's lowest Y in color.y; every
// other instance is left alone. wind.xy is the lean per metre of height at
// full response along world X and Z, wind.z the turns of the sway now. A
// vertex moves by its world height above the mesh's lowest point; the phase
// comes from the bits of the plant's world X and Z (rot_scene::wind).
fn foliage_mix(value: u32) -> u32 {
    var x = value;
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    return x ^ (x >> 16u);
}
fn foliage_sway(tag: vec4<f32>, model: mat4x4<f32>, local: vec3<f32>, wind: vec4<f32>) -> vec3<f32> {
    if tag.w > -0.5 {
        return vec3<f32>(0.0);
    }
    let height = max((model * vec4<f32>(0.0, local.y - tag.y, 0.0, 0.0)).y, 0.0);
    let hash = foliage_mix(foliage_mix(bitcast<u32>(model[3].z) ^ 0x85ebca6bu) + bitcast<u32>(model[3].x));
    let phase = f32(hash >> 8u) / 16777216.0 * 6.28318530718;
    let sway = (1.0 + sin(6.28318530718 * wind.z + phase)) * 0.5;
    return vec3<f32>(wind.x, 0.0, wind.y) * (tag.x * sway * height);
}
@vertex fn vs(v: Vertex, @builtin(instance_index) instance_index: u32) -> @builtin(position) vec4<f32> {
    let inst = instances[instance_index];
    let skin_count = bitcast<u32>(inst.normal1.w);
    if skin_count > 0u {
        let base = bitcast<u32>(inst.normal0.w);
        let limit = skin_count - 1u;
        let skin_mat = skin_matrices[base + min(v.joints.x, limit)] * v.weights.x
            + skin_matrices[base + min(v.joints.y, limit)] * v.weights.y
            + skin_matrices[base + min(v.joints.z, limit)] * v.weights.z
            + skin_matrices[base + min(v.joints.w, limit)] * v.weights.w;
        return camera.view_projection * skin_mat * vec4<f32>(v.position, 1.0);
    }
    let model = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);
    let world = (model * vec4<f32>(v.position, 1.0)).xyz + foliage_sway(inst.color, model, v.position, camera.wind);
    return camera.view_projection * vec4<f32>(world, 1.0);
}

@fragment fn fs() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}
