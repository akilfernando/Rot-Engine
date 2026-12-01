// Diagonal warning stripes over the material's own colour, scrolling in Play.
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {
    let band = step(0.5, fract((uv.x + uv.y) * 4.0 + time * 0.5));
    let dark = base * 0.08;
    return mix(dark, base, band);
}

// The bright stripes also give off a warm light that breathes.
fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {
    let band = step(0.5, fract((uv.x + uv.y) * 4.0 + time * 0.5));
    let breath = 0.6 + 0.4 * sin(time * 2.0);
    return base + vec3(1.2, 0.5, 0.05) * band * breath;
}
