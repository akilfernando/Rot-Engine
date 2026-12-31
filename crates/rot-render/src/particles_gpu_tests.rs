//! Simulate on GPU without a graphics card: the shader's form, and the plan
//! of which steps run where, followed by a stand-in for the shader.
use super::*;
use glam::Vec3;
use rot_scene::particles::gpu_run::{GpuSystem, Moment};
use std::mem::offset_of;
use wgpu::naga;

const TICK: f64 = 1.0 / 60.0;

fn module() -> naga::Module {
    let source = include_str!("particles_gpu.wgsl");
    naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)))
}

#[test]
fn the_particle_shader_validates_within_the_default_limits() {
    let module = module();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|error| {
        panic!(
            "{}",
            error.emit_to_string(include_str!("particles_gpu.wgsl"))
        )
    });
    let limits = wgpu::Limits::default();
    let storage = (module.global_variables.iter())
        .filter(|(_, global)| matches!(global.space, naga::AddressSpace::Storage { .. }))
        .count() as u32;
    assert!(storage <= limits.max_storage_buffers_per_shader_stage);
    let entry = &module.entry_points[0];
    assert_eq!(
        (entry.name.as_str(), entry.workgroup_size),
        ("main", [WORKGROUP, 1, 1])
    );
    // The most particles one system may have fit one dispatch and binding.
    let most = 1_000_000_u32.next_power_of_two();
    assert!(most / WORKGROUP <= limits.max_compute_workgroups_per_dimension);
    assert!(u64::from(most) * PARTICLE_BYTES <= limits.max_storage_buffer_binding_size);
}

/// Each struct's fields stand where the Rust side writes them.
#[test]
fn the_particle_shader_reads_what_is_written() {
    let module = module();
    let structure = |name: &str| {
        let (_, found) = (module.types.iter())
            .find(|(_, found)| found.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("{name}"));
        let naga::TypeInner::Struct { members, span } = &found.inner else {
            panic!("{name} is a struct");
        };
        let offsets: std::collections::HashMap<String, usize> = (members.iter())
            .map(|member| (member.name.clone().unwrap(), member.offset as usize))
            .collect();
        (offsets, *span as usize)
    };
    macro_rules! matches {
        ($row:ty, $name:literal, $($field:ident),+) => {{
            let (offsets, span) = structure($name);
            assert_eq!(span, size_of::<$row>(), $name);
            $(assert_eq!(
                offsets[stringify!($field)],
                offset_of!($row, $field),
                concat!($name, ".", stringify!($field))
            );)+
        }};
    }
    matches!(
        StepRow,
        "Step",
        pose,
        into,
        acceleration,
        dt,
        damping,
        noise,
        scroll,
        units,
        air,
        turns,
        zones,
        first_zone,
        first,
        count
    );
    matches!(
        RunRow,
        "Run",
        seed,
        capacity,
        slot,
        number,
        held,
        steps,
        present,
        shape,
        shape_kind,
        world,
        random_spin,
        looks,
        lifetime,
        speed,
        size,
        rotation,
        spin,
        sheet_mode,
        columns,
        rows,
        frames,
        frame_rate,
        colors,
        sizes,
        color,
        color_times,
        color_keys,
        pose,
        size_keys
    );
    matches!(
        gpu_rule::GpuParticle,
        "Particle",
        position,
        age,
        velocity,
        lifetime,
        size,
        rotation,
        spin,
        frame
    );
    assert_eq!(structure("Instance").1 as u64, INSTANCE_BYTES);
    assert_eq!(structure("Look").1 as u64, LOOK_BYTES);
}

/// Runs plans over a ring as [`Sim`] and the shader do.
struct Machine {
    record: Record<Ring>,
    /// Every set of buffers made, as the card holds it: only commands that
    /// are submitted write to one.
    card: Vec<Vec<gpu_rule::GpuParticle>>,
    /// Steps run, and starts from the oldest step, by submitted commands.
    steps: u64,
    fresh: u32,
}

/// Where the particles are, and which of the card's buffers they are in.
#[derive(Clone, Copy)]
struct Ring {
    held: Held,
    buffer: usize,
}

/// One frame's encoded commands.
struct Commands {
    plan: Plan,
    system: DrawGpuSystem,
    from: Option<Ring>,
    to: Ring,
    done: Box<dyn FnOnce()>,
}

impl Machine {
    fn new() -> Self {
        Self {
            record: Record::default(),
            card: Vec::new(),
            steps: 0,
            fresh: 0,
        }
    }

    fn encode(&mut self, system: &DrawGpuSystem, work: u64) -> Commands {
        self.record.settle();
        let before = self.record.state.clone();
        let plan = before.cursor.plan(system, work);
        let mut to = Ring {
            held: Held {
                tail: plan.tail,
                head: plan.head,
                capacity: before.buffers.map_or(4, |ring| ring.held.capacity),
            },
            buffer: before.buffers.map_or(0, |ring| ring.buffer),
        };
        if before.buffers.is_none() || to.held.count() > to.held.capacity {
            to.held.capacity = to.held.count().next_power_of_two().max(4);
            to.buffer = self.card.len();
            self.card
                .push(vec![Default::default(); to.held.capacity as usize]);
        }
        let from = before.buffers;
        let state = &mut self.record.state;
        state.buffers = Some(to);
        state.cursor.follow(&plan, system);
        let sent = Sent::default();
        self.record.went_on(&sent, before);
        Commands {
            plan,
            system: system.clone(),
            from,
            to,
            done: Box::new(sent.when_done()),
        }
    }

    fn submit(&mut self, commands: Commands) {
        let Commands {
            plan,
            system,
            from,
            to: Ring { held, buffer },
            done,
        } = commands;
        if let Some(from) = from.filter(|from| from.buffer != buffer && !plan.fresh) {
            let kept = held.tail.max(from.held.tail)..held.head.min(from.held.head);
            for (start, to, count) in from.held.moves(held, kept) {
                for at in 0..count {
                    self.card[buffer][(to + at) as usize] =
                        self.card[from.buffer][(start + at) as usize];
                }
            }
        }
        self.fresh += u32::from(plan.fresh);
        self.steps += plan.steps.end - plan.steps.start;
        for index in 0..held.count() {
            let place = ((held.slot(held.tail) + index) % held.capacity) as usize;
            let place = &mut self.card[buffer][place];
            for step in system.steps.iter(plan.steps.clone()) {
                let first = before(step.first, held.tail);
                if (index as i32) < first {
                    *place = gpu_rule::stepped(*place, step);
                } else if (index as i32) < first + step.count as i32 {
                    let number = held.tail + u64::from(index);
                    *place = gpu_rule::born(&step.settings, system.seed, number, &step.pose);
                }
            }
        }
        done();
    }

    /// Whether every step has run.
    fn draw(&mut self, system: &DrawGpuSystem, work: u64) -> bool {
        let commands = self.encode(system, work);
        self.submit(commands);
        self.record.state.cursor.next >= system.steps.range().end
    }

    fn held(&self) -> Held {
        self.record.state.buffers.unwrap().held
    }

    fn particles(&self) -> Vec<gpu_rule::GpuParticle> {
        let Ring { held, buffer } = self.record.state.buffers.unwrap();
        (held.places().into_iter())
            .flat_map(|places| places.map(|place| self.card[buffer][place as usize]))
            .collect()
    }
}

fn settings() -> ParticleSystem {
    ParticleSystem {
        start_lifetime: [0.2, 0.6],
        max_particles: 10_000,
        ..Default::default()
    }
}

fn tick(system: &mut GpuSystem, births: u32) {
    system.begin();
    system.step(Moment {
        dt: TICK,
        pose: Mat4::IDENTITY,
        acceleration: Vec3::new(0.0, -9.81, 0.0),
        noise: None,
        air: None,
    });
    system.emit(births, Mat4::IDENTITY);
}

fn frame(system: &GpuSystem) -> Option<DrawGpuSystem> {
    system.frame(None, None, Mat4::IDENTITY)
}

/// However many ticks a drawn frame brings, and however the ring turns and
/// grows, each particle runs every step once.
#[test]
fn every_step_runs_once_however_frames_fall() {
    let mut system = GpuSystem::new(9, &settings());
    let mut machine = Machine::new();
    for turn in 0..400_u32 {
        // None, one or several ticks a frame, and more births as it goes on.
        for _ in 0..[1, 0, 2, 1, 5][turn as usize % 5] {
            tick(&mut system, turn / 40 + turn % 3);
        }
        let Some(frame) = frame(&system) else {
            continue;
        };
        assert!(machine.draw(&frame, WORK));
        assert_eq!(machine.particles(), gpu_rule::particles(&frame), "{turn}");
    }
    assert_eq!(machine.fresh, 1, "it only ever started once");
    assert!(machine.held().capacity >= 128, "the ring grew");
    assert!(system.held() > 0);
}

/// Commands that are dropped, as while a window is resized, moved nothing.
/// The next frame runs their steps, in the buffers there were, and does not
/// start over for it.
#[test]
fn a_dropped_frame_runs_again() {
    let mut system = GpuSystem::new(9, &settings());
    let mut machine = Machine::new();
    let mut grown = 0;
    for turn in 0..400_u32 {
        tick(&mut system, turn / 20 + turn % 3);
        let Some(frame) = frame(&system) else {
            continue;
        };
        // One dropped now and then, the very first among them, and at times
        // twenty in a row.
        if turn < 3 || turn % 4 == 0 || turn % 100 > 80 {
            let before = machine.card.len();
            drop(machine.encode(&frame, WORK));
            grown += machine.card.len() - before;
            continue;
        }
        assert!(machine.draw(&frame, WORK));
        assert_eq!(machine.particles(), gpu_rule::particles(&frame), "{turn}");
    }
    assert!(grown > 1, "a dropped frame made larger buffers");
    assert_eq!(machine.fresh, 1, "no other frame started over");
    assert!(machine.steps <= 401, "no step ran twice: {}", machine.steps);
}

/// Dropped when the game is paused, a frame is drawn again all the same.
#[test]
fn a_paused_game_shows_what_a_dropped_frame_did_not() {
    let mut system = GpuSystem::new(9, &settings());
    let mut machine = Machine::new();
    tick(&mut system, 300);
    let paused = frame(&system).unwrap();
    drop(machine.encode(&paused, WORK));
    machine.draw(&paused, WORK);
    assert_eq!(machine.particles(), gpu_rule::particles(&paused));
}

/// Two frames may be encoded before either is submitted. The second rests
/// on the first, so with the first dropped it is not to be trusted.
#[test]
fn a_frame_after_a_dropped_one_does_not_count() {
    let mut system = GpuSystem::new(9, &settings());
    let mut machine = Machine::new();
    tick(&mut system, 3);
    machine.draw(&frame(&system).unwrap(), WORK);
    tick(&mut system, 3);
    let first = machine.encode(&frame(&system).unwrap(), WORK);
    tick(&mut system, 3);
    let second = machine.encode(&frame(&system).unwrap(), WORK);
    drop(first);
    machine.submit(second);
    tick(&mut system, 3);
    let last = frame(&system).unwrap();
    machine.draw(&last, WORK);
    assert_eq!(machine.particles(), gpu_rule::particles(&last));

    // Both submitted, or both dropped, start nothing over.
    let fresh = machine.fresh;
    for submitted in [true, false] {
        tick(&mut system, 3);
        let first = machine.encode(&frame(&system).unwrap(), WORK);
        tick(&mut system, 3);
        let second = machine.encode(&frame(&system).unwrap(), WORK);
        if submitted {
            machine.submit(first);
            machine.submit(second);
        } else {
            drop((first, second));
        }
        tick(&mut system, 3);
        let last = frame(&system).unwrap();
        machine.draw(&last, WORK);
        assert_eq!(machine.particles(), gpu_rule::particles(&last));
    }
    assert_eq!(machine.fresh, fresh);
}

/// A particle with each number moved by a few units in its last place, up or
/// down, as another card's rounding may.
fn rounded(mut particle: gpu_rule::GpuParticle, seed: [u32; 3]) -> gpu_rule::GpuParticle {
    let [a, b, c] = seed;
    let by = |value: Vec3, draw: u32| {
        let [x, y, z, _] = gpu_rule::pcg4d([a, b, c, draw]);
        let turn =
            Vec3::from_array([x, y, z].map(|bits| (bits as f64 / 2f64.powi(31) - 1.0) as f32));
        value + turn * (1.0 + value.abs()) * (4.0 * f32::EPSILON)
    };
    particle.position = by(particle.position, 0);
    particle.velocity = by(particle.velocity, 1);
    particle
}

/// What the graphics tests allow is more than rounding does in 600 ticks,
/// and less than a mistake that moves every particle a little.
#[test]
fn rounding_stays_within_what_a_card_is_allowed() {
    use super::probe::{judge, kinds};
    for (name, mut game) in kinds() {
        (0..600).for_each(|_| game.tick());
        let frame = game.frame();
        let rule = gpu_rule::particles(&frame);
        for seed in 0..3 {
            let card: Vec<_> = (frame.first_known()..frame.head)
                .map(|number| {
                    let mut particle = None;
                    for (tick, step) in (0..).zip(frame.steps.iter(frame.steps.range())) {
                        if let Some(live) = particle {
                            let next = gpu_rule::stepped(live, step);
                            particle = Some(rounded(next, [number as u32, tick, seed]));
                        } else if (step.first..step.first + u64::from(step.count)).contains(&number)
                        {
                            let born =
                                gpu_rule::born(&step.settings, frame.seed, number, &step.pose);
                            particle = Some(born);
                        }
                    }
                    particle.unwrap()
                })
                .collect();
            let off = judge(name, &card, &rule).unwrap();
            eprintln!("{name}: {off:?}");
            let caught = |change: &dyn Fn(usize, &mut gpu_rule::GpuParticle)| {
                let mut wrong = card.clone();
                (wrong.iter_mut().enumerate()).for_each(|(at, particle)| change(at, particle));
                judge(name, &wrong, &rule).is_err()
            };
            assert!(caught(&|_, particle| particle.position *= 1.001));
            assert!(caught(&|at, particle| if at % 20 == 0 {
                particle.velocity.y += 0.01;
            }));
            assert!(caught(&|at, particle| if at == 7 {
                particle.position.z += 9.0;
            }));
        }
    }
}

/// All systems and views of a frame share one allowance, and each system
/// still gets on.
#[test]
fn a_frame_has_one_allowance() {
    let long = ParticleSystem {
        start_lifetime: [90.0, 90.0],
        max_particles: 1_000_000,
        ..settings()
    };
    let mut system = GpuSystem::new(9, &long);
    system.emit(500_000, Mat4::IDENTITY);
    for _ in 0..1_000 {
        tick(&mut system, 0);
    }
    let shown = self::frame(&system).unwrap();
    let mut frame = Frame::default();
    let mut frames = [0_u64; 2];
    // Four systems in each of two views of a frame.
    for (number, steps) in (0..).zip(&mut frames) {
        for _ in 0..2 {
            frame.begin(number);
            for _ in 0..4 {
                let plan = Cursor::default().plan(&shown, frame.work);
                frame.spend(&plan);
                let run = plan.steps.end - plan.steps.start;
                assert!(run >= LEAST_STEPS);
                *steps += run;
            }
        }
        assert_eq!(frame.work, 0);
    }
    let alone = WORK / 500_000;
    assert_eq!(frames, [alone + 7 * LEAST_STEPS; 2]);
}

/// A second view of a frame, and a paused game, run nothing.
#[test]
fn another_view_and_a_pause_run_no_steps() {
    let mut system = GpuSystem::new(9, &settings());
    let mut machine = Machine::new();
    for _ in 0..10 {
        tick(&mut system, 3);
    }
    let first = frame(&system).unwrap();
    machine.draw(&first, WORK);
    let (steps, particles) = (machine.steps, machine.particles());
    for _ in 0..3 {
        system.begin();
        machine.draw(&frame(&system).unwrap(), WORK);
    }
    assert_eq!((machine.steps, machine.particles()), (steps, particles));
    // A view a frame behind leaves the particles where they are.
    tick(&mut system, 3);
    let second = frame(&system).unwrap();
    machine.draw(&second, WORK);
    let after = machine.particles();
    machine.draw(&first, WORK);
    machine.draw(&second, WORK);
    assert_eq!(machine.particles(), after);
    assert_eq!((machine.steps, machine.fresh), (steps + 1, 1));
}

/// A lost device, a restart, a clear and a game put back to an earlier
/// moment all give the particles that moment has.
#[test]
fn a_new_start_gives_the_same_particles() {
    let mut system = GpuSystem::new(9, &settings());
    let mut machine = Machine::new();
    for _ in 0..40 {
        tick(&mut system, 4);
        machine.draw(&frame(&system).unwrap(), WORK);
    }
    let kept = system.clone();
    let mut lost = Machine::new();
    lost.draw(&frame(&system).unwrap(), WORK);
    assert_eq!(lost.particles(), machine.particles());

    for _ in 0..5 {
        tick(&mut system, 4);
        machine.draw(&frame(&system).unwrap(), WORK);
    }
    // Put back, the game goes on another way from the same moment.
    let mut other = kept;
    tick(&mut other, 9);
    let changed = frame(&other).unwrap();
    machine.draw(&changed, WORK);
    assert_eq!(machine.particles(), gpu_rule::particles(&changed));
    assert_eq!(machine.fresh, 2);

    other.clear();
    tick(&mut other, 2);
    let cleared = frame(&other).unwrap();
    machine.draw(&cleared, WORK);
    assert_eq!(machine.particles(), gpu_rule::particles(&cleared));
    assert_eq!(machine.particles().len(), 2);

    other.restart();
    tick(&mut other, 4);
    let again = frame(&other).unwrap();
    machine.draw(&again, WORK);
    assert_eq!(machine.particles(), gpu_rule::particles(&again));
}

/// Catching up is spread over frames and ends in the same place.
#[test]
fn a_long_catch_up_is_shared_out() {
    let long = ParticleSystem {
        start_lifetime: [20.0, 20.0],
        ..settings()
    };
    let mut system = GpuSystem::new(9, &long);
    for _ in 0..200 {
        tick(&mut system, 1);
    }
    let mut machine = Machine::new();
    let mut frames = 0;
    let mut last = frame(&system).unwrap();
    while !machine.draw(&last, 200 * 32) {
        frames += 1;
        // The game goes on meanwhile.
        tick(&mut system, 1);
        last = frame(&system).unwrap();
        assert!(frames < 50, "it catches up");
    }
    assert!(frames >= 5, "{frames}");
    assert_eq!(machine.fresh, 1);
    assert_eq!(machine.particles(), gpu_rule::particles(&last));
}

#[test]
fn moving_a_ring_keeps_every_number() {
    for capacity in [4_u32, 6, 8] {
        for tail in 0..20_u64 {
            for count in 0..=u64::from(capacity) {
                let old = Held {
                    tail,
                    head: tail + count,
                    capacity,
                };
                let new = Held {
                    capacity: capacity * 2 + 1,
                    ..old
                };
                let mut places = vec![None; new.capacity as usize];
                let mut numbers = vec![None; capacity as usize];
                for number in tail..old.head {
                    numbers[old.slot(number) as usize] = Some(number);
                }
                for (from, to, count) in old.moves(new, tail..old.head) {
                    for at in 0..count {
                        places[(to + at) as usize] = numbers[(from + at) as usize];
                    }
                }
                let found: Vec<_> = (new.places().into_iter().flatten())
                    .map(|place| places[place as usize].unwrap())
                    .collect();
                assert_eq!(found, (tail..old.head).collect::<Vec<_>>());
            }
        }
    }
}

/// A step's row carries its wind, and only the zones that blow on it.
#[test]
fn a_step_row_carries_its_wind() {
    use rot_scene::wind_zone::{PlacedZone, WindField};
    let zone = |strength| PlacedZone {
        reach: [[0.0; 3]; 3],
        round: true,
        centre: [0.0; 3],
        direction: [1.0, 0.0, 0.0],
        outward: false,
        strength,
        falloff: 0.0,
        gusts: 0.0,
        turns: 0.0,
    };
    let air = WindField::new(Default::default(), vec![zone(1.0), zone(2.0)], 0.0);
    let mut windy = settings();
    let mut zones = Vec::new();
    for (wind, count) in [(0.0, 0), (0.5, 2), (0.5, 2)] {
        windy.wind = wind;
        let mut system = GpuSystem::new(9, &windy);
        system.begin();
        system.emit(1, Mat4::IDENTITY);
        system.begin();
        system.step(Moment {
            dt: TICK,
            pose: Mat4::IDENTITY,
            acceleration: Vec3::ZERO,
            noise: None,
            air: Some(&air),
        });
        let frame = frame(&system).unwrap();
        let row = StepRow::new(frame.steps.get(1).unwrap(), 0, &mut zones);
        assert_eq!(row.zones, count);
        assert_eq!(row.damping[3], wind * PUSH);
        if count > 0 {
            let start = row.first_zone as usize * ROWS;
            assert_eq!(zones[start + 3][3], 1.0);
            assert_eq!(zones[start + ROWS + 3][3], 2.0);
        }
    }
    assert_eq!(zones.len(), 4 * ROWS);
}
