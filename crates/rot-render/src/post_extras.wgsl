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

// A 32-bit hash of a grain cell and the frame (PCG 3D, Jarzynski and Olano 2020).
fn rot_post_hash(seed: vec3<u32>) -> u32 {
    var v = seed * 1664525u + vec3<u32>(1013904223u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v.x;
}

// From -1 to 1, the same for the same cell and frame.
fn rot_post_noise(cell: vec2<f32>, frame: u32) -> f32 {
    let at = vec2<i32>(cell);
    let h = rot_post_hash(vec3<u32>(bitcast<u32>(at.x), bitcast<u32>(at.y), frame));
    return f32(h >> 8u) / 8388607.5 - 1.0;
}

// Grain cells are laid over the view, not its pixels: their size is a share
// of the view's height, so render scale and window size do not change it.
// Noise is blended between the four nearest cells and added to the
// square root of each channel, so it reads evenly from shadows to highlights.
fn rot_post_grain(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let strength = rot_post.grain.x;
    if strength <= 0.0 {
        return rgb;
    }
    let cells = uv * vec2<f32>(rot_post.grain.y * rot_post.grain.w, rot_post.grain.y) - 0.5;
    let base = floor(cells);
    let f = cells - base;
    let frame = u32(rot_post.grain.z);
    let top = mix(rot_post_noise(base, frame), rot_post_noise(base + vec2<f32>(1.0, 0.0), frame), f.x);
    let bottom = mix(rot_post_noise(base + vec2<f32>(0.0, 1.0), frame),
        rot_post_noise(base + vec2<f32>(1.0, 1.0), frame), f.x);
    let n = mix(top, bottom, f.y);
    let shifted = max(sqrt(max(rgb, vec3<f32>(0.0))) + vec3<f32>(n * strength * 0.12), vec3<f32>(0.0));
    return shifted * shifted;
}

// The scene image, with red and blue read apart along the line from the
// view's centre: no shift at the centre, the corner shift at the corners,
// growing with the square of the distance between.
fn rot_post_raw(uv: vec2<f32>) -> vec3<f32> {
    let plain = textureSampleLevel(image, image_sampler, uv, 0.0).rgb;
    let strength = rot_post.fringe.x;
    if strength <= 0.0 {
        return plain;
    }
    let d = uv - vec2<f32>(0.5);
    let offset = d * (4.0 * dot(d, d) * strength);
    let red = textureSampleLevel(image, image_sampler, uv - offset, 0.0).r;
    let blue = textureSampleLevel(image, image_sampler, uv + offset, 0.0).b;
    return vec3<f32>(red, plain.g, blue);
}
