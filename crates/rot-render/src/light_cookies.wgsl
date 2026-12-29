// Cookies: the picture a Spot or the sun shines through.
//
// A cookie's row holds the light's right and the picture's page, its up and
// a scale, and where it starts. Page 0 holds the tables, so it means none.
@group(2) @binding(16) var rot_cookie_sampler: sampler;

fn rot_cookie_uv(row: LocalLight, world: vec3<f32>, spot: bool) -> vec2<f32> {
    let from_light = world - row.spot_axis_outer.xyz;
    let at = vec2<f32>(dot(from_light, row.position_range.xyz), -dot(from_light, row.color_inv_range_sq.xyz));
    if spot {
        // The cone at one metre ahead, fitted to its outer angle.
        let ahead = -dot(from_light, cross(row.position_range.xyz, row.color_inv_range_sq.xyz));
        return at * (row.color_inv_range_sq.w * 0.5 / max(ahead, 1e-4)) + 0.5;
    }
    return at * row.color_inv_range_sq.w + 0.5;
}

// `dx` and `dy` are the world position's steps to the next pixels.
fn rot_cookie(index: u32, world: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, spot: bool) -> vec3<f32> {
    let row = local_lights[index];
    if row.position_range.w < 0.5 {
        return vec3<f32>(1.0);
    }
    let uv = rot_cookie_uv(row, world, spot);
    let along = rot_cookie_uv(row, world + dx, spot) - uv;
    let down = rot_cookie_uv(row, world + dy, spot) - uv;
    let at = select(uv, clamp(uv, vec2<f32>(0.5 / ROT_PAGE_SIZE), vec2<f32>(1.0 - 0.5 / ROT_PAGE_SIZE)), spot);
    return textureSampleGrad(ibl_brdf_lut, rot_cookie_sampler, at, u32(row.position_range.w), along, down).rgb;
}
