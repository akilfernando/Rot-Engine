// A rim light: brightest where the surface turns away from the camera.
// Raise sharpness for a thinner rim.
fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, rim: vec3<f32>, sharpness: f32) -> vec3<f32> {
    return base + rim * fresnel(world, sharpness);
}
