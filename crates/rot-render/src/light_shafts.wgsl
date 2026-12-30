// The sun and chosen lights seen in the scene's fog. `light_shafts.rs` puts
// the shadow and cookie parts of the surface shader in front of this file
// for the march, and names the limits.
//
// The fog has already faded the picture by its share F and added its colour.
// These passes add strength * the integral of light * phase * visibility dF
// along each ray: every metre scatters what it fades, never more.

struct Shafts {
    // Camera to world.
    world: mat4x4<f32>,
    // Half the picture's width and height a metre away and its middle; in an
    // orthographic view the same at any distance.
    lens: vec4<f32>,
    // The projection's depth terms, 1 in an orthographic view, and the
    // draw's place in TAA's round of eight.
    depth: vec4<f32>,
    // The picture in pixels and this draw's offset in them.
    size: vec4<f32>,
    // The pixels one marched pixel stands for, the sun's steps, a light's
    // steps and how many lights there are.
    counts: vec4<u32>,
    // The scene's fog as `ibl.fog_*` in surface.wgsl.
    fog_color_mode: vec4<f32>,
    fog_params: vec4<f32>,
    // The fog's most, its share of the sky, the strength and the scattering.
    fog_extra: vec4<f32>,
    // Towards the sun, and 1 while there is one.
    sun: vec4<f32>,
    // Its colour, and one more than the row of its cookie.
    sun_color: vec4<f32>,
    // Places in `local_lights`.
    lights: array<vec4<u32>, 4>,
};
@group(0) @binding(0) var<uniform> shafts: Shafts;
@group(0) @binding(4) var shaft_depth_single: texture_depth_2d;
@group(0) @binding(5) var shaft_depth_many: texture_depth_multisampled_2d;

// What a marched pixel stores as its distance when it sees the sky, within
// what a half can hold.
const SHAFT_SKY: f32 = 6e4;

fn shaft_pattern(cell: vec2<u32>) -> f32 {
    // An ordered 4x4 pattern: any four in a row and column hold each
    // sixteenth once.
    let x = cell.x & 3u;
    let y = cell.y & 3u;
    let q = x ^ y;
    return f32(((q & 1u) << 3u) | ((y & 1u) << 2u) | (q & 2u) | ((y & 2u) >> 1u)) / 16.0;
}

// How far forward of the camera a depth is.
fn shaft_forward(depth: f32) -> f32 {
    if depth >= 1.0 {
        return SHAFT_SKY;
    }
    if shafts.depth.z > 0.5 {
        return clamp((shafts.depth.y - depth) / shafts.depth.x, 0.0, SHAFT_SKY);
    }
    return min(shafts.depth.y / min(depth + shafts.depth.x, -1e-9), SHAFT_SKY);
}
//#march
@group(0) @binding(2) var ibl_brdf_lut: texture_2d_array<f32>;
@group(0) @binding(6) var<storage, read> local_lights: array<LocalLight>;

// The sky has no distance: its fog is a share of the picture (sky.wgsl). A
// beam in front of the sky counts whole this far, and by that share beyond.
const SHAFT_SKY_NEAR: f32 = 100.0;

struct ShaftRay {
    start: vec3<f32>,
    // Metres along the ray for each metre forward.
    reach: f32,
    way: vec3<f32>,
    // The fog's density at the start, and how it thins along the ray.
    dense: f32,
    thins: f32,
};

fn shaft_ray(pixel: vec2<f32>) -> ShaftRay {
    let clip = (pixel - shafts.size.zw) / shafts.size.xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    var ray: ShaftRay;
    if shafts.depth.z > 0.5 {
        let at = (clip - shafts.lens.zw) * shafts.lens.xy;
        ray.start = (shafts.world * vec4<f32>(at, 0.0, 1.0)).xyz;
        ray.way = normalize(-shafts.world[2].xyz);
        ray.reach = 1.0;
    } else {
        let at = vec3<f32>((clip + shafts.lens.zw) * shafts.lens.xy, -1.0);
        let along = (shafts.world * vec4<f32>(at, 0.0)).xyz;
        ray.start = shafts.world[3].xyz;
        ray.reach = length(along);
        ray.way = along / ray.reach;
    }
    let falloff = select(0.0, shafts.fog_params.z, shafts.fog_params.z > 1e-5);
    ray.dense = shafts.fog_params.x * exp(-clamp(falloff * (ray.start.y - shafts.fog_params.w), -40.0, 40.0));
    ray.thins = falloff * ray.way.y;
    return ray;
}

// How much fog lies along the first `dist` metres, as `apply_fog` in
// surface.wgsl adds it up.
fn shaft_thickness(ray: ShaftRay, dist: f32) -> f32 {
    let fall = clamp(ray.thins * dist, -40.0, 40.0);
    if abs(fall) < 1e-3 {
        return ray.dense * dist * (1.0 - 0.5 * fall);
    }
    return min(ray.dense * (1.0 - exp(-fall)) / ray.thins, 1e6);
}

// The share of the picture the fog fades over the first `dist` metres.
fn shaft_faded(ray: ShaftRay, dist: f32) -> f32 {
    let mode = shafts.fog_color_mode.w;
    var share = 0.0;
    if mode < 1.5 {
        share = (dist - shafts.fog_params.x) / max(shafts.fog_params.y - shafts.fog_params.x, 1e-4);
    } else {
        let thick = shaft_thickness(ray, dist);
        share = 1.0 - exp(-select(thick, thick * thick, mode > 2.5));
    }
    return clamp(share, 0.0, shafts.fog_extra.x);
}

// How much of the picture one more metre fades.
fn shaft_fades(ray: ShaftRay, dist: f32) -> f32 {
    let mode = shafts.fog_color_mode.w;
    if shaft_faded(ray, dist) >= shafts.fog_extra.x {
        return 0.0;
    }
    if mode < 1.5 {
        let span = max(shafts.fog_params.y - shafts.fog_params.x, 1e-4);
        return select(0.0, 1.0 / span, dist > shafts.fog_params.x);
    }
    let thick = shaft_thickness(ray, dist);
    let here = min(ray.dense * exp(-clamp(ray.thins * dist, -40.0, 40.0)), 1e6);
    if mode < 2.5 {
        return here * exp(-thick);
    }
    return 2.0 * thick * here * exp(-thick * thick);
}

// `shaft_faded` the other way round: where the fog has faded this share.
fn shaft_where(ray: ShaftRay, share: f32) -> f32 {
    let mode = shafts.fog_color_mode.w;
    if mode < 1.5 {
        return mix(shafts.fog_params.x, shafts.fog_params.y, share);
    }
    var thick = -log(max(1.0 - share, 1e-7));
    if mode > 2.5 {
        thick = sqrt(thick);
    }
    let even = thick / max(ray.dense, 1e-20);
    let bend = even * ray.thins;
    if abs(bend) < 1e-3 {
        return even * (1.0 + 0.5 * bend);
    }
    return -log(max(1.0 - bend, 1e-17)) / ray.thins;
}

// The light one direction sends on towards the camera: Henyey-Greenstein,
// scaled so that fog lit evenly from all sides shows the light's own colour
// at a quarter.
fn shaft_phase(toward: f32) -> f32 {
    let g = shafts.fog_extra.w;
    let base = max(1.0 + g * g - 2.0 * g * toward, 1e-4);
    return 0.25 * (1.0 - g * g) / (base * sqrt(base));
}

fn shaft_sun_open(at: vec3<f32>, forward: f32) -> f32 {
    let cascade = csm_cascade_index(forward);
    if cascade > 3u {
        return 1.0;
    }
    let clip = csm_shadow.matrices[cascade] * vec4<f32>(at, 1.0);
    let ndc = clip.xyz / clip.w;
    if abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0 || ndc.z < 0.0 {
        return 1.0;
    }
    // Air past the last surface is still behind whatever casts there.
    let reference = clamp(ndc.z - csm_shadow.bias_params[cascade].y, 0.0, 1.0);
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let open = textureSampleCompareLevel(csm_depth, sun_compare, uv, i32(cascade), reference);
    let fades = csm_shadow.soft.y;
    if fades <= 0.0 {
        return open;
    }
    return mix(open, 1.0, clamp((forward - fades) / max(csm_shadow.csm_flags.z - fades, 1e-4), 0.0, 1.0));
}

fn shaft_light_open(light: LocalLight, at: vec3<f32>) -> f32 {
    if csm_shadow.atlas_info.x < 0.5 || light.params.y < -0.5 {
        return 1.0;
    }
    let face = select(point_face_index(at - light.position_range.xyz), 0u, light.params.x > 0.0);
    let entry = local_shadows[u32(light.params.y) + face];
    let clip = entry.view_projection * vec4<f32>(at, 1.0);
    let ndc = clip.xyz / max(clip.w, 1e-5);
    if clip.w <= 1e-5 || abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0 || ndc.z < 0.0 {
        return 1.0;
    }
    let half = vec2<f32>(0.5 * entry.bias_params.z);
    let uv = clamp(
        entry.atlas_rect.xy + vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * entry.atlas_rect.zw,
        entry.atlas_rect.xy + half,
        entry.atlas_rect.xy + entry.atlas_rect.zw - half,
    );
    return textureSampleCompareLevel(local_shadow_atlas, sun_compare, uv, clamp(ndc.z - entry.bias_params.x, 0.0, 1.0));
}

// The fog's share up to a point, less where the sky is behind it.
struct ShaftSpan {
    whole: f32,
    all: f32,
    beyond: f32,
};

fn shaft_counted(span: ShaftSpan, share: f32) -> f32 {
    return min(share, span.whole) + span.beyond * max(share - span.whole, 0.0);
}

fn shaft_uncounted(span: ShaftSpan, counted: f32) -> f32 {
    if counted <= span.whole {
        return counted;
    }
    return span.whole + (counted - span.whole) / max(span.beyond, 1e-6);
}

// Each step stands for the same share of the fading, so a sun that nothing
// blocks adds exactly the fog's own share.
fn shaft_sun(ray: ShaftRay, span: ShaftSpan, offset: f32) -> vec3<f32> {
    let row = u32(shafts.sun_color.w);
    let total = shaft_counted(span, span.all);
    let shadowed = csm_shadow.csm_flags.x > 0.5;
    var seen = vec3<f32>(total);
    if shadowed || row > 0u {
        // Nothing past the shadows' reach is blocked.
        let end = shaft_where(ray, span.all);
        let reach = select(SHAFT_SKY, csm_shadow.csm_flags.z, shadowed) * ray.reach;
        var marched = total;
        if end > reach {
            marched = shaft_counted(span, min(shaft_faded(ray, reach), span.all));
        }
        let steps = shafts.counts.y;
        var lit = vec3<f32>(0.0);
        for (var step = 0u; step < steps; step++) {
            let counted = marched * (f32(step) + offset) / f32(steps);
            let dist = max(shaft_where(ray, shaft_uncounted(span, counted)), 0.0);
            let at = ray.start + ray.way * dist;
            var open = vec3<f32>(1.0);
            if shadowed {
                open = vec3<f32>(shaft_sun_open(at, dist / ray.reach));
            }
            if row > 0u && open.x > 0.0 {
                let pixel = shaft_pixel(dist);
                open *= rot_cookie(row - 1u, at, pixel[0], pixel[1], false);
            }
            lit += open;
        }
        var past = vec3<f32>(total - marched);
        if row > 0u && total > marched {
            // The smallest mip: the picture's average.
            past *= rot_cookie(row - 1u, ray.start, shafts.world[0].xyz * 1e5, shafts.world[1].xyz * 1e5, false);
        }
        seen = lit * marched / f32(steps) + past;
    }
    return seen * shafts.sun_color.rgb * shaft_phase(dot(shafts.sun.xyz, ray.way));
}

// The world's steps to the next marched pixels.
fn shaft_pixel(dist: f32) -> mat2x3<f32> {
    let grown = 2.0 * f32(shafts.counts.x) * shafts.lens.xy / shafts.size.xy
        * select(dist, 1.0, shafts.depth.z > 0.5);
    return mat2x3<f32>(shafts.world[0].xyz * grown.x, shafts.world[1].xyz * grown.y);
}

// The part of `near..far` along the ray inside a spot's cone.
fn shaft_in_cone(light: LocalLight, from_light: vec3<f32>, way: vec3<f32>, near_far: vec2<f32>) -> vec2<f32> {
    let outer = 1.0 - 0.5 * light.spot_axis_outer.w;
    // As good as a half space: the light's own falloff cuts it.
    if outer < 0.02 {
        return near_far;
    }
    let ahead = -light.spot_axis_outer.xyz;
    let turn = dot(way, ahead);
    let start = dot(from_light, ahead);
    let square = outer * outer;
    var a = turn * turn - square;
    if abs(a) < 1e-5 {
        a = select(-1e-5, 1e-5, a >= 0.0);
    }
    let b = 2.0 * (turn * start - square * dot(way, from_light));
    let c = start * start - square * dot(from_light, from_light);
    let under = b * b - 4.0 * a * c;
    if a < 0.0 && under <= 0.0 {
        return vec2<f32>(0.0);
    }
    let q = -0.5 * (b + select(-1.0, 1.0, b >= 0.0) * sqrt(max(under, 0.0)));
    let first = q / a;
    let second = select(first, c / q, abs(q) > 1e-12);
    let low = min(first, second);
    let high = max(first, second);
    if a > 0.0 {
        // The ray ends inside: ahead of the light or behind it.
        if turn > 0.0 {
            return vec2<f32>(max(near_far.x, high), near_far.y);
        }
        return vec2<f32>(near_far.x, min(near_far.y, low));
    }
    if start + turn * 0.5 * (low + high) <= 0.0 {
        return vec2<f32>(0.0);
    }
    return vec2<f32>(max(near_far.x, low), min(near_far.y, high));
}

// A Point or Spot light's glow. The steps crowd where the light is nearest,
// so that they cancel its fall with distance.
fn shaft_light(index: u32, ray: ShaftRay, end: f32, sky: f32, offset: f32) -> vec3<f32> {
    let light = local_lights[index];
    let from_light = ray.start - light.position_range.xyz;
    let middle = -dot(from_light, ray.way);
    let aside = from_light + ray.way * middle;
    let aside_sq = dot(aside, aside);
    let left = light.position_range.w * light.position_range.w - aside_sq;
    if left <= 0.0 {
        return vec3<f32>(0.0);
    }
    var part = vec2<f32>(max(middle - sqrt(left), 0.0), min(middle + sqrt(left), end));
    let is_spot = light.params.x > 0.0;
    if is_spot {
        part = shaft_in_cone(light, from_light, ray.way, part);
    }
    if part.y <= part.x {
        return vec3<f32>(0.0);
    }
    let scale = sqrt(1.0 + aside_sq);
    let turn = atan((part - middle) / scale);
    let steps = shafts.counts.z;
    var lit = vec3<f32>(0.0);
    for (var step = 0u; step < steps; step++) {
        let along = middle + scale * tan(mix(turn.x, turn.y, (f32(step) + offset) / f32(steps)));
        let at = ray.start + ray.way * along;
        let delta = light.position_range.xyz - at;
        let near_sq = dot(delta, delta);
        // As surface.wgsl fades a light, without the 1 / (1 + d2) that the
        // steps stand for.
        let q = min(near_sq * light.color_inv_range_sq.w, 1.0);
        var bright = (1.0 - q * q) * (1.0 - q * q);
        let direction = delta / sqrt(max(near_sq, 1e-8));
        if is_spot {
            let chord = direction - light.spot_axis_outer.xyz;
            let angular = clamp((light.spot_axis_outer.w - dot(chord, chord)) * light.params.x, 0.0, 1.0);
            bright *= angular * angular;
        }
        bright *= shaft_fades(ray, along) * shaft_phase(dot(direction, ray.way));
        bright *= select(1.0, sky, along > SHAFT_SKY_NEAR);
        if bright <= 0.0 {
            continue;
        }
        var color = vec3<f32>(bright * shaft_light_open(light, at));
        if light.params.z >= 2.0 && color.x > 0.0 {
            let pixel = shaft_pixel(along);
            color *= rot_cookie(u32(light.params.z - 2.0 + 0.5), at, pixel[0], pixel[1], true);
        }
        lit += color;
    }
    return lit * light.color_inv_range_sq.rgb * (turn.y - turn.x) / (scale * f32(steps));
}

fn shaft_march(cell: vec2<u32>, pixel: vec2<f32>, depth: f32) -> vec4<f32> {
    let ray = shaft_ray(pixel);
    let forward = shaft_forward(depth);
    let end = forward * ray.reach;
    var span: ShaftSpan;
    span.all = shaft_faded(ray, end);
    span.whole = span.all;
    span.beyond = 1.0;
    if depth >= 1.0 {
        let share = (1.0 - smoothstep(0.0, 0.35, max(ray.way.y, 0.0))) * shafts.fog_extra.y;
        span.beyond = clamp(share, 0.0, 1.0);
        span.whole = shaft_faded(ray, SHAFT_SKY_NEAR);
    }
    let offset = shaft_pattern(cell) + (0.5 + shafts.depth.w) / 128.0;
    var light = vec3<f32>(0.0);
    if shafts.sun.w > 0.5 && span.all > 0.0 {
        light += shaft_sun(ray, span, offset);
    }
    for (var slot = 0u; slot < shafts.counts.w; slot++) {
        let shifted = fract(offset + f32(slot) * 0.618034);
        light += shaft_light(shafts.lights[slot / 4u][slot % 4u], ray, end, span.beyond, shifted);
    }
    return vec4<f32>(min(light * shafts.fog_extra.z, vec3<f32>(3e4)), forward);
}

// Each marched pixel looks at the nearest or the furthest corner of the
// pixels it stands for, in turns, so that both sides of an edge are there.
struct ShaftPick {
    at: array<vec2<i32>, 4>,
    nearest: bool,
};

fn shaft_corners(position: vec4<f32>) -> ShaftPick {
    let cell = vec2<i32>(position.xy);
    let scale = i32(shafts.counts.x);
    let last = vec2<i32>(shafts.size.xy) - 1;
    let low = min(cell * scale + scale / 2 - 1, last);
    let high = min(cell * scale + scale / 2, last);
    return ShaftPick(
        array(low, vec2<i32>(high.x, low.y), vec2<i32>(low.x, high.y), high),
        (((cell.x >> 1u) + cell.y) & 1) == 0,
    );
}

fn shaft_picked(position: vec4<f32>, pick: ShaftPick, depths: vec4<f32>) -> vec4<f32> {
    var best = 0;
    for (var corner = 1; corner < 4; corner++) {
        if (depths[corner] < depths[best]) == pick.nearest && depths[corner] != depths[best] {
            best = corner;
        }
    }
    return shaft_march(vec2<u32>(position.xy), vec2<f32>(pick.at[best]) + 0.5, depths[best]);
}

@fragment fn shaft_march_single(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pick = shaft_corners(position);
    return shaft_picked(position, pick, vec4<f32>(
        textureLoad(shaft_depth_single, pick.at[0], 0),
        textureLoad(shaft_depth_single, pick.at[1], 0),
        textureLoad(shaft_depth_single, pick.at[2], 0),
        textureLoad(shaft_depth_single, pick.at[3], 0),
    ));
}

@fragment fn shaft_march_many(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pick = shaft_corners(position);
    return shaft_picked(position, pick, vec4<f32>(
        textureLoad(shaft_depth_many, pick.at[0], 0),
        textureLoad(shaft_depth_many, pick.at[1], 0),
        textureLoad(shaft_depth_many, pick.at[2], 0),
        textureLoad(shaft_depth_many, pick.at[3], 0),
    ));
}
//#join
@group(0) @binding(1) var shaft_marched: texture_2d<f32>;

// How much a marched pixel at one distance says about another.
fn shaft_alike(there: f32, here: f32) -> f32 {
    return exp2(-24.0 * abs(there - here) / max(max(there, here), 1e-4));
}

// The average of a whole pattern: four by four, with the outer rows halved.
@fragment fn shaft_smooth(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let cell = vec2<i32>(position.xy);
    let last = vec2<i32>(textureDimensions(shaft_marched)) - 1;
    let here = textureLoad(shaft_marched, cell, 0);
    var light = vec3<f32>(0.0);
    var total = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let there = textureLoad(shaft_marched, clamp(cell + vec2<i32>(x, y), vec2<i32>(0), last), 0);
            let edge = select(1.0, 0.5, abs(x) == 2) * select(1.0, 0.5, abs(y) == 2);
            let weight = edge * shaft_alike(there.a, here.a);
            light += there.rgb * weight;
            total += weight;
        }
    }
    return vec4<f32>(light / total, here.a);
}

// What the four marched pixels around a pixel say at its own distance.
fn shaft_joined(pixel: vec2<f32>, depth: f32) -> vec3<f32> {
    let here = shaft_forward(depth);
    let at = pixel / f32(shafts.counts.x) - 0.5;
    let low = vec2<i32>(floor(at));
    let part = at - floor(at);
    let last = vec2<i32>(textureDimensions(shaft_marched)) - 1;
    var light = vec3<f32>(0.0);
    var total = 0.0;
    for (var corner = 0; corner < 4; corner++) {
        let step = vec2<i32>(corner & 1, corner >> 1u);
        let there = textureLoad(shaft_marched, clamp(low + step, vec2<i32>(0), last), 0);
        let near = mix(1.0 - part, part, vec2<f32>(step));
        let weight = (near.x * near.y + 0.01) * (shaft_alike(there.a, here) + 1e-5);
        light += there.rgb * weight;
        total += weight;
    }
    return light / total;
}

@fragment fn shaft_join_single(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let dry = shaft_dry(position.xy);
    let depth = textureLoad(shaft_depth_single, vec2<i32>(position.xy), 0);
    return vec4<f32>(shaft_joined(position.xy, depth) * dry, 0.0);
}

// Two and four samples a pixel.
@fragment fn shaft_join_many(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let dry = shaft_dry(position.xy);
    let at = vec2<i32>(position.xy);
    let last = i32(textureNumSamples(shaft_depth_many)) - 1;
    let first = textureLoad(shaft_depth_many, at, 0);
    var light = shaft_joined(position.xy, first);
    var seen = 1.0;
    for (var sample = 1; sample <= last; sample++) {
        let depth = textureLoad(shaft_depth_many, at, sample);
        // The same surface as the first: the same light.
        let same = shaft_alike(shaft_forward(depth), shaft_forward(first)) > 0.7;
        if same {
            light += light / seen;
        } else {
            light += shaft_joined(position.xy, depth);
        }
        seen += 1.0;
    }
    return vec4<f32>(light / seen * dry, 0.0);
}
