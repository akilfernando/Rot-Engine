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
        let absolute_local = bounds[0].abs().max(bounds[1].abs()).extend(1.);
        let absolute_model = Mat4::from_cols(
            model.x_axis.abs(),
            model.y_axis.abs(),
            model.z_axis.abs(),
            model.w_axis.abs(),
        );
        // Bound f32 differences from rearranged/fused shader dot products and
        // cancellation in the world and clip transforms. The screen/depth
        // expansion below covers this error only for well-conditioned points.
        let magnitude =
            self.absolute_camera * (absolute_model * absolute_local).truncate().extend(1.);
        let error = magnitude * 4e-6;
        let mut projected = [Vec3::ZERO; 8];
        for (i, point) in projected.iter_mut().enumerate() {
            let local = Vec4::new(
                bounds[i & 1].x,
                bounds[i >> 1 & 1].y,
                bounds[i >> 2 & 1].z,
                1.,
            );
            // Match the built-in vertex shader's two transforms and .xyz.
            let clip = self.camera * (model * local).truncate().extend(1.);
            if !clip.is_finite() || clip.w < 1e-4 {
                return None;
            }
            *point = clip.truncate() / clip.w;
            if point.z <= DEPTH_SLOP || point.z >= 1. - DEPTH_SLOP {
                return None;
            }
            // Extreme offscreen projections could make edge tests ill-conditioned.
            if point.x.abs().max(point.y.abs()) > 8. {
                return None;
            }
            let projected_error = error.truncate() + point.abs() * error.w;
            let tolerance = self.margin.extend(DEPTH_SLOP) * (0.25 * (clip.w - error.w));
            if !projected_error.cmple(tolerance).all() {
                return None;
            }
        }
        Some(projected)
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
    fn build(seeds: &[Seed], margin: Vec2) -> Option<Self> {
        let mut depth = Self { cells: [1.; CELLS] };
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
            let area = (corners[1] - corners[0]).perp_dot(corners[2] - corners[0]);
            if area.abs() < 1e-6 {
                continue;
            }
            let [low, high] = corners
                .iter()
                .fold([corners[0]; 2], |[low, high], &p| [low.min(p), high.max(p)]);
            let [first_x, first_y] = cell(low);
            let [last_x, last_y] = cell(high);
            let edges = std::array::from_fn::<_, 4, _>(|i| {
                let p = corners[i];
                let edge = corners[(i + 1) % 4] - p;
                let normal = Vec2::new(-edge.y, edge.x) * area.signum();
                (normal, -normal.dot(p) - normal.abs().dot(margin) - 1e-6)
            });
            for y in first_y..=last_y {
                for x in first_x..=last_x {
                    let center = Vec2::new(center(x), center(y));
                    if edges
                        .iter()
                        .all(|(normal, bias)| normal.dot(center) + bias > 0.)
                    {
                        let i = y * SIDE + x;
                        self.cells[i] = self.cells[i].min(seed.far_depth + DEPTH_SLOP);
                        covered = true;
                    }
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

pub(super) fn prepare(
    r: &SharedResources,
    groups: &[DrawGroup],
    (camera, size): ([f32; 16], [u32; 2]),
    base: usize,
    visible_count: usize,
    limits: &wgpu::Limits,
    track_sources: bool,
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
        let mesh = r.builtins.group_mesh(group, &r.meshes);
        if mesh.skin.is_some() || mesh.count == 0 {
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
