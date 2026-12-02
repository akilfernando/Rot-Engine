// Ripples spreading from the world origin across a flat surface, moving in Play.
// Paste into a material's Surface Shader. Smooth, low-roughness materials show it best.
fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {
    let distance = length(world.xz);
    let slope = cos(distance * 6.0 - time * 3.0) * 0.35 / (1.0 + distance * 0.3);
    let outward = world.xz / max(distance, 0.001);
    return base - vec3(outward.x, 0.0, outward.y) * slope;
}
