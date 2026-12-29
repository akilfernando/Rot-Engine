//! Holes in a terrain: whole grid squares left out of its mesh, so drawing,
//! shadows, the Mesh collider, navigation and picking all see the opening.
//! The heights and paint under a hole stay in the file, and the mesh keeps
//! every vertex, so the ground beside a hole keeps its normals and a filled
//! hole gives back the mesh it had.
use super::{Terrain, TerrainBrush};
use crate::{error, AssetError};

impl Terrain {
    /// Grid squares along X and Z: one fewer than the samples.
    fn squares(&self) -> [usize; 2] {
        [self.columns - 1, self.rows - 1]
    }

    /// Whether a grid square is cut out.
    pub fn is_hole(&self, column: usize, row: usize) -> bool {
        self.holes.as_ref().is_some_and(|holes| {
            column + 1 < self.columns
                && holes
                    .get(row * (self.columns - 1) + column)
                    .copied()
                    .unwrap_or(false)
        })
    }

    /// Height of the ground drawn at a point in the terrain's own X and Z:
    /// `None` off the terrain and over a hole.
    pub fn ground_at_point(&self, x: f32, z: f32) -> Option<f32> {
        let (column, row, _, _) = self.cell_at_point(x, z)?;
        if self.is_hole(column, row) {
            return None;
        }
        self.mesh_height_at_point(x, z)
    }

    pub(super) fn validate_holes(&self) -> Result<(), AssetError> {
        let Some(holes) = &self.holes else {
            return Ok(());
        };
        let [columns, rows] = self.squares();
        if holes.len() != columns * rows {
            return Err(error(format!(
                "terrain holes cover {} squares; the grid has {}",
                holes.len(),
                columns * rows
            )));
        }
        if !holes.contains(&true) {
            return Err(error("a terrain without a hole must hold no hole mask"));
        }
        if !holes.contains(&false) {
            return Err(no_ground());
        }
        Ok(())
    }

    /// Cut or fill the grid squares whose middle lies inside the brush, and
    /// always the one under its centre. Returns whether any square changed;
    /// a stamp that would leave no ground is refused and changes nothing.
    pub(super) fn cut(&mut self, brush: &TerrainBrush, fill: bool) -> Result<bool, AssetError> {
        let step = self.step();
        let [columns, rows] = self.squares();
        let under = self
            .cell_at_point(brush.center[0], brush.center[1])
            .map(|(column, row, _, _)| (column, row));
        let mut holes = self
            .holes
            .clone()
            .unwrap_or_else(|| vec![false; columns * rows]);
        let mut changed = false;
        for row in 0..rows {
            let z = (row as f32 + 0.5) * step[1] - self.size[1] / 2.0 - brush.center[1];
            for column in 0..columns {
                let x = (column as f32 + 0.5) * step[0] - self.size[0] / 2.0 - brush.center[0];
                if x.hypot(z) < brush.radius || under == Some((column, row)) {
                    let hole = &mut holes[row * columns + column];
                    changed |= *hole == fill;
                    *hole = !fill;
                }
            }
        }
        if !changed {
            return Ok(false);
        }
        if !holes.contains(&false) {
            return Err(no_ground());
        }
        // Ground that is whole again keeps no mask, so the file reads as it
        // did before the first cut.
        self.holes = holes.contains(&true).then_some(holes);
        Ok(true)
    }
}

fn no_ground() -> AssetError {
    error("A terrain must keep at least one square of ground.")
}

/// One bit for each square, the first in the lowest bit of the first byte.
pub(super) fn pack(holes: &[bool]) -> Vec<u8> {
    holes
        .chunks(8)
        .map(|chunk| {
            chunk
                .iter()
                .enumerate()
                .fold(0, |byte, (bit, &hole)| byte | (u8::from(hole) << bit))
        })
        .collect()
}

pub(super) fn unpack(bytes: &[u8], squares: usize) -> Result<Vec<bool>, AssetError> {
    let mut holes: Vec<bool> = bytes
        .iter()
        .flat_map(|byte| (0..8).map(move |bit| (byte >> bit) & 1 == 1))
        .collect();
    if bytes.len() != squares.div_ceil(8) || holes[squares..].contains(&true) {
        return Err(error(format!(
            "terrain holes must be one bit for each of {squares} squares"
        )));
    }
    holes.truncate(squares);
    Ok(holes)
}

#[cfg(test)]
#[path = "terrain_holes_tests.rs"]
mod tests;
