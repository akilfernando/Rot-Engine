//! Shapes for a terrain: layered noise, a grey picture pressed into the
//! ground, erosion, and paint chosen by slope and height. Each works on the
//! whole terrain or, through the brush, on a round part of it.
//!
//! The same input gives the same file on every machine and in every build.
//! Numbers here come only from integers and from `+ - * /`, square root,
//! `floor`, `round` and comparisons, which IEEE 754 defines to the last bit,
//! in one order on one thread. The library's `sin`, `cos`, `hypot` and
//! `powf` may differ between machines and are not used.
//!
//! Work is done in metres of the terrain's own X, Y and Z, in `f64`, and is
//! rounded to the stored 16-bit heights once, at the end.
use super::{Terrain, TerrainBrush, TerrainBrushMode, TERRAIN_EXTENT};
use crate::{error, AssetError};

#[path = "terrain_shape/erosion.rs"]
mod erosion;
#[path = "terrain_shape/noise.rs"]
mod noise;
#[path = "terrain_shape/paint.rs"]
mod paint;
#[path = "terrain_shape/picture.rs"]
mod picture;

pub use erosion::TerrainErosion;
pub use noise::TerrainNoise;
pub use paint::TerrainPaintRules;
pub use picture::{TerrainJoin, TerrainPicture, TerrainStamp};

/// Most passes erosion runs over a whole terrain.
pub const MAX_TERRAIN_EROSION_PASSES: u32 = 50;

/// A shape for the whole terrain.
#[derive(Clone, Debug, PartialEq)]
pub enum TerrainShape {
    /// Hills up to `height` units high on top of the ground.
    Noise { noise: TerrainNoise, height: f32 },
    /// One stamp of a picture, as the brush makes it.
    Stamp {
        brush: TerrainBrush,
        picture: std::sync::Arc<TerrainPicture>,
    },
    /// Wear the ground down `passes` times.
    Erosion {
        erosion: TerrainErosion,
        strength: f32,
        passes: u32,
    },
}

/// What shaping a terrain gave.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapedTerrain {
    pub terrain: Terrain,
    /// Samples that wanted to go above the terrain's highest or below its
    /// lowest ground and were stopped there.
    pub stopped: usize,
}

/// Told how far the work is, from 0 to 1. Returns whether to go on.
pub type TerrainProgress<'a> = &'a mut dyn FnMut(f32) -> bool;

/// 0 to 1 with level ends.
fn smooth(value: f64) -> f64 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

/// Mix whole numbers into 64 well spread bits. The steps are SplitMix64's
/// (Steele, Lea and Flood, "Fast Splittable Pseudorandom Number Generators",
/// 2014).
fn hash(seed: u64, x: i64, z: i64) -> u64 {
    let mix = |value: u64| {
        let value = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    };
    mix(mix(mix(seed) ^ x as u64) ^ z as u64)
}

/// 0 up to but not 1 from the top bits of a hash.
fn fraction(bits: u64) -> f64 {
    (bits >> 32) as f64 / 4_294_967_296.0
}

/// Sine and cosine of an angle in degrees, from its power series.
fn sin_cos(degrees: f64) -> (f64, f64) {
    let turned = degrees % 360.0;
    let quarter = (turned / 90.0).round();
    let angle = (turned - quarter * 90.0) * (std::f64::consts::PI / 180.0);
    let square = angle * angle;
    let (mut sine, mut cosine) = (0.0, 0.0);
    for step in (0..8).rev() {
        let n = f64::from(2 * step);
        cosine = 1.0 - cosine * square / ((n + 1.0) * (n + 2.0));
        sine = 1.0 - sine * square / ((n + 2.0) * (n + 3.0));
    }
    let sine = sine * angle;
    match (quarter as i32).rem_euclid(4) {
        0 => (sine, cosine),
        1 => (cosine, -sine),
        2 => (-sine, -cosine),
        _ => (-cosine, sine),
    }
}

/// Rise over run of a slope in degrees.
fn slope_of(degrees: f64) -> f64 {
    let (sine, cosine) = sin_cos(degrees);
    sine / cosine
}

/// The heights in units, being worked on.
struct Ground {
    columns: usize,
    rows: usize,
    /// Units between samples along X and Z.
    step: [f64; 2],
    /// Where the first sample lies.
    origin: [f64; 2],
    /// The highest ground the file can hold.
    top: f64,
    heights: Vec<f64>,
}

impl Ground {
    fn of(terrain: &Terrain) -> Self {
        let size = terrain.size.map(f64::from);
        let top = f64::from(terrain.height);
        let unit = top / f64::from(u16::MAX);
        Self {
            columns: terrain.columns,
            rows: terrain.rows,
            step: [
                size[0] / (terrain.columns - 1) as f64,
                size[1] / (terrain.rows - 1) as f64,
            ],
            origin: [-size[0] / 2.0, -size[1] / 2.0],
            top,
            heights: terrain
                .heights
                .iter()
                .map(|&stored| f64::from(stored) * unit)
                .collect(),
        }
    }

    fn place(&self, column: usize, row: usize) -> [f64; 2] {
        [
            self.origin[0] + column as f64 * self.step[0],
            self.origin[1] + row as f64 * self.step[1],
        ]
    }

    /// The coarser distance between samples.
    fn coarse(&self) -> f64 {
        self.step[0].max(self.step[1])
    }

    /// Height between samples; off the edge, the edge's.
    fn height_at(&self, place: [f64; 2]) -> f64 {
        let cell = |axis: usize, count: usize| {
            let along = ((place[axis] - self.origin[axis]) / self.step[axis])
                .clamp(0.0, (count - 1) as f64);
            let first = (along.floor() as usize).min(count - 2);
            (first, along - first as f64)
        };
        let ((column, x), (row, z)) = (cell(0, self.columns), cell(1, self.rows));
        let at = row * self.columns + column;
        let side =
            |from: usize| self.heights[from] + (self.heights[from + 1] - self.heights[from]) * x;
        let near = side(at);
        near + (side(at + self.columns) - near) * z
    }

    /// Rows and columns whose samples may lie within `reach` of a place.
    fn around(
        &self,
        center: [f64; 2],
        reach: [f64; 2],
    ) -> Option<[std::ops::RangeInclusive<usize>; 2]> {
        let span = |axis: usize, count: usize| {
            let from = (center[axis] - reach[axis] - self.origin[axis]) / self.step[axis];
            let to = (center[axis] + reach[axis] - self.origin[axis]) / self.step[axis];
            let last = (count - 1) as f64;
            (from <= last && to >= 0.0)
                .then(|| from.max(0.0).ceil() as usize..=to.min(last).floor() as usize)
        };
        Some([span(0, self.columns)?, span(1, self.rows)?])
    }

    /// Round the heights into the terrain. Returns whether any stored height
    /// changed, and how many stopped at the lowest or highest ground.
    fn store(&self, terrain: &mut Terrain) -> (bool, usize) {
        let unit = self.top / f64::from(u16::MAX);
        let (mut changed, mut stopped) = (false, 0);
        for (stored, &height) in terrain.heights.iter_mut().zip(&self.heights) {
            // Half a stored step past an end is rounding, not a stop.
            stopped += usize::from(height < -unit / 2.0 || height > self.top + unit / 2.0);
            let next = (height.clamp(0.0, self.top) / unit).round() as u16;
            changed |= next != *stored;
            *stored = next;
        }
        (changed, stopped)
    }
}

/// How much of a round brush lands at each distance: all at the centre,
/// none at the rim.
struct Round {
    center: [f64; 2],
    radius: f64,
}

impl Round {
    fn of(brush: &TerrainBrush) -> Self {
        Self {
            center: brush.center.map(f64::from),
            radius: f64::from(brush.radius),
        }
    }

    fn share(&self, place: [f64; 2]) -> f64 {
        let (x, z) = (place[0] - self.center[0], place[1] - self.center[1]);
        1.0 - smooth((x * x + z * z).sqrt() / self.radius)
    }
}

fn check(good: bool, message: &str) -> Result<(), AssetError> {
    if good {
        Ok(())
    } else {
        Err(error(message))
    }
}

fn check_height(height: f32) -> Result<(), AssetError> {
    check(
        height > 0.0 && height <= *TERRAIN_EXTENT.end(),
        "a terrain shape needs a height above 0 and at most 10000",
    )
}

/// The settings one of these brush modes carries.
pub(super) fn validate_mode(mode: &TerrainBrushMode) -> Result<(), AssetError> {
    match mode {
        TerrainBrushMode::Noise(noise) => noise.validate(),
        TerrainBrushMode::Stamp(stamp) => stamp.validate(),
        TerrainBrushMode::Erode(erosion) => erosion.validate(),
        _ => Ok(()),
    }
}

impl TerrainShape {
    pub fn validate(&self) -> Result<(), AssetError> {
        match self {
            Self::Noise { noise, height } => {
                check_height(*height)?;
                noise.validate()
            }
            Self::Stamp { brush, .. } => {
                check(
                    matches!(brush.mode, TerrainBrushMode::Stamp(_)),
                    "a terrain stamp needs a stamp brush",
                )?;
                brush.validate()
            }
            Self::Erosion {
                erosion,
                strength,
                passes,
            } => {
                check(
                    *strength > 0.0 && *strength <= 1.0,
                    "terrain erosion needs a strength above 0 and at most 1",
                )?;
                check(
                    (1..=MAX_TERRAIN_EROSION_PASSES).contains(passes),
                    "terrain erosion needs 1 to 50 passes",
                )?;
                erosion.validate()
            }
        }
    }
}

impl Terrain {
    /// Shape the whole terrain, then paint it by slope and height when
    /// `paint` says so. Holes stay, the ground under them is shaped with the
    /// rest, and without `paint` the paint stays. `None` when `progress`
    /// stopped the work.
    pub fn shaped(
        &self,
        shape: Option<&TerrainShape>,
        paint: Option<&TerrainPaintRules>,
        progress: TerrainProgress<'_>,
    ) -> Result<Option<ShapedTerrain>, AssetError> {
        self.validate()?;
        if let Some(shape) = shape {
            shape.validate()?;
        }
        if let Some(paint) = paint {
            paint.validate()?;
        }
        if !progress(0.0) {
            return Ok(None);
        }
        let mut terrain = self.clone();
        let mut stopped = 0;
        if let Some(shape) = shape {
            let mut ground = Ground::of(self);
            let done = match shape {
                TerrainShape::Noise { noise, height } => {
                    noise.raise(&mut ground, f64::from(*height), None, progress)
                }
                TerrainShape::Stamp { brush, picture } => {
                    let TerrainBrushMode::Stamp(stamp) = &brush.mode else {
                        unreachable!("checked by validate");
                    };
                    stamp.press(&mut ground, brush, picture);
                    true
                }
                TerrainShape::Erosion {
                    erosion,
                    strength,
                    passes,
                } => erosion.wear(
                    &mut ground,
                    f64::from(*strength),
                    *passes,
                    u64::from(erosion.seed),
                    None,
                    progress,
                ),
            };
            if !done {
                return Ok(None);
            }
            stopped = ground.store(&mut terrain).1;
        }
        if let Some(paint) = paint {
            terrain.weights = paint.weights(&terrain);
        }
        Ok(progress(1.0).then_some(ShapedTerrain { terrain, stopped }))
    }

    /// One stamp of a brush that shapes the ground. Returns whether any
    /// stored height changed.
    pub(super) fn shape_stamp(
        &mut self,
        brush: &TerrainBrush,
        picture: Option<&TerrainPicture>,
    ) -> Result<bool, AssetError> {
        let mut ground = Ground::of(self);
        let (round, strength) = (Round::of(brush), f64::from(brush.strength));
        match &brush.mode {
            TerrainBrushMode::Noise(noise) => {
                noise.raise(&mut ground, strength, Some(&round), &mut |_| true);
            }
            TerrainBrushMode::Stamp(stamp) => {
                let picture =
                    picture.ok_or_else(|| error("a terrain stamp needs a grey picture"))?;
                stamp.press(&mut ground, brush, picture);
            }
            TerrainBrushMode::Erode(erosion) => {
                // The ground picks the drops with the seed, so holding the
                // brush still does not send the same drops again.
                let under = (ground.height_at(round.center) / ground.top * 1e6) as i64;
                let seed = hash(u64::from(erosion.seed), under, 0);
                erosion.wear(&mut ground, strength, 1, seed, Some(&round), &mut |_| true);
            }
            _ => unreachable!("only modes that shape come here"),
        }
        Ok(ground.store(self).0)
    }
}

#[cfg(test)]
#[path = "terrain_shape/tests.rs"]
mod tests;
