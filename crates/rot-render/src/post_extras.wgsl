// Effects after the tonemapper, added to the composite only while one is on.
struct RotPost {
    lookup: vec4<f32>, // x: strength, y: squares in the strip (0 without a table)
    grain: vec4<f32>,  // x: strength, y: grain cells per view height, z: frame, w: view width / height
    fringe: vec4<f32>, // x: colour shift at the corners, in UV
    spare: vec4<f32>,
};
@group(1) @binding(0) var<uniform> rot_post: RotPost;
// The strip, read as stored: Rgba8Unorm, one mip, clamped and filtered.
@group(1) @binding(1) var rot_post_table: texture_2d<f32>;
@group(1) @binding(2) var rot_post_table_sampler: sampler;

fn rot_post_encode(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
}

fn rot_post_decode(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

// A strip of n squares of n by n texels: red runs across a square, green
// down it and blue from square to square. Each square is read only between
// its own texel centres, so filtering never mixes neighbouring squares;
// blue is blended by hand between the two nearest squares.
fn rot_post_lookup(rgb: vec3<f32>) -> vec3<f32> {
    let n = rot_post.lookup.y;
    if rot_post.lookup.x <= 0.0 || n < 2.0 {
        return rgb;
    }
    let encoded = rot_post_encode(rgb);
    let scaled = encoded * (n - 1.0);
    let square = min(floor(scaled.b), n - 2.0);
    let t = scaled.b - square;
    let size = vec2<f32>(n * n, n);
    let inside = vec2<f32>(scaled.r + 0.5, scaled.g + 0.5);
    let low = textureSampleLevel(rot_post_table, rot_post_table_sampler,
        vec2<f32>(square * n + inside.x, inside.y) / size, 0.0).rgb;
    let high = textureSampleLevel(rot_post_table, rot_post_table_sampler,
        vec2<f32>((square + 1.0) * n + inside.x, inside.y) / size, 0.0).rgb;
    let graded = mix(low, high, t);
    return rot_post_decode(mix(encoded, graded, rot_post.lookup.x));
}
