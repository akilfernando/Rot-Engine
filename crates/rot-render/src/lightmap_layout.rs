//! Where each texel of a baked lightmap lies on a mesh.
//!
//! A mesh's triangles that share vertices form a group. A group whose
//! triangles all face nearly the same way is a flat chart: it is projected
//! onto its plane, in texels, and given a rectangle with a border of
//! [`BORDER`] texels on each side. The rectangles are packed into rows of one
//! rectangle per mesh. A group that is not flat keeps the per-vertex bake,
//! and so does a whole mesh that has no flat group or does not fit
//! [`MAX_SIDE`].
//!
//! Each vertex belongs to one group, so one lightmap coordinate per vertex
//! is enough and the mesh needs no new vertex data. The layout depends only
//! on the mesh and the texel density along its three axes, so a renderer
//! lays it out again from the same numbers when it draws.
//!
//! Only `+`, `-`, `*`, `/` and `sqrt` are used, so the layout is the same on
//! every platform.
use glam::{Vec2, Vec3};
use rot_assets::Mesh;

/// Changes whenever the same inputs would lay out differently.
pub const LAYOUT_VERSION: u32 = 2;
/// Texels around each chart. The four texels a fragment blends stay one
/// texel inside its chart's rectangle.
pub const BORDER: u32 = 2;
/// Longest side of one mesh's lightmap, in texels.
pub const MAX_SIDE: u32 = 2048;
/// Most charts one mesh lays out.
pub const MAX_CHARTS: usize = 4096;
/// Smallest cosine between a chart's triangles and its plane: about 8°.
const FLAT: f32 = 0.99;
/// Density steps: densities are multiples of 1/256 texel a unit, which a
/// scene file stores exactly.
const STEPS: f32 = 256.0;

/// Why a mesh keeps the per-vertex bake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// No group of triangles is flat.
    NoFlatChart,
    /// More than [`MAX_CHARTS`] flat groups.
    TooManyCharts,
    /// A chart or the packed rectangle is longer than [`MAX_SIDE`].
    TooLarge,
    /// Indices outside the vertices, or a density that is not positive.
    Invalid,
}

/// One chart's rectangle in its mesh's lightmap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }

    #[cfg(test)]
    fn overlaps(&self, other: &Self) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.height
            && other.y < self.y + self.height
    }
}

/// One flat chart.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub rect: Rect,
    /// The mesh's triangles in it, by triangle index.
    pub triangles: Vec<u32>,
}

/// A mesh's lightmap layout.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub width: u32,
    pub height: u32,
    /// Each vertex's lightmap coordinate in texels, texel centres at `.5`;
    /// None where the vertex keeps the per-vertex bake.
    pub coords: Vec<Option<[f32; 2]>>,
    pub charts: Vec<Chart>,
}

impl Layout {
    pub fn texels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// The chart a texel belongs to, by index: one per texel, `u32::MAX`
    /// for texels between charts.
    pub fn owners(&self) -> Vec<u32> {
        let mut owners = vec![u32::MAX; self.texels() as usize];
        for (index, chart) in self.charts.iter().enumerate() {
            let rect = chart.rect;
            for y in rect.y..rect.y + rect.height {
                let row = (y * self.width) as usize;
                owners[row + rect.x as usize..row + (rect.x + rect.width) as usize]
                    .fill(index as u32);
            }
        }
        owners
    }
}

/// Texels along each of a mesh's axes for a piece drawn with `matrix`:
/// `texels_per_metre` times the length of each axis in the world, in steps
/// of 1/256.
pub fn density(matrix: glam::Mat4, texels_per_metre: f32) -> [f32; 3] {
    [matrix.x_axis, matrix.y_axis, matrix.z_axis].map(|axis| {
        let value = axis.truncate().length() * texels_per_metre;
        if value.is_finite() {
            ((value * STEPS).round() / STEPS).max(1.0 / STEPS)
        } else {
            0.0
        }
    })
}

/// A small union-find over vertices.
fn root(parents: &mut [u32], mut at: u32) -> u32 {
    while parents[at as usize] != at {
        let up = parents[parents[at as usize] as usize];
        parents[at as usize] = up;
        at = up;
    }
    at
}

/// A unit vector across `normal`.
fn across(normal: Vec3) -> Vec3 {
    let sign = 1.0_f32.copysign(normal.z);
    let a = -1.0 / (sign + normal.z);
    let b = normal.x * normal.y * a;
    Vec3::new(
        1.0 + sign * normal.x * normal.x * a,
        sign * b,
        -sign * normal.x,
    )
}

/// Place the charts in `order` along rows at most `row_width` wide (a wider
/// chart has a row of its own); the rectangles and the size they fill.
fn shelves(sizes: &[[u32; 2]], order: &[usize], row_width: u32) -> (Vec<Rect>, u32, u32) {
    let empty = Rect {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    };
    let mut rects = vec![empty; sizes.len()];
    let (mut x, mut y, mut row_height, mut width) = (0u32, 0u32, 0u32, 0u32);
    for &index in order {
        let [chart_width, chart_height] = sizes[index];
        if x > 0 && x + chart_width > row_width {
            y += row_height;
            x = 0;
            row_height = 0;
        }
        rects[index] = Rect {
            x,
            y,
            width: chart_width,
            height: chart_height,
        };
        x += chart_width;
        width = width.max(x);
        row_height = row_height.max(chart_height);
    }
    (rects, width, y + row_height)
}

/// Lay out `mesh` at `density` texels along each of its axes.
pub fn layout(mesh: &Mesh, density: [f32; 3]) -> Result<Layout, Fallback> {
    let count = mesh.vertices.len();
    let triangles = mesh.indices.as_chunks::<3>();
    if !triangles.1.is_empty()
        || mesh.indices.iter().any(|&index| index as usize >= count)
        || count > u32::MAX as usize
        || density
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return Err(Fallback::Invalid);
    }
    let triangles = triangles.0;
    let scale = Vec3::from_array(density);
    let points: Vec<Vec3> = mesh
        .vertices
        .iter()
        .map(|vertex| Vec3::from_array(vertex.position) * scale)
        .collect();
    if points.iter().any(|point| !point.is_finite()) {
        return Err(Fallback::Invalid);
    }

    // Group triangles that share vertices, in order of their first triangle.
    let mut parents: Vec<u32> = (0..count as u32).collect();
    for corners in triangles {
        for &corner in &corners[1..] {
            let (a, b) = (root(&mut parents, corners[0]), root(&mut parents, corner));
            if a != b {
                parents[a.max(b) as usize] = a.min(b);
            }
        }
    }
    let mut group_of_root = vec![u32::MAX; count];
    let mut groups: Vec<Vec<u32>> = Vec::new();
    for (index, corners) in triangles.iter().enumerate() {
        let top = root(&mut parents, corners[0]) as usize;
        if group_of_root[top] == u32::MAX {
            group_of_root[top] = groups.len() as u32;
            groups.push(Vec::new());
        }
        groups[group_of_root[top] as usize].push(index as u32);
    }

    // Flat groups become charts, projected onto their plane.
    struct Flat {
        triangles: Vec<u32>,
        tangent: Vec3,
        bitangent: Vec3,
        low: Vec2,
        width: u32,
        height: u32,
    }
    let mut flats = Vec::new();
    for group in groups {
        let mut sum = Vec3::ZERO;
        let mut largest = (0.0_f32, [Vec3::ZERO; 3]);
        let corners_of = |triangle: u32| triangles[triangle as usize].map(|c| points[c as usize]);
        for &triangle in &group {
            let [a, b, c] = corners_of(triangle);
            let cross = (b - a).cross(c - a);
            sum += cross;
            if cross.length_squared() > largest.0 {
                largest = (cross.length_squared(), [b - a, c - b, a - c]);
            }
        }
        let Some(normal) = sum.try_normalize() else {
            continue;
        };
        let flat = group.iter().all(|&triangle| {
            let [a, b, c] = corners_of(triangle);
            let cross = (b - a).cross(c - a);
            // Slivers and points have no direction of their own.
            cross.length_squared() <= sum.length_squared() * 1.0e-12
                || cross.normalize().dot(normal) >= FLAT
        });
        if !flat {
            continue;
        }
        // Of the mesh's axes and the edges of the largest triangle, the
        // direction that gives the smallest rectangle: a face along the
        // axes stays along them, and a slanted wall lines up with its edge.
        let bounds = |tangent: Vec3| {
            let bitangent = normal.cross(tangent);
            let (mut low, mut high) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
            for &triangle in &group {
                for point in corners_of(triangle) {
                    let at = Vec2::new(point.dot(tangent), point.dot(bitangent));
                    low = low.min(at);
                    high = high.max(at);
                }
            }
            (low, high)
        };
        let mut best: Option<(f32, Vec3, Vec2, Vec2)> = None;
        for direction in [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .chain(largest.1)
            .chain([across(normal)])
        {
            // A direction along the normal leaves only rounding, which points
            // anywhere: often back along the normal, where every point of the
            // chart would fall on one texel.
            let along = direction - normal * direction.dot(normal);
            if along.length_squared() <= direction.length_squared() * 1.0e-6 {
                continue;
            }
            let Some(tangent) = along.try_normalize() else {
                continue;
            };
            let (low, high) = bounds(tangent);
            let size = high - low;
            let area = (size.x.ceil() + 1.0) * (size.y.ceil() + 1.0);
            if best.is_none_or(|(smallest, ..)| area < smallest) {
                best = Some((area, tangent, low, high));
            }
        }
        let Some((_, mut tangent, mut low, mut high)) = best else {
            continue;
        };
        let mut bitangent = normal.cross(tangent);
        // Lie each chart along its long side, so rows of charts fill well.
        if high.y - low.y > high.x - low.x {
            (tangent, bitangent) = (bitangent, tangent);
            let swap = |at: Vec2| Vec2::new(at.y, at.x);
            (low, high) = (swap(low), swap(high));
        }
        let extent = high - low;
        let side = |length: f32| -> Option<u32> {
            let texels = length.ceil().max(1.0) + (2 * BORDER) as f32;
            (texels <= MAX_SIDE as f32).then_some(texels as u32)
        };
        let (Some(width), Some(height)) = (side(extent.x), side(extent.y)) else {
            return Err(Fallback::TooLarge);
        };
        flats.push(Flat {
            triangles: group,
            tangent,
            bitangent,
            low,
            width,
            height,
        });
        if flats.len() > MAX_CHARTS {
            return Err(Fallback::TooManyCharts);
        }
    }
    if flats.is_empty() {
        return Err(Fallback::NoFlatChart);
    }

    // Rows of charts, tallest first, about as wide as the total is tall.
    let mut order: Vec<usize> = (0..flats.len()).collect();
    order.sort_by(|&a, &b| {
        (flats[b].height, flats[b].width, a).cmp(&(flats[a].height, flats[a].width, b))
    });
    let area: u64 = flats
        .iter()
        .map(|flat| u64::from(flat.width) * u64::from(flat.height))
        .sum();
    let widest = flats.iter().map(|flat| flat.width).max().unwrap_or(1);
    let square = widest.max((area as f64).sqrt().ceil() as u32);
    // Rows as wide as the square first; too tall, rows the widest allowed.
    let sizes: Vec<[u32; 2]> = flats.iter().map(|flat| [flat.width, flat.height]).collect();
    let (mut rects, mut width, mut height) = shelves(&sizes, &order, square);
    if height > MAX_SIDE && square < MAX_SIDE {
        (rects, width, height) = shelves(&sizes, &order, MAX_SIDE);
    }
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(Fallback::TooLarge);
    }

    let mut coords = vec![None; count];
    let mut charts = Vec::with_capacity(flats.len());
    for (flat, rect) in flats.into_iter().zip(rects) {
        let origin = Vec2::new((rect.x + BORDER) as f32, (rect.y + BORDER) as f32);
        for &triangle in &flat.triangles {
            for corner in triangles[triangle as usize] {
                let point = points[corner as usize];
                let at = Vec2::new(point.dot(flat.tangent), point.dot(flat.bitangent));
                coords[corner as usize] = Some((at - flat.low + origin).to_array());
            }
        }
        charts.push(Chart {
            rect,
            triangles: flat.triangles,
        });
    }
    Ok(Layout {
        width,
        height,
        coords,
        charts,
    })
}

#[cfg(test)]
#[path = "lightmap_layout_tests.rs"]
mod tests;
