// The shadow and depth pass of a material whose shader declares an `alpha`
// or a `vertex_offset` function: the same cutoff test as
// shadow_depth_mask.wgsl, on the alpha function's result when there is one,
// and the vertices moved as in the main pass. material_shader.rs appends the
// checked functions and replaces the hooks with the calls. Opaque casters
// never discard: their cutoff lane is negative. The pass's "camera" is the light: its
// view_direction points to the light, and fresnel uses the mesh's normal.
struct SunShadow { view_projection: mat4x4<f32>, parameters: vec4<f32> };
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
// parameters.w holds the seconds of Play for this pass.
@group(0) @binding(0) var<uniform> sun_shadow: SunShadow;
@group(1) @binding(0) var<storage, read> instances: array<Instance>;
@group(1) @binding(1) var<storage, read> skin_matrices: array<mat4x4<f32>>;
@group(1) @binding(2) var<storage, read> shape_deltas: array<u32>;
@group(2) @binding(0) var base_color_texture: texture_2d<f32>;
@group(2) @binding(1) var base_color_sampler: sampler;
@group(2) @binding(2) var roughness_texture: texture_2d<f32>;
@group(2) @binding(3) var metallic_texture: texture_2d<f32>;
// Layer 0 is the Normal map; a terrain with layer normal maps adds them
// as layers 1 to 3.
@group(2) @binding(4) var normal_texture: texture_2d_array<f32>;
@group(2) @binding(5) var emissive_texture: texture_2d<f32>;
@group(2) @binding(6) var occlusion_texture: texture_2d<f32>;
@group(2) @binding(7) var terrain_layer1: texture_2d<f32>;
@group(2) @binding(8) var terrain_layer2: texture_2d<f32>;
@group(2) @binding(10) var<uniform> material_parameters: array<vec4<f32>, 5>;
struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
    @location(6) vertex_color: vec4<f32>,
    @builtin(vertex_index) vertex: u32,
};
struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) alpha_params: vec2<f32>,
    @location(2) vertex_alpha: f32,
    @location(3) world_position: vec3<f32>,
    @location(4) normal: vec3<f32>,
    @location(5) @interpolate(flat) instance: u32,
    // The light's view-projection, by column, and the seconds of Play.
    @location(6) @interpolate(flat) light0: vec4<f32>,
    @location(7) @interpolate(flat) light1: vec4<f32>,
    @location(8) @interpolate(flat) light2: vec4<f32>,
    @location(9) @interpolate(flat) light3: vec4<f32>,
    @location(10) @interpolate(flat) time: f32,
};
// Blend shapes. An instance's normal1.w holds its joint count in the low ten
// bits and, above them, one more than the row of skin_matrices with its
// active shapes: columns 0 and 1 the starts of up to eight blocks of
// shape_deltas in steps of four words, columns 2 and 3 their weights. A block
// starts with two words for every 32 vertices, the ones it moves as bits and
// where the first of them is in the block, then holds six floats for each:
// what a weight of 1 adds to its position and its normal (shape_gpu.rs).
struct ShapeMove { position: vec3<f32>, normal: vec3<f32> };
fn shape_move(row: mat4x4<f32>, vertex: u32) -> ShapeMove {
    var shapes = row;
    var moved = ShapeMove(vec3<f32>(0.0), vec3<f32>(0.0));
    let bit = 1u << (vertex % 32u);
    for (var i = 0u; i < 8u; i++) {
        let weight = shapes[2u + i / 4u][i % 4u];
        if weight <= 0.0 {
            break;
        }
        let block = u32(shapes[i / 4u][i % 4u]) * 4u;
        let group = block + vertex / 32u * 2u;
        let bits = shape_deltas[group];
        if (bits & bit) != 0u {
            let at = block + shape_deltas[group + 1u] + countOneBits(bits & (bit - 1u)) * 6u;
            moved.position += weight * vec3<f32>(bitcast<f32>(shape_deltas[at]), bitcast<f32>(shape_deltas[at + 1u]), bitcast<f32>(shape_deltas[at + 2u]));
            moved.normal += weight * vec3<f32>(bitcast<f32>(shape_deltas[at + 3u]), bitcast<f32>(shape_deltas[at + 4u]), bitcast<f32>(shape_deltas[at + 5u]));
        }
    }
    return moved;
}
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
// The wind of the Wind Zones at a point; `first` is the first one's place in
// the matrices. The same sum as `rot_scene::wind_zone::PlacedZone::at`.
fn zone_wind(first: u32, point: vec3<f32>) -> vec3<f32> {
    var wind = vec3<f32>(0.0);
    var row = first;
    loop {
        let shape = skin_matrices[row];
        let blow = skin_matrices[row + 1u];
        let offset = point - shape[3].xyz;
        let place = vec3<f32>(dot(shape[0].xyz, offset), dot(shape[1].xyz, offset), dot(shape[2].xyz, offset));
        let faces = max(max(abs(place.x), abs(place.y)), abs(place.z));
        let edge = select(faces, length(place), shape[0].w > 0.5);
        if edge <= 1.0 {
            var direction = blow[0].xyz;
            var along = dot(direction, offset);
            if shape[1].w > 0.5 {
                along = length(offset);
                direction = select(offset / max(along, 1e-6), vec3<f32>(0.0), along < 1e-6);
            }
            let turn = blow[1].x - along / 8.0;
            let gust = 1.0 - blow[0].w * ((1.0 + sin(6.28318530718 * (turn - floor(turn)))) * 0.5);
            wind += direction * (shape[3].w * (1.0 - shape[2].w * edge) * gust);
        }
        if blow[1].y < 0.5 {
            break;
        }
        row += 2u;
    }
    return wind;
}
// How far the zones lean a plant a metre tall: `rot_scene::wind_zone::plant_lean`.
fn zone_lean(first: u32, point: vec3<f32>) -> vec3<f32> {
    let wind = zone_wind(first, point);
    return vec3<f32>(wind.x, 0.0, wind.z) / max(length(wind.xz), 1.0);
}
fn foliage_sway(tag: vec4<f32>, model: mat4x4<f32>, local: vec3<f32>, wind: vec4<f32>) -> vec3<f32> {
    if tag.w > -0.5 {
        return vec3<f32>(0.0);
    }
    let height = max((model * vec4<f32>(0.0, local.y - tag.y, 0.0, 0.0)).y, 0.0);
    let hash = foliage_mix(foliage_mix(bitcast<u32>(model[3].z) ^ 0x85ebca6bu) + bitcast<u32>(model[3].x));
    let phase = f32(hash >> 8u) / 16777216.0 * 6.28318530718;
    let sway = (1.0 + sin(6.28318530718 * wind.z + phase)) * 0.5;
    let swayed = vec3<f32>(wind.x, 0.0, wind.y) * (tag.x * sway * height);
    if tag.z < 0.5 {
        return swayed;
    }
    return swayed + zone_lean(u32(tag.z) - 1u, model[3].xyz) * (tag.x * height);
}
@vertex fn vs(rest: Vertex, @builtin(instance_index) instance_index: u32) -> Output {
    var v = rest;
    let inst = instances[instance_index];
    let skin_word = bitcast<u32>(inst.normal1.w);
    let skin_count = skin_word & 1023u;
    if skin_word > 1023u {
        let moved = shape_move(skin_matrices[(skin_word >> 10u) - 1u], v.vertex);
        let normal = v.normal + moved.normal;
        v.position += moved.position;
        v.normal = normal * inverseSqrt(max(dot(normal, normal), 1e-20));
    }
    var out: Output;
    var world = vec3<f32>(0.0);
    var normal = vec3<f32>(0.0);
    if skin_count > 0u {
        let base = bitcast<u32>(inst.normal0.w);
        let limit = skin_count - 1u;
        let skin_mat = skin_matrices[base + min(v.joints.x, limit)] * v.weights.x
            + skin_matrices[base + min(v.joints.y, limit)] * v.weights.y
            + skin_matrices[base + min(v.joints.z, limit)] * v.weights.z
            + skin_matrices[base + min(v.joints.w, limit)] * v.weights.w;
        world = (skin_mat * vec4<f32>(v.position, 1.0)).xyz;
        let c0 = skin_mat[0].xyz;
        let c1 = skin_mat[1].xyz;
        let c2 = skin_mat[2].xyz;
        normal = mat3x3<f32>(cross(c1, c2), cross(c2, c0), cross(c0, c1)) * v.normal;
    } else {
        let model = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);
        world = (model * vec4<f32>(v.position, 1.0)).xyz + foliage_sway(inst.color, model, v.position, sun_shadow.parameters);
        normal = mat3x3<f32>(inst.normal0.xyz, inst.normal1.xyz, inst.normal2.xyz) * v.normal;
    }
    // Material shadow vertex hook
    out.position = sun_shadow.view_projection * vec4<f32>(world, 1.0);
    out.uv = vec2<f32>(v.uv.x, 1.0 - v.uv.y) * inst.uv_transform.xy + inst.uv_transform.zw;
    out.alpha_params = vec2<f32>(inst.pbr_params.w, inst.pbr_maps.w);
    out.vertex_alpha = v.vertex_color.a;
    out.world_position = world;
    out.normal = normal;
    out.instance = instance_index;
    out.light0 = sun_shadow.view_projection[0];
    out.light1 = sun_shadow.view_projection[1];
    out.light2 = sun_shadow.view_projection[2];
    out.light3 = sun_shadow.view_projection[3];
    out.time = sun_shadow.parameters.w;
    return out;
}
fn safe_unit(value: vec3<f32>) -> vec3<f32> {
    return value * inverseSqrt(max(dot(value, value), 1e-20));
}
var<private> material_uv_dx: vec2<f32>;
var<private> material_uv_dy: vec2<f32>;
var<private> material_instance: u32;
var<private> material_shading_normal: vec3<f32>;
var<private> light_view_projection: mat4x4<f32>;
fn rot_base_texture(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(base_color_texture, base_color_sampler, uv, material_uv_dx, material_uv_dy);
}
fn rot_roughness_texture(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(roughness_texture, base_color_sampler, uv, material_uv_dx, material_uv_dy);
}
fn rot_metallic_texture(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(metallic_texture, base_color_sampler, uv, material_uv_dx, material_uv_dy);
}
fn rot_emissive_texture(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(emissive_texture, base_color_sampler, uv, material_uv_dx, material_uv_dy);
}
fn rot_occlusion_texture(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(occlusion_texture, base_color_sampler, uv, material_uv_dx, material_uv_dy);
}
fn rot_texture_a(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(terrain_layer1, base_color_sampler, uv, material_uv_dx, material_uv_dy);
}
fn rot_texture_b(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(terrain_layer2, base_color_sampler, uv, material_uv_dx, material_uv_dy);
}
fn rot_texture_a_grad(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(terrain_layer1, base_color_sampler, uv, dx, dy);
}
fn rot_texture_b_grad(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(terrain_layer2, base_color_sampler, uv, dx, dy);
}
fn rot_normal_texture(uv: vec2<f32>) -> vec3<f32> {
    let map = instances[material_instance].pbr_maps.y;
    if map < 0.5 {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    var n = textureSampleGrad(normal_texture, base_color_sampler, uv, 0, material_uv_dx, material_uv_dy).xyz * 2.0 - vec3<f32>(1.0);
    if map > 1.5 {
        n.z = sqrt(max(1.0 - dot(n.xy, n.xy), 0.0));
    }
    return n;
}
fn rot_object_position(world: vec3<f32>) -> vec3<f32> {
    let inst = instances[material_instance];
    let offset = world - inst.model3.xyz;
    return vec3<f32>(dot(inst.normal0.xyz, offset), dot(inst.normal1.xyz, offset), dot(inst.normal2.xyz, offset));
}
// The unit vector from `world` toward the light, along the line of points
// that fall on the same shadow-map texel: toward a spot or point light's
// position, or against a sun's direction.
fn rot_view_direction(world: vec3<f32>) -> vec3<f32> {
    let rows = transpose(light_view_projection);
    let h = vec4<f32>(world, 1.0);
    let ndc = vec3<f32>(dot(rows[0], h), dot(rows[1], h), dot(rows[2], h)) / dot(rows[3], h);
    let along = cross(rows[0].xyz - ndc.x * rows[3].xyz, rows[1].xyz - ndc.y * rows[3].xyz);
    // The light is where the depth falls.
    let deeper = dot(rows[2].xyz - ndc.z * rows[3].xyz, along) > 0.0;
    return safe_unit(select(along, -along, deeper));
}
fn rot_fresnel(world: vec3<f32>, power: f32) -> f32 {
    let facing = clamp(dot(material_shading_normal, rot_view_direction(world)), 0.0, 1.0);
    return pow(1.0 - facing, select(0.001, power, power > 0.001));
}
// No scene is drawn yet in a shadow pass.
fn rot_scene_depth(world: vec3<f32>) -> f32 {
    return 1000.0;
}
fn rot_scene_position(world: vec3<f32>, offset: vec2<f32>) -> vec3<f32> {
    return world - rot_view_direction(world) * 1000.0;
}
@fragment fn fs(v: Output, @builtin(front_facing) front: bool) {
    material_uv_dx = dpdx(v.uv);
    material_uv_dy = dpdy(v.uv);
    material_instance = v.instance;
    // Either face may cast; each is read as facing the side it is seen from.
    material_shading_normal = safe_unit(select(-v.normal, v.normal, front));
    light_view_projection = mat4x4<f32>(v.light0, v.light1, v.light2, v.light3);
    let shadow_time = v.time;
    let alpha = clamp(textureSample(base_color_texture, base_color_sampler, v.uv).a * v.alpha_params.x * v.vertex_alpha, 0.0, 1.0);
    // Material shadow alpha hook
}
