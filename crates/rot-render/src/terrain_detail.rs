//! Which step each chunk of a terrain is drawn at from one camera: the
//! coarsest whose ground looks, to the pixel, like the full ground.
//!
//! Each step of a chunk is compared with the full ground once, when its mesh
//! is first drawn:
//!
//! - **Height.** How far the coarser ground lies above or below the full one,
//!   at most, whatever steps the chunks beside it take.
//! - **Paint and light.** Every sample left out has the paint and the normal
//!   its triangle gives it instead of its own. How wrong that is, from 0 to
//!   1, is the share of the ground painted with another layer, or the change
//!   of the normal if that is more. Added up along a row or column of a drawn
//!   square and times the distance between samples, it is a width: that much
//!   ground, across the thing that is lost, looks entirely wrong. A path one
//!   sample wide is one sample of width, however it runs. Paint that fades
//!   evenly over the ground is next to none.
//!
//! A step is good when none of these is a pixel long on screen, times the
//! view's LOD Bias. So a path stays for as long as it is a pixel wide, and
//! ground painted in soft shades still gets coarser with distance.
use std::sync::{mpsc, Arc, OnceLock, Weak};

use glam::{Mat4, Vec3, Vec4};
use rot_assets::Mesh;
use rot_scene::{height_grid, mesh_memory::MeshMemory};

use crate::{
    foliage_cull::box_distance,
    frustum,
    terrain_chunks::{Chunks, EAST, NORTH, SOUTH, STEPS, WEST},
};

/// How far one step of a chunk departs from the full ground, as lengths in
/// the terrain's own space along X, Y and Z: Y is height, X and Z the widths
/// of ground that looks wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Departure(Vec3);

/// A terrain's chunks and what each step costs them in looks.
#[derive(Debug)]
pub(super) struct TerrainDetail {
    pub chunks: Chunks,
    /// The middle and half size of each chunk in the terrain's own space.
    pub boxes: Vec<(Vec3, Vec3)>,
    departures: Vec<[Departure; STEPS.len()]>,
}

/// What is known of a mesh: nothing yet, that it is no terrain, or its detail.
type Answer = Arc<OnceLock<Option<Arc<TerrainDetail>>>>;

/// The detail of a mesh that is a terrain. It is worked out once for each
/// mesh, on a thread of its own, as a large terrain takes longer than a frame
/// can spare; until it is there this is `None` and the terrain is drawn in
/// full, which looks the same. So is ground being shaped, whose mesh is new
/// with every stamp. A run that draws every picture for a file waits instead,
/// to draw the same triangles each time.
pub(super) fn terrain_detail(mesh: &Arc<Mesh>) -> Option<Arc<TerrainDetail>> {
    static KNOWN: MeshMemory<Answer> = MeshMemory::new();
    let answer = KNOWN.get(mesh, |mesh| {
        let answer = Answer::default();
        // Without a worker the terrain stays in full.
        let _ = worker().send((Arc::downgrade(mesh), Arc::clone(&answer)));
        answer
    });
    if cfg!(test) || rot_scene::presentation_clock::is_held() {
        answer_for(mesh, &answer);
    }
    answer.get().cloned().flatten()
}

fn answer_for(mesh: &Arc<Mesh>, answer: &Answer) {
    answer.get_or_init(|| TerrainDetail::find(mesh).map(Arc::new));
}

fn worker() -> &'static mpsc::Sender<(Weak<Mesh>, Answer)> {
    static WORKER: OnceLock<mpsc::Sender<(Weak<Mesh>, Answer)>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (sender, asked) = mpsc::channel::<(Weak<Mesh>, Answer)>();
        let _ = std::thread::Builder::new()
            .name("terrain detail".into())
            .spawn(move || {
                for (mesh, answer) in asked {
                    // A mesh that is gone by now is not asked about again.
                    if let Some(mesh) = mesh.upgrade() {
                        answer_for(&mesh, &answer);
                    }
                }
            });
        sender
    })
}

impl TerrainDetail {
    fn find(mesh: &Arc<Mesh>) -> Option<Self> {
        let grid = height_grid(mesh)?;
        let [columns, rows] = grid.samples();
        // A model may be laid out as a grid too. Coarser squares fit it only
        // if its texture runs evenly over it, as a terrain's does.
        let even = |(index, uv): (usize, &[f32; 2])| {
            let (column, row) = (index % columns, index / columns);
            (uv[0] - column as f32 / (columns - 1) as f32).abs() < 1e-4
                && (uv[1] - 1.0 + row as f32 / (rows - 1) as f32).abs() < 1e-4
        };
        if !mesh.shapes.is_empty()
            || !(mesh.texcoords.as_ref()).is_some_and(|uvs| uvs.iter().enumerate().all(even))
        {
            return None;
        }
        let chunks = Chunks::new(columns, rows, grid.holes().to_vec());
        if chunks.len() == 1 && chunks.coarsest(0) == 1 {
            return None;
        }
        let ground = Ground::new(mesh, columns, grid.step());
        let (boxes, departures) = (0..chunks.len())
            .map(|chunk| {
                let squares = chunks.squares(chunk);
                let mut departures = [Departure::default(); STEPS.len()];
                if chunks.coarsest(chunk) > 1 {
                    for (departure, step) in departures.iter_mut().zip(STEPS).skip(1) {
                        *departure = ground.departure(squares, step);
                    }
                }
                (ground.bounds(squares), departures)
            })
            .unzip();
        Some(Self {
            chunks,
            boxes,
            departures,
        })
    }

    /// The step of every chunk of the terrain where it stands in `world`.
    pub fn steps(&self, world: Mat4, view: &DetailView) -> Vec<usize> {
        let clip = view.clip_from_world * world;
        (self.boxes.iter().zip(&self.departures).enumerate())
            .map(|(chunk, (&(center, extents), departures))| {
                let coarsest = self.chunks.coarsest(chunk);
                let depth = view.depth(frustum::world_aabb(world, center, extents));
                STEPS
                    .into_iter()
                    .zip(departures)
                    .rev()
                    .filter(|&(step, _)| step <= coarsest)
                    .find(|(_, Departure(lengths))| {
                        [
                            clip.x_axis * lengths.x,
                            clip.y_axis * lengths.y,
                            clip.z_axis * lengths.z,
                        ]
                        .into_iter()
                        .all(|across| view.pixels(across, depth) * view.bias < 1.0)
                    })
                    .map_or(1, |(step, _)| step)
            })
            .collect()
    }
}

/// What a camera needs to know to choose.
#[derive(Clone, Copy, Debug)]
pub(super) struct DetailView {
    clip_from_world: Mat4,
    /// Half the picture's width and height in pixels.
    half: [f32; 2],
    /// Where a perspective camera stands.
    eye: Option<Vec3>,
    /// The least clip W a point on screen has for each unit it is away from
    /// the eye: it is least in a corner of the picture.
    depth_per_distance: f32,
    /// The view's LOD Bias: more than 1 keeps more detail.
    bias: f32,
}

impl DetailView {
    /// `eye_mode` is the camera's `[x, y, z, perspective]` and `pixels` the
    /// size of the picture it draws.
    pub fn new(clip_from_world: Mat4, eye_mode: [f32; 4], pixels: [f32; 2], bias: f32) -> Self {
        let eye = (eye_mode[3] > 0.5).then(|| Vec3::from_slice(&eye_mode[..3]));
        let depth_per_distance = eye.map_or(0.0, |eye| {
            let world = clip_from_world.inverse();
            let depth = clip_from_world.row(3).truncate();
            [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
                .into_iter()
                .map(|(x, y)| {
                    let corner = world.project_point3(Vec3::new(x, y, 0.5)) - eye;
                    depth.dot(corner) / corner.length()
                })
                .fold(f32::INFINITY, f32::min)
        });
        Self {
            clip_from_world,
            half: pixels.map(|side| side * 0.5),
            eye,
            depth_per_distance: if depth_per_distance.is_finite() {
                depth_per_distance.max(0.0)
            } else {
                0.0
            },
            bias,
        }
    }

    /// The least clip W of the points of a world box that are on screen. For
    /// a box behind the camera or beside its view it is that of a box as far
    /// away in view, so a shadow from there is as fine as one from ahead.
    fn depth(&self, (center, extents): (Vec3, Vec3)) -> f32 {
        let row = self.clip_from_world.row(3);
        let nearest = row.dot(center.extend(1.0)) - row.truncate().abs().dot(extents);
        let away = self.eye.map_or(0.0, |eye| {
            box_distance(eye, center, extents) * self.depth_per_distance
        });
        nearest.max(away)
    }

    /// The most pixels between two points on screen that lie `across`, in
    /// clip space, from each other, no nearer than `depth`. Infinite where
    /// the camera may touch them.
    fn pixels(&self, across: Vec4, depth: f32) -> f32 {
        if across == Vec4::ZERO {
            return 0.0;
        }
        // Moving by d takes x/w to (x + d.x) / (w + d.w): a difference of
        // (d.x - x/w * d.w) / (w + d.w), and x/w is within 1 on screen.
        let toward = across.w.abs();
        let pixels = ((across.x.abs() + toward) * self.half[0])
            .hypot((across.y.abs() + toward) * self.half[1])
            / depth;
        if depth > 0.0 && pixels.is_finite() {
            pixels
        } else {
            f32::INFINITY
        }
    }
}

/// The samples of a terrain, as they are compared.
struct Ground<'a> {
    mesh: &'a Mesh,
    columns: usize,
    /// Distance between samples along X and Z.
    apart: [f32; 2],
}

/// One sample's height, normal and paint: the shares of layers 1 to 3.
#[derive(Clone, Copy)]
struct Sample {
    normal_height: Vec4,
    paint: Vec4,
}

impl Sample {
    /// The point `x` of the way from `self` to `along` and `y` to `down`,
    /// on the triangle the three make.
    fn between(self, along: Self, x: f32, down: Self, y: f32) -> Self {
        let mix = |a: Vec4, b: Vec4, c: Vec4| a + (b - a) * x + (c - a) * y;
        Self {
            normal_height: mix(self.normal_height, along.normal_height, down.normal_height),
            paint: mix(self.paint, along.paint, down.paint),
        }
    }

    /// How far `self` lies above `other`; less than 0 below it.
    fn above(self, other: Self) -> f32 {
        self.normal_height.w - other.normal_height.w
    }

    /// How wrong the ground looks with `self` where `other` belongs, 0 to 1.
    fn wrong(self, other: Self) -> f32 {
        // The shares gained; the base layer has what the others leave.
        let gained = self.paint - other.paint;
        let more = gained.max(Vec4::ZERO).element_sum();
        let less = (-gained).max(Vec4::ZERO).element_sum();
        let turned = (self.normal_height - other.normal_height)
            .truncate()
            .length();
        more.max(less).max(turned).min(1.0)
    }
}

/// What one drawn square gets wrong.
#[derive(Clone, Copy, Default)]
struct Wrong {
    /// How far it lies below the full ground at most, 0 or less, and above.
    below: f32,
    above: f32,
    /// The most samples that look wrong along one row, and along one column.
    row: f32,
    column: f32,
}

impl Wrong {
    fn lies(&mut self, above: f32) {
        self.below = self.below.min(above);
        self.above = self.above.max(above);
    }
}

impl<'a> Ground<'a> {
    fn new(mesh: &'a Mesh, columns: usize, apart: [f32; 2]) -> Self {
        Self {
            mesh,
            columns,
            apart,
        }
    }

    fn at(&self, column: usize, row: usize) -> Sample {
        let index = row * self.columns + column;
        let vertex = &self.mesh.vertices[index];
        Sample {
            normal_height: Vec3::from(vertex.normal).extend(vertex.position[1]),
            paint: (self.mesh.colors.as_ref()).map_or(Vec4::ZERO, |colors| {
                let [r, g, b, _] = colors[index].map(|share| f32::from(share) / 65_535.0);
                Vec4::new(r, g, b, 0.0)
            }),
        }
    }

    fn bounds(&self, [left, top, right, bottom]: [usize; 4]) -> (Vec3, Vec3) {
        let mut low = Vec3::INFINITY;
        let mut high = Vec3::NEG_INFINITY;
        for row in top..=bottom {
            for vertex in &self.mesh.vertices[row * self.columns..][left..=right] {
                low = low.min(vertex.position.into());
                high = high.max(vertex.position.into());
            }
        }
        ((low + high) * 0.5, (high - low) * 0.5)
    }

    /// How far a whole chunk at `step` departs from the full ground, whatever
    /// steps the chunks beside it have.
    fn departure(&self, squares: [usize; 4], step: usize) -> Departure {
        let [left, top, right, bottom] = squares;
        let mut most = Vec3::ZERO;
        for row in (top..bottom).step_by(step) {
            for column in (left..right).step_by(step) {
                let on = |side: usize| match side {
                    WEST => column == left,
                    SOUTH => row + step == bottom,
                    EAST => column + step == right,
                    NORTH => row == top,
                    _ => unreachable!("a square has four sides"),
                };
                let mut wrong = self.square([column, row], step, false);
                // Points of finer neighbors on two sides that meet in the
                // north-west or south-east turn the cut the other way.
                if (on(NORTH) && on(WEST)) || (on(SOUTH) && on(EAST)) {
                    let turned = self.square([column, row], step, true);
                    wrong.below = wrong.below.min(turned.below);
                    wrong.above = wrong.above.max(turned.above);
                    wrong.row = wrong.row.max(turned.row);
                    wrong.column = wrong.column.max(turned.column);
                }
                // More points on a side move what lies between it and the
                // corner opposite, at most by as much as they move the side:
                // up where the side lay below the ground, down where above.
                let mut side = Wrong::default();
                for which in [WEST, SOUTH, EAST, NORTH] {
                    if on(which) {
                        let one = self.side([column, row], step, which);
                        side.below = side.below.min(one.below);
                        side.above = side.above.max(one.above);
                        side.row = side.row.max(one.row);
                    }
                }
                most.y = (most.y)
                    .max(wrong.above - side.below)
                    .max(side.above - wrong.below);
                // What is lost is as wide as it is across, not along: a path
                // down a column is one sample of each row it crosses.
                let across = (wrong.row + side.row) * self.apart[0];
                let down = (wrong.column + side.row) * self.apart[1];
                if across <= down {
                    most.x = most.x.max(across);
                } else {
                    most.z = most.z.max(down);
                }
            }
        }
        Departure(most)
    }

    /// One drawn square against the samples under it, cut from the
    /// north-east to the south-west or, when `turned`, the other way.
    fn square(&self, [column, row]: [usize; 2], step: usize, turned: bool) -> Wrong {
        let north_west = self.at(column, row);
        let north_east = self.at(column + step, row);
        let south_west = self.at(column, row + step);
        let south_east = self.at(column + step, row + step);
        let share = |samples: f32| samples / step as f32;
        let drawn = |x: f32, y: f32| match (turned, x + y <= 1.0, x >= y) {
            (false, true, _) => north_west.between(north_east, x, south_west, y),
            (false, false, _) => south_east.between(south_west, 1.0 - x, north_east, 1.0 - y),
            (true, _, true) => north_east.between(north_west, 1.0 - x, south_east, y),
            (true, _, false) => south_west.between(south_east, x, north_west, 1.0 - y),
        };
        let mut wrong = Wrong::default();
        let mut columns = [0.0_f32; 17];
        for south in 0..=step {
            let mut along = 0.0;
            for (east, down) in columns.iter_mut().enumerate().take(step + 1) {
                let there = self.at(column + east, row + south);
                let instead = drawn(share(east as f32), share(south as f32));
                wrong.lies(instead.above(there));
                let looks = instead.wrong(there);
                along += looks;
                *down += looks;
            }
            wrong.row = wrong.row.max(along);
        }
        wrong.column = columns.into_iter().fold(0.0, f32::max);
        if turned {
            // The cut crosses the middle of the full squares under it, where
            // the two may be farther apart than at any sample.
            for square in 0..step {
                let (east, south) = (
                    self.at(column + square + 1, row + square),
                    self.at(column + square, row + square + 1),
                );
                let middle = (east.normal_height.w + south.normal_height.w) * 0.5;
                let at = share(square as f32 + 0.5);
                let instead = drawn(at, at).normal_height.w;
                wrong.lies(instead - middle);
            }
        }
        wrong
    }

    /// One side of a drawn square; `row` counts its samples that look wrong.
    fn side(&self, [column, row]: [usize; 2], step: usize, side: usize) -> Wrong {
        let at = |along: usize| match side {
            WEST => self.at(column, row + along),
            EAST => self.at(column + step, row + along),
            NORTH => self.at(column + along, row),
            _ => self.at(column + along, row + step),
        };
        let (start, end) = (at(0), at(step));
        let mut wrong = Wrong::default();
        for along in 1..step {
            let there = at(along);
            let instead = start.between(end, along as f32 / step as f32, start, 0.0);
            wrong.lies(instead.above(there));
            wrong.row += instead.wrong(there);
        }
        wrong
    }
}

#[cfg(test)]
#[path = "terrain_detail_tests.rs"]
mod tests;
