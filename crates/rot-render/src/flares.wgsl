// Lens flares: how much of each source a view sees, then the shapes it
// throws across the picture. `flares.rs` places both.

struct Measure {
    // How much of this step's reading replaces the last one's.
    weight: f32,
    pad_a: f32,
    pad_b: f32,
    pad_c: f32,
};
struct Source {
    // Where the middle of the source is, and its depth at its near side.
    center: vec2<f32>,
    depth: f32,
    // Its place in `before`, or NONE when it has none.
    earlier: u32,
    radius: vec2<f32>,
    pad: vec2<f32>,
};
const NONE: u32 = 0xffffffffu;
const POINTS: u32 = 32u;

@group(0) @binding(0) var<uniform> measuring: Measure;
@group(0) @binding(1) var<storage, read> sources: array<Source>;
@group(0) @binding(2) var<storage, read> before: array<f32>;
@group(0) @binding(3) var<storage, read_write> now: array<f32>;
@group(0) @binding(4) var depth_single: texture_depth_2d;
@group(0) @binding(5) var depth_many: texture_depth_multisampled_2d;

// The point `index` of a disc filled evenly by a golden-angle spiral, two
// pixels wide at the least so a far source is still read at several.
fn point_on(source: Source, index: u32, size: vec2<f32>) -> vec2<f32> {
    let out = sqrt((f32(index) + 0.5) / f32(POINTS));
    let turn = f32(index) * 2.39996323;
    return source.center + max(source.radius, 2.0 / size) * out * vec2<f32>(cos(turn), sin(turn));
}

fn pixel_of(at: vec2<f32>, size: vec2<f32>) -> vec2<i32> {
    return vec2<i32>((at * vec2<f32>(0.5, -0.5) + 0.5) * size);
}

// A point outside the view is not read: what is there is unknown.
fn inside(at: vec2<f32>) -> bool {
    return all(abs(at) < vec2<f32>(1.0));
}

fn settle(index: u32, seen: u32, read: u32) {
    let share = f32(seen) / f32(max(read, 1u));
    let earlier = sources[index].earlier;
    if earlier == NONE {
        now[index] = share;
    } else {
        now[index] = mix(before[earlier], share, measuring.weight);
    }
}

@compute @workgroup_size(1)
fn measure_single(@builtin(global_invocation_id) id: vec3<u32>) {
    let source = sources[id.x];
    let size = vec2<f32>(textureDimensions(depth_single));
    var seen = 0u;
    var read = 0u;
    for (var index = 0u; index < POINTS; index++) {
        let at = point_on(source, index, size);
        if inside(at) {
            read++;
            seen += u32(textureLoad(depth_single, pixel_of(at, size), 0) >= source.depth);
        }
    }
    settle(id.x, seen, read);
}

@compute @workgroup_size(1)
fn measure_many(@builtin(global_invocation_id) id: vec3<u32>) {
    let source = sources[id.x];
    let size = vec2<f32>(textureDimensions(depth_many));
    let samples = textureNumSamples(depth_many);
    var seen = 0u;
    var read = 0u;
    for (var index = 0u; index < POINTS; index++) {
        let at = point_on(source, index, size);
        if inside(at) {
            read++;
            let depth = textureLoad(depth_many, pixel_of(at, size), i32(index % samples));
            seen += u32(depth >= source.depth);
        }
    }
    settle(id.x, seen, read);
}

struct Element {
    @builtin(position) position: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) @interpolate(flat) color: vec3<f32>,
    @location(2) @interpolate(flat) softness: f32,
    @location(3) @interpolate(flat) shape: u32,
};

// The aspect ratio of the view in x.
@group(0) @binding(0) var<uniform> view: vec4<f32>;
@group(0) @binding(1) var<storage, read> visible: array<f32>;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var picture_sampler: sampler;

@vertex
fn vs(
    @builtin(vertex_index) vertex: u32,
    @location(0) center_half: vec4<f32>,
    @location(1) color_softness: vec4<f32>,
    @location(2) turn: vec2<f32>,
    @location(3) source_shape: vec2<u32>,
) -> Element {
    let quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let corner = quad[vertex];
    let light = visible[source_shape.x];
    // A hidden source draws no pixels.
    let reach = corner * center_half.zw * f32(light > 0.0);
    let turned = vec2<f32>(
        reach.x * turn.x - reach.y * turn.y,
        reach.x * turn.y + reach.y * turn.x,
    );
    let at = center_half.xy + turned / vec2<f32>(view.x, 1.0);
    return Element(
        vec4<f32>(at, 0.0, 1.0),
        corner,
        color_softness.rgb * light,
        color_softness.a,
        source_shape.y,
    );
}

// 1 inside, 0 from 1 out, over the outer `softness` of the way.
fn falloff(distance: f32, softness: f32) -> f32 {
    return 1.0 - smoothstep(1.0 - max(softness, 0.02), 1.0, distance);
}

const RING: u32 = 1u;
const STREAK: u32 = 2u;

@fragment
fn fs_shape(in: Element) -> @location(0) vec4<f32> {
    var light = 0.0;
    if in.shape == STREAK {
        let away = abs(in.corner);
        light = falloff(away.x, in.softness) * falloff(away.y, in.softness);
    } else if in.shape == RING {
        let half_width = 0.05 + 0.15 * in.softness;
        let from_band = abs(length(in.corner) - (1.0 - half_width)) / half_width;
        light = falloff(from_band, in.softness);
    } else {
        // A soft disc gathers in the middle, as a glow does.
        let away = length(in.corner);
        let glow = max(1.0 - away, 0.0);
        light = mix(falloff(away, in.softness), glow * glow * glow, in.softness);
    }
    return vec4<f32>(in.color * light, 0.0);
}

@fragment
fn fs_picture(in: Element) -> @location(0) vec4<f32> {
    let uv = in.corner * vec2<f32>(0.5, -0.5) + 0.5;
    let texel = textureSample(picture, picture_sampler, uv);
    return vec4<f32>(in.color * texel.rgb * texel.a, 0.0);
}
