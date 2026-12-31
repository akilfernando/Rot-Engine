// What a pixel's surface mirrors, written by the scene shader itself. The
// text is joined to a surface shader that `surfaces.rs` has cut down to the
// part that works out its reflection.
// The samples of this pixel where the surface shows, a bit each.
var<private> mirror_samples: u32;
var<private> mirror_normal: vec3<f32>;
var<private> mirror_roughness: f32;
// How much of a reflection the surface shows, and the baked one it shows.
var<private> mirror_weight: vec3<f32>;
var<private> mirror_baked: vec3<f32>;

// Where a sample stands from a pixel's middle, in WebGPU's pattern for four.
fn mirror_place(index: i32) -> vec2<f32> {
    var places = array<vec2<f32>, 4>(
        vec2<f32>(-0.125, -0.375),
        vec2<f32>(0.375, -0.125),
        vec2<f32>(-0.375, 0.125),
        vec2<f32>(0.125, 0.375),
    );
    return select(vec2<f32>(0.0), places[index & 3], MIRROR_SAMPLES == 4);
}
// How far another face of the same smooth mesh may stand from this one's
// plane within a pixel: the mesh bends by the angle between the face and its
// smooth normal. A flat floor does not bend, and a wall on it stays apart.
fn mirror_bend(v: Output, face: vec3<f32>) -> f32 {
    // How much the depth grows in a metre away from the camera.
    let m = camera.view_projection;
    let z = vec3<f32>(m[0].z, m[1].z, m[2].z);
    let w = vec3<f32>(m[0].w, m[1].w, m[2].w);
    var rate = length(z);
    if camera.eye_mode.w > 0.5 {
        rate = abs(m[3].z - dot(z, w) / dot(w, w) * m[3].w) * v.position.w * v.position.w;
    }
    let pixel = min(length(dpdx(v.world_position)), length(dpdy(v.world_position)));
    let toward = safe_unit(camera.eye_mode.xyz - v.world_position * camera.eye_mode.w);
    let facing = max(abs(dot(toward, face)), 0.05);
    let smooth_normal = safe_unit(v.normal);
    let bend = min(length(smooth_normal - face), length(smooth_normal + face));
    // At most what half a pixel of the face itself spans.
    return rate * pixel * min(bend / facing, 0.5) / facing;
}
// The pass has no depth of its own: it keeps the samples where the scene
// pass drew this face, by the depth the face has at each of them. A wider
// margin would also take in a wall along the line where it meets a floor.
fn mirror_cover(v: Output, face: vec3<f32>) -> u32 {
    let slope = vec2<f32>(dpdx(v.position.z), dpdy(v.position.z));
    let steep = abs(slope.x) + abs(slope.y);
    // At the middle it is the same depth, but for its last bits.
    var reach = 1.2e-7;
    if MIRROR_SAMPLES == 4 {
        reach += 0.002 * steep + mirror_bend(v, face);
    } else if MIRROR_SAMPLES != 1 {
        // The places are not known, only that they lie within half a pixel.
        reach += 0.5 * steep;
    }
    var cover = 0u;
    for (var index = 0; index < MIRROR_SAMPLES; index++) {
        let drawn = textureLoad(scene_depth_texture, vec2<i32>(v.position.xy), index);
        let here = v.position.z + dot(slope, mirror_place(index));
        cover |= u32(abs(drawn - here) <= reach) << u32(index);
    }
    return cover;
}
fn mirror_note(normal: vec3<f32>, roughness: f32, seen: vec3<f32>, weight: vec3<f32>) {
    mirror_normal = normal;
    mirror_roughness = roughness;
    mirror_weight = weight;
    mirror_baked = seen * weight;
}
// A pixel holds one mirror: a clear coat's where it shows more than the
// material under it.
fn mirror_over(normal: vec3<f32>, roughness: f32, seen: vec3<f32>, weight: f32) {
    if weight > max(mirror_weight.x, max(mirror_weight.y, mirror_weight.z)) {
        mirror_note(normal, roughness, seen, vec3<f32>(weight));
    }
}
fn mirror_octahedral(n: vec3<f32>) -> vec2<f32> {
    let flat = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    if n.z >= 0.0 {
        return flat;
    }
    return (vec2<f32>(1.0) - abs(flat.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), flat >= vec2<f32>(0.0));
}
// Whether the mirrored ray leaves the mesh. A normal map can lean it under
// the face it starts from, where all it would find is that face again,
// further off.
fn mirror_leaves(toward: vec3<f32>, face: vec3<f32>) -> bool {
    return dot(reflect(-toward, mirror_normal), face) * dot(toward, face) >= 0.0;
}
fn mirror(v: Output, normal: vec3<f32>) -> vec4<u32> {
    // The mesh's own normal, on either side, before anything ends the pixel.
    let face = normalize(cross(dpdx(v.world_position), dpdy(v.world_position)));
    mirror_samples = mirror_cover(v, face);
    _ = shade(v, normal);
    if !mirror_leaves(safe_unit(camera.eye_mode.xyz - v.world_position * camera.eye_mode.w), face) {
        discard;
    }
    // Fog hides the mirror as it hides the surface.
    let depth = max(-(cluster_params.view * vec4<f32>(v.world_position, 1.0)).z, 0.0);
    let clear = apply_fog(vec3<f32>(1.0), v.world_position, depth) - apply_fog(vec3<f32>(0.0), v.world_position, depth);
    let weight = clamp(mirror_weight * clear, vec3<f32>(0.0), vec3<f32>(1.0));
    // A hair less than was added, so that taking it away leaves no less than
    // nothing after both were rounded.
    let baked = clamp(mirror_baked * clear * 0.998, vec3<f32>(0.0), vec3<f32>(65504.0));
    return vec4<u32>(
        pack2x16snorm(mirror_octahedral(mirror_normal)),
        pack2x16float(baked.rg),
        (pack2x16float(vec2<f32>(baked.b, 0.0)) & 0xffffu) | (mirror_samples << 16u),
        // The root keeps small shares, such as a floor's 4%, exact enough.
        pack4x8unorm(vec4<f32>(sqrt(weight), mirror_roughness)),
    );
}
