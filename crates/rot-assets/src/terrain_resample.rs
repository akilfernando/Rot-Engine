//! Another size, height range or number of samples for ground that is there.
use super::{Terrain, MAX_TERRAIN_SAMPLES, TERRAIN_EXTENT};
use crate::{error, AssetError};

/// Where a sample of a new grid stands on the old one: the sample before it
/// and the share of the way to the next. Whole numbers, so a sample that
/// falls on another gets just its value.
fn between(at: usize, new: usize, old: usize) -> (usize, f64) {
    let (whole, rest) = (at * (old - 1) / (new - 1), at * (old - 1) % (new - 1));
    if whole == old - 1 {
        (old - 2, 1.0)
    } else {
        (whole, rest as f64 / (new - 1) as f64)
    }
}

/// The samples along X and Z that a terrain of `samples` can be given without
/// a change to its shape: those it has, and those where every square is cut
/// into 2 by 2, 3 by 3 and so on, as many as fit. Every sample then stays one,
/// and the new ones lie on the triangles between them. With any other numbers
/// a peak would fall between two samples and be lost.
pub fn terrain_sample_counts([columns, rows]: [usize; 2]) -> Vec<[usize; 2]> {
    (1..)
        .map(|parts| [columns, rows].map(|side| side.saturating_sub(1) * parts + 1))
        .take_while(|made| {
            made.iter()
                .all(|side| (2..=MAX_TERRAIN_SAMPLES).contains(side))
        })
        .collect()
}

/// Why other samples than `counts` are refused.
fn counts_in_words(counts: &[[usize; 2]]) -> String {
    let name = |[columns, rows]: &[usize; 2]| format!("{columns} by {rows}");
    let names = |some: &[[usize; 2]]| some.iter().map(name).collect::<Vec<_>>().join(", ");
    match counts {
        [only] => format!(
            "This terrain keeps its {} samples; more do not fit.",
            name(only)
        ),
        [few @ .., last] if few.len() < 4 => {
            format!("Samples can be {} or {}.", names(few), name(last))
        }
        [first, second, third, .., last] => format!(
            "Samples can be {}, and so on up to {}.",
            names(&[*first, *second, *third]),
            name(last)
        ),
        _ => "The terrain has no samples to keep.".into(),
    }
}

impl Terrain {
    /// The same ground over `size`, with room up to `height` and `columns` by
    /// `rows` samples. It is stretched to a new footprint and every place
    /// keeps its height in units; a range too low for it is refused, and so
    /// are samples that are none of [`terrain_sample_counts`].
    ///
    /// A file holds heights in 65,535 steps and paint in 255. What falls
    /// between two of them is rounded, by half a step at most; paint whose
    /// shares would then be more than the whole loses a little of each.
    pub fn resampled(
        &self,
        size: [f32; 2],
        height: f32,
        columns: usize,
        rows: usize,
    ) -> Result<Self, AssetError> {
        self.validate()?;
        let counts = terrain_sample_counts([self.columns, self.rows]);
        if !counts.contains(&[columns, rows]) {
            return Err(error(counts_in_words(&counts)));
        }
        if ![size[0], size[1], height]
            .iter()
            .all(|side| TERRAIN_EXTENT.contains(side))
        {
            return Err(error(
                "Width, Length and Height must be from 0.01 to 10000.",
            ));
        }
        let most = f64::from(u16::MAX);
        let scale = f64::from(self.height) / f64::from(height);
        let highest = f64::from(self.heights.iter().copied().max().unwrap_or(0));
        if (highest * scale).round() > most {
            return Err(error(format!(
                "The ground reaches {:.2}. Height must be at least that.",
                highest / most * f64::from(self.height)
            )));
        }
        // On the triangles that are drawn, so finer samples add no new shape.
        let on_ground = |column: usize, row: usize, value: &dyn Fn(usize) -> f64| {
            let (x, fx) = between(column, columns, self.columns);
            let (z, fz) = between(row, rows, self.rows);
            let here = z * self.columns + x;
            let (east, south) = (value(here + 1), value(here + self.columns));
            if fx + fz <= 1.0 {
                let corner = value(here);
                corner + (east - corner) * fx + (south - corner) * fz
            } else {
                let corner = value(here + self.columns + 1);
                corner + (south - corner) * (1.0 - fx) + (east - corner) * (1.0 - fz)
            }
        };
        let grid = || (0..rows).flat_map(|row| (0..columns).map(move |column| (column, row)));
        let heights = grid()
            .map(|(column, row)| {
                let value = |at: usize| f64::from(self.heights[at]);
                (on_ground(column, row, &value) * scale).round() as u16
            })
            .collect();
        let weights =
            self.weights.as_ref().map(|weights| {
                grid()
                    .map(|(column, row)| {
                        share([0, 1, 2].map(|layer| {
                            on_ground(column, row, &|at| f64::from(weights[at][layer]))
                        }))
                    })
                    .collect()
            });
        // A square is cut out when its middle stood over a hole.
        let holes = self.holes.as_ref().and_then(|holes| {
            let under =
                |at: usize, new: usize, old: usize| (2 * at + 1) * (old - 1) / (2 * (new - 1));
            let made: Vec<bool> = (0..rows - 1)
                .flat_map(|row| (0..columns - 1).map(move |column| (column, row)))
                .map(|(column, row)| {
                    let (x, z) = (
                        under(column, columns, self.columns),
                        under(row, rows, self.rows),
                    );
                    holes[z * (self.columns - 1) + x]
                })
                .collect();
            made.contains(&true).then_some(made)
        });
        let made = Self {
            size,
            height,
            columns,
            rows,
            heights,
            weights,
            holes,
        };
        made.validate()?;
        Ok(made)
    }
}

/// Layer weights as a file holds them: rounded, and together at most 255.
pub(super) fn share(weights: [f64; 3]) -> [u8; 3] {
    let mut made = weights.map(|weight| weight.clamp(0.0, 255.0).round() as u8);
    let total: u16 = made.iter().map(|&weight| u16::from(weight)).sum();
    if total > 255 {
        made = made.map(|weight| (u16::from(weight) * 255 / total) as u8);
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hills(columns: usize, rows: usize) -> Terrain {
        let mut terrain = Terrain::flat([40.0, 24.0], 10.0, columns, rows).unwrap();
        for (index, height) in terrain.heights.iter_mut().enumerate() {
            *height = (index * index * 37 % 50_021) as u16;
        }
        terrain.weights = Some(
            (0..columns * rows)
                .map(|index| [(index * 7 % 120) as u8, (index * 3 % 90) as u8, 45])
                .collect(),
        );
        terrain
    }

    #[test]
    fn resampling_keeps_the_ground() {
        let mut terrain = hills(21, 13);
        let mut holes = vec![false; 20 * 12];
        holes[3 * 20 + 4] = true;
        terrain.holes = Some(holes);
        // Four times the samples and twice the range: the same ground.
        let fine = terrain.resampled([40.0, 24.0], 20.0, 81, 49).unwrap();
        for row in 0..49 {
            for column in 0..81 {
                let (x, z) = (column as f32 * 0.5 - 20.0, row as f32 * 0.5 - 12.0);
                let was = terrain.mesh_height_at_point(x, z).unwrap();
                let is = fine.height_at(column, row);
                assert!((is - was).abs() < 0.001, "{is} {was} at {column} {row}");
            }
        }
        let paint = |terrain: &Terrain, at: usize| terrain.weights.as_ref().unwrap()[at];
        assert_eq!(paint(&fine, 8 * 81 + 12), paint(&terrain, 2 * 21 + 3));
        for row in 0..48 {
            for column in 0..80 {
                assert_eq!(
                    fine.is_hole(column, row),
                    (column / 4, row / 4) == (4, 3),
                    "{column} {row}"
                );
            }
        }
        // A new footprint stretches the ground and leaves its heights.
        let wide = terrain.resampled([80.0, 24.0], 10.0, 21, 13).unwrap();
        assert_eq!(
            wide,
            Terrain {
                size: [80.0, 24.0],
                ..terrain.clone()
            }
        );
    }

    #[test]
    fn only_counts_that_keep_the_shape_are_taken() {
        // A peak in the middle of 3 by 3 samples.
        let mut peak = Terrain::flat([8.0; 2], 10.0, 3, 3).unwrap();
        peak.heights = vec![0; 9];
        peak.heights[4] = 60_000;
        peak.weights = Some(vec![[0, 0, 0]; 9]);
        peak.weights.as_mut().unwrap()[4] = [200, 30, 0];
        let refused = |terrain: &Terrain, columns, rows| {
            let why = terrain.resampled(terrain.size, terrain.height, columns, rows);
            why.expect_err(&format!("{columns} by {rows}")).to_string()
        };
        // 4 by 4 has no sample where the peak stands.
        for (columns, rows) in [(4, 4), (5, 3), (3, 5), (5, 7), (2, 2), (2, 3)] {
            let why = refused(&peak, columns, rows);
            assert!(
                why.contains("3 by 3, 5 by 5, 7 by 7, and so on up to 513 by 513"),
                "{why}"
            );
            assert!(why.len() <= 80, "{why}");
        }
        let fine = peak.resampled([8.0; 2], 10.0, 5, 5).unwrap();
        assert_eq!(fine.heights[2 * 5 + 2], 60_000);
        assert_eq!(fine.weights.as_ref().unwrap()[2 * 5 + 2], [200, 30, 0]);
        // The same ground everywhere, also between the samples.
        for (x, z) in [(0.0, 0.0), (1.0, 1.0), (-1.3, 2.1), (3.9, -0.4)] {
            let apart =
                fine.mesh_height_at_point(x, z).unwrap() - peak.mesh_height_at_point(x, z).unwrap();
            assert!(apart.abs() < 0.0002, "{apart} at {x} {z}");
        }
        let most = peak.resampled([8.0; 2], 10.0, 513, 513).unwrap();
        assert_eq!(most.heights[256 * 513 + 256], 60_000);

        // Each side grows by the same factor, as far as both fit.
        let long = Terrain::flat([8.0; 2], 10.0, 129, 65).unwrap();
        let counts = [[129, 65], [257, 129], [385, 193], [513, 257]];
        for [columns, rows] in counts {
            long.resampled([8.0; 2], 10.0, columns, rows).unwrap();
        }
        assert_eq!(crate::terrain_sample_counts([129, 65]), counts);
        assert!(refused(&long, 257, 65).contains("129 by 65, 257 by 129, 385 by 193 or 513 by 257"));
        let full = Terrain::flat([8.0; 2], 10.0, 513, 257).unwrap();
        assert!(refused(&full, 257, 129).contains("keeps its 513 by 257 samples"));
        // Every list fits in one line.
        for cells in 1..513 {
            let terrain = Terrain::flat([8.0; 2], 10.0, cells + 1, cells + 1).unwrap();
            let why = refused(&terrain, if cells == 1 { 3 } else { 2 }, 2);
            assert!(why.len() <= 80, "{why}");
        }
    }

    #[test]
    fn a_range_too_low_for_the_ground_and_settings_out_of_bounds_are_refused() {
        let mut terrain = Terrain::flat([8.0; 2], 10.0, 3, 3).unwrap();
        terrain.heights[4] = 32_768;
        let low = terrain.resampled([8.0; 2], 4.9, 3, 3).unwrap_err();
        assert!(
            low.to_string().contains("The ground reaches 5.00."),
            "{low}"
        );
        let fits = terrain.resampled([8.0; 2], 5.01, 3, 3).unwrap();
        assert!((fits.height_at(1, 1) - 5.0).abs() < 0.001);
        let bad = |size, height, columns, rows| {
            assert!(terrain.resampled(size, height, columns, rows).is_err());
        };
        bad([8.0; 2], 10.0, 1, 3);
        bad([8.0; 2], 10.0, 3, MAX_TERRAIN_SAMPLES + 1);
        bad([0.0, 8.0], 10.0, 3, 3);
        bad([8.0, f32::NAN], 10.0, 3, 3);
        bad([8.0; 2], 10_001.0, 3, 3);
    }
}
