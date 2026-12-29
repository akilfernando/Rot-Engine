// Rock with moss growing over it. The moss switch leaves the moss out of a
// material that is clean, and shared.wetness, one value for the whole
// project, darkens and polishes every material that reads it.
// Add wetness, a Number, under Project Settings > Shader Values, then paste
// into a material's Surface Shader, Apply, and set moss under Shader Switches.
override moss: bool = true;

fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    var color = base * (0.7 + 0.6 * gradient_noise(uv * 14.0));
    if moss {
        let cover = smoothstep(0.4, 0.55, gradient_noise(uv * 6.0));
        let green = vec3<f32>(0.1, 0.24, 0.04) * (0.6 + 0.8 * cell_noise(uv * 40.0));
        color = mix(color, green, cover);
    }
    return color * (1.0 - 0.55 * shared.wetness);
}

fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 {
    return mix(base, 0.12, shared.wetness);
}
