//! Terrains side by side: ground that carries on from another terrain's
//! edge, and edges changed to meet the terrains beside them.
use super::{resample::share, Terrain, TERRAIN_EXTENT};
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
        let next = (0..length).map(|along| {
            let [edge, inside] =
                [0, 1].map(|depth| f64::from(self.heights[self.sample(side, along, depth)]));
            2.0 * edge - inside
        });
        self.can_hold(next, Past::NewEdge)?;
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
        // must want the same height and paint there.
        edges.sort_by_key(|edge| !edge.side.along_z());
        let turned = edges.partition_point(|edge| edge.side.along_z());
        let (first, second) = edges.split_at_mut(turned);
        for one in first {
            for other in &*second {
                let along = |last: bool, length: usize| if last { length - 1 } else { 0 };
                let to = along(other.side == TerrainSide::South, self.rows);
                let from = along(one.side == TerrainSide::East, self.columns);
                // Another Height may round the heights apart; paint is copied
                // as it is, so any difference is one.
                if one.heights[to].abs_diff(other.heights[from]) > 2
                    || one.weights[to] != other.weights[from]
                {
                    return Err(error(
                        "Two neighbors differ at a corner. Match one side of each terrain in turn.",
                    ));
                }
                one.heights[to] = other.heights[from];
            }
        }
        let ends = |edge: &Edge| {
            if edge.side.along_z() {
                [TerrainSide::North, TerrainSide::South]
            } else {
                [TerrainSide::West, TerrainSide::East]
            }
            .map(|side| edges.iter().any(|edge| edge.side == side))
        };
        let wanted = edges.iter().flat_map(|edge| {
            let (length, _) = self.edge(edge.side);
            let next = (0..length)
                .filter(move |&along| !beside_corner(along, length, ends(edge)))
                .map(|along| edge.levels[along] + edge.slopes[along]);
            edge.levels.iter().copied().chain(next)
        });
        self.can_hold(wanted, Past::Match)?;
        if edges.iter().all(|edge| self.meets(edge, ends(edge))) {
            return Ok(None);
        }
        let mut made = self.clone();
        for edge in &edges {
            made.meet(edge, ends(edge));
        }
        Ok((made != *self).then_some(made))
    }

    /// Whether an edge is as its neighbor asks. `ends` says whether the edges
    /// it ends at have neighbors too: next to such a corner two slopes may
    /// compete, and only one can have its way.
    fn meets(&self, edge: &Edge, ends: [bool; 2]) -> bool {
        let (length, _) = self.edge(edge.side);
        (0..length).all(|along| {
            let at = |depth| self.sample(edge.side, along, depth);
            let paint = (self.weights.as_ref()).map_or([0; 3], |weights| weights[at(0)]);
            let corner = beside_corner(along, length, ends);
            self.heights[at(0)] == edge.heights[along]
                && paint == edge.weights[along]
                && (corner || self.heights[at(1)] == edge.inner(along))
        })
    }

    /// Whether this terrain can have all of `wanted`, in the steps a file
    /// holds; if not, what would help.
    fn can_hold(&self, wanted: impl Iterator<Item = f64>, past: Past) -> Result<(), AssetError> {
        let most = f64::from(u16::MAX);
        let (lowest, highest) = wanted.fold((0.0_f64, 0.0_f64), |(low, high), height| {
            (low.min(height), high.max(height))
        });
        if lowest < -ROUNDING {
            return Err(error(match past {
                Past::NewEdge => {
                    "Past this edge the ground falls below 0. Soften the slope at the edge."
                }
                Past::Match => {
                    "To meet, ground must go below 0. Lower this terrain or soften the edge."
                }
            }));
        }
        if highest <= most + ROUNDING {
            return Ok(());
        }
        // Up to the next hundredth; what the file's steps round away is not
        // worth another one.
        let units = (highest - ROUNDING) / most * f64::from(self.height);
        let units = (units * 100.0).ceil() / 100.0;
        if units > f64::from(*TERRAIN_EXTENT.end()) {
            return Err(error(
                "The ground must rise past 10000, the most a Height can be. Soften the edge.",
            ));
        }
        Err(error(match past {
            Past::NewEdge => format!(
                "Past this edge the ground rises to {units:.2}. Height must be at least that."
            ),
            Past::Match => {
                format!("To meet, ground must reach {units:.2}. Height must be at least that.")
            }
        }))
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
        if depths < 4 {
            return Err(error("Match Edges needs at least 4 samples a side."));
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
            levels: Vec::with_capacity(length),
            heights: Vec::with_capacity(length),
            slopes: Vec::with_capacity(length),
            weights: Vec::with_capacity(length),
        };
        for along in 0..length {
            let at = other.sample(facing, along, 0);
            let height = f64::from(other.heights[at]) * scale;
            let inside = f64::from(other.heights[other.sample(facing, along, 1)]) * scale;
            edge.levels.push(height + rise);
            edge.heights.push(stored(height + rise));
            edge.slopes.push(height - inside);
            edge.weights
                .push((other.weights.as_ref()).map_or([0; 3], |weights| weights[at]));
        }
        Ok(edge)
    }

    /// Bring one edge to what its neighbor asks. `ends` says whether the
    /// edges it ends at have neighbors too.
    ///
    /// The edges along Z change first. Those along X then ask for what is
    /// still missing, which is nothing at the corner. One sample on, where the
    /// first edge has its slope, it is nothing as long as the two neighbors
    /// agree. If they do not, what they differ by is left out there, and comes
    /// back with the angle around the corner. So both edges keep their light.
    fn meet(&mut self, edge: &Edge, ends: [bool; 2]) {
        let side = edge.side;
        let (length, depths) = self.edge(side);
        // Never past the middle, so the opposite edge keeps its own match, and
        // at least the two rows that a match is made of.
        let fade = FADE.min((depths - 1) / 2).max(2);
        let beside = FADE.min((length - 1) / 2);
        let ends = if side.along_z() { [false; 2] } else { ends };
        if self.weights.is_none() && edge.weights.iter().any(|share| *share != [0; 3]) {
            self.weights = Some(vec![[0; 3]; self.heights.len()]);
        }
        let missing: Vec<_> = (0..length)
            .map(|along| {
                let height = |depth| f64::from(self.heights[self.sample(side, along, depth)]);
                let shift = f64::from(edge.heights[along]) - height(0);
                Missing {
                    shift,
                    turn: f64::from(edge.inner(along)) - height(1) - shift,
                }
            })
            .collect();
        for along in 0..length {
            let from_end = [along, length - 1 - along];
            // The first edges to change have done the corners.
            if (0..2).any(|end| ends[end] && from_end[end] == 0) {
                continue;
            }
            let paint = self.weights.as_ref().map(|weights| {
                let now = weights[self.sample(side, along, 0)];
                let wanted = edge.weights[along];
                [0, 1, 2].map(|layer| f64::from(wanted[layer]) - f64::from(now[layer]))
            });
            for depth in 0..fade {
                let at = self.sample(side, along, depth);
                let mut change = missing[along].at(depth, fade);
                for end in 0..2 {
                    if ends[end] && depth > 0 {
                        let next = [1, length - 2][end];
                        let (out, deep) = ((from_end[end] - 1) as f64, (depth - 1) as f64);
                        let angle = if out == 0.0 {
                            1.0
                        } else {
                            deep * deep / (deep * deep + out * out)
                        };
                        let left = 1.0 - smooth(out / beside as f64);
                        change -= missing[next].at(depth, fade) * angle * left;
                    }
                }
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

/// What the ground lacks at one place along an edge: height at the edge, and
/// how much more the first row in from it lacks.
#[derive(Clone, Copy)]
struct Missing {
    shift: f64,
    turn: f64,
}

impl Missing {
    /// How much is added `depth` samples in from the edge.
    fn at(self, depth: usize, fade: usize) -> f64 {
        if depth == 0 {
            return self.shift;
        }
        // From the first row in, a curve that ends level.
        let span = (fade - 1) as f64;
        let part = (depth - 1) as f64 / span;
        let rest = 1.0 - part;
        (self.shift + self.turn) * (1.0 - smooth(part)) + self.turn * span * part * rest * rest
    }
}

/// How far past what a file can hold a height may be, in its steps: what
/// rounding an edge and the sample in from it can make of a height that fits.
const ROUNDING: f64 = 2.0;

/// What a height is wanted for.
#[derive(Clone, Copy)]
enum Past {
    /// Ground that goes on from an edge into a new terrain.
    NewEdge,
    /// An edge that meets its neighbor, and the row in from it.
    Match,
}

/// Whether a sample along an edge is next to a corner where another neighbor
/// has a say. `ends` says which ends have one.
fn beside_corner(along: usize, length: usize, ends: [bool; 2]) -> bool {
    (ends[0] && along < 2) || (ends[1] && length - 1 - along < 2)
}

/// A neighbor's edge in the heights of the terrain that is changed.
struct Edge {
    side: TerrainSide,
    /// The heights it has, which may be more than the terrain can hold until
    /// that is checked, and as the file would hold them.
    levels: Vec<f64>,
    heights: Vec<u16>,
    /// The rise from the neighbor's last step to the edge.
    slopes: Vec<f64>,
    weights: Vec<[u8; 3]>,
}

impl Edge {
    /// The height one sample in that goes on with the neighbor's slope.
    fn inner(&self, along: usize) -> u16 {
        stored(f64::from(self.heights[along]) + self.slopes[along])
    }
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
