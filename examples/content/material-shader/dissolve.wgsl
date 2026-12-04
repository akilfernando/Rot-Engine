// Burns away by a noise texture, over and over in Play. Texture A is a grey
// noise map with Linear data ticked; amount sets how far it burns while
// stopped. Alpha Mode is Mask, so below Alpha Cutoff is a hole, in the
// crate and in its shadow.
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, amount: f32) -> vec3<f32> {
    let level = amount + 0.4 * sin(time * 0.8);
    let charred = step(texture_a(uv).r, level + 0.1);
    return mix(base, vec3<f32>(0.03, 0.02, 0.02), charred);
}

// A glowing rim just ahead of the burn.
fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, amount: f32) -> vec3<f32> {
    let level = amount + 0.4 * sin(time * 0.8);
    let noise = texture_a(uv).r;
    let rim = step(noise, level + 0.05) - step(noise, level);
    return base + vec3<f32>(6.0, 1.8, 0.3) * rim;
}

// Burnt through: 0 below the level, which Mask cuts away.
fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>, time: f32, amount: f32) -> f32 {
    let level = amount + 0.4 * sin(time * 0.8);
    return base * step(level, texture_a(uv).r);
}
