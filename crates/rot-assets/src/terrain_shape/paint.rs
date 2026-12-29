//! Ground layers chosen by how steep and how high the ground is.
use super::{check, slope_of, smooth, Ground, Terrain};
use crate::{AssetError, TerrainBrushMode, TERRAIN_EXTENT};

/// Degrees over which one layer blends into the steep one.
const ANGLE_BLEND: f64 = 8.0;
/// The share of the terrain's height over which one blends into the high one.
const HEIGHT_BLEND: f64 = 0.1;

/// Which layer goes where: 0 is the material's Base Color, 1 to 3 its
/// terrain layers. Steep ground takes its layer over high ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainPaintRules {
    /// Everywhere else.
    pub ground: u8,
    pub steep: u8,
    /// Degrees from level, in the middle of the blend.
    pub steep_from: f32,
    pub high: u8,
    /// Units up from the terrain's lowest ground, in the middle of the blend.
    pub high_from: f32,
}

impl TerrainPaintRules {
    pub(super) fn validate(&self) -> Result<(), AssetError> {
        check(
            [self.ground, self.steep, self.high]
                .into_iter()
                .all(|layer| layer < TerrainBrushMode::LAYERS)
                && (5.0..=80.0).contains(&self.steep_from)
                && (0.0..=*TERRAIN_EXTENT.end()).contains(&self.high_from),
            "terrain paint rules need layers of 0 to 3, a steep angle of 5 to 80 and a height in 0..=10000",
        )
    }

    /// The whole terrain's paint; `None` where all of it is the base.
    pub(super) fn weights(&self, terrain: &Terrain) -> Option<Vec<[u8; 3]>> {
        let ground = Ground::of(terrain);
        let steep = f64::from(self.steep_from);
        let gentle = slope_of(steep - ANGLE_BLEND / 2.0);
        let cliff = slope_of(steep + ANGLE_BLEND / 2.0);
        let blend = ground.top * HEIGHT_BLEND;
        let low = f64::from(self.high_from) - blend / 2.0;
        let (columns, rows) = (ground.columns, ground.rows);
        let at = |column: usize, row: usize| ground.heights[row * columns + column];
        let mut weights = Vec::with_capacity(columns * rows);
        for row in 0..rows {
            for column in 0..columns {
                // Central differences, one-sided at the edges.
                let (west, east) = (column.saturating_sub(1), (column + 1).min(columns - 1));
                let (north, south) = (row.saturating_sub(1), (row + 1).min(rows - 1));
                let x = (at(east, row) - at(west, row)) / ((east - west) as f64 * ground.step[0]);
                let z = (at(column, south) - at(column, north))
                    / ((south - north) as f64 * ground.step[1]);
                let slope = (x * x + z * z).sqrt();
                let steep = smooth((slope - gentle) / (cliff - gentle));
                let high = smooth((at(column, row) - low) / blend) * (1.0 - steep);
                // The rest goes to the ground's layer, so the shares always
                // make up the whole.
                let mut shares = [0u16; TerrainBrushMode::LAYERS as usize];
                let steep = (steep * 255.0).round() as u16;
                let high = ((high * 255.0).round() as u16).min(255 - steep);
                shares[usize::from(self.steep)] += steep;
                shares[usize::from(self.high)] += high;
                shares[usize::from(self.ground)] += 255 - steep - high;
                weights.push([shares[1] as u8, shares[2] as u8, shares[3] as u8]);
            }
        }
        weights
            .iter()
            .any(|share| *share != [0; 3])
            .then_some(weights)
    }
}
