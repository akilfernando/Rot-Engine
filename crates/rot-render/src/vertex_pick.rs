//! Screen-space vertex queries for vertex-to-vertex snapping in the Scene view.
//!
//! Only ordinary mesh rows take part: built-in and imported meshes at the
//! level of detail on screen, the default cube's eight corners and sprite
//! quads. Foliage instances, skinned meshes, tilemaps and decals are left out
//! here; the component preview also leaves out water.
use super::{mesh_lod, DrawScene};
use eframe::egui;
use glam::{DVec3, Mat4, Vec3, Vec4};
use rot_assets::Mesh;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

type MeshMap = BTreeMap<String, Arc<Mesh>>;

/// A vertex found near a screen point.
#[derive(Clone, Debug, PartialEq)]
pub struct VertexHit {
    pub object_id: String,
    pub row: usize,
    pub position: [f64; 3],
}

/// Per-mesh facts kept between queries, so a pointer move over many rows
/// skips those whose projected bounds miss the radius without rereading them.
/// It holds each mesh it has seen, so a replaced mesh never reuses an entry.
#[derive(Default)]
pub struct VertexCache {
    meshes: HashMap<usize, (Arc<Mesh>, MeshFacts)>,
}

#[derive(Clone, Copy)]
struct MeshFacts {
    bounds: Option<[Vec3; 2]>,
    /// Every vertex is used by a triangle, so the vertex list can be walked
    /// directly instead of the index list.
    all_indexed: bool,
}

impl VertexCache {
    fn facts(&mut self, mesh: &Arc<Mesh>) -> MeshFacts {
        self.meshes
            .entry(Arc::as_ptr(mesh) as usize)
            .or_insert_with(|| (Arc::clone(mesh), MeshFacts::of(mesh)))
            .1
    }
}

impl MeshFacts {
    fn of(mesh: &Mesh) -> Self {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        let mut used = vec![false; mesh.vertices.len()];
        for &index in &mesh.indices {
            if let Some(slot) = used.get_mut(index as usize) {
                if !*slot {
                    *slot = true;
                    let point = Vec3::from(mesh.vertices[index as usize].position);
                    lo = lo.min(point);
                    hi = hi.max(point);
                }
            }
        }
        Self {
            bounds: (lo.is_finite() && hi.is_finite()).then_some([lo, hi]),
            all_indexed: used.iter().all(|used| *used),
        }
    }
}

const CUBE_CORNERS: [Vec3; 8] = [
    Vec3::new(-0.5, -0.5, -0.5),
    Vec3::new(0.5, -0.5, -0.5),
    Vec3::new(-0.5, 0.5, -0.5),
    Vec3::new(0.5, 0.5, -0.5),
    Vec3::new(-0.5, -0.5, 0.5),
    Vec3::new(0.5, -0.5, 0.5),
    Vec3::new(-0.5, 0.5, 0.5),
    Vec3::new(0.5, 0.5, 0.5),
];

/// Maps clip space to points in the viewport and keeps the nearest vertex
/// within the radius. Among vertices at the same spot, the nearer one wins.
#[derive(Clone, Copy)]
pub(super) struct Screen {
    rect: egui::Rect,
    point: egui::Pos2,
    radius_sq: f32,
}

impl Screen {
    pub(super) fn new(rect: egui::Rect, point: egui::Pos2, radius: f32) -> Option<Self> {
        (rect.is_finite() && rect.is_positive() && radius.is_finite() && radius >= 0.0).then_some(
            Self {
                rect,
                point,
                radius_sq: radius * radius,
            },
        )
    }

    fn position(self, clip: Vec4) -> egui::Pos2 {
        egui::pos2(
            self.rect.left() + (clip.x / clip.w + 1.0) * 0.5 * self.rect.width(),
            self.rect.top() + (1.0 - clip.y / clip.w) * 0.5 * self.rect.height(),
        )
    }

    /// Squared distance and depth of a visible clip-space point within the radius.
    fn score(self, clip: Vec4) -> Option<(f32, f32)> {
        if !clip.is_finite()
            || clip.w <= f32::EPSILON
            || clip.z < 0.0
            || clip.z > clip.w
            || clip.x.abs() > clip.w
            || clip.y.abs() > clip.w
        {
            return None;
        }
        let distance = self.position(clip).distance_sq(self.point);
        (distance <= self.radius_sq).then_some((distance, clip.z / clip.w))
    }

    /// Whether the projected box of `corners` can hold a vertex within the radius.
    fn may_reach(self, clip_from_local: Mat4, [lo, hi]: [Vec3; 2]) -> bool {
        let mut min = egui::pos2(f32::INFINITY, f32::INFINITY);
        let mut max = egui::pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut behind = 0;
        for index in 0..8 {
            let corner = Vec3::new(
                if index & 1 == 0 { lo.x } else { hi.x },
                if index & 2 == 0 { lo.y } else { hi.y },
                if index & 4 == 0 { lo.z } else { hi.z },
            );
            let clip = clip_from_local * corner.extend(1.0);
            if !clip.is_finite() {
                return true;
            }
            if clip.w <= f32::EPSILON {
                behind += 1;
                continue;
            }
            let at = self.position(clip);
            min = min.min(at);
            max = max.max(at);
        }
        match behind {
            8 => false,
            // Part of the box is behind the camera: its projection is unbounded.
            1..=7 => true,
            _ => {
                let nearest = self.point.clamp(min, max);
                nearest.distance_sq(self.point) <= self.radius_sq
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Best<T> {
    distance: f32,
    depth: f32,
    item: T,
}

/// Two candidates this close on screen (in points squared) count as the
/// same spot, such as a box's front and back corners in an orthographic view.
const SAME_SPOT: f32 = 1e-3;

fn keep<T>(best: &mut Option<Best<T>>, (distance, depth): (f32, f32), item: T) {
    let better = best.as_ref().is_none_or(|current| {
        distance < current.distance - SAME_SPOT
            || distance <= current.distance + SAME_SPOT && depth < current.depth
    });
    if better {
        *best = Some(Best {
            distance,
            depth,
            item,
        });
    }
}

/// Whether a draw row's vertices can be snapped: an ordinary, unskinned mesh
/// row that is not a decal box or a generated tilemap mesh.
fn eligible(draw: DrawScene<'_>, row: usize) -> bool {
    let object = &draw.scene.objects[row];
    row < draw.first_foliage()
        && draw.skin_ranges.get(row).is_none_or(|range| range.1 == 0)
        && !object
            .material
            .as_deref()
            .is_some_and(rot_scene::decal::Decal::is_material_id)
        && !object
            .mesh
            .as_deref()
            .is_some_and(|id| draw.generated.get(id).is_some())
}

fn row_matrix(draw: DrawScene<'_>, row: usize) -> Mat4 {
    draw.row_matrix(row)
}

/// Calls `visit` with each displayed local vertex of a row: the mesh at the
/// level of detail on screen, or the cube's corners.
/// `posed` holds its vertices while it plays a blend shape.
fn for_each_local(
    mesh: Option<&Arc<Mesh>>,
    posed: Option<&[rot_assets::Vertex]>,
    all_indexed: bool,
    mut visit: impl FnMut(Vec3),
) {
    match mesh {
        None => CUBE_CORNERS.into_iter().for_each(visit),
        Some(mesh) if all_indexed => {
            for vertex in posed.unwrap_or(&mesh.vertices) {
                visit(Vec3::from(vertex.position));
            }
        }
        Some(mesh) => {
            let vertices = posed.unwrap_or(&mesh.vertices);
            for &index in &mesh.indices {
                if let Some(vertex) = vertices.get(index as usize) {
                    visit(Vec3::from(vertex.position));
                }
            }
        }
    }
}

/// World positions of the displayed vertices of the eligible rows in `rows`.
pub(super) fn vertices(
    draw: DrawScene<'_>,
    meshes: &MeshMap,
    view_projection: Mat4,
    rows: impl Iterator<Item = usize>,
    include: impl Fn(usize) -> bool,
    cache: &mut VertexCache,
) -> Vec<(usize, DVec3)> {
    let mut lod = mesh_lod::MeshBoundsCache::new();
    let mut out = Vec::new();
    for row in rows {
        if row >= draw.scene.objects.len() || !include(row) || !eligible(draw, row) {
            continue;
        }
        let object = &draw.scene.objects[row];
        let matrix = row_matrix(draw, row);
        let (geometry, _) =
            draw.geometry_at(row, object, matrix, meshes, view_projection, &mut lod);
        let all_indexed = geometry
            .mesh
            .is_none_or(|mesh| cache.facts(mesh).all_indexed);
        let world = matrix.as_dmat4();
        let posed = geometry.mesh.and_then(|mesh| draw.posed(row, mesh));
        for_each_local(geometry.mesh, posed.as_deref(), all_indexed, |point| {
            let point = world.transform_point3(point.as_dvec3());
            if point.is_finite() {
                out.push((row, point));
            }
        });
    }
    out
}

/// The index in `points` of the visible point nearest `screen`'s point.
pub(super) fn nearest_point(
    points: &[(usize, DVec3)],
    view_projection: Mat4,
    screen: Screen,
) -> Option<usize> {
    let mut best = None;
    for (index, (_, point)) in points.iter().enumerate() {
        if let Some(score) = screen.score(view_projection * point.as_vec3().extend(1.0)) {
            keep(&mut best, score, index);
        }
    }
    best.map(|best| best.item)
}

/// The displayed vertex nearest `screen`'s point over the eligible rows that
/// `include` accepts, skipping rows whose projected bounds miss the radius.
pub(super) fn nearest_vertex(
    draw: DrawScene<'_>,
    meshes: &MeshMap,
    view_projection: Mat4,
    screen: Screen,
    include: impl Fn(usize) -> bool,
    cache: &mut VertexCache,
) -> Option<VertexHit> {
    let mut lod = mesh_lod::MeshBoundsCache::new();
    let mut best = None::<Best<(usize, Vec3)>>;
    for row in 0..draw.first_foliage() {
        if !include(row) || !eligible(draw, row) {
            continue;
        }
        let object = &draw.scene.objects[row];
        let matrix = row_matrix(draw, row);
        let (geometry, _) =
            draw.geometry_at(row, object, matrix, meshes, view_projection, &mut lod);
        let facts = geometry.mesh.map(|mesh| cache.facts(mesh));
        let bounds = match facts {
            None => Some([Vec3::splat(-0.5), Vec3::splat(0.5)]),
            Some(facts) => facts.bounds.map(|[lo, hi]| {
                let pad = geometry.mesh.map_or(Vec3::ZERO, |mesh| {
                    crate::shape_gpu::pad(mesh, draw.shape_weights(row))
                });
                [lo - pad, hi + pad]
            }),
        };
        let clip_from_local = view_projection * matrix;
        if !bounds.is_some_and(|bounds| screen.may_reach(clip_from_local, bounds)) {
            continue;
        }
        let all_indexed = facts.is_none_or(|facts| facts.all_indexed);
        let posed = geometry.mesh.and_then(|mesh| draw.posed(row, mesh));
        for_each_local(geometry.mesh, posed.as_deref(), all_indexed, |point| {
            if let Some(score) = screen.score(clip_from_local * point.extend(1.0)) {
                keep(&mut best, score, (row, point));
            }
        });
    }
    let (row, local) = best?.item;
    let position = row_matrix(draw, row)
        .as_dmat4()
        .transform_point3(local.as_dvec3());
    position.is_finite().then(|| VertexHit {
        object_id: draw.scene.objects[row].id.clone(),
        row,
        position: position.to_array(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model;
    use rot_scene::{Object, Scene};

    fn view() -> (Mat4, egui::Rect) {
        // An 800-point square showing x and y in [-4, 4], looking down -z.
        let view = Mat4::look_at_rh(Vec3::new(0., 0., 8.), Vec3::ZERO, Vec3::Y);
        let projection = Mat4::orthographic_rh(-4., 4., -4., 4., 0.01, 20.);
        (
            projection * view,
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 800.)),
        )
    }

    fn at(rect: egui::Rect, x: f32, y: f32) -> egui::Pos2 {
        egui::pos2(
            rect.left() + (x / 4. + 1.) * 0.5 * rect.width(),
            rect.top() + (1. - y / 4.) * 0.5 * rect.height(),
        )
    }

    fn quad_mesh(corner: [f32; 3]) -> Mesh {
        let vertex = |position| rot_assets::Vertex {
            position,
            normal: [0., 0., 1.],
        };
        Mesh {
            vertices: vec![
                vertex([-0.5, -0.5, 0.]),
                vertex([0.5, -0.5, 0.]),
                vertex(corner),
                vertex([-0.5, 0.5, 0.]),
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            texcoords: None,
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        }
    }

    fn query(
        draw: DrawScene<'_>,
        meshes: &MeshMap,
        point: egui::Pos2,
        include: impl Fn(usize) -> bool,
    ) -> Option<VertexHit> {
        let (vp, rect) = view();
        nearest_vertex(
            draw,
            meshes,
            vp,
            Screen::new(rect, point, 12.).unwrap(),
            include,
            &mut VertexCache::default(),
        )
    }

    #[test]
    fn a_cube_corner_and_an_imported_vertex_are_found_inside_the_radius_only() {
        let mut scene = Scene::empty("vertices");
        let mut cube = Object::cube("cube", None);
        cube.transform.translation = [-2., 0., 0.];
        cube.transform.rotation = [0., 0., 0.3];
        cube.transform.scale = [1.5, 1., 1.];
        let mut imported = Object::cube("imported", None);
        imported.mesh = Some("quad".into());
        imported.transform.translation = [2., 0., 0.];
        scene.objects = vec![cube, imported];
        let meshes = MeshMap::from([("quad".into(), Arc::new(quad_mesh([0.7, 0.9, 0.])))]);
        let (_, rect) = view();
        let corner = model(&scene.objects[0])
            .as_dmat4()
            .transform_point3(DVec3::new(0.5, 0.5, 0.5));
        let screen = at(rect, corner.x as f32, corner.y as f32);
        // Eleven points away finds it, thirteen does not.
        let hit = query(
            (&scene).into(),
            &meshes,
            screen + egui::vec2(11., 0.),
            |_| true,
        )
        .unwrap();
        assert_eq!((hit.object_id.as_str(), hit.row), ("cube", 0));
        assert!(DVec3::from_array(hit.position).abs_diff_eq(corner, 1e-5));
        assert!(query(
            (&scene).into(),
            &meshes,
            screen + egui::vec2(13., 0.),
            |_| true
        )
        .is_none());
        // The odd vertex of the imported quad, not a corner of a unit box.
        let vertex = DVec3::new(2.7, 0.9, 0.);
        let screen = at(rect, 2.7, 0.9);
        let hit = query(
            (&scene).into(),
            &meshes,
            screen + egui::vec2(0., 8.),
            |_| true,
        )
        .unwrap();
        assert_eq!(hit.object_id, "imported");
        assert!(DVec3::from_array(hit.position).abs_diff_eq(vertex, 1e-6));
        assert!(query(
            (&scene).into(),
            &meshes,
            screen + egui::vec2(0., 12.5),
            |_| true
        )
        .is_none());
        // The caller's exclusion is respected.
        assert!(query((&scene).into(), &meshes, screen, |row| row != 1).is_none());
        // The cached vertex list of a row gives the same position.
        let (vp, _) = view();
        let points = vertices(
            (&scene).into(),
            &meshes,
            vp,
            [1].into_iter(),
            |_| true,
            &mut VertexCache::default(),
        );
        assert_eq!(points.len(), 4);
        let nearest = nearest_point(&points, vp, Screen::new(rect, screen, 12.).unwrap()).unwrap();
        assert!(points[nearest].1.abs_diff_eq(vertex, 1e-6));
    }

    #[test]
    fn decal_tilemap_skinned_and_foliage_rows_are_skipped() {
        let meshes = MeshMap::new();
        let (_, rect) = view();
        let point = at(rect, 0.5, 0.5);
        let scene_with = |edit: &dyn Fn(&mut Object)| {
            let mut scene = Scene::empty("skipped");
            let mut cube = Object::cube("only", None);
            edit(&mut cube);
            scene.objects.push(cube);
            scene
        };
        let plain = scene_with(&|_| {});
        assert!(query((&plain).into(), &meshes, point, |_| true).is_some());
        let decal = scene_with(&|object| {
            object.material = Some(rot_scene::decal::Decal::material_id("d"));
        });
        assert!(query((&decal).into(), &meshes, point, |_| true).is_none());
        let skinned = DrawScene {
            skin_ranges: &[(0, 1)],
            skin_matrices: &[Mat4::IDENTITY],
            ..(&plain).into()
        };
        assert!(query(skinned, &meshes, point, |_| true).is_none());
        let tile = scene_with(&|object| object.mesh = Some("tiles".into()));
        let generated = rot_scene::tilemap::GeneratedMeshes::new(BTreeMap::from([(
            "tiles".to_owned(),
            Arc::new(quad_mesh([0.5, 0.5, 0.])),
        )]));
        let tiles = DrawScene {
            generated: &generated,
            ..(&tile).into()
        };
        assert!(query(tiles, &meshes, point, |_| true).is_none());
        // A foliage group is the last row; its plants are never offered.
        let foliage = [rot_scene::foliage::FoliageRow::default()];
        let planted = DrawScene {
            foliage: &foliage,
            ..(&plain).into()
        };
        assert!(query(planted, &meshes, point, |_| true).is_none());
    }

    #[test]
    fn the_scene_view_offers_sprites_and_meshes_but_not_water_or_decals() {
        use rot_scene::component_scene::{
            Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
        };
        let mut scene =
            ComponentScene::from_legacy(&rot_scene::Session::new(Scene::empty("kinds")).unwrap())
                .unwrap();
        let node = |id: &str, x: f32, kind: Component| ObjectNode {
            id: id.into(),
            name: id.into(),
            parent: None,
            enabled: true,
            transform: rot_scene::Transform {
                translation: [x, 0., 0.],
                ..Default::default()
            },
            components: vec![ComponentInstance {
                id: format!("{id}-part"),
                enabled: true,
                kind,
            }],
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
        };
        scene.objects = vec![
            node(
                "box",
                -2.,
                Component::MeshRenderer {
                    geometry: Geometry::Cube,
                    tint: [1.; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            ),
            node(
                "sprite",
                0.,
                Component::SpriteRenderer(rot_scene::sprite::SpriteRenderer::default()),
            ),
            node(
                "pond",
                2.,
                Component::Water(rot_scene::water::Water::default()),
            ),
            node(
                "decal",
                3.,
                Component::Decal(rot_scene::decal::Decal::default()),
            ),
        ];
        let preview = super::super::component_preview::project(&scene).unwrap();
        let ids = |rows: &[(usize, DVec3)]| {
            let mut ids: Vec<_> = rows
                .iter()
                .map(|(row, _)| preview.scene().objects[*row].id.as_str())
                .collect();
            ids.dedup();
            ids
        };
        let (_, rect) = view();
        let view = Mat4::look_at_rh(Vec3::new(0., 0., 8.), Vec3::ZERO, Vec3::Y);
        let projection = Mat4::orthographic_rh(-4., 4., -4., 4., 0.01, 20.);
        let matrices = (view.to_cols_array_2d(), projection.to_cols_array_2d());
        let rows = 0..preview.scene().objects.len();
        let points =
            preview.snap_vertices(&MeshMap::new(), matrices, rows, &mut VertexCache::default());
        assert_eq!(ids(&points), ["box", "sprite"]);
        // A water corner is not offered even with the pointer on it.
        let pond = preview
            .scene()
            .objects
            .iter()
            .position(|object| object.id == "pond")
            .unwrap();
        let corner = preview.draw_matrices()[pond].transform_point3(Vec3::new(0.5, 0., 0.5));
        assert!(preview
            .vertex_at(
                &MeshMap::new(),
                matrices,
                rect,
                at(rect, corner.x, corner.y),
                12.,
                |row| row == pond,
                &mut VertexCache::default(),
            )
            .is_none());
    }

    #[test]
    fn rows_beside_the_pointer_are_culled_by_their_projected_bounds() {
        let mut scene = Scene::empty("cull");
        let mut far = Object::cube("far", None);
        far.mesh = Some("quad".into());
        far.transform.translation = [3., 3., 0.];
        scene.objects.push(far);
        let meshes = MeshMap::from([("quad".into(), Arc::new(quad_mesh([0.5, 0.5, 0.])))]);
        let (vp, rect) = view();
        let screen = Screen::new(rect, at(rect, -3., -3.), 12.).unwrap();
        let clip_from_local = vp * row_matrix((&scene).into(), 0);
        let facts = MeshFacts::of(&meshes["quad"]);
        assert!(facts.all_indexed);
        assert!(!screen.may_reach(clip_from_local, facts.bounds.unwrap()));
        let near = Screen::new(rect, at(rect, 3.55, 3.5), 12.).unwrap();
        assert!(near.may_reach(clip_from_local, facts.bounds.unwrap()));
    }
}
