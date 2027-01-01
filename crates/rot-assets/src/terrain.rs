//! Terrain height files. A `.terrain` file is a grid of heights that imports
//! as a mesh, so the Mesh Renderer and Mesh collider work on it unchanged.
use std::io::Write as _;

use serde::{Deserialize, Serialize};

use crate::{
    compute_mesh_tangents, error, AssetError, AssetStore, Mesh, Texture, TextureFormat, Vertex,
};

/// Most samples along one side. 513 by 513 is 524,288 triangles, as many as a
/// mesh may have.
pub const MAX_TERRAIN_SAMPLES: usize = 513;
/// Largest footprint side and height, and the smallest of each.
pub const TERRAIN_EXTENT: std::ops::RangeInclusive<f32> = 0.01..=10_000.0;
/// Most stamps one brush stroke holds.
pub const MAX_TERRAIN_STROKE: usize = 256;

const FORMAT: &str = "rot-terrain";
const VERSION: u32 = 1;
/// The version of a file with a hole in it. A terrain without one is
/// written as version 1, byte for byte as before holes existed.
const HOLES_VERSION: u32 = 2;

#[path = "terrain_shape.rs"]
mod shape;
pub use shape::{
    ShapedTerrain, TerrainErosion, TerrainJoin, TerrainNoise, TerrainPaintRules, TerrainPicture,
    TerrainProgress, TerrainShape, TerrainStamp, MAX_TERRAIN_EROSION_PASSES,
};

#[path = "terrain_holes.rs"]
mod holes;
#[path = "terrain_join.rs"]
mod join;
#[path = "terrain_remesh.rs"]
mod remesh;
#[path = "terrain_resample.rs"]
mod resample;
pub use join::{TerrainNeighbor, TerrainSide};
pub use resample::terrain_sample_counts;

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
    /// Painted ground layers, one entry per sample in the same order: the
    /// share of layers 1 to 3 out of 255. The base layer gets the rest.
    /// `None` is all base.
    pub weights: Option<Vec<[u8; 3]>>,
    /// Whether each grid square is cut out, `(columns - 1) * (rows - 1)` of
    /// them row by row. `None` is ground everywhere; a mask holds at least
    /// one hole and one square of ground.
    pub holes: Option<Vec<bool>>,
}

/// What every version of the file holds, read first so a newer file is
/// refused by its version and not by a field this build does not know.
#[derive(Deserialize)]
struct Header {
    format: String,
    version: u32,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    weights: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    holes: Option<String>,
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
        if let Some(weights) = &self.weights {
            if weights.len() != self.heights.len() {
                return Err(error(format!(
                    "terrain weights hold {} samples; the heights hold {}",
                    weights.len(),
                    self.heights.len()
                )));
            }
            if weights
                .iter()
                .any(|share| share.iter().map(|&w| u16::from(w)).sum::<u16>() > 255)
            {
                return Err(error(
                    "terrain layer weights at one sample must sum to at most 255",
                ));
            }
        }
        self.validate_holes()
    }

    /// Read a `.terrain` file.
    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        let invalid = |e| error(format!("terrain file is not valid: {e}"));
        let header: Header = serde_json::from_slice(bytes).map_err(invalid)?;
        if header.format != FORMAT || !(VERSION..=HOLES_VERSION).contains(&header.version) {
            return Err(error(format!(
                "unsupported terrain format/version; expected {FORMAT} version {VERSION} or {HOLES_VERSION}"
            )));
        }
        let file: File = serde_json::from_slice(bytes).map_err(invalid)?;
        if (file.version == HOLES_VERSION) != file.holes.is_some() {
            return Err(error(format!(
                "a terrain file with holes is version {HOLES_VERSION}; one without is version {VERSION}"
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
            weights: match &file.weights {
                Some(text) => {
                    let packed = decode_base64(text)?;
                    let (triples, rest) = packed.as_chunks::<3>();
                    if !rest.is_empty() {
                        return Err(error("terrain weights must be three bytes per sample"));
                    }
                    Some(triples.to_vec())
                }
                None => None,
            },
            holes: match &file.holes {
                Some(text) => Some(holes::unpack(
                    &decode_base64(text)?,
                    file.columns
                        .saturating_sub(1)
                        .saturating_mul(file.rows.saturating_sub(1)),
                )?),
                None => None,
            },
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
            version: if self.holes.is_some() {
                HOLES_VERSION
            } else {
                VERSION
            },
            size: self.size,
            height: self.height,
            columns: self.columns,
            rows: self.rows,
            heights: encode_base64(&packed),
            weights: self
                .weights
                .as_ref()
                .map(|weights| encode_base64(weights.as_flattened())),
            holes: self
                .holes
                .as_ref()
                .map(|holes| encode_base64(&holes::pack(holes))),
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
    /// A hole leaves out its square's two triangles and nothing else: every
    /// sample stays a vertex with the normal, tangent and paint it had.
    pub fn to_mesh(&self) -> Result<Mesh, AssetError> {
        self.validate()?;
        let (columns, rows) = (self.columns, self.rows);
        let mut vertices = Vec::with_capacity(columns * rows);
        let mut texcoords = Vec::with_capacity(columns * rows);
        for row in 0..rows {
            for column in 0..columns {
                vertices.push(self.vertex(column, row));
                texcoords.push([
                    column as f32 / (columns - 1) as f32,
                    1.0 - row as f32 / (rows - 1) as f32,
                ]);
            }
        }
        let tangents = compute_mesh_tangents(&vertices, &self.grid_indices(rows), &texcoords);
        Ok(Mesh {
            vertices,
            indices: self.indices(),
            texcoords: Some(texcoords),
            tangents: Some(tangents),
            skin_joints: None,
            skin_weights: None,
            colors: self.colors(),
            shapes: Vec::new(),
            terrain: true,
        })
    }

    /// One sample of the mesh: central differences for the normal, one-sided
    /// at the edges.
    fn vertex(&self, column: usize, row: usize) -> Vertex {
        let (columns, rows) = (self.columns, self.rows);
        let step = self.step();
        let (west, east) = (column.saturating_sub(1), (column + 1).min(columns - 1));
        let (north, south) = (row.saturating_sub(1), (row + 1).min(rows - 1));
        let slope_x = (self.height_at(east, row) - self.height_at(west, row))
            / ((east - west) as f32 * step[0]);
        let slope_z = (self.height_at(column, south) - self.height_at(column, north))
            / ((south - north) as f32 * step[1]);
        let length = (slope_x * slope_x + 1.0 + slope_z * slope_z).sqrt();
        Vertex {
            position: [
                column as f32 * step[0] - self.size[0] / 2.0,
                self.height_at(column, row),
                row as f32 * step[1] - self.size[1] / 2.0,
            ],
            normal: [-slope_x / length, 1.0 / length, -slope_z / length],
        }
    }

    /// Two triangles for every square of the first `rows` rows of samples,
    /// holes included.
    fn grid_indices(&self, rows: usize) -> Vec<u32> {
        let columns = self.columns;
        let mut indices = Vec::with_capacity((columns - 1) * (rows - 1) * 6);
        for row in 0..rows - 1 {
            for column in 0..columns - 1 {
                let here = (row * columns + column) as u32;
                let (east, south) = (here + 1, here + columns as u32);
                indices.extend([here, south, east, east, south, south + 1]);
            }
        }
        indices
    }

    /// The triangles of the ground, without those of its holes.
    fn indices(&self) -> Vec<u32> {
        let indices = self.grid_indices(self.rows);
        let Some(holes) = &self.holes else {
            return indices;
        };
        let (squares, _) = indices.as_chunks::<6>();
        squares
            .iter()
            .zip(holes)
            .filter(|&(_, &hole)| !hole)
            .flat_map(|(square, _)| *square)
            .collect()
    }

    /// Layer weights ride in the vertex colour: RGB are layers 1 to 3.
    fn colors(&self) -> Option<Vec<[u16; 4]>> {
        Some(
            (self.weights.as_ref()?.iter())
                .map(|share| {
                    let [r, g, b] = share.map(|w| u16::from(w) * 257);
                    [r, g, b, u16::MAX]
                })
                .collect(),
        )
    }

    /// The stored value every sample of a flat terrain starts at: a quarter
    /// of the way up, so Lower has room below the ground.
    pub const FLAT_SAMPLE: u16 = u16::MAX / 4 + 1;

    /// A level terrain ready to sculpt: every sample at [`Self::FLAT_SAMPLE`],
    /// all base layer.
    pub fn flat(
        size: [f32; 2],
        height: f32,
        columns: usize,
        rows: usize,
    ) -> Result<Self, AssetError> {
        let terrain = Self {
            size,
            height,
            columns,
            rows,
            heights: vec![Self::FLAT_SAMPLE; columns.saturating_mul(rows)],
            weights: None,
            holes: None,
        };
        terrain.validate()?;
        Ok(terrain)
    }

    /// World height of a flat terrain's ground, for a terrain `height` high.
    pub fn flat_level(height: f32) -> f32 {
        f32::from(Self::FLAT_SAMPLE) / f32::from(u16::MAX) * height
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
            weights: None,
            holes: None,
        };
        terrain.validate()?;
        Ok(terrain)
    }
}

/// What a brush does to the heights under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TerrainBrushMode {
    /// Lift the centre by `strength` units.
    Raise,
    /// Sink the centre by `strength` units.
    Lower,
    /// Blend each sample toward the mean of its neighbours.
    Smooth,
    /// Blend each sample toward `height`.
    Flatten,
    /// Move each sample's paint toward one ground layer: 0 is the base,
    /// 1 to 3 the material's terrain layers.
    Paint { layer: u8 },
    /// Cut whole grid squares out of the ground, or `fill` them again.
    Hole { fill: bool },
    /// Raise hills of layered noise, up to `strength` units at the centre.
    Noise(TerrainNoise),
    /// Press a grey picture into the ground, `strength` units high. The
    /// picture itself is given beside the brushes.
    Stamp(TerrainStamp),
    /// Wear the ground down by one pass.
    Erode(TerrainErosion),
}

impl TerrainBrushMode {
    /// Every mode; Paint starts on the base layer and Hole cuts.
    pub const ALL: [Self; 9] = [
        Self::Raise,
        Self::Lower,
        Self::Smooth,
        Self::Flatten,
        Self::Paint { layer: 0 },
        Self::Hole { fill: false },
        Self::Noise(TerrainNoise::DEFAULT),
        Self::Stamp(TerrainStamp::DEFAULT),
        Self::Erode(TerrainErosion::DEFAULT),
    ];
    /// Ground layers a terrain can paint, the base included.
    pub const LAYERS: u8 = 4;

    /// The name used in files and by tools.
    pub fn name(self) -> &'static str {
        match self {
            Self::Raise => "raise",
            Self::Lower => "lower",
            Self::Smooth => "smooth",
            Self::Flatten => "flatten",
            Self::Paint { .. } => "paint",
            Self::Hole { fill: false } => "hole",
            Self::Hole { fill: true } => "fill_hole",
            Self::Noise(_) => "noise",
            Self::Stamp(_) => "stamp",
            Self::Erode(_) => "erode",
        }
    }

    /// The mode a name stands for, with the settings it starts with.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .chain([Self::Hole { fill: true }])
            .find(|mode| mode.name() == name)
    }

    /// Whether the mode paints layers instead of moving heights.
    pub fn paints(self) -> bool {
        matches!(self, Self::Paint { .. })
    }

    /// Whether the mode is one of the shapes: noise, a stamp or erosion.
    pub fn shapes(self) -> bool {
        matches!(self, Self::Noise(_) | Self::Stamp(_) | Self::Erode(_))
    }

    /// Whether the mode cuts or fills holes.
    pub fn cuts(self) -> bool {
        matches!(self, Self::Hole { .. })
    }
}

/// One stamp of a round brush, strongest at its centre and fading smoothly
/// to nothing at its rim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainBrush {
    pub mode: TerrainBrushMode,
    /// Where the brush lands, in the terrain's own X and Z.
    pub center: [f32; 2],
    pub radius: f32,
    /// Units of height for Raise, Lower, Noise and Stamp; 0 to 1 for Smooth,
    /// Flatten, Paint and Erode. Hole takes whole squares and does not use it.
    pub strength: f32,
    /// The height Flatten moves toward.
    pub height: f32,
}

impl TerrainBrush {
    pub fn validate(&self) -> Result<(), AssetError> {
        let blend = matches!(
            self.mode,
            TerrainBrushMode::Smooth
                | TerrainBrushMode::Flatten
                | TerrainBrushMode::Paint { .. }
                | TerrainBrushMode::Erode(_)
        );
        if let TerrainBrushMode::Paint { layer } = self.mode {
            if layer >= TerrainBrushMode::LAYERS {
                return Err(error("a terrain paint layer must be 0 to 3"));
            }
        }
        if !self.center.iter().all(|value| value.is_finite())
            || !TERRAIN_EXTENT.contains(&self.radius)
            || !self.strength.is_finite()
            || self.strength <= 0.0
            || self.strength > if blend { 1.0 } else { *TERRAIN_EXTENT.end() }
            || !(0.0..=*TERRAIN_EXTENT.end()).contains(&self.height)
        {
            return Err(error(
                "a terrain brush needs a finite centre, a radius in 0.01..=10000, a strength above 0 (at most 1 for smooth, flatten, paint and erode) and a height in 0..=10000",
            ));
        }
        shape::validate_mode(&self.mode)
    }
}

impl Terrain {
    /// Distance between neighbouring samples along X and Z.
    fn step(&self) -> [f32; 2] {
        [
            self.size[0] / (self.columns - 1) as f32,
            self.size[1] / (self.rows - 1) as f32,
        ]
    }

    fn cell_at_point(&self, x: f32, z: f32) -> Option<(usize, usize, f32, f32)> {
        let step = self.step();
        let u = (x + self.size[0] / 2.0) / step[0];
        let v = (z + self.size[1] / 2.0) / step[1];
        let (last_column, last_row) = ((self.columns - 1) as f32, (self.rows - 1) as f32);
        if !(-self.size[0] / 2.0..=last_column * step[0] - self.size[0] / 2.0).contains(&x)
            || !(-self.size[1] / 2.0..=last_row * step[1] - self.size[1] / 2.0).contains(&z)
        {
            return None;
        }
        let (column, row) = (
            (u.floor() as usize).min(self.columns - 2),
            (v.floor() as usize).min(self.rows - 2),
        );
        Some((
            column,
            row,
            (u - column as f32).clamp(0.0, 1.0),
            (v - row as f32).clamp(0.0, 1.0),
        ))
    }

    /// Smooth height of the ground at a point in the terrain's own X and Z.
    /// The heights go on under a hole; [`Self::ground_at_point`] stops there.
    pub fn height_at_point(&self, x: f32, z: f32) -> Option<f32> {
        let (column, row, fx, fz) = self.cell_at_point(x, z)?;
        let near = self.height_at(column, row)
            + (self.height_at(column + 1, row) - self.height_at(column, row)) * fx;
        let far = self.height_at(column, row + 1)
            + (self.height_at(column + 1, row + 1) - self.height_at(column, row + 1)) * fx;
        Some(near + (far - near) * fz)
    }

    /// Height on the same east-to-south diagonal and triangles as `to_mesh`.
    pub fn mesh_height_at_point(&self, x: f32, z: f32) -> Option<f32> {
        let (column, row, fx, fz) = self.cell_at_point(x, z)?;
        let east = self.height_at(column + 1, row);
        let south = self.height_at(column, row + 1);
        Some(if fx + fz <= 1.0 {
            self.height_at(column, row) * (1.0 - fx - fz) + east * fx + south * fz
        } else {
            self.height_at(column + 1, row + 1) * (fx + fz - 1.0)
                + east * (1.0 - fz)
                + south * (1.0 - fx)
        })
    }

    /// Where a ray first meets the ground, in the terrain's own space. Holes
    /// count as ground here, so a brush can point at one to fill it.
    pub fn ray_hit(&self, origin: [f32; 3], direction: [f32; 3]) -> Option<[f32; 3]> {
        if self.columns < 2
            || self.rows < 2
            || self.heights.len() < self.columns.saturating_mul(self.rows)
            || !self.size.iter().all(|s| s.is_finite() && *s > 0.0)
            || !self.height.is_finite()
            || self.height <= 0.0
        {
            return None;
        }
        if !origin.iter().all(|v| v.is_finite()) || !direction.iter().all(|v| v.is_finite()) {
            return None;
        }
        let origin = origin.map(f64::from);
        let raw_dir = direction.map(f64::from);
        let length =
            (raw_dir[0] * raw_dir[0] + raw_dir[1] * raw_dir[1] + raw_dir[2] * raw_dir[2]).sqrt();
        if !length.is_finite() || length <= f64::from(f32::EPSILON) {
            return None;
        }
        let direction = raw_dir.map(|value| value / length);
        // The part of the ray inside the terrain's box. The box reaches a
        // little under the lowest ground, so a ray onto ground at height 0
        // crosses it inside the box instead of on its bottom face.
        let low = [
            -f64::from(self.size[0]) / 2.0,
            -f64::from(self.height) * 1e-3,
            -f64::from(self.size[1]) / 2.0,
        ];
        let high = [
            f64::from(self.size[0]) / 2.0,
            f64::from(self.height),
            f64::from(self.size[1]) / 2.0,
        ];
        let (mut enter, mut leave) = (0.0f64, f64::INFINITY);
        for axis in 0..3 {
            if direction[axis].abs() <= f64::EPSILON {
                if origin[axis] < low[axis] || origin[axis] > high[axis] {
                    return None;
                }
                continue;
            }
            let a = (low[axis] - origin[axis]) / direction[axis];
            let b = (high[axis] - origin[axis]) / direction[axis];
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
        if !enter.is_finite() || !leave.is_finite() || enter > leave {
            return None;
        }
        let at = |t: f64| [0, 1, 2].map(|axis| origin[axis] + direction[axis] * t);
        let at_f32 = |t: f64| {
            let p = at(t);
            [p[0] as f32, p[1] as f32, p[2] as f32]
        };
        let step_f32 = self.step();
        let clamp_max_x = (((self.columns - 1) as f32) * step_f32[0] - self.size[0] / 2.0)
            .min(self.size[0] / 2.0);
        let clamp_max_z =
            (((self.rows - 1) as f32) * step_f32[1] - self.size[1] / 2.0).min(self.size[1] / 2.0);
        // Negative once the ray is at or under the ground.
        let above = |t: f64| {
            let point = at(t);
            let x = (point[0] as f32).clamp(-self.size[0] / 2.0, clamp_max_x);
            let z = (point[2] as f32).clamp(-self.size[1] / 2.0, clamp_max_z);
            self.height_at_point(x, z)
                .map(|ground| point[1] - f64::from(ground))
        };
        if above(enter)? <= 0.0 {
            // Already under the ground where it enters the box: its side.
            return Some(at_f32(enter));
        }
        let span = leave - enter;
        if span <= 0.0 {
            return None;
        }
        let step_x = f64::from(self.size[0]) / (self.columns - 1) as f64;
        let step_z = f64::from(self.size[1]) / (self.rows - 1) as f64;
        let cell_rate = (direction[0] / step_x).hypot(direction[2] / step_z);
        // Sample at half-cell intervals along the ray's horizontal projection
        // using an integer step count in f64 so distant rays always advance
        // and terminate in at most ~2 * hypot(columns - 1, rows - 1) steps.
        let steps = if cell_rate > 0.0 {
            let max_cells = ((self.columns - 1) as f64).hypot((self.rows - 1) as f64);
            let max_steps = (max_cells * 2.0).ceil().max(1.0) as usize + 1;
            let needed = (span * cell_rate * 2.0).ceil();
            if needed.is_finite() && needed >= 1.0 {
                (needed as usize).clamp(2, max_steps)
            } else {
                1
            }
        } else {
            1
        };
        let mut before = enter;
        for step_idx in 1..=steps {
            let t = if step_idx == steps {
                leave
            } else {
                enter + span * (step_idx as f64 / steps as f64)
            };
            if above(t)? <= 0.0 {
                let mut after = t;
                for _ in 0..40 {
                    let middle = before + (after - before) * 0.5;
                    if middle <= before || middle >= after {
                        break;
                    }
                    if above(middle)? <= 0.0 {
                        after = middle;
                    } else {
                        before = middle;
                    }
                }
                return Some(at_f32(after));
            }
            before = t;
        }
        None
    }

    /// Apply a stroke's stamps in order, 1 to [`MAX_TERRAIN_STROKE`] of them.
    /// Every stamp is checked before any is applied. Returns whether any
    /// stored height or weight changed.
    pub fn sculpt_stroke(&mut self, brushes: &[TerrainBrush]) -> Result<bool, AssetError> {
        self.sculpt_stroke_with(brushes, None)
    }

    /// [`Self::sculpt_stroke`], with the picture its Stamp brushes press.
    pub fn sculpt_stroke_with(
        &mut self,
        brushes: &[TerrainBrush],
        picture: Option<&TerrainPicture>,
    ) -> Result<bool, AssetError> {
        if !(1..=MAX_TERRAIN_STROKE).contains(&brushes.len()) {
            return Err(error(format!(
                "a terrain stroke holds 1 to {MAX_TERRAIN_STROKE} stamps"
            )));
        }
        for brush in brushes {
            brush.validate()?;
        }
        let mut changed = false;
        for brush in brushes {
            changed |= self.sculpt_with(brush, picture)?;
        }
        Ok(changed)
    }

    /// Apply one stamp. Returns whether any stored height or weight changed.
    pub fn sculpt(&mut self, brush: &TerrainBrush) -> Result<bool, AssetError> {
        self.sculpt_with(brush, None)
    }

    /// [`Self::sculpt`], with the picture a Stamp brush presses.
    pub fn sculpt_with(
        &mut self,
        brush: &TerrainBrush,
        picture: Option<&TerrainPicture>,
    ) -> Result<bool, AssetError> {
        self.validate()?;
        brush.validate()?;
        if brush.mode.shapes() {
            return self.shape_stamp(brush, picture);
        }
        if let TerrainBrushMode::Hole { fill } = brush.mode {
            return self.cut(brush, fill);
        }
        let step = self.step();
        let origin = [-self.size[0] / 2.0, -self.size[1] / 2.0];
        let span = |axis: usize, count: usize| {
            let from = ((brush.center[axis] - brush.radius - origin[axis]) / step[axis]).ceil();
            let to = ((brush.center[axis] + brush.radius - origin[axis]) / step[axis]).floor();
            (from.max(0.0) as usize, to.min((count - 1) as f32))
        };
        let ((first_column, last_column), (first_row, last_row)) =
            (span(0, self.columns), span(1, self.rows));
        if last_column < 0.0 || last_row < 0.0 {
            return Ok(false);
        }
        let (last_column, last_row) = (last_column as usize, last_row as usize);
        // Smooth reads its neighbours as they were before this stamp.
        let original = (brush.mode == TerrainBrushMode::Smooth).then(|| self.heights.clone());
        let unit = self.height / f32::from(u16::MAX);
        let samples = self.heights.len();
        let mut weights = match brush.mode {
            TerrainBrushMode::Paint { .. } => {
                Some(self.weights.take().unwrap_or_else(|| vec![[0; 3]; samples]))
            }
            _ => None,
        };
        let mut changed = false;
        for row in first_row..=last_row {
            for column in first_column..=last_column {
                let dx = origin[0] + column as f32 * step[0] - brush.center[0];
                let dz = origin[1] + row as f32 * step[1] - brush.center[1];
                let distance = dx.hypot(dz);
                if distance >= brush.radius {
                    continue;
                }
                let weight = 0.5 * (1.0 + (std::f32::consts::PI * distance / brush.radius).cos());
                let index = row * self.columns + column;
                let now = f32::from(self.heights[index]) * unit;
                let next = match brush.mode {
                    TerrainBrushMode::Raise => now + brush.strength * weight,
                    TerrainBrushMode::Lower => now - brush.strength * weight,
                    TerrainBrushMode::Flatten => {
                        now + (brush.height - now) * brush.strength * weight
                    }
                    TerrainBrushMode::Smooth => {
                        let original = original.as_ref().expect("cloned for smooth");
                        let (mut total, mut count) = (0.0f32, 0.0f32);
                        for near_row in row.saturating_sub(1)..=(row + 1).min(self.rows - 1) {
                            for near_column in
                                column.saturating_sub(1)..=(column + 1).min(self.columns - 1)
                            {
                                total += f32::from(original[near_row * self.columns + near_column]);
                                count += 1.0;
                            }
                        }
                        now + (total / count * unit - now) * brush.strength * weight
                    }
                    TerrainBrushMode::Paint { layer } => {
                        let share = &mut weights.as_mut().expect("taken for paint")[index];
                        let painted = paint_share(*share, layer, brush.strength * weight);
                        changed |= painted != *share;
                        *share = painted;
                        continue;
                    }
                    TerrainBrushMode::Hole { .. }
                    | TerrainBrushMode::Noise(_)
                    | TerrainBrushMode::Stamp(_)
                    | TerrainBrushMode::Erode(_) => unreachable!("done above"),
                };
                let stored = (next.clamp(0.0, self.height) / unit).round() as u16;
                changed |= stored != self.heights[index];
                self.heights[index] = stored;
            }
        }
        if let Some(weights) = weights {
            // Ground that is all base again keeps no weights, so the file
            // reads as it did before any paint.
            self.weights = weights
                .iter()
                .any(|share| *share != [0; 3])
                .then_some(weights);
        }
        Ok(changed)
    }
}

/// Move one sample's layer shares toward `layer` by `amount` (0 to 1): every
/// share, the base's included, blends toward 1 for that layer and 0 for the
/// others, so the three stored shares keep summing to at most 255.
fn paint_share(share: [u8; 3], layer: u8, amount: f32) -> [u8; 3] {
    let mut next = [0u8; 3];
    for (index, value) in share.into_iter().enumerate() {
        let target = if usize::from(layer) == index + 1 {
            255.0
        } else {
            0.0
        };
        let now = f32::from(value);
        let moved = now + (target - now) * amount;
        // Round toward the target so a full stamp always arrives.
        next[index] = if target > now {
            moved.ceil()
        } else {
            moved.floor()
        }
        .clamp(0.0, 255.0) as u8;
    }
    // Rounding up one share can overshoot by a unit; take it from the largest
    // other share.
    while next.iter().map(|&w| u16::from(w)).sum::<u16>() > 255 {
        let (index, _) = next
            .iter()
            .enumerate()
            .filter(|(index, _)| usize::from(layer) != index + 1)
            .max_by_key(|(_, &w)| w)
            .expect("two other shares");
        next[index] -= 1;
    }
    next
}

/// Largest `.terrain` file read back for sculpting.
const MAX_TERRAIN_BYTES: usize = crate::MAX_SOURCE_BYTES;

/// Check that a path names a `.terrain` file in Assets.
fn check_terrain_source(source: &str) -> Result<(), AssetError> {
    if !source.starts_with("Assets/")
        || !source.ends_with(".terrain")
        || source.split('/').any(|part| part.starts_with('.'))
    {
        return Err(error("Choose a .terrain file in Assets."));
    }
    Ok(())
}

fn terrain_path(
    project_root: &std::path::Path,
    source: &str,
) -> Result<std::path::PathBuf, AssetError> {
    check_terrain_source(source)?;
    let root = std::fs::canonicalize(project_root)?;
    crate::confined_path(&root, source, false)
}

/// Where a new `.terrain` file goes. Its folder must exist.
fn new_terrain_path(
    root: &std::path::Path,
    source: &str,
) -> Result<std::path::PathBuf, AssetError> {
    check_terrain_source(source)?;
    crate::confined_path(root, source, true)
}

/// Read a project's `.terrain` source: the terrain and the bytes it came from.
pub fn read_project_terrain(
    project_root: &std::path::Path,
    source: &str,
) -> Result<(Terrain, Vec<u8>), AssetError> {
    let path = terrain_path(project_root, source)?;
    let bytes = crate::read_bounded(&path, MAX_TERRAIN_BYTES)?;
    Ok((Terrain::parse(&bytes)?, bytes))
}

/// Replace a project's `.terrain` source in one step, when it still holds
/// `before`.
pub fn publish_project_terrain(
    project_root: &std::path::Path,
    source: &str,
    before: &[u8],
    after: &[u8],
) -> Result<(), AssetError> {
    Terrain::parse(after)?;
    let path = terrain_path(project_root, source)?;
    let root = std::fs::canonicalize(project_root)?;
    let _lock = crate::lock_soon(&root)?;
    if crate::read_bounded(&path, MAX_TERRAIN_BYTES)? != before {
        return Err(error("The terrain file changed on disk. Try again."));
    }
    crate::atomic_write(path.parent().expect("inside Assets"), &path, after)
}

impl AssetStore {
    /// Write a new `.terrain` file, whole at once. Refuses a path that already
    /// has a file or an import sidecar. A project without an Assets folder
    /// gets one.
    pub fn create_project_terrain(&self, source: &str, bytes: &[u8]) -> Result<(), AssetError> {
        Terrain::parse(bytes)?;
        let root = std::fs::canonicalize(self.root())?;
        self.with_current_catalog(|| {
            if let Err(failure) = std::fs::create_dir(root.join("Assets")) {
                if failure.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(failure.into());
                }
            }
            let path = new_terrain_path(&root, source)?;
            let named = |message: &str| error(format!("Couldn't create {source}: {message}"));
            if path.symlink_metadata().is_ok() {
                return Err(named("A file with that name already exists."));
            }
            let mut sidecar = path.clone().into_os_string();
            sidecar.push(".rotmeta");
            if std::path::Path::new(&sidecar).symlink_metadata().is_ok() {
                return Err(named("That name already has an import sidecar."));
            }
            let mut staged = tempfile::NamedTempFile::new_in(path.parent().expect("in Assets"))?;
            staged.write_all(bytes)?;
            staged.as_file().sync_all()?;
            staged.persist_noclobber(&path).map_err(|failure| {
                if failure.error.kind() == std::io::ErrorKind::AlreadyExists {
                    named("A file with that name already exists.")
                } else {
                    named(&failure.error.to_string())
                }
            })?;
            Ok(())
        })
    }
}

/// Read an image of the project as it is on disk, for a new terrain.
pub fn read_project_image(
    project_root: &std::path::Path,
    source: &str,
) -> Result<Vec<u8>, AssetError> {
    if !source.starts_with("Assets/") {
        return Err(error("Choose an image inside Assets."));
    }
    let root = std::fs::canonicalize(project_root)?;
    let path = crate::confined_path(&root, source, false)?;
    crate::read_bounded(&path, crate::MAX_TEXTURE_SOURCE_BYTES)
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
    use crate::{TextureMip, TextureRole};

    fn ramp() -> Terrain {
        // Rises along +X from 0 to the full height; flat along Z.
        Terrain {
            size: [4.0, 2.0],
            height: 2.0,
            columns: 3,
            rows: 3,
            heights: [0, u16::MAX / 2 + 1, u16::MAX].repeat(3),
            weights: None,
            holes: None,
        }
    }

    /// 9 by 9 samples over 16 by 16 units, 10 high, all at height 5.
    fn plateau() -> Terrain {
        Terrain {
            size: [16.0, 16.0],
            height: 10.0,
            columns: 9,
            rows: 9,
            heights: vec![u16::MAX / 2; 81],
            weights: None,
            holes: None,
        }
    }

    fn brush(mode: TerrainBrushMode, strength: f32) -> TerrainBrush {
        TerrainBrush {
            mode,
            center: [0.0, 0.0],
            radius: 5.0,
            strength,
            height: 8.0,
        }
    }

    #[test]
    fn a_flat_terrain_is_level_a_quarter_up_and_reads_back() {
        let terrain = Terrain::flat([64.0, 32.0], 8.0, 129, 65).unwrap();
        assert_eq!(terrain.heights.len(), 129 * 65);
        assert!(terrain.weights.is_none(), "all base layer");
        for (column, row) in [(0, 0), (64, 32), (128, 64)] {
            assert!((terrain.height_at(column, row) - 2.0).abs() < 1e-3);
        }
        assert_eq!(Terrain::flat_level(8.0), terrain.height_at(7, 9));
        let mesh = terrain.to_mesh().unwrap();
        assert!(mesh
            .vertices
            .iter()
            .all(|vertex| vertex.normal == [0.0, 1.0, 0.0]));
        assert_eq!(
            Terrain::parse(&terrain.to_bytes().unwrap()).unwrap(),
            terrain
        );
        // Lower has room: a stamp below the flat ground still moves it.
        let mut lowered = terrain.clone();
        assert!(lowered
            .sculpt(&TerrainBrush {
                mode: TerrainBrushMode::Lower,
                center: [0.0, 0.0],
                radius: 4.0,
                strength: 1.0,
                height: 0.0,
            })
            .unwrap());
        assert!(lowered.height_at(64, 32) < 1.01);
        for (size, height, columns, rows) in [
            ([64.0, 64.0], 8.0, 1, 129),
            ([64.0, 64.0], 8.0, 129, MAX_TERRAIN_SAMPLES + 1),
            ([0.0, 64.0], 8.0, 129, 129),
            ([64.0, 64.0], f32::NAN, 129, 129),
        ] {
            assert!(Terrain::flat(size, height, columns, rows).is_err());
        }
    }

    #[test]
    fn a_brush_moves_only_what_is_under_it_and_the_centre_most() {
        for (mode, strength, sign) in [
            (TerrainBrushMode::Raise, 2.0, 1.0),
            (TerrainBrushMode::Lower, 2.0, -1.0),
            (TerrainBrushMode::Flatten, 1.0, 1.0),
        ] {
            let before = plateau();
            let mut after = before.clone();
            assert!(after.sculpt(&brush(mode, strength)).unwrap(), "{mode:?}");
            let mut touched = 0;
            for row in 0..9 {
                for column in 0..9 {
                    let (x, z) = (column as f32 * 2.0 - 8.0, row as f32 * 2.0 - 8.0);
                    let moved =
                        (after.height_at(column, row) - before.height_at(column, row)) * sign;
                    if x.hypot(z) >= 5.0 {
                        assert_eq!(moved, 0.0, "{mode:?} at {x}, {z}");
                    } else {
                        assert!(moved > 0.0, "{mode:?} at {x}, {z}");
                        touched += 1;
                    }
                    assert!(moved <= (after.height_at(4, 4) - before.height_at(4, 4)) * sign);
                }
            }
            assert_eq!(touched, 21, "{mode:?}");
        }
        let mut raised = plateau();
        raised.sculpt(&brush(TerrainBrushMode::Raise, 2.0)).unwrap();
        assert!((raised.height_at(4, 4) - 7.0).abs() < 1e-3);
        let mut flat = plateau();
        flat.sculpt(&brush(TerrainBrushMode::Flatten, 1.0)).unwrap();
        assert!((flat.height_at(4, 4) - 8.0).abs() < 1e-3);
        // Half way to the rim the falloff is a half.
        let mut wide = plateau();
        wide.sculpt(&TerrainBrush {
            radius: 8.0,
            ..brush(TerrainBrushMode::Raise, 2.0)
        })
        .unwrap();
        assert!(
            (wide.height_at(6, 4) - 6.0).abs() < 1e-3,
            "{}",
            wide.height_at(6, 4)
        );
    }

    #[test]
    fn paint_raises_only_its_layer_inside_the_radius_and_shares_stay_within_one() {
        let mut terrain = plateau();
        let paint = |layer, strength| TerrainBrush {
            mode: TerrainBrushMode::Paint { layer },
            ..brush(TerrainBrushMode::Raise, strength)
        };
        assert!(terrain.sculpt(&paint(2, 0.5)).unwrap());
        assert_eq!(terrain.heights, plateau().heights, "paint leaves heights");
        let weights = terrain.weights.clone().expect("painted");
        let mut touched = 0;
        for row in 0..9 {
            for column in 0..9 {
                let (x, z) = (column as f32 * 2.0 - 8.0, row as f32 * 2.0 - 8.0);
                let share = weights[row * 9 + column];
                assert_eq!((share[0], share[2]), (0, 0), "only layer 2 at {x}, {z}");
                if x.hypot(z) >= 5.0 {
                    assert_eq!(share[1], 0, "outside at {x}, {z}");
                } else {
                    assert!(share[1] > 0 && share[1] <= weights[40][1], "{x}, {z}");
                    touched += 1;
                }
            }
        }
        assert_eq!(touched, 21);
        // Half strength at the centre is half the ground.
        assert_eq!(weights[40], [0, 128, 0]);
        // Painting another layer over it takes from layer 2 and the base
        // alike, and no sample ever holds more than the whole.
        for (layer, strength) in [(3, 0.7), (1, 1.0), (3, 0.3), (2, 0.9), (3, 1.0)] {
            terrain.sculpt(&paint(layer, strength)).unwrap();
            for share in terrain.weights.as_ref().unwrap() {
                assert!(
                    share.iter().map(|&w| u16::from(w)).sum::<u16>() <= 255,
                    "{share:?}"
                );
            }
        }
        assert_eq!(terrain.weights.as_ref().unwrap()[40], [0, 0, 255]);
        let bytes = terrain.to_bytes().unwrap();
        assert_eq!(Terrain::parse(&bytes).unwrap(), terrain);
        // The mesh carries the shares as vertex colour, alpha 1.
        let colors = terrain.to_mesh().unwrap().colors.expect("painted colours");
        assert_eq!(colors[40], [0, 0, u16::MAX, u16::MAX]);
        assert_eq!(colors[0], [0, 0, 0, u16::MAX]);
        // Painting the base back everywhere leaves no weights at all, and the
        // file is the unpainted one again.
        terrain
            .sculpt(&TerrainBrush {
                radius: 10_000.0,
                ..paint(0, 1.0)
            })
            .unwrap();
        assert_eq!(terrain.weights, None);
        assert_eq!(terrain.to_bytes().unwrap(), plateau().to_bytes().unwrap());
        // Base paint on unpainted ground changes nothing.
        assert!(!terrain.sculpt(&paint(0, 1.0)).unwrap());
        assert!(terrain.sculpt(&paint(4, 1.0)).is_err());
        assert!(terrain.sculpt(&paint(1, 1.5)).is_err());
        assert_eq!(
            TerrainBrushMode::from_name("paint"),
            Some(TerrainBrushMode::Paint { layer: 0 })
        );
    }

    #[test]
    fn an_unpainted_file_keeps_its_bytes_and_mesh() {
        // Written before layers existed: no weights key.
        let old = concat!(
            "{\n  \"format\": \"rot-terrain\",\n  \"version\": 1,\n",
            "  \"size\": [\n    4.0,\n    2.0\n  ],\n  \"height\": 2.0,\n",
            "  \"columns\": 2,\n  \"rows\": 2,\n  \"heights\": \"AAD//wAA//8=\"\n}\n"
        );
        let terrain = Terrain::parse(old.as_bytes()).unwrap();
        assert_eq!(terrain.weights, None);
        assert_eq!(terrain.to_bytes().unwrap(), old.as_bytes());
        assert_eq!(terrain.to_mesh().unwrap().colors, None);
        let bytes = ramp().to_bytes().unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("weights"));
        // Bad weights are refused: the wrong count, a sum above the whole,
        // and bytes that are not whole samples.
        let text = String::from_utf8(bytes).unwrap();
        let nine = encode_base64(&[0; 27]);
        for weights in [
            encode_base64(&[0; 24]),
            encode_base64(&[200, 100, 0].repeat(9)),
            encode_base64(&[0; 26]),
        ] {
            let broken = text.replacen(
                "\"rows\": 3,",
                &format!("\"rows\": 3,\n  \"weights\": \"{weights}\","),
                1,
            );
            assert!(Terrain::parse(broken.as_bytes()).is_err(), "{weights}");
        }
        let good = text.replacen(
            "\"rows\": 3,",
            &format!("\"rows\": 3,\n  \"weights\": \"{nine}\","),
            1,
        );
        assert!(Terrain::parse(good.as_bytes()).is_ok());
    }

    #[test]
    fn raise_and_lower_stop_at_the_top_and_the_bottom() {
        let mut terrain = plateau();
        terrain
            .sculpt(&brush(TerrainBrushMode::Raise, 100.0))
            .unwrap();
        assert_eq!(terrain.heights[40], u16::MAX);
        assert!(!terrain
            .sculpt(&TerrainBrush {
                radius: 1.0,
                ..brush(TerrainBrushMode::Raise, 1.0)
            })
            .unwrap());
        terrain
            .sculpt(&brush(TerrainBrushMode::Lower, 100.0))
            .unwrap();
        assert_eq!(terrain.heights[40], 0);
    }

    #[test]
    fn smooth_pulls_a_spike_toward_its_neighbours_and_leaves_flat_ground() {
        let mut flat = plateau();
        assert!(!flat.sculpt(&brush(TerrainBrushMode::Smooth, 1.0)).unwrap());
        let mut spike = plateau();
        spike.heights[40] = u16::MAX;
        assert!(spike.sculpt(&brush(TerrainBrushMode::Smooth, 1.0)).unwrap());
        // The mean of eight at 5 and one at 10.
        assert!(
            (spike.height_at(4, 4) - 50.0 / 9.0).abs() < 1e-2,
            "{}",
            spike.height_at(4, 4)
        );
        assert!(spike.height_at(5, 4) > 5.0, "the neighbours rise a little");
    }

    #[test]
    fn a_brush_off_the_terrain_or_between_samples_changes_nothing_and_bad_ones_are_refused() {
        let mut terrain = plateau();
        let off = TerrainBrush {
            center: [40.0, 0.0],
            ..brush(TerrainBrushMode::Raise, 1.0)
        };
        assert!(!terrain.sculpt(&off).unwrap());
        let between = TerrainBrush {
            center: [1.0, 1.0],
            radius: 0.5,
            ..brush(TerrainBrushMode::Raise, 1.0)
        };
        assert!(!terrain.sculpt(&between).unwrap());
        assert_eq!(terrain, plateau());
        for bad in [
            TerrainBrush {
                radius: 0.0,
                ..brush(TerrainBrushMode::Raise, 1.0)
            },
            TerrainBrush {
                strength: 0.0,
                ..brush(TerrainBrushMode::Raise, 1.0)
            },
            TerrainBrush {
                strength: 1.5,
                ..brush(TerrainBrushMode::Smooth, 1.0)
            },
            TerrainBrush {
                center: [f32::NAN, 0.0],
                ..brush(TerrainBrushMode::Raise, 1.0)
            },
            TerrainBrush {
                height: -1.0,
                ..brush(TerrainBrushMode::Flatten, 1.0)
            },
        ] {
            assert!(terrain.sculpt(&bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            TerrainBrushMode::from_name("smooth"),
            Some(TerrainBrushMode::Smooth)
        );
        assert_eq!(TerrainBrushMode::from_name("dig"), None);
    }

    #[test]
    fn a_ray_finds_the_ground_and_a_hill_on_it() {
        let mut terrain = plateau();
        let down = terrain
            .ray_hit([3.0, 50.0, -2.0], [0.0, -1.0, 0.0])
            .unwrap();
        assert!(
            (down[1] - 5.0).abs() < 1e-2 && down[0] == 3.0 && down[2] == -2.0,
            "{down:?}"
        );
        // A slanted ray reaches height 5 where it should.
        let slant = terrain
            .ray_hit([-6.0, 11.0, 0.0], [1.0, -1.0, 0.0])
            .unwrap();
        assert!(
            (slant[0] - 0.0).abs() < 2e-2 && (slant[1] - 5.0).abs() < 2e-2,
            "{slant:?}"
        );
        terrain
            .sculpt(&brush(TerrainBrushMode::Raise, 4.0))
            .unwrap();
        // The same ray now stops on the near side of the hill, higher up.
        let hill = terrain
            .ray_hit([-6.0, 11.0, 0.0], [1.0, -1.0, 0.0])
            .unwrap();
        assert!(hill[0] < -1.0 && hill[1] > 6.0, "{hill:?}");
        let ground = terrain.height_at_point(hill[0], hill[2]).unwrap();
        assert!((ground - hill[1]).abs() < 2e-2, "{hill:?} over {ground}");
        // Ground at height 0, the bottom of the terrain's range, is still hit.
        let floor = Terrain {
            heights: vec![0; 81],
            weights: None,
            holes: None,
            ..plateau()
        };
        let low = floor.ray_hit([-6.0, 11.0, 2.0], [1.0, -1.0, 0.0]).unwrap();
        assert!(
            (low[0] - 5.0).abs() < 2e-2 && low[1].abs() < 2e-2,
            "{low:?}"
        );
        let straight = floor.ray_hit([1.0, 50.0, 1.0], [0.0, -1.0, 0.0]).unwrap();
        assert!(straight[1].abs() < 2e-2, "{straight:?}");
        // Misses: beside the terrain, pointing away, and from underneath.
        assert!(terrain
            .ray_hit([30.0, 50.0, 0.0], [0.0, -1.0, 0.0])
            .is_none());
        assert!(terrain.ray_hit([0.0, 50.0, 0.0], [0.0, 1.0, 0.0]).is_none());
        assert!(terrain.ray_hit([0.0, 50.0, 0.0], [0.0, 0.0, 0.0]).is_none());
        assert_eq!(terrain.height_at_point(9.0, 0.0), None);
    }

    #[test]
    fn distant_and_fine_terrain_rays_terminate_for_both_hits_and_misses() {
        // On a 513x513, 1x1 terrain, half-cell stride is 1/1024 (~9.8e-4). At
        // ray distances around 90,000, f32 half-ULP exceeds the stride so
        // `t + stride == t` previously looped forever.
        let side = MAX_TERRAIN_SAMPLES;
        let half = u16::MAX / 2;
        let mut fine = Terrain {
            size: [1.0, 1.0],
            height: 1.0,
            columns: side,
            rows: side,
            heights: vec![half; side * side],
            weights: None,
            holes: None,
        };
        let flat_y = fine.height_at(0, 0);

        // Distant slanted hit onto flat fine terrain.
        let hit = fine
            .ray_hit([-90_000.0, 90_000.0 + flat_y, 0.0], [1.0, -1.0, 0.0])
            .expect("distant slanted ray hits fine terrain");
        assert!(
            hit[0].abs() < 1e-3 && (hit[1] - flat_y).abs() < 1e-3 && hit[2].abs() < 1e-3,
            "{hit:?}"
        );

        // Distant horizontal miss passing inside the box above the ground.
        assert_eq!(fine.ray_hit([-90_000.0, 0.8, 0.0], [1.0, 0.0, 0.0]), None);

        // Raise a single center sample to full height and confirm a distant
        // grazing ray still hits the fine feature while a slightly higher ray misses.
        fine.heights[(side / 2) * side + (side / 2)] = u16::MAX;
        let spike_hit = fine
            .ray_hit([-90_000.0, 0.75, 0.0], [1.0, 0.0, 0.0])
            .expect("distant grazing ray hits single-cell peak");
        assert!(
            spike_hit[0] <= 0.0 && spike_hit[0] > -0.02 && (spike_hit[1] - 0.75).abs() < 1e-3,
            "{spike_hit:?}"
        );
        let spike_ground = fine.height_at_point(spike_hit[0], spike_hit[2]).unwrap();
        assert!(
            (spike_ground - spike_hit[1]).abs() < 1e-2,
            "{spike_hit:?} over {spike_ground}"
        );
        assert_eq!(fine.ray_hit([-90_000.0, 0.75, 0.05], [1.0, 0.0, 0.0]), None);

        // Narrow footprint, maximum height (0.01x0.01x10000): vertical hit and
        // slanted miss both finish immediately with accurate results.
        let tall = Terrain {
            size: [0.01, 0.01],
            height: 10_000.0,
            columns: side,
            rows: side,
            heights: vec![half; side * side],
            weights: None,
            holes: None,
        };
        let tall_y = tall.height_at(0, 0);
        let vertical = tall
            .ray_hit([0.0, 10_000.0, 0.0], [0.0, -1.0, 0.0])
            .expect("vertical ray hits tall fine terrain");
        assert!(
            vertical[0].abs() < 1e-5
                && (vertical[1] - tall_y).abs() < 1e-2
                && vertical[2].abs() < 1e-5,
            "{vertical:?}"
        );
        assert_eq!(tall.ray_hit([-1.0, 9_000.0, 0.0], [1.0, 0.0, 0.0]), None);

        // Extreme aspect ratio (10000 x 0.01): ray along X traverses ~256 cells
        // rather than dividing by the narrow Z spacing.
        let mut strip = Terrain {
            size: [10_000.0, 0.01],
            height: 10.0,
            columns: side,
            rows: side,
            heights: vec![0; side * side],
            weights: None,
            holes: None,
        };
        for row in 0..side {
            strip.heights[row * side + (side / 2)] = u16::MAX;
        }
        let ridge_hit = strip
            .ray_hit([-6_000.0, 5.0, 0.0], [1.0, 0.0, 0.0])
            .expect("ray along long axis hits central ridge");
        assert!(
            (ridge_hit[1] - 5.0).abs() < 1e-3 && ridge_hit[0] <= 0.0 && ridge_hit[0] > -50.0,
            "{ridge_hit:?}"
        );
        assert_eq!(strip.ray_hit([-6_000.0, 10.5, 0.0], [1.0, 0.0, 0.0]), None);
    }

    #[test]
    fn a_project_terrain_is_read_and_replaced_only_when_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Assets")).unwrap();
        let first = plateau().to_bytes().unwrap();
        std::fs::write(root.join("Assets/Hills.terrain"), &first).unwrap();
        let (mut terrain, bytes) = read_project_terrain(root, "Assets/Hills.terrain").unwrap();
        assert_eq!((&terrain, &bytes), (&plateau(), &first));
        terrain
            .sculpt(&brush(TerrainBrushMode::Raise, 2.0))
            .unwrap();
        let second = terrain.to_bytes().unwrap();
        publish_project_terrain(root, "Assets/Hills.terrain", &first, &second).unwrap();
        assert_eq!(
            std::fs::read(root.join("Assets/Hills.terrain")).unwrap(),
            second
        );
        // The file is no longer what the caller read.
        assert!(publish_project_terrain(root, "Assets/Hills.terrain", &first, &first).is_err());
        assert!(publish_project_terrain(root, "Assets/Hills.terrain", &second, b"{}").is_err());
        for bad in [
            "Hills.terrain",
            "Assets/Hills.png",
            "Assets/../x.terrain",
            "Assets/.x/a.terrain",
        ] {
            assert!(read_project_terrain(root, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn foliage_height_matches_both_triangles_of_a_saddle() {
        let terrain = Terrain {
            size: [2.0, 2.0],
            height: 4.0,
            columns: 2,
            rows: 2,
            heights: vec![0, u16::MAX, u16::MAX, 0],
            weights: None,
            holes: None,
        };
        let mesh = terrain.to_mesh().unwrap();
        assert_eq!(mesh.indices, [0, 2, 1, 1, 2, 3]);
        for (x, z, y) in [
            (-0.5, -0.5, 2.0),
            (0.5, 0.5, 2.0),
            (0.0, 0.0, 4.0),
            (-1.0, 1.0, 4.0),
            (1.0, 1.0, 0.0),
        ] {
            assert_eq!(terrain.mesh_height_at_point(x, z), Some(y));
        }
        assert_eq!(terrain.height_at_point(0.0, 0.0), Some(2.0));
        assert_eq!(terrain.mesh_height_at_point(1.001, 0.0), None);
        assert_eq!(terrain.mesh_height_at_point(f32::NAN, 0.0), None);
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
            ("\"rows\": 3", "\"rows\": 514"),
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
            weights: None,
            holes: None,
        };
        let mesh = terrain.to_mesh().unwrap();
        assert_eq!(mesh.indices.len() / 3, 524_288);
        assert!(mesh.indices.len() / 3 <= crate::MAX_MESH_TRIANGLES);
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
            weights: None,
            holes: None,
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
            "terrain import: {} KiB file, {side} by {side}, parse and mesh median {:.2} ms, worst {:.2} ms",
            bytes.len() / 1024,
            samples[10],
            samples[19]
        );
    }

    #[test]
    fn heights_come_from_an_image_with_its_top_row_first() {
        let image = |format, bytes: Vec<u8>| Texture {
            sampling: Default::default(),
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
        let most = MAX_TERRAIN_SAMPLES;
        assert!(Terrain::from_texture(&gray, [8.0, 8.0], 4.0, 2, most).is_ok());
        assert!(Terrain::from_texture(&gray, [8.0, 8.0], 4.0, 2, most + 1).is_err());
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
            weights: None,
            holes: None,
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
        assert!(peaked.terrain);
        let info = store.asset_info("hills").unwrap().clone();
        drop(store);
        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.mesh_snapshots()["hills"], peaked);

        // A cache from before a mesh said that it is a terrain is not enough.
        drop(reopened);
        let mut unmarked = (*peaked).clone();
        unmarked.terrain = false;
        let (hash, policy) = (info.hash.unwrap(), info.mesh_normal_policy.unwrap());
        let cached = root.path().join(format!(
            ".rot-cache/meshes/v{}-{hash}.bin",
            policy.cache_version()
        ));
        assert!(cached.is_file());
        let old = crate::encode_mesh_cache(&hash, &unmarked, policy).unwrap();
        std::fs::write(cached, old).unwrap();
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
