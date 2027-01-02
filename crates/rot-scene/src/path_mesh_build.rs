//! How a Path Mesh is made: cross-sections along the path, edges that do
//! not fold at bends, heights from the ground, then the triangles.
//!
//! A cross-section is always level from edge to edge before Follow Ground
//! moves it, so a steep path is a ramp and does not bank.
use std::sync::Arc;

use glam::{DMat4, DVec3};
use rot_assets::{Mesh, Vertex};

use crate::path::PathTable;
use crate::path_ground::{highest, Ground};
use crate::path_mesh::{MadeMesh, PathMesh};

/// World units between cross-sections, and between the points across one,
/// over ground and otherwise.
const GROUND_SPACING: f64 = 1.0;
const SPACING: f64 = 2.0;
/// Most points across a mesh that follows the ground, less one.
const MAX_ACROSS: usize = 16;
/// A bend gets a cross-section each time it has turned this far.
const BEND: f64 = 10.0 * std::f64::consts::PI / 180.0;
/// Most cross-sections. A longer path spaces them further apart.
pub const MAX_RINGS: usize = 4096;
/// An outer corner reaches out at most this many half widths.
const MITER_LIMIT: f64 = 2.0;
/// A sharper turn than this, seen from above, ends one strip and starts
/// another: the path doubles back over itself.
const TURNS_BACK: f64 = 150.0 * std::f64::consts::PI / 180.0;
/// A side face that turns further than this from the last has a hard edge.
const CREASE: f64 = 35.0 * std::f64::consts::PI / 180.0;
/// Lengths and doubled areas under this are nothing.
const TINY: f64 = 1e-9;

/// One cross-section: its two edges, the height of the path between them
/// and how far along the path it is.
#[derive(Clone, Copy, Debug)]
struct Ring {
    left: DVec3,
    right: DVec3,
    distance: f64,
}

/// Where a cross-section goes and which way the path runs there.
#[derive(Clone, Copy, Debug)]
struct Station {
    distance: f64,
    centre: DVec3,
    /// Level directions just before and just after, the same but at a
    /// corner of a path that is not smooth.
    before: DVec3,
    after: DVec3,
}

pub(crate) fn build(
    table: &PathTable,
    settings: &PathMesh,
    grounds: &[Ground],
    owner: DMat4,
) -> Option<MadeMesh> {
    let to_local = owner.inverse();
    if !to_local.is_finite() || owner.determinant() == 0.0 {
        return None;
    }
    let half = f64::from(settings.width) * 0.5;
    let spacing = if settings.follow_ground {
        GROUND_SPACING
    } else {
        SPACING
    };
    let (stations, coarse) = stations(table, half, spacing);
    let strips = strips(&stations, half, table.closed());
    let across = if settings.follow_ground {
        ((half * 2.0 / GROUND_SPACING).ceil() as usize).clamp(2, MAX_ACROSS)
    } else {
        1
    };
    // A closed path fits a whole number of texture lengths, so the picture
    // meets itself where the path does.
    let length = table.length();
    let uv_length = f64::from(settings.uv_length);
    let uv_length = if table.closed() {
        length / (length / uv_length).round().max(1.0)
    } else {
        uv_length
    };
    let mut shape = Shape::default();
    let mut on_ground = false;
    for strip in &strips {
        let mut top = surface(strip, across);
        if settings.follow_ground {
            on_ground |= lay(&mut top, across, grounds, strip.closed);
        }
        for point in &mut top {
            point.y += f64::from(settings.height_offset);
        }
        shape.add(strip, &top, across, settings, uv_length);
    }
    let mesh = shape.finish(owner, to_local)?;
    Some(MadeMesh {
        mesh: Arc::new(mesh),
        length,
        coarse,
        on_ground,
    })
}

/// The level direction of `along`; `None` when it runs straight up or down.
fn level(along: DVec3) -> Option<DVec3> {
    let flat = DVec3::new(along.x, 0.0, along.z);
    (flat.length() > 1e-3 * along.length() && along.length() > 0.0).then(|| flat.normalize())
}

/// Cross-sections evenly along the path, with more where it bends and one
/// at each corner. Returns whether the path is too long for `spacing`.
fn stations(table: &PathTable, half: f64, spacing: f64) -> (Vec<Station>, bool) {
    let length = table.length();
    let mut places: Vec<(f64, DVec3)> = Vec::new();
    for place in table.measured() {
        if places
            .last()
            .is_none_or(|(before, _)| place.0 - before > TINY)
        {
            places.push(place);
        }
    }
    // Directions either side of each measured place.
    let pieces: Vec<DVec3> = places
        .windows(2)
        .map(|pair| (pair[1].1 - pair[0].1).normalize_or_zero())
        .collect();
    let smooth = table.smooth();
    let sides = |index: usize| {
        if smooth {
            let along = table.direction_at(places[index].0);
            return (along, along);
        }
        let last = pieces.len() - 1;
        let around = table.closed();
        let before = match index {
            0 if around => pieces[last],
            0 => pieces[0],
            _ => pieces[index - 1],
        };
        let after = match index {
            index if index <= last => pieces[index],
            _ if around => pieces[0],
            _ => pieces[last],
        };
        (before, after)
    };
    let mut coarser = 1.0;
    let mut kept;
    loop {
        // Bends first: they stay where they are and even places give way.
        let mut bends: Vec<(f64, f64)> = Vec::new();
        let mut turned = 0.0;
        let mut previous = sides(0).1;
        for (index, &(distance, _)) in places.iter().enumerate().skip(1) {
            let (before, after) = sides(index);
            turned += previous.angle_between(before).abs();
            let corner = before.angle_between(after).abs();
            previous = after;
            turned += corner;
            if index + 1 < places.len() && turned >= BEND * coarser {
                turned = 0.0;
                // Room for a corner's cut, so nothing crowds inside it.
                let flat = match (level(before), level(after)) {
                    (Some(a), Some(b)) => a.angle_between(b).min(TURNS_BACK),
                    _ => 0.0,
                };
                bends.push((distance, half * (flat * 0.5).tan()));
            }
        }
        let steps = (length / (spacing * coarser)).ceil().max(1.0) as usize;
        let step = length / steps as f64;
        kept = vec![(0.0, false)];
        let mut next_bend = 0;
        for index in 1..steps {
            let even = index as f64 * step;
            while bends.get(next_bend).is_some_and(|bend| bend.0 <= even) {
                kept.push((bends[next_bend].0, true));
                next_bend += 1;
            }
            // Clear of the bends either side and of a closed path's corner
            // at its start.
            let room = |bend: Option<&(f64, f64)>| {
                bend.is_none_or(|&(at, room)| (at - even).abs() > room.max(step * 0.3))
            };
            let start = if table.closed() && !smooth {
                match (level(sides(0).0), level(sides(0).1)) {
                    (Some(a), Some(b)) => half * (a.angle_between(b).min(TURNS_BACK) * 0.5).tan(),
                    _ => 0.0,
                }
            } else {
                0.0
            };
            if room(bends.get(next_bend))
                && room(next_bend.checked_sub(1).and_then(|last| bends.get(last)))
                && even > start
                && length - even > start
            {
                kept.push((even, false));
            }
        }
        kept.extend(bends[next_bend..].iter().map(|bend| (bend.0, true)));
        kept.push((length, false));
        if kept.len() <= MAX_RINGS {
            break;
        }
        coarser *= 2.0;
    }
    let mut level_before = None;
    let mut stations: Vec<Station> = kept
        .iter()
        .map(|&(distance, _)| {
            let index = places.partition_point(|place| place.0 < distance - TINY);
            let at_place = places
                .get(index)
                .is_some_and(|place| (place.0 - distance).abs() <= TINY);
            let (before, after) = if smooth {
                let along = table.direction_at(distance);
                (along, along)
            } else if at_place {
                sides(index)
            } else {
                let along = pieces[index.clamp(1, pieces.len()) - 1];
                (along, along)
            };
            // Straight up or down keeps the way it was going.
            let before = level(before).or(level_before);
            let after = level(after).or(before);
            level_before = after;
            Station {
                distance,
                centre: if at_place {
                    places[index].1
                } else {
                    table.position_at(distance)
                },
                before: before.or(after).unwrap_or(DVec3::ZERO),
                after: after.unwrap_or(DVec3::ZERO),
            }
        })
        .collect();
    if table.closed() {
        let first = stations[0].centre;
        if let Some(last) = stations.last_mut() {
            last.centre = first;
        }
    }
    // A path that starts straight up takes its first level direction, and
    // one that never has any runs along +Z.
    let first = stations
        .iter()
        .find(|station| station.before != DVec3::ZERO)
        .map_or(DVec3::Z, |station| station.before);
    for station in &mut stations {
        if station.before == DVec3::ZERO {
            station.before = first;
        }
        if station.after == DVec3::ZERO {
            station.after = first;
        }
    }
    (stations, coarser > 1.0)
}

/// Cross-sections joined into one piece of road.
#[derive(Debug)]
struct Strip {
    rings: Vec<Ring>,
    /// The last cross-section is the first again.
    closed: bool,
}

/// Twice the area of a triangle seen from above, positive when it faces up.
fn faces_up(a: DVec3, b: DVec3, c: DVec3) -> f64 {
    (b.z - a.z) * (c.x - a.x) - (b.x - a.x) * (c.z - a.z)
}

/// Whether the four-sided piece between two cross-sections folds nowhere:
/// each of its corners turns the same way, or not at all.
fn flat_piece(from: &Ring, left: DVec3, right: DVec3) -> bool {
    let least = -TINY;
    let (a, b) = (from.left, from.right);
    faces_up(a, b, left) >= least
        && faces_up(b, right, left) >= least
        && faces_up(a, b, right) >= least
        && faces_up(a, right, left) >= least
        && faces_up(a, b, left) + faces_up(b, right, left) > TINY
}

/// `ring` as the cross-section after `from`: as it is, or with the edge on
/// the inside of the bend waiting where it was. `None` when either way folds.
fn joined(from: &Ring, ring: Ring) -> Option<Ring> {
    [
        ring,
        Ring {
            left: from.left,
            ..ring
        },
        Ring {
            right: from.right,
            ..ring
        },
    ]
    .into_iter()
    .find(|ring| flat_piece(from, ring.left, ring.right))
}

/// Place both edges at each cross-section. Where the inside edge of a bend
/// would run backwards it waits where it is until the road is past it, so
/// no piece folds over.
fn strips(stations: &[Station], half: f64, closed: bool) -> Vec<Strip> {
    let edge = |station: &Station| {
        let to_left = |along: DVec3| DVec3::Y.cross(along);
        let out = match (to_left(station.before) + to_left(station.after)).try_normalize() {
            Some(middle) => {
                let reach = middle.dot(to_left(station.after)).max(1.0 / MITER_LIMIT);
                middle * (half / reach)
            }
            None => to_left(station.after) * half,
        };
        Ring {
            left: station.centre + out,
            right: station.centre - out,
            distance: station.distance,
        }
    };
    let turns_back = |from: DVec3, to: DVec3| from.dot(to) <= TURNS_BACK.cos();
    // Begin a closed path where it is straightest, not inside a bend.
    let turns = |index: usize| {
        let count = stations.len() - 1;
        let before = stations[(index + count - 1) % count].after;
        let after = stations[(index + 1) % count].before;
        before.angle_between(after)
    };
    let count = stations.len() - 1;
    let start = if closed {
        (0..count).fold(0, |best, index| {
            if turns(index) + 1e-6 < turns(best) {
                index
            } else {
                best
            }
        })
    } else {
        0
    };
    let length = stations[count].distance;
    let ordered: Vec<Station> = if closed {
        (0..=count)
            .map(|step| {
                let index = start + step;
                let mut station = stations[index % count];
                if index >= count {
                    station.distance += length;
                }
                station
            })
            .collect()
    } else {
        stations.to_vec()
    };
    let mut strips = Vec::new();
    let mut rings: Vec<Ring> = Vec::new();
    // World units since an edge last moved on, and since a piece fitted.
    let mut waited = 0.0;
    let mut meets = false;
    let mut previous = ordered[0];
    for (index, station) in ordered.iter().enumerate() {
        let mut ring = edge(station);
        let Some(last) = rings.last().copied() else {
            rings.push(ring);
            previous = *station;
            continue;
        };
        // An end square to the way the path runs.
        let square = |station: &Station, along: DVec3| {
            edge(&Station {
                before: along,
                after: along,
                ..*station
            })
        };
        if turns_back(previous.after, station.before) {
            // A smooth path that stops and comes back turns over between
            // two cross-sections.
            strips.push(Strip {
                rings: std::mem::replace(&mut rings, vec![square(&previous, station.before)]),
                closed: false,
            });
            waited = 0.0;
        }
        let last = rings.last().copied().unwrap_or(last);
        let moved = station.centre - previous.centre;
        waited += moved.length();
        previous = *station;
        if index + 1 < ordered.len() && turns_back(station.before, station.after) {
            // End square to the way in and start again square to the way out.
            rings.extend(joined(&last, square(station, station.before)));
            strips.push(Strip {
                rings: std::mem::replace(&mut rings, vec![square(station, station.after)]),
                closed: false,
            });
            waited = 0.0;
            continue;
        }
        if closed && index + 1 == ordered.len() && strips.is_empty() {
            // The seam: the first cross-section again, after the last one
            // that joins it without a fold.
            let distance = ring.distance;
            ring = rings[0];
            ring.distance = distance;
            let joins = |from: &Ring| {
                let moved = (from.left + from.right - ring.left - ring.right) * 0.5;
                moved.x.hypot(moved.z) <= TINY || flat_piece(from, ring.left, ring.right)
            };
            if let Some(from) = rings.iter().rposition(joins).filter(|&from| from > 0) {
                rings.truncate(from + 1);
                rings.push(ring);
                meets = true;
            }
            break;
        }
        let straight_up = moved.x.hypot(moved.z) <= TINY;
        if straight_up {
            waited = 0.0;
        } else if let Some(fits) = joined(&last, ring) {
            if fits.left == ring.left && fits.right == ring.right {
                waited = 0.0;
            }
            ring = fits;
        } else {
            // Neither edge can move on. Leave this one out, and start again
            // if that goes on for too long to be one bend.
            if waited > half * 8.0 {
                strips.push(Strip {
                    rings: std::mem::replace(&mut rings, vec![ring]),
                    closed: false,
                });
                waited = 0.0;
            }
            continue;
        }
        rings.push(ring);
    }
    strips.push(Strip {
        rings,
        closed: meets,
    });
    strips.retain(|strip| strip.rings.len() > 1);
    strips
}

/// The top of a strip, `across + 1` points to a cross-section.
fn surface(strip: &Strip, across: usize) -> Vec<DVec3> {
    strip
        .rings
        .iter()
        .flat_map(|ring| {
            (0..=across).map(|column| ring.left.lerp(ring.right, column as f64 / across as f64))
        })
        .collect()
}

/// Move each point of a surface to the ground under it. A point with no
/// ground, over a hole or beside every terrain, keeps the path's shape:
/// it is lifted as much as the ground either side of the gap, blended from
/// one to the other. Returns whether any ground was found.
fn lay(points: &mut [DVec3], across: usize, grounds: &[Ground], closed: bool) -> bool {
    let columns = across + 1;
    let mut lifts: Vec<Option<f64>> = points
        .iter()
        .map(|point| highest(grounds, point.x, point.z).map(|height| height - point.y))
        .collect();
    // An edge past the side of the terrain goes by the nearest point across.
    for ring in lifts.chunks_mut(columns) {
        let found = ring.to_vec();
        for (column, lift) in ring.iter_mut().enumerate() {
            if lift.is_none() {
                *lift = (1..columns).find_map(|away| {
                    column
                        .checked_sub(away)
                        .and_then(|before| found[before])
                        .or_else(|| found.get(column + away).copied().flatten())
                });
            }
        }
    }
    let rings = points.len() / columns;
    let known: Vec<usize> = (0..rings)
        .filter(|&ring| lifts[ring * columns].is_some())
        .collect();
    let (Some(&first), Some(&last)) = (known.first(), known.last()) else {
        return false;
    };
    let gap = |ring: usize, column: usize| -> f64 {
        let lift = |ring: usize| lifts[ring * columns + column].unwrap_or(0.0);
        let after = known.partition_point(|&other| other < ring);
        let place = |ring: usize| points[ring * columns + column];
        let (from, to, along) = match (after.checked_sub(1).map(|at| known[at]), known.get(after)) {
            (Some(from), Some(&to)) => (from, to, ring - from),
            // Round the seam of a closed path; its last ring is its first.
            (None, Some(_)) | (Some(_), None) if closed => {
                let along = if ring >= last {
                    ring - last
                } else {
                    ring + (rings - 1) - last
                };
                (last, first + rings - 1, along)
            }
            (Some(only), None) | (None, Some(&only)) => return lift(only),
            (None, None) => return 0.0,
        };
        // By distance along this edge, not by count.
        let mut total = 0.0;
        let mut so_far = 0.0;
        for step in 0..to - from {
            let at = |step: usize| place((from + step) % (rings - 1).max(1));
            let piece = if to < rings {
                place(from + step).distance(place(from + step + 1))
            } else {
                at(step).distance(at(step + 1))
            };
            total += piece;
            if step < along {
                so_far += piece;
            }
        }
        let share = if total > 0.0 { so_far / total } else { 0.0 };
        let to = if to < rings { to } else { to - (rings - 1) };
        lift(from) + (lift(to) - lift(from)) * share
    };
    let moves: Vec<f64> = (0..points.len())
        .map(|index| lifts[index].unwrap_or_else(|| gap(index / columns, index % columns)))
        .collect();
    for (point, lift) in points.iter_mut().zip(moves) {
        point.y += lift;
    }
    true
}

/// Triangles in world space, with normals gathered as they are added.
#[derive(Default)]
struct Shape {
    points: Vec<DVec3>,
    normals: Vec<DVec3>,
    uvs: Vec<[f64; 2]>,
    indices: Vec<u32>,
    /// Pairs that are one point with two texture coordinates.
    seams: Vec<(usize, usize)>,
}

impl Shape {
    fn point(&mut self, point: DVec3, uv: [f64; 2]) -> usize {
        self.points.push(point);
        self.normals.push(DVec3::ZERO);
        self.uvs.push(uv);
        self.points.len() - 1
    }

    /// Add a triangle unless it has no area.
    fn triangle(&mut self, corners: [usize; 3]) {
        let [a, b, c] = corners.map(|index| self.points[index]);
        let normal = (b - a).cross(c - a);
        let longest = (b - a).length().max((c - a).length()).max((c - b).length());
        // A sliver thinner than a hundredth of a millimetre is nothing.
        if normal.length() <= longest * 1e-5 {
            return;
        }
        for index in corners {
            self.normals[index] += normal;
        }
        self.indices.extend(corners.map(|index| index as u32));
    }

    /// The faces between two rows of points, facing the way that is up when
    /// the first row runs left to right and the second lies ahead of it.
    fn between(&mut self, near: &[usize], far: &[usize]) {
        for (near, far) in near.windows(2).zip(far.windows(2)) {
            self.triangle([near[0], near[1], far[0]]);
            self.triangle([near[1], far[1], far[0]]);
        }
    }

    fn add(
        &mut self,
        strip: &Strip,
        top: &[DVec3],
        across: usize,
        settings: &PathMesh,
        uv_length: f64,
    ) {
        let columns = across + 1;
        let along = |ring: usize| strip.rings[ring].distance / uv_length;
        let rings = strip.rings.len();
        let down = DVec3::Y * f64::from(settings.thickness);
        let deep = f64::from(settings.thickness) / f64::from(settings.width);
        let share = |column: usize| column as f64 / across as f64;
        // Each sheet is rows of points: at a cross-section the row the piece
        // before it ends on and the row the piece after it starts from,
        // which are one row but at a hard edge.
        let mut sheets: Vec<Vec<[Vec<usize>; 2]>> = Vec::new();
        let at = |ring: usize, column: usize| top[ring * columns + column];
        let sheet = |shape: &mut Self,
                     hard: &dyn Fn(usize) -> bool,
                     row: &dyn Fn(usize) -> Vec<(DVec3, f64)>| {
            (0..rings)
                .map(|ring| {
                    let mut points = || -> Vec<usize> {
                        row(ring)
                            .into_iter()
                            .map(|(point, u)| shape.point(point, [u, along(ring)]))
                            .collect()
                    };
                    let ends = points();
                    let starts = if hard(ring) { points() } else { ends.clone() };
                    [ends, starts]
                })
                .collect::<Vec<_>>()
        };
        // Whether a side turns sharply at a cross-section, seen from above.
        let creased = |ring: usize, column: usize| {
            let (before, after) = if ring > 0 && ring + 1 < rings {
                (ring - 1, ring + 1)
            } else if strip.closed {
                (rings - 2, 1)
            } else {
                return false;
            };
            let here = at(ring, column);
            let flat = |along: DVec3| DVec3::new(along.x, 0.0, along.z);
            let (way_in, way_out) = (
                flat(here - at(before, column)),
                flat(at(after, column) - here),
            );
            way_in.length() > TINY
                && way_out.length() > TINY
                && way_in.angle_between(way_out) > CREASE
        };
        let soft = |_: usize| false;
        sheets.push(sheet(self, &soft, &|ring| {
            (0..columns)
                .map(|column| (at(ring, column), share(column)))
                .collect()
        }));
        if settings.thickness > 0.0 {
            // The underside, right to left, and the two sides.
            sheets.push(sheet(self, &soft, &|ring| {
                (0..columns)
                    .rev()
                    .map(|column| (at(ring, column) - down, share(column)))
                    .collect()
            }));
            sheets.push(sheet(self, &|ring| creased(ring, across), &|ring| {
                let edge = at(ring, across);
                vec![(edge, 0.0), (edge - down, deep)]
            }));
            sheets.push(sheet(self, &|ring| creased(ring, 0), &|ring| {
                let edge = at(ring, 0);
                vec![(edge - down, deep), (edge, 0.0)]
            }));
        }
        for sheet in &sheets {
            for pair in sheet.windows(2) {
                self.between(&pair[0][1], &pair[1][0]);
            }
            // The two ends of a closed path share their normals, unless
            // there is a hard edge between them.
            if strip.closed && sheet[0][0] == sheet[0][1] {
                let (first, last) = (&sheet[0][1], &sheet[rings - 1][0]);
                self.seams
                    .extend(first.iter().copied().zip(last.iter().copied()));
            }
        }
        if settings.thickness > 0.0 && !strip.closed {
            for (ring, start) in [(0, true), (rings - 1, false)] {
                let row = |shape: &mut Self, lower: bool| -> Vec<usize> {
                    (0..columns)
                        .map(|column| {
                            let drop = if lower { down } else { DVec3::ZERO };
                            let v = if lower {
                                f64::from(settings.thickness) / uv_length
                            } else {
                                0.0
                            };
                            shape.point(at(ring, column) - drop, [share(column), v])
                        })
                        .collect()
                };
                let (upper, lower) = (row(self, false), row(self, true));
                if start {
                    self.between(&lower, &upper);
                } else {
                    self.between(&upper, &lower);
                }
            }
        }
    }

    /// The mesh in the object's own space.
    fn finish(mut self, owner: DMat4, to_local: DMat4) -> Option<Mesh> {
        if self.indices.is_empty() {
            return None;
        }
        for &(first, last) in &self.seams {
            let both = self.normals[first] + self.normals[last];
            self.normals[first] = both;
            self.normals[last] = both;
        }
        let vertices: Vec<Vertex> = self
            .points
            .iter()
            .zip(&self.normals)
            .map(|(&point, &normal)| {
                // The renderer turns normals by the inverse transpose.
                let normal = owner
                    .transpose()
                    .transform_vector3(normal.normalize_or_zero())
                    .try_normalize()
                    .unwrap_or(DVec3::Y);
                Vertex {
                    position: to_local.transform_point3(point).as_vec3().to_array(),
                    normal: normal.as_vec3().to_array(),
                }
            })
            .collect();
        if !vertices
            .iter()
            .all(|vertex| vertex.position.iter().all(|value| value.is_finite()))
        {
            return None;
        }
        // Triangles stay wound as they are in the world: drawing and
        // colliders turn nothing over for a mirrored object.
        let texcoords: Vec<[f32; 2]> = self
            .uvs
            .iter()
            .map(|uv| uv.map(|value| value as f32))
            .collect();
        let tangents = rot_assets::compute_mesh_tangents(&vertices, &self.indices, &texcoords);
        Some(Mesh {
            vertices,
            indices: self.indices,
            texcoords: Some(texcoords),
            tangents: Some(tangents),
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        })
    }
}
