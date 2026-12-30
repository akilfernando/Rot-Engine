//! Shared clipped ray queries for object picking, capture grounding and surface placement.
use super::{mesh_lod, DrawScene};
use glam::{DMat3, DMat4, DVec3, Mat4, Vec3};
use rot_assets::Mesh;
use std::{collections::BTreeMap, sync::Arc};

type MeshMap = BTreeMap<String, Arc<Mesh>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfacePoint {
    pub position: [f64; 3],
    pub normal: [f64; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceHit {
    pub object_id: String,
    pub surface: SurfacePoint,
}

pub(super) fn pick<'a>(
    draw: impl Into<DrawScene<'a>>,
    meshes: &MeshMap,
    view_projection: Mat4,
    x: f32,
    y: f32,
) -> Option<String> {
    let draw = draw.into();
    let ray = Ray::from_view(view_projection, [x, y])?;
    let is_decal = |row: usize| {
        draw.scene.objects[row]
            .material
            .as_deref()
            .is_some_and(rot_scene::decal::Decal::is_material_id)
    };
    let decals = (0..draw.scene.objects.len()).any(is_decal);
    let surface = nearest::<false, false, false>(draw, meshes, view_projection, ray, |row| {
        decals && is_decal(row)
    });
    let canvas = super::world_ui::picked(&draw, view_projection, ray.origin, ray.direction)
        .filter(|(_, distance)| *distance <= surface.map_or(ray.length, |(_, hit)| hit.distance));
    if let Some((object, _)) = canvas {
        return Some(object.to_owned());
    }
    // A decal's box is not what it draws: it shows only where the surface
    // behind the pointer lies inside the box. Find that surface first.
    let point = surface
        .filter(|_| decals)
        .map(|(_, hit)| ray.origin + hit.distance * ray.direction);
    if let Some(point) = point {
        let decal = draw
            .instanced_objects_where(|row, object| {
                is_decal(row) && draw.unpickable.is_none_or(|ids| !ids.contains(&object.id))
            })
            .find(|(_, (_, matrix))| {
                inverse(matrix.as_dmat4()).is_some_and(|inverse| {
                    let local = inverse.transform_point3(point);
                    local.is_finite() && local.abs().max_element() <= 0.5
                })
            });
        if let Some((_, (object, _))) = decal {
            return Some(object.id.clone());
        }
    }
    surface.map(|(object, _)| object.to_owned())
}

pub(super) fn capture_pick(
    draw: DrawScene<'_>,
    meshes: &MeshMap,
    view_projection: Mat4,
    ndc: [f32; 2],
) -> Option<(String, Option<SurfacePoint>)> {
    query::<true, false, false>(draw, meshes, view_projection, ndc, |_| false)
}

pub(super) fn surface_pick(
    draw: DrawScene<'_>,
    meshes: &MeshMap,
    view_projection: Mat4,
    ndc: [f32; 2],
    exclude: impl Fn(usize) -> bool,
) -> Option<SurfaceHit> {
    let (object_id, point) =
        query::<true, true, false>(draw, meshes, view_projection, ndc, exclude)?;
    Some(SurfaceHit {
        object_id,
        surface: point?,
    })
}

/// A capture cannot resolve coincident front surfaces by draw order.
pub(super) fn unique_surface(
    draw: DrawScene<'_>,
    meshes: &MeshMap,
    view_projection: Mat4,
    ndc: [f32; 2],
) -> Option<SurfaceHit> {
    let (object_id, point) =
        query::<true, true, true>(draw, meshes, view_projection, ndc, |row| {
            draw.shadow_rows.is_some_and(|rows| !rows.row(row).drawn())
        })?;
    Some(SurfaceHit {
        object_id,
        surface: point?,
    })
}

#[derive(Clone, Copy)]
struct Ray {
    origin: DVec3,
    direction: DVec3,
    length: f64,
}

impl Ray {
    fn from_view(view_projection: Mat4, [x, y]: [f32; 2]) -> Option<Self> {
        // Invert the matrices sent to rendering in f64, preserving source-unit precision.
        let precise = view_projection.as_dmat4();
        let inverse = inverse(precise)?;
        let near = inverse.project_point3(DVec3::new(f64::from(x), f64::from(y), 0.0));
        let far = inverse.project_point3(DVec3::new(f64::from(x), f64::from(y), 1.0));
        let length = (far - near).length();
        (near.is_finite() && far.is_finite() && length.is_finite() && length > 0.0).then(|| Self {
            origin: near,
            direction: (far - near) / length,
            length,
        })
    }

    fn transformed(self, inverse: DMat4) -> Option<Self> {
        let origin = inverse.transform_point3(self.origin);
        // Keep the parameter in world units across differently scaled objects.
        let direction = inverse.transform_vector3(self.direction);
        (origin.is_finite() && direction.is_finite()).then_some(Self {
            origin,
            direction,
            ..self
        })
    }

    fn slab(self, lo: DVec3, hi: DVec3) -> Option<Slab> {
        let mut slab = Slab {
            enter: f64::NEG_INFINITY,
            exit: f64::INFINITY,
            entry_face: DVec3::ZERO,
            exit_face: DVec3::ZERO,
        };
        for axis in 0..3 {
            if self.direction[axis] == 0.0 {
                if self.origin[axis] < lo[axis] || self.origin[axis] > hi[axis] {
                    return None;
                }
                continue;
            }
            let a = (lo[axis] - self.origin[axis]) / self.direction[axis];
            let b = (hi[axis] - self.origin[axis]) / self.direction[axis];
            let enter = a.min(b);
            if enter > slab.enter {
                slab.enter = enter;
                slab.entry_face = DVec3::ZERO;
                slab.entry_face[axis] = -self.direction[axis].signum();
            }
            let exit = a.max(b);
            if exit < slab.exit {
                slab.exit = exit;
                slab.exit_face = DVec3::ZERO;
                slab.exit_face[axis] = self.direction[axis].signum();
            }
        }
        (slab.enter.max(0.0) <= slab.exit.min(self.length)).then_some(slab)
    }
}

struct Slab {
    enter: f64,
    exit: f64,
    entry_face: DVec3,
    exit_face: DVec3,
}

#[derive(Clone, Copy)]
struct Hit {
    distance: f64,
    normal: Option<DVec3>,
}

fn query<const DETAIL: bool, const STRICT: bool, const UNIQUE: bool>(
    draw: DrawScene<'_>,
    meshes: &MeshMap,
    view_projection: Mat4,
    ndc: [f32; 2],
    exclude: impl Fn(usize) -> bool,
) -> Option<(String, Option<SurfacePoint>)> {
    let ray = Ray::from_view(view_projection, ndc)?;
    let (object, hit) =
        nearest::<DETAIL, STRICT, UNIQUE>(draw, meshes, view_projection, ray, exclude)?;
    let point = hit.normal.and_then(DVec3::try_normalize).map(|mut normal| {
        if normal.dot(ray.direction) > 0.0 {
            normal = -normal;
        }
        SurfacePoint {
            position: (ray.origin + hit.distance * ray.direction).to_array(),
            normal: normal.to_array(),
        }
    });
    Some((object.to_owned(), point))
}

/// The nearest pickable row the ray reaches, skipping `exclude`d rows.
fn nearest<'a, const DETAIL: bool, const STRICT: bool, const UNIQUE: bool>(
    draw: DrawScene<'a>,
    meshes: &MeshMap,
    view_projection: Mat4,
    ray: Ray,
    exclude: impl Fn(usize) -> bool,
) -> Option<(&'a str, Hit)> {
    let mut lod = mesh_lod::MeshBoundsCache::new();
    let mut bounds = BTreeMap::new();
    let mut winner = None::<(&str, Hit)>;
    // Keep the two closest distances so near-ties are independent of row order.
    let mut runner_up = f64::INFINITY;
    let tolerance = |distance: f64| 1e-6 * distance.max(1.0);
    for (row, (object, matrix)) in draw.instanced_objects_where(|row, object| {
        !exclude(row) && draw.unpickable.is_none_or(|ids| !ids.contains(&object.id))
    }) {
        let (geometry, _) =
            draw.geometry_at(row, object, matrix, meshes, view_projection, &mut lod);
        let double_sided = object
            .material
            .as_ref()
            .and_then(|id| draw.scene.materials.get(id))
            .is_some_and(|material| material.double_sided);
        let limited = Ray {
            length: winner.map_or(ray.length, |(_, hit)| {
                if UNIQUE {
                    ray.length.min(hit.distance + tolerance(hit.distance))
                } else {
                    hit.distance
                }
            }),
            ..ray
        };
        let hit = if let Some(mesh) = geometry.mesh {
            if let Some(skin) = skin_palette(draw, row, mesh) {
                let posed = draw.posed(row, mesh);
                let vertices = posed.as_ref().unwrap_or(&mesh.vertices);
                triangles::<DETAIL>(mesh, limited, double_sided, |index| {
                    posed_vertex(mesh, vertices, skin, index)
                })
            } else {
                inverse(matrix.as_dmat4()).and_then(|inverse| {
                    let local = limited.transformed(inverse)?;
                    if STRICT || row >= draw.first_foliage() {
                        let mesh_bounds = bounds
                            .entry(std::ptr::from_ref(mesh.as_ref()))
                            .or_insert_with(|| local_bounds(mesh));
                        if let Some([lo, hi]) = *mesh_bounds {
                            let pad =
                                crate::shape_gpu::pad(mesh, draw.shape_weights(row)).as_dvec3();
                            local.slab(lo - pad, hi + pad)?;
                        }
                    }
                    let posed = draw.posed(row, mesh);
                    let vertices = posed.as_ref().unwrap_or(&mesh.vertices);
                    let mut hit = triangles::<DETAIL>(mesh, local, double_sided, |index| {
                        vertex(vertices, index)
                    })?;
                    hit.normal = hit
                        .normal
                        .map(|n| DMat3::from_mat4(inverse).transpose() * n);
                    Some(hit)
                })
            }
        } else {
            inverse(matrix.as_dmat4()).and_then(|inverse| {
                let local = limited.transformed(inverse)?;
                let slab = local.slab(DVec3::splat(-0.5), DVec3::splat(0.5))?;
                let (distance, face) = if slab.enter >= 0.0 {
                    (slab.enter, slab.entry_face)
                } else if STRICT && double_sided && slab.exit <= local.length {
                    (slab.exit, slab.exit_face)
                } else {
                    // Ordinary object picking historically selects a cube that
                    // contains the near point, even without a visible face.
                    return (!STRICT).then_some(Hit {
                        distance: 0.0,
                        normal: None,
                    });
                };
                let normal = DETAIL.then(|| DMat3::from_mat4(inverse).transpose() * face);
                Some(Hit { distance, normal })
            })
        };
        if let Some(hit) = hit {
            if winner.is_none_or(|(_, current)| hit.distance.total_cmp(&current.distance).is_lt()) {
                if UNIQUE {
                    runner_up = winner.map_or(f64::INFINITY, |(_, current)| current.distance);
                }
                winner = Some((&object.id, hit));
            } else if UNIQUE {
                runner_up = runner_up.min(hit.distance);
            }
        }
    }
    winner.filter(|(_, hit)| !UNIQUE || runner_up > hit.distance + tolerance(hit.distance))
}

fn inverse(matrix: DMat4) -> Option<DMat4> {
    (matrix.is_finite() && matrix.determinant() != 0.0).then(|| matrix.inverse())
}

fn local_bounds(mesh: &Mesh) -> Option<[DVec3; 2]> {
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = DVec3::splat(f64::NEG_INFINITY);
    for vertex in &mesh.vertices {
        let point = Vec3::from(vertex.position).as_dvec3();
        lo = lo.min(point);
        hi = hi.max(point);
    }
    // Padding protects triangle-edge candidates against local slab arithmetic rounding.
    let pad = (lo.abs().max(hi.abs()) + DVec3::ONE) * (16.0 * f64::EPSILON);
    (lo.is_finite() && hi.is_finite()).then_some([lo - pad, hi + pad])
}

fn vertex(vertices: &[rot_assets::Vertex], index: usize) -> Option<DVec3> {
    Some(Vec3::from(vertices.get(index)?.position).as_dvec3())
}

fn skin_palette<'a>(draw: DrawScene<'a>, row: usize, mesh: &Mesh) -> Option<&'a [Mat4]> {
    let (start, count) = draw.skin_ranges.get(row).copied()?;
    if count == 0 || !mesh.has_complete_skinning() {
        return None;
    }
    let start = start as usize;
    draw.skin_matrices
        .get(start..start.checked_add(count as usize)?)
}

fn posed_vertex(
    mesh: &Mesh,
    vertices: &[rot_assets::Vertex],
    skin: &[Mat4],
    index: usize,
) -> Option<DVec3> {
    let p = Vec3::from(vertices.get(index)?.position);
    let j = mesh.skin_joints.as_ref()?.get(index)?;
    let w = mesh.skin_weights.as_ref()?.get(index)?;
    let last = skin.len() - 1;
    let matrix = skin[usize::from(j[0]).min(last)] * w[0]
        + skin[usize::from(j[1]).min(last)] * w[1]
        + skin[usize::from(j[2]).min(last)] * w[2]
        + skin[usize::from(j[3]).min(last)] * w[3];
    Some(matrix.transform_point3(p).as_dvec3())
}

fn triangles<const DETAIL: bool>(
    mesh: &Mesh,
    ray: Ray,
    double_sided: bool,
    vertex: impl Fn(usize) -> Option<DVec3>,
) -> Option<Hit> {
    let (distance, a, b, c) = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|&triangle| {
            let [a, b, c] = triangle.map(|index| vertex(index as usize));
            let (a, b, c) = (a?, b?, c?);
            let distance = ray_triangle(ray.origin, ray.direction, a, b, c, double_sided)?;
            (distance <= ray.length).then_some((distance, a, b, c))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(Hit {
        distance,
        normal: DETAIL.then(|| (b - a).cross(c - a)),
    })
}

/// Minimum signed distance to the pivot plane over the displayed geometry of
/// selected draw rows. Indexed vertices and posed skin match the rendered faces.
pub(super) fn support(
    draw: DrawScene<'_>,
    meshes: &MeshMap,
    view_projection: Mat4,
    rows: impl Iterator<Item = usize>,
    pivot: DVec3,
    normal: DVec3,
) -> f64 {
    let mut lod = mesh_lod::MeshBoundsCache::new();
    let mut support = f64::INFINITY;
    for row in rows {
        let object = &draw.scene.objects[row];
        let matrix = draw.row_matrix(row);
        let (geometry, _) =
            draw.geometry_at(row, object, matrix, meshes, view_projection, &mut lod);
        let world = matrix.as_dmat4();
        if let Some(mesh) = geometry.mesh {
            let skin = skin_palette(draw, row, mesh);
            let posed = draw.posed(row, mesh);
            let vertices = posed.as_ref().unwrap_or(&mesh.vertices);
            for &index in mesh.indices.as_chunks::<3>().0.iter().flatten() {
                let index = index as usize;
                let point = if let Some(skin) = skin {
                    posed_vertex(mesh, vertices, skin, index)
                } else {
                    vertex(vertices, index).map(|point| world.transform_point3(point))
                };
                if let Some(point) = point {
                    support = support.min(normal.dot(point - pivot));
                }
            }
        } else {
            let centered = normal.dot(world.w_axis.truncate() - pivot);
            let radius = 0.5
                * world
                    .transpose()
                    .transform_vector3(normal)
                    .abs()
                    .element_sum();
            support = support.min(centered - radius);
        }
    }
    if support.is_finite() {
        support
    } else {
        0.0
    }
}

// Match the renderer's backface culling; positive model scales preserve winding.
pub(super) fn ray_triangle(
    origin: DVec3,
    direction: DVec3,
    a: DVec3,
    b: DVec3,
    c: DVec3,
    double_sided: bool,
) -> Option<f64> {
    let e1 = b - a;
    let e2 = c - a;
    let p = direction.cross(e2);
    let determinant = e1.dot(p);
    // This bounds cancellation in the local scalar triple product, rather
    // than imposing a source-unit-dependent geometric cutoff. It does not
    // bound input/matrix error or supply an exact, watertight predicate.
    let permanent = e1.x.abs() * ((direction.y * e2.z).abs() + (direction.z * e2.y).abs())
        + e1.y.abs() * ((direction.z * e2.x).abs() + (direction.x * e2.z).abs())
        + e1.z.abs() * ((direction.x * e2.y).abs() + (direction.y * e2.x).abs());
    let unit_roundoff = f64::EPSILON * 0.5;
    let gamma8 = 8.0 * unit_roundoff / (1.0 - 8.0 * unit_roundoff);
    let facing = if double_sided {
        determinant.abs()
    } else {
        determinant
    };
    if !facing.is_finite() || !permanent.is_finite() || facing <= gamma8 * permanent {
        return None;
    }
    let t = origin - a;
    let u = t.dot(p) / determinant;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = t.cross(e1);
    let v = direction.dot(q) / determinant;
    if !v.is_finite() || v < 0.0 || u + v > 1.0 {
        return None;
    }
    let distance = e2.dot(q) / determinant;
    (distance.is_finite() && distance >= 0.0).then_some(distance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model;
    use rot_scene::{Object, OpaqueMaterial, Scene};
    use std::collections::BTreeSet;

    fn triangle(points: [[f32; 3]; 3]) -> Mesh {
        Mesh {
            vertices: points
                .map(|position| rot_assets::Vertex {
                    position,
                    normal: [0., 0., -1.],
                })
                .to_vec(),
            indices: vec![0, 1, 2],
            texcoords: None,
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
        }
    }

    #[test]
    fn surface_pick_hits_real_slope_and_respects_holes_depth_and_winding() {
        let points = [[-0.5, -0.5, 0.2], [-0.5, 0.5, 0.2], [0.5, -0.5, 0.6]];
        let mut mesh = triangle(points);
        // An unindexed point must not affect support.
        mesh.vertices.push(rot_assets::Vertex {
            position: [0., 0., -10.],
            normal: [0., 0., -1.],
        });
        let mut scene = Scene::empty("surface");
        let mut prop = Object::cube("slope", None);
        prop.mesh = Some("triangle".into());
        prop.transform.scale = [1.5, 1.25, 0.8];
        scene.objects.push(prop);
        let mut meshes = BTreeMap::from([("triangle".into(), Arc::new(mesh.clone()))]);
        let vp = Mat4::IDENTITY;
        let at = [-0.3, -0.2];
        let hit = surface_pick((&scene).into(), &meshes, vp, at, |_| false).unwrap();
        assert_eq!(hit.object_id, "slope");
        let matrix = model(&scene.objects[0]).as_dmat4();
        let [a, b, c] = points.map(|p| matrix.transform_point3(Vec3::from(p).as_dvec3()));
        let point = DVec3::from_array(hit.surface.position);
        let normal = DVec3::from_array(hit.surface.normal);
        assert!(((point - a).dot(normal)).abs() < 1e-9);
        assert!(normal.abs_diff_eq((b - a).cross(c - a).normalize(), 1e-9));
        assert!(normal.z.is_sign_negative());
        assert_eq!(
            pick(&scene, &meshes, vp, at[0], at[1]).as_deref(),
            Some("slope")
        );
        assert!(surface_pick((&scene).into(), &meshes, vp, [0.6, 0.5], |_| false).is_none());
        assert!(surface_pick((&scene).into(), &meshes, vp, at, |row| row == 0).is_none());
        assert_eq!(
            support(
                (&scene).into(),
                &meshes,
                vp,
                [0].into_iter(),
                DVec3::ZERO,
                DVec3::Z
            ),
            a.z
        );

        mesh.indices.swap(1, 2);
        meshes.insert("triangle".into(), Arc::new(mesh));
        assert!(surface_pick((&scene).into(), &meshes, vp, at, |_| false).is_none());
        scene.objects[0].material = Some("both".into());
        scene.materials.insert(
            "both".into(),
            OpaqueMaterial {
                double_sided: true,
                ..Default::default()
            },
        );
        let double_sided = surface_pick((&scene).into(), &meshes, vp, at, |_| false).unwrap();
        assert_eq!(double_sided.surface, hit.surface);
        scene.objects[0].transform.translation[2] = 2.0;
        assert!(surface_pick((&scene).into(), &meshes, vp, at, |_| false).is_none());
    }

    #[test]
    fn a_click_through_a_decal_box_selects_the_surface_unless_the_decal_shows_there() {
        let meshes = BTreeMap::new();
        let vp = Mat4::IDENTITY;
        let mut scene = Scene::empty("decal-pick");
        // A wall whose near face is at depth 0.75, across the whole view.
        let mut wall = Object::cube("wall", None);
        wall.transform.translation = [0., 0., 0.8];
        wall.transform.scale = [4., 4., 0.1];
        // A decal box straddling the wall's face, and one floating in
        // front of it that projects onto nothing.
        let decal = |id: &str, x: f32, z: f32| {
            let mut decal = Object::cube(id, None);
            decal.transform.translation = [x, 0., z];
            decal.transform.scale = [0.4, 0.4, 0.2];
            decal.material = Some(rot_scene::decal::Decal::material_id(&format!("{id}-c")));
            decal
        };
        scene.objects = vec![
            wall,
            decal("on-wall", -0.5, 0.7),
            decal("floating", 0.5, 0.3),
        ];
        // Its projected pixels select the decal.
        assert_eq!(
            pick(&scene, &meshes, vp, -0.5, 0.).as_deref(),
            Some("on-wall")
        );
        // Inside a box that projects nothing, the wall behind is selected.
        assert_eq!(pick(&scene, &meshes, vp, 0.5, 0.).as_deref(), Some("wall"));
        // Outside both boxes the wall is selected, as before.
        assert_eq!(pick(&scene, &meshes, vp, 0., 0.5).as_deref(), Some("wall"));
        // With nothing behind it, a decal box selects nothing.
        scene.objects.remove(0);
        assert_eq!(pick(&scene, &meshes, vp, 0.5, 0.), None);
    }

    #[test]
    fn surface_pick_honors_legacy_inside_cube_and_skips_locked_or_moved_rows() {
        let meshes = BTreeMap::new();
        let vp = Mat4::IDENTITY;
        let mut scene = Scene::empty("cube-surface");
        let near_inside = Object::cube("inside", None);
        let back = |id| {
            let mut cube = Object::cube(id, None);
            cube.transform.translation[2] = 0.65;
            cube.transform.scale = [0.3; 3];
            cube
        };
        scene.objects = vec![near_inside, back("locked"), back("first"), back("second")];
        let locked = BTreeSet::from(["locked".into()]);
        let draw = DrawScene {
            unpickable: Some(&locked),
            ..(&scene).into()
        };
        assert_eq!(pick(draw, &meshes, vp, 0., 0.).as_deref(), Some("inside"));
        assert_eq!(
            capture_pick(draw, &meshes, vp, [0., 0.]),
            Some(("inside".into(), None))
        );
        let hit = surface_pick(draw, &meshes, vp, [0., 0.], |_| false).unwrap();
        assert_eq!(hit.object_id, "first");
        assert!((hit.surface.position[2] - 0.5).abs() < 1e-7);
        assert_eq!(hit.surface.normal, [0., 0., -1.]);
        let hit = surface_pick(draw, &meshes, vp, [0., 0.], |row| row == 2).unwrap();
        assert_eq!(hit.object_id, "second");
    }

    #[test]
    fn surface_pick_uses_current_skin_outside_the_rest_bounds() {
        let mut mesh = triangle([[1., -0.5, 0.5], [1., 0.5, 0.5], [2., -0.5, 0.5]]);
        mesh.skin_joints = Some(vec![[0; 4]; 3]);
        mesh.skin_weights = Some(vec![[1., 0., 0., 0.]; 3]);
        let meshes = BTreeMap::from([("triangle".into(), Arc::new(mesh))]);
        let mut scene = Scene::empty("skinned-surface");
        let mut prop = Object::cube("skin", None);
        prop.mesh = Some("triangle".into());
        scene.objects.push(prop);
        let skin = [Mat4::from_translation(Vec3::new(-1.25, 0., 0.))];
        let draw = DrawScene {
            skin_matrices: &skin,
            skin_ranges: &[(0, 1)],
            ..(&scene).into()
        };
        let hit = surface_pick(draw, &meshes, Mat4::IDENTITY, [0., 0.], |_| false).unwrap();
        assert_eq!(hit.surface.position, [0., 0., 0.5]);
        assert_eq!(hit.surface.normal, [0., 0., -1.]);
    }

    #[test]
    fn surface_pick_uses_visible_lod_and_its_missing_asset_fallback() {
        use rot_scene::component_scene::{Geometry, MeshLodLevel};
        let mut scene = Scene::empty("lod-surface");
        let mut prop = Object::cube("prop", None);
        prop.mesh = Some("quad".into());
        scene.objects.push(prop);
        let at = [0.09, 0.09];
        let mut quad = triangle([[-0.5, -0.5, 0.], [0.5, -0.5, 0.], [-0.5, 0.5, 0.]]);
        quad.vertices.push(rot_assets::Vertex {
            position: [0.5, 0.5, 0.],
            normal: [0., 0., 1.],
        });
        let half = quad.clone();
        quad.indices.extend([1, 3, 2]);
        let mut meshes = BTreeMap::from([
            ("quad".into(), Arc::new(quad)),
            ("half".into(), Arc::new(half)),
        ]);
        let rows =
            rot_scene::MeshLodRows::new(vec![Some(rot_scene::MeshLods::new(&[MeshLodLevel {
                screen_height: 0.3,
                geometry: Geometry::Imported {
                    asset: "half".into(),
                },
            }]))]);
        let draw = DrawScene {
            lod_rows: Some(&rows),
            ..(&scene).into()
        };
        let vp = |distance| {
            Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1., 0.1, 100.)
                * Mat4::look_at_rh(Vec3::new(0., 0., distance), Vec3::ZERO, Vec3::Y)
        };
        assert!(surface_pick(draw, &meshes, vp(1.), at, |_| false).is_some());
        assert!(surface_pick(draw, &meshes, vp(3.), at, |_| false).is_none());
        meshes.remove("half");
        assert!(surface_pick(draw, &meshes, vp(3.), at, |_| false).is_some());
    }
}
