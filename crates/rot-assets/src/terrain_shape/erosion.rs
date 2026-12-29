//! Wearing the ground down. Drops of water run downhill one after another,
//! pick soil up where they are fast and lay it down where they slow, as in
//! Hans Theobald Beyer, "Implementation of a method for hydraulic erosion"
//! (bachelor's thesis, TU Munich, 2015). Ground steeper than its angle of
//! rest slides to its lower neighbours, as in Musgrave, Kolb and Mace, "The
//! synthesis and rendering of eroded fractal terrains" (SIGGRAPH 1989). The
//! code is Rot's own.
//!
//! Soil is only moved: a drop lays down all it carries before it ends, also
//! at the border and at the brush's rim.
use super::{check, fraction, hash, slope_of, Ground, Round, TerrainProgress};
use crate::AssetError;
use std::ops::RangeInclusive;

/// What wears the ground down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainErosion {
    /// Picks where the drops fall.
    pub seed: u32,
    /// Drops of water cut valleys.
    pub water: bool,
    /// Steep ground slides.
    pub slides: bool,
    /// Degrees from level that ground stays at without sliding.
    pub rest: f32,
}

impl TerrainErosion {
    pub const DEFAULT: Self = Self {
        seed: 1,
        water: true,
        slides: true,
        rest: 40.0,
    };
}

impl Default for TerrainErosion {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Most steps a drop takes, each as long as the finer sample distance.
const STEPS: u32 = 48;
/// How much of its direction a drop keeps from step to step.
const KEEP: f64 = 0.3;
/// How much of its speed's square a drop keeps, and what a fall adds.
const COAST: f64 = 0.85;
const GRAVITY: f64 = 1.0;
/// Soil a drop can carry, for each unit of fall and speed.
const CARRY: f64 = 0.35;
/// The part of the room for soil, or of the surplus, that moves in a step.
const MOVE: f64 = 0.3;
/// How far a drop digs around itself, in steps. Wider than one sample, so
/// it leaves a valley and not a slit.
const DIG: f64 = 3.0;
/// Rounds of sliding in one pass.
const SLIDES: u32 = 4;

/// One sample a drop digs from: columns and rows from its own, and share.
type Dug = (isize, isize, f64);

struct Water<'a> {
    ground: &'a mut Ground,
    /// How much each sample may change, for a brush.
    shares: Option<&'a [f64]>,
    dig: &'a [Dug],
    /// Units a drop moves in a step.
    pace: f64,
    strength: f64,
}

/// The first of the four samples around a place, and each one's share.
fn between(ground: &Ground, at: [f64; 2]) -> (usize, [f64; 4]) {
    let column = (at[0] as usize).min(ground.columns - 2);
    let row = (at[1] as usize).min(ground.rows - 2);
    let (x, z) = (at[0] - column as f64, at[1] - row as f64);
    (
        row * ground.columns + column,
        [(1.0 - x) * (1.0 - z), x * (1.0 - z), (1.0 - x) * z, x * z],
    )
}

impl Water<'_> {
    fn share(&self, sample: usize) -> f64 {
        self.shares.map_or(1.0, |shares| shares[sample])
    }

    /// The four samples whose first one is given.
    fn four(&self, first: usize) -> [usize; 4] {
        let below = first + self.ground.columns;
        [first, first + 1, below, below + 1]
    }

    /// Lay soil on the four samples around a place. Returns what found no
    /// room.
    fn lay(&mut self, at: [f64; 2], soil: f64) -> f64 {
        let (first, parts) = between(self.ground, at);
        let samples = self.four(first);
        let mut total = 0.0;
        for corner in 0..4 {
            if self.share(samples[corner]) > 0.0 {
                total += parts[corner];
            }
        }
        if total <= 0.0 {
            return soil;
        }
        let mut left = 0.0;
        for corner in 0..4 {
            let sample = samples[corner];
            if self.share(sample) > 0.0 {
                let wanted = soil * parts[corner] / total;
                let room = (self.ground.top - self.ground.heights[sample]).max(0.0);
                let laid = wanted.min(room);
                self.ground.heights[sample] += laid;
                left += wanted - laid;
            }
        }
        left
    }

    /// Dig soil from the samples around one. Returns what came out.
    fn dig(&mut self, middle: usize, soil: f64) -> f64 {
        let columns = self.ground.columns;
        let (column, row) = (middle % columns, middle / columns);
        let mut dug = 0.0;
        for &(right, down, part) in self.dig {
            let (Some(x), Some(z)) = (
                column.checked_add_signed(right),
                row.checked_add_signed(down),
            ) else {
                continue;
            };
            if x < columns && z < self.ground.rows {
                let sample = z * columns + x;
                let wanted = soil * part * self.share(sample);
                let taken = wanted.min(self.ground.heights[sample]).max(0.0);
                self.ground.heights[sample] -= taken;
                dug += taken;
            }
        }
        dug
    }

    /// Lay soil thinly around a sample. Returns what found no room.
    fn spread(&mut self, middle: usize, soil: f64) -> f64 {
        let columns = self.ground.columns;
        let (column, row) = (middle % columns, middle / columns);
        let mut laid = 0.0;
        for &(right, down, part) in self.dig {
            let (Some(x), Some(z)) = (
                column.checked_add_signed(right),
                row.checked_add_signed(down),
            ) else {
                continue;
            };
            if x < columns && z < self.ground.rows && self.share(z * columns + x) > 0.0 {
                let height = &mut self.ground.heights[z * columns + x];
                let more = (soil * part).min((self.ground.top - *height).max(0.0));
                *height += more;
                laid += more;
            }
        }
        soil - laid
    }

    /// Run one drop from a place, counted in samples.
    fn run(&mut self, mut at: [f64; 2]) {
        let last = [
            (self.ground.columns - 1) as f64,
            (self.ground.rows - 1) as f64,
        ];
        let step = self.ground.step;
        let mut heading = [0.0_f64; 2];
        // The square of the speed.
        let mut speed = 1.0_f64;
        let mut soil = 0.0_f64;
        let mut dug_last = None;
        for taken in 0..STEPS {
            let (first, parts) = between(self.ground, at);
            let samples = self.four(first);
            let heights = samples.map(|sample| self.ground.heights[sample]);
            let (x, z) = (parts[1] + parts[3], parts[2] + parts[3]);
            let [near, near_right, far, far_right] = heights;
            // Rise over run along X and Z.
            let slope = [
                ((near_right - near) * (1.0 - z) + (far_right - far) * z) / step[0],
                ((far - near) * (1.0 - x) + (far_right - near_right) * x) / step[1],
            ];
            heading = [
                heading[0] * KEEP - slope[0] * (1.0 - KEEP),
                heading[1] * KEEP - slope[1] * (1.0 - KEEP),
            ];
            let length = (heading[0] * heading[0] + heading[1] * heading[1]).sqrt();
            if length < 1e-9 {
                break;
            }
            let next = [
                at[0] + heading[0] / length * self.pace / step[0],
                at[1] + heading[1] / length * self.pace / step[1],
            ];
            if next[0] < 0.0 || next[1] < 0.0 || next[0] > last[0] || next[1] > last[1] {
                break;
            }
            let share = parts[0] * self.share(samples[0])
                + parts[1] * self.share(samples[1])
                + parts[2] * self.share(samples[2])
                + parts[3] * self.share(samples[3]);
            if share <= 0.0 {
                break;
            }
            let here =
                near * parts[0] + near_right * parts[1] + far * parts[2] + far_right * parts[3];
            let (first, parts) = between(self.ground, next);
            let there: f64 = self
                .four(first)
                .into_iter()
                .zip(parts)
                .map(|(sample, part)| self.ground.heights[sample] * part)
                .sum();
            // Falls are counted in steps, so a terrain ten times as large in
            // every way wears the same.
            let fall = (here - there) / self.pace;
            if fall <= 0.0 {
                // A hollow: fill it as far as the soil goes, then go on.
                let fill = soil.min(-fall * self.pace);
                soil += self.lay(at, fill) - fill;
                speed = 0.0;
            } else {
                // The last steps carry less and less, so that no heap is
                // left where the drop ends.
                let water = 1.0 - f64::from(taken) / f64::from(STEPS);
                let room = CARRY * fall * speed.sqrt() * water * share * self.pace;
                if soil > room {
                    let laid = (soil - room) * MOVE;
                    soil += self.lay(at, laid) - laid;
                } else {
                    let wanted = ((room - soil) * MOVE * self.strength).min(fall * self.pace);
                    let nearest = samples[0]
                        + usize::from(x > 0.5)
                        + if z > 0.5 { self.ground.columns } else { 0 };
                    soil += self.dig(nearest, wanted);
                    dug_last = Some(nearest);
                }
            }
            speed = speed * COAST + fall.max(0.0) * GRAVITY;
            at = next;
        }
        if soil > 0.0 {
            // Thinly, so that no wall grows where the drops leave the ground;
            // what fell past the border or the rim goes where the drop ends.
            let nearest = [
                (at[0].round() as usize).min(self.ground.columns - 1),
                (at[1].round() as usize).min(self.ground.rows - 1),
            ];
            let left = self.spread(nearest[1] * self.ground.columns + nearest[0], soil);
            let left = self.lay(at, left);
            if let Some(sample) = dug_last.filter(|_| left > 0.0) {
                let height = &mut self.ground.heights[sample];
                *height = (*height + left).min(self.ground.top);
            }
        }
    }
}

/// The samples around one that a drop there digs from. Their shares make 1.
fn dig_around(step: [f64; 2], pace: f64) -> Vec<Dug> {
    let reach = DIG * pace;
    let [across, down] = step.map(|step| (reach / step).floor() as isize);
    let mut around = Vec::new();
    let mut total = 0.0;
    for row in -down..=down {
        for column in -across..=across {
            let (x, z) = (column as f64 * step[0], row as f64 * step[1]);
            let part = 1.0 - (x * x + z * z).sqrt() / reach;
            if part > 0.0 {
                around.push((column, row, part));
                total += part;
            }
        }
    }
    for (_, _, part) in &mut around {
        *part /= total;
    }
    around
}

/// One round of sliding. Each sample gives each lower neighbour an eighth of
/// what stands above the angle of rest between them, so no sample ends
/// higher or lower than its neighbours were.
fn slide(
    ground: &mut Ground,
    spans: &[RangeInclusive<usize>; 2],
    rest: f64,
    strength: f64,
    shares: Option<&[f64]>,
    moved: &mut [f64],
) {
    moved.fill(0.0);
    let (columns, rows) = (ground.columns, ground.rows);
    let slant = (ground.step[0] * ground.step[0] + ground.step[1] * ground.step[1]).sqrt();
    // Half of the eight neighbours, so each pair comes once.
    let pairs = [
        (1, 0, ground.step[0]),
        (0, 1, ground.step[1]),
        (1, 1, slant),
        (-1, 1, slant),
    ];
    for row in spans[1].clone() {
        for column in spans[0].clone() {
            let here = row * columns + column;
            for (right, down, distance) in pairs {
                let Some(across) = column.checked_add_signed(right).filter(|at| *at < columns)
                else {
                    continue;
                };
                if row + down >= rows {
                    continue;
                }
                let there = (row + down) * columns + across;
                let step = ground.heights[here] - ground.heights[there];
                let over = step.abs() - rest * distance;
                if over > 0.0 {
                    let share = shares.map_or(1.0, |shares| shares[here].min(shares[there]));
                    let amount = over / 8.0 * strength * share;
                    let amount = if step > 0.0 { amount } else { -amount };
                    moved[here] -= amount;
                    moved[there] += amount;
                }
            }
        }
    }
    for (height, moved) in ground.heights.iter_mut().zip(moved) {
        *height += *moved;
    }
}

impl TerrainErosion {
    pub(super) fn validate(&self) -> Result<(), AssetError> {
        check(
            self.water || self.slides,
            "terrain erosion needs water, slides or both",
        )?;
        check(
            (5.0..=80.0).contains(&self.rest),
            "terrain erosion needs an angle of rest of 5 to 80 degrees",
        )
    }

    /// Wear the ground. Returns whether it ran to the end.
    pub(super) fn wear(
        &self,
        ground: &mut Ground,
        strength: f64,
        passes: u32,
        seed: u64,
        round: Option<&Round>,
        progress: TerrainProgress<'_>,
    ) -> bool {
        let spans = match round {
            Some(round) => match ground.around(round.center, [round.radius; 2]) {
                Some(spans) => spans,
                None => return true,
            },
            None => [0..=ground.columns - 1, 0..=ground.rows - 1],
        };
        let shares: Option<Vec<f64>> = round.map(|round| {
            (0..ground.heights.len())
                .map(|sample| {
                    round.share(ground.place(sample % ground.columns, sample / ground.columns))
                })
                .collect()
        });
        let shares = shares.as_deref();
        let [columns, rows] = spans.clone().map(|span| {
            // A brush may lie between two samples.
            let wide = (span.end() + 1).saturating_sub(*span.start());
            (*span.start() as f64, wide.saturating_sub(1) as f64, wide)
        });
        // One drop in a pass for every four samples.
        let drops = (columns.2 * rows.2).div_ceil(4) as u32;
        let pace = ground.step[0].min(ground.step[1]);
        let dig = dig_around(ground.step, pace);
        let rest = slope_of(f64::from(self.rest));
        let mut moved = vec![0.0; ground.heights.len()];
        for pass in 0..passes {
            for drop in 0..if self.water { drops } else { 0 } {
                if drop % 512 == 0 {
                    let done = f64::from(pass) + f64::from(drop) / f64::from(drops);
                    if !progress((done / f64::from(passes)) as f32) {
                        return false;
                    }
                }
                let falls = hash(seed, i64::from(pass), i64::from(drop));
                let at = [
                    columns.0 + fraction(falls) * columns.1,
                    rows.0 + fraction(falls << 32) * rows.1,
                ];
                Water {
                    ground,
                    shares,
                    dig: &dig,
                    pace,
                    strength,
                }
                .run(at);
            }
            if self.slides {
                for _ in 0..SLIDES {
                    slide(ground, &spans, rest, strength, shares, &mut moved);
                }
            }
            if !progress((pass + 1) as f32 / passes as f32) {
                return false;
            }
        }
        true
    }
}
