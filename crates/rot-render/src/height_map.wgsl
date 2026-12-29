// Height maps. Red is the height: 1 is the mesh's surface and 0 is
// material_parameters[4].x metres below it.
const ROT_HEIGHT_STEPS: f32 = 48.0;
// The least a view faces the surface when the shift is worked out. Past
// about 78 degrees the surface looks flatter in place of smearing.
const ROT_HEIGHT_FACING: f32 = 0.2;
fn rot_height_below(uv: vec2<f32>, level: f32) -> f32 {
    return 1.0 - clamp(textureSampleLevel(terrain_layer3, base_color_sampler, uv, level).r, 0.0, 1.0);
}
// How far the UV moves to the point of the height map the view ray meets.
// The slide is measured in the world and carried to the UV by the pixel's
// own derivatives, so mirrored UVs, uneven scale and skinned meshes need no
// tangents, and the depth stays in metres.
fn rot_height_shift(v: Output, normal: vec3<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec2<f32> {
    let across_x = dpdx(v.world_position);
    let across_y = dpdy(v.world_position);
    let view = safe_unit(camera.eye_mode.xyz - v.world_position * camera.eye_mode.w);
    let front = safe_unit(normal);
    let n = select(-front, front, dot(front, view) >= 0.0);
    let facing = dot(n, view);
    let slide = (n * facing - view) * (max(material_parameters[4].x, 0.0) / max(facing, ROT_HEIGHT_FACING));
    let plane = cross(across_x, across_y);
    let area = max(dot(plane, plane), 1e-30);
    // The full slide in pixels, then in UV.
    let pixels = vec2<f32>(dot(cross(across_y, plane), slide), dot(cross(plane, across_x), slide)) / area;
    if dot(pixels, pixels) < 0.25 {
        return vec2<f32>(0.0);
    }
    let shift = dx * pixels.x + dy * pixels.y;
    let size = vec2<f32>(textureDimensions(terrain_layer3));
    let texel_x = dx * size;
    let texel_y = dy * size;
    let texels = length(shift * size);
    // The mip the surface is drawn at, or a smaller one when the slide
    // crosses more of its texels than there are steps.
    let level = max(0.5 * log2(max(max(dot(texel_x, texel_x), dot(texel_y, texel_y)), 1e-30)), 0.0);
    let crossed = texels * exp2(-level);
    let march_level = level + max(log2(max(crossed, 1e-6) / ROT_HEIGHT_STEPS), 0.0);
    let steps = clamp(ceil(crossed), 2.0, ROT_HEIGHT_STEPS);
    var before = 0.0;
    var gap_before = rot_height_below(v.uv, march_level);
    for (var step = 1.0; step <= steps; step += 1.0) {
        let along = step / steps;
        let gap = rot_height_below(v.uv + shift * along, march_level) - along;
        if gap <= 0.0 {
            // Between the last two points the surface is taken as straight.
            return shift * mix(before, along, gap_before / max(gap_before - gap, 1e-6));
        }
        before = along;
        gap_before = gap;
    }
    return shift;
}
