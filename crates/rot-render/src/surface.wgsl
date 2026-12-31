const LOCAL_REFLECTIONS: bool = false;
const LIGHT_PROBES: bool = false;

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
@group(1) @binding(2) var roughness_texture: texture_2d<f32>;
@group(1) @binding(3) var metallic_texture: texture_2d<f32>;
// Layer 0 is the Normal map; a terrain with layer normal maps adds them
// as layers 1 to 3.
@group(1) @binding(4) var normal_texture: texture_2d_array<f32>;
@group(1) @binding(5) var emissive_texture: texture_2d<f32>;
@group(1) @binding(6) var occlusion_texture: texture_2d<f32>;
// Painted terrain layers 1 to 3; the Base Color texture is layer 0. Without
// terrain layers, 7 and 8 hold the shader textures texture_a and texture_b.
@group(1) @binding(7) var terrain_layer1: texture_2d<f32>;
@group(1) @binding(8) var terrain_layer2: texture_2d<f32>;
@group(1) @binding(9) var terrain_layer3: texture_2d<f32>;
// A material shader's named parameters, one per lane in declaration order;
// the fifth vec4 holds terrain layers 1 to 3's tiling multipliers in xyz
// and their normal strengths, coded, in w (terrain_layers.rs).
@group(1) @binding(10) var<uniform> material_parameters: array<vec4<f32>, 5>;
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
struct IblUniform {
    // x: enabled (>0.5), y: show_backdrop (>0.5), z: intensity, w: sun_enabled (>0.5)
    params: vec4<f32>,
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    ground: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    sh: array<vec4<f32>, 9>,
    fog_color_mode: vec4<f32>,
    fog_params: vec4<f32>,
    fog_extra: vec4<f32>,
};
struct ClusterParams {
    view: mat4x4<f32>,
    inv_projection: mat4x4<f32>,
    screen_z_params: vec4<f32>,
    slice_params: vec4<f32>,
    grid_counts: vec4<u32>,
};
struct LocalLight {
    position_range: vec4<f32>,
    color_inv_range_sq: vec4<f32>,
    spot_axis_outer: vec4<f32>,
    params: vec3<f32>,
    // Bit n: objects on layer n get no light from it.
    excluded_layers: u32,
};
@group(2) @binding(0) var<uniform> lighting: Lighting;
@group(2) @binding(1) var ibl_specular: texture_cube<f32>;
// One 64x64 layer; light_shapes.rs binds larger pages here.
@group(2) @binding(2) var ibl_brdf_lut: texture_2d_array<f32>;
@group(2) @binding(3) var ibl_sampler: sampler;
@group(2) @binding(4) var<uniform> ibl: IblUniform;
@group(2) @binding(5) var<uniform> cluster_params: ClusterParams;
@group(2) @binding(6) var<storage, read> local_lights: array<LocalLight>;
@group(2) @binding(7) var<storage, read> cluster_counts: array<u32>;
@group(2) @binding(8) var<storage, read> cluster_indices: array<u32>;
@group(2) @binding(9) var local_specular: texture_2d_array<f32>;
// Instances contain two probe row indices and two weights. A probe row is
// (cube index, cos(yaw), sin(yaw), intensity).
@group(2) @binding(10) var<storage, read> reflection_rows: array<vec4<f32>>;
// The opaque scene's depth, for the blended draws of a frame that read it;
// elsewhere a one-texel far depth. Multisampled targets declare
// texture_depth_multisampled_2d here (scene_pipeline.rs) and read sample 0.
@group(2) @binding(11) var scene_depth_texture: texture_depth_2d;
// Row 0: x > 0.5 when this view has Light Probes, y the first table row.
// Then one row per instance (two probe indices, two weights) and nine
// irradiance coefficients per probe, intensity applied.
@group(2) @binding(12) var<storage, read> light_probe_rows: array<vec4<f32>>;
struct CsmShadowUniform {
    matrices: array<mat4x4<f32>, 4>,
    split_depths: vec4<f32>,
    bias_params: array<vec4<f32>, 4>,
    csm_flags: vec4<f32>,
    atlas_info: vec4<f32>,
    // x: Sun filter radius in shadow texels (0 keeps the 3x3 filter),
    // y: view depth where shadows start to fade (0 cuts off at the reach).
    soft: vec4<f32>,
};
struct LocalShadowEntry {
    view_projection: mat4x4<f32>,
    atlas_rect: vec4<f32>,
    bias_params: vec4<f32>,
    // x: filter radius in atlas texels (0 keeps the 3x3 filter),
    // y: one texel's width per metre from the light,
    // z: for a Point Light, how its surfaces' slopes scale; 0 for others.
    soft: vec4<f32>,
};
@group(3) @binding(3) var<uniform> csm_shadow: CsmShadowUniform;
@group(3) @binding(4) var csm_depth: texture_depth_2d_array;
@group(3) @binding(5) var local_shadow_atlas: texture_depth_2d;
@group(3) @binding(6) var<storage, read> local_shadows: array<LocalShadowEntry>;

fn sample_csm_cascade(cascade_idx: u32, world: vec3<f32>, normal: vec3<f32>) -> f32 {
    let bp = csm_shadow.bias_params[cascade_idx];
    let light_clip = csm_shadow.matrices[cascade_idx] * vec4<f32>(world + normal * bp.z, 1.0);
    let ndc = light_clip.xyz / light_clip.w;
    if abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0 || ndc.z < 0.0 || ndc.z > 1.0 {
        return 1.0;
    }
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if csm_shadow.soft.x > 0.0 {
        return soft_csm_cascade(cascade_idx, uv, ndc.z, normal, bp, csm_shadow.soft.x);
    }
    let texel = floor(uv / bp.x);
    let reference = max(ndc.z - bp.y, 0.0);
    var visibility = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let sample_uv = (texel + vec2<f32>(f32(x), f32(y)) + vec2<f32>(0.5)) * bp.x;
            visibility += textureSampleCompareLevel(
                csm_depth,
                sun_compare,
                sample_uv,
                i32(cascade_idx),
                reference,
            );
        }
    }
    return visibility / 9.0;
}

// One comparison filtered between the four texels around a point given
// in texel units of a cascade.
fn csm_bilinear(cascade_idx: u32, texel_pos: vec2<f32>, inv: f32, reference: f32) -> f32 {
    let base = floor(texel_pos - vec2<f32>(0.5));
    let f = texel_pos - vec2<f32>(0.5) - base;
    let g = textureGatherCompare(
        csm_depth,
        sun_compare,
        (base + vec2<f32>(1.0)) * inv,
        i32(cascade_idx),
        reference,
    );
    return mix(mix(g.w, g.z, f.x), mix(g.x, g.y, f.x), f.y);
}

// Softness: 4x4 filtered comparisons spread over the radius, on a grid fixed
// to the shadow map's texels, so the edge holds still as the camera moves.
// Each comparison takes its depth from the receiver's plane, so the wider
// filter adds no acne on slopes and needs no extra bias at contact.
fn soft_csm_cascade(
    cascade_idx: u32,
    uv: vec2<f32>,
    ndc_z: f32,
    normal: vec3<f32>,
    bp: vec4<f32>,
    radius: f32,
) -> f32 {
    let m = csm_shadow.matrices[cascade_idx];
    let a0 = vec3<f32>(m[0].x, m[1].x, m[2].x);
    let a1 = vec3<f32>(m[0].y, m[1].y, m[2].y);
    let a2 = vec3<f32>(m[0].z, m[1].z, m[2].z);
    let l0 = max(length(a0), 1e-12);
    let l1 = max(length(a1), 1e-12);
    let l2 = max(length(a2), 1e-12);
    let toward_light = max(-dot(normal, a2) / l2, 0.25);
    let gx = dot(normal, a0) / l0 * l2 / (toward_light * l0);
    let gy = dot(normal, a1) / l1 * l2 / (toward_light * l1);
    let texel = uv / bp.x;
    let step = radius * 0.5;
    var visibility = 0.0;
    for (var j = 0; j < 4; j = j + 1) {
        for (var i = 0; i < 4; i = i + 1) {
            let offset = (vec2<f32>(f32(i), f32(j)) - vec2<f32>(1.5)) * step;
            let plane = (gx * offset.x - gy * offset.y) * 2.0 * bp.x;
            let reference = max(ndc_z + plane - bp.y, 0.0);
            visibility += csm_bilinear(cascade_idx, texel + offset, bp.x, reference);
        }
    }
    return visibility / 16.0;
}

fn csm_cascade_index(view_depth: f32) -> u32 {
    let count = u32(max(csm_shadow.csm_flags.y, 1.0));
    if count > 1u && view_depth > csm_shadow.csm_flags.z {
        return 4u;
    }
    var cascade = count - 1u;
    for (var i = 0u; i < 3u; i = i + 1u) {
        if i + 1u < count && view_depth <= csm_shadow.split_depths[i] {
            cascade = i;
            break;
        }
    }
    return cascade;
}

// Shadow Distance fades the last part of the reach instead of cutting off.
fn csm_sun_visibility(world: vec3<f32>, normal: vec3<f32>, view_depth: f32) -> f32 {
    let vis = csm_cascaded_visibility(world, normal, view_depth);
    let fade_start = csm_shadow.soft.y;
    if fade_start > 0.0 && view_depth > fade_start {
        let reach = max(csm_shadow.csm_flags.z - fade_start, 1e-4);
        return mix(vis, 1.0, clamp((view_depth - fade_start) / reach, 0.0, 1.0));
    }
    return vis;
}

fn csm_cascaded_visibility(world: vec3<f32>, normal: vec3<f32>, view_depth: f32) -> f32 {
    let count = u32(max(csm_shadow.csm_flags.y, 1.0));
    let cascade = csm_cascade_index(view_depth);
    if cascade >= count {
        return 1.0;
    }
    let vis = sample_csm_cascade(cascade, world, normal);
    if cascade + 1u < count {
        let split_far = csm_shadow.split_depths[cascade];
        let split_prev = select(0.0, csm_shadow.split_depths[cascade - 1u], cascade > 0u);
        let span = max(split_far - split_prev, 1e-3);
        let blend_start = split_far - span * max(csm_shadow.csm_flags.w, 0.01);
        if view_depth > blend_start {
            let t = clamp((view_depth - blend_start) / max(split_far - blend_start, 1e-4), 0.0, 1.0);
            let next_vis = sample_csm_cascade(cascade + 1u, world, normal);
            return mix(vis, next_vis, t);
        }
    }
    return vis;
}

fn cluster_coords(frag_xy: vec2<f32>, view_depth: f32) -> vec4<u32> {
    let gx = max(cluster_params.grid_counts.x, 1u);
    let gy = max(cluster_params.grid_counts.y, 1u);
    let gz = max(cluster_params.grid_counts.z, 1u);
    let cx = min(
        u32(max(frag_xy.x, 0.0) / max(cluster_params.screen_z_params.x, 1.0) * f32(gx)),
        gx - 1u,
    );
    let cy = min(
        u32(max(frag_xy.y, 0.0) / max(cluster_params.screen_z_params.y, 1.0) * f32(gy)),
        gy - 1u,
    );
    var cz: u32;
    if cluster_params.slice_params.z >= 0.5 {
        cz = u32(clamp(
            floor(view_depth * cluster_params.slice_params.x + cluster_params.slice_params.y),
            0.0,
            f32(gz - 1u),
        ));
    } else {
        cz = u32(clamp(
            floor(log2(max(view_depth, 1e-5)) * cluster_params.slice_params.x + cluster_params.slice_params.y),
            0.0,
            f32(gz - 1u),
        ));
    }
    let idx = cx + cy * gx + cz * gx * gy;
    return vec4<u32>(cx, cy, cz, idx);
}

fn cluster_heatmap(count: u32) -> vec3<f32> {
    if count == 0u {
        return vec3<f32>(0.03, 0.06, 0.14);
    }
    if count <= 4u {
        let t = f32(count - 1u) / 3.0;
        return mix(vec3<f32>(0.08, 0.35, 0.90), vec3<f32>(0.10, 0.85, 0.45), t);
    }
    if count <= 12u {
        let t = f32(count - 4u) / 8.0;
        return mix(vec3<f32>(0.10, 0.85, 0.45), vec3<f32>(0.95, 0.85, 0.10), t);
    }
    if count < 64u {
        let t = f32(count - 12u) / 51.0;
        return mix(vec3<f32>(0.95, 0.85, 0.10), vec3<f32>(0.95, 0.15, 0.10), t);
    }
    return vec3<f32>(0.95, 0.10, 0.90);
}

fn point_face_index(offset_from_light: vec3<f32>) -> u32 {
    let a = abs(offset_from_light);
    if a.x >= a.y && a.x >= a.z {
        return select(1u, 0u, offset_from_light.x >= 0.0);
    }
    if a.y >= a.x && a.y >= a.z {
        return select(3u, 2u, offset_from_light.y >= 0.0);
    }
    return select(5u, 4u, offset_from_light.z >= 0.0);
}

// The plane of the triangle being shaded, from its position's derivatives.
var<private> surface_plane: vec3<f32>;

fn local_shadow_visibility(light: LocalLight, world: vec3<f32>, normal: vec3<f32>) -> f32 {
    if csm_shadow.atlas_info.x < 0.5 || light.params.y < -0.5 {
        return 1.0;
    }
    let base_tile = u32(light.params.y);
    let tile_offset = select(
        point_face_index(world - light.position_range.xyz),
        0u,
        light.params.x > 0.0,
    );
    let entry = local_shadows[base_tile + tile_offset];
    let world_biased = world + normal * entry.bias_params.y;
    let clip = entry.view_projection * vec4<f32>(world_biased, 1.0);
    if clip.w <= 1e-5 {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    if abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0 || ndc.z < 0.0 || ndc.z > 1.0 {
        return 1.0;
    }
    let local_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let atlas_uv = entry.atlas_rect.xy + local_uv * entry.atlas_rect.zw;
    let inv = entry.bias_params.z;
    let pad = inv * 1.5;
    let uv_min = entry.atlas_rect.xy + vec2<f32>(pad);
    let uv_max = entry.atlas_rect.xy + entry.atlas_rect.zw - vec2<f32>(pad);
    // How the depth of the surface's own plane changes from texel to texel of
    // a Point Light's map. Depth there is a + b / w for the distance w along
    // the map's axis, and a plane's 1 / w is linear across the map, so its
    // depth is too. The six maps lie a quarter turn apart: with one depth for
    // the whole filter the same floor was clean under the light and shaded
    // itself past the seams.
    let height = dot(surface_plane, world_biased - light.position_range.xyz);
    let slope = surface_plane * (entry.soft.z / select(height, 1e-6, abs(height) < 1e-6));
    if entry.soft.x > 0.0 {
        return soft_local_visibility(light, world_biased, normal, base_tile, entry.soft, slope);
    }
    let vp = entry.view_projection;
    let right = dot(slope, vec3<f32>(vp[0].x, vp[1].x, vp[2].x));
    let down = -dot(slope, vec3<f32>(vp[0].y, vp[1].y, vp[2].y));
    // Each sample blends texels up to one further away.
    let reference = ndc.z - entry.bias_params.x - abs(right) - abs(down);
    var visibility = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let sample_uv = clamp(atlas_uv + vec2<f32>(f32(x), f32(y)) * inv, uv_min, uv_max);
            visibility += textureSampleCompareLevel(
                local_shadow_atlas,
                sun_compare,
                sample_uv,
                // Where the plane is farther the point's own depth serves, as
                // what stands on the surface there would shade it.
                max(reference + min(f32(x) * right + f32(y) * down, 0.0), 0.0),
            );
        }
    }
    return visibility / 9.0;
}

fn atlas_bilinear(texel_pos: vec2<f32>, inv: f32, reference: f32) -> f32 {
    let base = floor(texel_pos - vec2<f32>(0.5));
    let f = texel_pos - vec2<f32>(0.5) - base;
    let g = textureGatherCompare(
        local_shadow_atlas,
        sun_compare,
        (base + vec2<f32>(1.0)) * inv,
        reference,
    );
    return mix(mix(g.w, g.z, f.x), mix(g.x, g.y, f.x), f.y);
}

// Softness for Spot and Point Lights: 4x4 filtered comparisons at points on
// the receiver's plane, each projected into its own tile with its own depth,
// so the wider filter adds no acne on slopes and needs no extra bias.
fn soft_local_visibility(
    light: LocalLight,
    center: vec3<f32>,
    normal: vec3<f32>,
    base_tile: u32,
    soft: vec4<f32>,
    slope: vec3<f32>,
) -> f32 {
    // One texel of the plane's slope, on whichever of the six maps it is
    // steepest: each comparison blends texels up to one away.
    let steep = abs(slope);
    let nearer = steep.x + steep.y + steep.z - min(steep.x, min(steep.y, steep.z));
    let n = normalize(normal);
    let helper = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let tangent = normalize(cross(helper, n));
    let bitangent = cross(n, tangent);
    let texel_world = length(center - light.position_range.xyz) * soft.y;
    let step = soft.x * 0.5 * texel_world;
    var visibility = 0.0;
    for (var j = 0; j < 4; j = j + 1) {
        for (var i = 0; i < 4; i = i + 1) {
            let offset = (vec2<f32>(f32(i), f32(j)) - vec2<f32>(1.5)) * step;
            let tap = center + tangent * offset.x + bitangent * offset.y;
            let face = select(
                point_face_index(tap - light.position_range.xyz),
                0u,
                light.params.x > 0.0,
            );
            let entry = local_shadows[base_tile + face];
            let clip = entry.view_projection * vec4<f32>(tap, 1.0);
            let ndc = clip.xyz / max(clip.w, 1e-5);
            if clip.w <= 1e-5 || abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0 || ndc.z < 0.0 || ndc.z > 1.0 {
                visibility += 1.0;
                continue;
            }
            let local_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
            let inv = entry.bias_params.z;
            let pad = inv * 1.5;
            let atlas_uv = clamp(
                entry.atlas_rect.xy + local_uv * entry.atlas_rect.zw,
                entry.atlas_rect.xy + vec2<f32>(pad),
                entry.atlas_rect.xy + entry.atlas_rect.zw - vec2<f32>(pad),
            );
            let reference = max(ndc.z - entry.bias_params.x - nearer, 0.0);
            visibility += atlas_bilinear(atlas_uv / inv, inv, reference);
        }
    }
    return visibility / 16.0;
}
struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tangent: vec4<f32>,
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
    @location(6) vertex_color: vec4<f32>,
    @builtin(vertex_index) vertex: u32,
};
struct VertexWhite {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tangent: vec4<f32>,
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
    @builtin(vertex_index) vertex: u32,
};
struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    // Terrain layer shares in xyz; w is 1 when the draw blends layers.
    @location(1) terrain_weights: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) base_color: vec4<f32>,
    @location(4) world_position: vec3<f32>,
    @location(5) @interpolate(flat) response: vec4<f32>,
    @location(6) @interpolate(flat) emission_color: vec4<f32>,
    @location(7) tangent: vec4<f32>,
    // Metallic, normal scale, occlusion strength and the object's layer.
    @location(8) @interpolate(flat) pbr_params: vec4<f32>,
    @location(9) @interpolate(flat) pbr_maps: vec4<f32>,
    // The instance drawn: its reflection rows, and its model matrix for
    // object_position.
    @location(10) @interpolate(flat) instance: u32,
};
@vertex fn vs(v: Vertex, @builtin(instance_index) instance_index: u32) -> Output {
    return emit_vertex(v, instance_index, true);
}
@vertex fn vs_white(v: VertexWhite, @builtin(instance_index) instance_index: u32) -> Output {
    return emit_vertex(Vertex(v.position, v.normal, v.uv, v.tangent, v.joints, v.weights, vec4<f32>(1.0), v.vertex), instance_index, false);
}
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
// The layer of the object an instance draws, 0 to 31. normal2.w holds it
// beside the terrain layer flag: -layer, or 1 + layer for a draw with
// terrain layers (light_layers.rs).
fn object_layer(inst: Instance) -> u32 {
    return u32(select(-inst.normal2.w, inst.normal2.w - 1.0, inst.normal2.w > 0.5));
}
fn emit_vertex(rest: Vertex, instance_index: u32, painted: bool) -> Output {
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
    var world_tangent = vec3<f32>(0.0);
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
        world_tangent = (skin_mat * vec4<f32>(v.tangent.xyz, 0.0)).xyz;
    } else {
        let model = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);
        let normal = mat3x3<f32>(inst.normal0.xyz, inst.normal1.xyz, inst.normal2.xyz);
        world_pos = (model * vec4<f32>(v.position, 1.0)).xyz + foliage_sway(inst.color, model, v.position, camera.wind);
        world_normal = normal * v.normal;
        world_tangent = (model * vec4<f32>(v.tangent.xyz, 0.0)).xyz;
    }
    o.position = camera.view_projection * vec4<f32>(world_pos, 1.0);
    o.normal = world_normal;
    // OBJ V grows upward; decoded PNG rows grow downward. Convert once here.
    o.uv = vec2<f32>(v.uv.x, 1.0 - v.uv.y) * inst.uv_transform.xy + inst.uv_transform.zw;
    // Instance tint and opacity are constant across the primitive. Fold
    // them into the interpolated color and keep selection separate.
    // A material with terrain layers reads vertex colour as layer shares;
    // a mesh without colours is all base.
    let layered = inst.normal2.w > 0.5;
    o.base_color = vec4<f32>(inst.base_color.rgb, inst.pbr_params.w) * select(v.vertex_color, vec4<f32>(1.0), layered);
    o.terrain_weights = vec4<f32>(select(vec3<f32>(0.0), v.vertex_color.rgb, painted), select(0.0, 1.0, layered));
    o.response = vec4<f32>(inst.response.xyz, select(inst.base_color.a, 0.0, inst.response.w > 0.5));
    o.emission_color = inst.emission_color;
    o.world_position = world_pos;
    o.tangent = vec4<f32>(safe_unit(world_tangent), v.tangent.w);
    // The fragment stage has the opacity in base_color.a already.
    o.pbr_params = vec4<f32>(inst.pbr_params.xyz, f32(object_layer(inst)));
    o.pbr_maps = inst.pbr_maps;
    o.instance = instance_index;
    return o;
}
// Direct-lit metallic-roughness PBR: GGX NDF, height-correlated Smith visibility,
// Schlick Fresnel F0 = mix(0.04, albedo, metallic), energy-shared Lambert diffuse.
fn safe_unit(value: vec3<f32>) -> vec3<f32> {
    return value * inverseSqrt(max(dot(value, value), 1e-20));
}
fn tangent_normal(sampled: vec3<f32>, reconstruct_z: bool) -> vec3<f32> {
    var n = sampled * 2.0 - vec3<f32>(1.0);
    if reconstruct_z {
        n.z = sqrt(max(1.0 - dot(n.xy, n.xy), 0.0));
    }
    return n;
}

// What the diffuse part keeps at a slant, where the reflection takes more. The
// Fresnel term at the half vector does not follow the view, so without this
// white gave back up to 1.35 of the light at 80 degrees. Straight on it is 1.
fn rot_diffuse_share(nv: f32, roughness: f32) -> f32 {
    let alpha = roughness * roughness;
    let slant = 1.0 - clamp(nv, 0.0, 1.0);
    let slant2 = slant * slant;
    return 1.0 - slant2 * slant2 * slant / (1.0 + (6.0 + 54.0 * alpha) * alpha * slant2);
}
fn direct_response(albedo: vec3<f32>, n: vec3<f32>, view: vec3<f32>, light: vec3<f32>, response: vec4<f32>, metallic: f32) -> vec3<f32> {
    let nl = max(dot(n, light), 0.0);
    if response.x < 0.5 { return albedo * nl; }
    let nv = max(dot(n, view), 0.0);
    if nl <= 0.0 || nv <= 0.0 { return vec3<f32>(0.0); }
    let half_vector = safe_unit(view + light);
    let nh = max(dot(n, half_vector), 0.0);
    let vh = clamp(dot(view, half_vector), 0.0, 1.0);
    let roughness = clamp(response.y, 0.08, 1.0);
    let alpha = roughness * roughness;
    let a2 = alpha * alpha;
    // This form avoids cancellation close to NdotH=1 at low roughness.
    let cross_nh = cross(n, half_vector);
    let denominator = dot(cross_nh, cross_nh) + a2 * nh * nh;
    let distribution = a2 / (3.14159265359 * max(denominator * denominator, 1e-20));
    let lambda_v = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    let lambda_l = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    let visibility = 0.5 / max(lambda_v + lambda_l, 1e-20);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
    let diffuse = albedo * (1.0 - metallic) * ((vec3<f32>(1.0) - fresnel) / 3.14159265359)
        * rot_diffuse_share(nv, roughness);
    return (diffuse + distribution * visibility * fresnel) * nl;
}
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
// Saturate at the finite RGBA16F storage ceiling. Permitted grazing GGX
// configurations can exceed it even with bounded lights and roughness>=.08.
// This storage safeguard loses radiance above65504; it is not energy preservation.
fn hdr_storage(radiance: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(clamp(radiance, vec3<f32>(0.0), vec3<f32>(65504.0)), 1.0);
}
@fragment fn fs(v: Output) -> @location(0) vec4<f32> {
    return shade(v, v.normal);
}
@fragment fn fs_double_sided(v: Output, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return shade(v, select(-v.normal, v.normal, front));
}
// The surface's own UV gradients, for a material function that samples
// the Base Color texture at another UV after a discard.
var<private> material_uv_dx: vec2<f32>;
var<private> material_uv_dy: vec2<f32>;
// The instance being shaded, for object_position.
var<private> material_instance: u32;
// The Normal map's state: 0 none, 1 RGB, 2 two-channel (BC5).
var<private> material_normal_map: f32;
// What a material function's base_texture(uv) and the other map reads see.
// An empty slot reads the binding's fallback: white, or a flat normal.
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
// The material's own shader textures share terrain layers 1 and 2; a
// material has one or the other. An empty slot reads white.
fn rot_texture_a(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(terrain_layer1, base_color_sampler, uv, material_uv_dx, material_uv_dy);
}
fn rot_texture_b(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(terrain_layer2, base_color_sampler, uv, material_uv_dx, material_uv_dy);
}
// texture_a with the caller's own UV gradients, for a UV the surface's
// mesh does not carry, such as a decal's projection.
fn rot_texture_a_grad(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(terrain_layer1, base_color_sampler, uv, dx, dy);
}
fn rot_texture_b_grad(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    return textureSampleGrad(terrain_layer2, base_color_sampler, uv, dx, dy);
}
// `world` in the drawn mesh's own space: the inverse of its model matrix,
// whose linear part is the transpose of the normal matrix.
fn rot_object_position(world: vec3<f32>) -> vec3<f32> {
    let inst = instances[material_instance];
    let offset = world - inst.model3.xyz;
    return vec3<f32>(dot(inst.normal0.xyz, offset), dot(inst.normal1.xyz, offset), dot(inst.normal2.xyz, offset));
}
// The view-space point at `ndc` for a depth-buffer value.
fn rot_view_point(ndc: vec2<f32>, depth: f32) -> vec3<f32> {
    let point = cluster_params.inv_projection * vec4<f32>(ndc, depth, 1.0);
    return point.xyz / point.w;
}
// The world position of the opaque surface seen through the pixel `offset`
// pixels (rounded) from where `world` falls on screen. Where nothing opaque
// is there, the pixel is off screen or the depth is not bound, a point
// 1,000 metres along that pixel's ray.
fn rot_scene_position(world: vec3<f32>, offset: vec2<f32>) -> vec3<f32> {
    let clip = camera.view_projection * vec4<f32>(world, 1.0);
    let ndc = clip.xy / max(clip.w, 1e-6);
    let size = vec2<i32>(textureDimensions(scene_depth_texture));
    let pixel = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * vec2<f32>(size);
    let texel = vec2<i32>(floor(pixel)) + vec2<i32>(round(offset));
    let inside = all(texel >= vec2<i32>(0)) && all(texel < size);
    let clamped = clamp(texel, vec2<i32>(0), size - vec2<i32>(1));
    let depth = textureLoad(scene_depth_texture, clamped, 0);
    let centre = (vec2<f32>(texel) + vec2<f32>(0.5)) / vec2<f32>(size);
    let at = vec2<f32>(centre.x * 2.0 - 1.0, 1.0 - centre.y * 2.0);
    var view_point = rot_view_point(at, depth);
    if !inside || depth >= 1.0 || clip.w <= 0.0 {
        let near = rot_view_point(at, 0.0);
        view_point = near + safe_unit(rot_view_point(at, 0.5) - near) * 1000.0;
    }
    // The view matrix is rigid: its inverse rotation is its transpose.
    let view = cluster_params.view;
    let local = view_point - view[3].xyz;
    return vec3<f32>(dot(view[0].xyz, local), dot(view[1].xyz, local), dot(view[2].xyz, local));
}
// Metres from `world` to the opaque surface behind it along the view ray,
// at least 0; 1,000 when nothing is behind or the depth is not bound.
fn rot_scene_depth(world: vec3<f32>) -> f32 {
    let far = 1000.0;
    let clip = camera.view_projection * vec4<f32>(world, 1.0);
    if clip.w <= 0.0 {
        return far;
    }
    let ndc = clip.xyz / clip.w;
    let size = textureDimensions(scene_depth_texture);
    let pixel = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * vec2<f32>(size);
    let texel = min(vec2<u32>(max(pixel, vec2<f32>(0.0))), size - vec2<u32>(1u));
    let depth = textureLoad(scene_depth_texture, texel, 0);
    if depth >= 1.0 {
        return far;
    }
    let behind_h = cluster_params.inv_projection * vec4<f32>(ndc.xy, depth, 1.0);
    let behind = behind_h.xyz / behind_h.w;
    let here = (cluster_params.view * vec4<f32>(world, 1.0)).xyz;
    // The view looks down -Z: the opaque point is behind when further.
    if behind.z >= here.z {
        return 0.0;
    }
    return min(distance(behind, here), far);
}
// The tangent-space normal, decoded as the built-in Normal map path does.
fn rot_normal_texture(uv: vec2<f32>) -> vec3<f32> {
    if material_normal_map < 0.5 {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return tangent_normal(
        textureSampleGrad(normal_texture, base_color_sampler, uv, 0, material_uv_dx, material_uv_dy).xyz,
        material_normal_map > 1.5,
    );
}
// Blend the base texel with layers 1 to 3 by their painted shares,
// sampling only the layers this fragment uses. Each layer repeats at its
// own multiple of the material's tiling; scaled gradients keep its mips.
fn terrain_ground(base: vec3<f32>, w: vec3<f32>, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    let s = material_parameters[4].xyz;
    var ground = base * max(1.0 - (w.x + w.y + w.z), 0.0);
    if w.x > 0.0 {
        ground += textureSampleGrad(terrain_layer1, base_color_sampler, uv * s.x, dx * s.x, dy * s.x).rgb * w.x;
    }
    if w.y > 0.0 {
        ground += textureSampleGrad(terrain_layer2, base_color_sampler, uv * s.y, dx * s.y, dy * s.y).rgb * w.y;
    }
    if w.z > 0.0 {
        ground += textureSampleGrad(terrain_layer3, base_color_sampler, uv * s.z, dx * s.z, dy * s.z).rgb * w.z;
    }
    return ground;
}
// One layer's tangent-space normal, weighted by its share: flat without a
// map (strength 0), otherwise its map's normal scaled as the Normal map is.
fn terrain_layer_normal(layer: i32, share: f32, strength: f32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    if share <= 0.0 {
        return vec3<f32>(0.0);
    }
    if strength <= 0.0 {
        return vec3<f32>(0.0, 0.0, share);
    }
    let raw = tangent_normal(textureSampleGrad(normal_texture, base_color_sampler, uv, layer, dx, dy).xyz, false);
    return safe_unit(vec3<f32>(raw.xy * strength, raw.z)) * share;
}
// Blend the base's tangent-space normal with layers 1 to 3's by the same
// shares and tilings as terrain_ground. Their maps are normal_texture's
// layers 1 to 3; a material without layer normal maps keeps the base's.
fn terrain_normal(base: vec3<f32>, w: vec3<f32>, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    let code = material_parameters[4].w;
    if code < 0.5 {
        return base;
    }
    let packed = u32(code + 0.5) - 1u;
    let strength = vec3<f32>(f32(packed % 201u), f32((packed / 201u) % 201u), f32(packed / 40401u)) * 0.01;
    let s = material_parameters[4].xyz;
    var blended = base * max(1.0 - (w.x + w.y + w.z), 0.0);
    blended += terrain_layer_normal(1, w.x, strength.x, uv * s.x, dx * s.x, dy * s.x);
    blended += terrain_layer_normal(2, w.y, strength.y, uv * s.y, dx * s.y, dy * s.y);
    blended += terrain_layer_normal(3, w.z, strength.z, uv * s.z, dx * s.z, dy * s.z);
    return safe_unit(blended);
}
// Inverse projection of ibl_bake.wgsl's six faces. Local mips render
// past their edges at 4/3 scale so their array layers filter without seams.
fn local_face_uv(direction: vec3<f32>, face: u32) -> vec2<f32> {
    var st: vec2<f32>;
    switch face {
        case 0u: { st = vec2<f32>(-direction.z, direction.y); }
        case 1u: { st = vec2<f32>(direction.z, direction.y); }
        case 2u: { st = vec2<f32>(direction.x, -direction.z); }
        case 3u: { st = vec2<f32>(direction.x, direction.z); }
        case 4u: { st = vec2<f32>(direction.x, direction.y); }
        default: { st = vec2<f32>(-direction.x, direction.y); }
    }
    let major = max(abs(direction.x), max(abs(direction.y), abs(direction.z)));
    return vec2<f32>(0.5) + vec2<f32>(st.x, -st.y) * (0.375 / max(major, 1e-8));
}

fn sample_local_reflection(row: f32, direction: vec3<f32>, lod: f32, weight: f32) -> vec3<f32> {
    let probe = reflection_rows[u32(row)];
    let rotated = vec3<f32>(
        probe.y * direction.x - probe.z * direction.z,
        direction.y,
        probe.z * direction.x + probe.y * direction.z,
    );
    let face = point_face_index(rotated);
    let uv = local_face_uv(rotated, face);
    let hdr = textureSampleLevel(local_specular, ibl_sampler, uv, i32(probe.x) * 6 + i32(face), lod).rgb;
    return min(hdr * (probe.w * weight), vec3<f32>(65504.0));
}
fn light_probe_irradiance(probe: f32, n: vec3<f32>) -> vec3<f32> {
    let base = u32(light_probe_rows[0].y) + u32(probe) * 9u;
    return max(
        light_probe_rows[base].xyz
        + light_probe_rows[base + 1u].xyz * n.y
        + light_probe_rows[base + 2u].xyz * n.z
        + light_probe_rows[base + 3u].xyz * n.x
        + light_probe_rows[base + 4u].xyz * (n.x * n.y)
        + light_probe_rows[base + 5u].xyz * (n.y * n.z)
        + light_probe_rows[base + 6u].xyz * (3.0 * n.z * n.z - 1.0)
        + light_probe_rows[base + 7u].xyz * (n.x * n.z)
        + light_probe_rows[base + 8u].xyz * (n.x * n.x - n.y * n.y),
        vec3<f32>(0.0),
    );
}
fn shade(input: Output, normal: vec3<f32>) -> vec4<f32> {
    // A material position function moves the point lit, so the rest of
    // the shading reads the copy.
    var v = input;
    material_instance = v.instance;
    // Material position hook
    let sampled_rgba = textureSample(base_color_texture, base_color_sampler, v.uv);
    let sampled = sampled_rgba.rgb;
    let alpha = clamp(sampled_rgba.a * v.base_color.a, 0.0, 1.0);
    // Explicit gradients are computed outside per-map branches.
    // No-map draws preserve scalar arithmetic and avoid extra texture fetches.
    let uv_dx = dpdx(v.uv);
    let uv_dy = dpdy(v.uv);
    surface_plane = safe_unit(cross(dpdx(v.world_position), dpdy(v.world_position)));
    material_uv_dx = uv_dx;
    material_uv_dy = uv_dy;
    material_normal_map = v.pbr_maps.y;
    let edge_delta = length(dpdx(v.normal)) + length(dpdy(v.normal));
    if v.pbr_maps.w >= 0.0 && alpha < v.pbr_maps.w {
        discard;
    }
    var out_alpha = select(1.0, alpha, v.pbr_maps.w < -1.5);
    if v.pbr_maps.w < -1.5 {
        // Material alpha hook
    }
    var albedo = sampled * v.base_color.rgb;
    // Terrain layers repeat by the material's Tiling but ignore its Offset,
    // which moves the Base Color layer only.
    let layer_uv = v.uv - instances[v.instance].uv_transform.zw;
    if v.terrain_weights.w > 0.5 {
        albedo = terrain_ground(sampled, clamp(v.terrain_weights.xyz, vec3<f32>(0.0), vec3<f32>(1.0)), layer_uv, uv_dx, uv_dy) * v.base_color.rgb;
    }
    // Material surface hook
    let highlighted = mix(albedo, vec3<f32>(1.0), v.response.w);
    let view_pos_all = (cluster_params.view * vec4<f32>(v.world_position, 1.0)).xyz;
    let sun_view_depth = max(-view_pos_all.z, 0.0);
    let shading_mode = u32(round(ibl.fog_extra.z));
    if v.response.x == 2.0 && shading_mode == 0u {
        return vec4<f32>(hdr_storage(apply_fog(highlighted, v.world_position, sun_view_depth)).rgb, out_alpha);
    }
    var response = v.response;
    if response.z > 0.5 {
        response.y = clamp(response.y * textureSampleGrad(roughness_texture, base_color_sampler, v.uv, uv_dx, uv_dy).r, 0.08, 1.0);
    }
    // Material roughness hook
    var metallic = clamp(v.pbr_params.x, 0.0, 1.0);
    if v.pbr_maps.x > 0.5 {
        metallic = clamp(metallic * textureSampleGrad(metallic_texture, base_color_sampler, v.uv, uv_dx, uv_dy).r, 0.0, 1.0);
    }
    // Material metallic hook
    var n = safe_unit(normal);
    if v.pbr_maps.y > 0.5 {
        let ortho_t = v.tangent.xyz - n * dot(v.tangent.xyz, n);
        if dot(ortho_t, ortho_t) > 1e-12 {
            let t = safe_unit(ortho_t);
            let b = cross(n, t) * v.tangent.w;
            let raw_n = tangent_normal(
                textureSampleGrad(normal_texture, base_color_sampler, v.uv, 0, uv_dx, uv_dy).xyz,
                v.pbr_maps.y > 1.5,
            );
            var scaled_n = safe_unit(vec3<f32>(raw_n.xy * v.pbr_params.y, raw_n.z));
            if v.terrain_weights.w > 0.5 {
                let w = clamp(v.terrain_weights.xyz, vec3<f32>(0.0), vec3<f32>(1.0));
                // Recomputed: a material normal function moves this block
                // into a function of its own, without shade()'s locals.
                let normal_uv = v.uv - instances[v.instance].uv_transform.zw;
                scaled_n = terrain_normal(scaled_n, w, normal_uv, uv_dx, uv_dy);
            }
            n = safe_unit(t * scaled_n.x + b * scaled_n.y + n * scaled_n.z);
        }
    }
    // Material normal hook
    var emission = v.emission_color.xyz;
    if v.emission_color.w > 0.5 {
        emission *= textureSampleGrad(emissive_texture, base_color_sampler, v.uv, uv_dx, uv_dy).rgb;
    }
    // Material emission hook
    var ao = 1.0;
    if v.pbr_maps.z > 0.5 {
        ao = mix(1.0, textureSampleGrad(occlusion_texture, base_color_sampler, v.uv, uv_dx, uv_dy).r, clamp(v.pbr_params.z, 0.0, 1.0));
    }
    // w=1: eye position, w=0: parallel orthographic direction to camera.
    let view = safe_unit(camera.eye_mode.xyz - v.world_position * camera.eye_mode.w);
    let ambient_scale = select(1.0, 0.96, response.x > 0.5);
    let f0_amb = mix(vec3<f32>(0.04), highlighted, metallic);
    let ambient_albedo = select(highlighted, highlighted * (1.0 - metallic) * ambient_scale + f0_amb * (metallic * 0.25), response.x > 0.5);
    var ibl_total = vec3<f32>(0.0);
    let global_ibl = ibl.params.x > 0.5;
    var local = vec4<f32>(0.0);
    if LOCAL_REFLECTIONS && ibl.ground.w > 0.5 && response.x > 0.5 {
        local = reflection_rows[v.instance];
    }
    var light_probe = vec4<f32>(0.0);
    if LIGHT_PROBES && light_probe_rows[0].x > 0.5 && response.x > 0.5 {
        light_probe = light_probe_rows[v.instance + 1u];
    }
    if (global_ibl || local.z > 0.0 || light_probe.z > 0.0) && response.x > 0.5 {
        let roughness = clamp(response.y, 0.08, 1.0);
        let nv = max(dot(n, view), 1e-4);
        let reflect_dir = reflect(-view, n);
        let brdf = textureSampleLevel(ibl_brdf_lut, ibl_sampler, vec2<f32>(nv, roughness), 0, 0.0).rg;
        let f_ss = f0_amb * brdf.x + vec3<f32>(brdf.y);
        let e_ss = brdf.x + brdf.y;
        let f_avg = f0_amb + (vec3<f32>(1.0) - f0_amb) * (1.0 / 21.0);
        let f_ms = (f_ss * f_avg / max(vec3<f32>(1.0) - f_avg * (1.0 - e_ss), vec3<f32>(1e-4))) * (1.0 - e_ss);
        let k_s = f_ss + f_ms;
        let k_d = (1.0 - metallic) * max(vec3<f32>(1.0) - k_s, vec3<f32>(0.0)) * highlighted;
        var irr = vec3<f32>(0.0);
        if global_ibl {
            irr = max(
                ibl.sh[0].xyz
                + ibl.sh[1].xyz * n.y
                + ibl.sh[2].xyz * n.z
                + ibl.sh[3].xyz * n.x
                + ibl.sh[4].xyz * (n.x * n.y)
                + ibl.sh[5].xyz * (n.y * n.z)
                + ibl.sh[6].xyz * (3.0 * n.z * n.z - 1.0)
                + ibl.sh[7].xyz * (n.x * n.z)
                + ibl.sh[8].xyz * (n.x * n.x - n.y * n.y),
                vec3<f32>(0.0),
            );
        }
        if LIGHT_PROBES && light_probe.z > 0.0 {
            // The room's light replaces the sky's by the probe weights.
            irr = irr * max(0.0, 1.0 - light_probe.z - light_probe.w)
                + light_probe_irradiance(light_probe.x, n) * light_probe.z;
            if light_probe.w > 0.0 {
                irr += light_probe_irradiance(light_probe.y, n) * light_probe.w;
            }
        }
        let spec_occ = clamp(pow(nv + ao, exp2(-16.0 * roughness - 1.0)) - 1.0 + ao, 0.0, 1.0);
        let lod = roughness * 4.0;
        var prefiltered = vec3<f32>(0.0);
        let remainder = max(0.0, 1.0 - local.z - local.w);
        if global_ibl && remainder > 0.0 {
            prefiltered = textureSampleLevel(ibl_specular, ibl_sampler, reflect_dir, lod).rgb * remainder;
        }
        if local.z > 0.0 {
            prefiltered += sample_local_reflection(local.x, reflect_dir, lod, local.z);
            if local.w > 0.0 {
                prefiltered += sample_local_reflection(local.y, reflect_dir, lod, local.w);
            }
        }
        ibl_total = k_d * irr * ao + prefiltered * k_s * spec_occ;
    }
    if shading_mode == 1u {
        return vec4<f32>(clamp(highlighted + emission, vec3<f32>(0.0), vec3<f32>(1.0)), out_alpha);
    }
    if shading_mode == 2u {
        let depth_fade = clamp(1.0 - sun_view_depth / 120.0, 0.25, 1.0);
        if ibl.fog_extra.w < 0.5 {
            let tint = mix(
                vec3<f32>(0.55, 0.72, 0.88),
                clamp(albedo, vec3<f32>(0.2), vec3<f32>(1.0)),
                0.35,
            );
            return vec4<f32>(tint * depth_fade, 1.0);
        }
        let edge_factor = clamp(edge_delta * 2.5, 0.0, 1.0);
        let fill = vec3<f32>(0.10, 0.12, 0.15);
        let wire = vec3<f32>(0.55, 0.78, 0.95);
        return vec4<f32>(mix(fill, wire, edge_factor) * depth_fade, 1.0);
    }
    if shading_mode == 3u {
        return vec4<f32>(clamp(n * 0.5 + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0)), out_alpha);
    }
    if shading_mode == 4u {
        return vec4<f32>(vec3<f32>(clamp(response.y, 0.0, 1.0)), out_alpha);
    }
    if shading_mode == 5u {
        return vec4<f32>(vec3<f32>(metallic), out_alpha);
    }
    if shading_mode == 6u {
        return vec4<f32>(clamp(highlighted, vec3<f32>(0.0), vec3<f32>(1.0)), out_alpha);
    }
    if shading_mode == 7u {
        return vec4<f32>(vec3<f32>(clamp(ao, 0.0, 1.0)), out_alpha);
    }
    if shading_mode == 8u {
        let d = 1.0 - clamp(sun_view_depth / (sun_view_depth + 10.0), 0.0, 1.0);
        return vec4<f32>(vec3<f32>(d), out_alpha);
    }
    if shading_mode == 9u {
        let coords = cluster_coords(
            v.position.xy,
            clamp(sun_view_depth, cluster_params.screen_z_params.z, cluster_params.screen_z_params.w),
        );
        var count = 0u;
        if cluster_params.grid_counts.w > 0u {
            count = min(cluster_counts[coords.w], 64u);
        }
        var color = cluster_heatmap(count);
        let tile_w = max(cluster_params.screen_z_params.x / f32(max(cluster_params.grid_counts.x, 1u)), 1.0);
        let tile_h = max(cluster_params.screen_z_params.y / f32(max(cluster_params.grid_counts.y, 1u)), 1.0);
        let local_x = v.position.x - f32(coords.x) * tile_w;
        let local_y = v.position.y - f32(coords.y) * tile_h;
        if local_x < 1.0 || local_y < 1.0 {
            color = mix(color, vec3<f32>(0.02, 0.03, 0.05), 0.55);
        }
        return vec4<f32>(color, out_alpha);
    }
    if shading_mode == 10u {
        var band = vec3<f32>(0.35, 0.35, 0.40);
        var vis = 1.0;
        if lighting.mode_counts.x != 0u && lighting.mode_counts.z != 0u {
            if csm_shadow.csm_flags.x > 0.5 {
                let idx = csm_cascade_index(sun_view_depth);
                if idx == 0u {
                    band = vec3<f32>(0.15, 0.85, 0.25);
                } else if idx == 1u {
                    band = vec3<f32>(0.95, 0.85, 0.15);
                } else if idx == 2u {
                    band = vec3<f32>(0.95, 0.45, 0.10);
                } else if idx == 3u {
                    band = vec3<f32>(0.90, 0.15, 0.18);
                }
                vis = csm_sun_visibility(v.world_position, n, sun_view_depth);
            } else if sun_shadow.parameters.x > 0.5 {
                vis = sun_visibility(v.world_position, n);
            }
            let nl = max(dot(n, lighting.direction_to_light.xyz), 0.0);
            band *= 0.45 + 0.55 * nl * vis;
        }
        return vec4<f32>(band, out_alpha);
    }
    if lighting.mode_counts.x == 0u {
        let incoming = normalize(vec3<f32>(0.4, 0.8, 0.6));
        let fill = select(ambient_albedo * (0.28 * ao) + ibl_total, ibl_total, global_ibl && response.x > 0.5);
        let lit = fill + 0.72 * direct_response(highlighted, n, view, incoming, response, metallic) + emission;
        let stored = hdr_storage(apply_fog(lit, v.world_position, sun_view_depth));
        return vec4<f32>(stored.rgb, out_alpha);
    }
    var result = ambient_albedo * lighting.ambient.rgb * ao + ibl_total;
    // A light that leaves the object's layer out adds nothing to it.
    let layer_bit = 1u << u32(v.pbr_params.w);
    if lighting.mode_counts.z != 0u && (lighting.sun_excluded_layers.x & layer_bit) == 0u {
        var direct = lighting.directional_color_intensity.rgb * direct_response(highlighted, n, view, lighting.direction_to_light.xyz, response, metallic);
        // Shadow attenuates the entire Sun contribution, including specular.
        if csm_shadow.csm_flags.x > 0.5 {
            direct *= csm_sun_visibility(v.world_position, n, sun_view_depth);
        } else if sun_shadow.parameters.x > 0.5 {
            direct *= sun_visibility(v.world_position, n);
        }
        result += direct;
    }
    if cluster_params.grid_counts.w > 0u {
        let view_depth = clamp(
            -view_pos_all.z,
            cluster_params.screen_z_params.z,
            cluster_params.screen_z_params.w,
        );
        let cluster_idx = cluster_coords(v.position.xy, view_depth).w;
        let cluster_light_count = min(cluster_counts[cluster_idx], 64u);
        let base_offset = cluster_idx * 64u;
        for (var ci = 0u; ci < cluster_light_count; ci++) {
            let light = local_lights[cluster_indices[base_offset + ci]];
            if (light.excluded_layers & layer_bit) != 0u {
                continue;
            }
            let delta = light.position_range.xyz - v.world_position;
            let d2 = dot(delta, delta);
            let direction = delta / sqrt(max(d2, 1e-8));
            let q = min(d2 * light.color_inv_range_sq.w, 1.0);
            let smooth_range = 1.0 - q * q;
            var attenuation = smooth_range * smooth_range / (1.0 + d2);
            if light.params.x > 0.0 {
                let cone = light.spot_axis_outer;
                // Squared chord equals 2(1 - cos(theta)) for unit vectors.
                // Normalize independently of the distance attenuation's near floor.
                let chord = delta / sqrt(max(d2, 1e-30)) - cone.xyz;
                let angular = clamp((cone.w - dot(chord, chord)) * light.params.x, 0.0, 1.0);
                attenuation *= angular * angular;
            }
            let shadow_vis = local_shadow_visibility(light, v.world_position, n);
            result += light.color_inv_range_sq.rgb
                * direct_response(highlighted, n, view, direction, response, metallic)
                * attenuation
                * shadow_vis;
        }
    }
    return vec4<f32>(hdr_storage(apply_fog(result + emission, v.world_position, sun_view_depth)).rgb, out_alpha);
}
