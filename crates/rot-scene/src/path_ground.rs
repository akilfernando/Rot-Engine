//! The ground a Path Mesh with Follow Ground lies on: the terrains of the
//! scene and nothing else. A terrain is known by its mesh, a grid of heights
//! as `Terrain::to_mesh` writes it, so the editor, Play and a built game,
//! which holds no `.terrain` file, read the same heights without physics.
use std::cmp::Ordering;
use std::sync::Arc;

use glam::{DMat4, DVec3};
use rot_assets::Mesh;

use crate::mesh_memory::MeshMemory;

/// How a mesh's vertices are laid out as a grid of heights: one vertex to a
/// sample, along X then Z, evenly spaced.
#[derive(Debug, PartialEq)]
pub struct HeightGrid {
    columns: usize,
    rows: usize,
    /// X and Z of the first sample, and the distance to the next.
    origin: [f64; 2],
    step: [f64; 2],
    /// Lowest and highest sample.
    heights: [f64; 2],
    /// Grid squares with no triangles, by row; empty when there are none.
    holes: Vec<bool>,
}

/// The height grid a mesh is, if it is one. Each mesh is read once; one that
/// is not a grid is mostly told by its first few vertices.
pub fn height_grid(mesh: &Arc<Mesh>) -> Option<Arc<HeightGrid>> {
    static GRIDS: MeshMemory<Option<Arc<HeightGrid>>> = MeshMemory::new();
    GRIDS.get(mesh, |mesh| HeightGrid::find(mesh).map(Arc::new))
}

impl HeightGrid {
    /// Samples along X and Z.
    pub fn samples(&self) -> [usize; 2] {
        [self.columns, self.rows]
    }

    /// Grid squares with no triangles, row by row; empty when there are none.
    pub fn holes(&self) -> &[bool] {
        &self.holes
    }

    /// How far apart the samples are along X and Z.
    pub fn step(&self) -> [f32; 2] {
        self.step.map(|step| step as f32)
    }

    fn find(mesh: &Mesh) -> Option<Self> {
        let at = |index: usize| mesh.vertices[index].position;
        let count = mesh.vertices.len();
        if count < 4 || mesh.skin_joints.is_some() {
            return None;
        }
        let first = at(0);
        // The first row runs along X until Z changes. A mesh that lies flat in
        // Z turns back somewhere, so it is not read to its end.
        let mut columns = 1;
        while at(columns)[2] == first[2] {
            if at(columns)[0].partial_cmp(&at(columns - 1)[0]) != Some(Ordering::Greater) {
                return None;
            }
            columns += 1;
            if columns == count {
                return None;
            }
        }
        if columns < 2 || !count.is_multiple_of(columns) {
            return None;
        }
        let rows = count / columns;
        if rows < 2 {
            return None;
        }
        // Every row has the first row's X, every column the first's Z.
        let last = at(count - 1);
        let spacing =
            |from: f32, to: f32, cells: usize| (f64::from(to) - f64::from(from)) / cells as f64;
        let step = [
            spacing(first[0], last[0], columns - 1),
            spacing(first[2], last[2], rows - 1),
        ];
        if !step.iter().all(|step| step.is_finite() && *step > 0.0) {
            return None;
        }
        let even = |value: f32, from: f32, index: usize, step: f64| {
            (f64::from(value) - f64::from(from) - index as f64 * step).abs() <= step * 0.01
        };
        let mut heights = [f64::INFINITY, f64::NEG_INFINITY];
        for index in 0..count {
            let [x, y, z] = at(index);
            let (column, row) = (index % columns, index / columns);
            if x != at(column)[0]
                || z != at(row * columns)[2]
                || !even(x, first[0], column, step[0])
                || !even(z, first[2], row, step[1])
                || !y.is_finite()
            {
                return None;
            }
            heights = [heights[0].min(y.into()), heights[1].max(y.into())];
        }
        // Whole squares in order, each cut the same way; the ones left out
        // are holes.
        let (squares, rest) = mesh.indices.as_chunks::<6>();
        if !rest.is_empty() || squares.is_empty() {
            return None;
        }
        let cells = (columns - 1) * (rows - 1);
        let mut holes = vec![true; cells];
        let mut next = 0;
        for square in squares {
            let here = square[0] as usize;
            let (column, row) = (here % columns, here / columns);
            if column + 1 >= columns || row + 1 >= rows {
                return None;
            }
            let cell = row * (columns - 1) + column;
            let (east, south) = (square[0] + 1, square[0] + columns as u32);
            if cell < next || *square != [square[0], south, east, east, south, south + 1] {
                return None;
            }
            holes[cell] = false;
            next = cell + 1;
        }
        if squares.len() == cells {
            holes = Vec::new();
        }
        Some(Self {
            columns,
            rows,
            origin: [first[0].into(), first[2].into()],
            step,
            heights,
            holes,
        })
    }

    fn is_hole(&self, column: usize, row: usize) -> bool {
        !self.holes.is_empty() && self.holes[row * (self.columns - 1) + column]
    }
}

/// A terrain where it stands in the world.
pub(crate) struct Ground<'a> {
    mesh: &'a Mesh,
    grid: &'a HeightGrid,
    inverse: DMat4,
}

/// How far past a square's edge, in squares, still counts as on it, so a
/// line down an edge meets one of its two squares.
const EDGE: f64 = 1e-6;

impl<'a> Ground<'a> {
    /// `None` when the terrain is scaled flat and has no inverse.
    pub(crate) fn new(mesh: &'a Mesh, grid: &'a HeightGrid, world: DMat4) -> Option<Self> {
        let inverse = world.inverse();
        inverse.is_finite().then_some(Self {
            mesh,
            grid,
            inverse,
        })
    }

    /// The world height of the terrain at a world X and Z: where the
    /// vertical line there meets it, the highest place when it does so more
    /// than once. `None` beside the terrain and over a hole. Works for a
    /// terrain that is moved, turned, tilted or scaled.
    pub(crate) fn height(&self, x: f64, z: f64) -> Option<f64> {
        let grid = self.grid;
        // The line in the terrain's own space, by world height.
        let from = self.inverse.transform_point3(DVec3::new(x, 0.0, z));
        let up = self.inverse.transform_vector3(DVec3::Y);
        if up.y.abs() <= 1e-9 * up.length() {
            return None;
        }
        // The part of it between the lowest and highest sample.
        let at_height = |height: f64| from + up * ((height - from.y) / up.y);
        let square = |point: DVec3| {
            [
                (point.x - grid.origin[0]) / grid.step[0],
                (point.z - grid.origin[1]) / grid.step[1],
            ]
        };
        let (a, b) = (
            square(at_height(grid.heights[0])),
            square(at_height(grid.heights[1])),
        );
        let columns = cells(a[0].min(b[0]), a[0].max(b[0]), grid.columns - 1)?;
        let rows = cells(a[1].min(b[1]), a[1].max(b[1]), grid.rows - 1)?;
        let mut highest: Option<f64> = None;
        for row in rows {
            // Where the line runs while it is over this row.
            let along = if (b[1] - a[1]).abs() > EDGE {
                let share = |edge: f64| ((edge - a[1]) / (b[1] - a[1])).clamp(0.0, 1.0);
                let (s, t) = (share(row as f64 - EDGE), share(row as f64 + 1.0 + EDGE));
                let (u, v) = (a[0] + (b[0] - a[0]) * s, a[0] + (b[0] - a[0]) * t);
                match cells(u.min(v), u.max(v), grid.columns - 1) {
                    Some(along) => along,
                    None => continue,
                }
            } else {
                columns.clone()
            };
            for column in along {
                if grid.is_hole(column, row) {
                    continue;
                }
                let corner = |east: usize, south: usize| {
                    let index = (row + south) * grid.columns + column + east;
                    DVec3::from_array(self.mesh.vertices[index].position.map(f64::from))
                };
                let (here, east) = (corner(0, 0), corner(1, 0));
                let (south, across) = (corner(0, 1), corner(1, 1));
                for triangle in [[here, south, east], [east, south, across]] {
                    if let Some(height) = meets(from, up, triangle) {
                        highest = Some(highest.map_or(height, |most| most.max(height)));
                    }
                }
            }
        }
        highest
    }
}

/// The squares from `least` to `most` along one side of a grid.
fn cells(least: f64, most: f64, count: usize) -> Option<std::ops::RangeInclusive<usize>> {
    let (least, most) = (least - EDGE, most + EDGE);
    if !(most >= 0.0 && least <= count as f64) {
        return None;
    }
    let first = least.max(0.0).floor() as usize;
    let last = (most.floor() as usize).min(count - 1);
    Some(first.min(last)..=last)
}

/// How far along `up` from `from` the line meets a triangle, either side.
fn meets(from: DVec3, up: DVec3, [a, b, c]: [DVec3; 3]) -> Option<f64> {
    let (ab, ac) = (b - a, c - a);
    let across = up.cross(ac);
    let scale = ab.dot(across);
    if scale.abs() <= 1e-12 * up.length() * ab.length() * ac.length() {
        return None;
    }
    let to = from - a;
    let u = to.dot(across) / scale;
    let turned = to.cross(ab);
    let v = up.dot(turned) / scale;
    (u >= -EDGE && v >= -EDGE && u + v <= 1.0 + EDGE).then(|| ac.dot(turned) / scale)
}

/// The highest ground at a world X and Z.
pub(crate) fn highest(grounds: &[Ground], x: f64, z: f64) -> Option<f64> {
    grounds
        .iter()
        .filter_map(|ground| ground.height(x, z))
        .reduce(f64::max)
}
