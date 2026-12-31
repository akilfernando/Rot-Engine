//! Terrains side by side: ground that carries on from another terrain's
//! edge, and edges changed to meet the terrains beside them.
use super::{resample::share, Terrain};
use crate::{error, AssetError};

/// How many samples in from an edge a change to it has faded away.
const FADE: usize = 32;

/// An edge of a terrain, by the direction it faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainSide {
    /// Toward -X.
    West,
    /// Toward +X.
    East,
    /// Toward -Z, where the first row is.
    North,
    /// Toward +Z.
    South,
}

impl TerrainSide {
    pub const ALL: [Self; 4] = [Self::West, Self::East, Self::North, Self::South];

    pub fn opposite(self) -> Self {
        match self {
            Self::West => Self::East,
            Self::East => Self::West,
            Self::North => Self::South,
            Self::South => Self::North,
        }
    }

    /// Whether the edge runs along Z.
    fn along_z(self) -> bool {
        matches!(self, Self::West | Self::East)
    }
}

/// The terrain that stands beside one edge of another.
#[derive(Clone, Copy, Debug)]
pub struct TerrainNeighbor<'a> {
    pub side: TerrainSide,
    pub terrain: &'a Terrain,
    /// How much higher the neighbor's lowest height stands.
    pub rise: f32,
}

impl Terrain {
    /// Samples along an edge, and samples from it to the opposite one.
    fn edge(&self, side: TerrainSide) -> (usize, usize) {
        if side.along_z() {
            (self.rows, self.columns)
        } else {
            (self.columns, self.rows)
        }
    }

    /// The sample `along` an edge and `depth` samples in from it.
    fn sample(&self, side: TerrainSide, along: usize, depth: usize) -> usize {
        let (column, row) = match side {
            TerrainSide::West => (depth, along),
            TerrainSide::East => (self.columns - 1 - depth, along),
            TerrainSide::North => (along, depth),
            TerrainSide::South => (along, self.rows - 1 - depth),
        };
        row * self.columns + column
    }

    /// A terrain with these settings to stand beside `side`. It has the
    /// shared edge, goes on with its slope until that levels out, and carries
    /// the edge's paint.
    pub fn neighbor(&self, side: TerrainSide) -> Result<Self, AssetError> {
        self.validate()?;
        let (length, depths) = self.edge(side);
        let mut made = Self {
            heights: vec![0; self.heights.len()],
            weights: self.weights.clone(),
            holes: None,
            ..*self
        };
        for along in 0..length {
            let from = self.sample(side, along, 0);
            let edge = f64::from(self.heights[from]);
            let slope = edge - f64::from(self.heights[self.sample(side, along, 1)]);
            for depth in 0..depths {
                // The first step has the whole slope, so the light agrees.
                let run = depth.min(FADE) as f64;
                let run = run - run * (run - 1.0) / (2 * FADE) as f64;
                let to = made.sample(side.opposite(), along, depth);
                made.heights[to] = stored(edge + slope * run);
                if let (Some(to_all), Some(from_all)) = (&mut made.weights, &self.weights) {
                    to_all[to] = from_all[from];
                }
            }
        }
        Ok(made)
    }

    /// This terrain with its edges changed to meet its neighbors: the same
    /// heights and paint along each shared edge, and the neighbor's slope in
    /// from it, so the light agrees too. The change fades into the ground.
    /// `None` when every edge meets already.
    pub fn matched(&self, neighbors: &[TerrainNeighbor]) -> Result<Option<Self>, AssetError> {
        self.validate()?;
        let mut edges = Vec::with_capacity(neighbors.len());
        for (index, neighbor) in neighbors.iter().enumerate() {
            if neighbors[..index]
                .iter()
                .any(|one| one.side == neighbor.side)
            {
                return Err(error("Two terrains stand on the same side of this one."));
            }
            edges.push(self.edge_of(neighbor)?);
        }
        // The edges along Z come first, and take each corner they share from
        // the edge along X: only this terrain is changed, so both neighbors
        // must want the same height there.
        edges.sort_by_key(|edge| !edge.side.along_z());
        let turned = edges.partition_point(|edge| edge.side.along_z());
        let (first, second) = edges.split_at_mut(turned);
        for one in first {
            for other in &*second {
                let along = |last: bool, length: usize| if last { length - 1 } else { 0 };
                let to = along(other.side == TerrainSide::South, self.rows);
                let from = along(one.side == TerrainSide::East, self.columns);
                if one.heights[to].abs_diff(other.heights[from]) > 2 {
                    return Err(error(
                        "Two neighbors do not meet at a corner. Match those two first.",
                    ));
                }
                one.heights[to] = other.heights[from];
                one.weights[to] = other.weights[from];
            }
        }
        let mut made = self.clone();
        for edge in &edges {
            let [before, after] = if edge.side.along_z() {
                [TerrainSide::North, TerrainSide::South]
            } else {
                [TerrainSide::West, TerrainSide::East]
            }
            .map(|side| edges.iter().any(|edge| edge.side == side));
            made.meet(edge, before, after);
        }
        Ok((made != *self).then_some(made))
    }

    /// What `neighbor` asks of this terrain's edge.
    fn edge_of(&self, neighbor: &TerrainNeighbor) -> Result<Edge, AssetError> {
        let TerrainNeighbor {
            side,
            terrain: other,
            rise,
        } = *neighbor;
        other.validate()?;
        let (length, depths) = self.edge(side);
        if depths < 5 {
            return Err(error("Match Edges needs at least 5 samples a side."));
        }
        let (ours, theirs) = (self.step(), other.step());
        let same = |axis: usize| (ours[axis] - theirs[axis]).abs() <= ours[axis] * 1e-4;
        if !same(0) || !same(1) {
            return Err(error(
                "The neighbor's samples have another spacing. Change it in its settings.",
            ));
        }
        let facing = side.opposite();
        if other.edge(facing).0 != length {
            return Err(error("The neighbor's edge has another length."));
        }
        let scale = f64::from(other.height) / f64::from(self.height);
        let rise = f64::from(rise) / f64::from(self.height) * f64::from(u16::MAX);
        let mut edge = Edge {
            side,
            heights: Vec::with_capacity(length),
            slopes: Vec::with_capacity(length),
            weights: Vec::with_capacity(length),
        };
        for along in 0..length {
            let at = other.sample(facing, along, 0);
            let height = f64::from(other.heights[at]) * scale;
            let inside = f64::from(other.heights[other.sample(facing, along, 1)]) * scale;
            let level = (height + rise).round();
            if !(0.0..=f64::from(u16::MAX)).contains(&level) {
                return Err(error(
                    "The neighbor's edge is above or below what this terrain can hold.",
                ));
            }
            edge.heights.push(level as u16);
            edge.slopes.push(height - inside);
            edge.weights
                .push((other.weights.as_ref()).map_or([0; 3], |weights| weights[at]));
        }
        Ok(edge)
    }

    /// Bring one edge to what its neighbor asks. `before` and `after` say
    /// whether the edges it ends at have neighbors too.
    fn meet(&mut self, edge: &Edge, before: bool, after: bool) {
        let side = edge.side;
        let (length, depths) = self.edge(side);
        // Never past the middle, so the opposite edge keeps its own match.
        let fade = FADE.min((depths - 1) / 2);
        if self.weights.is_none() && edge.weights.iter().any(|share| *share != [0; 3]) {
            self.weights = Some(vec![[0; 3]; self.heights.len()]);
        }
        for along in 0..length {
            let from_end = |matched: bool, distance: usize| {
                if matched {
                    distance
                } else {
                    usize::MAX
                }
            };
            let corner = from_end(before, along).min(from_end(after, length - 1 - along));
            // The first edges to change have done the corners.
            if corner == 0 && !side.along_z() {
                continue;
            }
            let at = |depth| self.sample(side, along, depth);
            let shift = f64::from(edge.heights[along]) - f64::from(self.heights[at(0)]);
            let inner = stored(f64::from(edge.heights[along]) + edge.slopes[along]);
            // Toward a corner the other edge's own slope counts.
            let turn = f64::from(inner) - f64::from(self.heights[at(1)]) - shift;
            let turn = turn * smooth(corner.saturating_sub(1) as f64 / fade as f64);
            let paint = self.weights.as_ref().map(|weights| {
                let (now, wanted) = (weights[at(0)], edge.weights[along]);
                [0, 1, 2].map(|layer| f64::from(wanted[layer]) - f64::from(now[layer]))
            });
            for depth in 0..fade {
                let at = self.sample(side, along, depth);
                let change = if depth == 0 {
                    shift
                } else {
                    // From the first row in, a curve that ends level.
                    let span = (fade - 1) as f64;
                    let part = (depth - 1) as f64 / span;
                    let rest = 1.0 - part;
                    (shift + turn) * (1.0 - smooth(part)) + turn * span * part * rest * rest
                };
                self.heights[at] = stored(f64::from(self.heights[at]) + change);
                if let (Some(weights), Some(paint)) = (&mut self.weights, paint) {
                    if paint != [0.0; 3] {
                        let left = 1.0 - smooth(depth as f64 / fade as f64);
                        weights[at] = share(
                            [0, 1, 2]
                                .map(|layer| f64::from(weights[at][layer]) + paint[layer] * left),
                        );
                    }
                }
            }
        }
    }
}

/// A neighbor's edge in the heights of the terrain that is changed.
struct Edge {
    side: TerrainSide,
    heights: Vec<u16>,
    /// The rise from the neighbor's last step to the edge.
    slopes: Vec<f64>,
    weights: Vec<[u8; 3]>,
}

fn stored(height: f64) -> u16 {
    height.round().clamp(0.0, f64::from(u16::MAX)) as u16
}

/// 0 to 1, level at both ends.
fn smooth(part: f64) -> f64 {
    let part = part.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

#[cfg(test)]
#[path = "terrain_join_tests.rs"]
mod tests;
