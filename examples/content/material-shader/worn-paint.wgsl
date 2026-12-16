// Rust showing through worn paint. A helper sums four layers of noise in
// a for loop; where the result is below wear, a branch draws rough rust.
// Paste into a material's Surface Shader, Apply, then set rust and wear
// under Shader Parameters.

// Noise from 0 to 1 in four layers, each twice as fine and half as strong.
fn layered_noise(p: vec2<f32>) -> f32 {
    var total = 0.0;
    var scale = 1.0;
    var weight = 0.5;
    for (var i = 0; i < 4; i++) {
        total += gradient_noise(p * scale) * weight;
        scale *= 2.0;
        weight *= 0.5;
    }
    return total / 0.9375;
}

fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, rust: vec3<f32>, wear: f32) -> vec3<f32> {
    let n = layered_noise(uv * 5.0);
    if n < wear {
        // Darker where the rust is deepest.
        return rust * (0.5 + 0.5 * n / wear);
    }
    return base;
}

fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>, wear: f32) -> f32 {
    if layered_noise(uv * 5.0) < wear {
        return 0.95;
    }
    return base;
}
