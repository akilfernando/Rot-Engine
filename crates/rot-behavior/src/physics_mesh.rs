//! Cook the same indexed geometry for runtime collision and editor outlines.

use std::sync::Arc;

use glam::{DMat4, DVec3};
use rapier3d_f64::geometry::SharedShape;
use rapier3d_f64::math::Vector;
use rapier3d_f64::parry::shape::TriMeshFlags;
use rot_assets::Mesh;
use rot_scene::component_scene::Geometry;

use crate::CollisionMeshes;

pub(crate) fn collider_mesh<'a>(
    geometry: &Geometry,
    meshes: &'a CollisionMeshes,
) -> Option<&'a Mesh> {
    match geometry {
        Geometry::Cube => Some(rot_scene::builtin_cube()),
        Geometry::Primitive { shape } => Some(rot_scene::builtin_mesh(*shape)),
        Geometry::Imported { asset } => meshes.get(asset).map(Arc::as_ref),
    }
}

pub(crate) fn cook_mesh(mesh: &Mesh, transform: DMat4, convex: bool) -> Option<SharedShape> {
    let (triangles, remainder) = mesh.indices.as_chunks::<3>();
    if triangles.is_empty()
        || !remainder.is_empty()
        || mesh
            .indices
            .iter()
            .any(|&id| id as usize >= mesh.vertices.len())
    {
        return None;
    }

    let point = |id: usize| {
        let vertex = DVec3::from_array(mesh.vertices[id].position.map(f64::from));
        Vector::from_array(transform.transform_point3(vertex).to_array())
    };
    if convex {
        // Imported geometry may include unreferenced vertices far from the faces.
        let mut used = vec![false; mesh.vertices.len()];
        for &id in &mesh.indices {
            used[id as usize] = true;
        }
        let points: Vec<_> = used
            .into_iter()
            .enumerate()
            .filter(|&(_, used)| used)
            .map(|(id, _)| point(id))
            .collect();
        points.iter().all(|v| v.is_finite()).then_some(())?;
        SharedShape::convex_hull(&points)
    } else {
        let points: Vec<_> = (0..mesh.vertices.len()).map(point).collect();
        points.iter().all(|v| v.is_finite()).then_some(())?;
        SharedShape::trimesh_with_flags(
            points,
            triangles.to_vec(),
            TriMeshFlags::FIX_INTERNAL_EDGES,
        )
        .ok()
    }
}

pub type MeshColliderOutline = (Vec<[f64; 3]>, Vec<[u32; 3]>);

/// Vertices and polygon edges from the same triangle mesh or hull used in Play.
pub fn mesh_collider_outline(
    mesh: &Mesh,
    geometry_to_body: DMat4,
    convex: bool,
) -> Option<MeshColliderOutline> {
    let shape = cook_mesh(mesh, geometry_to_body, convex)?;
    if let Some(hull) = shape.as_convex_polyhedron() {
        let points = hull.points().iter().map(|point| point.to_array()).collect();
        let indices = hull.vertices_adj_to_face();
        let faces = hull.faces().iter().flat_map(|face| {
            let start = face.first_vertex_or_edge as usize;
            let face = &indices[start..start + face.num_vertices_or_edges as usize];
            face[1..]
                .windows(2)
                .map(move |edge| [face[0], edge[0], edge[1]])
        });
        return Some((points, faces.collect()));
    }
    let mesh = shape.as_trimesh()?;
    Some((
        mesh.vertices()
            .iter()
            .map(|point| point.to_array())
            .collect(),
        mesh.indices().to_vec(),
    ))
}
