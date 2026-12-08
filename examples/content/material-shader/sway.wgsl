// A flag waving from its pole. Each vertex moves along Z, and a little up
// and down, more the farther it is from the pole edge (the mesh's -X side),
// in a wave that travels out along the cloth. `amount` is how far the free
// edge swings along Z, in metres.
fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, amount: f32) -> vec3<f32> {
    let along = base.x + 0.5;
    let swing = sin(time * 4.0 - along * 5.0) * along * amount;
    return vec3<f32>(0.0, swing * 0.4, swing);
}
