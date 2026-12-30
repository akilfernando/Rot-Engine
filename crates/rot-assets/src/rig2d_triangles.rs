//! Triangles between the outlines of a shape, with points inside it.
//!
//! The points inside lie on rows a triangle's height apart. All points are
//! put in one at a time as Bowyer and Watson describe
//! (https://en.wikipedia.org/wiki/Bowyer%E2%80%93Watson_algorithm), the
//! outline's edges are then forced in by swapping the diagonals that cross
//! them, and what lies outside is dropped. Points are whole pixels and every
//! test is exact.
use super::outline::{turn, Shape};
use super::Rig2d;
use crate::{error, AssetError};
use std::collections::{HashMap, HashSet, VecDeque};

pub(super) struct Filled {
    /// The outline as point indices.
    pub rings: Vec<Vec<u32>>,
    pub points: Vec<[i32; 2]>,
    pub triangles: Vec<[u32; 3]>,
}

fn too_many() -> AssetError {
    error(format!(
        "The mesh needs more than {} points. Lower Detail or raise Alpha.",
        Rig2d::MAX_POINTS
    ))
}

fn failed() -> AssetError {
    error("No mesh fits this outline. Try another Detail.")
}

pub(super) fn fill(shape: &Shape) -> Result<Filled, AssetError> {
    let mut points: Vec<[i32; 2]> = Vec::new();
    let mut index = HashMap::new();
    let mut rings = Vec::new();
    for ring in &shape.rings {
        let ring: Vec<u32> = (ring.iter())
            .map(|&point| {
                *index.entry(point).or_insert_with(|| {
                    points.push(point);
                    points.len() as u32 - 1
                })
            })
            .collect();
        rings.push(ring);
        if points.len() > Rig2d::MAX_POINTS {
            return Err(too_many());
        }
    }
    let edges: Vec<[u32; 2]> = (rings.iter())
        .flat_map(|ring| (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]]))
        .collect();
    inner_points(&mut points, &edges, shape.spacing)?;
    let mut net = Net::new(&points);
    for point in 0..points.len() as u32 {
        net.insert(point)?;
    }
    // Most of the outline is there already. Edges of it never cross, so
    // forcing one in never takes another out.
    let there = net.sides();
    for &[a, b] in &edges {
        if !there.contains(&[a, b]) && !there.contains(&[b, a]) {
            net.force(a, b)?;
        }
    }
    let mut triangles = net.inside(&edges);
    if triangles.is_empty() {
        return Err(failed());
    }
    if triangles.len() > Rig2d::MAX_TRIANGLES {
        return Err(too_many());
    }
    triangles.sort_unstable();
    Ok(Filled {
        rings,
        points,
        triangles,
    })
}

/// Rows of points inside the outline and not too near it.
fn inner_points(
    points: &mut Vec<[i32; 2]>,
    edges: &[[u32; 2]],
    spacing: f64,
) -> Result<(), AssetError> {
    let outline = points.clone();
    let of = |index: u32| outline[index as usize];
    let lo = [0, 1].map(|side| outline.iter().map(|p| p[side]).min().unwrap_or(0));
    let hi = [0, 1].map(|side| outline.iter().map(|p| p[side]).max().unwrap_or(0));
    // An equilateral triangle's height over its side.
    let rows = (f64::from(hi[1] - lo[1]) / (spacing * 0.866)).floor() as i32;
    let near = spacing * 0.55;
    for row in 0..=rows {
        let y = lo[1] + ((f64::from(row) + 0.5) * spacing * 0.866).floor() as i32;
        let across: Vec<[[i32; 2]; 2]> = (edges.iter())
            .map(|&[a, b]| [of(a), of(b)])
            .filter(|[a, b]| (a[1] <= y) != (b[1] <= y))
            .collect();
        let close: Vec<[[i32; 2]; 2]> = (edges.iter())
            .map(|&[a, b]| [of(a), of(b)])
            .filter(|[a, b]| {
                f64::from(a[1].min(b[1]) - y) < near && f64::from(y - a[1].max(b[1])) < near
            })
            .collect();
        let shift = if row % 2 == 0 { 0.5 } else { 0.0 };
        let mut column = 0;
        loop {
            let x = lo[0] + ((f64::from(column) + shift) * spacing).floor() as i32;
            column += 1;
            if x > hi[0] {
                break;
            }
            let point = [x, y];
            // Edges crossed on the way out to the right.
            let crossings = (across.iter())
                .filter(|[a, b]| {
                    let (low, high) = if a[1] < b[1] { (*a, *b) } else { (*b, *a) };
                    turn(low, high, point) > 0
                })
                .count();
            if crossings % 2 == 0 {
                continue;
            }
            let clear = close
                .iter()
                .all(|&[a, b]| super::outline::off_square(a, b, point) >= near * near);
            if clear {
                points.push(point);
                if points.len() > Rig2d::MAX_POINTS {
                    return Err(too_many());
                }
            }
        }
    }
    Ok(())
}

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Triangle {
    corners: [u32; 3],
    /// The triangle across the side from each corner to the next.
    beside: [u32; 3],
    live: bool,
}

/// Triangles that know their neighbours, over the points and three far ones.
struct Net {
    points: Vec<[i32; 2]>,
    own: u32,
    triangles: Vec<Triangle>,
    /// A triangle to start looking from.
    last: u32,
}

impl Net {
    fn new(points: &[[i32; 2]]) -> Self {
        let own = points.len() as u32;
        let mut points = points.to_vec();
        // Far enough that no circle through real points holds them at the
        // sizes a frame may have, and small enough that no test overflows.
        const FAR: i32 = 1 << 24;
        points.extend([[-FAR, -FAR], [FAR, -FAR], [0, FAR]]);
        Self {
            points,
            own,
            triangles: vec![Triangle {
                corners: [own, own + 1, own + 2],
                beside: [NONE; 3],
                live: true,
            }],
            last: 0,
        }
    }

    fn at(&self, index: u32) -> [i32; 2] {
        self.points[index as usize]
    }

    fn turn(&self, a: u32, b: u32, c: u32) -> i64 {
        turn(self.at(a), self.at(b), self.at(c))
    }

    /// Whether `p` is inside the circle through a triangle's corners, which
    /// turn the way `turn` counts above 0.
    fn in_circle(&self, triangle: u32, p: u32) -> bool {
        let p = self.at(p);
        let [a, b, c] = self.triangles[triangle as usize].corners.map(|corner| {
            let at = self.at(corner);
            let (x, y) = (i128::from(at[0] - p[0]), i128::from(at[1] - p[1]));
            [x, y, x * x + y * y]
        });
        let cross = |a: [i128; 3], b: [i128; 3]| a[0] * b[1] - a[1] * b[0];
        a[2] * cross(b, c) + b[2] * cross(c, a) + c[2] * cross(a, b) > 0
    }

    /// The triangle that holds a point, walking toward it.
    fn holding(&self, p: u32) -> Result<u32, AssetError> {
        let mut at = self.last;
        for _ in 0..4 * self.triangles.len() + 16 {
            let triangle = &self.triangles[at as usize];
            let across = (0..3).find(|&side| {
                let [a, b] = [triangle.corners[side], triangle.corners[(side + 1) % 3]];
                self.turn(a, b, p) < 0
            });
            match across {
                None => return Ok(at),
                Some(side) if triangle.beside[side] != NONE => at = triangle.beside[side],
                Some(_) => break,
            }
        }
        Err(failed())
    }

    fn insert(&mut self, p: u32) -> Result<(), AssetError> {
        let first = self.holding(p)?;
        let mut taken = vec![first];
        let mut seen: HashSet<u32> = HashSet::from([first]);
        let mut border: Vec<([u32; 2], u32)> = Vec::new();
        let mut next = 0;
        while let Some(&at) = taken.get(next) {
            next += 1;
            let triangle = self.triangles[at as usize];
            for side in 0..3 {
                let beyond = triangle.beside[side];
                if beyond != NONE && seen.contains(&beyond) {
                    continue;
                }
                if beyond != NONE && self.in_circle(beyond, p) {
                    seen.insert(beyond);
                    taken.push(beyond);
                    continue;
                }
                border.push((
                    [triangle.corners[side], triangle.corners[(side + 1) % 3]],
                    beyond,
                ));
            }
        }
        // A side seen before both of its triangles were taken is not a border.
        border.retain(|(_, beyond)| *beyond == NONE || !seen.contains(beyond));
        for &at in &taken {
            self.triangles[at as usize].live = false;
        }
        // One new triangle on each side of the hole; its other two sides are
        // shared with those that start where it ends and end where it starts.
        let mut starting = HashMap::new();
        let base = self.triangles.len() as u32;
        for (index, &([a, b], beyond)) in border.iter().enumerate() {
            if self.turn(a, b, p) <= 0 {
                return Err(failed());
            }
            let new = base + index as u32;
            starting.insert(a, new);
            self.triangles.push(Triangle {
                corners: [a, b, p],
                beside: [beyond, NONE, NONE],
                live: true,
            });
            if beyond != NONE {
                self.join(beyond, [b, a], new);
            }
        }
        for (index, &([_, b], _)) in border.iter().enumerate() {
            let new = base + index as u32;
            let Some(&after) = starting.get(&b) else {
                return Err(failed());
            };
            self.triangles[new as usize].beside[1] = after;
            self.triangles[after as usize].beside[2] = new;
        }
        self.last = base;
        Ok(())
    }

    /// Set what lies across a triangle's side.
    fn join(&mut self, triangle: u32, side: [u32; 2], beyond: u32) {
        let held = &mut self.triangles[triangle as usize];
        for index in 0..3 {
            if [held.corners[index], held.corners[(index + 1) % 3]] == side {
                held.beside[index] = beyond;
            }
        }
    }

    fn side_of(&self, triangle: u32, side: [u32; 2]) -> Option<usize> {
        let corners = self.triangles[triangle as usize].corners;
        (0..3).find(|&index| [corners[index], corners[(index + 1) % 3]] == side)
    }

    /// The live triangles around a point.
    fn around(&self, point: u32) -> impl Iterator<Item = (u32, &Triangle)> + '_ {
        (self.triangles.iter().enumerate())
            .filter(move |(_, triangle)| triangle.live && triangle.corners.contains(&point))
            .map(|(index, triangle)| (index as u32, triangle))
    }

    fn sides(&self) -> HashSet<[u32; 2]> {
        (self.triangles.iter())
            .filter(|triangle| triangle.live)
            .flat_map(|triangle| {
                let [a, b, c] = triangle.corners;
                [[a, b], [b, c], [c, a]]
            })
            .collect()
    }

    /// Make the edge from `a` to `b` one of the triangles' sides.
    fn force(&mut self, a: u32, b: u32) -> Result<(), AssetError> {
        if (self.around(a)).any(|(_, triangle)| triangle.corners.contains(&b)) {
            return Ok(());
        }
        let crosses = |net: &Self, [c, d]: [u32; 2]| {
            let shares = [a, b].iter().any(|end| *end == c || *end == d);
            let (one, two) = (net.turn(a, b, c), net.turn(a, b, d));
            let (three, four) = (net.turn(c, d, a), net.turn(c, d, b));
            !shares && (one > 0) != (two > 0) && (three > 0) != (four > 0)
        };
        // The sides the edge goes through, from `a` on.
        let mut crossed: VecDeque<[u32; 2]> = VecDeque::new();
        let start = (self.around(a)).find_map(|(index, triangle)| {
            (0..3)
                .map(|side| [triangle.corners[side], triangle.corners[(side + 1) % 3]])
                .find(|&side| crosses(self, side))
                .map(|side| (index, side))
        });
        let Some((mut at, mut side)) = start else {
            return Err(failed());
        };
        for _ in 0..self.triangles.len() {
            crossed.push_back(side);
            let beyond = self.triangles[at as usize].beside
                [self.side_of(at, side).expect("a side of the triangle")];
            if beyond == NONE {
                return Err(failed());
            }
            at = beyond;
            let corners = self.triangles[at as usize].corners;
            if corners.contains(&b) {
                break;
            }
            let back = [side[1], side[0]];
            side = (0..3)
                .map(|index| [corners[index], corners[(index + 1) % 3]])
                .find(|&other| other != back && crosses(self, other))
                .ok_or_else(failed)?;
        }
        let mut tries = 64 * (crossed.len() + 4) * (crossed.len() + 4);
        while let Some(side) = crossed.pop_front() {
            tries -= 1;
            if tries == 0 {
                return Err(failed());
            }
            match self.swap(side) {
                Some(new) if crosses(self, new) => crossed.push_back(new),
                Some(_) => {}
                None => crossed.push_back(side),
            }
        }
        Ok(())
    }

    /// Swap a side for the other diagonal of the two triangles on it, when
    /// they make a convex shape. Returns the new side.
    fn swap(&mut self, side: [u32; 2]) -> Option<[u32; 2]> {
        let [c, d] = side;
        let (one, place) = (self.triangles.iter().enumerate()).find_map(|(index, triangle)| {
            let place = (triangle.live).then(|| self.side_of(index as u32, side))??;
            Some((index as u32, place))
        })?;
        let two = self.triangles[one as usize].beside[place];
        if two == NONE {
            return None;
        }
        let other = self.side_of(two, [d, c])?;
        let held = self.triangles[one as usize];
        let beyond = self.triangles[two as usize];
        let e = held.corners[(place + 2) % 3];
        let f = beyond.corners[(other + 2) % 3];
        // `one` is c d e and `two` is d c f; the new ones are f d e and e c f.
        if self.turn(f, d, e) <= 0 || self.turn(e, c, f) <= 0 {
            return None;
        }
        let (de, ec) = (held.beside[(place + 1) % 3], held.beside[(place + 2) % 3]);
        let (cf, fd) = (
            beyond.beside[(other + 1) % 3],
            beyond.beside[(other + 2) % 3],
        );
        self.triangles[one as usize] = Triangle {
            corners: [f, d, e],
            beside: [fd, de, two],
            live: true,
        };
        self.triangles[two as usize] = Triangle {
            corners: [e, c, f],
            beside: [ec, cf, one],
            live: true,
        };
        if fd != NONE {
            self.join(fd, [d, f], one);
        }
        if ec != NONE {
            self.join(ec, [c, e], two);
        }
        Some([e, f])
    }

    /// The triangles inside the outline: from the far points inwards, each
    /// edge of the outline changes between outside and inside.
    fn inside(&self, edges: &[[u32; 2]]) -> Vec<[u32; 3]> {
        let key = |a: u32, b: u32| [a.min(b), a.max(b)];
        let walls: HashSet<[u32; 2]> = edges.iter().map(|&[a, b]| key(a, b)).collect();
        let mut state: Vec<Option<bool>> = vec![None; self.triangles.len()];
        let mut queue = VecDeque::new();
        for (index, triangle) in self.triangles.iter().enumerate() {
            if triangle.live && triangle.corners.iter().any(|&corner| corner >= self.own) {
                state[index] = Some(false);
                queue.push_back(index);
            }
        }
        while let Some(at) = queue.pop_front() {
            let triangle = self.triangles[at];
            let inside = state[at].expect("queued with a state");
            for side in 0..3 {
                let beyond = triangle.beside[side];
                if beyond == NONE || state[beyond as usize].is_some() {
                    continue;
                }
                let wall = walls.contains(&key(
                    triangle.corners[side],
                    triangle.corners[(side + 1) % 3],
                ));
                state[beyond as usize] = Some(inside != wall);
                queue.push_back(beyond as usize);
            }
        }
        (self.triangles.iter().zip(state))
            .filter(|(triangle, state)| triangle.live && *state == Some(true))
            .map(|(triangle, _)| {
                // Start from the lowest index, keeping the turn.
                let [a, b, c] = triangle.corners;
                if a < b && a < c {
                    [a, b, c]
                } else if b < c {
                    [b, c, a]
                } else {
                    [c, a, b]
                }
            })
            .collect()
    }
}
