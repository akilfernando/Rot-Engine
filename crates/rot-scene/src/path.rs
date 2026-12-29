//! Path: a line through the level made of the object's child objects. Its
//! points are the direct children in Hierarchy order, so the move tool,
//! Duplicate, Delete and drag to reorder edit it. A smooth path is a
//! centripetal Catmull-Rom curve through every point; an open one's ends
//! continue straight out from its last stretch, so it starts and ends at
//! its first and last points. Distances along it are in world units.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use glam::DVec3;
use serde::{Deserialize, Serialize};

/// The shape options of a path.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Path {
    /// Curve through the points; off, straight lines between them.
    pub smooth: bool,
    /// Join the last point back to the first.
    pub closed: bool,
}

impl Default for Path {
    fn default() -> Self {
        Self {
            smooth: true,
            closed: false,
        }
    }
}

/// Most child objects a path may have as points.
pub const MAX_PATH_POINTS: usize = 1000;
/// Straight pieces each stretch of a smooth path is measured with.
pub const SMOOTH_STEPS: usize = 16;
/// Points closer than this to the one before are the same point.
const SAME_POINT: f64 = 1e-6;

/// Check the object holding a Path: one Path on it, and no more than
/// `MAX_PATH_POINTS` children. Fewer than two points is not refused: the
/// Inspector says so and a camera on it holds still with one warning.
pub(crate) fn validate_owner(
    owner: usize,
    components: &[crate::component_scene::ComponentInstance],
    parents: &[Option<usize>],
) -> Result<(), crate::SceneError> {
    let paths = components
        .iter()
        .filter(|component| matches!(component.kind, crate::component_scene::Component::Path(_)))
        .count();
    if paths > 1 {
        return Err(crate::SceneError::Invalid(
            "An object can hold one Path; its children are the points.".into(),
        ));
    }
    let points = parents
        .iter()
        .filter(|parent| **parent == Some(owner))
        .count();
    if points > MAX_PATH_POINTS {
        return Err(crate::SceneError::Invalid(format!(
            "A Path can have at most {MAX_PATH_POINTS} points (child objects); it has {points}."
        )));
    }
    Ok(())
}

/// The direct children of `owner` in Hierarchy order that are points: the
/// enabled ones. A child is a point whatever it holds; its own children are
/// not points of this path.
pub fn point_indices(owner: usize, parents: &[Option<usize>], enabled: &[bool]) -> Vec<usize> {
    parents
        .iter()
        .enumerate()
        .filter(|&(index, parent)| {
            *parent == Some(owner) && enabled.get(index).copied().unwrap_or(true)
        })
        .map(|(index, _)| index)
        .collect()
}

/// One measured place on the path.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    /// The stretch it is on and how far along that stretch, 0 to 1.
    stretch: usize,
    t: f64,
    /// World units from the start.
    distance: f64,
    position: DVec3,
}

/// A path measured by distance: built once from its points' world
/// positions and kept until a point moves.
#[derive(Clone, Debug, PartialEq)]
pub struct PathTable {
    points: Vec<DVec3>,
    smooth: bool,
    closed: bool,
    samples: Vec<Sample>,
    length: f64,
}

impl PathTable {
    /// Measure a path through `points` in order. `None` when fewer than two
    /// separate points remain after dropping repeats.
    pub fn build(points: &[DVec3], path: Path) -> Option<Self> {
        let mut kept: Vec<DVec3> = Vec::with_capacity(points.len());
        for &point in points {
            if !point.is_finite() {
                return None;
            }
            if kept
                .last()
                .is_none_or(|last| last.distance(point) > SAME_POINT)
            {
                kept.push(point);
            }
        }
        if path.closed && kept.len() > 2 && kept[0].distance(kept[kept.len() - 1]) <= SAME_POINT {
            kept.pop();
        }
        if kept.len() < 2 {
            return None;
        }
        let mut table = Self {
            points: kept,
            smooth: path.smooth,
            closed: path.closed,
            samples: Vec::new(),
            length: 0.0,
        };
        let steps = if path.smooth { SMOOTH_STEPS } else { 1 };
        let stretches = table.stretches();
        table.samples.reserve(stretches * steps + 1);
        let mut previous = table.points[0];
        let mut distance = 0.0;
        table.samples.push(Sample {
            stretch: 0,
            t: 0.0,
            distance,
            position: previous,
        });
        for stretch in 0..stretches {
            for step in 1..=steps {
                let t = step as f64 / steps as f64;
                let position = table.eval(stretch, t);
                distance += position.distance(previous);
                previous = position;
                table.samples.push(Sample {
                    stretch,
                    t,
                    distance,
                    position,
                });
            }
        }
        table.length = distance;
        (distance > SAME_POINT).then_some(table)
    }

    /// Total length in world units.
    pub fn length(&self) -> f64 {
        self.length
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    /// The points the path runs through, repeats dropped.
    pub fn points(&self) -> &[DVec3] {
        &self.points
    }

    /// The measured places in order, for drawing the line.
    pub fn polyline(&self) -> impl Iterator<Item = DVec3> + '_ {
        self.samples.iter().map(|sample| sample.position)
    }

    /// The measured places in order with their distances.
    pub(crate) fn measured(&self) -> impl Iterator<Item = (f64, DVec3)> + '_ {
        self.samples
            .iter()
            .map(|sample| (sample.distance, sample.position))
    }

    pub(crate) fn smooth(&self) -> bool {
        self.smooth
    }

    fn stretches(&self) -> usize {
        if self.closed {
            self.points.len()
        } else {
            self.points.len() - 1
        }
    }

    /// A point by index, wrapping on a closed path and continuing straight
    /// out past either end of an open one.
    fn control(&self, index: isize) -> DVec3 {
        let n = self.points.len() as isize;
        if self.closed {
            return self.points[index.rem_euclid(n) as usize];
        }
        if index < 0 {
            2.0 * self.points[0] - self.points[1]
        } else if index >= n {
            2.0 * self.points[(n - 1) as usize] - self.points[(n - 2) as usize]
        } else {
            self.points[index as usize]
        }
    }

    /// The place `t` (0 to 1) along a stretch.
    fn eval(&self, stretch: usize, t: f64) -> DVec3 {
        let i = stretch as isize;
        let (p1, p2) = (self.control(i), self.control(i + 1));
        if !self.smooth {
            return p1.lerp(p2, t);
        }
        let (p0, p3) = (self.control(i - 1), self.control(i + 2));
        // Centripetal knots: no loops or cusps inside a stretch.
        let knot = |a: DVec3, b: DVec3| a.distance(b).sqrt().max(1e-9);
        let t0 = 0.0;
        let t1 = t0 + knot(p0, p1);
        let t2 = t1 + knot(p1, p2);
        let t3 = t2 + knot(p2, p3);
        let u = t1 + (t2 - t1) * t;
        let mix = |a: DVec3, b: DVec3, ta: f64, tb: f64| a + (b - a) * ((u - ta) / (tb - ta));
        let a1 = mix(p0, p1, t0, t1);
        let a2 = mix(p1, p2, t1, t2);
        let a3 = mix(p2, p3, t2, t3);
        let b1 = mix(a1, a2, t0, t2);
        let b2 = mix(a2, a3, t1, t3);
        mix(b1, b2, t1, t2)
    }

    /// A distance held on the path: wrapped round a closed one, clamped to
    /// the ends of an open one.
    pub fn hold(&self, distance: f64) -> f64 {
        if !distance.is_finite() {
            return 0.0;
        }
        if self.closed {
            distance.rem_euclid(self.length)
        } else {
            distance.clamp(0.0, self.length)
        }
    }

    /// How far to go from `from` to reach `to`: the short way round a
    /// closed path.
    pub fn toward(&self, from: f64, to: f64) -> f64 {
        let delta = to - from;
        if !self.closed {
            return delta;
        }
        let half = self.length * 0.5;
        (delta + half).rem_euclid(self.length) - half
    }

    /// The two measured places either side of a distance, and how far
    /// between them it is, 0 to 1.
    fn between(&self, distance: f64) -> (Sample, Sample, f64) {
        let distance = self.hold(distance);
        let next = self
            .samples
            .partition_point(|sample| sample.distance <= distance)
            .clamp(1, self.samples.len() - 1);
        let (a, b) = (self.samples[next - 1], self.samples[next]);
        let span = b.distance - a.distance;
        let fraction = if span > 0.0 {
            ((distance - a.distance) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (a, b, fraction)
    }

    /// The stretch and its `t` at a distance.
    fn locate(&self, distance: f64) -> (usize, f64) {
        let (a, b, fraction) = self.between(distance);
        let start = if a.stretch == b.stretch { a.t } else { 0.0 };
        (b.stretch, start + (b.t - start) * fraction)
    }

    /// The world position at a distance along the path: on the measured
    /// line, so equal steps of distance are equal steps in the world and
    /// the place is the one `nearest` finds.
    pub fn position_at(&self, distance: f64) -> DVec3 {
        let (a, b, fraction) = self.between(distance);
        a.position.lerp(b.position, fraction)
    }

    /// The direction the path runs at a distance, a unit vector.
    pub fn direction_at(&self, distance: f64) -> DVec3 {
        let (stretch, t) = self.locate(distance);
        let step = 1e-4;
        let (before, after) = ((t - step).max(0.0), (t + step).min(1.0));
        (self.eval(stretch, after) - self.eval(stretch, before))
            .try_normalize()
            .unwrap_or_else(|| {
                (self.control(stretch as isize + 1) - self.control(stretch as isize))
                    .normalize_or_zero()
            })
    }

    /// The distance along the path of its place nearest `point`.
    pub fn nearest(&self, point: DVec3) -> f64 {
        self.nearest_in(point, None)
    }

    /// As `nearest`, looking only within `reach` either way of `around`, so
    /// a path that passes near itself does not jump to another stretch.
    pub fn nearest_around(&self, point: DVec3, around: f64, reach: f64) -> f64 {
        self.nearest_in(point, Some((self.hold(around), reach)))
    }

    fn nearest_in(&self, point: DVec3, window: Option<(f64, f64)>) -> f64 {
        let mut best = (f64::INFINITY, 0.0);
        for pair in self.samples.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if let Some((around, reach)) = window {
                // Skip a piece wholly outside the window.
                let middle = (a.distance + b.distance) * 0.5;
                let half = (b.distance - a.distance) * 0.5;
                if self.toward(around, middle).abs() > reach + half {
                    continue;
                }
            }
            let line = b.position - a.position;
            let squared = line.length_squared();
            let u = if squared > 0.0 {
                ((point - a.position).dot(line) / squared).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let gap = (a.position + line * u).distance_squared(point);
            if gap < best.0 {
                best = (gap, a.distance + (b.distance - a.distance) * u);
            }
        }
        if best.0.is_finite() {
            self.hold(best.1)
        } else {
            window.map_or(0.0, |(around, _)| around)
        }
    }
}

/// The points and settings a table was measured from, and the table.
type Measured = (Vec<DVec3>, Path, Option<Arc<PathTable>>);

/// The table of one path, rebuilt only when its points move. Shared by
/// clones of the draw plan that holds it.
#[derive(Debug, Default)]
pub struct PathCache {
    last: Mutex<Option<Measured>>,
    builds: AtomicU64,
}

impl PathCache {
    /// The table for these points, measured again only when they or the
    /// options differ from the last call's.
    pub fn table(&self, points: &[DVec3], path: Path) -> Option<Arc<PathTable>> {
        self.table_of(points.iter().copied(), path)
    }

    /// As `table`, reading the points from an iterator so an unchanged
    /// path costs a comparison and no allocation.
    pub fn table_of(
        &self,
        points: impl Iterator<Item = DVec3> + Clone,
        path: Path,
    ) -> Option<Arc<PathTable>> {
        let mut last = self
            .last
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some((kept, options, table)) = last.as_ref() {
            if *options == path && kept.iter().copied().eq(points.clone()) {
                return table.clone();
            }
        }
        self.builds.fetch_add(1, Ordering::Relaxed);
        let points: Vec<DVec3> = points.collect();
        let table = PathTable::build(&points, path).map(Arc::new);
        *last = Some((points, path, table.clone()));
        table
    }

    /// How many times the table was measured, for tests and the profiler.
    pub fn builds(&self) -> u64 {
        self.builds.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
#[path = "path_tests.rs"]
mod tests;
