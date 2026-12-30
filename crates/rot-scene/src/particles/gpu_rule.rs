//! How a Simulate on GPU particle is born, moves and looks, worked out on the
//! CPU: the reference `particles_gpu.wgsl` in rot-render is compared with.
//! Games never run this. Change the two together.
//!
//! A particle's random values come from its system's seed and its own number
//! through whole-number arithmetic, so they are the same on every graphics
//! card. Everything after is `f32` add, multiply, divide and square root, with
//! sines from [`turn_sin_cos`] rather than a card's own.
use super::{
    gpu_run::{ended, DrawGpuSystem, GpuStep, AGE_UNITS},
    DrawLook, DrawParticle, ParticleShape, ParticleSystem, SheetMode, SimulationSpace,
};
use crate::{wind_zone::PUSH, CurveEase};
use glam::{Mat4, Vec3};

/// A particle farther out than this, or not at a number at all, ends.
pub const FARTHEST: f32 = 1e30;

/// One particle as the graphics card keeps it: 48 bytes, in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct GpuParticle {
    pub position: Vec3,
    /// In [`AGE_UNITS`].
    pub age: u32,
    pub velocity: Vec3,
    pub lifetime: f32,
    pub size: f32,
    /// Degrees at birth, and degrees a second after it.
    pub rotation: f32,
    pub spin: f32,
    /// The sheet frame held in Random mode.
    pub frame: u32,
}

/// Four random whole numbers from four (Jarzynski and Olano's PCG4D).
pub fn pcg4d(value: [u32; 4]) -> [u32; 4] {
    let mix = |[x, y, z, w]: [u32; 4]| {
        let x = x.wrapping_add(y.wrapping_mul(w));
        let y = y.wrapping_add(z.wrapping_mul(x));
        let z = z.wrapping_add(x.wrapping_mul(y));
        let w = w.wrapping_add(y.wrapping_mul(z));
        [x, y, z, w]
    };
    let value = mix(value.map(|v| v.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)));
    mix(value.map(|v| v ^ (v >> 16)))
}

/// Four random values from 0 up to 1 for a particle. Each `draw` is another
/// four.
fn random(seed: u64, number: u32, draw: u32) -> [f32; 4] {
    pcg4d([number, draw, seed as u32, (seed >> 32) as u32])
        .map(|bits| (bits >> 8) as f32 * (1.0 / 16_777_216.0))
}

fn between([min, max]: [f32; 2], amount: f32) -> f32 {
    min + (max - min) * amount
}

/// The sine and cosine of a number of whole turns, within 1e-6.
pub fn turn_sin_cos(turns: f32) -> (f32, f32) {
    let turns = turns - turns.floor();
    let quarter = (turns * 4.0 + 0.5).floor();
    let x = (turns - quarter * 0.25) * std::f32::consts::TAU;
    let x2 = x * x;
    let sin = x * (1.0 + x2 * (-1.0 / 6.0 + x2 * (1.0 / 120.0 - x2 * (1.0 / 5_040.0))));
    let cos = 1.0 + x2 * (-0.5 + x2 * (1.0 / 24.0 + x2 * (-1.0 / 720.0 + x2 * (1.0 / 40_320.0))));
    match quarter as u32 & 3 {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    }
}

/// Where in its shape a particle is born and which way it sets off.
fn shape(shape: ParticleShape, a: [f32; 4], b: [f32; 4]) -> (Vec3, Vec3) {
    match shape {
        ParticleShape::Cone {
            angle_degrees,
            radius,
        } => {
            let (y, x) = turn_sin_cos(a[0]);
            // The larger of two is spread evenly over a disk.
            let radial = a[1].max(a[2]);
            let (sin, cos) = turn_sin_cos(angle_degrees / 360.0 * radial);
            (
                Vec3::new(x, y, 0.0) * (radial * radius),
                Vec3::new(x * sin, y * sin, cos),
            )
        }
        ParticleShape::Sphere { radius } => {
            let (sin, cos) = turn_sin_cos(a[0]);
            let z = a[1] * 2.0 - 1.0;
            let radial = (1.0 - z * z).max(0.0).sqrt();
            let direction = Vec3::new(cos * radial, sin * radial, z);
            // The largest of three is spread evenly through a ball.
            (direction * (radius * a[2].max(a[3]).max(b[0])), direction)
        }
        ParticleShape::Box { size } => (
            Vec3::new(a[0] - 0.5, a[1] - 0.5, a[2] - 0.5) * Vec3::from_array(size),
            Vec3::Z,
        ),
    }
}

/// A particle as its system's `number`th is born at a pose.
pub fn born(settings: &ParticleSystem, seed: u64, number: u64, pose: &Mat4) -> GpuParticle {
    let number = number as u32;
    let [a, b, c] = [0, 1, 2].map(|draw| random(seed, number, draw));
    let (mut position, mut direction) = shape(settings.shape, a, b);
    if settings.simulation_space == SimulationSpace::World {
        position = pose.transform_point3(position);
        let turned = pose.transform_vector3(direction);
        let length = turned.dot(turned);
        direction = if length > 1e-30 {
            turned / length.sqrt()
        } else {
            Vec3::ZERO
        };
    }
    let mut spin = between(settings.spin, c[2]);
    if settings.random_spin_direction && c[3] < 0.5 {
        spin = -spin;
    }
    let frames = settings.sheet_frames();
    inside(GpuParticle {
        position,
        age: 0,
        velocity: direction * between(settings.start_speed, b[1]),
        lifetime: between(settings.start_lifetime, b[2]),
        size: between(settings.start_size, b[3]),
        rotation: between(settings.start_rotation, c[1]),
        spin,
        frame: ((c[0] * frames as f32) as u32).min(frames - 1),
    })
}

/// Ends a particle that is nowhere.
fn inside(mut particle: GpuParticle) -> GpuParticle {
    let farthest = particle.position.abs().max_element();
    // Not a number is not inside.
    let inside = particle.position.is_finite() && farthest <= FARTHEST;
    if !inside {
        particle.lifetime = 0.0;
    }
    particle
}

/// How much of its speed a particle keeps over a tick, and how far that speed
/// carries it. The CPU works this out for the shader.
pub fn damping(drag: f32, dt: f32) -> (f32, f32) {
    if drag > 0.0 {
        let decay = (-drag * dt).exp();
        (decay, (1.0 - decay) / drag)
    } else {
        (1.0, dt)
    }
}

/// A particle after one more tick. One that has ended stays as it was.
pub fn stepped(particle: GpuParticle, step: &GpuStep) -> GpuParticle {
    if ended(particle.age, particle.lifetime) {
        return particle;
    }
    let mut next = particle;
    next.age = particle.age.saturating_add(step.units);
    if ended(next.age, next.lifetime) {
        return next;
    }
    let settings = &step.settings;
    let from = particle.position;
    let mut acceleration = step.acceleration;
    if let Some(air) = step.air.as_ref().filter(|_| settings.wind > 0.0) {
        let local = settings.simulation_space == SimulationSpace::Local;
        let at = if local {
            step.pose.transform_point3(from)
        } else {
            from
        };
        let push = Vec3::from_array(air.at(at.to_array())) * (settings.wind * PUSH);
        acceleration += if local {
            step.pose.inverse().transform_vector3(push)
        } else {
            push
        };
    }
    if settings.drag > 0.0 {
        let (decay, reach) = damping(settings.drag, step.dt);
        let terminal = acceleration / settings.drag;
        let excess = particle.velocity - terminal;
        next.position += excess * reach + terminal * step.dt;
        next.velocity = excess * decay + terminal;
    } else {
        next.velocity += acceleration * step.dt;
        next.position += next.velocity * step.dt;
    }
    if let Some(noise) = &step.noise {
        next.position += noise.drift(from) * step.dt;
    }
    inside(next)
}

/// The particle with this number after the steps kept, or None if it was not
/// born in one of them.
pub fn particle(system: &DrawGpuSystem, number: u64) -> Option<GpuParticle> {
    let mut particle = None;
    for step in system.steps.iter(system.steps.range()) {
        if let Some(live) = particle {
            particle = Some(stepped(live, step));
        } else if (step.first..step.first + u64::from(step.count)).contains(&number) {
            particle = Some(born(&step.settings, system.seed, number, &step.pose));
        }
    }
    particle
}

/// Every particle a system holds, in the order they were born.
pub fn particles(system: &DrawGpuSystem) -> Vec<GpuParticle> {
    (system.first_known()..system.head)
        .map(|number| particle(system, number).expect("a step holds each birth"))
        .collect()
}

/// The multiplier on a particle's start size at `progress` through its life.
pub fn size_at(settings: &ParticleSystem, progress: f32) -> f32 {
    let keys = size_keys(settings);
    let next = keys.partition_point(|key| key[0] <= progress);
    if next == 0 {
        return keys[0][1];
    }
    let from = keys[next - 1];
    let Some(to) = keys.get(next) else {
        return from[1];
    };
    let t = ((progress - from[0]) / (to[0] - from[0])).clamp(0.0, 1.0);
    let t = match from[2] as u32 {
        1 => t * t,
        2 => t * (2.0 - t),
        3 => t * t * (3.0 - 2.0 * t),
        4 => 0.0,
        _ => t,
    };
    from[1] + (to[1] - from[1]) * t
}

/// Size over Lifetime or the Size Curve as the shader reads either: each
/// key's time, value and ease.
pub fn size_keys(settings: &ParticleSystem) -> Vec<[f32; 3]> {
    match &settings.size_curve {
        Some(curve) => curve
            .keys
            .iter()
            .map(|key| {
                let ease = match key.ease {
                    CurveEase::Linear => 0.0,
                    CurveEase::EaseIn => 1.0,
                    CurveEase::EaseOut => 2.0,
                    CurveEase::Smooth => 3.0,
                    CurveEase::Step => 4.0,
                };
                [key.time as f32, key.value as f32, ease]
            })
            .collect(),
        None => {
            let [start, end] = settings.size_over_lifetime;
            vec![[0.0, start, 0.0], [1.0, end, 0.0]]
        }
    }
}

/// Start Color times Color over Lifetime at `progress`.
pub fn color_at(settings: &ParticleSystem, progress: f32) -> [f32; 4] {
    let keys = &settings.color_over_lifetime;
    let next = keys.partition_point(|key| key.time <= progress);
    let color = if next == 0 {
        keys[0].color
    } else if next == keys.len() {
        keys[next - 1].color
    } else {
        let (from, to) = (keys[next - 1], keys[next]);
        let t = (progress - from.time) / (to.time - from.time);
        std::array::from_fn(|i| from.color[i] + (to.color[i] - from.color[i]) * t)
    };
    std::array::from_fn(|i| settings.start_color[i] * color[i])
}

/// How a particle draws at the system's pose. One that has ended has no size.
pub fn drawn(
    particle: &GpuParticle,
    settings: &ParticleSystem,
    pose: &Mat4,
) -> (DrawParticle, DrawLook) {
    let position = pose.transform_point3(particle.position);
    let shown = position.is_finite() && position.abs().max_element() <= FARTHEST;
    if ended(particle.age, particle.lifetime) || !shown {
        let nothing = DrawParticle {
            position: [0.0; 3],
            size: 0.0,
            color: [0.0; 4],
        };
        return (nothing, DrawLook::default());
    }
    let seconds = particle.age as f32 / AGE_UNITS;
    let progress = seconds / particle.lifetime;
    let turned = particle.rotation + particle.spin * seconds;
    let turned = turned - 360.0 * (turned / 360.0).floor();
    let frames = settings.sheet_frames();
    let frame = match settings.sheet_mode {
        SheetMode::Lifetime => ((progress * frames as f32) as u32).min(frames - 1),
        SheetMode::Loop => (seconds * settings.sheet_frame_rate) as u32 % frames,
        SheetMode::Random => particle.frame.min(frames - 1),
    };
    (
        DrawParticle {
            position: position.to_array(),
            size: particle.size * size_at(settings, progress),
            color: color_at(settings, progress),
        },
        DrawLook {
            rotation: turned * (std::f32::consts::PI / 180.0),
            cell: DrawLook::cell(frame, settings.sheet_columns, settings.sheet_rows),
        },
    )
}

#[cfg(test)]
#[path = "gpu_rule_tests.rs"]
mod tests;
