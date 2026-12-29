// What a view sees through water, for the part of each ray between the near
// plane and the scene that runs through one. `underwater.rs` picks the
// waters and names the limits.

struct Water {
    // Rows that take a world point to -1..1 across, 0..-1 from the surface at
    // rest to the Depth, and -1..1 along.
    across: vec4<f32>,
    down: vec4<f32>,
    along: vec4<f32>,
    // The surface at rest: its height at the origin and growth along x and z,
    // then how fast light is lost in a metre.
    rest: vec4<f32>,
    // Then the distortion.
    color: vec4<f32>,
    // `WaveSum` in water.rs: a wave's height, then its phase as it grows
    // along world x and z and where it starts now. In the last places the
    // most all three reach, 1 where the whole picture is deep in this water
    // and no other, and the longest one's length.
    tall: vec4<f32>,
    by_x: vec4<f32>,
    by_z: vec4<f32>,
    phase: vec4<f32>,
    // Rows that take a world x and z to the columns and rows of the grid the
    // surface is drawn on, then how many there are, and the way back: world x
    // and z for one column more, and for one row more.
    column: vec4<f32>,
    row: vec4<f32>,
    corner: vec4<f32>,
};
struct View {
    // Camera to world.
    world: mat4x4<f32>,
    // Half the picture's width and height a metre away, and its middle.
    lens: vec4<f32>,
    // The projection's depth terms, the near plane and the time.
    depth: vec4<f32>,
    // The picture in pixels and this draw's offset in them.
    size: vec4<f32>,
    // The scene's fog as `ibl.fog_*` in surface.wgsl.
    fog_color_mode: vec4<f32>,
    fog_params: vec4<f32>,
    // The fog's most, how many waters, half the waterline in pixels, and
    // whether ambient occlusion is on.
    more: vec4<f32>,
    waters: array<Water, 8>,
};
const NO_WATER: i32 = -1;
// Waters one ray may pass through, one after the other.
const STRETCHES: i32 = 3;
const FAR: f32 = 1e6;
// How far along a ray the grid's own triangles matter; further on, the waves
// themselves are close enough.
const GRID_SEEN: f32 = 3.0;
const FLAT: f32 = 1e-6;

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var scene_color: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;
@group(0) @binding(3) var ao_texture: texture_2d<f32>;
@group(0) @binding(4) var depth_single: texture_depth_2d;
@group(0) @binding(5) var depth_many: texture_depth_multisampled_2d;

@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

// The waves the water shader draws, at a world x and z.
fn waves_at(water: Water, at: vec2<f32>) -> f32 {
    return dot(water.tall.xyz, sin(water.by_x.xyz * at.x + water.by_z.xyz * at.y + water.phase.xyz));
}

// The same where the surface is drawn, on flat triangles between the grid's
// corners as `grid` in water.rs cuts them: the height, and how it grows
// along world x and z.
fn drawn_at(water: Water, at: vec2<f32>) -> vec3<f32> {
    let cell = vec2<f32>(dot(water.column.xyz, vec3<f32>(at, 1.0)), dot(water.row.xyz, vec3<f32>(at, 1.0)));
    let first = clamp(floor(cell), vec2<f32>(0.0), vec2<f32>(water.column.w, water.row.w) - 1.0);
    let part = cell - first;
    let start = at - water.corner.xy * part.x - water.corner.zw * part.y;
    let near = waves_at(water, start);
    let far = waves_at(water, start + water.corner.xy + water.corner.zw);
    var growth: vec2<f32>;
    if part.x >= part.y {
        let side = waves_at(water, start + water.corner.xy);
        growth = vec2<f32>(side - near, far - side);
    } else {
        let side = waves_at(water, start + water.corner.zw);
        growth = vec2<f32>(far - side, side - near);
    }
    return vec3<f32>(near + dot(growth, part), growth.x * water.column.xy + growth.y * water.row.xy);
}

// How far a world point is above the surface at rest.
fn over_rest(water: Water, at: vec3<f32>) -> f32 {
    return at.y - water.rest.x - dot(water.rest.yz, at.xz);
}

fn over_waves(water: Water, at: vec3<f32>) -> f32 {
    return over_rest(water, at) - waves_at(water, at.xz);
}

// How far the point `along` the ray is above the surface.
fn over_surface(water: Water, start: vec3<f32>, ray: vec3<f32>, along: f32) -> f32 {
    let at = start + ray * along;
    if along < GRID_SEEN {
        return over_rest(water, at) - drawn_at(water, at.xz).x;
    }
    return over_waves(water, at);
}

// Inside the Size and above the Depth; the waves are not asked.
fn in_box(water: Water, at: vec3<f32>) -> bool {
    let point = vec4<f32>(at, 1.0);
    return abs(dot(water.across, point)) <= 1.0
        && abs(dot(water.along, point)) <= 1.0
        && dot(water.down, point) >= -1.0;
}

// How far along `ray` the water's sides or bottom are.
fn box_exit(water: Water, start: vec3<f32>, ray: vec3<f32>) -> f32 {
    let from_ = vec4<f32>(start, 1.0);
    let way = vec4<f32>(ray, 0.0);
    var end = FAR;
    let across = vec2<f32>(dot(water.across, from_), dot(water.across, way));
    if abs(across.y) > 1e-9 {
        end = min(end, (sign(across.y) - across.x) / across.y);
    }
    let along = vec2<f32>(dot(water.along, from_), dot(water.along, way));
    if abs(along.y) > 1e-9 {
        end = min(end, (sign(along.y) - along.x) / along.y);
    }
    let down = vec2<f32>(dot(water.down, from_), dot(water.down, way));
    if down.y < -1e-9 {
        end = min(end, (-1.0 - down.x) / down.y);
    }
    return max(end, 0.0);
}

// How far along `ray` a point under the waves leaves the water. The waves
// stay within their height of the surface at rest, so only the stretch
// between those two planes is searched, with steps the steepest wave cannot
// cross and that grow with distance.
//
// Nothing is looked for past `reach`, where the scene is, or where the water
// has faded it away.
fn water_exit(water: Water, start: vec3<f32>, ray: vec3<f32>, reach: f32) -> f32 {
    let limit = min(box_exit(water, start, ray), reach);
    let tall = water.tall.w;
    let begin = over_rest(water, start);
    let climb = ray.y - dot(water.rest.yz, ray.xz);
    var near = 0.0;
    var far = limit;
    var open = limit;
    if climb > FLAT {
        near = max((-tall - begin) / climb, 0.0);
        far = min(limit, max((tall - begin) / climb, 0.0));
        open = far;
    } else if climb < -FLAT {
        far = min(limit, max((-tall - begin) / climb, 0.0));
    }
    let faded = 5.0 / water.rest.w;
    if near >= far || near > faded {
        return open;
    }
    let shortest = max(0.37 * water.phase.w, 0.001);
    let steepest = dot(water.tall.xyz, sqrt(water.by_x.xyz * water.by_x.xyz + water.by_z.xyz * water.by_z.xyz));
    let rate = max(climb + steepest * length(ray.xz), 1e-4);
    var at = near;
    var over = over_surface(water, start, ray, at);
    if over >= 0.0 {
        return at;
    }
    for (var step = 0; step < 24; step++) {
        let next = min(at + max(-over / rate, 0.1 * shortest + 0.08 * at), far);
        let over_next = over_surface(water, start, ray, next);
        if over_next >= 0.0 {
            var inside = at;
            var outside = next;
            for (var half = 0; half < 5; half++) {
                let middle = 0.5 * (inside + outside);
                if over_surface(water, start, ray, middle) < 0.0 {
                    inside = middle;
                } else {
                    outside = middle;
                }
            }
            return 0.5 * (inside + outside);
        }
        at = next;
        over = over_next;
        if at >= min(far, faded) {
            break;
        }
    }
    return open;
}

// The share of the light the scene's fog takes over `dist` metres along a
// ray that rises by `rise`, as `apply_fog` in surface.wgsl.
fn fog_share(dist: f32, rise: f32) -> f32 {
    let mode = view.fog_color_mode.w;
    if mode < 0.5 {
        return 0.0;
    }
    let fog = view.fog_params;
    var share = 0.0;
    if mode < 1.5 {
        share = clamp((dist - fog.x) / max(fog.y - fog.x, 1e-4), 0.0, 1.0);
    } else {
        var scale = 1.0;
        if fog.z > 1e-5 {
            let a = clamp(fog.z * (view.world[3].y - fog.w), -40.0, 40.0);
            let b = fog.z * rise;
            if abs(b) < 1e-4 {
                scale = exp(-a);
            } else {
                scale = exp(-a) * (1.0 - exp(-clamp(b, -40.0, 40.0))) / b;
            }
        }
        let optical = max(fog.x * dist * max(scale, 0.0), 0.0);
        if mode < 2.5 {
            share = 1.0 - exp(-optical);
        } else {
            share = 1.0 - exp(-optical * optical);
        }
    }
    return clamp(share, 0.0, clamp(view.more.x, 0.0, 1.0));
}

// The direction through a pixel, one metre along the camera's forward.
fn ray_through(pixel: vec2<f32>) -> vec3<f32> {
    let clip = (pixel - view.size.zw) / view.size.xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    let seen = vec3<f32>((clip + view.lens.zw) * view.lens.xy, -1.0);
    return (view.world * vec4<f32>(seen, 0.0)).xyz;
}

// A pixel's water where the near plane cuts it.
struct Lens {
    water: i32,
    // Pixels above the waterline; negative under water.
    over: f32,
    // The way on the screen away from the surface.
    deeper: vec2<f32>,
};

fn lens_at(pixel: vec2<f32>) -> Lens {
    if view.waters[0].by_x.w > 0.5 {
        return Lens(0, -view.size.y, vec2<f32>(0.0));
    }
    let near = view.depth.z;
    let at = view.world[3].xyz + ray_through(pixel) * near;
    let right = view.world[0].xyz * (2.0 * near * view.lens.x / view.size.x);
    let below = view.world[1].xyz * (-2.0 * near * view.lens.y / view.size.y);
    var best = Lens(NO_WATER, 1e9, vec2<f32>(0.0));
    var lowest = 1e9;
    for (var index = 0; index < i32(view.more.y); index++) {
        let water = view.waters[index];
        if !in_box(water, at) {
            continue;
        }
        let rest = over_rest(water, at);
        // Too deep for the line, or anything beside it, to be in the picture.
        if rest + water.tall.w < -0.5 * view.size.y * length(below) {
            if rest < lowest {
                lowest = rest;
                best = Lens(index, -view.size.y, vec2<f32>(0.0));
            }
            continue;
        }
        let waves = drawn_at(water, at.xz);
        let over = rest - waves.x;
        // The highest surface is the one the point is least above.
        if over >= lowest {
            continue;
        }
        let up = vec3<f32>(-water.rest.y - waves.y, 1.0, -water.rest.z - waves.z);
        let growth = vec2<f32>(dot(up, right), dot(up, below));
        let step = max(length(growth), 1e-12);
        if over / step < 3.0 * view.more.z {
            lowest = over;
            best = Lens(index, over / step, -growth / step);
        }
    }
    return best;
}

// How far past the near plane a depth is, along a ray `reach` long for each
// metre forward.
fn scene_at(depth: f32, reach: f32) -> f32 {
    let forward = view.depth.y / min(depth + view.depth.x, -1e-9);
    return select(min(max((forward - view.depth.z) * reach, 0.0), 0.99 * FAR), FAR, depth >= 1.0);
}

// What the water does to four depth samples along one ray, on average: the
// share of the scene's light that is left in `a`, and the light it adds in
// `rgb`. `scenes` is how far each sample is. The ray runs through up to
// `STRETCHES` waters. The scene's own fog over the same metres is taken back
// out, since the water is there instead.
fn seen_through(first: i32, start: vec3<f32>, ray: vec3<f32>, scenes: vec4<f32>, near: f32) -> vec4<f32> {
    let reach = max(max(scenes.x, scenes.y), max(scenes.z, scenes.w));
    var left = vec4<f32>(1.0);
    var light = vec3<f32>(0.0);
    var index = first;
    var done = 0.0;
    for (var stretch = 0; stretch < STRETCHES; stretch++) {
        let begun = done;
        done += water_exit(view.waters[index], start + ray * done, ray, reach - done);
        let metres = max(min(scenes, vec4<f32>(done)) - begun, vec4<f32>(0.0));
        let kept = exp(-view.waters[index].rest.w * metres);
        light += dot(left * (1.0 - kept), vec4<f32>(0.25)) * view.waters[index].color.rgb;
        left *= kept;
        if done >= reach || max(max(left.x, left.y), max(left.z, left.w)) < 0.005 {
            break;
        }
        // Another water may begin where this one ends.
        let beyond = start + ray * (done + 0.01);
        var next = NO_WATER;
        var lowest = 0.0;
        for (var other = 0; other < i32(view.more.y); other++) {
            if other == index || !in_box(view.waters[other], beyond) {
                continue;
            }
            let over = over_waves(view.waters[other], beyond);
            if over < lowest {
                lowest = over;
                next = other;
            }
        }
        if next == NO_WATER {
            break;
        }
        index = next;
    }
    if view.fog_color_mode.w < 0.5 {
        return vec4<f32>(light, dot(left, vec4<f32>(0.25)));
    }
    var share = vec4<f32>(0.0);
    var fogged = vec4<f32>(0.0);
    for (var sample = 0; sample < 4; sample++) {
        let sky = scenes[sample] >= FAR;
        let wet = min(done, scenes[sample]) + near;
        let fog = select(fog_share(wet, ray.y * wet), 0.0, sky);
        let kept = min(left[sample] / max(1.0 - fog, 1e-4), 1.0);
        share[sample] = kept;
        fogged[sample] = kept * fog;
    }
    let quarter = vec4<f32>(0.25);
    return vec4<f32>(light - dot(fogged, quarter) * view.fog_color_mode.rgb, dot(share, quarter));
}

struct Pixel {
    lens: Lens,
    // Where the scene is read, bent and wavering.
    from_: vec2<f32>,
};

fn pixel_at(pixel: vec2<f32>) -> Pixel {
    let lens = lens_at(pixel);
    if lens.water == NO_WATER {
        return Pixel(lens, pixel);
    }
    let size = view.size.xy;
    let distortion = view.waters[lens.water].color.w;
    let below = max(-lens.over, 0.0);
    // Never as far as the line or the picture's edge.
    let edge = min(min(pixel.x, size.x - pixel.x), min(pixel.y, size.y - pixel.y));
    let room = 0.4 * min(below, edge);
    let sway = min(distortion * 0.01 * size.y, room);
    let at = pixel / size.y;
    let time = view.depth.w;
    let waver = vec2<f32>(
        sin(at.y * 17.0 + time * 1.7) + 0.6 * sin(at.y * 31.0 - at.x * 7.0 - time * 2.3),
        sin(at.x * 13.0 - time * 1.4) + 0.6 * sin(at.x * 23.0 + at.y * 11.0 + time * 2.1),
    );
    // Next to the line the view is moved on, less and less away from it.
    let band = 0.03 * size.y;
    let bend = distortion * band * exp(-below / band);
    let read = pixel + waver * 0.6 * sway + lens.deeper * bend * f32(lens.over < 0.5);
    return Pixel(lens, clamp(read, vec2<f32>(0.5), size - 0.5));
}

fn is_dry(lens: Lens) -> bool {
    return lens.water == NO_WATER;
}

fn occlusion(pixel: vec2<f32>) -> f32 {
    if view.more.w < 0.5 {
        return 1.0;
    }
    return textureSampleLevel(ao_texture, smooth_sampler, pixel / view.size.xy, 0.0).r;
}

fn finish(pixel: vec2<f32>, at: Pixel, through: vec4<f32>) -> vec4<f32> {
    let here = textureLoad(scene_color, vec2<i32>(pixel), 0);
    let dry = here.rgb * occlusion(pixel);
    var scene = here.rgb;
    if any(at.from_ != pixel) {
        scene = textureSampleLevel(scene_color, smooth_sampler, at.from_ / view.size.xy, 0.0).rgb;
    }
    let wet = max(scene * occlusion(at.from_) * through.a + through.rgb, vec3<f32>(0.0));
    let cover = clamp(0.5 - at.lens.over, 0.0, 1.0);
    // The line itself: a thin dark edge on the surface's lower side.
    let half = view.more.z;
    let line = 1.0 - smoothstep(0.5 * half, 1.5 * half, abs(at.lens.over + half));
    return vec4<f32>(mix(dry, wet, cover) * (1.0 - 0.55 * line), here.a);
}

fn wet_pixel(pixel: vec2<f32>, at: Pixel, depths: vec4<f32>) -> vec4<f32> {
    let ray = ray_through(at.from_);
    let reach = length(ray);
    let scenes = vec4<f32>(
        scene_at(depths.x, reach),
        scene_at(depths.y, reach),
        scene_at(depths.z, reach),
        scene_at(depths.w, reach),
    );
    let near = view.depth.z;
    let start = view.world[3].xyz + ray * near;
    return finish(pixel, at, seen_through(at.lens.water, start, ray / reach, scenes, near * reach));
}

@fragment fn fs_single(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = position.xy;
    let at = pixel_at(pixel);
    if is_dry(at.lens) {
        if view.more.w < 0.5 {
            discard;
        }
        return finish(pixel, at, vec4<f32>(0.0));
    }
    return wet_pixel(pixel, at, vec4<f32>(textureLoad(depth_single, vec2<i32>(at.from_), 0)));
}

// Two and four samples a pixel.
@fragment fn fs_many(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = position.xy;
    let at = pixel_at(pixel);
    if is_dry(at.lens) {
        if view.more.w < 0.5 {
            discard;
        }
        return finish(pixel, at, vec4<f32>(0.0));
    }
    let from_ = vec2<i32>(at.from_);
    let last = i32(textureNumSamples(depth_many)) - 1;
    return wet_pixel(pixel, at, vec4<f32>(
        textureLoad(depth_many, from_, 0),
        textureLoad(depth_many, from_, 1),
        textureLoad(depth_many, from_, 2 & last),
        textureLoad(depth_many, from_, 3 & last),
    ));
}
