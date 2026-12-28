//! The per-texel part of a lighting bake.
//!
//! Each texel of a chart's rectangle that a chart triangle touches is traced
//! at the triangle's point nearest the texel's centre, so the texels a
//! fragment blends at a chart's edge hold the light at that edge. The other
//! texels of the rectangle, and texels inside other geometry, then take the
//! mean of their neighbours in the same chart, ring by ring outward.
use super::{run, triangle_indices, Cancelled, Input, Tracer, VertexState};
use crate::lightmap_layout::Layout;
use glam::{Vec2, Vec3};
use std::{
    num::NonZeroUsize,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

/// How far from a texel's centre a triangle still counts as touching it:
/// a little more than half the diagonal.
const REACH: f32 = 0.75;
const NONE: u32 = u32::MAX;

/// Where one texel is traced: a triangle of its surface and the
/// barycentric weights of its second and third corners.
#[derive(Clone, Copy)]
struct Sample {
    surface: u32,
    triangle: u32,
    u: f32,
    v: f32,
}

const EMPTY: Sample = Sample {
    surface: NONE,
    triangle: NONE,
    u: 0.0,
    v: 0.0,
};

/// The point of triangle `abc` nearest `p`, as its squared distance and
/// the weights of `b` and `c` (Ericson, Real-Time Collision Detection 5.1.5).
fn nearest(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> (f32, f32, f32) {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let at = |u: f32, v: f32| (p - (a + ab * u + ac * v)).length_squared();
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (at(0.0, 0.0), 0.0, 0.0);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (at(1.0, 0.0), 1.0, 0.0);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let u = d1 / (d1 - d3);
        return (at(u, 0.0), u, 0.0);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (at(0.0, 1.0), 0.0, 1.0);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let v = d2 / (d2 - d6);
        return (at(0.0, v), 0.0, v);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (at(1.0 - w, w), 1.0 - w, w);
    }
    let denominator = 1.0 / (va + vb + vc);
    let (u, v) = (vb * denominator, vc * denominator);
    (at(u, v), u, v)
}

/// Choose where each texel of one lightmap is traced.
fn choose(surface: u32, triangles: &[u32], layout: &Layout, samples: &mut [Sample]) {
    let mut best = vec![f32::INFINITY; samples.len()];
    let width = layout.width as usize;
    for chart in &layout.charts {
        let rect = chart.rect;
        for &triangle in &chart.triangles {
            let at = triangle as usize * 3;
            let corner =
                |index: usize| layout.coords[triangles[at + index] as usize].map(Vec2::from_array);
            let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
                continue;
            };
            if (b - a).perp_dot(c - a).abs() <= 1.0e-8 {
                continue;
            }
            // Texels whose centre is within REACH of the triangle's box.
            let low = (a.min(b).min(c) - Vec2::splat(REACH + 0.5)).floor();
            let high = (a.max(b).max(c) + Vec2::splat(REACH - 0.5)).ceil();
            let xs = (low.x as i64).max(i64::from(rect.x))
                ..=(high.x as i64).min(i64::from(rect.x + rect.width) - 1);
            let ys = (low.y as i64).max(i64::from(rect.y))
                ..=(high.y as i64).min(i64::from(rect.y + rect.height) - 1);
            for y in ys {
                for x in xs.clone() {
                    let centre = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let (distance, u, v) = nearest(centre, a, b, c);
                    let texel = y as usize * width + x as usize;
                    if distance <= REACH * REACH && distance < best[texel] {
                        best[texel] = distance;
                        samples[texel] = Sample {
                            surface,
                            triangle,
                            u,
                            v,
                        };
                    }
                }
            }
        }
    }
}

impl Tracer<'_> {
    fn texel(&self, sample: &Sample) -> ([f32; 3], VertexState) {
        if sample.surface == NONE {
            return ([0.0; 3], VertexState::Rejected);
        }
        let surface = &self.input.surfaces[sample.surface as usize];
        let corners = triangle_indices(surface, sample.triangle as usize).map(|i| i as usize);
        let weights = [1.0 - sample.u - sample.v, sample.u, sample.v];
        let blend = |values: &[Vec3]| {
            corners
                .iter()
                .zip(weights)
                .fold(Vec3::ZERO, |sum, (&corner, weight)| {
                    sum + values[corner] * weight
                })
        };
        let position = blend(&surface.positions);
        let [a, b, c] = corners.map(|corner| surface.positions[corner]);
        let mut normal = blend(&surface.normals).normalize_or_zero();
        if normal == Vec3::ZERO {
            normal = (b - a).cross(c - a).normalize_or_zero();
        }
        self.point(position, normal, Some((a + b + c) / 3.0))
    }
}

/// Trace the lightmaps of `layouts` after the vertex values, and fill the
/// texels no triangle reached. Returns each lightmap's surface and first
/// value.
pub(super) fn trace(
    tracer: &Tracer<'_>,
    layouts: &[Option<Layout>],
    spans: &[(usize, usize)],
    values: &mut Vec<[f32; 3]>,
    threads: NonZeroUsize,
    cancel: &AtomicBool,
    progress: &AtomicUsize,
) -> Result<Vec<(usize, usize)>, Cancelled> {
    let input: &Input = tracer.input;
    let first = values.len();
    let mut maps = Vec::new();
    let mut total = 0usize;
    for (index, layout) in layouts.iter().enumerate() {
        let Some(layout) = layout else { continue };
        if !input.surfaces.get(index).is_some_and(|s| s.receives) {
            continue;
        }
        maps.push((index, first + total));
        total += layout.texels() as usize;
    }
    if maps.is_empty() {
        return Ok(maps);
    }
    let mut samples = vec![EMPTY; total];
    for &(index, start) in &maps {
        let layout = layouts[index].as_ref().expect("a lightmap");
        let texels = layout.texels() as usize;
        choose(
            index as u32,
            &input.surfaces[index].indices,
            layout,
            &mut samples[start - first..start - first + texels],
        );
    }
    values.resize(first + total, [0.0; 3]);
    let mut states = vec![VertexState::Open; total];
    let finished = run(
        &mut values[first..],
        &mut states,
        &samples,
        threads,
        cancel,
        progress,
        |sample| tracer.texel(sample),
    );
    drop(samples);
    if !finished || cancel.load(Ordering::Acquire) {
        return Err(Cancelled);
    }
    for &(index, start) in &maps {
        let layout = layouts[index].as_ref().expect("a lightmap");
        let texels = layout.texels() as usize;
        let vertex_start = spans
            .iter()
            .find(|(surface, _)| *surface == index)
            .map(|&(_, start)| start);
        let per_vertex = |chart: usize, values: &[[f32; 3]]| -> [f32; 3] {
            let Some(vertex_start) = vertex_start else {
                return [0.0; 3];
            };
            let indices = &input.surfaces[index].indices;
            let mut sum = Vec3::ZERO;
            let mut count = 0.0;
            for &triangle in &layout.charts[chart].triangles {
                for corner in &indices[triangle as usize * 3..triangle as usize * 3 + 3] {
                    sum += Vec3::from_array(values[vertex_start + *corner as usize]);
                    count += 1.0;
                }
            }
            (sum / f32::max(count, 1.0)).to_array()
        };
        let (head, map) = values.split_at_mut(start);
        let map = &mut map[..texels];
        let states = &states[start - first..start - first + texels];
        dilate(layout, map, states, |chart| per_vertex(chart, head));
    }
    Ok(maps)
}

/// Give every texel of each chart that was not traced, or was traced
/// inside other geometry, the mean of its traced neighbours in the chart,
/// ring by ring. A chart with no traced texel takes `fallback`.
fn dilate(
    layout: &Layout,
    values: &mut [[f32; 3]],
    states: &[VertexState],
    fallback: impl Fn(usize) -> [f32; 3],
) {
    let (width, height) = (layout.width as usize, layout.height as usize);
    let owners = layout.owners();
    // 0 for a traced texel, the ring a filled one was filled in, or NONE.
    let mut rings: Vec<u32> = states
        .iter()
        .zip(&owners)
        .map(|(state, owner)| {
            if *owner != NONE && *state != VertexState::Rejected {
                0
            } else {
                NONE
            }
        })
        .collect();
    let neighbours = |texel: usize| {
        let (x, y) = ((texel % width) as i64, (texel / width) as i64);
        (-1i64..=1)
            .flat_map(move |dy| (-1i64..=1).map(move |dx| (dx, dy)))
            .filter(|&offset| offset != (0, 0))
            .filter_map(move |(dx, dy)| {
                let (nx, ny) = (x + dx, y + dy);
                (nx >= 0 && ny >= 0 && (nx as usize) < width && (ny as usize) < height)
                    .then(|| ny as usize * width + nx as usize)
            })
    };
    let mut frontier: Vec<usize> = (0..rings.len())
        .filter(|&texel| {
            rings[texel] == NONE
                && owners[texel] != NONE
                && neighbours(texel).any(|n| rings[n] == 0 && owners[n] == owners[texel])
        })
        .collect();
    let mut ring = 1;
    let mut queued = vec![false; rings.len()];
    for &texel in &frontier {
        queued[texel] = true;
    }
    while !frontier.is_empty() {
        for &texel in &frontier {
            let mut sum = Vec3::ZERO;
            let mut count = 0.0;
            for n in neighbours(texel) {
                if rings[n] < ring && owners[n] == owners[texel] {
                    sum += Vec3::from_array(values[n]);
                    count += 1.0;
                }
            }
            values[texel] = (sum / f32::max(count, 1.0)).to_array();
        }
        for &texel in &frontier {
            rings[texel] = ring;
        }
        let mut next = Vec::new();
        for &texel in &frontier {
            for n in neighbours(texel) {
                if rings[n] == NONE && !queued[n] && owners[n] == owners[texel] {
                    queued[n] = true;
                    next.push(n);
                }
            }
        }
        frontier = next;
        ring += 1;
    }
    for (texel, ring) in rings.iter().enumerate() {
        if *ring == NONE && owners[texel] != NONE {
            values[texel] = fallback(owners[texel] as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightmap_nearest_point_on_a_triangle() {
        let (a, b, c) = (Vec2::ZERO, Vec2::new(4.0, 0.0), Vec2::new(0.0, 4.0));
        let (distance, u, v) = nearest(Vec2::new(1.0, 1.0), a, b, c);
        assert_eq!((distance, u, v), (0.0, 0.25, 0.25));
        let (distance, u, v) = nearest(Vec2::new(2.0, -0.5), a, b, c);
        assert_eq!((distance, u, v), (0.25, 0.5, 0.0));
        let (distance, ..) = nearest(Vec2::new(3.0, 3.0), a, b, c);
        assert!((distance - 2.0).abs() < 1e-5);
    }
}
