// Stripes in a colour each material sets, over the material's own colour.
// Paste into a material's Surface Shader, Apply, then set stripe and bands
// under Shader Parameters. One shader, many materials.
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, stripe: vec3<f32>, bands: f32) -> vec3<f32> {
    let band = step(0.5, fract((uv.x - uv.y) * bands));
    return mix(base, stripe, band);
}
