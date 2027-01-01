//! Simulate on GPU: one set of particles for each system, however many views
//! draw it, moved once for each of the game's ticks by `particles_gpu.wgsl`.
//!
//! A frame brings the steps its game wrote down
//! ([`rot_scene::particles::gpu_run`]). This runs those it has not run and
//! writes the billboards out, into buffers the ordinary particle pipelines
//! draw from, so fog, HDR, sheets and blending are the CPU path's own. The
//! numbers held are known from the frame, so nothing is read back and no
//! draw is indirect.
//!
//! It keeps nothing a frame cannot give again: with no particles of its own,
//! or some from another history, it starts from the oldest step.
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use rot_scene::{
    particles::{
        gpu_rule,
        gpu_run::{DrawGpuSystem, GpuRun, GpuStep},
        ParticleFrame, ParticleShape, ParticleSystem, SheetMode, SimulationSpace,
    },
    wind_zone::{PUSH, ROWS},
    MAX_CURVE_KEYS,
};
use std::{
    collections::VecDeque,
    ops::Range,
    sync::{Arc, Weak},
};
use wgpu::util::DeviceExt;

mod sent;
use sent::{Record, Sent};

/// `Particle` in the shader.
const PARTICLE_BYTES: u64 = size_of::<gpu_rule::GpuParticle>() as u64;
const INSTANCE_BYTES: u64 = 32;
const LOOK_BYTES: u64 = 8;
const WORKGROUP: u32 = 64;
/// Particles times steps run for one frame while catching up, by all systems
/// and views together, so effects started over in the middle cannot hold the
/// card for so long that its driver resets it. The rest runs in the frames
/// after.
const WORK: u64 = 32 << 20;
/// Steps a frame always runs of each system: more than a slow frame falls
/// behind by. All a scene may hold take no more than [`WORK`] for them.
const LEAST_STEPS: u64 = 16;
/// And the most, whose rows and wind zones fit the smallest buffer.
const MOST_STEPS: u64 = 512;
/// The fewest places a system gets, so a small one does not keep growing.
const LEAST_PLACES: u32 = 1_024;

/// `Step` in the shader.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct StepRow {
    pose: [[f32; 4]; 3],
    into: [[f32; 4]; 3],
    acceleration: [f32; 3],
    dt: f32,
    damping: [f32; 4],
    noise: [f32; 4],
    scroll: [f32; 3],
    units: u32,
    air: [f32; 4],
    turns: f32,
    zones: u32,
    first_zone: u32,
    first: i32,
    count: u32,
    pad: [u32; 3],
}

/// `Run` in the shader.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RunRow {
    seed: [u32; 2],
    capacity: u32,
    slot: u32,
    number: u32,
    held: u32,
    steps: u32,
    present: u32,
    shape: [f32; 4],
    shape_kind: u32,
    world: u32,
    random_spin: u32,
    looks: u32,
    lifetime: [f32; 2],
    speed: [f32; 2],
    size: [f32; 2],
    rotation: [f32; 2],
    spin: [f32; 2],
    sheet_mode: u32,
    columns: u32,
    rows: u32,
    frames: u32,
    frame_rate: f32,
    colors: u32,
    sizes: u32,
    pad: [u32; 3],
    color: [f32; 4],
    color_times: [f32; 4],
    color_keys: [[f32; 4]; 4],
    pose: [[f32; 4]; 3],
    size_keys: [[f32; 4]; MAX_CURVE_KEYS],
}

/// The rows of a pose that place a point.
fn rows(pose: &Mat4) -> [[f32; 4]; 3] {
    [0, 1, 2].map(|row| pose.row(row).to_array())
}

impl StepRow {
    /// `tail` is the number of the first particle held; the step's zones go
    /// to the end of `zones`.
    fn new(step: &GpuStep, tail: u64, zones: &mut Vec<[f32; 4]>) -> Self {
        let settings = &*step.settings;
        let (decay, reach) = gpu_rule::damping(settings.drag, step.dt);
        let air = step.air.as_deref().filter(|_| settings.wind > 0.0);
        let first_zone = zones.len() / ROWS;
        let placed = air.map_or(&[][..], |air| air.zones());
        for (index, zone) in placed.iter().enumerate() {
            zones.extend(zone.rows(placed.len() - 1 - index));
        }
        let [scene, turns] = air.map_or([[0.0; 4]; 2], |air| air.scene_rows());
        let into = match (air, settings.simulation_space) {
            (Some(_), SimulationSpace::Local) => step.pose.inverse(),
            _ => Mat4::IDENTITY,
        };
        let noise = step.noise;
        Self {
            pose: rows(&step.pose),
            into: rows(&into),
            acceleration: step.acceleration.to_array(),
            dt: step.dt,
            damping: [
                decay,
                reach,
                settings.drag,
                air.map_or(0.0, |_| settings.wind * PUSH),
            ],
            noise: noise.map_or([0.0; 4], |noise| {
                [noise.strength, noise.frequency, 1.0, 0.0]
            }),
            scroll: noise.map_or([0.0; 3], |noise| noise.scroll.to_array()),
            units: step.units,
            air: scene,
            turns: turns[0],
            zones: placed.len() as u32,
            first_zone: first_zone as u32,
            first: before(step.first, tail),
            count: step.count,
            pad: [0; 3],
        }
    }
}

/// Where a number stands counted from `tail`. All that matters of one far
/// below it is that it is below.
fn before(number: u64, tail: u64) -> i32 {
    let counted = number.wrapping_sub(tail) as i64;
    counted.clamp(i64::from(i32::MIN) / 2, i64::from(i32::MAX)) as i32
}

impl RunRow {
    fn new(system: &DrawGpuSystem, settings: &ParticleSystem, held: Held, steps: usize) -> Self {
        let (shape, shape_kind) = match settings.shape {
            ParticleShape::Cone {
                angle_degrees,
                radius,
            } => ([angle_degrees, radius, 0.0, 0.0], 0),
            ParticleShape::Sphere { radius } => ([radius, 0.0, 0.0, 0.0], 1),
            ParticleShape::Box { size: [x, y, z] } => ([x, y, z, 0.0], 2),
        };
        let mut color_times = [0.0; 4];
        let mut color_keys = [[0.0; 4]; 4];
        for (index, key) in settings.color_over_lifetime.iter().take(4).enumerate() {
            (color_times[index], color_keys[index]) = (key.time, key.color);
        }
        let sizes = gpu_rule::size_keys(settings);
        let mut size_keys = [[0.0; 4]; MAX_CURVE_KEYS];
        for (row, [time, value, ease]) in size_keys.iter_mut().zip(&sizes) {
            *row = [*time, *value, *ease, 0.0];
        }
        Self {
            seed: [system.seed as u32, (system.seed >> 32) as u32],
            capacity: held.capacity,
            slot: held.slot(held.tail),
            number: held.tail as u32,
            held: held.count(),
            steps: steps as u32,
            present: 0,
            shape,
            shape_kind,
            world: u32::from(settings.simulation_space == SimulationSpace::World),
            random_spin: u32::from(settings.random_spin_direction),
            looks: u32::from(shows_looks(settings)),
            lifetime: settings.start_lifetime,
            speed: settings.start_speed,
            size: settings.start_size,
            rotation: settings.start_rotation,
            spin: settings.spin,
            sheet_mode: match settings.sheet_mode {
                SheetMode::Lifetime => 0,
                SheetMode::Loop => 1,
                SheetMode::Random => 2,
            },
            columns: settings.sheet_columns,
            rows: settings.sheet_rows,
            frames: settings.sheet_frames(),
            frame_rate: settings.sheet_frame_rate,
            colors: settings.color_over_lifetime.len().min(4) as u32,
            sizes: sizes.len().min(MAX_CURVE_KEYS) as u32,
            pad: [0; 3],
            color: settings.start_color,
            color_times,
            color_keys,
            pose: rows(&system.pose),
            size_keys,
        }
    }
}

/// The system turns its particles or shows them a sheet, as
/// [`super::particles::Draw`] asks of its pipelines.
pub(super) fn shows_looks(settings: &ParticleSystem) -> bool {
    settings.rotates() || settings.sheet_frames() > 1
}

/// The numbers a set of buffers holds: number `n` is at `n % capacity`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    tail: u64,
    head: u64,
    capacity: u32,
}

impl Held {
    fn count(self) -> u32 {
        self.head.saturating_sub(self.tail) as u32
    }

    fn slot(self, number: u64) -> u32 {
        (number % u64::from(self.capacity)) as u32
    }

    /// The places of the numbers held, oldest first: one range, or two where
    /// they go round the end.
    fn places(self) -> [Range<u32>; 2] {
        let start = self.slot(self.tail);
        let to_end = (self.capacity - start).min(self.count());
        [start..start + to_end, 0..self.count() - to_end]
    }

    /// How to move the numbers in `kept` to buffers of another size: from,
    /// to and how many, for each unbroken piece.
    fn moves(self, larger: Held, kept: Range<u64>) -> Vec<(u32, u32, u32)> {
        let mut moves = Vec::new();
        let mut number = kept.start;
        while number < kept.end {
            let (from, to) = (self.slot(number), larger.slot(number));
            let count = (self.capacity - from)
                .min(larger.capacity - to)
                .min(u32::try_from(kept.end - number).unwrap_or(u32::MAX));
            moves.push((from, to, count));
            number += u64::from(count);
        }
        moves
    }
}

/// How far a set of particles has come in its system's steps.
#[derive(Clone, Debug, Default, PartialEq)]
struct Cursor {
    /// The index of the next step to run, and the stamp of the last one run.
    next: u64,
    stamp: u64,
    tail: u64,
    head: u64,
    /// The stamps of the last steps run, newest last.
    recent: VecDeque<u64>,
}

/// What a frame asks of a set of particles.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    /// Forget what is held and start with these steps.
    fresh: bool,
    steps: Range<u64>,
    tail: u64,
    head: u64,
}

impl Cursor {
    /// The steps to run before drawing `system`, at most `work` particles
    /// times steps of them.
    fn plan(&self, system: &DrawGpuSystem, work: u64) -> Plan {
        let steps = &system.steps;
        let range = steps.range();
        let latest = range.end.checked_sub(1).and_then(|last| steps.get(last));
        let stay = Plan {
            fresh: false,
            steps: self.next..self.next,
            tail: self.tail,
            head: self.head,
        };
        let Some(latest) = latest else {
            return stay;
        };
        // Another view already drew a later frame of this history. Particles
        // cannot go back, so this view shows them where they are.
        if self.next > range.end && self.recent.contains(&latest.stamp) {
            return stay;
        }
        let goes_on = match steps.get(self.next) {
            Some(next) => next.before == self.stamp && next.first == self.head,
            None => self.next == range.end && latest.stamp == self.stamp,
        } && self.stamp != 0;
        let (from, tail) = if goes_on {
            (self.next, self.tail.max(system.tail))
        } else {
            (range.start, system.first_known())
        };
        let most = (work / u64::from(system.held().max(1))).clamp(LEAST_STEPS, MOST_STEPS);
        let to = range.end.min(from + most);
        let head = match to.checked_sub(1).filter(|_| to > from) {
            Some(last) => {
                let step = steps.get(last).expect("a step in the range");
                step.first + u64::from(step.count)
            }
            None => self.head,
        };
        Plan {
            fresh: !goes_on,
            steps: from..to,
            tail,
            head,
        }
    }

    fn follow(&mut self, plan: &Plan, system: &DrawGpuSystem) {
        if plan.fresh {
            self.recent.clear();
        }
        for step in system.steps.iter(plan.steps.clone()) {
            self.stamp = step.stamp;
            self.recent.push_back(step.stamp);
        }
        while self.recent.len() > 64 {
            self.recent.pop_front();
        }
        self.next = plan.steps.end;
        (self.tail, self.head) = (plan.tail, plan.head);
    }
}

#[derive(Clone)]
struct Buffers {
    held: Held,
    particles: wgpu::Buffer,
    instances: wgpu::Buffer,
    /// Only for a system that turns its particles or shows a sheet.
    looks: Option<wgpu::Buffer>,
}

/// Steps in a row with the same settings, which one dispatch runs.
struct Group<'a> {
    settings: &'a Arc<ParticleSystem>,
    steps: Vec<StepRow>,
    /// Their wind zones, [`ROWS`] rows each.
    zones: Vec<[f32; 4]>,
}

impl<'a> Group<'a> {
    fn new(settings: &'a Arc<ParticleSystem>) -> Self {
        Self {
            settings,
            steps: Vec::new(),
            zones: Vec::new(),
        }
    }
}

/// The particles of one system.
struct Sim {
    run: Weak<GpuRun>,
    record: Record<Buffers>,
    /// The device could not hold it, which the log has said.
    refused: bool,
}

#[derive(Default)]
pub(super) struct GpuParticles {
    /// Made for the first system.
    shader: Option<Shader>,
    sims: Vec<Sim>,
    frame: Frame,
}

/// What the views of one frame share.
#[derive(Default)]
struct Frame {
    number: Option<u64>,
    /// Left of [`WORK`].
    work: u64,
    /// A system has steps waiting for the next frame.
    unfinished: bool,
}

impl Frame {
    /// A view of frame `number` is drawn.
    fn begin(&mut self, number: u64) {
        if self.number != Some(number) {
            *self = Self {
                number: Some(number),
                work: WORK,
                unfinished: false,
            };
        }
    }

    fn spend(&mut self, plan: &Plan) {
        let steps = plan.steps.end - plan.steps.start;
        let held = plan.head.saturating_sub(plan.tail);
        self.work = self.work.saturating_sub(steps * held);
    }
}

struct Shader {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    /// Stands in for looks a system does not write.
    no_looks: wgpu::Buffer,
}

fn storage(read_only: bool, bytes: u64) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: wgpu::BufferSize::new(bytes),
    }
}

impl Shader {
    fn new(device: &wgpu::Device) -> Self {
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(size_of::<RunRow>() as u64),
        };
        let bindings = [
            uniform,
            storage(true, size_of::<StepRow>() as u64),
            storage(true, 16),
            storage(false, PARTICLE_BYTES),
            storage(false, INSTANCE_BYTES),
            storage(false, LOOK_BYTES),
        ];
        let entries: Vec<_> = (0..)
            .zip(bindings)
            .map(|(binding, ty)| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty,
                count: None,
            })
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Particle simulation"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Particle simulation"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("particles_gpu.wgsl"));
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Particle simulation"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            layout,
            pipeline,
            no_looks: buffer(device, "No particle looks", 16, wgpu::BufferUsages::STORAGE),
        }
    }
}

impl GpuParticles {
    /// Lets go of systems that have ended.
    pub(super) fn sweep(&mut self) {
        self.sims.retain(|sim| sim.run.strong_count() != 0);
    }

    /// A view of the host's frame `number` is drawn.
    pub(super) fn begin(&mut self, number: u64) {
        self.sweep();
        self.frame.begin(number);
    }

    /// Whether a system drawn this frame has steps waiting for the next.
    pub(super) fn unfinished(&self) -> bool {
        self.frame.unfinished
    }

    /// Bytes of graphics memory the particles take.
    pub(super) fn bytes(&self) -> u64 {
        self.sims
            .iter()
            .filter_map(|sim| sim.record.state.buffers.as_ref())
            .map(|buffers| {
                buffers.particles.size()
                    + buffers.instances.size()
                    + buffers.looks.as_ref().map_or(0, wgpu::Buffer::size)
            })
            .sum()
    }

    /// Brings every system in the frame up to its last step, once, and
    /// writes its billboards where they or the object moved. While much is
    /// waiting, some of it is left for the next frame: see
    /// [`Self::unfinished`].
    pub(super) fn simulate(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: &ParticleFrame,
        timer: &mut crate::profiler::PassTimer<'_>,
    ) {
        let shader = self.shader.get_or_insert_with(|| Shader::new(device));
        let sent = Sent::default();
        encoder.on_submitted_work_done(sent.when_done());
        let mut dispatches = Vec::new();
        for system in &frame.gpu {
            let run = Arc::downgrade(&system.run);
            let index =
                (self.sims.iter().position(|sim| sim.run.ptr_eq(&run))).unwrap_or_else(|| {
                    self.sims.push(Sim {
                        run,
                        record: Record::default(),
                        refused: false,
                    });
                    self.sims.len() - 1
                });
            let sim = &mut self.sims[index];
            if !sim.refused {
                sim.advance(
                    device,
                    encoder,
                    system,
                    (shader, &sent, &mut self.frame),
                    &mut dispatches,
                );
                self.frame.unfinished |= sim.record.state.cursor.next < system.steps.range().end;
            }
        }
        if dispatches.is_empty() {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Particle simulation"),
            timestamp_writes: timer.compute(crate::profiler::GpuPass::Particles),
        });
        pass.set_pipeline(&shader.pipeline);
        for (bind, groups) in &dispatches {
            pass.set_bind_group(0, bind, &[]);
            pass.dispatch_workgroups(*groups, 1, 1);
        }
    }

    /// Draws a system's billboards with the pipeline already set, oldest
    /// first as the CPU path does.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, run: &Weak<GpuRun>, looks: bool) {
        let Some(buffers) = (self.sims.iter())
            .find(|sim| sim.run.ptr_eq(run))
            .and_then(|sim| sim.record.state.buffers.as_ref())
        else {
            return;
        };
        if looks {
            let Some(looks) = &buffers.looks else {
                return;
            };
            pass.set_vertex_buffer(1, looks.slice(..));
        }
        pass.set_vertex_buffer(0, buffers.instances.slice(..));
        for places in buffers.held.places() {
            if !places.is_empty() {
                pass.draw(0..6, places);
            }
        }
    }
}

impl Sim {
    /// Plans a system's frame and adds its dispatches.
    fn advance(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        system: &DrawGpuSystem,
        (shader, sent, frame): (&Shader, &Sent, &mut Frame),
        dispatches: &mut Vec<(wgpu::BindGroup, u32)>,
    ) {
        self.record.settle();
        let before = self.record.state.clone();
        let mut plan = before.cursor.plan(system, frame.work);
        frame.spend(&plan);
        let needs_looks = shows_looks(&system.settings);
        let shown = before.shown.as_ref().is_some_and(|(pose, settings)| {
            *pose == system.pose && Arc::ptr_eq(settings, &system.settings)
        });
        let has_looks = !needs_looks
            || (before.buffers.as_ref()).is_some_and(|buffers| buffers.looks.is_some());
        if plan.steps.is_empty() && !plan.fresh && shown && has_looks {
            return;
        }
        // The default limits of a device hold every system a scene can ask
        // for. One with less keeps the youngest.
        let limits = device.limits();
        let most = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size)
            / PARTICLE_BYTES;
        plan.tail = plan.tail.max(plan.head.saturating_sub(most));
        let held = Held {
            tail: plan.tail,
            head: plan.head,
            capacity: 1,
        };
        if !self.make_room(
            device,
            encoder,
            held,
            (plan.fresh, needs_looks),
            most as u32,
        ) {
            return;
        }
        let state = &mut self.record.state;
        state.cursor.follow(&plan, system);
        state.shown = Some((system.pose, Arc::clone(&system.settings)));
        self.record.went_on(sent, before);
        let buffers = (self.record.state.buffers.as_ref()).expect("room was just made");
        let held = buffers.held;
        if held.count() == 0 {
            return;
        }
        let mut groups: Vec<Group<'_>> = Vec::new();
        for step in system.steps.iter(plan.steps.clone()) {
            if !(groups.last()).is_some_and(|group| Arc::ptr_eq(group.settings, &step.settings)) {
                groups.push(Group::new(&step.settings));
            }
            let group = groups.last_mut().expect("a group was just added");
            let row = StepRow::new(step, held.tail, &mut group.zones);
            group.steps.push(row);
        }
        // The look follows the settings now, whatever the last step had.
        if !(groups.last()).is_some_and(|group| Arc::ptr_eq(group.settings, &system.settings)) {
            groups.push(Group::new(&system.settings));
        }
        let last = groups.len() - 1;
        for (index, group) in groups.into_iter().enumerate() {
            let Group {
                settings,
                mut steps,
                mut zones,
            } = group;
            let mut run = RunRow::new(system, settings, held, steps.len());
            run.present = u32::from(index == last);
            // A binding is never empty.
            if steps.is_empty() {
                steps.push(StepRow::zeroed());
            }
            if zones.is_empty() {
                zones.push([0.0; 4]);
            }
            let init = |label, contents: &[u8], usage| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
            };
            // New each time: a second frame may be prepared before the first
            // is submitted, and must not write over what it reads.
            let run = init(
                "Particle settings",
                bytemuck::bytes_of(&run),
                wgpu::BufferUsages::UNIFORM,
            );
            let steps = init(
                "Particle steps",
                bytemuck::cast_slice(&steps),
                wgpu::BufferUsages::STORAGE,
            );
            let zones = init(
                "Particle wind",
                bytemuck::cast_slice(&zones),
                wgpu::BufferUsages::STORAGE,
            );
            let bound = [
                &run,
                &steps,
                &zones,
                &buffers.particles,
                &buffers.instances,
                buffers.looks.as_ref().unwrap_or(&shader.no_looks),
            ];
            let entries: Vec<_> = (0..)
                .zip(bound)
                .map(|(binding, buffer)| wgpu::BindGroupEntry {
                    binding,
                    resource: buffer.as_entire_binding(),
                })
                .collect();
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Particle simulation"),
                layout: &shader.layout,
                entries: &entries,
            });
            dispatches.push((bind, held.count().div_ceil(WORKGROUP)));
        }
    }

    /// Makes buffers for the numbers in `held`, or larger ones with the
    /// particles that live on moved over. False when the device has no
    /// memory for them.
    fn make_room(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        held: Held,
        (fresh, looks): (bool, bool),
        most: u32,
    ) -> bool {
        let state = &mut self.record.state;
        if let Some(buffers) = &mut state.buffers {
            let has_looks = !looks || buffers.looks.is_some();
            if held.count() <= buffers.held.capacity && has_looks {
                buffers.held = Held {
                    capacity: buffers.held.capacity,
                    ..held
                };
                return true;
            }
        }
        let before = state.buffers.as_ref().map(|buffers| buffers.held);
        let capacity = held
            .count()
            .next_power_of_two()
            .max(before.map_or(LEAST_PLACES, |before| before.capacity))
            .min(most);
        let held = Held { capacity, ..held };
        let places = u64::from(capacity);
        // Out of memory is an answer here, not the end of the program.
        let scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        use wgpu::BufferUsages as Usage;
        let made = Buffers {
            held,
            particles: buffer(
                device,
                "Particles",
                places * PARTICLE_BYTES,
                Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST,
            ),
            instances: buffer(
                device,
                "Particle billboards",
                places * INSTANCE_BYTES,
                Usage::STORAGE | Usage::VERTEX | Usage::COPY_SRC,
            ),
            looks: looks.then(|| {
                buffer(
                    device,
                    "Particle looks",
                    places * LOOK_BYTES,
                    Usage::STORAGE | Usage::VERTEX | Usage::COPY_SRC,
                )
            }),
        };
        if pollster::block_on(scope.pop()).is_some() {
            log::warn!(
                "Simulate on GPU: {} particles are not drawn, as the graphics card has no \
                 memory left for them.",
                held.count()
            );
            self.record.let_go();
            self.refused = true;
            return false;
        }
        if let Some(old) = state.buffers.replace(made).filter(|_| !fresh) {
            let new = state.buffers.as_ref().expect("just made");
            // What was held and is held still; what is new is not there yet.
            let kept = held.tail.max(old.held.tail)..held.head.min(old.held.head);
            for (from, to, count) in old.held.moves(held, kept) {
                encoder.copy_buffer_to_buffer(
                    &old.particles,
                    u64::from(from) * PARTICLE_BYTES,
                    &new.particles,
                    u64::from(to) * PARTICLE_BYTES,
                    u64::from(count) * PARTICLE_BYTES,
                );
            }
        }
        true
    }
}

fn buffer(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
}

#[cfg(test)]
#[path = "particles_gpu_probe.rs"]
mod probe;
#[cfg(test)]
#[path = "particles_gpu_tests.rs"]
mod tests;
