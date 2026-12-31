//! Render As Mesh: which particle is which from one frame to the next, how
//! each one tumbles, and the scene's limit on mesh particles.
//!
//! A particle's turn comes from the system's seed and the particle's number
//! alone, never from the emission or look streams, so a system draws the
//! same numbers whether it renders billboards or meshes, and a replay, a
//! Play Check and the Scene view preview tumble alike.
use super::{gpu::MAX_GPU_PARTICLES, Emitter, Particle, Random, MAX_LIVE_PARTICLES};
use glam::{Mat4, Quat, Vec3};
use rot_scene::particles::{
    DrawMesh, DrawMeshParticle, DrawMeshSystem, DrawParticle, DrawParticleSystem, ParticleFrame,
    ParticleMesh, ParticleSystem,
};
use std::{f32::consts::TAU, sync::Arc};

/// Below this a particle is not drawn: its matrix has no inverse, and a
/// Size over Lifetime that ends at 0 passes through here.
const SMALLEST: f32 = 1e-6;

/// How one particle turns, fixed when it is emitted.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    /// The particle's number, counted from the start of Play.
    id: u32,
    axis: Vec3,
    start: Quat,
}

impl Turn {
    fn new(seed: u64, id: u32, tumble: bool) -> Self {
        if !tumble {
            return Self {
                id,
                axis: Vec3::Y,
                start: Quat::IDENTITY,
            };
        }
        // Streams 0 and 1 of this seed are the emission and look streams.
        let mut random = Random::new(seed, 2 + u64::from(id));
        let mut direction = || {
            let (sin, cos) = (TAU * random.fraction()).sin_cos();
            let z = random.range([-1.0, 1.0]);
            let radial = (1.0 - z * z).sqrt();
            Vec3::new(cos * radial, sin * radial, z)
        };
        let (axis, up) = (direction(), direction());
        // A model's up axis is spread evenly over the sphere, then turned
        // evenly about itself.
        let start =
            Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y(TAU * random.fraction());
        Self { id, axis, start }
    }
}

/// A Render As Mesh system's particles' turns, in step with
/// [`Emitter::particles`].
#[derive(Clone, Debug)]
pub(super) struct Meshes {
    component_id: Arc<str>,
    seed: u64,
    draw: Arc<DrawMesh>,
    tumble: bool,
    turns: Vec<Turn>,
    next: u32,
    /// Where the particles kept so far in this step end, and the next read.
    kept: usize,
    read: usize,
}

impl Meshes {
    /// What `authored` needs: none for billboards, and otherwise `previous`
    /// with its particles' numbers kept, so an edit in Play does not renumber.
    pub(super) fn sync(
        previous: Option<Self>,
        id: &str,
        authored: &ParticleSystem,
        live: usize,
    ) -> Option<Self> {
        let draw = Arc::new(authored.draw_mesh()?);
        let tumble = authored.mesh.as_ref().is_some_and(|mesh| mesh.tumble);
        let mut meshes = previous.unwrap_or_else(|| Self {
            component_id: id.into(),
            seed: Random::seed(id),
            draw: Arc::clone(&draw),
            tumble,
            turns: Vec::new(),
            next: 0,
            kept: 0,
            read: 0,
        });
        meshes.draw = draw;
        meshes.turns.truncate(live);
        if meshes.tumble != tumble {
            meshes.tumble = tumble;
            for turn in &mut meshes.turns {
                *turn = Turn::new(meshes.seed, turn.id, tumble);
            }
        }
        while meshes.turns.len() < live {
            meshes.emitted();
        }
        Some(meshes)
    }

    /// One particle joined the end of the list.
    pub(super) fn emitted(&mut self) {
        self.turns
            .push(Turn::new(self.seed, self.next, self.tumble));
        self.next = self.next.wrapping_add(1);
    }

    pub(super) fn clear(&mut self) {
        self.turns.clear();
    }

    /// Starts the count again, as the preview's Restart does its streams.
    pub(super) fn restart(&mut self) {
        self.turns.clear();
        self.next = 0;
    }

    /// Follows `retain_mut` over the particles, called for each in order.
    pub(super) fn keep(&mut self, alive: bool) {
        if alive {
            self.turns[self.kept] = self.turns[self.read];
            self.kept += 1;
        }
        self.read += 1;
    }

    pub(super) fn finish(&mut self) {
        self.turns.truncate(self.kept);
        (self.kept, self.read) = (0, 0);
    }
}

impl Emitter {
    /// Extracts a Render As Mesh system. `drawn` places, colours and sizes a
    /// particle as a billboard's would be.
    pub(super) fn extract_meshes(
        &self,
        meshes: &Meshes,
        pose: Mat4,
        local: bool,
        drawn: impl Fn(&Particle) -> Option<DrawParticle>,
        frame: &mut ParticleFrame,
    ) {
        // A Local system's particles turn with the object. Its scale does
        // not size them, as it does not size a billboard.
        let turned = if local {
            let (_, rotation, _) = pose.to_scale_rotation_translation();
            if rotation.is_finite() {
                rotation.normalize()
            } else {
                Quat::IDENTITY
            }
        } else {
            Quat::IDENTITY
        };
        let to_world = local.then_some(pose);
        let start = frame.meshes.len();
        let trail_start = frame.trail_points.len();
        frame.meshes.reserve(self.particles.len());
        for (particle, turn) in self.particles.iter().zip(&meshes.turns) {
            let Some(drawn) = drawn(particle) else {
                continue;
            };
            if let Some(trails) = &self.trails {
                trails.draw(
                    particle.trail,
                    Vec3::from_array(drawn.position),
                    particle.age,
                    drawn.size,
                    drawn.color,
                    to_world,
                    &mut frame.trail_points,
                );
            }
            // Not a number, too, is left out here.
            if drawn.size.is_nan() || drawn.size <= SMALLEST {
                continue;
            }
            let angle = if self.rotates {
                Self::rotation(particle).to_radians()
            } else {
                0.0
            };
            let rotation = turned * Quat::from_axis_angle(turn.axis, angle) * turn.start;
            frame.meshes.push(DrawMeshParticle {
                position: drawn.position,
                size: drawn.size,
                rotation: rotation.normalize().to_array(),
                color: drawn.color,
                id: turn.id,
            });
        }
        let count = frame.meshes.len() - start;
        if count != 0 {
            frame.mesh_systems.push(DrawMeshSystem {
                owner_id: self.owner_id.clone(),
                component_id: Arc::clone(&meshes.component_id),
                draw: Arc::clone(&meshes.draw),
                start,
                count,
            });
        }
        // The trails are ribbons of their own, as a Trail Renderer's is.
        if frame.trail_points.len() - trail_start >= 2 {
            frame.systems.push(DrawParticleSystem {
                owner_id: self.owner_id.clone(),
                start: frame.particles.len(),
                count: 0,
                center: pose.w_axis.truncate().to_array(),
                blend: self.authored.blend,
                trail: Some(trail_start..frame.trail_points.len()),
                ..Default::default()
            });
        } else {
            frame.trail_points.truncate(trail_start);
        }
    }
}

/// Particles alive in the scene while a step emits, against both limits.
#[derive(Default)]
pub(super) struct Budget {
    live: usize,
    meshes: usize,
    /// A mesh system was refused particles.
    pub(super) full: bool,
    /// Particles that Simulate on GPU, which count toward a limit of their
    /// own, and whether a system was refused some.
    gpu: usize,
    pub(super) gpu_full: bool,
}

impl Budget {
    pub(super) fn add(&mut self, emitter: &Emitter) {
        self.spend(emitter, emitter.live());
    }

    pub(super) fn live(&self) -> usize {
        self.live + self.gpu
    }

    pub(super) fn billboards(&self) -> usize {
        self.live - self.meshes
    }

    /// How many more particles `emitter` may add when asked for `count`.
    pub(super) fn room(&mut self, emitter: &Emitter, count: u32) -> usize {
        if emitter.gpu.is_some() {
            let room = MAX_GPU_PARTICLES.saturating_sub(self.gpu);
            let own = (emitter.authored.max_particles as usize).saturating_sub(emitter.live());
            self.gpu_full |= (count as usize).min(own) > room;
            return room;
        }
        let room = MAX_LIVE_PARTICLES - self.live;
        if emitter.meshes.is_none() {
            return room;
        }
        let meshes = ParticleMesh::MAX_LIVE.saturating_sub(self.meshes);
        let own = emitter.authored.max_particles as usize - emitter.particles.len();
        self.full |= (count as usize).min(own) > meshes;
        room.min(meshes)
    }

    pub(super) fn spend(&mut self, emitter: &Emitter, spawned: usize) {
        if emitter.gpu.is_some() {
            self.gpu += spawned;
            return;
        }
        self.live += spawned;
        if emitter.meshes.is_some() {
            self.meshes += spawned;
        }
    }
}

/// The Console warning for a scene that reached the mesh limit, once.
#[derive(Clone, Debug, Default)]
pub(super) struct LimitWarning {
    pub(super) reached: bool,
    warned: bool,
}

impl LimitWarning {
    pub(super) fn take(&mut self) -> Option<String> {
        (self.reached && !self.warned).then(|| {
            self.warned = true;
            format!(
                "{} particles draw as meshes, the most a scene can have at once; \
                 no more are emitted until some end.",
                ParticleMesh::MAX_LIVE
            )
        })
    }
}
