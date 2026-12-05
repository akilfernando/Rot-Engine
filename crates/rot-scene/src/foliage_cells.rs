//! Cells that group a Foliage group's placements for distance culling.
//!
//! A group's placements are bucketed once, the first time the group is drawn
//! with a Draw Distance, into a grid over their local X and Z. Each frame the
//! renderer tests cells, not plants, against the distance and the view.
//! Inside each cell the plants are ordered by a fixed threshold taken from
//! their own position, so thinning draws a prefix of the cell.

use crate::foliage::Placement;

/// The average number of plants a cell aims to hold.
pub const PLANTS_PER_CELL: usize = 64;
/// The most cells one group is split into.
pub const MAX_CELLS: usize = 4096;

/// One cell: the box of its plants' base positions in the group's local
/// space, the largest plant scale in it, and its plants in `order`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    pub max_scale: f32,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoliageCells {
    pub cells: Vec<Cell>,
    /// Placement indices, cell by cell, each cell's by rising threshold.
    pub order: Vec<u32>,
    /// The threshold of each entry in `order`.
    pub thresholds: Vec<f32>,
}

/// A plant's fixed threshold in `[0, 1)`, from the bits of its local X and
/// Z only. Adding or removing other plants never changes it.
pub fn threshold(placement: Placement) -> f32 {
    let [x, _, z] = placement.position();
    let hash = mix(mix(x.to_bits() ^ 0x9e37_79b9).wrapping_add(z.to_bits()));
    (hash >> 8) as f32 / (1u32 << 24) as f32
}

/// A plant's sway phase in radians, from the same bits as its threshold but
/// mixed differently, so the two are not correlated.
pub fn phase(placement: Placement) -> f32 {
    let [x, _, z] = placement.position();
    let hash = mix(mix(z.to_bits() ^ 0x85eb_ca6b).wrapping_add(x.to_bits()));
    (hash >> 8) as f32 / (1u32 << 24) as f32 * std::f32::consts::TAU
}

/// A 32-bit integer hash (the "lowbias32" finaliser).
fn mix(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

impl FoliageCells {
    /// The side of a square cell in local units for `count` plants spread
    /// over `width` by `depth`: about [`PLANTS_PER_CELL`] plants a cell, at
    /// most [`MAX_CELLS`] cells.
    pub fn cell_side(count: usize, width: f32, depth: f32) -> f32 {
        let target = count.div_ceil(PLANTS_PER_CELL).clamp(1, MAX_CELLS) as f32;
        (width * depth / target)
            .sqrt()
            .max(width.max(depth) / target)
            .max(1e-3)
    }

    pub fn build(placements: &[Placement]) -> Self {
        if placements.is_empty() {
            return Self::default();
        }
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for placement in placements {
            for (axis, value) in placement.position().into_iter().enumerate() {
                lo[axis] = lo[axis].min(value);
                hi[axis] = hi[axis].max(value);
            }
        }
        let (width, depth) = (hi[0] - lo[0], hi[2] - lo[2]);
        let side = Self::cell_side(placements.len(), width, depth);
        let columns = ((width / side) as u32).saturating_add(1);
        let rows = ((depth / side) as u32).saturating_add(1);
        let key = |placement: &Placement| {
            let [x, _, z] = placement.position();
            let column = (((x - lo[0]) / side) as u32).min(columns - 1);
            let row = (((z - lo[2]) / side) as u32).min(rows - 1);
            u64::from(row) * u64::from(columns) + u64::from(column)
        };
        let mut entries: Vec<(u64, f32, u32)> = placements
            .iter()
            .enumerate()
            .map(|(index, placement)| (key(placement), threshold(*placement), index as u32))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut cells = Vec::new();
        let mut start = 0;
        while start < entries.len() {
            let cell = entries[start].0;
            let mut end = start;
            let mut cell_lo = [f32::INFINITY; 3];
            let mut cell_hi = [f32::NEG_INFINITY; 3];
            let mut max_scale = 0f32;
            while end < entries.len() && entries[end].0 == cell {
                let placement = placements[entries[end].2 as usize];
                for (axis, value) in placement.position().into_iter().enumerate() {
                    cell_lo[axis] = cell_lo[axis].min(value);
                    cell_hi[axis] = cell_hi[axis].max(value);
                }
                max_scale = max_scale.max(<[f32; 5]>::from(placement)[4]);
                end += 1;
            }
            cells.push(Cell {
                lo: cell_lo,
                hi: cell_hi,
                max_scale,
                start: start as u32,
                end: end as u32,
            });
            start = end;
        }
        Self {
            cells,
            order: entries.iter().map(|entry| entry.2).collect(),
            thresholds: entries.iter().map(|entry| entry.1).collect(),
        }
    }

    /// How many plants of `cell` have a threshold below `keep`: the prefix
    /// drawn when the fraction `keep` of the cell is kept.
    pub fn kept(&self, cell: &Cell, keep: f32) -> usize {
        let range = cell.start as usize..cell.end as usize;
        self.thresholds[range].partition_point(|threshold| *threshold < keep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(count: usize, spacing: f32) -> Vec<Placement> {
        (0..count)
            .map(|i| {
                let x = (i % 100) as f32 * spacing;
                let z = (i / 100) as f32 * spacing;
                Placement::new([x, 0.0, z], 0.0, 1.0).unwrap()
            })
            .collect()
    }

    #[test]
    fn cells_cover_every_plant_once_and_bound_their_positions() {
        let placements = grid(10_000, 0.5);
        let cells = FoliageCells::build(&placements);
        assert!(cells.cells.len() <= MAX_CELLS);
        assert!(
            cells.cells.len() >= 10_000 / PLANTS_PER_CELL / 2,
            "{} cells",
            cells.cells.len()
        );
        let mut seen = vec![false; placements.len()];
        for cell in &cells.cells {
            let thresholds = &cells.thresholds[cell.start as usize..cell.end as usize];
            assert!(thresholds.windows(2).all(|pair| pair[0] <= pair[1]));
            for &index in &cells.order[cell.start as usize..cell.end as usize] {
                assert!(!std::mem::replace(&mut seen[index as usize], true));
                let [x, y, z] = placements[index as usize].position();
                for (axis, value) in [x, y, z].into_iter().enumerate() {
                    assert!(cell.lo[axis] <= value && value <= cell.hi[axis]);
                }
            }
        }
        assert!(seen.into_iter().all(|seen| seen));
        // One plant, a line of plants and plants on one spot all bucket.
        assert_eq!(FoliageCells::build(&placements[..1]).cells.len(), 1);
        let line: Vec<_> = (0..1000)
            .map(|i| Placement::new([i as f32, 0.0, 0.0], 0.0, 1.0).unwrap())
            .collect();
        assert!(FoliageCells::build(&line).cells.len() > 1);
        let spot = vec![Placement::new([2.0, 0.0, 2.0], 0.0, 1.0).unwrap(); 500];
        assert_eq!(FoliageCells::build(&spot).cells.len(), 1);
    }

    #[test]
    fn thresholds_come_from_each_plants_own_position() {
        let placements = grid(2_000, 0.37);
        let before: Vec<_> = placements.iter().map(|p| threshold(*p)).collect();
        // Erase every third plant and add others elsewhere: the rest keep
        // their thresholds.
        let mut repainted: Vec<_> = placements
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 3 != 0)
            .map(|(_, p)| *p)
            .collect();
        repainted.extend(grid(300, 0.91));
        for placement in &repainted[..1300] {
            let index = placements.iter().position(|p| p == placement).unwrap();
            assert_eq!(threshold(*placement), before[index]);
        }
        // Spread evenly enough over [0, 1) to thin a field fairly.
        let below_half = before.iter().filter(|t| **t < 0.5).count();
        assert!((900..1100).contains(&below_half), "{below_half}");
        assert!(before.iter().all(|t| (0.0..1.0).contains(t)));
    }
}
