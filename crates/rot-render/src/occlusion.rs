//! Stateless, conservative color-pass occlusion using current-frame cubes.
use std::{ops::Range, sync::OnceLock};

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

pub(super) fn enabled_from_env() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("ROT_DISABLE_OCCLUSION").as_deref() != Ok("1"))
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

fn selected_or_skinned(instance: &Instance) -> bool {
    instance.base_color[3] != 0.
        || instance.response[3] != 0.
        || instance.normal[1][3].to_bits() != 0
        || instance.pbr_maps[3] != -1.
}

struct Seed {
    area: f32,
    corners: [Vec3; 8],
    far_depth: f32,
}

fn discover(projection: &Projection, groups: &[DrawGroup]) -> Vec<Seed> {
    let mut seeds = Vec::<Seed>::new();
    for group in groups {
        // Only actual built-in cubes have known closed opaque geometry, and
        // only while their material leaves the vertices where they are.
        if group.key.is_some()
            || group.primitive.is_some()
            || group.alpha_mode != AlphaMode::Opaque
            || crate::shadow_gpu::vertex_pad(group) > 0.0
        {
            continue;
        }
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
            let Some(corners) = projection.corners(instance, CUBE) else {
                continue;
            };
            let [low, high] = bounds(&corners);
            let span = high.min(Vec3::ONE) - low.max(-Vec3::ONE);
            let area = span.x.max(0.) * span.y.max(0.);
            // Skip small objects before building any hierarchy in open scenes.
            if area < 0.1 || (seeds.len() == SEEDS && area <= seeds[SEEDS - 1].area) {
                continue;
            }
            let index = seeds.partition_point(|seed| seed.area >= area);
            seeds.insert(
                index,
                Seed {
                    area,
                    corners,
                    far_depth: high.z,
                },
            );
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

    fn build(seeds: &[Seed], margin: Vec2) -> Option<Self> {
        let mut depth = Self::empty();
        let mut covered = false;
        for seed in seeds {
            covered |= depth.stamp(seed, margin);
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

    fn stamp(&mut self, seed: &Seed, margin: Vec2) -> bool {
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
            let corners = face.map(|i| seed.corners[i].truncate());
            covered |= self.stamp_polygon(corners, seed.far_depth, margin);
        }
        covered
    }

    /// Stamps one projected triangle that the color pass draws as opaque
    /// surface: only cells it covers completely, with `margin` to spare,
    /// at its farthest depth. Depth in normalized device coordinates is
    /// affine across a projected triangle, so no point of it is farther
    /// than its farthest corner. Without `double_sided`, a triangle the
    /// color pass culls as a back face stamps nothing: the pipelines keep
    /// wgpu's counter-clockwise front face, in normalized device
    /// coordinates with y up.
    #[cfg_attr(not(test), expect(dead_code, reason = "mesh occluders come next"))]
    fn stamp_triangle(&mut self, points: [Vec3; 3], double_sided: bool, margin: Vec2) -> bool {
        let corners = points.map(Vec3::truncate);
        let area = (corners[1] - corners[0]).perp_dot(corners[2] - corners[0]);
        if !double_sided && !(area > 0.) {
            return false;
        }
        let far_depth = points[0].z.max(points[1].z).max(points[2].z);
        self.stamp_polygon(corners, far_depth, margin)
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
pub(super) struct MeshView {
    pub skinned: bool,
    /// Index count.
    pub count: u32,
    pub bounds: [Vec3; 2],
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
        }
    };
    cull(
        groups,
        view,
        base,
        visible_count,
        limits,
        track_sources,
        mesh,
    )
}

fn cull(
    groups: &[DrawGroup],
    (camera, size): ([f32; 16], [u32; 2]),
    base: usize,
    visible_count: usize,
    limits: &wgpu::Limits,
    track_sources: bool,
    mesh_of: impl Fn(&DrawGroup) -> MeshView,
) -> ColorRanges {
    let projection = Projection {
        camera: Mat4::from_cols_array(&camera),
        absolute_camera: Mat4::from_cols_array(&camera.map(f32::abs)),
        margin: Vec2::new(4. / size[0] as f32, 4. / size[1] as f32),
    };
    let seeds = discover(&projection, groups);
    if seeds.is_empty() {
        return ColorRanges::default();
    }
    let cell_margin = projection.margin + Vec2::splat(1. / SIDE as f32);
    let Some(depth) = Depth::build(&seeds, cell_margin) else {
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
        for triangle in cube.indices.chunks_exact(3) {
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
        ranges.hidden
    }

    /// The stage's view of a group's mesh, from the CPU source.
    fn test_mesh_view(group: &DrawGroup) -> MeshView {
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
}
