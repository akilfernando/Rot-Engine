//! Points spread over the walkable ground about a place, for `host.nav.sample`
//! and Find Spot.
//!
//! The points sit on a square lattice cut to a circle, nearest the centre
//! first, so the same place always gives the same points in the same order.
//! Whether an agent can reach one is read from the numbers the baked ground
//! gives its connected stretches: nothing is searched.
use std::collections::HashSet;

use super::query::Skipped;
use super::{NavAgent, NavGrid, NavQueries};

/// The most points one call can ask for.
pub(crate) const MAX_SAMPLES: usize = 256;
/// The fewest, a point at the centre and one on each side.
pub(crate) const MIN_SAMPLES: usize = 5;
/// The farthest from the centre a point can be.
pub(crate) const MAX_SAMPLE_RADIUS: f64 = 100.0;
/// Finding where an agent stands scans at most 21 by 21 cells.
pub(crate) const STAND_COST: usize = 441;

/// Offsets from the centre as whole lattice steps, nearest first and, at the
/// same distance, by z and then x; with the square of the farthest one's
/// distance. At most `count` offsets: only whole rings are used.
pub(crate) fn lattice(count: usize) -> (Vec<(i32, i32)>, i32) {
    let count = count.clamp(MIN_SAMPLES, MAX_SAMPLES);
    // A circle through 256 lattice points is under 10 steps across its radius.
    const REACH: i32 = 10;
    let mut offsets: Vec<(i32, i32, i32)> = (-REACH..=REACH)
        .flat_map(|z| (-REACH..=REACH).map(move |x| (x * x + z * z, z, x)))
        .filter(|&(square, _, _)| square <= REACH * REACH)
        .collect();
    offsets.sort_unstable();
    // A ring that does not fit whole is left out.
    if let Some(&(next, _, _)) = offsets.get(count) {
        offsets.truncate(offsets.partition_point(|&(square, _, _)| square < next));
    }
    let farthest = offsets.last().map_or(1, |&(square, _, _)| square.max(1));
    (
        offsets.into_iter().map(|(_, z, x)| (x, z)).collect(),
        farthest,
    )
}

/// The points of one call and the ground height the agent stands at.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sample {
    pub(crate) ground: f64,
    pub(crate) points: Vec<[f64; 3]>,
}

impl NavGrid {
    /// The ground at each lattice point within `radius` of `center` that an
    /// agent standing at `center` can walk to.
    /// Where a point has ground at more than one height, the one nearest the
    /// agent's own. `None` when no ground is within 2 units of the agent.
    fn sample(&self, center: [f64; 3], radius: f64, count: usize) -> Option<Sample> {
        let stand = self.standing_node(center)?;
        let height = self.node_height(stand)?;
        let region = self.regions[stand];
        let linked: Option<HashSet<u32>> = self.links.as_ref().map(|links| links.reachable(region));
        let reached = |node: usize| {
            let at = self.regions[node];
            linked
                .as_ref()
                .map_or(at == region, |linked| linked.contains(&at))
        };
        let (offsets, farthest) = lattice(count);
        let step = radius / f64::from(farthest).sqrt();
        let points = offsets
            .into_iter()
            .filter_map(|(x, z)| {
                let (x, z) = (
                    center[0] + f64::from(x) * step,
                    center[2] + f64::from(z) * step,
                );
                let cell = self.index(self.cell_of(x, z)?);
                let node = self.nearest_span(cell, height, reached)?;
                Some([x, self.node_height(node)?, z])
            })
            .collect();
        Some(Sample {
            ground: height,
            points,
        })
    }
}

impl NavQueries {
    /// Points an agent of this size standing at `center` can walk to, in
    /// lattice order. `extra` is work the caller does with each point, in
    /// cells; all of it is taken from the tick's budget first, so a call the
    /// budget cannot cover does nothing.
    pub(crate) fn sample(
        &self,
        center: [f64; 3],
        radius: f64,
        count: usize,
        extra: usize,
        agent: &NavAgent,
    ) -> Result<Sample, Skipped> {
        self.left()?;
        let Some(grid) = self.grid(agent)? else {
            return Ok(Sample::default());
        };
        let cost = STAND_COST + count.clamp(MIN_SAMPLES, MAX_SAMPLES) * (1 + extra);
        if self.left()? < cost {
            return Err(Skipped::Budget);
        }
        self.charge(cost);
        Ok(grid.sample(center, radius, count).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lattice_is_whole_rings_nearest_first_and_never_more_than_asked() {
        assert_eq!(
            lattice(5),
            (vec![(0, 0), (0, -1), (-1, 0), (1, 0), (0, 1)], 1)
        );
        assert_eq!(lattice(8).0.len(), 5, "the next ring does not fit whole");
        assert_eq!(lattice(9).0.len(), 9);
        assert_eq!(lattice(64).0.len(), 61);
        for count in MIN_SAMPLES..=MAX_SAMPLES {
            let (offsets, farthest) = lattice(count);
            assert!(offsets.len() <= count && offsets[0] == (0, 0));
            let squares: Vec<_> = offsets.iter().map(|&(x, z)| x * x + z * z).collect();
            assert!(squares.windows(2).all(|pair| pair[0] <= pair[1]));
            assert_eq!(squares.last(), Some(&farthest));
            // Symmetric, so no direction is favoured.
            assert!(offsets
                .iter()
                .all(|&(x, z)| offsets.contains(&(-x, -z)) && offsets.contains(&(z, x))));
        }
    }
}
