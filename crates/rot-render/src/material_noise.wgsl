
// gradient_noise and cell_noise for material functions, appended only to a
// material whose source calls one. rot-scene's material_noise.rs computes
// the same values on the CPU for Node Preview, step for step. A point picks
// its cell by the floor of its coordinates, held within a million units of
// the origin first; each cell's random numbers are 16-bit fractions of one
// lowbias32 hash of its key.
fn rot_noise_mix(value: u32) -> u32 {
    var x = value;
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    return x ^ (x >> 16u);
}
fn rot_noise_cell(cell: vec2<i32>, seed: u32) -> u32 {
    return rot_noise_mix(rot_noise_mix(bitcast<u32>(cell.x) ^ seed) + bitcast<u32>(cell.y));
}
// Two numbers in 0..1 from a hash's low and high 16 bits.
fn rot_noise_pair(hash: u32) -> vec2<f32> {
    return vec2<f32>(f32(hash & 0xffffu), f32(hash >> 16u)) / 65536.0;
}
fn rot_gradient_corner(cell: vec2<i32>, offset: vec2<f32>) -> f32 {
    let gradient = rot_noise_pair(rot_noise_cell(cell, 0x9e3779b9u)) * 2.0 - vec2<f32>(1.0);
    return dot(gradient, offset);
}
// Smooth noise from 0 to 1 with features about one unit across: a random
// slope at each whole-number corner, blended with a quintic fade.
fn rot_gradient_noise(p: vec2<f32>) -> f32 {
    let held = clamp(p, vec2<f32>(-1000000.0), vec2<f32>(1000000.0));
    let corner = floor(held);
    let cell = vec2<i32>(corner);
    let f = held - corner;
    let a = rot_gradient_corner(cell, f);
    let b = rot_gradient_corner(cell + vec2<i32>(1, 0), f - vec2<f32>(1.0, 0.0));
    let c = rot_gradient_corner(cell + vec2<i32>(0, 1), f - vec2<f32>(0.0, 1.0));
    let d = rot_gradient_corner(cell + vec2<i32>(1, 1), f - vec2<f32>(1.0, 1.0));
    let fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let bottom = a + (b - a) * fade.x;
    let top = c + (d - c) * fade.x;
    return clamp((bottom + (top - bottom) * fade.y) * 0.5 + 0.5, 0.0, 1.0);
}
// The distance from `p` to the nearest of nine points, one at a random place
// in each cell around it, at most 1. Every point farther than 1 lies outside
// those cells, so the result is continuous across cell edges.
fn rot_cell_noise(p: vec2<f32>) -> f32 {
    let held = clamp(p, vec2<f32>(-1000000.0), vec2<f32>(1000000.0));
    let corner = floor(held);
    let cell = vec2<i32>(corner);
    let f = held - corner;
    var nearest = 1.0;
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            let offset = vec2<i32>(x, y);
            let d = vec2<f32>(offset) + rot_noise_pair(rot_noise_cell(cell + offset, 0x85ebca6bu)) - f;
            nearest = min(nearest, dot(d, d));
        }
    }
    return sqrt(nearest);
}
