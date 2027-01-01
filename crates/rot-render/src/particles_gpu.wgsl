// Simulate on GPU: runs a system's fixed ticks over its particles, then
// writes each one as the billboard `particles.wgsl` draws. The rule is
// `rot_scene::particles::gpu_rule`, line by line. Change the two together.

struct Particle {
    position: vec3<f32>,
    // In 65,536ths of a second.
    age: u32,
    velocity: vec3<f32>,
    lifetime: f32,
    size: f32,
    rotation: f32,
    spin: f32,
    frame: u32,
};

struct Step {
    // The object's pose and its inverse, by row.
    pose: array<vec4<f32>, 3>,
    into: array<vec4<f32>, 3>,
    acceleration: vec3<f32>,
    dt: f32,
    // The share of speed kept, how far it carries, Drag, and the wind's push.
    damping: vec4<f32>,
    // Strength, frequency, and 1 when there is noise.
    noise: vec4<f32>,
    scroll: vec3<f32>,
    units: u32,
    // The scene's wind times its heading, then its heading.
    air: vec4<f32>,
    turns: f32,
    zones: u32,
    first_zone: u32,
    // The first particle born, counted from the first one held, which may
    // have been born after it, and how many are.
    first: i32,
    count: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

struct Run {
    seed: vec2<u32>,
    // Places in the buffers, and the place of the first particle held.
    capacity: u32,
    slot: u32,
    // The first held particle's number, and how many are held.
    number: u32,
    held: u32,
    steps: u32,
    // 1 to write what is drawn.
    present: u32,
    shape: vec4<f32>,
    // 0 cone, 1 sphere, 2 box.
    shape_kind: u32,
    // 1 in world space.
    world: u32,
    random_spin: u32,
    // 1 when particles turn or show a sheet, so their looks are written.
    looks: u32,
    lifetime: vec2<f32>,
    speed: vec2<f32>,
    size: vec2<f32>,
    rotation: vec2<f32>,
    spin: vec2<f32>,
    // Lifetime, loop or random; columns and rows; frames; frames a second.
    sheet_mode: u32,
    columns: u32,
    rows: u32,
    frames: u32,
    frame_rate: f32,
    colors: u32,
    sizes: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
    color: vec4<f32>,
    color_times: vec4<f32>,
    color_keys: array<vec4<f32>, 4>,
    // The simulation space's pose now, by row.
    pose: array<vec4<f32>, 3>,
    size_keys: array<vec4<f32>, 64>,
};

struct Instance {
    position_size: vec4<f32>,
    color: vec4<f32>,
};

struct Look {
    rotation: f32,
    cell: u32,
};

@group(0) @binding(0) var<uniform> run: Run;
@group(0) @binding(1) var<storage, read> steps: array<Step>;
// Eight rows a zone, as `PlacedZone::rows` lays them out.
@group(0) @binding(2) var<storage, read> zones: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> particles: array<Particle>;
@group(0) @binding(4) var<storage, read_write> instances: array<Instance>;
@group(0) @binding(5) var<storage, read_write> looks: array<Look>;

const TAU: f32 = 6.283185307179586;
const AGE_UNITS: f32 = 65536.0;
const AGE_SLACK: f32 = 2.0;
const FARTHEST: f32 = 1e30;
const GUST_LENGTH: f32 = 8.0;

fn ended(age: u32, lifetime: f32) -> bool {
    return !(f32(age) + AGE_SLACK < lifetime * AGE_UNITS);
}

fn pcg4d(seed: vec4<u32>) -> vec4<u32> {
    var v = seed * 1664525u + 1013904223u;
    v.x += v.y * v.w;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v.w += v.y * v.z;
    v ^= v >> vec4<u32>(16u);
    v.x += v.y * v.w;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v.w += v.y * v.z;
    return v;
}

fn random(number: u32, draw: u32) -> vec4<f32> {
    let bits = pcg4d(vec4<u32>(number, draw, run.seed.x, run.seed.y));
    return vec4<f32>(bits >> vec4<u32>(8u)) * (1.0 / 16777216.0);
}

fn between(range: vec2<f32>, amount: f32) -> f32 {
    return range.x + (range.y - range.x) * amount;
}

// The sine and cosine of whole turns. A card's own sine may be off by a
// two-thousandth, and each card's differs.
fn turn_sin_cos(value: f32) -> vec2<f32> {
    let turns = value - floor(value);
    let quarter = floor(turns * 4.0 + 0.5);
    let x = (turns - quarter * 0.25) * TAU;
    let x2 = x * x;
    let s = x * (1.0 + x2 * (-1.0 / 6.0 + x2 * (1.0 / 120.0 - x2 * (1.0 / 5040.0))));
    let c = 1.0 + x2 * (-0.5 + x2 * (1.0 / 24.0 + x2 * (-1.0 / 720.0 + x2 * (1.0 / 40320.0))));
    switch u32(quarter) & 3u {
        case 0u: { return vec2<f32>(s, c); }
        case 1u: { return vec2<f32>(c, -s); }
        case 2u: { return vec2<f32>(-s, -c); }
        default: { return vec2<f32>(-c, s); }
    }
}

fn place(rows: array<vec4<f32>, 3>, point: vec4<f32>) -> vec3<f32> {
    return vec3<f32>(dot(rows[0], point), dot(rows[1], point), dot(rows[2], point));
}

fn is_inside(position: vec3<f32>) -> bool {
    return all(abs(position) <= vec3<f32>(FARTHEST));
}

fn born(number: u32, step: u32) -> Particle {
    let a = random(number, 0u);
    let b = random(number, 1u);
    let c = random(number, 2u);
    var position = vec3<f32>(0.0);
    var direction = vec3<f32>(0.0, 0.0, 1.0);
    if run.shape_kind == 0u {
        let around = turn_sin_cos(a.x);
        let radial = max(a.y, a.z);
        let out = turn_sin_cos(run.shape.x / 360.0 * radial);
        position = vec3<f32>(around.y, around.x, 0.0) * (radial * run.shape.y);
        direction = vec3<f32>(around.y * out.x, around.x * out.x, out.y);
    } else if run.shape_kind == 1u {
        let around = turn_sin_cos(a.x);
        let z = a.y * 2.0 - 1.0;
        let radial = sqrt(max(1.0 - z * z, 0.0));
        direction = vec3<f32>(around.y * radial, around.x * radial, z);
        position = direction * (run.shape.x * max(max(a.z, a.w), b.x));
    } else {
        position = (a.xyz - vec3<f32>(0.5)) * run.shape.xyz;
    }
    if run.world == 1u {
        let pose = steps[step].pose;
        position = place(pose, vec4<f32>(position, 1.0));
        let turned = place(pose, vec4<f32>(direction, 0.0));
        let length_squared = dot(turned, turned);
        if length_squared > 1e-30 {
            direction = turned / sqrt(length_squared);
        } else {
            direction = vec3<f32>(0.0);
        }
    }
    var spin = between(run.spin, c.z);
    if run.random_spin == 1u && c.w < 0.5 {
        spin = -spin;
    }
    var lifetime = between(run.lifetime, b.z);
    if !is_inside(position) {
        lifetime = 0.0;
    }
    return Particle(
        position,
        0u,
        direction * between(run.speed, b.y),
        lifetime,
        between(run.size, b.w),
        between(run.rotation, c.y),
        spin,
        min(u32(c.x * f32(run.frames)), run.frames - 1u),
    );
}

// The swirling field of `particles/noise.rs`: the curl of three smooth
// potentials on one lattice.
fn corner(cell: vec3<i32>) -> vec3<f32> {
    let at = vec3<u32>(cell);
    var hash = (at.x * 0x8da6b343u) ^ (at.y * 0xd8163841u) ^ (at.z * 0xcb1ab31fu);
    hash ^= hash >> 16u;
    hash *= 0x7feb352du;
    hash ^= hash >> 15u;
    hash *= 0x846ca68bu;
    hash ^= hash >> 16u;
    let bits = vec3<u32>(hash, hash * 0x9e3779b1u, hash * 0x85ebca6bu) >> vec3<u32>(8u);
    return vec3<f32>(bits) * (2.0 / 16777216.0) - vec3<f32>(1.0);
}

fn curl(point: vec3<f32>) -> vec3<f32> {
    let cell = floor(point);
    let w = point - cell;
    let u = w * w * (vec3<f32>(3.0) - w * 2.0);
    let du = w * (vec3<f32>(1.0) - w) * 6.0;
    let at = vec3<i32>(cell);
    let a = corner(at);
    let b = corner(at + vec3<i32>(1, 0, 0));
    let c = corner(at + vec3<i32>(0, 1, 0));
    let d = corner(at + vec3<i32>(1, 1, 0));
    let e = corner(at + vec3<i32>(0, 0, 1));
    let f = corner(at + vec3<i32>(1, 0, 1));
    let g = corner(at + vec3<i32>(0, 1, 1));
    let h = corner(at + vec3<i32>(1, 1, 1));
    let k1 = b - a;
    let k2 = c - a;
    let k3 = e - a;
    let k4 = a - b - c + d;
    let k5 = a - c - e + g;
    let k6 = a - b - e + f;
    let k7 = -a + b + c - d + e - f - g + h;
    let gx = (k1 + k4 * u.y + k6 * u.z + k7 * (u.y * u.z)) * du.x;
    let gy = (k2 + k5 * u.z + k4 * u.x + k7 * (u.z * u.x)) * du.y;
    let gz = (k3 + k6 * u.x + k5 * u.y + k7 * (u.x * u.y)) * du.z;
    return vec3<f32>(gy.z - gz.y, gz.x - gx.z, gx.y - gy.x);
}

fn sway(turns: f32) -> f32 {
    return (1.0 + turn_sin_cos(turns).x) * 0.5;
}

// `WindField::at`: the scene's Wind and the Wind Zones at a point.
fn wind(step: u32, point: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var zone = 0u; zone < steps[step].zones; zone++) {
        let row = (steps[step].first_zone + zone) * 8u;
        let x = zones[row];
        let y = zones[row + 1u];
        let z = zones[row + 2u];
        let centre = zones[row + 3u];
        let heading = zones[row + 4u];
        let offset = point - centre.xyz;
        let at = vec3<f32>(dot(x.xyz, offset), dot(y.xyz, offset), dot(z.xyz, offset));
        let far = abs(at);
        let edge = select(max(max(far.x, far.y), far.z), length(at), x.w > 0.5);
        if !(edge <= 1.0) {
            continue;
        }
        var direction = heading.xyz;
        var along = dot(heading.xyz, offset);
        if y.w > 0.5 {
            along = length(offset);
            if along < 1e-6 {
                continue;
            }
            direction = offset / along;
        }
        let gust = 1.0 - heading.w * sway(zones[row + 5u].x - along / GUST_LENGTH);
        sum += direction * (centre.w * (1.0 - z.w * edge) * gust);
    }
    let air = steps[step].air;
    if any(air.xy != vec2<f32>(0.0)) {
        let along = point.x * air.z + point.z * air.w;
        let amount = sway(steps[step].turns - along / GUST_LENGTH);
        sum += vec3<f32>(air.x * amount, 0.0, air.y * amount);
    }
    return sum;
}

fn stepped(particle: Particle, step: u32) -> Particle {
    if ended(particle.age, particle.lifetime) {
        return particle;
    }
    var next = particle;
    next.age = particle.age + steps[step].units;
    // An age never wraps back to young.
    if next.age < particle.age {
        next.age = 0xffffffffu;
    }
    if ended(next.age, next.lifetime) {
        return next;
    }
    let start = particle.position;
    let dt = steps[step].dt;
    let damping = steps[step].damping;
    var acceleration = steps[step].acceleration;
    if damping.w > 0.0 {
        if run.world == 1u {
            acceleration += wind(step, start) * damping.w;
        } else {
            let at = place(steps[step].pose, vec4<f32>(start, 1.0));
            let push = wind(step, at) * damping.w;
            acceleration += place(steps[step].into, vec4<f32>(push, 0.0));
        }
    }
    if damping.z > 0.0 {
        let terminal = acceleration / damping.z;
        let excess = particle.velocity - terminal;
        next.position += excess * damping.y + terminal * dt;
        next.velocity = excess * damping.x + terminal;
    } else {
        next.velocity += acceleration * dt;
        next.position += next.velocity * dt;
    }
    let noise = steps[step].noise;
    if noise.z > 0.5 {
        next.position += curl(start * noise.y - steps[step].scroll) * noise.x * dt;
    }
    if !is_inside(next.position) {
        next.lifetime = 0.0;
    }
    return next;
}

fn size_at(progress: f32) -> f32 {
    var next = 0u;
    while next < run.sizes && run.size_keys[next].x <= progress {
        next++;
    }
    if next == 0u {
        return run.size_keys[0].y;
    }
    let start = run.size_keys[next - 1u];
    if next == run.sizes {
        return start.y;
    }
    let stop = run.size_keys[next];
    var t = clamp((progress - start.x) / (stop.x - start.x), 0.0, 1.0);
    switch u32(start.z) {
        case 1u: { t = t * t; }
        case 2u: { t = t * (2.0 - t); }
        case 3u: { t = t * t * (3.0 - 2.0 * t); }
        case 4u: { t = 0.0; }
        default: {}
    }
    return start.y + (stop.y - start.y) * t;
}

fn color_at(progress: f32) -> vec4<f32> {
    var next = 0u;
    while next < run.colors && run.color_times[next] <= progress {
        next++;
    }
    if next == 0u {
        return run.color * run.color_keys[0];
    }
    let start = run.color_keys[next - 1u];
    if next == run.colors {
        return run.color * start;
    }
    let t = (progress - run.color_times[next - 1u])
        / (run.color_times[next] - run.color_times[next - 1u]);
    return run.color * (start + (run.color_keys[next] - start) * t);
}

fn show(particle: Particle, slot: u32) {
    let position = place(run.pose, vec4<f32>(particle.position, 1.0));
    if ended(particle.age, particle.lifetime) || !is_inside(position) {
        // Without a size its two triangles cover nothing.
        instances[slot] = Instance(vec4<f32>(0.0), vec4<f32>(0.0));
        if run.looks == 1u {
            looks[slot] = Look(0.0, 0u);
        }
        return;
    }
    let seconds = f32(particle.age) / AGE_UNITS;
    let progress = seconds / particle.lifetime;
    instances[slot] = Instance(
        vec4<f32>(position, particle.size * size_at(progress)),
        color_at(progress),
    );
    if run.looks == 0u {
        return;
    }
    var turned = particle.rotation + particle.spin * seconds;
    turned = turned - 360.0 * floor(turned / 360.0);
    var frame = particle.frame;
    if run.sheet_mode == 0u {
        frame = u32(progress * f32(run.frames));
    } else if run.sheet_mode == 1u {
        frame = u32(seconds * run.frame_rate) % run.frames;
    }
    frame = min(frame, run.frames - 1u);
    let cell = frame | ((run.columns - 1u) << 16u) | ((run.rows - 1u) << 24u);
    looks[slot] = Look(turned * (TAU / 360.0), cell);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if index >= run.held {
        return;
    }
    let slot = (run.slot + index) % run.capacity;
    var particle = particles[slot];
    for (var step = 0u; step < run.steps; step++) {
        let first = steps[step].first;
        if i32(index) < first {
            particle = stepped(particle, step);
        } else if i32(index) < first + i32(steps[step].count) {
            particle = born(run.number + index, step);
        }
    }
    if run.steps > 0u {
        particles[slot] = particle;
    }
    if run.present == 1u {
        show(particle, slot);
    }
}
