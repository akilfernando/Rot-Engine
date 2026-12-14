//! The noise material shaders call, computed on the CPU for Node Preview as
//! `rot-render/src/material_noise.wgsl` computes it on the GPU: the same
//! integer hash, the same steps in the same order.
//!
//! A point picks its cell by the floor of its coordinates, held within
//! [`NOISE_LIMIT`] first so the whole-number key is always in range. Each
//! cell's random numbers are 16-bit fractions of one lowbias32 hash of its
//! key, so they are exact on both sides.
use crate::foliage_cells::mix;

/// How far from the origin, in noise units, a coordinate is held before
/// its cell is chosen.
pub const NOISE_LIMIT: f32 = 1_000_000.0;
const GRADIENT_SEED: u32 = 0x9e37_79b9;
const CELL_SEED: u32 = 0x85eb_ca6b;

/// The hash of cell `cell` for one kind of noise.
fn cell_hash([x, y]: [i32; 2], seed: u32) -> u32 {
    mix(mix(x as u32 ^ seed).wrapping_add(y as u32))
}

/// Two numbers in 0..1 from a hash's low and high 16 bits.
fn pair(hash: u32) -> [f32; 2] {
    [
        (hash & 0xffff) as f32 / 65_536.0,
        (hash >> 16) as f32 / 65_536.0,
    ]
}

/// The cell holding `p`, held within the limit, and `p`'s place in it.
fn cell_of(p: [f32; 2]) -> ([i32; 2], [f32; 2]) {
    let held = p.map(|value| value.clamp(-NOISE_LIMIT, NOISE_LIMIT));
    let corner = held.map(f32::floor);
    (
        corner.map(|value| value as i32),
        [held[0] - corner[0], held[1] - corner[1]],
    )
}

/// Smooth gradient noise from 0 to 1, with features about one unit across:
/// a random slope at each whole-number corner, blended with a quintic fade.
/// It is 0.5 at every corner.
pub fn gradient_noise(p: [f32; 2]) -> f32 {
    let ([x, y], f) = cell_of(p);
    let corner = |cell: [i32; 2], offset: [f32; 2]| {
        let [gx, gy] = pair(cell_hash(cell, GRADIENT_SEED));
        (gx * 2.0 - 1.0) * offset[0] + (gy * 2.0 - 1.0) * offset[1]
    };
    let a = corner([x, y], f);
    let b = corner([x + 1, y], [f[0] - 1.0, f[1]]);
    let c = corner([x, y + 1], [f[0], f[1] - 1.0]);
    let d = corner([x + 1, y + 1], [f[0] - 1.0, f[1] - 1.0]);
    let fade = f.map(|t| t * t * t * (t * (t * 6.0 - 15.0) + 10.0));
    let bottom = a + (b - a) * fade[0];
    let top = c + (d - c) * fade[0];
    ((bottom + (top - bottom) * fade[1]) * 0.5 + 0.5).clamp(0.0, 1.0)
}

/// Cellular noise: the distance from `p` to the nearest of nine points, one
/// at a random place in each cell around it, at most 1. Every point farther
/// than 1 lies outside those cells, so the result is continuous across
/// cell edges.
pub fn cell_noise(p: [f32; 2]) -> f32 {
    let ([x, y], f) = cell_of(p);
    let mut nearest = 1.0_f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let [jx, jy] = pair(cell_hash([x + dx, y + dy], CELL_SEED));
            let d = [dx as f32 + jx - f[0], dy as f32 + jy - f[1]];
            nearest = nearest.min(d[0] * d[0] + d[1] * d[1]);
        }
    }
    nearest.sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values at fixed points, pinned when the noise was written; the GPU
    /// probe checks the WGSL against these functions.
    #[test]
    fn noise_golden_values() {
        let points = [
            [0.0, 0.0],
            [0.5, 0.5],
            [0.25, 0.75],
            [1.3, -2.7],
            [-5.125, 3.875],
            [17.6, 42.2],
            [-123.45, -67.89],
            [999_999.5, -999_999.5],
        ];
        let gradient = points.map(gradient_noise);
        let cell = points.map(cell_noise);
        let expected_gradient = [
            0.5, 0.5259228, 0.48609716, 0.38461274, 0.529251, 0.53432596, 0.41190863, 0.40253448,
        ];
        let expected_cell = [
            0.65130633, 0.35665506, 0.14607312, 0.57004607, 0.24116243, 0.7525556, 0.43793932,
            0.48324975,
        ];
        for (index, point) in points.iter().enumerate() {
            assert!(
                (gradient[index] - expected_gradient[index]).abs() <= 1e-6,
                "gradient at {point:?}: {} vs {}",
                gradient[index],
                expected_gradient[index]
            );
            assert!(
                (cell[index] - expected_cell[index]).abs() <= 1e-6,
                "cell at {point:?}: {} vs {}",
                cell[index],
                expected_cell[index]
            );
        }
        // Gradient noise is 0.5 at every whole-number corner.
        for corner in [[0.0, 0.0], [3.0, -4.0], [-17.0, 250.0]] {
            assert_eq!(gradient_noise(corner), 0.5);
        }
        // Beyond the limit a coordinate holds its last value.
        assert_eq!(
            gradient_noise([2.0e9, 7.25]),
            gradient_noise([NOISE_LIMIT, 7.25])
        );
        assert_eq!(cell_noise([-3.0e9, 1.5]), cell_noise([-NOISE_LIMIT, 1.5]));
    }

    #[test]
    fn noise_stays_within_0_and_1_and_varies() {
        let mut lowest = [f32::INFINITY; 2];
        let mut highest = [f32::NEG_INFINITY; 2];
        for i in 0..200 {
            for j in 0..200 {
                let p = [i as f32 * 0.137 - 13.0, j as f32 * 0.113 - 11.0];
                for (index, value) in [gradient_noise(p), cell_noise(p)].into_iter().enumerate() {
                    assert!((0.0..=1.0).contains(&value), "{p:?}: {value}");
                    lowest[index] = lowest[index].min(value);
                    highest[index] = highest[index].max(value);
                }
            }
        }
        // Both use most of their range, so neither is stuck. Gradient noise
        // rarely leaves 0.2 to 0.8.
        assert!(
            lowest[0] < 0.25 && highest[0] > 0.75,
            "{lowest:?} {highest:?}"
        );
        assert!(
            lowest[1] < 0.05 && highest[1] > 0.8,
            "{lowest:?} {highest:?}"
        );
    }

    /// Across every cell edge and corner of a 64 by 64 block, a point just
    /// before and just after the edge give nearly the same value: a jump
    /// would mean two cells disagree about a corner or a nearest point.
    #[test]
    fn noise_is_continuous_across_cell_edges() {
        const STEP: f32 = 1.0 / 4096.0;
        let mut worst = [0.0_f32; 2];
        for i in -32..32 {
            for j in -32..32 {
                let edge = [i as f32, j as f32];
                // Along each edge, and at the corner itself.
                for along in [0.0, 0.25, 0.5, 0.75] {
                    for (before, after) in [
                        (
                            [edge[0] - STEP, edge[1] + along],
                            [edge[0] + STEP, edge[1] + along],
                        ),
                        (
                            [edge[0] + along, edge[1] - STEP],
                            [edge[0] + along, edge[1] + STEP],
                        ),
                        (
                            [edge[0] - STEP, edge[1] - STEP],
                            [edge[0] + STEP, edge[1] + STEP],
                        ),
                    ] {
                        for (index, noise) in [gradient_noise as fn([f32; 2]) -> f32, cell_noise]
                            .into_iter()
                            .enumerate()
                        {
                            let jump = (noise(before) - noise(after)).abs();
                            worst[index] = worst[index].max(jump);
                        }
                    }
                }
            }
        }
        // Each noise moves at most a few units per unit, so over two steps
        // of 1/4096 the change stays well under 0.01.
        assert!(worst[0] < 0.01 && worst[1] < 0.01, "{worst:?}");
    }
}
