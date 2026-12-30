//! The outline of a frame's opaque pixels, as closed runs of whole pixel
//! corners around each part and each hole.
//!
//! The shape first grows by a few pixels without joining parts or closing
//! holes (only pixels that leave the shape's connections as they are get
//! added), so a filtered edge is not cut. Corners then go one by one,
//! straightest first, while no opaque pixel would be cut off, no other
//! corner would end up on the far side of an edge, and no edge gets longer
//! than the triangles should be. So edges never cross.
use super::{Rig2d, RigPicture, RigSettings};
use crate::{error, AssetError};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// Triangles along the longest side of the shape, by detail.
const ACROSS: [f64; 10] = [6.0, 8.0, 11.0, 14.0, 18.0, 24.0, 32.0, 42.0, 56.0, 75.0];

/// What the triangles fill, in pixel corners of the frame.
pub(super) struct Shape {
    /// Closed runs with the shape on the same side of each.
    pub rings: Vec<Vec<[i32; 2]>>,
    /// About how long a triangle's sides are.
    pub spacing: f64,
}

/// A grid of pixels with a border of empty ones around it.
struct Mask {
    width: i32,
    height: i32,
    solid: Vec<bool>,
}

impl Mask {
    fn at(&self, x: i32, y: i32) -> bool {
        x >= 0
            && y >= 0
            && x < self.width
            && y < self.height
            && self.solid[(y * self.width + x) as usize]
    }
}

pub(super) fn shape(picture: &RigPicture<'_>, settings: RigSettings) -> Result<Shape, AssetError> {
    let [width, height] = picture.size;
    let [left, top, wide, high] = picture.rect;
    let inside = |at: u32, length: u32, side: u32| {
        length > 0 && u64::from(at) + u64::from(length) <= u64::from(side)
    };
    if !inside(left, wide, width) || !inside(top, high, height) {
        return Err(error(format!(
            "The frame does not fit the {width} by {height} picture."
        )));
    }
    if wide > Rig2d::MAX_FRAME || high > Rig2d::MAX_FRAME {
        return Err(error(format!(
            "The frame is {wide} by {high} pixels; the most is {0} by {0}.",
            Rig2d::MAX_FRAME
        )));
    }
    if picture.rgba.len() < width as usize * height as usize * 4 {
        return Err(error("The picture's pixels are not loaded."));
    }
    if !RigSettings::DETAIL.contains(&settings.detail) {
        return Err(error("Detail must be 1 to 10."));
    }
    let mut mask = Mask {
        width: wide as i32,
        height: high as i32,
        solid: Vec::with_capacity(wide as usize * high as usize),
    };
    for y in top..top + high {
        let row = (y as usize * width as usize + left as usize) * 4;
        mask.solid.extend(
            (0..wide as usize).map(|x| picture.rgba[row + x * 4 + 3] >= settings.alpha.max(1)),
        );
    }
    let [mut lo, mut hi] = [[i32::MAX; 2], [i32::MIN; 2]];
    for y in 0..mask.height {
        for x in 0..mask.width {
            if mask.at(x, y) {
                lo = [lo[0].min(x), lo[1].min(y)];
                hi = [hi[0].max(x + 1), hi[1].max(y + 1)];
            }
        }
    }
    if lo[0] > hi[0] {
        return Err(error("Every pixel of the frame is see-through."));
    }
    let longest = f64::from((hi[0] - lo[0]).max(hi[1] - lo[1]));
    let spacing = (longest / ACROSS[settings.detail as usize - 1]).max(2.0);
    let slack = (spacing / 8.0).max(1.0);
    // Corners of the opaque pixels, which no edge may leave outside.
    let kept: Vec<[i32; 2]> = rings_of(&mask)
        .iter()
        .flat_map(|ring| corners(ring))
        .collect();
    fill_small_holes(&mut mask, spacing * spacing / 4.0);
    grow(&mut mask, slack.ceil() as i32);
    let rings = simplify(&rings_of(&mask), &kept, slack, spacing);
    Ok(Shape { rings, spacing })
}

/// Fill closed gaps of fewer pixels than `least`: an outline around each
/// would cost points and bend nothing.
fn fill_small_holes(mask: &mut Mask, least: f64) {
    let (width, height) = (mask.width, mask.height);
    let mut seen = mask.solid.clone();
    let mut hole = Vec::new();
    for start in 0..seen.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        hole.clear();
        hole.push(start);
        let (mut next, mut open) = (0, false);
        while let Some(&at) = hole.get(next) {
            next += 1;
            let (x, y) = (at as i32 % width, at as i32 / width);
            open |= x == 0 || y == 0 || x == width - 1 || y == height - 1;
            for ny in (y - 1).max(0)..=(y + 1).min(height - 1) {
                for nx in (x - 1).max(0)..=(x + 1).min(width - 1) {
                    let beside = (ny * width + nx) as usize;
                    if !seen[beside] {
                        seen[beside] = true;
                        hole.push(beside);
                    }
                }
            }
        }
        if !open && (hole.len() as f64) < least {
            hole.iter().for_each(|&at| mask.solid[at] = true);
        }
    }
}

/// Add the empty pixels within `steps` of the shape, nearest first, except
/// those that would join two parts of it or close a gap.
fn grow(mask: &mut Mask, steps: i32) {
    let narrow = narrow(mask, 2 * steps + 1);
    let touches = |mask: &Mask, x: i32, y: i32| {
        !mask.at(x, y)
            && (mask.at(x - 1, y) || mask.at(x + 1, y) || mask.at(x, y - 1) || mask.at(x, y + 1))
    };
    // Which empty pixels touch the shape is fixed for a step; whether one
    // may be added looks at those added before it, from the top left.
    let mut edge: Vec<(i32, i32)> = (0..mask.height)
        .flat_map(|y| (0..mask.width).map(move |x| (y, x)))
        .filter(|&(y, x)| touches(mask, x, y))
        .collect();
    for _ in 0..steps {
        let mut next = Vec::new();
        for &(y, x) in &edge {
            if joins_nothing(mask, x, y, narrow[(y * mask.width + x) as usize]) {
                mask.solid[(y * mask.width + x) as usize] = true;
                next.extend([(y - 1, x), (y, x - 1), (y, x + 1), (y + 1, x)]);
            } else {
                next.push((y, x));
            }
        }
        next.sort_unstable();
        next.dedup();
        next.retain(|&(y, x)| {
            (0..mask.width).contains(&x) && (0..mask.height).contains(&y) && touches(mask, x, y)
        });
        edge = next;
    }
}

/// For each empty pixel, whether the shape is on both sides of it with at
/// most `most` empty ones in between: along its row, and along its column.
fn narrow(mask: &Mask, most: i32) -> Vec<[bool; 2]> {
    let mut found = vec![[false; 2]; mask.solid.len()];
    for (side, lines, length) in [(0, mask.height, mask.width), (1, mask.width, mask.height)] {
        for line in 0..lines {
            let at = |along: i32| match side {
                0 => (line * mask.width + along) as usize,
                _ => (along * mask.width + line) as usize,
            };
            let mut last = None;
            for along in (0..length).filter(|&along| mask.solid[at(along)]) {
                if let Some(last) = last.filter(|last| along - last - 1 <= most) {
                    (last + 1..along).for_each(|gap| found[at(gap)][side] = true);
                }
                last = Some(along);
            }
        }
    }
    found
}

/// Whether filling an empty pixel leaves the parts and the holes around it
/// as they are: its solid neighbours are one run and so are its empty ones.
/// One with the shape on opposite sides of a narrow gap is the last of the
/// gap, and stays.
fn joins_nothing(mask: &Mask, x: i32, y: i32, narrow: [bool; 2]) -> bool {
    const AROUND: [[i32; 2]; 8] = [
        [-1, -1],
        [0, -1],
        [1, -1],
        [1, 0],
        [1, 1],
        [0, 1],
        [-1, 1],
        [-1, 0],
    ];
    let solid = AROUND.map(|[dx, dy]| mask.at(x + dx, y + dy));
    if (narrow[1] && solid[1] && solid[5]) || (narrow[0] && solid[3] && solid[7]) {
        return false;
    }
    let changes = (0..8).filter(|&i| solid[i] != solid[(i + 1) % 8]).count();
    changes == 2
}

/// Every closed edge between solid and empty pixels, corner by corner, with
/// the solid on the right going along it (Y down). Where two solid pixels
/// touch only at a corner the run keeps them apart.
fn rings_of(mask: &Mask) -> Vec<Vec<[i32; 2]>> {
    // Direction 0 to 3: right, down, left, up. An edge leaves a corner in a
    // direction when the pixel on its right is solid and the one on its left
    // is empty.
    const STEP: [[i32; 2]; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];
    let edge = |x: i32, y: i32, direction: usize| match direction {
        0 => mask.at(x, y) && !mask.at(x, y - 1),
        1 => mask.at(x - 1, y) && !mask.at(x, y),
        2 => mask.at(x - 1, y - 1) && !mask.at(x - 1, y),
        _ => mask.at(x, y - 1) && !mask.at(x - 1, y - 1),
    };
    let stride = mask.width as usize + 1;
    let mut seen = vec![0_u8; stride * (mask.height as usize + 1)];
    let mut rings = Vec::new();
    for y in 0..=mask.height {
        for x in 0..=mask.width {
            for start in 0..4 {
                let bit = |x: i32, y: i32| y as usize * stride + x as usize;
                if !edge(x, y, start) || seen[bit(x, y)] & (1 << start) != 0 {
                    continue;
                }
                let mut ring = Vec::new();
                let ([mut px, mut py], mut direction) = ([x, y], start);
                loop {
                    seen[bit(px, py)] |= 1 << direction;
                    ring.push([px, py]);
                    px += STEP[direction][0];
                    py += STEP[direction][1];
                    // The right turn keeps to the same pixel.
                    direction = [1, 0, 3]
                        .into_iter()
                        .map(|turn| (direction + turn) % 4)
                        .find(|&next| edge(px, py, next))
                        .expect("an edge goes on from every corner");
                    if ([px, py], direction) == ([x, y], start) {
                        break;
                    }
                }
                rings.push(ring);
            }
        }
    }
    rings
}

/// A ring's points where it turns.
fn corners(ring: &[[i32; 2]]) -> impl Iterator<Item = [i32; 2]> + '_ {
    let n = ring.len();
    (0..n)
        .filter(move |&i| turn(ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]) != 0)
        .map(move |i| ring[i])
}

/// Twice the area of a triangle: above 0 when it turns clockwise on screen.
pub(super) fn turn(a: [i32; 2], b: [i32; 2], c: [i32; 2]) -> i64 {
    let [ax, ay, bx, by, cx, cy] = [a[0], a[1], b[0], b[1], c[0], c[1]].map(i64::from);
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

/// Points in square buckets, to find those near a triangle.
struct Buckets {
    side: i32,
    held: HashMap<[i32; 2], Vec<[i32; 2]>>,
}

impl Buckets {
    fn new(side: i32) -> Self {
        Self {
            side: side.max(1),
            held: HashMap::new(),
        }
    }

    fn key(&self, point: [i32; 2]) -> [i32; 2] {
        point.map(|at| at.div_euclid(self.side))
    }

    fn add(&mut self, point: [i32; 2]) {
        self.held.entry(self.key(point)).or_default().push(point);
    }

    /// Take out one copy of `point`.
    fn take(&mut self, point: [i32; 2]) {
        if let Some(list) = self.held.get_mut(&self.key(point)) {
            if let Some(index) = list.iter().position(|held| *held == point) {
                list.swap_remove(index);
            }
        }
    }

    /// Whether a point for which `counts` holds is in the closed triangle.
    fn any_in(&self, corners: [[i32; 2]; 3], counts: impl Fn([i32; 2]) -> bool) -> bool {
        let [a, b, c] = corners;
        let lo = self.key([0, 1].map(|side| a[side].min(b[side]).min(c[side])));
        let hi = self.key([0, 1].map(|side| a[side].max(b[side]).max(c[side])));
        (lo[1]..=hi[1]).any(|y| {
            (lo[0]..=hi[0]).any(|x| {
                self.held.get(&[x, y]).is_some_and(|list| {
                    list.iter()
                        .any(|&point| in_closed(corners, point) && counts(point))
                })
            })
        })
    }
}

fn in_closed([a, b, c]: [[i32; 2]; 3], p: [i32; 2]) -> bool {
    let sides = [turn(a, b, p), turn(b, c, p), turn(c, a, p)];
    let inside = sides.iter().all(|side| *side >= 0) || sides.iter().all(|side| *side <= 0);
    if turn(a, b, c) != 0 {
        return inside;
    }
    // A flat triangle holds what is between its ends.
    inside
        && (0..2).all(|side| {
            let (lo, hi) = (
                a[side].min(b[side]).min(c[side]),
                a[side].max(b[side]).max(c[side]),
            );
            (lo..=hi).contains(&p[side])
        })
}

/// The squared distance from `p` to the segment from `a` to `b`.
pub(super) fn off_square(a: [i32; 2], b: [i32; 2], p: [i32; 2]) -> f64 {
    let of = |v: [i32; 2]| v.map(f64::from);
    let ([ax, ay], [bx, by], [px, py]) = (of(a), of(b), of(p));
    let (dx, dy) = (bx - ax, by - ay);
    let square = dx * dx + dy * dy;
    let along = if square > 0.0 {
        (((px - ax) * dx + (py - ay) * dy) / square).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (x, y) = (px - (ax + along * dx), py - (ay + along * dy));
    x * x + y * y
}

/// Drop points while the ring stays within `slack` of where it ran, keeps
/// every point of `kept` inside and has no edge longer than `longest`.
fn simplify(
    rings: &[Vec<[i32; 2]>],
    kept: &[[i32; 2]],
    slack: f64,
    longest: f64,
) -> Vec<Vec<[i32; 2]>> {
    let side = (longest.ceil() as i32).max(4);
    let mut live = Buckets::new(side);
    let mut opaque = Buckets::new(side);
    kept.iter().for_each(|&point| opaque.add(point));
    // Every ring's points in one list; next and previous stay in the ring.
    let mut points: Vec<[i32; 2]> = Vec::new();
    let mut around: Vec<[usize; 2]> = Vec::new();
    let mut starts = Vec::new();
    let mut counts = Vec::new();
    for (index, ring) in rings.iter().enumerate() {
        let (start, n) = (points.len(), ring.len());
        starts.push(start..start + n);
        counts.push(n);
        for (at, &point) in ring.iter().enumerate() {
            points.push(point);
            around.push([start + (at + n - 1) % n, start + (at + 1) % n]);
            live.add(point);
        }
        debug_assert_eq!(starts.len(), index + 1);
    }
    let ring_of = |at: usize| starts.partition_point(|range| range.end <= at);
    let mut gone = vec![false; points.len()];
    // What dropping a point costs: how far the ring's own points between its
    // neighbours lie from the edge that replaces them.
    let cost = |at: usize, around: &[[usize; 2]]| -> Option<f64> {
        let [before, after] = around[at];
        let (a, b) = (points[before], points[after]);
        let [dx, dy] = [0, 1].map(|side| f64::from(b[side] - a[side]));
        if dx * dx + dy * dy > longest * longest {
            return None;
        }
        let ring = &starts[ring_of(at)];
        let mut most = 0.0_f64;
        let mut walk = before;
        loop {
            walk = if walk + 1 == ring.end {
                ring.start
            } else {
                walk + 1
            };
            if walk == after {
                break;
            }
            most = most.max(off_square(a, b, points[walk]));
        }
        (most <= slack * slack).then_some(most)
    };
    // Costs are ordered by their bits, which order as non-negative floats do.
    // Between equal ones the corner that points inwards goes first, so the
    // steps of a slanted edge leave their outer corners, which lie in line.
    let outward = |at: usize, [before, after]: [usize; 2]| {
        turn(points[before], points[at], points[after]) > 0
    };
    type Next = Reverse<(u64, bool, usize, [usize; 2])>;
    let mut heap: BinaryHeap<Next> = BinaryHeap::new();
    for at in 0..points.len() {
        if let Some(cost) = cost(at, &around) {
            let beside = around[at];
            heap.push(Reverse((cost.to_bits(), outward(at, beside), at, beside)));
        }
    }
    while let Some(Reverse((_, _, at, [before, after]))) = heap.pop() {
        let ring = ring_of(at);
        if gone[at] || around[at] != [before, after] || counts[ring] <= 3 {
            continue;
        }
        let (a, b, c) = (points[before], points[at], points[after]);
        // Another run through one of these corners, as where two pixels
        // touch, is left alone: it holds a second copy of the point.
        live.take(a);
        live.take(b);
        live.take(c);
        let blocked = live.any_in([a, b, c], |_| true)
            || (turn(a, b, c) != 0
                && opaque.any_in([a, b, c], |point| {
                    // On the new edge is still inside.
                    turn(a, c, point) != 0 && point != a && point != c
                }));
        live.add(a);
        live.add(c);
        if blocked {
            live.add(b);
            continue;
        }
        gone[at] = true;
        counts[ring] -= 1;
        around[before][1] = after;
        around[after][0] = before;
        for next in [before, after] {
            if let Some(cost) = cost(next, &around) {
                let beside = around[next];
                heap.push(Reverse((
                    cost.to_bits(),
                    outward(next, beside),
                    next,
                    beside,
                )));
            }
        }
    }
    let mut out: Vec<Vec<[i32; 2]>> = starts
        .iter()
        .map(|range| {
            (range.clone())
                .filter(|&at| !gone[at])
                .map(|at| points[at])
                .collect()
        })
        .collect();
    out.retain(|ring: &Vec<[i32; 2]>| ring.len() >= 3);
    out
}
