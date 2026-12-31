// Screen-space reflections: follow each mirrored ray over the scene's depth,
// read the opaque picture where it meets something, and put that in the
// place of the baked reflection.
struct Mirror {
    // World to view, and view to clip with the draw's own offset.
    view: mat4x4<f32>,
    projection: mat4x4<f32>,
    inverse_projection: mat4x4<f32>,
    // Width and height in pixels, and the nearest distance drawn.
    size: vec4<f32>,
    // Distance, thickness, roughness limit, intensity.
    look: vec4<f32>,
    // Pixels one ray stands for each way, steps, levels of `softer`, and 1
    // for an orthographic camera.
    counts: vec4<u32>,
};
@group(0) @binding(0) var<uniform> settings: Mirror;
@group(0) @binding(1) var surfaces: texture_2d<u32>;
@group(0) @binding(2) var scene_depth: texture_depth_2d;
// The opaque picture for the trace, and the rays' result for the join.
@group(0) @binding(3) var picture: texture_2d<f32>;
@group(0) @binding(4) var softer: texture_2d<f32>;
@group(0) @binding(5) var smooth_sampler: sampler;

const SKY: f32 = 1e30;

@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

struct Surface {
    // The samples where it shows; none where nothing mirrors.
    samples: u32,
    normal: vec3<f32>,
    roughness: f32,
    weight: vec3<f32>,
    baked: vec3<f32>,
};
// The one place that reads what the scene's surfaces are.
fn surface_at(pixel: vec2<i32>) -> Surface {
    let raw = textureLoad(surfaces, pixel, 0);
    let flat = unpack2x16snorm(raw.x);
    var n = vec3<f32>(flat, 1.0 - abs(flat.x) - abs(flat.y));
    let under = max(-n.z, 0.0);
    n.x += select(under, -under, n.x >= 0.0);
    n.y += select(under, -under, n.y >= 0.0);
    let shares = unpack4x8unorm(raw.w);
    return Surface(
        raw.z >> 16u,
        normalize(n),
        shares.w,
        shares.rgb * shares.rgb,
        vec3<f32>(unpack2x16float(raw.y), unpack2x16float(raw.z & 0xffffu).x),
    );
}

fn view_point(at: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec2<f32>(at.x / settings.size.x * 2.0 - 1.0, 1.0 - at.y / settings.size.y * 2.0);
    let point = settings.inverse_projection * vec4<f32>(ndc, depth, 1.0);
    return point.xyz / point.w;
}
fn pixel_of(ndc: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * settings.size.xy;
}
// How far in front of the camera the scene stands at a place in the picture.
fn distance_at(at: vec2<f32>) -> f32 {
    let pixel = clamp(vec2<i32>(floor(at)), vec2<i32>(0), vec2<i32>(settings.size.xy) - vec2<i32>(1));
    let depth = textureLoad(scene_depth, pixel, 0);
    if depth >= 1.0 {
        return SKY;
    }
    let point = settings.inverse_projection * vec4<f32>(0.0, 0.0, depth, 1.0);
    return -point.z / point.w;
}

struct Hit {
    found: bool,
    at: vec2<f32>,
    // How far in front of the camera, and how far from the surface.
    depth: f32,
    travel: f32,
};
// A ray from `start` in the view's space, in steps that begin a pixel long
// and grow until they reach its end.
fn march(start: vec3<f32>, ray: vec3<f32>) -> Hit {
    var none = Hit(false, vec2<f32>(0.0), 0.0, 0.0);
    var reach = settings.look.x;
    let near = settings.size.z;
    if ray.z > 0.0 {
        reach = min(reach, max(-near - start.z, 0.0) / ray.z * 0.999);
    }
    let end = start + ray * reach;
    let clip_start = settings.projection * vec4<f32>(start, 1.0);
    let clip_end = settings.projection * vec4<f32>(end, 1.0);
    // Over the picture, 1 / w and z / w change evenly.
    let w = vec2<f32>(1.0 / clip_start.w, 1.0 / clip_end.w);
    let z = vec2<f32>(-start.z, -end.z) * w;
    let from_pixel = pixel_of(clip_start.xy * w.x);
    let span = pixel_of(clip_end.xy * w.y) - from_pixel;
    let edge = select(vec2<f32>(0.0), settings.size.xy, span > vec2<f32>(0.0));
    let room = (edge - from_pixel) / select(vec2<f32>(1e-6), span, abs(span) > vec2<f32>(1e-6));
    var last = 1.0;
    if abs(span.x) > 1e-6 {
        last = min(last, room.x);
    }
    if abs(span.y) > 1e-6 {
        last = min(last, room.y);
    }
    let pixels = max(abs(span.x), abs(span.y)) * last;
    if !(pixels >= 1.0) {
        return none;
    }
    let steps = f32(settings.counts.y);
    let growth = max(pixels - steps, 0.0) / (steps * (steps - 1.0));
    var before = 0.0;
    var before_depth = -start.z;
    for (var index = 1u; index <= settings.counts.y; index++) {
        let count = f32(index);
        let along = min(count * (1.0 + growth * (count - 1.0)), pixels);
        let share = along / pixels * last;
        let depth = mix(z.x, z.y, share) / mix(w.x, w.y, share);
        let seen = distance_at(from_pixel + span * share);
        // Behind what shows here, and not so far that it passes behind it.
        if depth >= seen && min(depth, before_depth) <= seen + settings.look.y {
            var low = before;
            var high = share;
            var high_depth = depth;
            var high_seen = seen;
            for (var half = 0; half < 6; half++) {
                let middle = 0.5 * (low + high);
                let middle_depth = mix(z.x, z.y, middle) / mix(w.x, w.y, middle);
                let middle_seen = distance_at(from_pixel + span * middle);
                if middle_depth >= middle_seen {
                    high = middle;
                    high_depth = middle_depth;
                    high_seen = middle_seen;
                } else {
                    low = middle;
                }
            }
            let low_depth = mix(z.x, z.y, low) / mix(w.x, w.y, low);
            if min(low_depth, high_depth) <= high_seen + settings.look.y {
                // Distance along the ray, from the even change of 1 / w.
                let travelled = reach * high * w.y / mix(w.x, w.y, high);
                return Hit(true, from_pixel + span * high, high_depth, travelled);
            }
        }
        if along >= pixels {
            break;
        }
        before = share;
        before_depth = depth;
    }
    return none;
}

// How many pixels a metre covers that far in front of the camera.
fn pixels_a_metre(depth: f32) -> f32 {
    return settings.projection[1][1] * settings.size.y * 0.5 / select(depth, 1.0, settings.counts.w == 1u);
}

// The opaque picture around a hit, softer the wider the rough surface's
// reflections spread by the time they get there.
fn seen_at(hit: Hit, roughness: f32) -> vec3<f32> {
    let uv = hit.at / settings.size.xy;
    let spread = hit.travel * roughness * roughness * pixels_a_metre(hit.depth);
    let level = clamp(log2(max(spread, 1.0)), 0.0, f32(settings.counts.z));
    let sharp = textureSampleLevel(picture, smooth_sampler, uv, 0.0).rgb;
    let soft = textureSampleLevel(softer, smooth_sampler, uv, max(level - 1.0, 0.0)).rgb;
    return mix(sharp, soft, min(level, 1.0));
}

// The picture mirrored at one ray's pixel, times how sure it is, and that.
@fragment fn trace(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(at.xy) * i32(settings.counts.x);
    let surface = surface_at(pixel);
    let limit = settings.look.z;
    var sure = 1.0 - smoothstep(limit * 0.6, limit, surface.roughness);
    if surface.samples == 0u || sure <= 0.0 {
        return vec4<f32>(0.0);
    }
    let centre = vec2<f32>(pixel) + vec2<f32>(0.5);
    let depth = textureLoad(scene_depth, pixel, i32(firstTrailingBit(surface.samples)));
    let point = view_point(centre, depth);
    let ortho = settings.counts.w == 1u;
    let look = select(normalize(point), vec3<f32>(0.0, 0.0, -1.0), ortho);
    let normal = (settings.view * vec4<f32>(surface.normal, 0.0)).xyz;
    let ray = reflect(look, normal);
    // Off the surface by the width of a pixel there, so that a ray which
    // leaves at a grazing angle does not meet the surface again.
    let off = 0.0005 + max(-point.z * 0.0005, 1.0 / pixels_a_metre(-point.z));
    let hit = march(point + normal * off, ray);
    if !hit.found {
        return vec4<f32>(0.0);
    }
    // Out towards the edges of the picture and the end of the ray.
    let uv = hit.at / settings.size.xy;
    let inside = min(uv, vec2<f32>(1.0) - uv);
    sure *= smoothstep(0.0, 0.08, min(inside.x, inside.y));
    sure *= 1.0 - smoothstep(0.7, 1.0, hit.travel / settings.look.x);
    // A ray back at the camera would show the side of things it cannot see.
    sure *= 1.0 - smoothstep(0.5, 0.9, dot(ray, -look));
    return vec4<f32>(min(seen_at(hit, surface.roughness), vec3<f32>(32768.0)) * sure, sure);
}

// The rays' result at a pixel. Where one ray stands for several pixels, the
// nearest rays that left the same surface share it.
fn mirrored(pixel: vec2<i32>, surface: Surface) -> vec4<f32> {
    let scale = i32(settings.counts.x);
    if scale == 1 {
        return textureLoad(picture, pixel, 0);
    }
    let base = pixel / scale;
    let part = vec2<f32>(pixel - base * scale) / f32(scale);
    let last = vec2<i32>(textureDimensions(picture)) - vec2<i32>(1);
    let sample = i32(firstTrailingBit(surface.samples));
    let here = view_point(vec2<f32>(pixel), textureLoad(scene_depth, pixel, sample));
    let normal = (settings.view * vec4<f32>(surface.normal, 0.0)).xyz;
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var index = 0; index < 4; index++) {
        let step = vec2<i32>(index & 1, index >> 1u);
        let ray = min(base + step, last);
        let there = surface_at(ray * scale);
        if there.samples == 0u {
            continue;
        }
        let depth = textureLoad(scene_depth, ray * scale, i32(firstTrailingBit(there.samples)));
        let off = dot(view_point(vec2<f32>(ray * scale), depth) - here, normal);
        let near = select(1.0 - part, part, step == vec2<i32>(1));
        let alike = pow(max(dot(there.normal, surface.normal), 0.0), 32.0)
            * f32(abs(off) <= 0.002 - here.z * 0.01);
        let share = near.x * near.y * alike;
        sum += textureLoad(picture, ray, 0) * share;
        total += share;
    }
    return sum / max(total, 1e-4) * f32(total > 1e-3);
}

struct Joined {
    @location(0) color: vec4<f32>,
    @builtin(sample_mask) samples: u32,
};
// Added to the picture: the mirrored light, less the baked light it covers.
@fragment fn join(@builtin(position) at: vec4<f32>) -> Joined {
    let pixel = vec2<i32>(at.xy);
    let surface = surface_at(pixel);
    if surface.samples == 0u {
        discard;
    }
    let seen = mirrored(pixel, surface);
    if seen.a <= 0.0 {
        discard;
    }
    let change = (surface.weight * seen.rgb - surface.baked * seen.a) * settings.look.w;
    return Joined(vec4<f32>(change, 0.0), surface.samples);
}
//#soften
// The next smaller level of the picture: each texel the average of four.
@group(0) @binding(0) var larger: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn soften(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let small = max(vec2<f32>(textureDimensions(larger) / 2u), vec2<f32>(1.0));
    // Four reads between texels make a wider, smoother average than one.
    let uv = at.xy / small;
    let step = 0.5 / small;
    var sum = vec3<f32>(0.0);
    for (var index = 0u; index < 4u; index++) {
        let side = vec2<f32>(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
        sum += textureSampleLevel(larger, smooth_sampler, uv + side * step, 0.0).rgb;
    }
    return vec4<f32>(sum * 0.25, 1.0);
}
