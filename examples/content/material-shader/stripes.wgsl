// Diagonal warning stripes over the material's own colour.
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    let band = step(0.5, fract((uv.x + uv.y) * 4.0));
    let dark = base * 0.08;
    return mix(dark, base, band);
}
