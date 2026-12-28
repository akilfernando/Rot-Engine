//! Animated tiles: a sheet tile that, wherever it is painted, shows a list
//! of other sheet tiles in turn, as Unity's Animated Tile does.
//!
//! Cells keep the tile that stands for the animation, so collision, One Way
//! Tiles, Rule Tiles, scripts and the saved scene never see a frame. Which
//! frame shows is a function of game time alone: every cell of one animated
//! tile, in every map and every game, shows the same frame at the same time.
use super::Tilemap;
use serde::{Deserialize, Serialize};

/// A tile that plays frames from the sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatedTile {
    /// The tile painted in cells, numbered as in `cells`.
    pub tile: u16,
    /// The sheet tiles shown in turn, numbered as in `cells`. The first is
    /// shown while editing.
    pub frames: Vec<u16>,
    /// Frames a second of game time.
    pub fps: f32,
}

impl AnimatedTile {
    /// Frames a second a new animated tile plays.
    pub const DEFAULT_FPS: f32 = 4.0;

    /// The position in `frames` shown `time` seconds into the game: whole
    /// frames since time 0, wrapping. Always inside the list. A hair of
    /// slack keeps a frame time summed from ticks on its frame, as sprite
    /// clips do.
    pub fn frame_at(&self, time: f64) -> usize {
        let count = self.frames.len().max(1) as f64;
        let steps = (time * f64::from(self.fps) + 1e-6).floor();
        if !steps.is_finite() {
            return 0;
        }
        steps.rem_euclid(count) as usize
    }
}

impl Tilemap {
    /// How many animated tiles one Tilemap may list.
    pub const MAX_ANIMATED_TILES: usize = 32;
    /// How many frames one animated tile may play.
    pub const MAX_TILE_FRAMES: usize = 64;
    /// Frames a second, as a sprite's Animation.
    pub const TILE_FPS: std::ops::RangeInclusive<f32> = 0.1..=240.0;

    /// The animated tile, by position in `animated_tiles`, that `cell`
    /// stands for.
    pub fn animated_tile_of(&self, cell: u16) -> Option<usize> {
        if cell == 0 {
            return None;
        }
        self.animated_tiles
            .iter()
            .position(|item| item.tile == cell)
    }

    pub(super) fn animated_tiles_valid(&self) -> bool {
        if self.animated_tiles.len() > Self::MAX_ANIMATED_TILES {
            return false;
        }
        let tiles = self.tiles();
        let on_sheet = |tile: u16| tile != 0 && u32::from(tile) <= tiles;
        self.animated_tiles.iter().enumerate().all(|(index, item)| {
            on_sheet(item.tile)
                && !self.animated_tiles[..index]
                    .iter()
                    .any(|other| other.tile == item.tile)
                && (1..=Self::MAX_TILE_FRAMES).contains(&item.frames.len())
                && item.frames.iter().all(|&frame| on_sheet(frame))
                && Self::TILE_FPS.contains(&item.fps)
        })
    }

    /// The sheet column and row of a tile, numbered as in `cells`.
    fn sheet_cell(&self, tile: u16) -> (u32, u32) {
        let columns = self.columns.clamp(1, Self::MAX_SHEET);
        let rows = self.rows.clamp(1, Self::MAX_SHEET);
        let index = (u32::from(tile).max(1) - 1).min(columns * rows - 1);
        (index % columns, index / columns)
    }

    /// The texture transform (tiling, then offset) that moves a cell drawn
    /// with animated tile `index`'s first frame onto frame `frame`. Only an
    /// offset, so the first frame's inset carries over to every frame.
    pub fn animated_uv(&self, index: usize, frame: usize) -> [f32; 4] {
        let Some(item) = self.animated_tiles.get(index) else {
            return [1.0, 1.0, 0.0, 0.0];
        };
        let first = item.frames.first().copied().unwrap_or(item.tile);
        let shown = item.frames.get(frame).copied().unwrap_or(first);
        let (c0, r0) = self.sheet_cell(first);
        let (c1, r1) = self.sheet_cell(shown);
        let columns = self.columns.clamp(1, Self::MAX_SHEET) as f32;
        let rows = self.rows.clamp(1, Self::MAX_SHEET) as f32;
        // Sampled v runs down the sheet, as rows do.
        [
            1.0,
            1.0,
            (c1 as f32 - c0 as f32) / columns,
            (r1 as f32 - r0 as f32) / rows,
        ]
    }

    /// Drop frames past a smaller sheet, and the animated tiles whose own
    /// tile left it or that keep no frame.
    pub fn keep_fitting_animated_tiles(&mut self) {
        let tiles = self.tiles();
        let on_sheet = |tile: &u16| *tile != 0 && u32::from(*tile) <= tiles;
        for item in &mut self.animated_tiles {
            item.frames.retain(on_sheet);
        }
        self.animated_tiles
            .retain(|item| on_sheet(&item.tile) && !item.frames.is_empty());
    }
}

#[cfg(test)]
#[path = "tilemap_animated_tests.rs"]
mod tests;
