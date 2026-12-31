use super::*;
use crate::particles::{
    gpu_run::{GpuSystem, Moment, MAX_STEPS},
    noise::NoiseField,
    ParticleNoise,
};

const TICK: f64 = 1.0 / 60.0;

fn moment(dt: f64) -> Moment<'static> {
    Moment {
        dt,
        pose: Mat4::IDENTITY,
        acceleration: Vec3::new(0.0, -9.81, 0.0),
        noise: None,
        air: None,
    }
}

fn frame(system: &GpuSystem) -> DrawGpuSystem {
    system
        .frame(None, None, Mat4::IDENTITY)
        .expect("a particle")
}

fn live(particles: &[GpuParticle]) -> usize {
    (particles.iter())
        .filter(|particle| !ended(particle.age, particle.lifetime))
        .count()
}

#[test]
fn random_values_fill_their_range_evenly_and_repeat() {
    let mut sum = [0.0_f64; 4];
    for number in 0..10_000 {
        let values = random(7, number, 0);
        assert_eq!(values, random(7, number, 0));
        for (sum, value) in sum.iter_mut().zip(values) {
            assert!((0.0..1.0).contains(&value));
            *sum += f64::from(value);
        }
    }
    for sum in sum {
        assert!((sum / 10_000.0 - 0.5).abs() < 0.015, "{sum}");
    }
    assert_ne!(random(7, 1, 0), random(8, 1, 0));
    assert_ne!(random(7, 1, 0), random(7 | 1 << 40, 1, 0));
    assert_ne!(random(7, 1, 0), random(7, 1, 1));
}

#[test]
fn turn_sin_cos_is_within_a_millionth() {
    for step in -4_000..4_000 {
        let turns = step as f32 / 1_000.0;
        let (sin, cos) = turn_sin_cos(turns);
        let angle = f64::from(turns) * std::f64::consts::TAU;
        assert!((f64::from(sin) - angle.sin()).abs() < 1.5e-6, "{turns}");
        assert!((f64::from(cos) - angle.cos()).abs() < 1.5e-6, "{turns}");
    }
}

/// A uniform disk's points lie 2/3 of its radius out on average, and a
/// uniform ball's 3/4.
#[test]
fn shapes_are_filled_evenly() {
    let mean = |shape| {
        let settings = ParticleSystem {
            shape,
            ..ParticleSystem::default()
        };
        let far = (0..20_000).map(|number| {
            let particle = born(&settings, 3, number, &Mat4::IDENTITY);
            f64::from(particle.position.length())
        });
        far.sum::<f64>() / 20_000.0
    };
    let cone = mean(ParticleShape::Cone {
        angle_degrees: 30.0,
        radius: 1.0,
    });
    assert!((cone - 2.0 / 3.0).abs() < 0.01, "{cone}");
    let ball = mean(ParticleShape::Sphere { radius: 1.0 });
    assert!((ball - 0.75).abs() < 0.01, "{ball}");
    let line = mean(ParticleShape::Box {
        size: [0.0, 2.0, 0.0],
    });
    assert!((line - 0.5).abs() < 0.01, "{line}");
}

#[test]
fn birth_values_stay_in_the_authored_ranges() {
    let settings = ParticleSystem {
        start_lifetime: [1.0, 2.0],
        start_speed: [3.0, 4.0],
        start_size: [0.5, 0.75],
        start_rotation: [10.0, 20.0],
        spin: [30.0, 60.0],
        random_spin_direction: true,
        sheet_columns: 4,
        sheet_rows: 2,
        ..ParticleSystem::default()
    };
    let mut backwards = 0;
    let mut frames = [false; 8];
    for number in 0..2_000 {
        let particle = born(&settings, 11, number, &Mat4::IDENTITY);
        assert!((1.0..=2.0).contains(&particle.lifetime));
        assert!((2.999..=4.001).contains(&particle.velocity.length()));
        assert!((0.5..=0.75).contains(&particle.size));
        assert!((10.0..=20.0).contains(&particle.rotation));
        assert!((30.0..=60.0).contains(&particle.spin.abs()));
        backwards += usize::from(particle.spin < 0.0);
        frames[particle.frame as usize] = true;
    }
    assert!((900..1_100).contains(&backwards), "{backwards}");
    assert_eq!(frames, [true; 8]);
}

/// The count the game sees never leaves out a particle the rule keeps, and
/// is exact when every particle lives as long.
#[test]
fn the_count_is_known_without_the_particles() {
    for (lifetime, exact) in [([0.75, 0.75], true), ([0.25, 0.75], false)] {
        let settings = ParticleSystem {
            start_lifetime: lifetime,
            max_particles: 1_000,
            ..ParticleSystem::default()
        };
        let mut system = GpuSystem::new(5, &settings);
        for tick in 0..240 {
            system.begin();
            system.step(moment(TICK));
            system.emit(if tick % 7 == 0 { 9 } else { 2 }, Mat4::IDENTITY);
            let drawn = frame(&system);
            let particles = particles(&drawn);
            assert_eq!(particles.len(), system.held() as usize);
            let live = live(&particles);
            if exact {
                assert_eq!(live, particles.len(), "tick {tick}");
            } else {
                assert!(live <= particles.len());
            }
            // The number before the first one held has ended.
            if drawn.tail > 0 {
                let before = particle(&drawn, drawn.tail - 1);
                assert!(before.is_none_or(|last| ended(last.age, last.lifetime)));
            }
        }
        // The step its lifetime falls in ends it: 45 ticks of births.
        assert!(system.steps_kept() <= 46 + 32, "{}", system.steps_kept());
    }
}

#[test]
fn max_particles_holds_births_back() {
    let settings = ParticleSystem {
        start_lifetime: [1.0, 1.0],
        max_particles: 10,
        ..ParticleSystem::default()
    };
    let mut system = GpuSystem::new(5, &settings);
    system.begin();
    assert_eq!(system.emit(7, Mat4::IDENTITY), 7);
    assert_eq!(system.emit(7, Mat4::IDENTITY), 3);
    assert_eq!(system.emit(7, Mat4::IDENTITY), 0);
    for _ in 0..59 {
        system.begin();
        system.step(moment(TICK));
    }
    assert_eq!(system.held(), 10);
    system.begin();
    system.step(moment(TICK));
    assert_eq!(system.held(), 0, "all lived one second");
    assert!(system.frame(None, None, Mat4::IDENTITY).is_none());
    assert_eq!(system.emit(3, Mat4::IDENTITY), 3);
}

#[test]
fn ages_follow_the_clock_at_any_tick() {
    let settings = ParticleSystem {
        start_lifetime: [100.0, 100.0],
        ..ParticleSystem::default()
    };
    for rate in [30.0, 60.0, 144.0, 59.94] {
        let mut system = GpuSystem::new(5, &settings);
        system.begin();
        system.emit(1, Mat4::IDENTITY);
        let ticks = (rate * 10.0) as u32;
        for _ in 0..ticks {
            system.begin();
            system.step(moment(1.0 / rate));
        }
        let age = particles(&frame(&system))[0].age;
        let clock = f64::from(ticks) / rate * f64::from(AGE_UNITS);
        assert!((f64::from(age) - clock).abs() <= 1.0, "{rate}: {age}");
    }
}

#[test]
fn clear_goes_on_with_new_particles_and_restart_repeats_the_first() {
    let settings = ParticleSystem::default();
    let mut system = GpuSystem::new(5, &settings);
    let first = |system: &mut GpuSystem| {
        system.begin();
        system.emit(4, Mat4::IDENTITY);
        particles(&frame(system))
    };
    let begun = first(&mut system);
    system.clear();
    assert_eq!(system.held(), 0);
    assert_ne!(first(&mut system), begun);
    system.restart();
    assert_eq!(first(&mut system), begun);
}

/// A frame a renderer still holds does not change under it, and the log
/// never grows past its limit.
#[test]
fn a_long_log_forgets_whole_blocks_and_a_held_frame_keeps_its_own() {
    let settings = ParticleSystem {
        start_lifetime: [1e6, 1e6],
        ..ParticleSystem::default()
    };
    let mut system = GpuSystem::new(5, &settings);
    system.begin();
    system.emit(1, Mat4::IDENTITY);
    let held = frame(&system);
    for _ in 0..MAX_STEPS + 100 {
        system.begin();
        system.step(moment(TICK));
        system.emit(u32::from(system.held() < 2), Mat4::IDENTITY);
    }
    assert_eq!(held.steps.range(), 0..1);
    assert!(particle(&held, 0).is_some());
    let kept = system.steps_kept();
    assert!((MAX_STEPS..MAX_STEPS + 32).contains(&kept), "{kept}");
    let long = frame(&system);
    // Both births were long ago, so neither is known any more.
    assert_eq!((long.tail, long.head), (0, 2));
    assert_eq!(long.first_known(), 2);
    assert!(particles(&long).is_empty());
}

/// With drag the fall speed is the same at any tick, and noise only drifts.
#[test]
fn drag_is_exact_at_any_tick_and_noise_leaves_the_velocity() {
    let run = |rate: f64, noise: Option<ParticleNoise>| {
        let settings = ParticleSystem {
            start_lifetime: [100.0, 100.0],
            drag: 2.0,
            noise,
            ..ParticleSystem::default()
        };
        let mut system = GpuSystem::new(5, &settings);
        system.begin();
        system.emit(1, Mat4::IDENTITY);
        for _ in 0..rate as u32 {
            system.begin();
            system.step(Moment {
                noise: NoiseField::new(noise, 0.0),
                ..moment(1.0 / rate)
            });
        }
        particles(&frame(&system))[0]
    };
    let (slow, fast) = (run(30.0, None), run(240.0, None));
    assert!((slow.position - fast.position).length() < 1e-3);
    let swirled = run(
        30.0,
        Some(ParticleNoise {
            strength: 1.0,
            ..Default::default()
        }),
    );
    assert!((swirled.velocity - slow.velocity).length() < 1e-5);
    assert_ne!(swirled.position, slow.position);
}

#[test]
fn an_ended_particle_draws_nothing_and_a_live_one_follows_its_keys() {
    let settings = ParticleSystem {
        start_lifetime: [2.0, 2.0],
        start_size: [3.0, 3.0],
        size_over_lifetime: [1.0, 0.0],
        spin: [90.0, 90.0],
        sheet_columns: 4,
        ..ParticleSystem::default()
    };
    let mut particle = born(&settings, 1, 0, &Mat4::IDENTITY);
    particle.age = AGE_UNITS as u32;
    let pose = Mat4::from_translation(Vec3::X);
    let (shown, look) = drawn(&particle, &settings, &pose);
    assert!((shown.size - 1.5).abs() < 1e-5);
    assert_eq!(shown.position[0], particle.position.x + 1.0);
    assert_eq!(look.cell & 0xffff, 2);
    let turned = (particle.rotation + 90.0).to_radians();
    assert!((look.rotation - turned).abs() < 1e-5);
    particle.age *= 2;
    assert_eq!(drawn(&particle, &settings, &pose).0.size, 0.0);
}
