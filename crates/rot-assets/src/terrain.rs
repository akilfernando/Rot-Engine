//! Terrain height files. A `.terrain` file is a grid of heights that imports
//! as a mesh, so the Mesh Renderer and Mesh collider work on it unchanged.
use serde::{Deserialize, Serialize};

use crate::{compute_mesh_tangents, error, AssetError, Mesh, Texture, TextureFormat, Vertex};

/// Most samples along one side. 257 by 257 is 131,072 triangles.
pub const MAX_TERRAIN_SAMPLES: usize = 257;
/// Largest footprint side and height, and the smallest of each.
pub const TERRAIN_EXTENT: std::ops::RangeInclusive<f32> = 0.01..=10_000.0;

const FORMAT: &str = "rot-terrain";
const VERSION: u32 = 1;

/// A grid of heights over a rectangle centred on the origin.
#[derive(Clone, Debug, PartialEq)]
pub struct Terrain {
    /// Footprint along X and Z.
    pub size: [f32; 2],
    /// World height of the largest stored value.
    pub height: f32,
    /// Samples along X.
    pub columns: usize,
    /// Samples along Z. Row 0 lies at -Z.
    pub rows: usize,
    /// `columns * rows` samples, row by row.
    pub heights: Vec<u16>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: String,
    version: u32,
    size: [f32; 2],
    height: f32,
    columns: usize,
    rows: usize,
    heights: String,
}

impl Terrain {
    pub fn validate(&self) -> Result<(), AssetError> {
        let samples = 2..=MAX_TERRAIN_SAMPLES;
        if !samples.contains(&self.columns) || !samples.contains(&self.rows) {
            return Err(error(format!(
                "terrain columns and rows must each be 2..={MAX_TERRAIN_SAMPLES}"
            )));
        }
        if !self.size.iter().all(|side| TERRAIN_EXTENT.contains(side))
            || !TERRAIN_EXTENT.contains(&self.height)
        {
            return Err(error(
                "terrain size and height must be finite in 0.01..=10000",
            ));
        }
        if self.heights.len() != self.columns * self.rows {
            return Err(error(format!(
                "terrain heights hold {} samples; {} columns by {} rows need {}",
                self.heights.len(),
                self.columns,
                self.rows,
                self.columns * self.rows
            )));
        }
        Ok(())
    }

    /// Read a `.terrain` file.
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        let file: File = serde_json::from_slice(bytes)
            .map_err(|e| error(format!("terrain file is not valid: {e}")))?;
        if file.format != FORMAT || file.version != VERSION {
            return Err(error(format!(
                "unsupported terrain format/version; expected {FORMAT} version {VERSION}"
            )));
        }
        let packed = decode_base64(&file.heights)?;
        let (pairs, rest) = packed.as_chunks::<2>();
        if !rest.is_empty() {
            return Err(error("terrain heights must be whole 16-bit samples"));
        }
        let terrain = Self {
            size: file.size,
            height: file.height,
            columns: file.columns,
            rows: file.rows,
            heights: pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect(),
        };
        terrain.validate()?;
        Ok(terrain)
    }

    /// Write a `.terrain` file.
    pub fn to_bytes(&self) -> Result<Vec<u8>, AssetError> {
        self.validate()?;
        let packed: Vec<u8> = self
            .heights
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let mut bytes = serde_json::to_vec_pretty(&File {
            format: FORMAT.into(),
            version: VERSION,
            size: self.size,
            height: self.height,
            columns: self.columns,
            rows: self.rows,
            heights: encode_base64(&packed),
        })
        .map_err(|e| error(e.to_string()))?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// World height of one sample.
    pub fn height_at(&self, column: usize, row: usize) -> f32 {
        f32::from(self.heights[row * self.columns + column]) / f32::from(u16::MAX) * self.height
    }

    /// The grid as a mesh: Y up from 0 to `height`, smooth normals, UVs
    /// across the whole footprint with the first row at the top of a texture.
    pub fn to_mesh(&self) -> Result<Mesh, AssetError> {
        self.validate()?;
        let (columns, rows) = (self.columns, self.rows);
        let step = [
            self.size[0] / (columns - 1) as f32,
            self.size[1] / (rows - 1) as f32,
        ];
        let mut vertices = Vec::with_capacity(columns * rows);
        let mut texcoords = Vec::with_capacity(columns * rows);
        for row in 0..rows {
            for column in 0..columns {
                // Central differences, one-sided at the edges.
                let (west, east) = (column.saturating_sub(1), (column + 1).min(columns - 1));
                let (north, south) = (row.saturating_sub(1), (row + 1).min(rows - 1));
                let slope_x = (self.height_at(east, row) - self.height_at(west, row))
                    / ((east - west) as f32 * step[0]);
                let slope_z = (self.height_at(column, south) - self.height_at(column, north))
                    / ((south - north) as f32 * step[1]);
                let length = (slope_x * slope_x + 1.0 + slope_z * slope_z).sqrt();
                vertices.push(Vertex {
                    position: [
                        column as f32 * step[0] - self.size[0] / 2.0,
                        self.height_at(column, row),
                        row as f32 * step[1] - self.size[1] / 2.0,
                    ],
                    normal: [-slope_x / length, 1.0 / length, -slope_z / length],
                });
                texcoords.push([
                    column as f32 / (columns - 1) as f32,
                    1.0 - row as f32 / (rows - 1) as f32,
                ]);
            }
        }
        let mut indices = Vec::with_capacity((columns - 1) * (rows - 1) * 6);
        for row in 0..rows - 1 {
            for column in 0..columns - 1 {
                let here = (row * columns + column) as u32;
                let (east, south) = (here + 1, here + columns as u32);
                indices.extend([here, south, east, east, south, south + 1]);
            }
        }
        let tangents = compute_mesh_tangents(&vertices, &indices, &texcoords);
        Ok(Mesh {
            vertices,
            indices,
            texcoords: Some(texcoords),
            tangents: Some(tangents),
            skin_joints: None,
            skin_weights: None,
            colors: None,
        })
    }

    /// Heights from an image: its red (or only) channel, resampled with
    /// bilinear filtering to `columns` by `rows`. The image's top row becomes
    /// row 0.
    pub fn from_texture(
        texture: &Texture,
        size: [f32; 2],
        height: f32,
        columns: usize,
        rows: usize,
    ) -> Result<Self, AssetError> {
        let stride = match texture.format {
            TextureFormat::R8Unorm => 1,
            TextureFormat::Rgba8Srgb | TextureFormat::Rgba8Unorm => 4,
            _ => {
                return Err(error(
                    "a terrain needs an 8-bit image: PNG, JPEG or TGA, not HDR or compressed",
                ))
            }
        };
        let mip = texture
            .mips
            .first()
            .ok_or_else(|| error("the image has no pixels"))?;
        let (width, tall) = (mip.width as usize, mip.height as usize);
        if width == 0 || tall == 0 || mip.bytes.len() < width * tall * stride {
            return Err(error("the image has no pixels"));
        }
        let pixel = |x: usize, y: usize| f32::from(mip.bytes[(y * width + x) * stride]);
        let mut heights = Vec::with_capacity(columns.saturating_mul(rows));
        if (2..=MAX_TERRAIN_SAMPLES).contains(&columns) && (2..=MAX_TERRAIN_SAMPLES).contains(&rows)
        {
            for row in 0..rows {
                let v = row as f32 / (rows - 1) as f32 * (tall - 1) as f32;
                let (y0, fy) = ((v.floor() as usize).min(tall - 1), v.fract());
                let y1 = (y0 + 1).min(tall - 1);
                for column in 0..columns {
                    let u = column as f32 / (columns - 1) as f32 * (width - 1) as f32;
                    let (x0, fx) = ((u.floor() as usize).min(width - 1), u.fract());
                    let x1 = (x0 + 1).min(width - 1);
                    let top = pixel(x0, y0) + (pixel(x1, y0) - pixel(x0, y0)) * fx;
                    let bottom = pixel(x0, y1) + (pixel(x1, y1) - pixel(x0, y1)) * fx;
                    let value = (top + (bottom - top) * fy) / 255.0;
                    heights.push((value * f32::from(u16::MAX)).round() as u16);
                }
            }
        }
        let terrain = Self {
            size,
            height,
            columns,
            rows,
            heights,
        };
        terrain.validate()?;
        Ok(terrain)
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = u32::from(chunk[0]) << 16
            | u32::from(*chunk.get(1).unwrap_or(&0)) << 8
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if index <= chunk.len() {
                ALPHABET[(word >> shift) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

fn decode_base64(text: &str) -> Result<Vec<u8>, AssetError> {
    let bad = || error("terrain heights are not valid base64");
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err(bad());
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let last = bytes.len() / 4;
    for (number, chunk) in bytes.chunks(4).enumerate() {
        let padding = chunk.iter().rev().take_while(|&&byte| byte == b'=').count();
        if padding > 2 || (padding > 0 && number + 1 != last) {
            return Err(bad());
        }
        let mut word = 0u32;
        for &byte in &chunk[..4 - padding] {
            let value = ALPHABET.iter().position(|&c| c == byte).ok_or_else(bad)?;
            word = word << 6 | value as u32;
        }
        word <<= 6 * padding as u32;
        out.extend(&word.to_be_bytes()[1..4 - padding]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TextureMip, TextureRole, MAX_TRIANGLES};

    fn ramp() -> Terrain {
        // Rises along +X from 0 to the full height; flat along Z.
        Terrain {
            size: [4.0, 2.0],
            height: 2.0,
            columns: 3,
            rows: 3,
            heights: [0, u16::MAX / 2 + 1, u16::MAX].repeat(3),
        }
    }

    #[test]
    fn a_small_grid_becomes_the_expected_mesh() {
        let mesh = ramp().to_mesh().unwrap();
        let positions: Vec<_> = mesh.vertices.iter().map(|v| v.position).collect();
        assert_eq!(positions[0], [-2.0, 0.0, -1.0]);
        assert_eq!(positions[2], [2.0, 2.0, -1.0]);
        assert_eq!(positions[6], [-2.0, 0.0, 1.0]);
        assert!((positions[4][1] - 1.0).abs() < 1e-4 && positions[4][0] == 0.0);
        assert_eq!(
            mesh.indices,
            [0, 3, 1, 1, 3, 4, 1, 4, 2, 2, 4, 5, 3, 6, 4, 4, 6, 7, 4, 7, 5, 5, 7, 8]
        );
        // Every triangle faces up.
        for triangle in mesh.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| positions[triangle[i] as usize]);
            let (u, v) = (
                [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
            );
            assert!(u[2] * v[0] - u[0] * v[2] > 0.0, "{triangle:?}");
        }
        // A rise of 2 over a run of 4: the normal leans back along -X.
        for vertex in &mesh.vertices {
            let n = vertex.normal;
            assert!(
                (n[0] + 0.4472).abs() < 1e-3 && (n[1] - 0.8944).abs() < 1e-3,
                "{n:?}"
            );
            assert_eq!(n[2], 0.0);
        }
        let uvs = mesh.texcoords.as_ref().unwrap();
        assert_eq!(
            (uvs[0], uvs[2], uvs[6], uvs[8]),
            ([0.0, 1.0], [1.0, 1.0], [0.0, 0.0], [1.0, 0.0])
        );
        assert!(mesh.has_complete_tangents());
    }

    #[test]
    fn files_round_trip_and_bad_files_are_refused() {
        let terrain = ramp();
        let bytes = terrain.to_bytes().unwrap();
        assert_eq!(Terrain::parse(&bytes).unwrap(), terrain);
        let text = String::from_utf8(bytes).unwrap();
        for (from, to) in [
            ("\"rot-terrain\"", "\"rot-land\""),
            ("\"version\": 1", "\"version\": 2"),
            ("\"columns\": 3", "\"columns\": 4"),
            ("\"columns\": 3", "\"columns\": 1"),
            ("\"rows\": 3", "\"rows\": 258"),
            ("\"height\": 2.0", "\"height\": 0.0"),
            ("\"height\": 2.0", "\"height\": 10001.0"),
            ("\"height\": 2.0", "\"height\": 2.0, \"holes\": []"),
            ("AAAA", "AA*A"),
            ("AAAA", "AAA"),
            ("AAAA", "AA==AAAA"),
        ] {
            let broken = text.replacen(from, to, 1);
            assert_ne!(broken, text, "{from}");
            assert!(Terrain::parse(broken.as_bytes()).is_err(), "{from} -> {to}");
        }
        assert!(Terrain::parse(b"{").is_err());
        for bad in [f32::NAN, f32::INFINITY, -1.0] {
            let mut odd = ramp();
            odd.size[0] = bad;
            assert!(odd.to_bytes().is_err() && odd.to_mesh().is_err());
        }
        // Every length of data survives the base64 round trip.
        for length in 0..9 {
            let data: Vec<u8> = (0..length).map(|i| 247 + i).collect();
            assert_eq!(decode_base64(&encode_base64(&data)).unwrap(), data);
        }
        assert_eq!(encode_base64(b"rot"), "cm90");
        assert_eq!(encode_base64(b"ro"), "cm8=");
    }

    #[test]
    fn the_largest_grid_stays_within_the_mesh_limit() {
        let side = MAX_TERRAIN_SAMPLES;
        let terrain = Terrain {
            size: [64.0, 64.0],
            height: 8.0,
            columns: side,
            rows: side,
            heights: vec![0; side * side],
        };
        let mesh = terrain.to_mesh().unwrap();
        assert_eq!(mesh.indices.len() / 3, 131_072);
        assert!(mesh.indices.len() / 3 <= MAX_TRIANGLES);
        assert!(mesh.vertices.iter().all(|v| v.normal == [0.0, 1.0, 0.0]));
    }

    #[test]
    #[ignore = "release timing: parse and mesh the largest terrain"]
    fn bench_largest_terrain_import() {
        let side = MAX_TERRAIN_SAMPLES;
        let terrain = Terrain {
            size: [256.0, 256.0],
            height: 40.0,
            columns: side,
            rows: side,
            heights: (0..side * side)
                .map(|index| ((index % side) * 200 + (index / side) * 50) as u16)
                .collect(),
        };
        let bytes = terrain.to_bytes().unwrap();
        let mut samples = Vec::new();
        for _ in 0..20 {
            let start = std::time::Instant::now();
            let mesh = Terrain::parse(&bytes).unwrap().to_mesh().unwrap();
            samples.push(start.elapsed().as_secs_f64() * 1_000.0);
            assert_eq!(mesh.vertices.len(), side * side);
        }
        samples.sort_by(f64::total_cmp);
        println!(
            "terrain import: {} KiB file, 257 by 257, parse and mesh median {:.2} ms, worst {:.2} ms",
            bytes.len() / 1024,
            samples[10],
            samples[19]
        );
    }

    #[test]
    fn heights_come_from_an_image_with_its_top_row_first() {
        let image = |format, bytes: Vec<u8>| Texture {
            role: TextureRole::BaseColor,
            format,
            width: 2,
            height: 2,
            mips: vec![TextureMip {
                width: 2,
                height: 2,
                bytes,
            }],
        };
        // Top row black to white, bottom row white.
        let gray = image(TextureFormat::R8Unorm, vec![0, 255, 255, 255]);
        let terrain = Terrain::from_texture(&gray, [8.0, 8.0], 4.0, 3, 2).unwrap();
        assert_eq!(
            terrain.heights,
            [0, 32768, 65535, 65535, 65535, 65535],
            "bilinear along the top row"
        );
        assert_eq!(terrain.height_at(2, 0), 4.0);
        // Colour images use red.
        let colour = image(
            TextureFormat::Rgba8Srgb,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 51, 9, 9, 255,
            ],
        );
        let red = Terrain::from_texture(&colour, [8.0, 8.0], 4.0, 2, 2).unwrap();
        assert_eq!(red.heights, [65535, 0, 0, 13107]);
        assert!(Terrain::from_texture(&gray, [8.0, 8.0], 4.0, 1, 2).is_err());
        assert!(Terrain::from_texture(&gray, [8.0, 8.0], 4.0, 2, 258).is_err());
        let hdr = image(TextureFormat::Rgba16Float, vec![0; 32]);
        assert!(Terrain::from_texture(&hdr, [8.0, 8.0], 4.0, 2, 2).is_err());
    }
}

#[cfg(test)]
mod store_tests {
    use super::*;
    use crate::{AssetKind, AssetStore};

    #[test]
    fn a_terrain_file_imports_reimports_and_reopens_as_a_mesh() {
        let root = tempfile::tempdir().unwrap();
        let mut terrain = Terrain {
            size: [8.0, 8.0],
            height: 2.0,
            columns: 5,
            rows: 5,
            heights: vec![0; 25],
        };
        let path = root.path().join("Hills.terrain");
        std::fs::write(&path, terrain.to_bytes().unwrap()).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let info = store.import("hills", "Hills.terrain").unwrap();
        assert_eq!(info.kind, AssetKind::Mesh);
        let flat = store.mesh_snapshots()["hills"].clone();
        assert_eq!((flat.vertices.len(), flat.indices.len()), (25, 96));
        assert!(flat.vertices.iter().all(|vertex| vertex.position[1] == 0.0));

        // An edited file takes effect on Reimport under the same ID.
        terrain.heights[12] = u16::MAX;
        std::fs::write(&path, terrain.to_bytes().unwrap()).unwrap();
        store.refresh("hills").unwrap();
        let peaked = store.mesh_snapshots()["hills"].clone();
        assert_eq!(peaked.vertices[12].position, [0.0, 2.0, 0.0]);
        drop(store);
        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.mesh_snapshots()["hills"], peaked);

        // A build packages the same mesh, and so does a second, cached build.
        let export = reopened
            .export_snapshot(&std::collections::BTreeSet::from(["hills".into()]))
            .unwrap();
        let policy = reopened
            .asset_info("hills")
            .unwrap()
            .mesh_normal_policy
            .unwrap();
        let cache = crate::cook_cache::CookCache(root.path());
        for _ in 0..2 {
            let mut packaged = Vec::new();
            export
                .read_verified_build_payloads(&cache, |_, payload| {
                    let crate::ExportPayload::Bytes(bytes) = payload else {
                        unreachable!()
                    };
                    packaged = bytes;
                    Ok(())
                })
                .unwrap();
            assert_eq!(
                crate::decode_packaged_mesh(&packaged, policy).unwrap(),
                *peaked
            );
        }

        // A broken file is refused and the last good mesh stays.
        std::fs::write(&path, b"{\"format\":\"rot-terrain\"}").unwrap();
        let mut store = reopened;
        assert!(store.refresh("hills").is_err());
        assert_eq!(store.mesh_snapshots()["hills"], peaked);
    }
}
