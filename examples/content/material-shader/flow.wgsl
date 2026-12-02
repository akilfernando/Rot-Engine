// The material's own Base Color texture, flowing along U and wobbling like
// water. Paste into the Surface Shader of a material that has a texture.
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {
    let wobble = sin(uv.y * 12.0 + time * 2.0) * 0.03;
    let moved = uv + vec2(time * 0.15 + wobble, 0.0);
    return base_texture(moved).rgb;
}
