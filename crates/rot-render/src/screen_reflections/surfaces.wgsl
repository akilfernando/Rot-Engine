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

// The pass has no depth of its own: it keeps what the scene pass drew. A
// sample stands up to half a pixel from the centre.
fn mirror_cover(position: vec4<f32>) -> u32 {
    let reach = 0.5 * (abs(dpdx(position.z)) + abs(dpdy(position.z))) + 5e-7;
    var cover = 0u;
    for (var index = 0; index < MIRROR_SAMPLES; index++) {
        let drawn = textureLoad(scene_depth_texture, vec2<i32>(position.xy), index);
        cover |= u32(abs(drawn - position.z) <= reach) << u32(index);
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
    mirror_samples = mirror_cover(v.position);
    // The mesh's own normal, on either side, before anything ends the pixel.
    let face = cross(dpdx(v.world_position), dpdy(v.world_position));
    _ = shade(v, normal);
    if !mirror_leaves(safe_unit(camera.eye_mode.xyz - v.world_position * camera.eye_mode.w), normalize(face)) {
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
