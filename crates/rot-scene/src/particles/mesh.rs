//! Render As Mesh: a Particle System that draws each particle as a lit mesh
//! in place of a billboard.
use super::ParticleSystem;
use crate::component_scene::Geometry;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// How a system draws its particles as meshes. Absent from a file, and from
/// [`ParticleSystem::mesh`], while the system draws billboards.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParticleMesh {
    /// The mesh, at its own size times the particle's.
    #[serde(skip_serializing_if = "Geometry::is_cube")]
    pub geometry: Geometry,
    /// The material, by the Mesh Renderer's rules. The system's texture,
    /// sheet and blend belong to billboards and trails.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(skip_serializing_if = "super::is_true")]
    pub cast_shadows: bool,
    /// Each particle starts turned at random, and Start Rotation and Spin
    /// turn it about an axis of its own. Off, it starts as modelled and
    /// turns about its up axis.
    #[serde(skip_serializing_if = "super::is_true")]
    pub tumble: bool,
}

impl Default for ParticleMesh {
    fn default() -> Self {
        Self {
            geometry: Geometry::Cube,
            material: None,
            cast_shadows: true,
            tumble: true,
        }
    }
}

impl ParticleMesh {
    /// Mesh particles alive at once in a scene. While this many are, systems
    /// that draw meshes emit no more; billboards are not counted.
    pub const MAX_LIVE: usize = 20_000;
}

impl ParticleSystem {
    /// What this system draws for each particle; `None` for billboards.
    pub fn draw_mesh(&self) -> Option<DrawMesh> {
        let mesh = self.mesh.as_ref()?;
        let (asset, primitive) = match &mesh.geometry {
            Geometry::Cube => (None, None),
            Geometry::Primitive { shape } => (None, Some(*shape)),
            Geometry::Imported { asset } => (Some(asset.clone()), None),
        };
        Some(DrawMesh {
            mesh: asset,
            primitive,
            material: mesh.material.clone(),
            cast_shadows: mesh.cast_shadows,
        })
    }
}

/// What every particle of one system draws: an imported mesh, a built-in
/// shape, or the cube when both are absent, as a Mesh Renderer names them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawMesh {
    pub mesh: Option<String>,
    pub primitive: Option<crate::Primitive>,
    pub material: Option<String>,
    pub cast_shadows: bool,
}

/// One system's range of [`super::ParticleFrame::meshes`].
#[derive(Clone, Debug)]
pub struct DrawMeshSystem {
    pub owner_id: Option<Arc<str>>,
    /// The component's ID. With a particle's `id` it names that particle
    /// from one frame to the next.
    pub component_id: Arc<str>,
    pub draw: Arc<DrawMesh>,
    pub start: usize,
    pub count: usize,
}

/// One particle drawn as a mesh, in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawMeshParticle {
    pub position: [f32; 3],
    pub size: f32,
    /// A unit quaternion, x y z w.
    pub rotation: [f32; 4],
    pub color: [f32; 4],
    /// Counts the system's particles since Play began. No two particles of
    /// a system share one, so a new particle is never taken for the one
    /// whose place in the list it has.
    pub id: u32,
}
