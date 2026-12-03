// Burns away by a noise texture. Set Texture A to a grey noise map with
// Linear data ticked, then raise amount from 0 to 1 under Shader Parameters.
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, amount: f32) -> vec3<f32> {
    let burnt = step(texture_a(uv).r, amount);
    return mix(base, vec3<f32>(0.03, 0.02, 0.02), burnt);
}

// A glowing rim just ahead of the burn.
fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, amount: f32) -> vec3<f32> {
    let noise = texture_a(uv).r;
    let rim = step(noise, amount + 0.06) - step(noise, amount);
    return base + vec3<f32>(6.0, 1.8, 0.3) * rim;
}
