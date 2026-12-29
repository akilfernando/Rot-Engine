//! Particle Systems that Render As Mesh.
//!
//! Each particle becomes one instance beside the objects' own, in the same
//! draw groups: the frame's rocks batch with one another and with an object
//! that has their mesh and material, and lighting, shadows, layers, material
//! shaders, fog and reflections treat them as any other instance. They have
//! no plan row, so nothing that walks a scene's objects sees them: picking,
//! framing, outlines, baked light and probe captures leave them out.
//!
//! For motion vectors and frame captures a particle's row is its place in
//! the frame's list, after the plan's rows. Its key is its own number, so a
//! new particle in an old one's place has no previous transform.
use super::{frustum, post_velocity, Instance};
use glam::{Mat3, Mat4, Quat, Vec3};
use rot_scene::particles::{DrawMeshParticle, DrawMeshSystem, ParticleFrame};

/// The systems a view draws, each with its particles and the first one's row
/// when the plan has `plan_rows`. A range outside the frame is left out.
pub(super) fn systems(
    frame: Option<&ParticleFrame>,
    plan_rows: usize,
    skips: impl Fn(&str) -> bool,
) -> impl Iterator<Item = (&DrawMeshSystem, &[DrawMeshParticle], usize)> {
    frame.into_iter().flat_map(move |frame| {
        let skips = &skips;
        frame
            .mesh_systems
            .iter()
            .filter(|system| !system.owner_id.as_deref().is_some_and(skips))
            .filter_map(|system| {
                let end = system.start.checked_add(system.count)?;
                let particles = frame.meshes.get(system.start..end)?;
                Some((system, particles, plan_rows + system.start))
            })
            .collect::<Vec<_>>()
    })
}

/// Rows a frame's mesh particles take after the plan's.
pub(super) fn rows(frame: Option<&ParticleFrame>) -> usize {
    frame.map_or(0, |frame| frame.meshes.len())
}

/// The system that owns the particle `row` places after the plan's rows.
pub(super) fn owner(frame: Option<&ParticleFrame>, row: usize) -> Option<&DrawMeshSystem> {
    frame?
        .mesh_systems
        .iter()
        .find(|system| (system.start..system.start + system.count).contains(&row))
}

/// The motion vector key every particle of a system shares; each adds its
/// number. No object's ID starts this way.
pub(super) fn key(system: &DrawMeshSystem) -> u64 {
    post_velocity::hash_id(&format!("particles:{}", system.component_id))
}

pub(super) fn matrix(particle: &DrawMeshParticle) -> Mat4 {
    Mat4::from_scale_rotation_translation(
        Vec3::splat(particle.size),
        Quat::from_array(particle.rotation),
        Vec3::from_array(particle.position),
    )
}

/// `like`, a white particle's instance, for this one: its place and turn,
/// and its colour over the material's own. Its alpha multiplies the opacity,
/// which Blend and Mask materials read.
pub(super) fn instance(like: &Instance, particle: &DrawMeshParticle, model: Mat4) -> Instance {
    let mut instance = *like;
    instance.model = model.to_cols_array_2d();
    // The inverse transpose of a turn and one scale.
    let normal = Mat3::from_quat(Quat::from_array(particle.rotation)) * (1.0 / particle.size);
    for (column, value) in instance.normal.iter_mut().zip(normal.to_cols_array_2d()) {
        column[..3].copy_from_slice(&value);
    }
    for channel in 0..3 {
        instance.color[channel] *= particle.color[channel];
        instance.base_color[channel] *= particle.color[channel];
    }
    instance.pbr_params[3] *= particle.color[3];
    instance
}

/// One system's opaque instances: those in view, then those outside it that
/// still cast shadows into it, with the row of each when they are tracked.
#[derive(Default)]
pub(super) struct Batch {
    pub visible: Vec<Instance>,
    pub hidden: Vec<Instance>,
    pub visible_rows: Vec<usize>,
    pub hidden_rows: Vec<usize>,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.visible.is_empty() && self.hidden.is_empty()
    }
}

/// Whether a particle is in view: its mesh's box turned and scaled with it,
/// with `pad` more on each side for a material that moves vertices.
pub(super) fn in_view(
    frustum: Option<&frustum::Frustum>,
    model: Mat4,
    (center, extents): (Vec3, Vec3),
    pad: f32,
) -> bool {
    frustum.is_none_or(|frustum| {
        let (center, extents) = frustum::world_aabb(model, center, extents);
        frustum.intersects_aabb(center, extents + Vec3::splat(pad))
    })
}

#[cfg(test)]
#[path = "particle_meshes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "particle_meshes_probe.rs"]
mod probe;
