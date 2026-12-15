//! Rule Tiles: a 4 × 4 block of a Tilemap's sheet whose cells pick their
//! tile from their four neighbours, as Unity's Rule Tile does.
//!
//! The block reads as a picture: a 3 × 3 patch of corners, edges and centre
//! at the top left, a vertical strip in the right column, a horizontal
//! strip along the bottom row and the single tile at the bottom right.
use super::{TileCells, Tilemap};
use serde::{Deserialize, Serialize};

/// A named 4 × 4 block of the sheet. A cell belongs to it when its tile
/// lies in the block; nothing is stored per cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleTile {
    pub name: String,
    /// The block's top-left tile, numbered as in `cells`.
    pub tile: u16,
}

/// Neighbour bits: up (y + 1, as map rows count up), right, down, left.
const UP: u8 = 1;
const RIGHT: u8 = 2;
const DOWN: u8 = 4;
const LEFT: u8 = 8;

/// The block position (row × 4 + column, sheet rows top to bottom) shown
/// for each mask of same-rule neighbours.
const PIECE: [u8; 16] = [15, 11, 12, 8, 3, 7, 0, 4, 14, 10, 13, 9, 2, 6, 1, 5];

impl Tilemap {
    /// How many rule tiles one Tilemap may name.
    pub const MAX_RULE_TILES: usize = 16;
    /// Bytes in a rule tile's name.
    pub const RULE_TILE_NAME: std::ops::RangeInclusive<usize> = 1..=64;
    /// Tiles on each side of a rule tile's block.
    pub const RULE_BLOCK: u32 = 4;

    /// The sheet column and row of the block starting at `tile`, when the
    /// whole block lies on the sheet.
    pub fn rule_block(&self, tile: u16) -> Option<(u32, u32)> {
        let columns = self.columns.clamp(1, Self::MAX_SHEET);
        let rows = self.rows.clamp(1, Self::MAX_SHEET);
        let index = u32::from(tile).checked_sub(1)?;
        let (column, row) = (index % columns, index / columns);
        (column + Self::RULE_BLOCK <= columns && row + Self::RULE_BLOCK <= rows)
            .then_some((column, row))
    }

    /// The rule tile, by position in `rule_tiles`, whose block holds `cell`.
    pub fn rule_tile_of(&self, cell: u16) -> Option<usize> {
        if cell == 0 || self.rule_tiles.is_empty() {
            return None;
        }
        let columns = self.columns.clamp(1, Self::MAX_SHEET);
        let index = u32::from(cell) - 1;
        let (column, row) = (index % columns, index / columns);
        self.rule_tiles.iter().position(|rule| {
            self.rule_block(rule.tile).is_some_and(|(c0, r0)| {
                (c0..c0 + Self::RULE_BLOCK).contains(&column)
                    && (r0..r0 + Self::RULE_BLOCK).contains(&row)
            })
        })
    }

    /// The tile a cell of rule tile `rule` shows for this neighbour mask.
    fn rule_piece(&self, rule: usize, mask: u8) -> u16 {
        let columns = self.columns.clamp(1, Self::MAX_SHEET);
        let Some((c0, r0)) = self.rule_block(self.rule_tiles[rule].tile) else {
            return self.rule_tiles[rule].tile;
        };
        let piece = u32::from(PIECE[usize::from(mask & 15)]);
        let (row, column) = (r0 + piece / 4, c0 + piece % 4);
        (row * columns + column + 1) as u16
    }

    /// The first top-left tile, row by row, whose block lies on the sheet
    /// and overlaps no rule tile's block.
    pub fn free_rule_block(&self) -> Option<u16> {
        let tiles = self.tiles().min(u32::from(u16::MAX));
        (1..=tiles as u16).find(|&tile| {
            self.rule_block(tile).is_some_and(|block| {
                !self.rule_tiles.iter().any(|rule| {
                    self.rule_block(rule.tile)
                        .is_some_and(|other| Self::blocks_overlap(block, other))
                })
            })
        })
    }

    /// Drop the rule tiles whose block no longer lies on the sheet, or
    /// overlaps one kept before it, as after a smaller Columns or Rows.
    pub fn keep_fitting_rule_tiles(&mut self) {
        let mut kept: Vec<(u32, u32)> = Vec::new();
        let blocks: Vec<_> = self
            .rule_tiles
            .iter()
            .map(|rule| self.rule_block(rule.tile))
            .collect();
        let mut blocks = blocks.into_iter();
        self.rule_tiles.retain(|_| {
            let Some(block) = blocks.next().flatten() else {
                return false;
            };
            if kept.iter().any(|&other| Self::blocks_overlap(block, other)) {
                return false;
            }
            kept.push(block);
            true
        });
    }

    fn blocks_overlap(a: (u32, u32), b: (u32, u32)) -> bool {
        a.0.abs_diff(b.0) < Self::RULE_BLOCK && a.1.abs_diff(b.1) < Self::RULE_BLOCK
    }

    pub(super) fn rule_tiles_valid(&self) -> bool {
        if self.rule_tiles.len() > Self::MAX_RULE_TILES {
            return false;
        }
        let mut blocks = Vec::with_capacity(self.rule_tiles.len());
        for (index, rule) in self.rule_tiles.iter().enumerate() {
            if !Self::RULE_TILE_NAME.contains(&rule.name.len())
                || self.rule_tiles[..index].iter().any(|r| r.name == rule.name)
            {
                return false;
            }
            let Some(block) = self.rule_block(rule.tile) else {
                return false;
            };
            if blocks
                .iter()
                .any(|&other| Self::blocks_overlap(block, other))
            {
                return false;
            }
            blocks.push(block);
        }
        true
    }

    /// Like `painted`, with rule tiles. With `rule`, any non-zero tile means
    /// that rule tile and 0 erases; its cells and their neighbours pick their
    /// tiles. Without, cells are written as given and neighbouring rule-tile
    /// cells pick again. An unknown rule name is refused.
    pub fn painted_with_rules(
        &self,
        layer: usize,
        edits: impl IntoIterator<Item = (u32, u32, u16)>,
        rule: Option<&str>,
    ) -> Result<TileCells, String> {
        let rule = match rule {
            None => None,
            Some(name) => Some(
                self.rule_tiles
                    .iter()
                    .position(|r| r.name == name)
                    .ok_or_else(|| format!("This Tilemap has no rule tile named \"{name}\"."))?,
            ),
        };
        if self.rule_tiles.is_empty() {
            return self.painted(layer, edits);
        }
        let placeholder = rule.map(|index| self.rule_tiles[index].tile);
        let edits: Vec<_> = edits
            .into_iter()
            .map(|(x, y, tile)| match placeholder {
                Some(rule_tile) if tile != 0 => (x, y, rule_tile),
                _ => (x, y, tile),
            })
            .collect();
        let painted = self.painted(layer, edits.iter().copied())?;
        let mut cells = painted.as_slice().to_vec();
        let (width, height) = (self.width, self.height);
        let at = |x: u32, y: u32| (y * width + x) as usize;
        let neighbours = |x: u32, y: u32| {
            [
                (x, y + 1, UP),
                (x + 1, y, RIGHT),
                (x, y.wrapping_sub(1), DOWN),
                (x.wrapping_sub(1), y, LEFT),
            ]
            .into_iter()
            .filter(move |&(nx, ny, _)| nx < width && ny < height)
        };
        let mut edited = vec![false; cells.len()];
        for &(x, y, _) in &edits {
            edited[at(x, y)] = true;
        }
        // Painting with a rule tile picks its own cells; a plain paint keeps
        // its cells as given. Either way the neighbours pick again.
        let mut pick = vec![false; cells.len()];
        for &(x, y, _) in &edits {
            pick[at(x, y)] |= rule.is_some();
            for (nx, ny, _) in neighbours(x, y) {
                let index = at(nx, ny);
                pick[index] |= rule.is_some() || !edited[index];
            }
        }
        // Picking never moves a cell out of its block, so the order of
        // picks does not matter.
        for index in (0..cells.len()).filter(|&index| pick[index]) {
            let Some(owner) = self.rule_tile_of(cells[index]) else {
                continue;
            };
            let (x, y) = (index as u32 % width, index as u32 / width);
            let mask = neighbours(x, y)
                .filter(|&(nx, ny, _)| self.rule_tile_of(cells[at(nx, ny)]) == Some(owner))
                .fold(0, |mask, (_, _, bit)| mask | bit);
            cells[index] = self.rule_piece(owner, mask);
        }
        Ok(TileCells::new(cells))
    }
}

#[cfg(test)]
#[path = "tilemap_rules_tests.rs"]
mod tests;
