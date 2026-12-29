// Motion vectors for draws that moved since the previous step of game time.
// Each vertex is placed where the scene pass drew it and again where it was
// at the previous step; the fragment writes the screen-space offset from
// here to there, in NDC, for the pixels this draw covers in the scene depth.
// The target is cleared to UNSET, which means "move with the camera".
struct Velocity {
    // The view-projection the scene pass drew with, its TAA offset included.
    drawn: mat4x4<f32>,
    // This step's view-projection, without an offset.
    current: mat4x4<f32>,
    // The previous step's view-projection, without an offset.
    previous: mat4x4<f32>,
    // Rows 2 and 3 of the inverse projection: view depth from NDC depth.
    depth_z: vec4<f32>,
    depth_w: vec4<f32>,
};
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
// Where an instance was. Rigid (skin.z 0): its previous model matrix.
// Skinned with the same joints (skin.z 1): its previous bones, from skin.x,
// skin.y of them. Skinned otherwise (skin.z 2): the object's motion, a
// matrix from this step's world space to the previous one's. skin.w is one
// more than the row of previous_bones with its previous blend shapes: 0 when
// they rested, 0xffffffff to use this step's.
struct Previous {
    model0: vec4<f32>,
    model1: vec4<f32>,
    model2: vec4<f32>,
    model3: vec4<f32>,
    skin: vec4<u32>,
};
@group(0) @binding(0) var<uniform> velocity: Velocity;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(0) @binding(2) var<storage, read> skin_matrices: array<mat4x4<f32>>;
@group(0) @binding(6) var<storage, read> shape_deltas: array<u32>;
@group(0) @binding(3) var<storage, read> previous: array<Previous>;
@group(0) @binding(4) var<storage, read> previous_bones: array<mat4x4<f32>>;
@group(0) @binding(5) var scene_depth: texture_depth_2d;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
    @builtin(vertex_index) vertex: u32,
};
struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) current: vec4<f32>,
    @location(1) previous: vec4<f32>,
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
@vertex fn vs(v: Vertex, @builtin(instance_index) instance_index: u32) -> Output {
    let inst = instances[instance_index];
    let was = previous[instance_index];
    let previous_model = mat4x4<f32>(was.model0, was.model1, was.model2, was.model3);
    var world = vec4<f32>(0.0);
    var world_before = vec4<f32>(0.0);
    let skin_word = bitcast<u32>(inst.normal1.w);
    let skin_count = skin_word & 1023u;
    var now = v.position;
    if skin_word > 1023u {
        now += shape_move(skin_matrices[(skin_word >> 10u) - 1u], v.vertex).position;
    }
    var then = v.position;
    if was.skin.w == 0xffffffffu {
        then = now;
    } else if was.skin.w > 0u {
        then += shape_move(previous_bones[was.skin.w - 1u], v.vertex).position;
    }
    let local = vec4<f32>(now, 1.0);
    let local_before = vec4<f32>(then, 1.0);
    if skin_count > 0u {
        let base = bitcast<u32>(inst.normal0.w);
        let limit = skin_count - 1u;
        let skin_mat = skin_matrices[base + min(v.joints.x, limit)] * v.weights.x
            + skin_matrices[base + min(v.joints.y, limit)] * v.weights.y
            + skin_matrices[base + min(v.joints.z, limit)] * v.weights.z
            + skin_matrices[base + min(v.joints.w, limit)] * v.weights.w;
        world = vec4<f32>((skin_mat * local).xyz, 1.0);
        if was.skin.z == 1u {
            let before = was.skin.x;
            let last = was.skin.y - 1u;
            let skin_before = previous_bones[before + min(v.joints.x, last)] * v.weights.x
                + previous_bones[before + min(v.joints.y, last)] * v.weights.y
                + previous_bones[before + min(v.joints.z, last)] * v.weights.z
                + previous_bones[before + min(v.joints.w, last)] * v.weights.w;
            world_before = vec4<f32>((skin_before * local_before).xyz, 1.0);
        } else {
            world_before = vec4<f32>((previous_model * world).xyz, 1.0);
        }
    } else {
        let model = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);
        world = vec4<f32>((model * local).xyz, 1.0);
        world_before = vec4<f32>((previous_model * local_before).xyz, 1.0);
    }
    var o: Output;
    o.position = velocity.drawn * world;
    o.current = velocity.current * world;
    o.previous = velocity.previous * world_before;
    return o;
}

// Distance in front of the camera for an NDC depth.
fn view_depth(depth: f32) -> f32 {
    let at = vec4<f32>(0.0, 0.0, depth, 1.0);
    return abs(dot(velocity.depth_z, at) / dot(velocity.depth_w, at));
}

@fragment fn fs(o: Output) -> @location(0) vec4<f32> {
    let here = view_depth(o.position.z);
    // The depth change across one pixel: the scene's depth sample 0 may sit
    // up to half a pixel from the centre under MSAA.
    let slope = fwidth(here);
    let pixel = vec2<i32>(o.position.xy);
    let scene = view_depth(textureLoad(scene_depth, pixel, 0));
    // Not the surface the scene drew here: something stands in front.
    if abs(scene - here) > slope + 0.002 * here {
        discard;
    }
    if o.previous.w <= 1.0e-6 || o.current.w <= 1.0e-6 {
        discard;
    }
    let moved = o.previous.xy / o.previous.w - o.current.xy / o.current.w;
    // Far off screen or not a number: leave it to the camera.
    if !all(abs(moved) < vec2<f32>(1024.0)) {
        discard;
    }
    return vec4<f32>(moved, 0.0, 0.0);
}
