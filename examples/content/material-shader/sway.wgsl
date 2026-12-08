// A flag waving from its pole. Each vertex moves along Z, more the farther
// it is from the pole edge (the mesh's -X side), in a wave that travels
// out along the cloth. `amount` is how far the free edge swings, in metres.
fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, amount: f32) -> vec3<f32> {
    let along = base.x + 0.5;
    let wave = sin(time * 4.0 - along * 5.0);
    return vec3<f32>(0.0, 0.0, wave * along * amount);
}
