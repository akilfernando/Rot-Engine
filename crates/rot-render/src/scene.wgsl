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
@group(0) @binding(3) var<storage, read> shape_deltas: array<u32>;
@group(1) @binding(0) var base_color_texture: texture_2d<f32>;
@group(1) @binding(1) var base_color_sampler: sampler;
struct PointLight {
    position_inverse_range_squared: vec4<f32>,
    color_intensity: vec4<f32>,
};
struct Lighting {
    // x:legacy/authored, y:enabled local count, z:enabled sun, w:has spots.
    mode_counts: vec4<u32>,
    ambient: vec4<f32>,
    direction_to_light: vec4<f32>,
    directional_color_intensity: vec4<f32>,
    points: array<PointLight, 4>,
    spot_cones: array<vec4<f32>, 4>,
    // The layers each of points leaves out, then in x the Sun's.
    point_excluded_layers: vec4<u32>,
    sun_excluded_layers: vec4<u32>,
};
@group(2) @binding(0) var<uniform> lighting: Lighting;
struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
    @location(6) vertex_color: vec4<f32>,
    @builtin(vertex_index) vertex: u32,
};
struct VertexWhite {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
    @builtin(vertex_index) vertex: u32,
};
struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) base_color: vec4<f32>,
    @location(4) world_position: vec3<f32>,
    @location(6) @interpolate(flat) emission_color: vec3<f32>,
    @location(7) @interpolate(flat) alpha_params: vec3<f32>,
    @location(8) @interpolate(flat) layer: u32,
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
@vertex fn vs(v: Vertex, @builtin(instance_index) instance_index: u32) -> Output {
    return emit_vertex(v, instance_index);
}
@vertex fn vs_white(v: VertexWhite, @builtin(instance_index) instance_index: u32) -> Output {
    return emit_vertex(Vertex(v.position, v.normal, v.uv, v.joints, v.weights, vec4<f32>(1.0), v.vertex), instance_index);
}
// The layer of the object an instance draws, 0 to 31. normal2.w holds it
// beside the terrain layer flag: -layer, or 1 + layer for a draw with
// terrain layers (light_layers.rs).
fn object_layer(inst: Instance) -> u32 {
    return u32(select(-inst.normal2.w, inst.normal2.w - 1.0, inst.normal2.w > 0.5));
}
fn emit_vertex(rest: Vertex, instance_index: u32) -> Output {
    var o: Output;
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
    var world_pos = vec3<f32>(0.0);
    var world_normal = vec3<f32>(0.0);
    if skin_count > 0u {
        let base = bitcast<u32>(inst.normal0.w);
        let limit = skin_count - 1u;
        let skin_mat = skin_matrices[base + min(v.joints.x, limit)] * v.weights.x
            + skin_matrices[base + min(v.joints.y, limit)] * v.weights.y
            + skin_matrices[base + min(v.joints.z, limit)] * v.weights.z
            + skin_matrices[base + min(v.joints.w, limit)] * v.weights.w;
        world_pos = (skin_mat * vec4<f32>(v.position, 1.0)).xyz;
        let c0 = skin_mat[0].xyz;
        let c1 = skin_mat[1].xyz;
        let c2 = skin_mat[2].xyz;
        let cofactor = mat3x3<f32>(cross(c1, c2), cross(c2, c0), cross(c0, c1));
        let det = dot(c0, cross(c1, c2));
        let inv_det = select(1.0 / det, 1.0, abs(det) < 1e-20);
        world_normal = cofactor * (v.normal * inv_det);
    } else {
        let model = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);
        let normal = mat3x3<f32>(inst.normal0.xyz, inst.normal1.xyz, inst.normal2.xyz);
        world_pos = (model * vec4<f32>(v.position, 1.0)).xyz + foliage_sway(inst.color, model, v.position, camera.wind);
        world_normal = normal * v.normal;
    }
    o.position = camera.view_projection * vec4<f32>(world_pos, 1.0);
    o.normal = world_normal;
    // OBJ V grows upward; decoded PNG rows grow downward. Convert once here.
    o.uv = vec2<f32>(v.uv.x, 1.0 - v.uv.y) * inst.uv_transform.xy + inst.uv_transform.zw;
    // Instance tint and opacity are constant across the primitive. Fold
    // them into the interpolated color and keep selection separate.
    // Terrain layers are Surface HDR only; here a layered draw shows its base.
    o.base_color = vec4<f32>(inst.base_color.rgb, inst.pbr_params.w) * select(v.vertex_color, vec4<f32>(1.0), inst.normal2.w > 0.5);
    o.emission_color = inst.emission_color.xyz;
    let selection = select(inst.base_color.a, 0.0, inst.response.w > 0.5);
    o.alpha_params = vec3<f32>(selection, inst.pbr_maps.w, inst.response.x);
    o.world_position = world_pos;
    o.layer = object_layer(inst);
    return o;
}
@fragment fn fs(v: Output) -> @location(0) vec4<f32> {
    return shade(v, v.normal);
}
@fragment fn fs_double_sided(v: Output, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return shade(v, select(-v.normal, v.normal, front));
}
fn shade(v: Output, normal: vec3<f32>) -> vec4<f32> {
    let sampled_rgba = textureSample(base_color_texture, base_color_sampler, v.uv);
    let alpha = clamp(sampled_rgba.a * v.base_color.a, 0.0, 1.0);
    if v.alpha_params.y >= 0.0 && alpha < v.alpha_params.y {
        discard;
    }
    let out_alpha = select(1.0, alpha, v.alpha_params.y < -1.5);
    let sampled = sampled_rgba.rgb;
    let albedo = sampled * v.base_color.rgb;
    let highlighted = mix(albedo, vec3<f32>(1.0), v.alpha_params.x);
    if v.alpha_params.z == 2.0 {
        return vec4<f32>(highlighted, out_alpha);
    }
    if lighting.mode_counts.x == 0u {
        let diffuse = max(dot(normalize(normal), normalize(vec3<f32>(0.4, 0.8, 0.6))), 0.0);
        // Preserve V1 arithmetic; zero authored lights never select this path.
        return vec4<f32>(highlighted * (0.28 + 0.72 * diffuse) + v.emission_color, out_alpha);
    }
    let n = normal / sqrt(max(dot(normal, normal), 1e-8));
    var light_sum = lighting.ambient.rgb;
    // A light that leaves the object's layer out adds nothing to it.
    let layer_bit = 1u << v.layer;
    if lighting.mode_counts.z != 0u && (lighting.sun_excluded_layers.x & layer_bit) == 0u {
        var direct = lighting.directional_color_intensity.rgb * max(dot(n, lighting.direction_to_light.xyz), 0.0);
        if sun_shadow.parameters.x > 0.5 { direct *= sun_visibility(v.world_position, n); }
        light_sum += direct;
    }
    for (var i = 0u; i < min(lighting.mode_counts.y, 4u); i++) {
        if (lighting.point_excluded_layers[i] & layer_bit) != 0u {
            continue;
        }
        let point = lighting.points[i];
        let delta = point.position_inverse_range_squared.xyz - v.world_position;
        let d2 = dot(delta, delta);
        let direction = delta / sqrt(max(d2, 1e-8));
        let q = min(d2 * point.position_inverse_range_squared.w, 1.0);
        let smooth_range = 1.0 - q * q;
        var attenuation = smooth_range * smooth_range / (1.0 + d2);
        if lighting.mode_counts.w != 0u && point.color_intensity.w > 0.0 {
            let cone = lighting.spot_cones[i];
            // Squared chord equals 2(1 - cos(theta)) for unit vectors.
            // Normalize independently of the distance attenuation's near floor.
            let chord = delta / sqrt(max(d2, 1e-30)) - cone.xyz;
            let angular = clamp((cone.w - dot(chord, chord)) * point.color_intensity.w, 0.0, 1.0);
            attenuation *= angular * angular;
        }
        light_sum += point.color_intensity.rgb * (max(dot(n, direction), 0.0) * attenuation);
    }
    // Relative diffuse output in the existing SDR target; no HDR/exposure claim.
    return vec4<f32>(clamp(highlighted * light_sum + v.emission_color, vec3<f32>(0.0), vec3<f32>(1.0)), out_alpha);
}
