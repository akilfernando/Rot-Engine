//! Leveling a terrain along a line, for a road laid over it.
use crate::{error, AssetError, Terrain, TERRAIN_EXTENT};

/// A line to level the ground along. Places are in the terrain's own space.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainPath {
    /// Two or more places in order; Y is the height wanted there.
    pub line: Vec<[f32; 3]>,
    /// How far either side of the line the ground is level, and how much
    /// further it takes to blend back, both after `scale`.
    pub half_width: f32,
    pub soft_edge: f32,
    /// What one unit of the terrain's X and Z measures, so the level part
    /// has the same width on a stretched terrain.
    pub scale: [f32; 2],
}

/// Most places in a line.
pub const MAX_TERRAIN_PATH: usize = 65_536;

impl TerrainPath {
    fn validate(&self) -> Result<(), AssetError> {
        let finite = self.line.iter().flatten().all(|value| value.is_finite());
        let positive = |value: f32| value.is_finite() && value > 0.0;
        if !(2..=MAX_TERRAIN_PATH).contains(&self.line.len())
            || !finite
            || !positive(self.half_width)
            || !(0.0..=*TERRAIN_EXTENT.end()).contains(&self.soft_edge)
            || !self.scale.into_iter().all(positive)
        {
            return Err(error("a line to level a terrain along is not valid"));
        }
        Ok(())
    }
}

impl Terrain {
    /// Level the ground along a line: within the half width each sample
    /// takes the line's height at its nearest place, and over the soft edge
    /// it blends back to what it was. Heights the terrain cannot hold stop
    /// at its lowest or highest. Paint and holes stay. Returns whether any
    /// stored height changed.
    pub fn level_along(&mut self, path: &TerrainPath) -> Result<bool, AssetError> {
        self.validate()?;
        path.validate()?;
        let reach = path.half_width + path.soft_edge;
        let step = [
            self.size[0] / (self.columns - 1) as f32,
            self.size[1] / (self.rows - 1) as f32,
        ];
        // Each sample's squared distance from the line, and the height there.
        let mut nearest = vec![(f32::INFINITY, 0.0f32); self.heights.len()];
        for pair in path.line.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let span = |axis: usize, side: usize, count: usize| {
                let origin = -self.size[side] / 2.0;
                let wide = reach / path.scale[side];
                let least = (from[axis].min(to[axis]) - wide - origin) / step[side];
                let most = (from[axis].max(to[axis]) + wide - origin) / step[side];
                let last = (count - 1) as f32;
                (least <= last && most >= 0.0)
                    .then(|| least.max(0.0).ceil() as usize..=most.min(last).floor() as usize)
            };
            let (Some(columns), Some(rows)) = (span(0, 0, self.columns), span(2, 1, self.rows))
            else {
                continue;
            };
            let along = [
                (to[0] - from[0]) * path.scale[0],
                (to[2] - from[2]) * path.scale[1],
            ];
            let squared = along[0] * along[0] + along[1] * along[1];
            for row in rows {
                for column in columns.clone() {
                    let away = [
                        (column as f32 * step[0] - self.size[0] / 2.0 - from[0]) * path.scale[0],
                        (row as f32 * step[1] - self.size[1] / 2.0 - from[2]) * path.scale[1],
                    ];
                    let share = if squared > 0.0 {
                        ((away[0] * along[0] + away[1] * along[1]) / squared).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let (x, z) = (away[0] - along[0] * share, away[1] - along[1] * share);
                    let distance = x * x + z * z;
                    let kept = &mut nearest[row * self.columns + column];
                    if distance < kept.0 {
                        *kept = (distance, from[1] + (to[1] - from[1]) * share);
                    }
                }
            }
        }
        let unit = self.height / f32::from(u16::MAX);
        let mut changed = false;
        for (stored, (distance, height)) in self.heights.iter_mut().zip(nearest) {
            let beyond = distance.sqrt() - path.half_width;
            if beyond >= path.soft_edge.max(f32::MIN_POSITIVE) {
                continue;
            }
            let share = 1.0 - (beyond / path.soft_edge.max(f32::MIN_POSITIVE)).max(0.0);
            let share = share * share * (3.0 - 2.0 * share);
            let now = f32::from(*stored) * unit;
            let next = now + (height - now) * share;
            let next = (next.clamp(0.0, self.height) / unit).round() as u16;
            changed |= next != *stored;
            *stored = next;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_levels_its_width_and_blends_back_over_its_soft_edge() {
        let mut terrain = Terrain::flat([32.0, 32.0], 8.0, 65, 65).unwrap();
        for (index, height) in terrain.heights.iter_mut().enumerate() {
            *height = 10_000 + (index as u16 % 65) * 300;
        }
        let before = terrain.clone();
        let path = TerrainPath {
            line: vec![[0.0, 1.0, -30.0], [0.0, 5.0, 30.0]],
            half_width: 2.0,
            soft_edge: 3.0,
            scale: [1.0, 1.0],
        };
        assert!(terrain.level_along(&path).unwrap());
        for row in 0..65 {
            let z = row as f32 * 0.5 - 16.0;
            let wanted = 1.0 + 4.0 * (z + 30.0) / 60.0;
            for column in 0..65 {
                let x = column as f32 * 0.5 - 16.0;
                let (now, was) = (
                    terrain.height_at(column, row),
                    before.height_at(column, row),
                );
                if x.abs() <= 2.0 {
                    assert!((now - wanted).abs() < 1e-3, "{x} {z}: {now} {wanted}");
                } else if x.abs() >= 5.0 {
                    assert_eq!(now, was);
                } else {
                    let (low, high) = (was.min(wanted), was.max(wanted));
                    assert!(now >= low - 1e-3 && now <= high + 1e-3);
                }
            }
        }
        // Again changes nothing: the level part is level.
        let once = terrain.clone();
        terrain
            .level_along(&TerrainPath {
                soft_edge: 0.0,
                ..path.clone()
            })
            .unwrap();
        assert_eq!(terrain, once);

        // On a terrain drawn twice as wide the level part covers half as
        // many of its own units.
        let mut wide = before.clone();
        wide.level_along(&TerrainPath {
            scale: [2.0, 1.0],
            soft_edge: 0.0,
            ..path.clone()
        })
        .unwrap();
        let changed = |terrain: &Terrain| {
            (0..65)
                .filter(|&column| terrain.height_at(column, 32) != before.height_at(column, 32))
                .count()
        };
        assert_eq!((changed(&wide), changed(&once)), (5, 19));

        // A line beside the terrain, one above what it can hold, and lines
        // that are not lines.
        let far = TerrainPath {
            line: vec![[100.0, 1.0, 0.0], [120.0, 1.0, 0.0]],
            ..path.clone()
        };
        assert!(!before.clone().level_along(&far).unwrap());
        let mut high = before.clone();
        high.level_along(&TerrainPath {
            line: vec![[0.0, 50.0, -30.0], [0.0, 50.0, 30.0]],
            ..path.clone()
        })
        .unwrap();
        assert_eq!(high.height_at(32, 32), 8.0);
        for line in [vec![], vec![[0.0; 3]], vec![[f32::NAN; 3]; 2]] {
            let bad = TerrainPath {
                line,
                ..path.clone()
            };
            assert!(high.level_along(&bad).is_err());
        }
    }
}
