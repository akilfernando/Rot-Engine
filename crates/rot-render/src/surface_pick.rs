//! Shared clipped ray queries for object picking, capture grounding and surface placement.
use super::{mesh_lod, DrawScene};
use glam::{DMat3, DMat4, DVec3, DVec4, Mat4, Vec3};
use rot_assets::{Mesh, Texture};
use rot_scene::decal::Decal;
use std::{collections::BTreeMap, sync::Arc};

type MeshMap = BTreeMap<String, Arc<Mesh>>;
type TextureMap = BTreeMap<String, Arc<Texture>>;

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

/// `pick_seen` without textures: a decal shows over its whole box.
pub(super) fn pick<'a>(
    draw: impl Into<DrawScene<'a>>,
    meshes: &MeshMap,
    view_projection: Mat4,
    x: f32,
    y: f32,
) -> Option<String> {
    pick_seen(draw.into(), meshes, None, view_projection, [x, y])
}

/// The object a click selects.
pub(super) fn pick_seen(
    draw: DrawScene<'_>,
    meshes: &MeshMap,
    textures: Option<&TextureMap>,
    view_projection: Mat4,
    ndc: [f32; 2],
) -> Option<String> {
    let ray = Ray::from_view(view_projection, ndc)?;
    let (surface, decal) = surface_and_decal(draw, meshes, textures, view_projection, ray);
    let canvas = super::world_ui::picked(&draw, view_projection, ray.origin, ray.direction)
        .filter(|(_, distance)| *distance <= surface.map_or(ray.length, |(_, hit)| hit.distance));
    canvas
        .map(|(object, _)| object)
        .or(decal)
        .or(surface.map(|(object, _)| object))
        .map(str::to_owned)
}

/// The object at a point of a captured picture, and the surface there: for a
/// decal, the surface it shows on.
pub(super) fn capture_pick(
    draw: DrawScene<'_>,
    meshes: &MeshMap,
    textures: Option<&TextureMap>,
    view_projection: Mat4,
    ndc: [f32; 2],
) -> Option<(String, Option<SurfacePoint>)> {
    let ray = Ray::from_view(view_projection, ndc)?;
    let (surface, decal) = surface_and_decal(draw, meshes, textures, view_projection, ray);
    let (object, hit) = surface?;
    Some((decal.unwrap_or(object).to_owned(), ray.point(hit)))
}

/// The nearest surface a ray meets, and the decal seen on it. A decal's box
/// is not what it draws: it shows only where that surface lies inside the
/// box, so the boxes themselves stop no ray.
fn surface_and_decal<'a>(
    draw: DrawScene<'a>,
    meshes: &MeshMap,
    textures: Option<&TextureMap>,
    view_projection: Mat4,
    ray: Ray,
) -> (Option<(&'a str, Hit)>, Option<&'a str>) {
    let is_decal = |row: usize| {
        draw.scene.objects[row]
            .material
            .as_deref()
            .is_some_and(Decal::is_material_id)
    };
    let decals = (0..draw.scene.objects.len()).any(is_decal);
    let surface = nearest::<false>(draw, meshes, view_projection, ray, |row| {
        decals && is_decal(row)
    });
    let Some((_, hit)) = surface.filter(|_| decals) else {
        return (surface, None);
    };
    let point = ray.origin + hit.distance * ray.direction;
    let normal = ray.facing(hit);
    let depth = draw_depth(view_projection);
    let top = draw
        .instanced_objects_where(|row, object| {
            is_decal(row) && draw.unpickable.is_none_or(|ids| !ids.contains(&object.id))
        })
        .filter(|(_, (object, matrix))| {
            let material = (object.material.as_deref()).and_then(|id| draw.scene.materials.get(id));
            shows_at(material, textures, matrix.as_dmat4(), point, normal)
        })
        .map(|(row, (object, matrix))| {
            let order = (draw.sprites.zip(object.material.as_deref()))
                .and_then(|(table, material)| table.get(material))
                .map_or(0, |draw| draw.sorting_order);
            (object, order, depth(matrix.w_axis.truncate()), row)
        })
        // As blended draws are sorted: the higher order on top, then the
        // nearer, then the later row.
        .max_by(|a, b| {
            (a.1.cmp(&b.1))
                .then_with(|| b.2.total_cmp(&a.2))
                .then_with(|| a.3.cmp(&b.3))
        });
    (surface, top.map(|(object, ..)| object.id.as_str()))
}

/// How far from the view's eye blended draws are sorted: by the distance, or
/// along the view direction without perspective.
fn draw_depth(view_projection: Mat4) -> impl Fn(Vec3) -> f64 {
    let matrix = view_projection.as_dmat4();
    let perspective = view_projection.row(3).truncate() != Vec3::ZERO;
    // Every ray of a perspective view meets at the eye, where W is 0.
    let eye = matrix.inverse() * DVec4::Z;
    let eye = eye.truncate() / eye.w;
    move |at| {
        let at = at.as_dvec3();
        if perspective {
            at.distance_squared(eye)
        } else {
            matrix.transform_point3(at).z
        }
    }
}

/// The least opacity of a decal that a click takes as seen.
const SEEN: f64 = 0.02;

/// Whether a decal in the box `matrix` shows at a surface point, by what its
/// shader does there. What is not known counts as opaque.
fn shows_at(
    material: Option<&rot_scene::OpaqueMaterial>,
    textures: Option<&TextureMap>,
    matrix: DMat4,
    point: DVec3,
    normal: Option<DVec3>,
) -> bool {
    let Some(inverse) = inverse(matrix) else {
        return false;
    };
    let local = inverse.transform_point3(point);
    if !local.is_finite() || local.abs().max_element() > 0.5 {
        return false;
    }
    let Some(material) = material else {
        return true;
    };
    let [fade, alpha, ..] = (material.shader_parameters.get("decal"))
        .copied()
        .unwrap_or([0.0, 1.0, 0.0, 0.0])
        .map(f64::from);
    let soft = fade.max(0.0001);
    let far = ((local.y + 0.5) / soft).clamp(0.0, 1.0);
    // The shader takes the normal in the box's own space.
    let facing = normal
        .and_then(|normal| (DMat3::from_mat4(matrix).transpose() * normal).try_normalize())
        .map_or(1.0, |normal| normal.y * matrix.determinant().signum());
    let turn = (facing / soft).clamp(0.0, 1.0);
    let texel = (material.shader_textures.first())
        .and_then(|slot| textures?.get(slot.texture.as_deref()?))
        .and_then(|texture| alpha_at(texture, [local.x + 0.5, local.z + 0.5]))
        .unwrap_or(1.0);
    alpha * far * turn * texel >= SEEN
}

/// The alpha of a texture at `uv`, held at its edges and blended between
/// texels. None for a format without plain 8-bit alpha, as the editor's
/// imported Base Color textures have.
fn alpha_at(texture: &Texture, uv: [f64; 2]) -> Option<f64> {
    use rot_assets::TextureFormat::{Rgba8Srgb, Rgba8Unorm};
    if !matches!(texture.format, Rgba8Srgb | Rgba8Unorm) {
        return None;
    }
    let mip = texture.mips.first()?;
    let at = |x: f64, y: f64| {
        let x = x.clamp(0.0, f64::from(mip.width) - 1.0) as usize;
        let y = y.clamp(0.0, f64::from(mip.height) - 1.0) as usize;
        let alpha = mip.bytes.get((y * mip.width as usize + x) * 4 + 3)?;
        Some(f64::from(*alpha) / 255.0)
    };
    let x = uv[0] * f64::from(mip.width) - 0.5;
    let y = uv[1] * f64::from(mip.height) - 0.5;
    let (left, top) = (x.floor(), y.floor());
    let row = |y| {
        let (a, b) = (at(left, y)?, at(left + 1.0, y)?);
        Some(a + (b - a) * (x - left))
    };
    let (a, b) = (row(top)?, row(top + 1.0)?);
    Some(a + (b - a) * (y - top))
}

pub(super) fn surface_pick(
    draw: DrawScene<'_>,
    meshes: &MeshMap,
    view_projection: Mat4,
    ndc: [f32; 2],
    exclude: impl Fn(usize) -> bool,
) -> Option<SurfaceHit> {
    let ray = Ray::from_view(view_projection, ndc)?;
    let (object, hit) = nearest::<true>(draw, meshes, view_projection, ray, exclude)?;
    Some(SurfaceHit {
        object_id: object.to_owned(),
        surface: ray.point(hit)?,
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

    /// The unit normal of `hit`, on the side the ray comes from.
    fn facing(self, hit: Hit) -> Option<DVec3> {
        let normal = hit.normal?.try_normalize()?;
        Some(if normal.dot(self.direction) > 0.0 {
            -normal
        } else {
            normal
        })
    }

    fn point(self, hit: Hit) -> Option<SurfacePoint> {
        Some(SurfacePoint {
            position: (self.origin + hit.distance * self.direction).to_array(),
            normal: self.facing(hit)?.to_array(),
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

/// The nearest pickable row the ray reaches, skipping `exclude`d rows.
fn nearest<'a, const STRICT: bool>(
    draw: DrawScene<'a>,
    meshes: &MeshMap,
    view_projection: Mat4,
    ray: Ray,
    exclude: impl Fn(usize) -> bool,
) -> Option<(&'a str, Hit)> {
    let mut lod = mesh_lod::MeshBoundsCache::new();
    let mut bounds = BTreeMap::new();
    let mut winner = None::<(&str, Hit)>;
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
            length: winner.map_or(ray.length, |(_, hit)| hit.distance),
            ..ray
        };
        let hit = if let Some(mesh) = geometry.mesh {
            if let Some(skin) = skin_palette(draw, row, mesh) {
                let posed = draw.posed(row, mesh);
                let vertices = posed.as_ref().unwrap_or(&mesh.vertices);
                triangles(mesh, limited, double_sided, |index| {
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
                    let mut hit =
                        triangles(mesh, local, double_sided, |index| vertex(vertices, index))?;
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
                let normal = Some(DMat3::from_mat4(inverse).transpose() * face);
                Some(Hit { distance, normal })
            })
        };
        if let Some(hit) = hit {
            if winner.is_none_or(|(_, current)| hit.distance.total_cmp(&current.distance).is_lt()) {
                winner = Some((&object.id, hit));
            }
        }
    }
    winner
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

fn triangles(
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
        normal: Some((b - a).cross(c - a)),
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
            terrain: false,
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

    /// A wall facing the view across its whole picture, and boxes on it that
    /// project along the view direction.
    fn wall_with(decals: &[(&str, f32, Decal)]) -> Scene {
        let mut scene = Scene::empty("decals");
        let mut wall = Object::cube("wall", None);
        wall.transform.translation = [0., 0., 0.8];
        wall.transform.scale = [4., 4., 0.1];
        scene.objects.push(wall);
        for (id, z, decal) in decals {
            let mut object = Object::cube(*id, None);
            object.transform.translation = [0., 0., *z];
            // Turns the box's -Y to the view's +Z, into the wall.
            object.transform.rotation = [-std::f32::consts::FRAC_PI_2, 0., 0.];
            object.transform.scale = decal.size;
            let material = Decal::material_id(id);
            scene.materials.insert(material.clone(), decal.material());
            object.material = Some(material);
            scene.objects.push(object);
        }
        scene
    }

    fn both(
        draw: DrawScene<'_>,
        textures: Option<&TextureMap>,
        vp: Mat4,
        at: [f32; 2],
    ) -> Option<String> {
        let meshes = BTreeMap::new();
        let clicked = pick_seen(draw, &meshes, textures, vp, at);
        let captured = capture_pick(draw, &meshes, textures, vp, at);
        assert_eq!(clicked, captured.as_ref().map(|(id, _)| id.clone()));
        if let Some((_, surface)) = captured {
            // The wall's own surface, whichever decal shows on it.
            let surface = surface.expect("a surface");
            assert!((surface.position[2] - 0.75).abs() < 1e-5, "{surface:?}");
            assert_eq!(surface.normal, [0., 0., -1.]);
        }
        clicked
    }

    #[test]
    fn of_overlapping_decals_the_one_drawn_on_top_is_picked() {
        let vp = Mat4::IDENTITY;
        let decal = Decal {
            size: [0.5, 0.4, 0.5],
            ..Default::default()
        };
        let orders = |list: &[(&str, i32)]| {
            let list = list.iter();
            rot_scene::sprite::SpriteFrame::with_material_orders(
                None,
                list.map(|(id, order)| (Decal::material_id(id), *order))
                    .collect(),
            )
        };
        let picked = |scene: &Scene, list: &[(&str, i32)]| {
            let table = orders(list);
            let draw = DrawScene {
                sprites: table.as_deref(),
                ..scene.into()
            };
            both(draw, None, vp, [0.1, 0.1]).unwrap()
        };
        for ids in [["low", "high"], ["high", "low"]] {
            // The lower one is nearer, which its order outweighs.
            let scene = wall_with(&ids.map(|id| {
                let z = if id == "low" { 0.65 } else { 0.7 };
                (id, z, decal.clone())
            }));
            assert_eq!(picked(&scene, &[("high", 2), ("low", 1)]), "high");
            assert_eq!(picked(&scene, &[("high", 1)]), "high", "over order 0");
            assert_eq!(picked(&scene, &[("low", -1)]), "high", "below order 0");
            // With equal orders the nearer one draws last.
            assert_eq!(picked(&scene, &[]), "low");
        }
        // At one distance too, the later row does.
        let scene = wall_with(&[("a", 0.7, decal.clone()), ("b", 0.7, decal.clone())]);
        assert_eq!(picked(&scene, &[]), "b");
        // A locked decal passes the click to the one under it.
        let locked = BTreeSet::from(["b".to_owned()]);
        let draw = DrawScene {
            unpickable: Some(&locked),
            ..(&scene).into()
        };
        assert_eq!(both(draw, None, vp, [0.1, 0.1]).as_deref(), Some("a"));
    }

    #[test]
    fn nearer_decals_win_by_distance_from_a_perspective_eye() {
        let decal = Decal {
            size: [3.0, 0.9, 3.0],
            ..Default::default()
        };
        // Both boxes reach the wall; `aside` is nearer along the view but
        // farther from the eye.
        let mut scene = wall_with(&[("middle", 0.7, decal.clone()), ("aside", 0.65, decal)]);
        scene.objects[2].transform.translation[0] = 1.2;
        let view = Mat4::look_at_rh(Vec3::new(0., 0., -1.), Vec3::Z, Vec3::Y);
        let vp = Mat4::perspective_rh(1.2, 1.0, 0.1, 10.0) * view;
        let at = |vp: Mat4| {
            let ndc = vp.project_point3(Vec3::new(0.2, 0., 0.75));
            both((&scene).into(), None, vp, [ndc.x, ndc.y])
        };
        assert_eq!(at(vp).as_deref(), Some("middle"));
        let flat = Mat4::orthographic_rh(-2., 2., -2., 2., 0.1, 10.0) * view;
        assert_eq!(at(flat).as_deref(), Some("aside"));
    }

    #[test]
    fn a_decal_that_is_clear_at_the_point_is_passed_over() {
        let vp = Mat4::IDENTITY;
        // Opaque on the left half, clear on the right.
        let texture = Texture {
            role: rot_assets::TextureRole::BaseColor,
            format: rot_assets::TextureFormat::Rgba8Srgb,
            width: 4,
            height: 1,
            mips: vec![rot_assets::TextureMip {
                width: 4,
                height: 1,
                bytes: [255, 255, 0, 0].map(|alpha| [200, 20, 20, alpha]).concat(),
            }],
            sampling: Default::default(),
        };
        let textures = BTreeMap::from([("half".to_owned(), Arc::new(texture))]);
        let half = Decal {
            texture: Some("half".into()),
            size: [0.8, 0.4, 0.8],
            ..Default::default()
        };
        let under = Decal {
            size: [0.4, 0.4, 0.4],
            ..Default::default()
        };
        // The half one is nearer, so it is on top where it shows.
        let scene = wall_with(&[("half", 0.65, half.clone()), ("under", 0.7, under)]);
        let at = |x| both((&scene).into(), Some(&textures), vp, [x, 0.]).unwrap();
        assert_eq!(at(-0.1), "half");
        assert_eq!(at(0.1), "under");
        assert_eq!(at(0.3), "wall");
        // Without the texture at hand the whole box counts.
        let unread = both((&scene).into(), None, vp, [0.3, 0.]);
        assert_eq!(unread.as_deref(), Some("half"));

        // A Color without alpha shows nothing, and neither does the back.
        let clear = Decal {
            color: [1., 1., 1., 0.],
            texture: None,
            ..half.clone()
        };
        let mut scene = wall_with(&[("clear", 0.7, clear), ("back", 0.7, half)]);
        scene.objects[2].transform.rotation = [std::f32::consts::FRAC_PI_2, 0., 0.];
        let seen = both((&scene).into(), Some(&textures), vp, [-0.1, 0.]);
        assert_eq!(seen.as_deref(), Some("wall"));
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
            capture_pick(draw, &meshes, None, vp, [0., 0.]),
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
