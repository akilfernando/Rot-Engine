// Temporal anti-aliasing resolve. A still frame averages this draw into
// the history at the same pixel. A moving frame puts the history back
// through this pixel's depth and the previous drawn view-projection, or
// along the motion vector of a draw that moved, clamps it to the 3 x 3
// neighbourhood of this draw in YCoCg and blends the two with weights
// that fall with luma, so bright pixels do not flicker.
struct Taa {
    // From this draw's clip space, without its offset, to the previous draw's.
    reproject: mat4x4<f32>,
    // x: this draw's weight, y: 1 for a still frame, z: 1 when the velocity
    // image holds vectors since the previous draw
    params: vec4<f32>,
    sizes: vec4<f32>,  // xy: size in pixels, zw: 1 / size
};

@group(0) @binding(0) var<uniform> taa: Taa;
@group(0) @binding(1) var current: texture_2d<f32>;
@group(0) @binding(2) var history: texture_2d<f32>;
@group(0) @binding(3) var linear_clamp: sampler;
@group(0) @binding(4) var scene_depth: texture_depth_2d;
// NDC offsets to where a pixel was; 32768 where no draw wrote one.
@group(0) @binding(5) var velocity: texture_2d<f32>;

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

fn to_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        dot(c, vec3<f32>(0.25, 0.5, 0.25)),
        dot(c, vec3<f32>(0.5, 0.0, -0.5)),
        dot(c, vec3<f32>(-0.25, 0.5, -0.25)),
    );
}

fn from_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

@fragment fn fs_resolve(v: Output) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(v.position.xy);
    let here = textureLoad(current, pixel, 0);
    let weight = taa.params.x;
    if taa.params.y > 0.5 {
        // The camera and scene have not moved: the same pixel, a plain
        // running average.
        let past = textureLoad(history, pixel, 0);
        return past + (here - past) * weight;
    }
    let last = vec2<i32>(taa.sizes.xy) - 1;
    let centre = (vec2<f32>(pixel) + 0.5) * taa.sizes.zw;
    let ndc = vec2<f32>(centre.x * 2.0 - 1.0, 1.0 - centre.y * 2.0);
    var was = vec2<f32>(0.0);
    var moved = false;
    if taa.params.z > 0.5 {
        // The vector of the nearest surface in the 3 x 3, so the pixels
        // just outside a moving draw's edge move with it and leave no trail.
        var nearest = 2.0;
        var closest = pixel;
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let near = clamp(pixel + vec2<i32>(x, y), vec2<i32>(0), last);
                let d = textureLoad(scene_depth, near, 0);
                if d < nearest {
                    nearest = d;
                    closest = near;
                }
            }
        }
        let object = textureLoad(velocity, closest, 0).xy;
        if object.x < 16384.0 {
            was = ndc + object;
            moved = true;
        }
    }
    if !moved {
        let depth = textureLoad(scene_depth, pixel, 0);
        let previous = taa.reproject * vec4<f32>(ndc, depth, 1.0);
        if previous.w <= 1.0e-6 {
            return here;
        }
        was = previous.xy / previous.w;
    }
    let at = vec2<f32>(was.x * 0.5 + 0.5, 0.5 - was.y * 0.5);
    if any(at < vec2<f32>(0.0)) || any(at > vec2<f32>(1.0)) {
        // It was off screen: nothing to blend with.
        return here;
    }
    var low = vec3<f32>(3.0e38);
    var high = vec3<f32>(-3.0e38);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let near = clamp(pixel + vec2<i32>(x, y), vec2<i32>(0), last);
            let c = to_ycocg(textureLoad(current, near, 0).rgb);
            low = min(low, c);
            high = max(high, c);
        }
    }
    let past = from_ycocg(clamp(
        to_ycocg(textureSampleLevel(history, linear_clamp, at, 0.0).rgb),
        low,
        high,
    ));
    let new_weight = weight / (1.0 + luma(here.rgb));
    let past_weight = (1.0 - weight) / (1.0 + luma(past));
    let rgb = (here.rgb * new_weight + past * past_weight) / (new_weight + past_weight);
    return vec4<f32>(rgb, here.a);
}
