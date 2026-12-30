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
    cursor: Cursor,
    held: Held,
    places: Vec<gpu_rule::GpuParticle>,
    steps: u64,
    fresh: u32,
}

impl Machine {
    fn new() -> Self {
        Self {
            cursor: Cursor::default(),
            held: Held {
                tail: 0,
                head: 0,
                capacity: 4,
            },
            places: vec![Default::default(); 4],
            steps: 0,
            fresh: 0,
        }
    }

    /// Whether every step has run.
    fn draw(&mut self, system: &DrawGpuSystem, work: u64) -> bool {
        let plan = self.cursor.plan(system, work);
        let mut held = Held {
            tail: plan.tail,
            head: plan.head,
            capacity: self.held.capacity,
        };
        if held.count() > held.capacity {
            held.capacity = held.count().next_power_of_two();
            let mut places = vec![Default::default(); held.capacity as usize];
            if !plan.fresh {
                let kept = held.tail.max(self.held.tail)..held.head.min(self.held.head);
                for (from, to, count) in self.held.moves(held, kept) {
                    let (from, to, count) = (from as usize, to as usize, count as usize);
                    places[to..to + count].copy_from_slice(&self.places[from..from + count]);
                }
            }
            self.places = places;
        }
        self.held = held;
        self.cursor.follow(&plan, system);
        self.fresh += u32::from(plan.fresh);
        self.steps += plan.steps.end - plan.steps.start;
        for index in 0..held.count() {
            let place = ((held.slot(held.tail) + index) % held.capacity) as usize;
            for step in system.steps.iter(plan.steps.clone()) {
                let first = before(step.first, held.tail);
                if (index as i32) < first {
                    self.places[place] = gpu_rule::stepped(self.places[place], step);
                } else if (index as i32) < first + step.count as i32 {
                    let number = held.tail + u64::from(index);
                    self.places[place] =
                        gpu_rule::born(&step.settings, system.seed, number, &step.pose);
                }
            }
        }
        self.cursor.next >= system.steps.range().end
    }

    fn particles(&self) -> Vec<gpu_rule::GpuParticle> {
        (self.held.places().into_iter())
            .flat_map(|places| places.map(|place| self.places[place as usize]))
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
    assert!(machine.held.capacity >= 128, "the ring grew");
    assert!(system.held() > 0);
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
