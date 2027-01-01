//! Stateless, conservative color-pass occlusion using current-frame
//! occluders: built-in cubes by their box, and other small opaque meshes
//! by the triangles the color pass draws.
use std::{
    cell::RefCell,
    ops::Range,
    sync::{Arc, OnceLock},
};

use glam::{Mat4, Vec2, Vec3, Vec4};
use rot_scene::AlphaMode;

use super::{DrawGroup, Instance, SharedResources};

const SIDE: usize = 64;
const LEVELS: usize = SIDE.ilog2() as usize + 1;
const CELLS: usize = SIDE * SIDE * 4 / 3;
const DEPTH_SLOP: f32 = 0.0001;
const SEEDS: usize = 8;
const SAMPLES_PER_BATCH: usize = 32;
const LARGE_SCENE_INSTANCES: usize = 4096;
const CHEAP_MESH_INDICES: u32 = 512;
const CHEAP_INSTANCE_BUDGET: usize = 256;
const CUBE: [Vec3; 2] = [Vec3::splat(-0.5), Vec3::splat(0.5)];
/// The most triangles a mesh may have and still hide things.
const MESH_TRIANGLES: usize = 256;

thread_local! {
    /// Working space for one mesh occluder, reused across frames.
    static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch::default());
}

pub(super) fn enabled_from_env() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("ROT_DISABLE_OCCLUSION").as_deref() != Ok("1"))
}

/// No neighbouring triangle across an edge.
const NONE: u16 = u16::MAX;

/// What the stage keeps of a mesh with at most `MESH_TRIANGLES` triangles,
/// built once when the mesh is uploaded: its distinct corner positions,
/// its triangles as indices into them, and across each triangle edge the
/// one other triangle sharing it in the opposite direction, if any.
pub(super) struct Occluder {
    positions: Box<[Vec3]>,
    triangles: Box<[[u16; 3]]>,
    /// Edge `i` of a triangle runs from its corner `i` to corner `i + 1`.
    neighbours: Box<[[u16; 3]]>,
}

impl Occluder {
    /// None for a mesh with no triangles, more than `MESH_TRIANGLES`, or
    /// skinning data: it never hides anything.
    pub fn new(mesh: &rot_assets::Mesh) -> Option<Arc<Self>> {
        let count = mesh.indices.len() / 3;
        if count == 0
            || count > MESH_TRIANGLES
            || !mesh.indices.len().is_multiple_of(3)
            || mesh.skin_joints.is_some()
            || mesh.skin_weights.is_some()
        {
            return None;
        }
        // Corners with the same position are one: the color pass projects
        // them to the same point, so the triangles meet without a crack.
        let bits = |index: u32| {
            let vertex = mesh.vertices.get(index as usize)?;
            Some(vertex.position.map(f32::to_bits))
        };
        let mut distinct = mesh
            .indices
            .iter()
            .map(|&index| bits(index))
            .collect::<Option<Vec<_>>>()?;
        distinct.sort_unstable();
        distinct.dedup();
        // At most 768 distinct corners, so each index fits in a u16.
        let corner = |index: u32| distinct.binary_search(&bits(index).unwrap()).unwrap() as u16;
        let triangles: Box<[[u16; 3]]> = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|triangle| [0, 1, 2].map(|i| corner(triangle[i])))
            .collect();
        // Every edge as (low corner, high corner, triangle, edge, forward).
        let mut edges = Vec::with_capacity(triangles.len() * 3);
        for (t, triangle) in triangles.iter().enumerate() {
            for e in 0..3 {
                let (a, b) = (triangle[e], triangle[(e + 1) % 3]);
                edges.push((a.min(b), a.max(b), t as u16, e, a < b));
            }
        }
        edges.sort_unstable();
        let mut neighbours = vec![[NONE; 3]; triangles.len()].into_boxed_slice();
        for group in edges.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
            // Exactly two triangles, running the edge in opposite
            // directions: a consistently wound surface continues across.
            if let [first, second] = group {
                if first.0 != first.1 && first.4 != second.4 && first.2 != second.2 {
                    neighbours[usize::from(first.2)][first.3] = second.2;
                    neighbours[usize::from(second.2)][second.3] = first.2;
                }
            }
        }
        Some(Arc::new(Self {
            positions: distinct
                .into_iter()
                .map(|bits| Vec3::from(bits.map(f32::from_bits)))
                .collect(),
            triangles,
            neighbours,
        }))
    }

    /// Heap bytes held for the mesh.
    #[cfg(test)]
    fn bytes(&self) -> usize {
        size_of_val(&*self.positions)
            + size_of_val(&*self.triangles)
            + size_of_val(&*self.neighbours)
    }
}

/// Per-frame working space for stamping one mesh.
#[derive(Default)]
struct Scratch {
    projected: Vec<Option<Vec3>>,
    /// Per triangle: 1 or -1 when the color pass draws it (the sign of its
    /// screen area), 0 when it does not or it cannot be projected.
    facing: Vec<i8>,
    /// Per level-0 cell: a drawn triangle holds the cell's center.
    inside: Vec<bool>,
    /// Per level-0 cell: an edge of the drawn surface crosses the cell.
    blocked: Vec<bool>,
    /// Per level-0 cell: the farthest depth of any drawn triangle near it.
    far: Vec<f32>,
}

/// A large apparent extent nominates an extra instance from a dense batch.
/// This is only a hint for exact projection and opacity checks in prepare.
#[derive(Clone, Default)]
pub(super) struct Hint {
    score: f32,
    index: usize,
}

impl Hint {
    pub fn consider(&mut self, score: f32, index: usize) {
        if score > self.score && score.is_finite() {
            *self = Self { score, index };
        }
    }

    fn index(&self) -> Option<usize> {
        (self.score > 0.).then_some(self.index)
    }
}

#[derive(Default)]
pub(super) struct ColorRanges {
    overrides: Vec<Option<Range<u32>>>,
    pub appended: Vec<Instance>,
    pub appended_sources: Vec<u32>,
    pub candidates: usize,
    pub culled: usize,
    /// The stage's CPU time, when it ran.
    pub cpu_us: Option<f64>,
    /// Each hidden instance as its group and its index in the group.
    #[cfg(test)]
    hidden: Vec<(usize, usize)>,
}

impl ColorRanges {
    pub fn range(&self, index: usize, group: &DrawGroup) -> Range<u32> {
        self.overrides
            .get(index)
            .and_then(Option::as_ref)
            .unwrap_or(&group.visible_range)
            .clone()
    }
}

struct Projection {
    camera: Mat4,
    absolute_camera: Mat4,
    /// Two physical pixels cover sample placement and rasterization rounding.
    margin: Vec2,
}

impl Projection {
    fn corners(&self, instance: &Instance, bounds: [Vec3; 2]) -> Option<[Vec3; 8]> {
        self.corners_of(Mat4::from_cols_array_2d(&instance.model), bounds)
    }

    /// The corners of a box around the instance's rest bounds padded by
    /// `pad` metres on each world axis, for a material that moves vertices.
    fn padded_corners(
        &self,
        instance: &Instance,
        bounds: [Vec3; 2],
        pad: f32,
    ) -> Option<[Vec3; 8]> {
        let model = Mat4::from_cols_array_2d(&instance.model);
        let (center, extents) = crate::frustum::world_aabb(
            model,
            (bounds[0] + bounds[1]) * 0.5,
            (bounds[1] - bounds[0]) * 0.5,
        );
        let extents = extents + Vec3::splat(pad);
        self.corners_of(Mat4::IDENTITY, [center - extents, center + extents])
    }

    fn corners_of(&self, model: Mat4, bounds: [Vec3; 2]) -> Option<[Vec3; 8]> {
        let error = self.error(model, bounds);
        let mut projected = [Vec3::ZERO; 8];
        for (i, point) in projected.iter_mut().enumerate() {
            let local = Vec3::new(bounds[i & 1].x, bounds[i >> 1 & 1].y, bounds[i >> 2 & 1].z);
            *point = self.point(model, local, error)?;
        }
        Some(projected)
    }

    /// A bound on the clip-space error of any point inside `bounds`.
    fn error(&self, model: Mat4, bounds: [Vec3; 2]) -> Vec4 {
        let absolute_local = bounds[0].abs().max(bounds[1].abs()).extend(1.);
        let absolute_model = Mat4::from_cols(
            model.x_axis.abs(),
            model.y_axis.abs(),
            model.z_axis.abs(),
            model.w_axis.abs(),
        );
        // Bound f32 differences from rearranged/fused shader dot products and
        // cancellation in the world and clip transforms. The screen/depth
        // expansion in `point` covers this error only for well-conditioned
        // points.
        let magnitude =
            self.absolute_camera * (absolute_model * absolute_local).truncate().extend(1.);
        magnitude * 4e-6
    }

    /// One local point in normalized device coordinates, or None when it
    /// cannot be projected safely: behind or too near the camera, beyond
    /// the depth range, far off screen, or with too much rounding error.
    fn point(&self, model: Mat4, local: Vec3, error: Vec4) -> Option<Vec3> {
        // Match the built-in vertex shader's two transforms and .xyz.
        let clip = self.camera * (model * local.extend(1.)).truncate().extend(1.);
        if !clip.is_finite() || clip.w < 1e-4 {
            return None;
        }
        let point = clip.truncate() / clip.w;
        if point.z <= DEPTH_SLOP || point.z >= 1. - DEPTH_SLOP {
            return None;
        }
        // Extreme offscreen projections could make edge tests ill-conditioned.
        if point.x.abs().max(point.y.abs()) > 8. {
            return None;
        }
        let projected_error = error.truncate() + point.abs() * error.w;
        let tolerance = self.margin.extend(DEPTH_SLOP) * (0.25 * (clip.w - error.w));
        projected_error.cmple(tolerance).all().then_some(point)
    }
}

fn bounds(points: &[Vec3; 8]) -> [Vec3; 2] {
    points
        .iter()
        .fold([points[0]; 2], |[low, high], &p| [low.min(p), high.max(p)])
}

/// Also true for a Foliage plant swaying in the wind: the vertex stage
/// moves it outside its rest bounds.
fn selected_or_skinned(instance: &Instance) -> bool {
    instance.color[3] < -0.5
        || instance.base_color[3] != 0.
        || instance.response[3] != 0.
        || instance.normal[1][3].to_bits() != 0
        || instance.pbr_maps[3] != -1.
}

enum Shape<'a> {
    /// A built-in cube, by its projected corners.
    Cube { corners: [Vec3; 8], far_depth: f32 },
    /// Another mesh, by the triangles the color pass draws.
    Mesh {
        model: Mat4,
        occluder: &'a Occluder,
        error: Vec4,
        double_sided: bool,
    },
}

struct Seed<'a> {
    area: f32,
    shape: Shape<'a>,
}

/// The triangles and bounds of a group's mesh when it may hide things.
fn mesh_occluder<'a>(group: &DrawGroup, mesh: MeshView<'a>) -> Option<(&'a Occluder, [Vec3; 2])> {
    // A material with a `position` function draws back faces with no
    // depth test (material_shader::surface_shader_moves_position). Its
    // name alone rules a shader out, so no frame parses one.
    let positioned = || {
        group
            .binding
            .surface
            .as_deref()
            .is_some_and(|source| source.contains("position"))
    };
    if mesh.skinned || positioned() {
        return None;
    }
    Some((mesh.occluder?, mesh.bounds))
}

fn discover<'a>(
    projection: &Projection,
    groups: &[DrawGroup],
    mesh_of: &impl Fn(&DrawGroup) -> MeshView<'a>,
) -> Vec<Seed<'a>> {
    let mut seeds = Vec::<Seed>::new();
    for group in groups {
        // Only opaque geometry hides anything, and only while its material
        // leaves the vertices where they are and it draws every pixel.
        if group.alpha_mode != AlphaMode::Opaque
            || group.fade.is_shared()
            || crate::shadow_gpu::vertex_pad(group) > 0.0
        {
            continue;
        }
        // Built-in cubes keep their box stamp; other meshes need the
        // triangles kept for them.
        let mesh = if group.key.is_none() && group.primitive.is_none() {
            None
        } else {
            let Some(mesh) = mesh_occluder(group, mesh_of(group)) else {
                continue;
            };
            Some(mesh)
        };
        let count = group.visible_range.len();
        let samples = count.min(SAMPLES_PER_BATCH);
        let hint = group
            .occluder_hint
            .index()
            .filter(|&index| samples < count && index < count);
        let regular = (0..samples)
            .map(|sample| sample * count / samples)
            .filter(|&index| Some(index) != hint);
        for index in hint.into_iter().chain(regular) {
            let instance = &group.instances[index];
            if selected_or_skinned(instance) {
                continue;
            }
            let model = Mat4::from_cols_array_2d(&instance.model);
            let determinant = model.determinant();
            if !determinant.is_finite() || determinant <= 1e-7 {
                continue;
            }
            let Some(corners) = projection.corners(instance, mesh.map_or(CUBE, |(_, b)| b)) else {
                continue;
            };
            let [low, high] = bounds(&corners);
            let span = high.min(Vec3::ONE) - low.max(-Vec3::ONE);
            let area = span.x.max(0.) * span.y.max(0.);
            // Skip small objects before building any hierarchy in open scenes.
            if area < 0.1 || (seeds.len() == SEEDS && area <= seeds[SEEDS - 1].area) {
                continue;
            }
            let shape = match mesh {
                None => Shape::Cube {
                    corners,
                    far_depth: high.z,
                },
                Some((occluder, bounds)) => Shape::Mesh {
                    model,
                    occluder,
                    error: projection.error(model, bounds),
                    double_sided: group.double_sided,
                },
            };
            let index = seeds.partition_point(|seed| seed.area >= area);
            seeds.insert(index, Seed { area, shape });
            seeds.truncate(SEEDS);
        }
    }
    seeds
}

struct Depth {
    cells: [f32; CELLS],
}

impl Depth {
    fn empty() -> Self {
        Self { cells: [1.; CELLS] }
    }

    fn build(seeds: &[Seed], projection: &Projection, margin: Vec2) -> Option<Self> {
        let mut depth = Self::empty();
        let mut covered = false;
        for seed in seeds {
            covered |= match seed.shape {
                Shape::Cube { corners, far_depth } => depth.stamp(&corners, far_depth, margin),
                Shape::Mesh {
                    model,
                    occluder,
                    error,
                    double_sided,
                } => SCRATCH.with_borrow_mut(|scratch| {
                    scratch.projected.clear();
                    scratch.projected.extend(
                        occluder
                            .positions
                            .iter()
                            .map(|&local| projection.point(model, local, error)),
                    );
                    depth.stamp_mesh(occluder, scratch, double_sided, margin)
                }),
            };
        }
        if !covered {
            return None;
        }
        let mut child = 0;
        let mut side = SIDE;
        for _ in 1..LEVELS {
            let parent = child + side * side;
            for y in 0..side / 2 {
                for x in 0..side / 2 {
                    let i = child + 2 * (y * side + x);
                    depth.cells[parent + y * (side / 2) + x] = depth.cells[i]
                        .max(depth.cells[i + 1])
                        .max(depth.cells[i + side])
                        .max(depth.cells[i + side + 1]);
                }
            }
            child = parent;
            side /= 2;
        }
        Some(depth)
    }

    fn stamp(&mut self, corners: &[Vec3; 8], far_depth: f32, margin: Vec2) -> bool {
        let mut covered = false;
        // These are the six quads of the closed cube. Projective transforms
        // preserve convexity with positive w. A cell wholly in any face lies
        // in the silhouette. If that face is back-facing, the corresponding
        // front face is at least as near because this is a closed cube.
        for face in [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 4, 5, 1],
            [2, 6, 7, 3],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ] {
            let face = face.map(|i| corners[i].truncate());
            covered |= self.stamp_polygon(face, far_depth, margin);
        }
        covered
    }

    /// Stamps the surface a mesh's drawn triangles make: a cell whose
    /// square, grown by `margin` less half a cell, lies wholly inside the
    /// union of the drawn triangles, at the farthest depth of any drawn
    /// triangle near it.
    ///
    /// A triangle is drawn when its three corners projected safely and it
    /// faces the camera (any facing for `double_sided`). One that crosses
    /// the near plane, leaves the depth range or lies far off screen is
    /// left out, not clipped: leaving out surface only hides less.
    ///
    /// The union's outline lies on its boundary edges: those not shared
    /// with a drawn neighbour on the other side. A connected square that
    /// no boundary edge crosses is wholly inside or wholly outside the
    /// union, so its center decides. Depth in normalized device
    /// coordinates is affine across a projected triangle, so no point of
    /// one is farther than its farthest corner.
    fn stamp_mesh(
        &mut self,
        occluder: &Occluder,
        scratch: &mut Scratch,
        double_sided: bool,
        margin: Vec2,
    ) -> bool {
        let Scratch {
            projected,
            facing,
            inside,
            blocked,
            far,
        } = scratch;
        facing.clear();
        let mut extent = [Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)];
        for triangle in &occluder.triangles {
            let drawn = match triangle.map(|i| projected[usize::from(i)]) {
                [Some(a), Some(b), Some(c)] => {
                    let area = (b - a).truncate().perp_dot((c - a).truncate());
                    // The pipelines keep wgpu's counter-clockwise front face,
                    // in normalized device coordinates with y up.
                    let drawn = area.abs() >= 1e-6 && (double_sided || area > 0.);
                    if drawn {
                        for p in [a, b, c] {
                            extent = [extent[0].min(p.truncate()), extent[1].max(p.truncate())];
                        }
                    }
                    if drawn {
                        area.signum() as i8
                    } else {
                        0
                    }
                }
                _ => 0,
            };
            facing.push(drawn);
        }
        if extent[0].x > extent[1].x {
            return false;
        }
        let [first_x, first_y] = cell(extent[0] - margin);
        let [last_x, last_y] = cell(extent[1] + margin);
        if inside.len() != SIDE * SIDE {
            *inside = vec![false; SIDE * SIDE];
            *blocked = vec![false; SIDE * SIDE];
            *far = vec![0.; SIDE * SIDE];
        }
        for y in first_y..=last_y {
            let row = y * SIDE;
            inside[row + first_x..=row + last_x].fill(false);
            blocked[row + first_x..=row + last_x].fill(false);
            far[row + first_x..=row + last_x].fill(0.);
        }
        // Rounding in the tests below is covered by growing the square a
        // little more for edges, which only hides less.
        let grown = margin + Vec2::splat(1e-5);
        for (t, triangle) in occluder.triangles.iter().enumerate() {
            let sign = facing[t];
            if sign == 0 {
                continue;
            }
            let points = triangle.map(|i| projected[usize::from(i)].unwrap_or_default());
            let corners = points.map(Vec3::truncate);
            let farthest = points[0].z.max(points[1].z).max(points[2].z);
            let [low, high] = corners
                .iter()
                .fold([corners[0]; 2], |[low, high], &p| [low.min(p), high.max(p)]);
            let [x0, y0] = cell(low - margin);
            let [x1, y1] = cell(high + margin);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let i = y * SIDE + x;
                    far[i] = far[i].max(farthest);
                }
            }
            let [x0, y0] = cell(low);
            let [x1, y1] = cell(high);
            let normals = std::array::from_fn::<_, 3, _>(|e| {
                let edge = corners[(e + 1) % 3] - corners[e];
                Vec2::new(-edge.y, edge.x) * f32::from(sign)
            });
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let c = Vec2::new(center(x), center(y));
                    if (0..3).all(|e| normals[e].dot(c - corners[e]) >= 0.) {
                        inside[y * SIDE + x] = true;
                    }
                }
            }
            for e in 0..3 {
                let neighbour = occluder.neighbours[t][e];
                if neighbour != NONE && facing[usize::from(neighbour)] == sign {
                    // Drawn on the other side as well: inside the surface.
                    continue;
                }
                let (a, b) = (corners[e], corners[(e + 1) % 3]);
                let [x0, y0] = cell(a.min(b) - grown);
                let [x1, y1] = cell(a.max(b) + grown);
                let normal = normals[e];
                let reach = normal.abs().dot(grown);
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let c = Vec2::new(center(x), center(y));
                        let near_box =
                            (c - grown).cmple(a.max(b)).all() && (c + grown).cmpge(a.min(b)).all();
                        // The square's corners lie on both sides of the
                        // edge's line, or touch it.
                        if near_box && normal.dot(c - a).abs() <= reach {
                            blocked[y * SIDE + x] = true;
                        }
                    }
                }
            }
        }
        let mut covered = false;
        for y in first_y..=last_y {
            for x in first_x..=last_x {
                let i = y * SIDE + x;
                if inside[i] && !blocked[i] {
                    self.cells[i] = self.cells[i].min(far[i] + DEPTH_SLOP);
                    covered = true;
                }
            }
        }
        covered
    }

    /// Lowers to `far_depth` every level-0 cell whose square, grown by
    /// `margin` less half a cell, lies inside the convex polygon.
    fn stamp_polygon<const N: usize>(
        &mut self,
        corners: [Vec2; N],
        far_depth: f32,
        margin: Vec2,
    ) -> bool {
        let area = (corners[1] - corners[0]).perp_dot(corners[2] - corners[0]);
        if area.abs() < 1e-6 {
            return false;
        }
        let [low, high] = corners
            .iter()
            .fold([corners[0]; 2], |[low, high], &p| [low.min(p), high.max(p)]);
        let [first_x, first_y] = cell(low);
        let [last_x, last_y] = cell(high);
        let edges = std::array::from_fn::<_, N, _>(|i| {
            let p = corners[i];
            let edge = corners[(i + 1) % N] - p;
            let normal = Vec2::new(-edge.y, edge.x) * area.signum();
            (normal, -normal.dot(p) - normal.abs().dot(margin) - 1e-6)
        });
        let mut covered = false;
        for y in first_y..=last_y {
            for x in first_x..=last_x {
                let center = Vec2::new(center(x), center(y));
                if edges
                    .iter()
                    .all(|(normal, bias)| normal.dot(center) + bias > 0.)
                {
                    let i = y * SIDE + x;
                    self.cells[i] = self.cells[i].min(far_depth + DEPTH_SLOP);
                    covered = true;
                }
            }
        }
        covered
    }

    fn hidden(&self, [low, high]: [Vec3; 2], margin: Vec2) -> bool {
        let lo = low.truncate() - margin;
        let hi = high.truncate() + margin;
        if lo.min_element() < -1. || hi.max_element() > 1. {
            return false;
        }
        let [mut x0, mut y0] = cell(lo);
        let [mut x1, mut y1] = cell(hi);
        let mut offset = 0;
        let mut side = SIDE;
        while x1 - x0 > 1 || y1 - y0 > 1 {
            offset += side * side;
            side /= 2;
            x0 /= 2;
            x1 /= 2;
            y0 /= 2;
            y1 /= 2;
        }
        (y0..=y1).all(|y| (x0..=x1).all(|x| self.cells[offset + y * side + x] + DEPTH_SLOP < low.z))
    }
}

fn cell(p: Vec2) -> [usize; 2] {
    p.to_array()
        .map(|v| (((v + 1.) * (SIDE as f32 * 0.5)) as usize).min(SIDE - 1))
}

fn center(cell: usize) -> f32 {
    (cell as f32 + 0.5) * (2. / SIDE as f32) - 1.
}

/// What occlusion reads of the mesh a group draws.
#[derive(Clone, Copy)]
pub(super) struct MeshView<'a> {
    pub skinned: bool,
    /// Index count.
    pub count: u32,
    pub bounds: [Vec3; 2],
    pub occluder: Option<&'a Occluder>,
}

pub(super) fn prepare(
    r: &SharedResources,
    groups: &[DrawGroup],
    view: ([f32; 16], [u32; 2]),
    base: usize,
    visible_count: usize,
    limits: &wgpu::Limits,
    track_sources: bool,
) -> ColorRanges {
    let mesh = |group: &DrawGroup| {
        let mesh = r.builtins.group_mesh(group, &r.meshes);
        MeshView {
            skinned: mesh.skin.is_some(),
            count: mesh.count,
            bounds: mesh.bounds,
            occluder: mesh.occluder.as_deref(),
        }
    };
    let start = std::time::Instant::now();
    let mut ranges = cull(
        groups,
        view,
        base,
        visible_count,
        limits,
        track_sources,
        mesh,
    );
    ranges.cpu_us = Some(start.elapsed().as_secs_f64() * 1.0e6);
    ranges
}

fn cull<'a>(
    groups: &[DrawGroup],
    (camera, size): ([f32; 16], [u32; 2]),
    base: usize,
    visible_count: usize,
    limits: &wgpu::Limits,
    track_sources: bool,
    mesh_of: impl Fn(&DrawGroup) -> MeshView<'a>,
) -> ColorRanges {
    let projection = Projection {
        camera: Mat4::from_cols_array(&camera),
        absolute_camera: Mat4::from_cols_array(&camera.map(f32::abs)),
        margin: Vec2::new(4. / size[0] as f32, 4. / size[1] as f32),
    };
    let seeds = discover(&projection, groups, &mesh_of);
    if seeds.is_empty() {
        return ColorRanges::default();
    }
    let cell_margin = projection.margin + Vec2::splat(1. / SIDE as f32);
    let Some(depth) = Depth::build(&seeds, &projection, cell_margin) else {
        return ColorRanges::default();
    };
    let mut result = ColorRanges::default();
    let mut cheap_remaining = if visible_count >= LARGE_SCENE_INSTANCES {
        CHEAP_INSTANCE_BUDGET
    } else {
        usize::MAX
    };
    for (index, group) in groups.iter().enumerate() {
        if group.visible_range.is_empty() || group.alpha_mode != AlphaMode::Opaque {
            continue;
        }
        let mesh = mesh_of(group);
        if mesh.skinned || mesh.count == 0 {
            continue;
        }
        if mesh.count <= CHEAP_MESH_INDICES {
            // For large scenes, spend CPU on the draws where omitting an
            // instance removes meaningful GPU work. Leave an over-budget
            // cheap batch intact rather than copy a large untested suffix.
            let Some(remaining) = cheap_remaining.checked_sub(group.visible_range.len()) else {
                continue;
            };
            cheap_remaining = remaining;
        }
        let mut local = mesh.bounds;
        if let Some([low, high]) = group.lod_bounds {
            local = [local[0].min(low), local[1].max(high)];
        }
        let visible = &group.instances[..group.visible_range.len()];
        let first = result.appended.len();
        let mut first_cull = None;
        let pad = crate::shadow_gpu::vertex_pad(group);
        for (i, instance) in visible.iter().enumerate() {
            let corners = || {
                if pad > 0.0 {
                    projection.padded_corners(instance, local, pad)
                } else {
                    projection.corners(instance, local)
                }
            };
            let hidden = !selected_or_skinned(instance)
                && corners().is_some_and(|points| {
                    result.candidates += 1;
                    depth.hidden(bounds(&points), projection.margin)
                });
            if hidden {
                result.culled += 1;
                #[cfg(test)]
                result.hidden.push((index, i));
                first_cull.get_or_insert(i);
            } else if first_cull.is_some() {
                result.appended.push(*instance);
                if track_sources {
                    result
                        .appended_sources
                        .push(group.visible_range.start + i as u32);
                }
            }
        }
        if let Some(prefix) = first_cull {
            let appended = result.appended.len() - first;
            let surviving = prefix + appended;
            let start = if appended == 0 {
                // A retained prefix can draw directly from the original range.
                group.visible_range.start
            } else {
                let Some(total) = base
                    .checked_add(result.appended.len())
                    .and_then(|n| n.checked_add(prefix))
                else {
                    return ColorRanges::default();
                };
                let upload_bytes = total
                    .checked_next_power_of_two()
                    .and_then(|n| n.checked_mul(size_of::<Instance>()));
                if u32::try_from(total).is_err()
                    || upload_bytes.is_none_or(|n| {
                        n as u64 > limits.max_buffer_size
                            || n as u64 > limits.max_storage_buffer_binding_size
                    })
                {
                    return ColorRanges::default();
                }
                // Rotate the appended suffix behind the original visible prefix.
                result.appended.extend_from_slice(&visible[..prefix]);
                result.appended[first..].rotate_right(prefix);
                if track_sources {
                    let start = group.visible_range.start;
                    result.appended_sources.extend(start..start + prefix as u32);
                    result.appended_sources[first..].rotate_right(prefix);
                }
                (base + first) as u32
            };
            if result.overrides.is_empty() {
                result.overrides.resize(groups.len(), None);
            }
            result.overrides[index] = Some(start..start + surviving as u32);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_draw_groups, DrawScene, PreparedDraws};
    use rot_scene::{Object, Scene};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    /// A fixed-seed generator, so a failing case can be replayed.
    struct Random(u64);

    impl Random {
        fn unit(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }

        fn range(&mut self, low: f32, high: f32) -> f32 {
            low + (high - low) * self.unit()
        }
    }

    /// Twice the signed area of `a b c`, in f64.
    fn orient(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    }

    /// The cells a stamp marked at level 0, each with its depth.
    fn marked(depth: &Depth) -> Vec<(usize, usize, f32)> {
        (0..SIDE * SIDE)
            .filter(|&i| depth.cells[i] < 1.)
            .map(|i| (i % SIDE, i / SIDE, depth.cells[i]))
            .collect()
    }

    /// Checks one stamped triangle without the stamp's own maths: every
    /// marked cell, grown by `pixel` on each side, has all four corners
    /// strictly inside the triangle (so all of it is, the triangle being
    /// convex), the triangle faces the camera unless double-sided, and the
    /// cell is no nearer than the triangle's farthest corner.
    fn check(points: [Vec3; 3], double_sided: bool, pixel: Vec2, depth: &Depth) -> usize {
        let p = points.map(|p| [f64::from(p.x), f64::from(p.y)]);
        let area = orient(p[0], p[1], p[2]);
        let farthest = points
            .iter()
            .map(|p| f64::from(p.z))
            .fold(f64::MIN, f64::max);
        let width = 2. / SIDE as f64;
        let cells = marked(depth);
        for &(x, y, value) in &cells {
            assert!(
                double_sided || area > 0.,
                "a back face marked cell {x},{y}: {points:?}"
            );
            assert!(
                f64::from(value) >= farthest,
                "cell {x},{y} at {value} is nearer than the farthest corner {farthest}: {points:?}"
            );
            let low = [
                -1. + x as f64 * width - f64::from(pixel.x),
                -1. + y as f64 * width - f64::from(pixel.y),
            ];
            let high = [
                -1. + (x + 1) as f64 * width + f64::from(pixel.x),
                -1. + (y + 1) as f64 * width + f64::from(pixel.y),
            ];
            for corner in [low, [high[0], low[1]], high, [low[0], high[1]]] {
                for i in 0..3 {
                    assert!(
                        orient(p[i], p[(i + 1) % 3], corner) * area.signum() > 0.,
                        "cell {x},{y} is not wholly inside {points:?}"
                    );
                }
            }
        }
        // Coarser levels are built later from level 0.
        assert!(depth.cells[SIDE * SIDE..].iter().all(|&v| v == 1.));
        cells.len()
    }

    #[test]
    fn triangle_stamp_marks_only_covered_cells_at_the_farthest_depth() {
        let mut random = Random(0x5eed_0243_0000_0001);
        let pixel = Vec2::new(4. / 320., 4. / 237.);
        let margin = pixel + Vec2::splat(1. / SIDE as f32);
        let (mut stamped, mut cells) = (0, 0);
        for case in 0..12_000 {
            // Small, screen-sized and much larger than the screen, so many
            // cross its edges.
            let scale = [0.08, 0.6, 3.][case % 3];
            let center = Vec2::new(random.range(-1.3, 1.3), random.range(-1.3, 1.3));
            let points = std::array::from_fn(|_| {
                let offset = Vec2::new(random.range(-1., 1.), random.range(-1., 1.));
                (center + offset * scale).extend(random.range(0.001, 0.999))
            });
            let double_sided = case % 4 == 0;
            let mut depth = Depth::empty();
            let covered = depth.stamp_triangle(points, double_sided, margin);
            let count = check(points, double_sided, pixel, &depth);
            assert_eq!(covered, count > 0, "case {case}: {points:?}");
            stamped += usize::from(covered);
            cells += count;
        }
        // The check is not vacuous: many triangles marked many cells.
        assert!(stamped > 2_000, "{stamped} triangles stamped");
        assert!(cells > 200_000, "{cells} cells marked");
    }

    #[test]
    fn triangle_stamp_skips_back_faces_unless_double_sided() {
        let margin = Vec2::splat(2. / SIDE as f32);
        let front = [
            Vec3::new(-0.9, -0.9, 0.5),
            Vec3::new(0.9, -0.9, 0.5),
            Vec3::new(0., 0.9, 0.6),
        ];
        let back = [front[0], front[2], front[1]];
        let mut depth = Depth::empty();
        assert!(depth.stamp_triangle(front, false, margin));
        assert!(marked(&depth)
            .iter()
            .all(|&(_, _, d)| d == 0.6 + DEPTH_SLOP));
        let mut depth = Depth::empty();
        assert!(!depth.stamp_triangle(back, false, margin));
        assert!(marked(&depth).is_empty());
        assert!(depth.stamp_triangle(back, true, margin));
        // A degenerate triangle covers nothing.
        let line = [front[0], front[1], (front[0] + front[1]) * 0.5];
        assert!(!Depth::empty().stamp_triangle(line, true, margin));
    }

    /// The faces of the built-in cube that face the camera, by their
    /// authored outward normals, are counter-clockwise on screen: the
    /// winding the stamp treats as drawn.
    #[test]
    fn camera_facing_cube_triangles_are_counter_clockwise() {
        let cube = rot_scene::builtin_cube();
        let eye = Vec3::new(1.3, 0.9, 2.4);
        let camera =
            Mat4::perspective_rh(1., 1.5, 0.1, 50.) * Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y);
        let (mut front, mut back) = (0, 0);
        for triangle in cube.indices.as_chunks::<3>().0 {
            let vertices = [0, 1, 2].map(|i| &cube.vertices[triangle[i] as usize]);
            let ndc = vertices.map(|v| camera.project_point3(Vec3::from(v.position)).truncate());
            let area = (ndc[1] - ndc[0]).perp_dot(ndc[2] - ndc[0]);
            let normal = Vec3::from(vertices[0].normal);
            let facing = normal.dot(eye - Vec3::from(vertices[0].position)) > 0.;
            assert_eq!(area > 0., facing, "{triangle:?}");
            front += usize::from(facing);
            back += usize::from(!facing);
        }
        assert_eq!((front, back), (6, 6));
    }

    fn cube(id: &str, translation: [f32; 3], scale: [f32; 3]) -> Object {
        let mut object = Object::cube(id, None);
        object.transform.translation = translation;
        object.transform.scale = scale;
        object
    }

    /// Runs the stage on `scene` from `eye` looking at `target`, and
    /// returns what it hid as (group, instance).
    fn hidden_in(
        scene: &Scene,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        eye: Vec3,
        target: Vec3,
    ) -> Vec<(usize, usize)> {
        run(scene, meshes, eye, target).1
    }

    /// The translations of the instances the stage hid.
    fn hidden_at(
        scene: &Scene,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        eye: Vec3,
        target: Vec3,
    ) -> Vec<[f32; 3]> {
        let (groups, hidden) = run(scene, meshes, eye, target);
        hidden
            .iter()
            .map(|&(group, instance)| {
                let model = groups[group].instances[instance].model;
                [model[3][0], model[3][1], model[3][2]]
            })
            .collect()
    }

    fn run(
        scene: &Scene,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        eye: Vec3,
        target: Vec3,
    ) -> (Vec<DrawGroup>, Vec<(usize, usize)>) {
        let size = [1280, 720];
        let view = Mat4::look_at_rh(eye, target, Vec3::Y);
        let projection = Mat4::perspective_rh(
            60_f32.to_radians(),
            size[0] as f32 / size[1] as f32,
            0.1,
            100.,
        );
        let vp = projection * view;
        let PreparedDraws { groups, .. } = build_draw_groups::<false>(
            &DrawScene::from(scene),
            scene,
            meshes,
            &BTreeMap::new(),
            &[],
            false,
            vp,
            eye.extend(1.).to_array(),
            false,
        );
        let (total, visible) = groups.iter().fold((0, 0), |(t, v), group| {
            (t + group.instances.len(), v + group.visible_range.len())
        });
        let ranges = cull(
            &groups,
            (vp.to_cols_array(), size),
            total,
            visible,
            &wgpu::Limits::default(),
            false,
            test_mesh_view,
        );
        (groups, ranges.hidden)
    }

    /// The stage's view of a group's mesh, from the CPU source.
    fn test_mesh_view(group: &DrawGroup) -> MeshView<'static> {
        let source: &rot_assets::Mesh = match (&group.mesh, group.primitive) {
            (Some(mesh), _) => mesh,
            (None, Some(primitive)) => rot_scene::builtin_mesh(primitive),
            (None, None) => rot_scene::builtin_cube(),
        };
        // As GpuMesh::new finds them: from the referenced vertices.
        let bounds =
            source
                .indices
                .iter()
                .fold([Vec3::INFINITY, Vec3::NEG_INFINITY], |[low, high], &i| {
                    let p = Vec3::from(source.vertices[i as usize].position);
                    [low.min(p), high.max(p)]
                });
        MeshView {
            skinned: source.skin_joints.is_some(),
            count: source.indices.len() as u32,
            bounds,
            // Leaked: a test builds a handful.
            occluder: Occluder::new(source).map(|occluder| &**Box::leak(Box::new(occluder))),
        }
    }

    /// A level of cube walls with cubes behind, beside and in front of it.
    fn cube_level() -> Scene {
        let mut scene = Scene::empty("cube occlusion");
        scene.objects = vec![
            cube("wall-a", [0., 1.5, -6.], [8., 3., 0.3]),
            cube("wall-b", [-4.2, 1.5, -9.], [0.3, 3., 6.]),
            cube("wall-c", [6., 1.2, -12.], [5., 2.4, 0.4]),
            cube("floor", [0., -0.1, -10.], [30., 0.2, 30.]),
        ];
        let mut random = Random(0x0cc1_0de5_0243_0002);
        for index in 0..400 {
            let translation = [
                random.range(-10., 10.),
                random.range(0.1, 3.),
                random.range(-20., -1.),
            ];
            let scale = [random.range(0.1, 0.8); 3];
            scene
                .objects
                .push(cube(&format!("prop-{index}"), translation, scale));
        }
        scene
    }

    const CUBE_VIEWS: [(Vec3, Vec3); 4] = [
        (Vec3::new(0., 1.6, 2.), Vec3::new(0., 1.5, -10.)),
        (Vec3::new(-2., 1.6, 0.), Vec3::new(3., 1., -12.)),
        (Vec3::new(5., 1.2, -3.), Vec3::new(6., 1.2, -15.)),
        (Vec3::new(0., 8., 6.), Vec3::new(0., 0., -8.)),
    ];

    /// Pinned before mesh occluders were added: which cubes the stage
    /// hid in a cube-only level from four views, as (group, instance).
    #[test]
    fn a_cube_only_level_hides_the_same_objects() {
        let scene = cube_level();
        let meshes = BTreeMap::new();
        let pinned = [
            (166, 0x5f32_530d_c4eb_3a30),
            (167, 0xbded_4357_8ec7_641c),
            (0, 0xcbf2_9ce4_8422_2325),
            (8, 0xdacf_55b5_dc63_f3a9),
        ];
        for ((eye, target), pinned) in CUBE_VIEWS.into_iter().zip(pinned) {
            let hidden = hidden_in(&scene, &meshes, eye, target);
            // FNV-1a over the (group, instance) pairs, in order.
            let hash = hidden
                .iter()
                .flat_map(|&(group, instance)| [group, instance])
                .fold(0xcbf2_9ce4_8422_2325_u64, |hash, value| {
                    (hash ^ value as u64).wrapping_mul(0x0100_0000_01b3)
                });
            assert_eq!((hidden.len(), hash), pinned, "from {eye}: {hidden:?}");
        }
    }

    /// A unit box as an imported wall piece: 12 triangles, counter-clockwise
    /// seen from outside.
    const WALL_PIECE: &[u8] = b"v -.5 -.5 -.5\nv .5 -.5 -.5\nv -.5 .5 -.5\nv .5 .5 -.5\nv -.5 -.5 .5\nv .5 -.5 .5\nv -.5 .5 .5\nv .5 .5 .5\nf 5 6 8\nf 5 8 7\nf 1 3 4\nf 1 4 2\nf 2 4 8\nf 2 8 6\nf 1 5 7\nf 1 7 3\nf 3 7 8\nf 3 8 4\nf 1 2 6\nf 1 6 5\n";

    /// A unit panel on z = 0 facing +Z: a `columns` by `rows` grid of
    /// quads, with `extra` more triangles over its first cell.
    fn panel(columns: u32, rows: u32, extra: u32) -> rot_assets::Mesh {
        let mut vertices = Vec::new();
        for y in 0..=rows {
            for x in 0..=columns {
                vertices.push(rot_assets::Vertex {
                    position: [
                        x as f32 / columns as f32 - 0.5,
                        y as f32 / rows as f32 - 0.5,
                        0.,
                    ],
                    normal: [0., 0., 1.],
                });
            }
        }
        let row = columns + 1;
        let mut indices = Vec::new();
        for y in 0..rows {
            for x in 0..columns {
                let i = y * row + x;
                indices.extend([i, i + 1, i + row + 1, i, i + row + 1, i + row]);
            }
        }
        for _ in 0..extra {
            indices.extend([0, 1, row + 1]);
        }
        rot_assets::Mesh {
            vertices,
            indices,
            texcoords: None,
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        }
    }

    fn mesh_object(id: &str, mesh: &str, translation: [f32; 3], scale: [f32; 3]) -> Object {
        let mut object = cube(id, translation, scale);
        object.mesh = Some(mesh.into());
        object
    }

    const THROUGH: [f32; 3] = [0., 0., -8.];
    const BEHIND_LEFT: [f32; 3] = [-1.4, 0., -8.];

    /// Two cubes beyond `walls`: one in the middle of the view and one to
    /// its left, seen from the origin looking down -Z.
    fn walled(walls: Vec<Object>) -> Scene {
        let mut scene = Scene::empty("mesh occlusion");
        scene.objects = vec![
            cube("through", THROUGH, [0.6; 3]),
            cube("behind-left", BEHIND_LEFT, [0.6; 3]),
        ];
        scene.objects.extend(walls);
        scene
    }

    #[test]
    fn an_imported_wall_hides_what_is_behind_it_and_a_doorway_does_not() {
        let meshes = BTreeMap::from([(
            "piece".to_owned(),
            Arc::new(rot_assets::parse_obj(WALL_PIECE).unwrap()),
        )]);
        let hidden = |walls| hidden_at(&walled(walls), &meshes, Vec3::ZERO, -Vec3::Z);
        let wall = mesh_object("wall", "piece", [0., 0., -4.], [3., 3., 0.2]);
        assert_eq!(hidden(vec![wall.clone()]), [THROUGH, BEHIND_LEFT]);
        let mut rotated = wall;
        rotated.transform.rotation = [0., 0.2, std::f32::consts::FRAC_PI_4];
        assert!(hidden(vec![rotated]).contains(&THROUGH));
        // A doorway 0.6 wide between two pieces: the cube seen through it
        // is drawn; the one behind the left piece is not.
        let doorway = vec![
            mesh_object("left", "piece", [-1., 0., -4.], [1.4, 3., 0.2]),
            mesh_object("right", "piece", [1., 0., -4.], [1.4, 3., 0.2]),
        ];
        assert_eq!(hidden(doorway), [BEHIND_LEFT]);
    }

    #[test]
    fn only_small_static_opaque_drawn_triangles_hide_things() {
        let mut skinned = panel(1, 1, 0);
        skinned.skin_joints = Some(vec![[0; 4]; 4]);
        skinned.skin_weights = Some(vec![[1., 0., 0., 0.]; 4]);
        let meshes: BTreeMap<_, _> = [
            ("256", panel(16, 8, 0)),
            ("257", panel(16, 8, 1)),
            ("square", panel(1, 1, 0)),
            ("skinned", skinned),
        ]
        .into_iter()
        .map(|(id, mesh)| (id.to_owned(), Arc::new(mesh)))
        .collect();
        assert_eq!(meshes["256"].indices.len(), 256 * 3);
        assert_eq!(meshes["257"].indices.len(), 257 * 3);
        let hides = |mesh: &str, material: Option<rot_scene::OpaqueMaterial>, yaw: f32| {
            let mut wall = mesh_object("wall", mesh, [0., 0., -4.], [3., 3., 1.]);
            wall.transform.rotation[1] = yaw;
            if material.is_some() {
                wall.material = Some("wall".into());
            }
            let mut scene = walled(vec![wall]);
            if let Some(material) = material {
                scene.materials.insert("wall".into(), material);
            }
            let hidden = hidden_at(&scene, &meshes, Vec3::ZERO, -Vec3::Z);
            assert!(hidden.is_empty() || hidden == [THROUGH, BEHIND_LEFT]);
            !hidden.is_empty()
        };
        let shader = |source: &str| {
            let mut material = rot_scene::OpaqueMaterial::default();
            material.set_surface_shader(Some(source.into())).unwrap();
            Some(material)
        };
        assert!(hides("256", None, 0.));
        assert!(!hides("257", None, 0.), "over the triangle limit");
        assert!(hides("square", None, 0.));
        assert!(!hides("skinned", None, 0.), "skinned");
        assert!(
            !hides(
                "square",
                shader("fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return vec3<f32>(sin(time) * base.y, 0.0, 0.0); }"),
                0.,
            ),
            "a vertex offset"
        );
        assert!(hides(
            "square",
            shader("fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }"),
            0.,
        ));
        let cutout = rot_scene::OpaqueMaterial {
            alpha_mode: AlphaMode::Mask,
            ..Default::default()
        };
        assert!(!hides("square", Some(cutout), 0.), "a cutout");
        // Turned away, the one-sided square is culled as a back face; a
        // two-sided material draws it.
        let half_turn = std::f32::consts::PI;
        assert!(!hides("square", None, half_turn), "a back face");
        let two_sided = rot_scene::OpaqueMaterial {
            double_sided: true,
            ..Default::default()
        };
        assert!(hides("square", Some(two_sided), half_turn));
    }

    /// The bytes kept for the OBJ meshes in the samples: every piece of
    /// the modular kit (walls, floors, a doorway) may hide things.
    #[test]
    fn sample_meshes_keep_little_occluder_data() {
        let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let mut pending = vec![examples];
        let (mut meshes, mut kept, mut bytes) = (0, 0, 0);
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().is_some_and(|extension| extension == "obj") {
                    let mesh = rot_assets::parse_obj(&std::fs::read(&path).unwrap()).unwrap();
                    let occluder = Occluder::new(&mesh);
                    let in_kit = path.to_string_lossy().contains("modular-kit");
                    assert!(!in_kit || occluder.is_some(), "{}", path.display());
                    meshes += 1;
                    kept += usize::from(occluder.is_some());
                    bytes += occluder.map_or(0, |occluder| occluder.bytes());
                    if let Some(occluder) = Occluder::new(&mesh) {
                        println!(
                            "{}: {} triangles, {} B",
                            path.strip_prefix(env!("CARGO_MANIFEST_DIR"))
                                .unwrap()
                                .display(),
                            mesh.indices.len() / 3,
                            occluder.bytes()
                        );
                    }
                }
            }
        }
        println!("{kept} of {meshes} sample OBJ meshes may hide things: {bytes} B in all");
        for primitive in rot_scene::Primitive::ALL {
            let mesh = rot_scene::builtin_mesh(primitive);
            println!(
                "built-in {primitive:?}: {} triangles, {} B",
                mesh.indices.len() / 3,
                Occluder::new(mesh).map_or(0, |occluder| occluder.bytes())
            );
        }
        assert!(kept >= 16);
        assert!(bytes < 64 * 1024, "{bytes} B");
    }

    /// The bytes kept for meshes that may hide things, and none for one
    /// over the limit.
    #[test]
    fn occluder_data_is_small() {
        let cube = Occluder::new(rot_scene::builtin_cube()).unwrap();
        // Eight distinct corners, twelve triangles and their neighbours.
        assert_eq!(cube.bytes(), 8 * 12 + 12 * 6 + 12 * 6);
        let piece = Occluder::new(&rot_assets::parse_obj(WALL_PIECE).unwrap()).unwrap();
        assert_eq!(piece.bytes(), 8 * 12 + 12 * 6 + 12 * 6);
        assert_eq!(
            Occluder::new(&panel(16, 8, 0)).unwrap().bytes(),
            17 * 9 * 12 + 256 * 12
        );
        assert!(Occluder::new(&panel(16, 8, 1)).is_none());
    }

    impl Depth {
        /// One triangle, already projected, as a mesh of its own.
        fn stamp_triangle(&mut self, points: [Vec3; 3], double_sided: bool, margin: Vec2) -> bool {
            let occluder = occluder_of(&points, &[[0, 1, 2]]);
            let mut scratch = Scratch {
                projected: occluder.positions.iter().map(|&p| Some(p)).collect(),
                ..Default::default()
            };
            self.stamp_mesh(&occluder, &mut scratch, double_sided, margin)
        }
    }

    fn occluder_of(points: &[Vec3], triangles: &[[u32; 3]]) -> Arc<Occluder> {
        Occluder::new(&rot_assets::Mesh {
            vertices: points
                .iter()
                .map(|p| rot_assets::Vertex {
                    position: p.to_array(),
                    normal: [0., 0., 1.],
                })
                .collect(),
            indices: triangles.iter().flatten().copied().collect(),
            texcoords: None,
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        })
        .unwrap()
    }

    type Polygon = Vec<[f64; 2]>;

    fn polygon_area(polygon: &Polygon) -> f64 {
        let n = polygon.len();
        (0..n)
            .map(|i| {
                let (a, b) = (polygon[i], polygon[(i + 1) % n]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum::<f64>()
            .abs()
            * 0.5
    }

    /// The part of `polygon` on the left of the line a→b (or the right).
    fn clip(polygon: &Polygon, a: [f64; 2], b: [f64; 2], left: bool) -> Polygon {
        let side = |p: [f64; 2]| orient(a, b, p) * if left { 1. } else { -1. };
        let mut out = Vec::new();
        for i in 0..polygon.len() {
            let (p, q) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            let (sp, sq) = (side(p), side(q));
            if sp >= 0. {
                out.push(p);
            }
            if (sp >= 0.) != (sq >= 0.) {
                let t = sp / (sp - sq);
                out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
            }
        }
        out
    }

    /// The area of `square` no triangle covers, by subtracting each
    /// counter-clockwise triangle in turn.
    fn uncovered(square: Polygon, triangles: &[[[f64; 2]; 3]]) -> f64 {
        let mut rest = vec![square];
        for triangle in triangles {
            let mut next = Vec::new();
            for polygon in rest {
                let mut inside = polygon;
                for e in 0..3 {
                    let (a, b) = (triangle[e], triangle[(e + 1) % 3]);
                    let outside = clip(&inside, a, b, false);
                    if polygon_area(&outside) > 1e-18 {
                        next.push(outside);
                    }
                    inside = clip(&inside, a, b, true);
                }
            }
            rest = next;
        }
        rest.iter().map(polygon_area).sum()
    }

    /// Random bent, folded and torn grids seen from random cameras, some
    /// through the near plane. Checked in f64 without the stamp's maths:
    /// each marked cell, grown by half the pixel margin (the other half
    /// covers f32 projection), lies inside the union of the triangles the
    /// color pass draws, and no point of it has a drawn surface farther
    /// than the marked depth.
    #[test]
    fn mesh_stamp_marks_only_cells_inside_the_drawn_surface() {
        let mut random = Random(0x5eed_0243_0000_0003);
        let size = [320., 237.];
        let pixel = Vec2::new(4. / size[0], 4. / size[1]);
        let margin = pixel + Vec2::splat(1. / SIDE as f32);
        let (mut meshes, mut triangles, mut cells) = (0, 0, 0);
        for case in 0..1_500 {
            let columns = 1 + (random.unit() * 4.) as u32;
            let rows = 1 + (random.unit() * 4.) as u32;
            let bend = [0., 0.05, 0.6][case % 3];
            let mut points = Vec::new();
            for y in 0..=rows {
                for x in 0..=columns {
                    let jitter = Vec3::new(
                        random.range(-1., 1.),
                        random.range(-1., 1.),
                        random.range(-1., 1.),
                    );
                    points.push(
                        Vec3::new(
                            x as f32 / columns as f32 - 0.5,
                            y as f32 / rows as f32 - 0.5,
                            0.,
                        ) + jitter * bend * 0.3,
                    );
                }
            }
            let row = columns + 1;
            let mut list = Vec::new();
            for y in 0..rows {
                for x in 0..columns {
                    let i = y * row + x;
                    list.push([i, i + 1, i + row + 1]);
                    list.push([i, i + row + 1, i + row]);
                }
            }
            // Turn some triangles over and tear some away.
            for triangle in &mut list {
                if random.unit() < 0.1 {
                    triangle.swap(1, 2);
                }
            }
            list.retain(|_| random.unit() > 0.1);
            if list.is_empty() {
                continue;
            }
            let occluder = occluder_of(&points, &list);
            let model = Mat4::from_scale_rotation_translation(
                Vec3::new(
                    random.range(0.5, 6.),
                    random.range(0.5, 6.),
                    random.range(0.5, 6.),
                ),
                glam::Quat::from_euler(
                    glam::EulerRot::XYZ,
                    random.range(-3.2, 3.2),
                    random.range(-3.2, 3.2),
                    random.range(-3.2, 3.2),
                ),
                Vec3::new(
                    random.range(-2., 2.),
                    random.range(-2., 2.),
                    random.range(-2., 2.),
                ),
            );
            let distance = [0.3, 2., 8.][case / 3 % 3];
            let eye = Vec3::new(
                random.range(-1., 1.),
                random.range(-1., 1.),
                random.range(-1., 1.),
            )
            .try_normalize()
            .unwrap_or(Vec3::Z)
                * distance;
            let camera = Mat4::perspective_rh(1.1, size[0] / size[1], 0.1, 60.)
                * Mat4::look_at_rh(
                    eye,
                    Vec3::new(random.range(-1., 1.), random.range(-1., 1.), 0.),
                    Vec3::Y,
                );
            let projection = Projection {
                camera,
                absolute_camera: Mat4::from_cols_array(&camera.to_cols_array().map(f32::abs)),
                margin: pixel,
            };
            let bounds = points
                .iter()
                .fold([points[0]; 2], |[low, high], &p| [low.min(p), high.max(p)]);
            let error = projection.error(model, bounds);
            let double_sided = case % 5 == 0;
            let mut scratch = Scratch {
                projected: occluder
                    .positions
                    .iter()
                    .map(|&p| projection.point(model, p, error))
                    .collect(),
                ..Default::default()
            };
            let mut depth = Depth::empty();
            let covered = depth.stamp_mesh(&occluder, &mut scratch, double_sided, margin);

            // The f64 truth: every triangle wholly in front of the camera
            // that the color pass draws, counter-clockwise, with depths.
            let world = camera.as_dmat4() * model.as_dmat4();
            let drawn: Vec<([[f64; 2]; 3], [f64; 3])> = list
                .iter()
                .filter_map(|triangle| {
                    let clip = triangle.map(|i| world * points[i as usize].as_dvec3().extend(1.));
                    if clip.iter().any(|c| c.w <= 1e-6) {
                        return None;
                    }
                    let ndc = clip.map(|c| c.truncate() / c.w);
                    if ndc.iter().any(|p| !(0. ..=1.).contains(&p.z)) {
                        return None;
                    }
                    let mut xy = ndc.map(|p| [p.x, p.y]);
                    let mut z = ndc.map(|p| p.z);
                    let area = orient(xy[0], xy[1], xy[2]);
                    if !(double_sided || area > 0.) || area == 0. {
                        return None;
                    }
                    if area < 0. {
                        xy.swap(1, 2);
                        z.swap(1, 2);
                    }
                    Some((xy, z))
                })
                .collect();
            let half = [f64::from(pixel.x) * 0.5, f64::from(pixel.y) * 0.5];
            let width = 2. / SIDE as f64;
            let marked = marked(&depth);
            for &(x, y, value) in &marked {
                let low = [
                    -1. + x as f64 * width - half[0],
                    -1. + y as f64 * width - half[1],
                ];
                let high = [
                    -1. + (x + 1) as f64 * width + half[0],
                    -1. + (y + 1) as f64 * width + half[1],
                ];
                let square = vec![low, [high[0], low[1]], high, [low[0], high[1]]];
                let near: Vec<_> = drawn
                    .iter()
                    .filter(|(xy, _)| {
                        xy.iter().any(|p| p[0] >= low[0])
                            && xy.iter().any(|p| p[0] <= high[0])
                            && xy.iter().any(|p| p[1] >= low[1])
                            && xy.iter().any(|p| p[1] <= high[1])
                    })
                    .collect();
                let gap = uncovered(square, &near.iter().map(|(xy, _)| *xy).collect::<Vec<_>>());
                let area = (high[0] - low[0]) * (high[1] - low[1]);
                assert!(
                    gap <= area * 1e-9,
                    "case {case}: cell {x},{y} is {gap} uncovered of {area}"
                );
                // Every sample point's nearest drawn surface is no farther
                // than the marked depth.
                for sy in 0..=6 {
                    for sx in 0..=6 {
                        let p = [
                            low[0] + (high[0] - low[0]) * f64::from(sx) / 6.,
                            low[1] + (high[1] - low[1]) * f64::from(sy) / 6.,
                        ];
                        let nearest = near
                            .iter()
                            .filter_map(|(xy, z)| {
                                let total = orient(xy[0], xy[1], xy[2]);
                                let w = [
                                    orient(xy[1], xy[2], p) / total,
                                    orient(xy[2], xy[0], p) / total,
                                    orient(xy[0], xy[1], p) / total,
                                ];
                                w.iter()
                                    .all(|&w| w >= -1e-9)
                                    .then(|| w[0] * z[0] + w[1] * z[1] + w[2] * z[2])
                            })
                            .fold(f64::INFINITY, f64::min);
                        assert!(
                            nearest <= f64::from(value) + 1e-6,
                            "case {case}: cell {x},{y} at {value} hides a surface at {nearest}"
                        );
                    }
                }
            }
            assert_eq!(covered, !marked.is_empty());
            meshes += usize::from(covered);
            triangles += list.len();
            cells += marked.len();
        }
        // The check is not vacuous.
        assert!(meshes > 300, "{meshes} meshes stamped");
        assert!(triangles > 10_000, "{triangles} triangles");
        assert!(cells > 20_000, "{cells} cells marked");
    }

    /// Two triangles sharing an edge hide the cells along it; the same two
    /// with a hairline gap between them do not.
    #[test]
    fn a_shared_edge_leaves_no_seam_and_a_gap_does() {
        let margin = Vec2::new(4. / 320., 4. / 240.) + Vec2::splat(1. / SIDE as f32);
        let quad = [
            Vec3::new(-0.8, -0.8, 0.5),
            Vec3::new(0.8, -0.8, 0.5),
            Vec3::new(0.8, 0.8, 0.5),
            Vec3::new(-0.8, 0.8, 0.5),
        ];
        let stamp = |points: &[Vec3], triangles: &[[u32; 3]]| {
            let occluder = occluder_of(points, triangles);
            let mut scratch = Scratch {
                projected: occluder.positions.iter().map(|&p| Some(p)).collect(),
                ..Default::default()
            };
            let mut depth = Depth::empty();
            depth.stamp_mesh(&occluder, &mut scratch, false, margin);
            depth
        };
        let joined = stamp(&quad, &[[0, 1, 2], [0, 2, 3]]);
        // The middle cell lies on the diagonal.
        assert!(joined.cells[SIDE / 2 * SIDE + SIDE / 2] < 1.);
        let mut torn = quad.to_vec();
        torn.extend([
            quad[0] - Vec3::new(1e-6, 0., 0.),
            quad[2] - Vec3::new(1e-6, 0., 0.),
        ]);
        let torn = stamp(&torn, &[[0, 1, 2], [4, 5, 3]]);
        assert_eq!(torn.cells[SIDE / 2 * SIDE + SIDE / 2], 1.);
        // Both still hide the cells away from the diagonal.
        assert!(torn.cells[10 * SIDE + 50] < 1.);
    }
}
