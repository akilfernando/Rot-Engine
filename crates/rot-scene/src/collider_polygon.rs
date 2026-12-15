//! The Polygon collider's outline: 3 to 32 points in the object's XY
//! plane, which may be concave but must not cross itself. Physics builds
//! it as convex prisms: the outline is cut into triangles by ear clipping
//! and neighbouring triangles are joined while the joined piece stays
//! convex, so a convex outline is one piece.
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Fewest and most points in an outline.
pub const POLYGON_POINTS: std::ops::RangeInclusive<usize> = 3..=32;
const MOST: usize = 32;
/// How far a point may lie from the collider's centre, before scale.
pub const POLYGON_REACH: f32 = 1000.0;

/// The outline's points in order, either way round. Kept inline so a
/// Collider stays a plain value.
#[derive(Clone, Copy, PartialEq)]
pub struct Outline {
    len: u8,
    points: [[f32; 2]; MOST],
}

impl std::fmt::Debug for Outline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.points()).finish()
    }
}

impl Default for Outline {
    /// A 1 by 1 square around the centre.
    fn default() -> Self {
        Self::new(&[[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]).expect("a square")
    }
}

impl Outline {
    /// The points as given, refused only for their count; `validate`
    /// checks the shape.
    pub fn new(points: &[[f32; 2]]) -> Result<Self, String> {
        if !POLYGON_POINTS.contains(&points.len()) {
            return Err(format!(
                "a polygon collider needs 3 to 32 points, not {}",
                points.len()
            ));
        }
        let mut outline = Self {
            len: points.len() as u8,
            points: [[0.0; 2]; MOST],
        };
        outline.points[..points.len()].copy_from_slice(points);
        Ok(outline)
    }

    pub fn points(&self) -> &[[f32; 2]] {
        &self.points[..usize::from(self.len)]
    }

    /// Why the outline cannot be a collider: a point off the range, two
    /// points on top of each other, no area, or edges that cross. Points
    /// and edges are numbered from 1, edge n running from point n.
    pub fn validate(&self) -> Result<(), String> {
        let points = self.points();
        let n = points.len();
        if !POLYGON_POINTS.contains(&n) {
            return Err(format!("a polygon collider needs 3 to 32 points, not {n}"));
        }
        if let Some(index) = points
            .iter()
            .position(|p| !p.iter().all(|v| v.is_finite() && v.abs() <= POLYGON_REACH))
        {
            return Err(format!(
                "polygon collider point {} must be finite in -1000..=1000",
                index + 1
            ));
        }
        let p = |i: usize| glam::DVec2::from(points[i % n].map(f64::from));
        for i in 0..n {
            if p(i) == p(i + 1) {
                return Err(format!(
                    "polygon collider points {} and {} are the same",
                    i + 1,
                    (i + 1) % n + 1
                ));
            }
        }
        if signed_area(points).abs() < 1e-9 {
            return Err("a polygon collider's points enclose no area".into());
        }
        for i in 0..n {
            // A point where the outline turns straight back on itself.
            let (a, b, c) = (p(i), p(i + 1), p(i + 2));
            if (b - a).perp_dot(c - b) == 0.0 && (b - a).dot(c - b) < 0.0 {
                return Err(format!(
                    "polygon collider edges {} and {} fold back on each other",
                    i + 1,
                    (i + 1) % n + 1
                ));
            }
            for j in i + 2..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                if segments_meet(p(i), p(i + 1), p(j), p(j + 1)) {
                    return Err(format!(
                        "polygon collider edges {} and {} cross",
                        i + 1,
                        j + 1
                    ));
                }
            }
        }
        Ok(())
    }

    /// Counter-clockwise from +Z.
    fn counter_clockwise(&self) -> Vec<[f32; 2]> {
        let mut points = self.points().to_vec();
        if signed_area(&points) < 0.0 {
            points.reverse();
        }
        points
    }

    /// Whether every corner turns the same way, straight runs allowed.
    pub fn is_convex(&self) -> bool {
        convex(&self.counter_clockwise())
    }

    /// Convex pieces that tile a valid outline, each counter-clockwise from
    /// +Z: the outline itself when it is convex, otherwise its ear-clipped
    /// triangles joined while each joined piece stays convex.
    pub fn convex_pieces(&self) -> Vec<Vec<[f32; 2]>> {
        let points = self.counter_clockwise();
        if convex(&points) {
            return vec![points];
        }
        let mut pieces: Vec<Vec<usize>> =
            ear_clip(&points).into_iter().map(|t| t.to_vec()).collect();
        // Join two pieces across a shared edge while the result is convex.
        'joined: loop {
            for a in 0..pieces.len() {
                for b in a + 1..pieces.len() {
                    if let Some(joined) = join(&pieces[a], &pieces[b]) {
                        let shape: Vec<_> = joined.iter().map(|&i| points[i]).collect();
                        if convex(&shape) {
                            pieces[a] = joined;
                            pieces.remove(b);
                            continue 'joined;
                        }
                    }
                }
            }
            break;
        }
        pieces
            .into_iter()
            .map(|piece| piece.into_iter().map(|i| points[i]).collect())
            .collect()
    }

    /// The outline with the point at `index` moved.
    pub fn moved(&self, index: usize, to: [f32; 2]) -> Option<Self> {
        let mut next = *self;
        *next
            .points
            .get_mut(index)
            .filter(|_| index < usize::from(self.len))? = to;
        Some(next)
    }

    /// The outline with a point added after `index`, or none when full.
    pub fn inserted(&self, index: usize, at: [f32; 2]) -> Option<Self> {
        let mut points = self.points().to_vec();
        (index < points.len()).then_some(())?;
        points.insert(index + 1, at);
        Self::new(&points).ok()
    }

    /// The outline without the point at `index`, or none at 3 points.
    pub fn removed(&self, index: usize) -> Option<Self> {
        let mut points = self.points().to_vec();
        (index < points.len()).then_some(())?;
        points.remove(index);
        Self::new(&points).ok()
    }
}

impl Serialize for Outline {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.points().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Outline {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let points = Vec::<[f64; 2]>::deserialize(deserializer)?;
        if !POLYGON_POINTS.contains(&points.len()) {
            return Err(serde::de::Error::custom(format!(
                "a polygon collider needs 3 to 32 points, not {}",
                points.len()
            )));
        }
        let points: Vec<[f32; 2]> = points.iter().map(|p| p.map(|v| v as f32)).collect();
        let outline = Self::new(&points).map_err(serde::de::Error::custom)?;
        outline.validate().map_err(serde::de::Error::custom)?;
        Ok(outline)
    }
}

fn signed_area(points: &[[f32; 2]]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let [ax, ay] = points[i].map(f64::from);
            let [bx, by] = points[(i + 1) % n].map(f64::from);
            ax * by - bx * ay
        })
        .sum::<f64>()
        / 2.0
}

fn cross(o: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f64 {
    let [ox, oy] = o.map(f64::from);
    let [ax, ay] = a.map(f64::from);
    let [bx, by] = b.map(f64::from);
    (ax - ox) * (by - oy) - (ay - oy) * (bx - ox)
}

fn convex(points: &[[f32; 2]]) -> bool {
    let n = points.len();
    (0..n).all(|i| cross(points[i], points[(i + 1) % n], points[(i + 2) % n]) >= -1e-9)
}

/// Whether two segments touch or cross, ends included.
fn segments_meet(a: glam::DVec2, b: glam::DVec2, c: glam::DVec2, d: glam::DVec2) -> bool {
    let side = |p: glam::DVec2, q: glam::DVec2, r: glam::DVec2| (q - p).perp_dot(r - p);
    let within = |p: glam::DVec2, q: glam::DVec2, r: glam::DVec2| {
        r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y)
    };
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    if (d1 * d2 < 0.0) && (d3 * d4 < 0.0) {
        return true;
    }
    (d1 == 0.0 && within(c, d, a))
        || (d2 == 0.0 && within(c, d, b))
        || (d3 == 0.0 && within(a, b, c))
        || (d4 == 0.0 && within(a, b, d))
}

/// Triangles of a simple counter-clockwise outline, by point index.
fn ear_clip(points: &[[f32; 2]]) -> Vec<[usize; 3]> {
    let mut left: Vec<usize> = (0..points.len()).collect();
    let mut triangles = Vec::with_capacity(points.len() - 2);
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (left[(i + n - 1) % n], left[i], left[(i + 1) % n]);
            if cross(points[a], points[b], points[c]) <= 1e-12 {
                return false;
            }
            // No other remaining point inside or on the triangle.
            left.iter().all(|&p| {
                p == a
                    || p == b
                    || p == c
                    || points[p] == points[a]
                    || points[p] == points[b]
                    || points[p] == points[c]
                    || !(cross(points[a], points[b], points[p]) >= 0.0
                        && cross(points[b], points[c], points[p]) >= 0.0
                        && cross(points[c], points[a], points[p]) >= 0.0)
            })
        });
        match ear {
            Some(i) => {
                triangles.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
                left.remove(i);
            }
            // Only straight runs are left: drop a point on one.
            None => {
                let straight = (0..n)
                    .find(|&i| {
                        let (a, b, c) = (left[(i + n - 1) % n], left[i], left[(i + 1) % n]);
                        cross(points[a], points[b], points[c]).abs() <= 1e-12
                    })
                    .unwrap_or(0);
                left.remove(straight);
            }
        }
    }
    if cross(points[left[0]], points[left[1]], points[left[2]]) > 1e-12 {
        triangles.push([left[0], left[1], left[2]]);
    }
    triangles
}

/// Two counter-clockwise pieces joined across an edge they share, or none.
fn join(a: &[usize], b: &[usize]) -> Option<Vec<usize>> {
    let (na, nb) = (a.len(), b.len());
    for i in 0..na {
        let (p, q) = (a[i], a[(i + 1) % na]);
        // The other piece runs the shared edge the other way: q to p.
        let Some(j) = (0..nb).find(|&j| b[j] == q && b[(j + 1) % nb] == p) else {
            continue;
        };
        // a from q round to p, then b from p round to q, without repeats.
        let mut joined: Vec<usize> = (1..=na).map(|k| a[(i + k) % na]).collect();
        joined.extend((2..nb).map(|k| b[(j + k) % nb]));
        return Some(joined);
    }
    None
}

/// Why Fit to Sprite made no outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitError {
    /// No pixel of the frame is at least half opaque.
    Empty,
    /// No simplification gave a valid outline of 32 points or fewer.
    TooDetailed,
}

/// The pixels of one sprite frame and where it is drawn.
#[derive(Clone, Copy)]
pub struct SpriteImage<'a> {
    /// The loaded image's width and height and its RGBA8 rows, top first.
    pub size: [u32; 2],
    pub rgba: &'a [u8],
    /// The frame in the image as fractions: left, top, width, height.
    pub frame: [f64; 4],
    /// The frame's drawn width and height and centre before any flip.
    pub quad: ([f32; 2], [f32; 2]),
    pub flip: [bool; 2],
}

/// The outline of the largest joined area of a frame's pixels that are at
/// least half opaque, simplified to at most 32 points.
pub fn fit_to_sprite(image: &SpriteImage<'_>) -> Result<Outline, FitError> {
    let [width, height] = image.size;
    let [left, top, wide, high] = image.frame;
    let x0 = ((left * f64::from(width)).floor().max(0.0) as u32).min(width);
    let y0 = ((top * f64::from(height)).floor().max(0.0) as u32).min(height);
    let x1 = (((left + wide) * f64::from(width)).ceil() as u32).clamp(x0, width);
    let y1 = (((top + high) * f64::from(height)).ceil() as u32).clamp(y0, height);
    if x1 == x0
        || y1 == y0
        || wide <= 0.0
        || high <= 0.0
        || image.rgba.len() < width as usize * height as usize * 4
    {
        return Err(FitError::Empty);
    }
    // Large frames are read in blocks, a block solid when any pixel is.
    let step = (x1 - x0).max(y1 - y0).div_ceil(128).max(1);
    let (columns, rows) = ((x1 - x0).div_ceil(step), (y1 - y0).div_ceil(step));
    // Grid rows run upwards from the frame's bottom.
    let mut solid = vec![false; (columns * rows) as usize];
    for row in 0..rows {
        let ys = y1.saturating_sub((row + 1) * step).max(y0)..y1 - row * step;
        for column in 0..columns {
            let xs = x0 + column * step..(x0 + (column + 1) * step).min(x1);
            solid[(row * columns + column) as usize] = ys.clone().any(|y| {
                xs.clone()
                    .any(|x| image.rgba[(y as usize * width as usize + x as usize) * 4 + 3] >= 128)
            });
        }
    }
    let largest = largest_area(&solid, columns, rows).ok_or(FitError::Empty)?;
    let corners = corners_only(&outer_boundary(&largest, columns, rows));
    // Grid corner to the object's XY plane.
    let ([size_x, size_y], [center_x, center_y]) = image.quad;
    let to_local = |[gx, gy]: [i64; 2]| -> [f32; 2] {
        let px = (f64::from(x0) + gx as f64 * f64::from(step)).min(f64::from(x1));
        let py = (f64::from(y1) - gy as f64 * f64::from(step)).max(f64::from(y0));
        let u = (px / f64::from(width) - left) / wide;
        let v = (py / f64::from(height) - top) / high;
        let mut x = f64::from(center_x) + (u - 0.5) * f64::from(size_x);
        let mut y = f64::from(center_y) + (0.5 - v) * f64::from(size_y);
        if image.flip[0] {
            x = -x;
        }
        if image.flip[1] {
            y = -y;
        }
        [x as f32, y as f32]
    };
    let mut tolerance = 0.5;
    for _ in 0..48 {
        let kept = simplify(&corners, tolerance);
        if kept.len() <= MOST {
            let points: Vec<_> = kept.iter().map(|&p| to_local(p)).collect();
            if let Ok(outline) = Outline::new(&points) {
                if outline.validate().is_ok() {
                    return Ok(outline);
                }
            }
        }
        tolerance *= 1.25;
    }
    Err(FitError::TooDetailed)
}

/// The cells of the largest side-joined area, or none when all are empty.
fn largest_area(solid: &[bool], columns: u32, rows: u32) -> Option<Vec<bool>> {
    let mut label = vec![usize::MAX; solid.len()];
    let mut best: Option<(usize, usize)> = None;
    let mut stack = Vec::new();
    for start in 0..solid.len() {
        if !solid[start] || label[start] != usize::MAX {
            continue;
        }
        label[start] = start;
        stack.push(start);
        let mut count = 0;
        while let Some(cell) = stack.pop() {
            count += 1;
            let (x, y) = (cell as u32 % columns, cell as u32 / columns);
            let mut visit = |nx: u32, ny: u32| {
                let next = (ny * columns + nx) as usize;
                if solid[next] && label[next] == usize::MAX {
                    label[next] = start;
                    stack.push(next);
                }
            };
            if x > 0 {
                visit(x - 1, y);
            }
            if x + 1 < columns {
                visit(x + 1, y);
            }
            if y > 0 {
                visit(x, y - 1);
            }
            if y + 1 < rows {
                visit(x, y + 1);
            }
        }
        if best.is_none_or(|(_, most)| count > most) {
            best = Some((start, count));
        }
    }
    let (area, _) = best?;
    Some(label.iter().map(|&l| l == area).collect())
}

/// The area's outer edge as grid corners, counter-clockwise with the area
/// on the left. Where two cells touch only at a corner it turns left,
/// keeping to the area.
fn outer_boundary(solid: &[bool], columns: u32, rows: u32) -> Vec<[i64; 2]> {
    use std::collections::BTreeMap;
    let at = |x: i64, y: i64| {
        x >= 0
            && y >= 0
            && x < i64::from(columns)
            && y < i64::from(rows)
            && solid[(y * i64::from(columns) + x) as usize]
    };
    let mut edges: BTreeMap<[i64; 2], Vec<[i64; 2]>> = BTreeMap::new();
    for y in 0..i64::from(rows) {
        for x in 0..i64::from(columns) {
            if !at(x, y) {
                continue;
            }
            let mut edge = |from: [i64; 2], to: [i64; 2]| edges.entry(from).or_default().push(to);
            if !at(x, y - 1) {
                edge([x, y], [x + 1, y]);
            }
            if !at(x + 1, y) {
                edge([x + 1, y], [x + 1, y + 1]);
            }
            if !at(x, y + 1) {
                edge([x + 1, y + 1], [x, y + 1]);
            }
            if !at(x - 1, y) {
                edge([x, y + 1], [x, y]);
            }
        }
    }
    let mut loops: Vec<Vec<[i64; 2]>> = Vec::new();
    while let Some(start) = edges
        .iter()
        .find(|(_, to)| !to.is_empty())
        .map(|(from, _)| *from)
    {
        let mut points = vec![start];
        let mut from = start;
        let mut heading = [0, 0];
        loop {
            let outgoing = edges.get_mut(&from).expect("a joined edge");
            let pick = (0..outgoing.len())
                .max_by_key(|&i| {
                    let d = [outgoing[i][0] - from[0], outgoing[i][1] - from[1]];
                    heading[0] * d[1] - heading[1] * d[0]
                })
                .expect("an edge out");
            let to = outgoing.swap_remove(pick);
            heading = [to[0] - from[0], to[1] - from[1]];
            if to == start {
                break;
            }
            points.push(to);
            from = to;
        }
        loops.push(points);
    }
    let area = |points: &[[i64; 2]]| {
        let n = points.len();
        (0..n)
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % n]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum::<i64>()
    };
    loops
        .into_iter()
        .max_by_key(|points| area(points))
        .unwrap_or_default()
}

/// The loop without points in the middle of straight runs.
fn corners_only(points: &[[i64; 2]]) -> Vec<[i64; 2]> {
    let n = points.len();
    (0..n)
        .filter(|&i| {
            let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
            (b[0] - a[0]) * (c[1] - b[1]) != (b[1] - a[1]) * (c[0] - b[0])
        })
        .map(|i| points[i])
        .collect()
}

/// Douglas-Peucker on a closed loop, from its first point and the point
/// farthest from it.
fn simplify(points: &[[i64; 2]], tolerance: f64) -> Vec<[i64; 2]> {
    let n = points.len();
    if n <= 3 {
        return points.to_vec();
    }
    let distance = |a: [i64; 2], b: [i64; 2]| ((b[0] - a[0]) as f64).hypot((b[1] - a[1]) as f64);
    let far = (1..n)
        .max_by(|&i, &j| distance(points[0], points[i]).total_cmp(&distance(points[0], points[j])))
        .expect("points");
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[far] = true;
    let mut spans = vec![(0, far), (far, n)];
    while let Some((a, b)) = spans.pop() {
        let (pa, pb) = (points[a], points[b % n]);
        let line = distance(pa, pb);
        let off = |p: [i64; 2]| {
            let (px, py) = ((p[0] - pa[0]) as f64, (p[1] - pa[1]) as f64);
            let (lx, ly) = ((pb[0] - pa[0]) as f64, (pb[1] - pa[1]) as f64);
            if line == 0.0 {
                px.hypot(py)
            } else {
                (px * ly - py * lx).abs() / line
            }
        };
        if let Some((i, d)) = (a + 1..b)
            .map(|i| (i, off(points[i])))
            .max_by(|x, y| x.1.total_cmp(&y.1))
        {
            if d > tolerance {
                keep[i] = true;
                spans.push((a, i));
                spans.push((i, b));
            }
        }
    }
    (0..n).filter(|&i| keep[i]).map(|i| points[i]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_to_sprite_outlines_the_opaque_pixels_of_the_frame() {
        // A 16 by 8 sheet of two 8 by 8 frames. The second holds an L: the
        // bottom three rows and the left three columns, the rest clear.
        let (width, height) = (16u32, 8u32);
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        for y in 0..8 {
            for x in 8..16 {
                if y >= 5 || x < 11 {
                    rgba[((y * width + x) * 4 + 3) as usize] = 255;
                }
            }
        }
        // A stray pixel in the first frame is not part of the second.
        rgba[3] = 255;
        let image = SpriteImage {
            size: [width, height],
            rgba: &rgba,
            frame: [0.5, 0.0, 0.5, 1.0],
            quad: ([2.0, 2.0], [0.0, 0.0]),
            flip: [false, false],
        };
        let outline = fit_to_sprite(&image).unwrap();
        let mut points = outline.points().to_vec();
        points.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // Pixels are a quarter unit; the frame spans -1..1 both ways.
        assert_eq!(
            points,
            [
                [-1.0, -1.0],
                [-1.0, 1.0],
                [-0.25, -0.25],
                [-0.25, 1.0],
                [1.0, -1.0],
                [1.0, -0.25]
            ]
        );
        assert!(!outline.is_convex());
        // Flipped across, the L mirrors.
        let flipped = fit_to_sprite(&SpriteImage {
            flip: [true, false],
            ..image
        })
        .unwrap();
        assert!(flipped.points().contains(&[0.25, 1.0]));
        // A clear frame has nothing to fit.
        let clear = vec![0u8; rgba.len()];
        assert_eq!(
            fit_to_sprite(&SpriteImage {
                rgba: &clear,
                ..image
            }),
            Err(FitError::Empty)
        );
        // A round blob 60 pixels across comes back in 32 points or fewer.
        let size = 64u32;
        let mut disc = vec![0u8; (size * size * 4) as usize];
        for y in 0..size {
            for x in 0..size {
                let (dx, dy) = (x as f32 - 31.5, y as f32 - 31.5);
                if dx.hypot(dy) < 30.0 {
                    disc[((y * size + x) * 4 + 3) as usize] = 200;
                }
            }
        }
        let round = fit_to_sprite(&SpriteImage {
            size: [size, size],
            rgba: &disc,
            frame: [0.0, 0.0, 1.0, 1.0],
            quad: ([1.0, 1.0], [0.0, 0.0]),
            flip: [false, false],
        })
        .unwrap();
        assert!((8..=32).contains(&round.points().len()), "{round:?}");
        round.validate().unwrap();
    }

    fn area(pieces: &[Vec<[f32; 2]>]) -> f64 {
        pieces.iter().map(|piece| signed_area(piece)).sum()
    }

    #[test]
    fn a_convex_outline_is_one_piece_and_an_l_is_two() {
        let ramp = Outline::new(&[[0.0, 0.0], [4.0, 0.0], [4.0, 2.0]]).unwrap();
        ramp.validate().unwrap();
        assert!(ramp.is_convex());
        assert_eq!(ramp.convex_pieces().len(), 1);
        // Clockwise points give the same pieces, counter-clockwise.
        let l = Outline::new(&[
            [0.0, 0.0],
            [0.0, 3.0],
            [1.0, 3.0],
            [1.0, 1.0],
            [3.0, 1.0],
            [3.0, 0.0],
        ])
        .unwrap();
        l.validate().unwrap();
        assert!(!l.is_convex());
        let pieces = l.convex_pieces();
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        assert!((area(&pieces) - 5.0).abs() < 1e-9);
        assert!(pieces.iter().all(|piece| convex(piece)));
        // A comb of 16 teeth keeps its area across its pieces.
        let mut comb = vec![[0.0, 0.0]];
        for tooth in 0..7 {
            let x = tooth as f32 * 2.0;
            comb.extend([[x + 1.0, 0.0], [x + 1.5, 2.0], [x + 2.0, 0.0]]);
        }
        comb.extend([[15.0, -1.0], [0.0, -1.0]]);
        let comb = Outline::new(&comb).unwrap();
        comb.validate().unwrap();
        let pieces = comb.convex_pieces();
        assert!(pieces.iter().all(|piece| convex(piece)));
        assert!((area(&pieces) - signed_area(comb.points()).abs()).abs() < 1e-6);
    }

    #[test]
    fn a_crossing_or_degenerate_outline_is_refused_by_name() {
        let refuse = |points: &[[f32; 2]], expected: &str| {
            let error = Outline::new(points)
                .and_then(|outline| outline.validate())
                .unwrap_err();
            assert!(error.contains(expected), "{error}");
        };
        // A bow tie: edges 1 and 3 cross.
        refuse(
            &[[0.0, 0.0], [3.0, 2.0], [3.0, 0.0], [0.0, 1.0]],
            "edges 1 and 3 cross",
        );
        refuse(&[[0.0, 0.0], [1.0, 1.0]], "3 to 32 points, not 2");
        refuse(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]], "no area");
        refuse(
            &[[0.0, 0.0], [0.0, 0.0], [1.0, 1.0]],
            "points 1 and 2 are the same",
        );
        refuse(&[[0.0, 0.0], [2000.0, 0.0], [1.0, 1.0]], "point 2");
        refuse(
            &[[0.0, 0.0], [2.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
            "fold back",
        );
        let text = r#"[[0,0],[3,2],[3,0],[0,1]]"#;
        let error = serde_json::from_str::<Outline>(text)
            .unwrap_err()
            .to_string();
        assert!(error.contains("cross"), "{error}");
        let square: Outline =
            serde_json::from_str("[[-0.5,-0.5],[0.5,-0.5],[0.5,0.5],[-0.5,0.5]]").unwrap();
        assert_eq!(square, Outline::default());
        assert_eq!(
            serde_json::to_string(&square).unwrap(),
            "[[-0.5,-0.5],[0.5,-0.5],[0.5,0.5],[-0.5,0.5]]"
        );
    }

    #[test]
    fn points_move_insert_and_remove_within_the_limits() {
        let square = Outline::default();
        let moved = square.moved(2, [1.0, 1.0]).unwrap();
        assert_eq!(moved.points()[2], [1.0, 1.0]);
        assert!(square.moved(4, [0.0, 0.0]).is_none());
        let five = square.inserted(1, [0.6, 0.0]).unwrap();
        assert_eq!(five.points()[2], [0.6, 0.0]);
        let triangle = square.removed(0).unwrap();
        assert_eq!(triangle.points().len(), 3);
        assert!(triangle.removed(0).is_none(), "three points stay");
        let full = Outline::new(&[[0.0, 0.0]; 32]).unwrap();
        assert!(full.inserted(0, [1.0, 1.0]).is_none());
    }
}
