// Depth of field: half-resolution scatter-as-gather with separate near and
// far layers, combined with the full-resolution sharp image by each pixel's
// own circle of confusion (CoC).
//
// CoC is signed: negative in front of the sharp band, positive behind it.
// Far-layer gathering takes the smaller CoC of the centre and the sample, so a
// sharp surface never receives a blurred background (and a blurred background
// never receives a sharp surface) beyond a one-texel soft edge. Near-layer
// samples spread over whatever lies behind them, as a real lens does.
struct Dof {
    inv_projection: mat4x4<f32>,
    focus: vec4<f32>, // x: near band edge (m), y: far band edge (m), z: max radius (full px)
    sizes: vec4<f32>, // xy: 1 / full size, zw: 1 / half size
};

@group(0) @binding(0) var<uniform> dof: Dof;
@group(0) @binding(1) var scene_color: texture_2d<f32>;
@group(0) @binding(2) var linear_clamp: sampler;
@group(0) @binding(3) var half_a: texture_2d<f32>;
@group(0) @binding(4) var half_b: texture_2d<f32>;
@group(1) @binding(0) var scene_depth: texture_depth_2d;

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

// Distance along the view axis; cleared depth (sky, background) is far away.
fn view_distance(pixel: vec2<i32>) -> f32 {
    let depth = textureLoad(scene_depth, pixel, 0);
    if depth >= 1.0 {
        return 1.0e9;
    }
    let uv = (vec2<f32>(pixel) + 0.5) * dof.sizes.xy;
    let clip = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let view = dof.inv_projection * clip;
    if abs(view.w) < 1.0e-9 {
        return 1.0e9;
    }
    return max(-view.z / view.w, 0.0);
}

// Signed CoC in full-resolution pixels. It is 0 inside the sharp band and
// grows with the inverse distance from the band edge, as a thin lens does:
// behind, 1 - edge / z reaches the cap only at infinity; in front, edge / z - 1
// reaches it at half the edge distance.
fn coc(z: f32) -> f32 {
    let max_radius = dof.focus.z;
    if z > dof.focus.y {
        return clamp(1.0 - dof.focus.y / z, 0.0, 1.0) * max_radius;
    }
    if z < dof.focus.x {
        return -clamp(dof.focus.x / max(z, 1.0e-4) - 1.0, 0.0, 1.0) * max_radius;
    }
    return 0.0;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Half resolution: colour and the strongest CoC of each 2 x 2 block. Pixels
// whose CoC is unlike the chosen one contribute little colour, and bright
// pixels are tamed so single highlights do not flicker as spots.
@fragment fn fs_prefilter(v: Output) -> @location(0) vec4<f32> {
    let full = vec2<i32>(textureDimensions(scene_color));
    let base = vec2<i32>(v.position.xy) * 2;
    var colors: array<vec3<f32>, 4>;
    var cocs: array<f32, 4>;
    var strongest = 0.0;
    for (var i = 0; i < 4; i++) {
        let pixel = min(base + vec2<i32>(i & 1, i >> 1u), full - vec2<i32>(1));
        colors[i] = max(textureLoad(scene_color, pixel, 0).rgb, vec3<f32>(0.0));
        cocs[i] = coc(view_distance(pixel));
        if abs(cocs[i]) > abs(strongest) {
            strongest = cocs[i];
        }
    }
    var rgb = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = 0; i < 4; i++) {
        var similar = 1.0;
        if abs(strongest) > 1.0e-4 {
            similar = 0.05 + clamp(cocs[i] / strongest, 0.0, 1.0);
        }
        let weight = similar / (1.0 + luma(colors[i]));
        rgb += colors[i] * weight;
        total += weight;
    }
    return vec4<f32>(rgb / max(total, 1.0e-6), strongest * 0.5);
}

struct Layers {
    @location(0) far: vec4<f32>,
    @location(1) near: vec4<f32>,
};

const RINGS: i32 = 3;
const KERNEL: f32 = 37.0; // 1 + 6 + 12 + 18 samples
const MARGIN: f32 = 1.0;  // half-resolution texels of soft edge

// Half resolution: gather a disc of the largest radius into a far layer
// (rgb) and a near layer (rgb, coverage alpha).
@fragment fn fs_blur(v: Output) -> Layers {
    let center = textureSampleLevel(half_a, linear_clamp, v.uv, 0.0);
    let max_radius = dof.focus.z * 0.5;
    let area = max(max_radius * max_radius, 1.0e-6);
    var far = vec4<f32>(center.rgb, 1.0);
    var near = vec4<f32>(0.0);
    if -center.a > 0.5 {
        near = vec4<f32>(center.rgb, 1.0) / max(KERNEL * center.a * center.a / area, 1.0);
    }
    for (var ring = 1; ring <= RINGS; ring++) {
        let count = ring * 6;
        let radius = f32(ring) / f32(RINGS) * max_radius;
        for (var i = 0; i < count; i++) {
            let angle = (f32(i) + 0.5 * f32(ring & 1)) * 6.2831853 / f32(count);
            let offset = vec2<f32>(cos(angle), sin(angle)) * radius;
            let s = textureSampleLevel(half_a, linear_clamp, v.uv + offset * dof.sizes.zw, 0.0);
            let far_coc = max(min(center.a, s.a), 0.0);
            let far_weight = clamp((far_coc - radius + MARGIN) / MARGIN, 0.0, 1.0);
            far += vec4<f32>(s.rgb, 1.0) * far_weight;
            if -s.a > 0.5 {
                // Each near sample spreads its light over its own disc.
                let cover = clamp((-s.a - radius + MARGIN) / MARGIN, 0.0, 1.0);
                let share = max(KERNEL * s.a * s.a / area, 1.0);
                near += vec4<f32>(s.rgb, 1.0) * (cover / share);
            }
        }
    }
    var layers: Layers;
    layers.far = vec4<f32>(far.rgb / far.a, 1.0);
    layers.near = vec4<f32>(near.rgb / max(near.a, 1.0e-6), clamp(near.a, 0.0, 1.0));
    return layers;
}

// Full resolution: the sharp image, replaced by the far layer where this
// pixel's own CoC is blurred, then covered by the near layer.
@fragment fn fs_combine(v: Output) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(v.position.xy);
    let sharp = textureLoad(scene_color, pixel, 0);
    let radius = coc(view_distance(pixel)) * 0.5;
    // A four-tap tent smooths the upsampled half-resolution layers.
    let t = dof.sizes.zw * 0.5;
    var far = vec3<f32>(0.0);
    var near = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let uv = v.uv + vec2<f32>(select(-t.x, t.x, (i & 1) == 1), select(-t.y, t.y, i >= 2));
        far += textureSampleLevel(half_a, linear_clamp, uv, 0.0).rgb;
        let n = textureSampleLevel(half_b, linear_clamp, uv, 0.0);
        near += vec4<f32>(n.rgb * n.a, n.a);
    }
    far *= 0.25;
    near *= 0.25;
    let far_amount = smoothstep(0.25, 1.0, radius);
    var rgb = mix(max(sharp.rgb, vec3<f32>(0.0)), far, far_amount);
    rgb = rgb * (1.0 - near.a) + near.rgb;
    return vec4<f32>(rgb, sharp.a);
}
