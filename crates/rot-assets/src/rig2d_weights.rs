//! How far each point of a rig follows each bone.
//!
//! A bone pulls on a point by how near it is, going inside the shape: along
//! a straight line where nothing is in the way, else from point to point
//! along the triangles. The nearer of two bones wins by the fourth power of
//! the distances, and two passes over neighbouring points soften the change.
use super::{thousandths, Rig2d};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

type Point = [f64; 2];

fn point(at: [f32; 2]) -> Point {
    at.map(f64::from)
}

fn apart(a: Point, b: Point) -> f64 {
    let (x, y) = (a[0] - b[0], a[1] - b[1]);
    (x * x + y * y).sqrt()
}

fn turn(a: Point, b: Point, c: Point) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// The point of the segment from `a` to `b` nearest `p`.
fn nearest(a: Point, b: Point, p: Point) -> Point {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let square = dx * dx + dy * dy;
    let along = if square > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / square).clamp(0.0, 1.0)
    } else {
        0.0
    };
    [a[0] + along * dx, a[1] + along * dy]
}

/// The bone whose line is nearest a point, whatever is in between, leaving
/// out `not`.
pub(super) fn nearest_bone(rig: &Rig2d, index: usize, not: Option<usize>) -> Option<usize> {
    let p = point(rig.points[index]);
    let mut best: Option<(usize, f64)> = None;
    for (index, bone) in rig.bones.iter().enumerate() {
        let far = apart(p, nearest(point(bone.from), point(bone.to), p));
        if Some(index) != not && best.is_none_or(|(_, least)| far < least) {
            best = Some((index, far));
        }
    }
    best.map(|(index, _)| index)
}

struct Shape {
    points: Vec<Point>,
    /// The outline's edges as point indices.
    edges: Vec<[usize; 2]>,
    /// Each point's neighbours along the triangles, in rising order.
    beside: Vec<Vec<usize>>,
}

impl Shape {
    fn of(rig: &Rig2d) -> Self {
        let mut beside = vec![Vec::new(); rig.points.len()];
        for corners in &rig.triangles {
            for side in 0..3 {
                let [a, b] = [corners[side] as usize, corners[(side + 1) % 3] as usize];
                beside[a].push(b);
                beside[b].push(a);
            }
        }
        for list in &mut beside {
            list.sort_unstable();
            list.dedup();
        }
        Self {
            points: rig.points.iter().copied().map(point).collect(),
            edges: (rig.outline.iter())
                .flat_map(|ring| {
                    (0..ring.len()).map(|i| [ring[i] as usize, ring[(i + 1) % ring.len()] as usize])
                })
                .collect(),
            beside,
        }
    }

    fn holds(&self, p: Point) -> bool {
        let crossings = (self.edges.iter())
            .map(|&[a, b]| (self.points[a], self.points[b]))
            .filter(|(a, b)| (a[1] <= p[1]) != (b[1] <= p[1]))
            .filter(|&(a, b)| {
                let (low, high) = if a[1] < b[1] { (a, b) } else { (b, a) };
                turn(low, high, p) > 0.0
            })
            .count();
        crossings % 2 == 1
    }

    /// Whether the line from a point of the mesh to `to` stays inside.
    fn sees(&self, from: usize, to: Point) -> bool {
        let start = self.points[from];
        self.edges.iter().all(|&[a, b]| {
            if a == from || b == from {
                return true;
            }
            let (a, b) = (self.points[a], self.points[b]);
            let (one, two) = (turn(start, to, a), turn(start, to, b));
            let (three, four) = (turn(a, b, start), turn(a, b, to));
            one * two > 0.0 || three * four > 0.0
        })
    }

    /// The parts of a line that are inside, a little short of the outline.
    fn inside(&self, a: Point, b: Point) -> Vec<[Point; 2]> {
        let mut cuts = vec![0.0, 1.0];
        for &[c, d] in &self.edges {
            let (c, d) = (self.points[c], self.points[d]);
            let (one, two) = (turn(c, d, a), turn(c, d, b));
            if (one > 0.0) != (two > 0.0) && turn(a, b, c) * turn(a, b, d) <= 0.0 {
                cuts.push(one / (one - two));
            }
        }
        cuts.sort_by(f64::total_cmp);
        let length = apart(a, b);
        let at = |along: f64| [a[0] + (b[0] - a[0]) * along, a[1] + (b[1] - a[1]) * along];
        cuts.windows(2)
            .filter(|pair| (pair[1] - pair[0]) * length > 1e-6)
            .filter(|pair| self.holds(at((pair[0] + pair[1]) / 2.0)))
            .map(|pair| {
                let short = (0.25 / length).min((pair[1] - pair[0]) / 4.0);
                [at(pair[0] + short), at(pair[1] - short)]
            })
            .collect()
    }

    /// How far each point is from a bone, going inside the shape; infinite
    /// where no way leads.
    fn distances(&self, from: Point, to: Point) -> Vec<f64> {
        let lines = self.inside(from, to);
        let mut far = vec![f64::INFINITY; self.points.len()];
        if lines.is_empty() {
            // A bone outside the shape reaches in at the point nearest it.
            let mut best = (0, f64::INFINITY);
            for (index, &p) in self.points.iter().enumerate() {
                let away = apart(p, nearest(from, to, p));
                if away < best.1 {
                    best = (index, away);
                }
            }
            if let Some(slot) = far.get_mut(best.0) {
                *slot = best.1;
            }
        }
        for &[a, b] in &lines {
            for (index, &p) in self.points.iter().enumerate() {
                let q = nearest(a, b, p);
                let away = apart(p, q);
                if away < far[index] && self.sees(index, q) {
                    far[index] = away;
                }
            }
        }
        // Distances are not negative, so their bits order as they do.
        let mut heap: BinaryHeap<Reverse<(u64, usize)>> = (far.iter().enumerate())
            .filter(|(_, away)| away.is_finite())
            .map(|(index, away)| Reverse((away.to_bits(), index)))
            .collect();
        while let Some(Reverse((bits, index))) = heap.pop() {
            let away = f64::from_bits(bits);
            if away > far[index] {
                continue;
            }
            for &next in &self.beside[index] {
                let through = away + apart(self.points[index], self.points[next]);
                if through < far[next] {
                    far[next] = through;
                    heap.push(Reverse((through.to_bits(), next)));
                }
            }
        }
        far
    }
}

pub(super) fn from_bones(rig: &Rig2d) -> Vec<Vec<(u32, f32)>> {
    let count = rig.points.len();
    if rig.bones.is_empty() {
        return vec![Vec::new(); count];
    }
    let shape = Shape::of(rig);
    let far: Vec<Vec<f64>> = (rig.bones.iter())
        .map(|bone| shape.distances(point(bone.from), point(bone.to)))
        .collect();
    // Keeps a point on a bone from being infinitely near it.
    let near = 0.5;
    let mut shares: Vec<Vec<f64>> = (0..count)
        .map(|index| {
            let mut row: Vec<f64> = (far.iter())
                .map(|bone| {
                    let near = 1.0 / (bone[index] + near);
                    near * near * near * near
                })
                .collect();
            let sum: f64 = row.iter().sum();
            if sum > 0.0 {
                row.iter_mut().for_each(|share| *share /= sum);
            } else {
                // No bone is in this part of the picture.
                row[nearest_bone(rig, index, None).expect("a rig with bones")] = 1.0;
            }
            row
        })
        .collect();
    for _ in 0..2 {
        let before = shares.clone();
        for (index, row) in shares.iter_mut().enumerate() {
            let beside = &shape.beside[index];
            if beside.is_empty() {
                continue;
            }
            for (bone, share) in row.iter_mut().enumerate() {
                let around: f64 = beside.iter().map(|&next| before[next][bone]).sum();
                *share = (before[index][bone] + around / beside.len() as f64) / 2.0;
            }
        }
    }
    shares
        .into_iter()
        .map(|row| {
            let mut held: Vec<(u32, f64)> = (row.into_iter().enumerate())
                .filter(|&(_, share)| share >= 0.005)
                .map(|(bone, share)| (bone as u32, share))
                .collect();
            thousandths(&mut held)
        })
        .collect()
}
