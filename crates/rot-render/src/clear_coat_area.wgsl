// The coat under an Area Light. What enters the coat is measured toward the
// light's middle, lifted by half its size for one that reaches below the
// surface's horizon.
fn rot_coated_area_light(light: LocalLight, world: vec3<f32>, albedo: vec3<f32>, n: vec3<f32>, view: vec3<f32>, response: vec4<f32>, metallic: f32) -> vec3<f32> {
    let under = rot_area_light(light, world, albedo, n, view, response, metallic);
    if coat_strength <= 0.0 {
        return under;
    }
    let shape = local_lights[u32(-light.params.x) - 1u];
    let half_size = length(vec2<f32>(shape.position_range.w, shape.color_inv_range_sq.w));
    let toward = safe_unit(light.position_range.xyz - world + coat_normal * (half_size * 0.5));
    let coat = rot_area_light(light, world, vec3<f32>(0.0), coat_normal, view, vec4<f32>(1.0, coat_roughness, 0.0, 0.0), 0.0);
    return under * (coat_out * (1.0 - rot_coat_reflectance(dot(coat_normal, toward)))) + coat * coat_strength;
}
