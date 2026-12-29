//! Hills from layered gradient noise. The lattice noise and its fade curve
//! follow Perlin, "Improving Noise" (SIGGRAPH 2002), in two dimensions. The
//! layers, and the ridges that feed one layer's height into the next, follow
//! Musgrave's fractal sums in Ebert and others, "Texturing and Modeling: A
//! Procedural Approach". The code is Rot's own.
use super::{check, fraction, hash, smooth, Ground, Round, TerrainProgress, TERRAIN_EXTENT};
use crate::AssetError;

/// Layered noise over a terrain's own X and Z, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainNoise {
    /// Picks the hills. The same seed gives the same ones.
    pub seed: u32,
    /// Units from one large hill to the next, about.
    pub size: f32,
    /// How many layers, each half the size of the one before.
    pub detail: u8,
    /// How tall each layer is beside the one before, 0 to 1.
    pub roughness: f32,
    /// Sharp crests in place of round tops.
    pub ridges: bool,
    /// Steps the hills are cut into, 2 to 32; 0 leaves them smooth.
    pub terraces: u8,
}

impl TerrainNoise {
    pub const DEFAULT: Self = Self {
        seed: 1,
        size: 32.0,
        detail: 5,
        roughness: 0.4,
        ridges: false,
        terraces: 0,
    };
}

impl Default for TerrainNoise {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The gradients a lattice point may have: 16 directions of length 1. None
/// lies along X or Z, which would show the lattice as straight creases.
const DIRECTIONS: [[f64; 2]; 4] = [
    [0.980_785_280_403_230_4, 0.195_090_322_016_128_28],
    [0.831_469_612_302_545_2, 0.555_570_233_019_602_2],
    [0.555_570_233_019_602_2, 0.831_469_612_302_545_2],
    [0.195_090_322_016_128_28, 0.980_785_280_403_230_4],
];

/// Gradient noise from -1 to 1, 0 at whole numbers.
fn lattice(seed: u64, x: f64, z: f64) -> f64 {
    let (column, row) = (x.floor(), z.floor());
    let (x, z) = (x - column, z - row);
    let corner = |right: i64, down: i64| {
        let bits = hash(seed, column as i64 + right, row as i64 + down) >> 60;
        let [along, across] = DIRECTIONS[(bits & 3) as usize];
        // The other three quarters are quarter turns of the first.
        let [along, across] = match bits >> 2 {
            0 => [along, across],
            1 => [-across, along],
            2 => [-along, -across],
            _ => [across, -along],
        };
        along * (x - right as f64) + across * (z - down as f64)
    };
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (right, down) = (fade(x), fade(z));
    let side = |row: i64| {
        let first = corner(0, row);
        first + (corner(1, row) - first) * right
    };
    let near = side(0);
    (near + (side(1) - near) * down) * std::f64::consts::SQRT_2
}

/// A hill cut into level steps with steep fronts.
fn terrace(value: f64, steps: f64) -> f64 {
    let scaled = value * steps;
    let step = scaled.floor();
    (step + smooth((scaled - step - 0.6) / 0.4)) / steps
}

impl TerrainNoise {
    pub(super) fn validate(&self) -> Result<(), AssetError> {
        check(
            TERRAIN_EXTENT.contains(&self.size)
                && (1..=8).contains(&self.detail)
                && (0.0..=1.0).contains(&self.roughness)
                && matches!(self.terraces, 0 | 2..=32),
            "terrain noise needs a size in 0.01..=10000, a detail of 1 to 8, a roughness of 0 to 1 and terraces of 0 or 2 to 32",
        )
    }

    /// The noise at a place, from 0 to 1. Layers finer than two samples of
    /// `coarse` units would show as spikes and are left out.
    fn at(&self, place: [f64; 2], coarse: f64) -> f64 {
        let (mut total, mut most, mut share, mut feed) = (0.0, 0.0, 1.0, 1.0);
        let mut size = f64::from(self.size);
        let [mut x, mut z] = place;
        for layer in 0..i64::from(self.detail) {
            if layer > 0 && size < coarse * 2.0 {
                break;
            }
            let seed = hash(u64::from(self.seed), layer, 0);
            // Each layer is moved by its own amount, so their zeros at whole
            // numbers do not fall together.
            let moved = [fraction(hash(seed, 1, 0)), fraction(hash(seed, 2, 0))];
            let value = lattice(seed, x / size + moved[0], z / size + moved[1]);
            // Each layer is also turned, so their squares do not line up.
            (x, z) = (x * 0.8 - z * 0.6, x * 0.6 + z * 0.8);
            if self.ridges {
                let crest = 1.0 - value.abs();
                let crest = crest * crest * feed;
                feed = (crest * 2.0).clamp(0.0, 1.0);
                total += crest * share;
            } else {
                total += value * share;
            }
            most += share;
            share *= f64::from(self.roughness);
            size /= 2.0;
        }
        let value = if self.ridges {
            (total / most).clamp(0.0, 1.0)
        } else {
            // Noise gathers around its middle; the curve spreads it out.
            smooth(0.5 + 0.5 * total / most)
        };
        if self.terraces > 0 {
            terrace(value, f64::from(self.terraces))
        } else {
            value
        }
    }

    /// Lift the ground by the noise, up to `height`. Returns whether it ran
    /// to the end.
    pub(super) fn raise(
        &self,
        ground: &mut Ground,
        height: f64,
        round: Option<&Round>,
        progress: TerrainProgress<'_>,
    ) -> bool {
        let coarse = ground.coarse();
        let spans = match round {
            Some(round) => match ground.around(round.center, [round.radius; 2]) {
                Some(spans) => spans,
                None => return true,
            },
            None => [0..=ground.columns - 1, 0..=ground.rows - 1],
        };
        let [columns, rows] = spans;
        for row in rows {
            if !progress(row as f32 / ground.rows as f32) {
                return false;
            }
            for column in columns.clone() {
                let place = ground.place(column, row);
                let share = round.map_or(1.0, |round| round.share(place));
                if share > 0.0 {
                    ground.heights[row * ground.columns + column] +=
                        height * share * self.at(place, coarse);
                }
            }
        }
        true
    }
}
