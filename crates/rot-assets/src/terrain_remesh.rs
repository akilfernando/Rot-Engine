//! The mesh of a terrain after a small change: only the rows it touched are
//! worked out again, so a brush keeps up on a large terrain. The result is
//! the one `Terrain::to_mesh` gives, to the last bit.
use std::ops::Range;

use super::Terrain;
use crate::{compute_mesh_tangents, AssetError, Mesh};

impl Terrain {
    /// `mesh`, which `before` gave, brought up to this terrain.
    pub fn remesh(&self, before: &Self, mut mesh: Mesh) -> Result<Mesh, AssetError> {
        let samples = self.columns * self.rows;
        if (self.size, self.height, self.columns, self.rows)
            != (before.size, before.height, before.columns, before.rows)
            || mesh.vertices.len() != samples
        {
            return self.to_mesh();
        }
        self.validate()?;
        let (Some(texcoords), Some(tangents)) = (&mesh.texcoords, &mut mesh.tangents) else {
            return self.to_mesh();
        };
        if let Some(changed) = self.changed_rows(before) {
            // A slope reads the rows beside it, and a tangent the slope of
            // its own row and the heights beside that.
            let near = self.beside(&changed);
            for row in near.clone() {
                for column in 0..self.columns {
                    mesh.vertices[row * self.columns + column] = self.vertex(column, row);
                }
            }
            // A strip with one more row on each side has every triangle that
            // touches the rows wanted, in the order the whole grid has them.
            let strip = self.beside(&near);
            let part = strip.start * self.columns..strip.end * self.columns;
            let made = compute_mesh_tangents(
                &mesh.vertices[part.clone()],
                &self.grid_indices(strip.len()),
                &texcoords[part],
            );
            let skipped = (near.start - strip.start) * self.columns;
            let wanted = near.len() * self.columns;
            tangents[near.start * self.columns..][..wanted]
                .copy_from_slice(&made[skipped..][..wanted]);
        }
        if self.holes != before.holes {
            mesh.indices = self.indices();
        }
        if self.weights != before.weights {
            mesh.colors = self.colors();
        }
        Ok(mesh)
    }

    /// From the first to after the last row with another height.
    fn changed_rows(&self, before: &Self) -> Option<Range<usize>> {
        let differs = |&row: &usize| {
            let row = row * self.columns..(row + 1) * self.columns;
            self.heights[row.clone()] != before.heights[row]
        };
        let first = (0..self.rows).find(differs)?;
        let last = (first..self.rows).rev().find(differs)?;
        Some(first..last + 1)
    }

    /// Some rows and the one on each side of them.
    fn beside(&self, rows: &Range<usize>) -> Range<usize> {
        rows.start.saturating_sub(1)..(rows.end + 1).min(self.rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TerrainBrush, TerrainBrushMode, TerrainErosion, TerrainNoise};

    #[test]
    fn a_stamp_gives_the_mesh_the_whole_terrain_would() {
        let mut terrain = Terrain::flat([40.0, 30.0], 8.0, 81, 61).unwrap();
        for (index, height) in terrain.heights.iter_mut().enumerate() {
            *height = (index * index % 9_973) as u16 * 3;
        }
        let mut mesh = terrain.to_mesh().unwrap();
        let stamp = |mode, center, radius| TerrainBrush {
            mode,
            center,
            radius,
            strength: 0.7,
            height: 3.0,
        };
        let paint = TerrainBrushMode::Paint { layer: 2 };
        let cut = TerrainBrushMode::Hole { fill: false };
        let fill = TerrainBrushMode::Hole { fill: true };
        for brush in [
            stamp(TerrainBrushMode::Raise, [0.0, 0.0], 4.0),
            stamp(TerrainBrushMode::Lower, [-20.0, -15.0], 3.0),
            stamp(TerrainBrushMode::Smooth, [20.0, 15.0], 3.0),
            stamp(TerrainBrushMode::Flatten, [5.0, -15.0], 0.6),
            stamp(paint, [3.0, 3.0], 5.0),
            stamp(cut, [1.0, 1.0], 2.0),
            stamp(
                TerrainBrushMode::Noise(TerrainNoise::DEFAULT),
                [0.0, 14.0],
                4.0,
            ),
            stamp(
                TerrainBrushMode::Erode(TerrainErosion::DEFAULT),
                [0.0, 0.0],
                90.0,
            ),
            stamp(fill, [1.0, 1.0], 3.0),
        ] {
            let before = terrain.clone();
            assert!(terrain.sculpt(&brush).unwrap(), "{:?}", brush.mode);
            let whole = terrain.to_mesh().unwrap();
            assert_ne!(mesh, whole);
            mesh = terrain.remesh(&before, mesh).unwrap();
            assert!(mesh == whole, "{:?}", brush.mode);
        }
        // Another grid, or a mesh that is none of its own: from the start.
        let other = Terrain::flat([40.0, 30.0], 8.0, 41, 31).unwrap();
        let made = other.remesh(&terrain, mesh).unwrap();
        assert_eq!(made, other.to_mesh().unwrap());
    }

    #[test]
    #[ignore = "release timing: one stamp of a brush on the largest terrain"]
    fn bench_largest_terrain_stamp() {
        let side = crate::MAX_TERRAIN_SAMPLES;
        let mut terrain = Terrain::flat([512.0; 2], 60.0, side, side).unwrap();
        terrain.weights = Some(vec![[40, 0, 0]; side * side]);
        let mut mesh = std::sync::Arc::new(terrain.to_mesh().unwrap());
        let (mut stamps, mut wholes) = (Vec::new(), Vec::new());
        for at in 0..30 {
            let brush = TerrainBrush {
                mode: TerrainBrushMode::Raise,
                center: [at as f32 * 4.0 - 60.0, 0.0],
                radius: 16.0,
                strength: 0.5,
                height: 0.0,
            };
            let start = std::time::Instant::now();
            let before = terrain.clone();
            terrain.sculpt(&brush).unwrap();
            // The view still holds the last mesh, so it is copied.
            mesh = std::sync::Arc::new(terrain.remesh(&before, (*mesh).clone()).unwrap());
            stamps.push(start.elapsed().as_secs_f64() * 1_000.0);
            let start = std::time::Instant::now();
            assert_eq!(terrain.to_mesh().unwrap().vertices.len(), side * side);
            wholes.push(start.elapsed().as_secs_f64() * 1_000.0);
        }
        for times in [&mut stamps, &mut wholes] {
            times.sort_by(f64::total_cmp);
        }
        println!(
            "terrain stamp at {side} by {side}: median {:.1} ms, worst {:.1} ms; the whole mesh {:.1} ms",
            stamps[15], stamps[29], wholes[15]
        );
    }
}
