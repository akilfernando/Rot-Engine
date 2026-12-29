// Motion blur. Where a draw that moved wrote a motion vector, the pixel
// moves by it; elsewhere it goes back through its depth and the previous
// view-projection. The scene colour is averaged along the line between
// where the pixel is and where it was, centred on the pixel. Short lines
// copy the pixel unchanged, so a still image draws the same as no blur.
struct Motion {
    // From this frame's clip space to the previous frame's.
    reproject: mat4x4<f32>,
    params: vec4<f32>, // x: scale, y: longest line (px), z: samples, w: sharp below (px)
    sizes: vec4<f32>,  // xy: size in pixels, zw: 1 / size
    velocity: vec4<f32>, // x: 1 when the velocity image holds this frame's vectors
};

@group(0) @binding(0) var<uniform> motion: Motion;
@group(0) @binding(1) var scene_color: texture_2d<f32>;
@group(0) @binding(2) var linear_clamp: sampler;
@group(0) @binding(3) var scene_depth: texture_depth_2d;
// NDC offsets to where a pixel was; 32768 where no draw wrote one.
@group(0) @binding(4) var velocity: texture_2d<f32>;

struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex fn vs(@builtin(vertex_index) index: u32) -> Output {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var o: Output;
    o.position = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(uv.x, 1.0 - uv.y);
    return o;
}

// A fixed offset per pixel, so the samples of neighbouring pixels interleave
// instead of banding. It does not change over time.
fn dither(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}

@fragment fn fs_blur(v: Output) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(v.position.xy);
    let centre = textureLoad(scene_color, pixel, 0);
    if motion.params.x <= 0.0 {
        return centre;
    }
    var moved = vec2<f32>(0.0);
    let object = textureLoad(velocity, pixel, 0).xy;
    if motion.velocity.x > 0.5 && object.x < 16384.0 {
        moved = object;
    } else {
        let depth = textureLoad(scene_depth, pixel, 0);
        let here = (vec2<f32>(pixel) + 0.5) * motion.sizes.zw;
        let ndc = vec2<f32>(here.x * 2.0 - 1.0, 1.0 - here.y * 2.0);
        let previous = motion.reproject * vec4<f32>(ndc, depth, 1.0);
        if previous.w <= 1.0e-6 {
            return centre;
        }
        moved = previous.xy / previous.w - ndc;
    }
    var line = vec2<f32>(moved.x, -moved.y) * 0.5 * motion.sizes.xy * motion.params.x;
    let span = length(line);
    if !(span >= motion.params.w) {
        return centre;
    }
    if span > motion.params.y {
        line *= motion.params.y / span;
    }
    let count = i32(motion.params.z);
    let offset = dither(vec2<f32>(pixel));
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < count; i++) {
        let t = (f32(i) + offset) / f32(count) - 0.5;
        let at = (vec2<f32>(pixel) + 0.5 + line * t) * motion.sizes.zw;
        sum += textureSampleLevel(scene_color, linear_clamp, at, 0.0).rgb;
    }
    return vec4<f32>(sum / f32(count), centre.a);
}
