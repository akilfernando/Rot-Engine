//! Path Mesh: a road, track or wall made along the Path on the same object.
//! The object's first Mesh Renderer draws the made mesh in place of its own
//! Geometry, so its Material, Tint and Cast Shadows work as usual, and a
//! Mesh Collider on the object uses the same mesh.
//!
//! The mesh is worked out in world units and kept in the object's own space.
//! It depends only on the path's points, the settings, the object's place
//! and, with Follow Ground, the terrains under it, so the editor, Play and a
//! built game make the same one.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

use glam::DMat4;
use rot_assets::Mesh;
use serde::{Deserialize, Serialize};

use crate::component_scene::{Component, ComponentInstance, ComponentScene, Geometry};
use crate::path::{Path, PathTable};
use crate::path_ground::{height_grid, Ground, HeightGrid};
use crate::tilemap::GeneratedMeshes;
use crate::SceneError;

pub use crate::path_mesh_build::MAX_RINGS;
pub use level::{level_line, LevelError, LevelLine};

#[path = "path_level.rs"]
mod level;

/// The settings of a mesh made along a path.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PathMesh {
    /// Metres across.
    pub width: f32,
    /// Metres from the top down to the underside; 0 is a sheet with a top
    /// only.
    pub thickness: f32,
    /// Metres of path one copy of the texture covers.
    pub uv_length: f32,
    /// Take the height of the terrain under each point of the mesh.
    pub follow_ground: bool,
    /// Metres the top is lifted above the path, or above the ground.
    pub height_offset: f32,
}

impl Default for PathMesh {
    fn default() -> Self {
        Self {
            width: 4.0,
            thickness: 0.3,
            uv_length: 4.0,
            follow_ground: false,
            height_offset: 0.05,
        }
    }
}

impl PathMesh {
    pub const MIN_WIDTH: f32 = 0.05;
    pub const MAX_WIDTH: f32 = 100.0;
    pub const MAX_THICKNESS: f32 = 50.0;
    pub const MIN_UV_LENGTH: f32 = 0.05;
    pub const MAX_UV_LENGTH: f32 = 1_000.0;
    pub const MAX_OFFSET: f32 = 100.0;

    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        let ranges = [
            ("width", self.width, Self::MIN_WIDTH, Self::MAX_WIDTH),
            ("thickness", self.thickness, 0.0, Self::MAX_THICKNESS),
            (
                "uv_length",
                self.uv_length,
                Self::MIN_UV_LENGTH,
                Self::MAX_UV_LENGTH,
            ),
            (
                "height_offset",
                self.height_offset,
                -Self::MAX_OFFSET,
                Self::MAX_OFFSET,
            ),
        ];
        for (field, value, least, most) in ranges {
            if !(least..=most).contains(&value) {
                return Err(SceneError::Invalid(format!(
                    "Path Mesh {component_id} {field} must be {least} to {most}."
                )));
            }
        }
        Ok(())
    }

    /// The ID the made mesh takes in a draw plan.
    pub fn mesh_id(component_id: &str) -> String {
        format!("path-mesh.{component_id}")
    }
}

/// One Path Mesh to an object.
pub(crate) fn validate_owner(components: &[ComponentInstance]) -> Result<(), SceneError> {
    let count = components
        .iter()
        .filter(|component| matches!(component.kind, Component::PathMesh(_)))
        .count();
    if count > 1 {
        return Err(SceneError::Invalid(
            "An object can hold one Path Mesh.".into(),
        ));
    }
    Ok(())
}

/// The enabled Path Mesh of an object, with its component ID.
pub fn of(components: &[ComponentInstance]) -> Option<(&str, &PathMesh)> {
    components
        .iter()
        .filter(|component| component.enabled)
        .find_map(|component| match &component.kind {
            Component::PathMesh(settings) => Some((component.id.as_str(), settings)),
            _ => None,
        })
}

/// The Mesh Renderer that draws an object's Path Mesh: its first enabled
/// one. `None` on an object without an enabled Path Mesh.
pub fn drawn_by(components: &[ComponentInstance]) -> Option<(&str, String)> {
    let (id, _) = of(components)?;
    components
        .iter()
        .find(|part| part.enabled && matches!(part.kind, Component::MeshRenderer { .. }))
        .map(|part| (part.id.as_str(), PathMesh::mesh_id(id)))
}

/// A mesh made along a path, and what there is to say about it.
#[derive(Debug)]
pub struct MadeMesh {
    /// In the object's own space. One empty triangle when there is no mesh.
    pub mesh: Arc<Mesh>,
    /// World units from the first cross-section to the last; 0 without a
    /// mesh.
    pub length: f64,
    /// The path is too long for the usual spacing, so it has fewer points.
    pub coarse: bool,
    /// Follow Ground found terrain under some of it.
    pub on_ground: bool,
}

impl MadeMesh {
    pub fn is_empty(&self) -> bool {
        self.length <= 0.0
    }

    /// What is drawn for a path that has no length yet.
    fn nothing() -> Self {
        let vertex = rot_assets::Vertex {
            position: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
        };
        Self {
            mesh: Arc::new(Mesh {
                vertices: vec![vertex; 3],
                indices: vec![0, 1, 2],
                texcoords: Some(vec![[0.0; 2]; 3]),
                tangents: Some(vec![[1.0, 0.0, 0.0, 1.0]; 3]),
                skin_joints: None,
                skin_weights: None,
                colors: None,
                shapes: Vec::new(),
                terrain: false,
            }),
            length: 0.0,
            coarse: false,
            on_ground: false,
        }
    }
}

/// Meshes by asset ID, as the draw and physics layers hold them.
pub type MeshMap = BTreeMap<String, Arc<Mesh>>;

/// Everything a mesh was made from. Terrains are told apart by the mesh
/// they are, which a sculpt or a reimport replaces.
#[derive(Clone, Debug)]
struct Inputs {
    settings: PathMesh,
    path: Path,
    owner: DMat4,
    points: Vec<glam::DVec3>,
    grounds: Vec<(Weak<Mesh>, DMat4)>,
}

/// Meshes made lately, shared by the views, Play and its colliders.
static MADE: Mutex<Vec<(Inputs, Arc<MadeMesh>)>> = Mutex::new(Vec::new());
const KEPT: usize = 64;

/// A terrain a planned mesh may lie on.
#[derive(Clone, Debug)]
struct PlannedGround {
    owner: usize,
    asset: Arc<str>,
    mesh: Arc<Mesh>,
    grid: Arc<HeightGrid>,
}

/// The last mesh a plan made and what it was made from.
type Last = Arc<Mutex<Option<(Inputs, Arc<MadeMesh>)>>>;

/// A Path Mesh in a scene: which objects it reads. Clones share what was
/// made last.
#[derive(Clone, Debug)]
pub struct PlannedPathMesh {
    pub component_id: Arc<str>,
    pub owner: usize,
    settings: PathMesh,
    path: Option<Path>,
    points: Vec<usize>,
    grounds: Vec<PlannedGround>,
    last: Last,
}

impl PlannedPathMesh {
    /// The Path Mesh of one object, if it has an enabled one. `enabled` are
    /// the objects enabled with their parents.
    pub fn of_object(
        scene: &ComponentScene,
        parents: &[Option<usize>],
        enabled: &[bool],
        meshes: &MeshMap,
        owner: usize,
    ) -> Option<Self> {
        let components = &scene.objects.get(owner)?.components;
        let (id, settings) = of(components)?;
        let path = components
            .iter()
            .filter(|component| component.enabled)
            .find_map(|component| match &component.kind {
                Component::Path(path) => Some(*path),
                _ => None,
            });
        Some(Self {
            component_id: Arc::from(id),
            owner,
            settings: *settings,
            path,
            points: crate::path::point_indices(owner, parents, enabled),
            grounds: if settings.follow_ground {
                grounds(scene, enabled, meshes)
            } else {
                Vec::new()
            },
            last: Last::default(),
        })
    }

    /// Whether moving this object changes the mesh.
    pub fn reads(&self, object: usize) -> bool {
        self.owner == object
            || self.points.contains(&object)
            || self.grounds.iter().any(|ground| ground.owner == object)
    }

    fn unchanged(&self, inputs: &Inputs, world: &[DMat4]) -> bool {
        inputs.settings == self.settings
            && Some(inputs.path) == self.path
            && inputs.owner == world[self.owner]
            && inputs.points.iter().copied().eq(self
                .points
                .iter()
                .map(|&index| world[index].w_axis.truncate()))
            && inputs.grounds.len() == self.grounds.len()
            && inputs
                .grounds
                .iter()
                .zip(&self.grounds)
                .all(|((mesh, matrix), ground)| {
                    std::ptr::eq(mesh.as_ptr(), Arc::as_ptr(&ground.mesh))
                        && *matrix == world[ground.owner]
                })
    }

    /// The mesh for these world matrices, one to an object, made again only
    /// when something it reads differs from last time.
    pub fn made(&self, world: &[DMat4]) -> Arc<MadeMesh> {
        fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
            lock.lock().unwrap_or_else(|poison| poison.into_inner())
        }
        if let Some((inputs, made)) = held(&self.last).as_ref() {
            if self.unchanged(inputs, world) {
                return Arc::clone(made);
            }
        }
        let known = held(&MADE)
            .iter()
            .find(|(inputs, _)| self.unchanged(inputs, world))
            .cloned();
        let (inputs, made) = known.unwrap_or_else(|| {
            let inputs = Inputs {
                settings: self.settings,
                path: self.path.unwrap_or_default(),
                owner: world[self.owner],
                points: self
                    .points
                    .iter()
                    .map(|&index| world[index].w_axis.truncate())
                    .collect(),
                grounds: self
                    .grounds
                    .iter()
                    .map(|ground| (Arc::downgrade(&ground.mesh), world[ground.owner]))
                    .collect(),
            };
            let made = Arc::new(self.make(&inputs, world));
            let mut kept = held(&MADE);
            // Terrains sculpted since are gone; nothing can ask for these.
            kept.retain(|(inputs, _)| {
                inputs
                    .grounds
                    .iter()
                    .all(|(mesh, _)| mesh.strong_count() > 0)
            });
            if kept.len() >= KEPT {
                kept.remove(0);
            }
            kept.push((inputs.clone(), Arc::clone(&made)));
            (inputs, made)
        });
        *held(&self.last) = Some((inputs, Arc::clone(&made)));
        made
    }

    fn make(&self, inputs: &Inputs, world: &[DMat4]) -> MadeMesh {
        let grounds: Vec<Ground> = self
            .grounds
            .iter()
            .filter_map(|ground| Ground::new(&ground.mesh, &ground.grid, world[ground.owner]))
            .collect();
        self.path
            .and_then(|path| PathTable::build(&inputs.points, path))
            .and_then(|table| {
                crate::path_mesh_build::build(&table, &self.settings, &grounds, inputs.owner)
            })
            .unwrap_or_else(MadeMesh::nothing)
    }
}

/// The terrains of a scene: enabled Mesh Renderers of enabled objects whose
/// mesh is a height grid, in Hierarchy order.
fn grounds(scene: &ComponentScene, enabled: &[bool], meshes: &MeshMap) -> Vec<PlannedGround> {
    let mut found = Vec::new();
    for (owner, object) in scene.objects.iter().enumerate() {
        if !enabled.get(owner).copied().unwrap_or(true) || of(&object.components).is_some() {
            continue;
        }
        for component in object.components.iter().filter(|part| part.enabled) {
            let Component::MeshRenderer {
                geometry: Geometry::Imported { asset },
                ..
            } = &component.kind
            else {
                continue;
            };
            let Some(mesh) = meshes.get(asset) else {
                continue;
            };
            if let Some(grid) = height_grid(mesh) {
                found.push(PlannedGround {
                    owner,
                    asset: Arc::from(asset.as_str()),
                    mesh: Arc::clone(mesh),
                    grid,
                });
            }
        }
    }
    found
}

/// The Path Meshes of a draw plan or an editor preview, and the other
/// generated meshes they are drawn with.
#[derive(Clone, Debug)]
pub struct PathMeshRows {
    planned: Vec<PlannedPathMesh>,
    last: Arc<Mutex<GeneratedMeshes>>,
}

impl PathMeshRows {
    /// The drawn Path Meshes of a scene; `None` without any.
    pub fn plan(
        scene: &ComponentScene,
        parents: &[Option<usize>],
        enabled: &[bool],
        meshes: &MeshMap,
    ) -> Option<Self> {
        let planned: Vec<_> = scene
            .objects
            .iter()
            .enumerate()
            .filter(|&(owner, object)| {
                enabled.get(owner).copied().unwrap_or(true)
                    && drawn_by(&object.components).is_some()
            })
            .filter_map(|(owner, _)| {
                PlannedPathMesh::of_object(scene, parents, enabled, meshes, owner)
            })
            .collect();
        (!planned.is_empty()).then(|| Self {
            planned,
            last: Arc::default(),
        })
    }

    pub fn planned(&self) -> &[PlannedPathMesh] {
        &self.planned
    }

    /// Whether one of them has Follow Ground on.
    pub fn follow_ground(&self) -> bool {
        self.planned
            .iter()
            .any(|planned| planned.settings.follow_ground)
    }

    /// Whether moving this object changes one of the meshes.
    pub fn reads(&self, object: usize) -> bool {
        self.planned.iter().any(|planned| planned.reads(object))
    }

    /// `others` with the meshes for these world matrices added. The same
    /// table comes back while nothing they read moves.
    pub fn with(&self, others: &GeneratedMeshes, world: &[DMat4]) -> GeneratedMeshes {
        let made: Vec<_> = self
            .planned
            .iter()
            .map(|planned| {
                (
                    PathMesh::mesh_id(&planned.component_id),
                    Arc::clone(&planned.made(world).mesh),
                )
            })
            .collect();
        let mut last = self
            .last
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let same = made
            .iter()
            .all(|(id, mesh)| last.get(id).is_some_and(|kept| Arc::ptr_eq(kept, mesh)));
        if !same {
            *last = others.with(made);
        }
        last.clone()
    }
}

#[cfg(test)]
#[path = "path_mesh_tests.rs"]
mod tests;
