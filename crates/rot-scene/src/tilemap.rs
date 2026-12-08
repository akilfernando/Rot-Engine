//! A grid of sheet cells drawn as one mesh: the Tilemap component.
use crate::collider::{Collider, ColliderRole, ColliderShape};
use crate::{validate_id, AlphaMode, MaterialResponse, OpaqueMaterial, SceneError};
use crate::{TextureAddress, TextureFilter};
use base64::Engine as _;
use rot_assets::{Mesh, Vertex};
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use std::sync::{Arc, Mutex};

#[path = "tilemap_rules.rs"]
mod rules;
pub use rules::RuleTile;

/// Paints cells of a sheet texture on a grid in the object's XY plane.
/// Cell (0, 0)'s bottom-left corner is the object's origin; rows count up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tilemap {
    /// The tile sheet, or none for plain squares.
    pub texture: Option<String>,
    /// The sheet is a grid of this many tiles across.
    pub columns: u32,
    /// And this many down.
    pub rows: u32,
    /// Side of one cell in scene units, before the object's scale.
    pub cell_size: f32,
    /// Cells across, 1 to 256.
    pub width: u32,
    /// Cells up, 1 to 256.
    pub height: u32,
    /// Row 0 first, at the bottom. 0 is empty; n shows sheet tile n - 1,
    /// counted left to right, then top to bottom.
    #[serde(skip_serializing_if = "TileCells::is_empty")]
    pub cells: TileCells,
    /// Painted cells block like Box Colliders one unit deep.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub collision: bool,
    /// Tile numbers, as in `cells`, whose cells are one-way platforms:
    /// bodies land on them from above and pass through from below and the
    /// sides. Only with Collision.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub one_way_tiles: Vec<u16>,
    /// Named 4 × 4 blocks of the sheet whose cells pick their tile from
    /// their neighbours as they are painted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rule_tiles: Vec<RuleTile>,
    /// Higher draws over lower, before distance is considered.
    #[serde(skip_serializing_if = "is_zero_order")]
    pub sorting_order: i32,
    /// The project Sorting Layer by ID; layers draw before Sorting Order.
    #[serde(skip_serializing_if = "crate::sorting_layers::is_default_layer")]
    pub sorting_layer: u32,
    /// Multiplies the texture, alpha included.
    pub color: [f32; 4],
}

fn is_zero_order(value: &i32) -> bool {
    *value == 0
}

impl Default for Tilemap {
    fn default() -> Self {
        Self {
            texture: None,
            columns: 1,
            rows: 1,
            cell_size: 1.0,
            width: 16,
            height: 8,
            cells: TileCells::default(),
            collision: false,
            one_way_tiles: Vec::new(),
            rule_tiles: Vec::new(),
            sorting_order: 0,
            sorting_layer: 0,
            color: [1.0; 4],
        }
    }
}

/// The cells, shared between copies of the scene, with the mesh last built
/// from them. A changed cell makes a new value, so the mesh follows.
#[derive(Clone, Debug, Default)]
pub struct TileCells(Arc<CellData>);

#[derive(Debug, Default)]
struct CellData {
    cells: Vec<u16>,
    mesh: Mutex<Option<(MeshKey, Option<Arc<Mesh>>)>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct MeshKey {
    columns: u32,
    rows: u32,
    cell_size: u32,
    width: u32,
    height: u32,
}

impl PartialEq for TileCells {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.cells == other.0.cells
    }
}

impl TileCells {
    pub fn new(cells: Vec<u16>) -> Self {
        Self(Arc::new(CellData {
            cells,
            mesh: Mutex::default(),
        }))
    }

    /// No cell stored: every cell is empty.
    pub fn is_empty(&self) -> bool {
        self.0.cells.is_empty()
    }

    pub fn as_slice(&self) -> &[u16] {
        &self.0.cells
    }

    /// Whether two values share one allocation, and so one mesh.
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Serialize for TileCells {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let bytes: Vec<u8> = self.0.cells.iter().flat_map(|c| c.to_le_bytes()).collect();
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }
}

impl<'de> Deserialize<'de> for TileCells {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        TileCells::decode(&text).map_err(de::Error::custom)
    }
}

impl TileCells {
    /// Decode the saved form, refusing more than the largest grid holds.
    pub fn decode(text: &str) -> Result<Self, String> {
        let error = || {
            format!("Tilemap cells must be base64 of at most {MAX_CELLS} little-endian u16 values.")
        };
        if text.len() > (MAX_CELLS * 2).div_ceil(3) * 4 {
            return Err(error());
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(text)
            .map_err(|_| error())?;
        if bytes.len() % 2 != 0 || bytes.len() > MAX_CELLS * 2 {
            return Err(error());
        }
        Ok(Self::new(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect(),
        ))
    }
}

/// Most cells in one map: 256 by 256.
pub const MAX_CELLS: usize = 256 * 256;

/// A rectangle of painted cells: x, y, width, height, in cells.
pub type CellRect = [u32; 4];

impl Tilemap {
    /// How many tile numbers One Way Tiles may list.
    pub const MAX_ONE_WAY_TILES: usize = 64;
    pub const MAX_SIDE: u32 = 256;
    pub const MAX_SHEET: u32 = 256;
    pub const CELL_SIZE: std::ops::RangeInclusive<f32> = 0.01..=32.0;
    pub const SORTING_ORDER: std::ops::RangeInclusive<i32> = -32_768..=32_767;

    /// Tiles in the sheet.
    pub fn tiles(&self) -> u32 {
        self.columns.clamp(1, Self::MAX_SHEET) * self.rows.clamp(1, Self::MAX_SHEET)
    }

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid = |field| SceneError::Invalid(format!("Tilemap {id} has invalid {field}."));
        if let Some(texture) = &self.texture {
            validate_id(texture)?;
        }
        let sheet = 1..=Self::MAX_SHEET;
        if !sheet.contains(&self.columns) {
            return Err(invalid("columns"));
        }
        if !sheet.contains(&self.rows) {
            return Err(invalid("rows"));
        }
        if !Self::CELL_SIZE.contains(&self.cell_size) {
            return Err(invalid("cell_size"));
        }
        let side = 1..=Self::MAX_SIDE;
        if !side.contains(&self.width) {
            return Err(invalid("width"));
        }
        if !side.contains(&self.height) {
            return Err(invalid("height"));
        }
        let cells = self.cells.as_slice();
        if !cells.is_empty() && cells.len() != (self.width * self.height) as usize {
            return Err(invalid("cells"));
        }
        let tiles = self.tiles();
        if cells.iter().any(|&cell| u32::from(cell) > tiles) {
            return Err(invalid("cells"));
        }
        let mut one_way = self.one_way_tiles.clone();
        one_way.sort_unstable();
        one_way.dedup();
        if one_way.len() != self.one_way_tiles.len()
            || one_way.len() > Self::MAX_ONE_WAY_TILES
            || one_way
                .iter()
                .any(|&tile| tile == 0 || u32::from(tile) > tiles)
        {
            return Err(invalid("one_way_tiles"));
        }
        if !self.rule_tiles_valid() {
            return Err(invalid("rule_tiles"));
        }
        if !Self::SORTING_ORDER.contains(&self.sorting_order) {
            return Err(invalid("sorting_order"));
        }
        if !self.color.iter().all(|value| (0.0..=1.0).contains(value)) {
            return Err(invalid("color"));
        }
        Ok(())
    }

    /// The tile at a cell, 0 for empty or outside the grid.
    pub fn cell(&self, x: u32, y: u32) -> u16 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let index = (y * self.width + x) as usize;
        self.cells.as_slice().get(index).copied().unwrap_or(0)
    }

    /// A copy with these cells set. Cells outside the grid and tiles past
    /// the sheet are refused, naming the first.
    pub fn painted(
        &self,
        edits: impl IntoIterator<Item = (u32, u32, u16)>,
    ) -> Result<TileCells, String> {
        let mut cells = self.cells.as_slice().to_vec();
        cells.resize((self.width * self.height) as usize, 0);
        let tiles = self.tiles();
        for (x, y, tile) in edits {
            if x >= self.width || y >= self.height {
                return Err(format!(
                    "Cell ({x}, {y}) is outside the {} by {} map.",
                    self.width, self.height
                ));
            }
            if u32::from(tile) > tiles {
                return Err(format!("Tile {tile} is past the sheet's {tiles} tiles."));
            }
            cells[(y * self.width + x) as usize] = tile;
        }
        Ok(TileCells::new(cells))
    }

    /// The same cells on a grid of another size, kept by position.
    pub fn resized(&self, width: u32, height: u32) -> TileCells {
        if self.cells.is_empty() {
            return TileCells::default();
        }
        let mut cells = vec![0; (width * height) as usize];
        for y in 0..height.min(self.height) {
            for x in 0..width.min(self.width) {
                cells[(y * width + x) as usize] = self.cell(x, y);
            }
        }
        TileCells::new(cells)
    }

    /// Where it draws among blended draws: Sorting Layer, then Order.
    pub fn sort_key(&self, layers: &crate::sorting_layers::SortingLayers) -> i32 {
        layers.sort_key(self.sorting_layer, self.sorting_order)
    }

    /// The ID its mesh and material take in a draw plan.
    pub fn draw_id(component_id: &str) -> String {
        format!("tilemap.{component_id}")
    }

    /// Its one draw under the object's pose, naming the generated mesh and
    /// the material by `tilemap.<component id>`, or none with nothing painted.
    pub fn draw(
        &self,
        object: &crate::component_scene::ObjectNode,
        component_id: &str,
    ) -> Option<(crate::Object, Arc<Mesh>)> {
        let mesh = self.mesh()?;
        let id = Self::draw_id(component_id);
        let mut draw =
            crate::Object::procedural(object.id.clone(), Some(object.name.clone()), None);
        draw.transform = object.transform.clone();
        draw.color = [1.0; 4];
        draw.mesh = Some(id.clone());
        draw.material = Some(id);
        Some((draw, mesh))
    }

    /// Unlit, blended and seen from both sides, sampling texels as squares.
    pub fn material(&self) -> OpaqueMaterial {
        OpaqueMaterial {
            tint: [self.color[0], self.color[1], self.color[2]],
            opacity: self.color[3],
            alpha_mode: AlphaMode::Blend,
            double_sided: true,
            base_color_texture: self.texture.clone(),
            address: TextureAddress::Clamp,
            filter: TextureFilter::Nearest,
            response: MaterialResponse::Unlit,
            ..OpaqueMaterial::default()
        }
    }

    /// One quad per painted cell, facing +Z, or none when nothing is
    /// painted. Built once per set of cells and layout; copies of the scene
    /// share the result.
    pub fn mesh(&self) -> Option<Arc<Mesh>> {
        let key = MeshKey {
            columns: self.columns,
            rows: self.rows,
            cell_size: self.cell_size.to_bits(),
            width: self.width,
            height: self.height,
        };
        let mut cached = self.cells.0.mesh.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((built, mesh)) = cached.as_ref() {
            if *built == key {
                return mesh.clone();
            }
        }
        let mesh = self.build_mesh().map(Arc::new);
        *cached = Some((key, mesh.clone()));
        mesh
    }

    fn build_mesh(&self) -> Option<Mesh> {
        let painted = self.cells.as_slice().iter().filter(|&&c| c != 0).count();
        if painted == 0 || self.width == 0 {
            return None;
        }
        let columns = self.columns.clamp(1, Self::MAX_SHEET);
        let rows = self.rows.clamp(1, Self::MAX_SHEET);
        let size = self.cell_size;
        // Stay a hair inside each tile so a neighbour's edge never shows.
        const INSET: f32 = 1.0 / 256.0;
        let mut vertices = Vec::with_capacity(painted * 4);
        let mut texcoords = Vec::with_capacity(painted * 4);
        let mut indices = Vec::with_capacity(painted * 6);
        for (index, &cell) in self.cells.as_slice().iter().enumerate() {
            if cell == 0 {
                continue;
            }
            let tile = (u32::from(cell) - 1).min(columns * rows - 1);
            let (column, row) = ((tile % columns) as f32, (tile / columns) as f32);
            let (x, y) = (
                (index as u32 % self.width) as f32,
                (index as u32 / self.width) as f32,
            );
            let (left, right) = (x * size, (x + 1.0) * size);
            let (bottom, top) = (y * size, (y + 1.0) * size);
            let u0 = (column + INSET) / columns as f32;
            let u1 = (column + 1.0 - INSET) / columns as f32;
            // Sampled v runs down from the sheet's top; meshes store 1 - v.
            let v_top = 1.0 - (row + INSET) / rows as f32;
            let v_bottom = 1.0 - (row + 1.0 - INSET) / rows as f32;
            let first = vertices.len() as u32;
            for (position, uv) in [
                ([left, bottom], [u0, v_bottom]),
                ([right, bottom], [u1, v_bottom]),
                ([right, top], [u1, v_top]),
                ([left, top], [u0, v_top]),
            ] {
                vertices.push(Vertex {
                    position: [position[0], position[1], 0.0],
                    normal: [0.0, 0.0, 1.0],
                });
                texcoords.push(uv);
            }
            indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
        Some(Mesh {
            vertices,
            indices,
            texcoords: Some(texcoords),
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
        })
    }

    /// The cells joined to (x, y) side by side that hold its tile, or any
    /// tile of its rule tile, (x, y) first. Refused off the map, or when the region has more than `limit`
    /// cells: the walk stops there, so it never visits more.
    pub fn region(&self, x: u32, y: u32, limit: usize) -> Result<Vec<(u32, u32)>, String> {
        let (width, height) = (self.width, self.height);
        if x >= width || y >= height {
            return Err(format!(
                "cell {x}, {y} is outside the {width} by {height} map"
            ));
        }
        // A rule tile's cells count as one tile, whichever piece they show.
        let class = |cell: u16| match self.rule_tile_of(cell) {
            Some(rule) => u32::from(u16::MAX) + 1 + rule as u32,
            None => u32::from(cell),
        };
        let target = class(self.cell(x, y));
        let mut seen = vec![false; (width * height) as usize];
        seen[(y * width + x) as usize] = true;
        let mut stack = vec![(x, y)];
        let mut region = Vec::new();
        while let Some((cx, cy)) = stack.pop() {
            if region.len() == limit {
                return Err(format!("the region has more than {limit} cells"));
            }
            region.push((cx, cy));
            let neighbours = [
                (cx.wrapping_sub(1), cy),
                (cx + 1, cy),
                (cx, cy.wrapping_sub(1)),
                (cx, cy + 1),
            ];
            for (nx, ny) in neighbours {
                if nx >= width || ny >= height {
                    continue;
                }
                let index = (ny * width + nx) as usize;
                if !seen[index] && class(self.cell(nx, ny)) == target {
                    seen[index] = true;
                    stack.push((nx, ny));
                }
            }
        }
        Ok(region)
    }

    /// Painted cells as few rectangles: each grows right, then up, over
    /// cells no earlier rectangle took. A side never passes `max_run` cells.
    pub fn solid_rectangles(&self, max_run: u32) -> Vec<CellRect> {
        self.rectangles_of(max_run, |cell| cell != 0)
    }

    /// Like `solid_rectangles`, over the cells `keep` accepts.
    fn rectangles_of(&self, max_run: u32, keep: impl Fn(u16) -> bool) -> Vec<CellRect> {
        let (width, height) = (self.width, self.height);
        let cells = self.cells.as_slice();
        if cells.len() != (width * height) as usize {
            return Vec::new();
        }
        let max_run = max_run.max(1);
        let mut taken = vec![false; cells.len()];
        let free = |taken: &[bool], x: u32, y: u32| {
            let index = (y * width + x) as usize;
            keep(cells[index]) && !taken[index]
        };
        let mut rectangles = Vec::new();
        for y in 0..height {
            for x in 0..width {
                if !free(&taken, x, y) {
                    continue;
                }
                let mut run = 1;
                while run < max_run && x + run < width && free(&taken, x + run, y) {
                    run += 1;
                }
                let mut rise = 1;
                while rise < max_run
                    && y + rise < height
                    && (x..x + run).all(|column| free(&taken, column, y + rise))
                {
                    rise += 1;
                }
                for row in y..y + rise {
                    for column in x..x + run {
                        taken[(row * width + column) as usize] = true;
                    }
                }
                rectangles.push([x, y, run, rise]);
            }
        }
        rectangles
    }

    /// One blocking box per painted rectangle, one unit deep, when
    /// Collision is on. Each side stays within a Box Collider's limits.
    ///
    /// Each box says whether it is a one-way platform. Solid boxes come
    /// first, so a map without One Way tiles keeps its boxes and their order.
    pub fn colliders(&self) -> Vec<(Collider, bool)> {
        if !self.collision {
            return Vec::new();
        }
        let size = self.cell_size;
        let max_run = (2000.0 / size).floor().max(1.0) as u32;
        let one_way = |cell: u16| self.one_way_tiles.contains(&cell);
        let boxes = |rectangles: Vec<CellRect>, one_way: bool| {
            rectangles.into_iter().map(move |[x, y, w, h]| {
                let (w, h) = (w as f32 * size, h as f32 * size);
                let collider = Collider {
                    enabled: true,
                    role: ColliderRole::Blocker,
                    offset: [x as f32 * size + w / 2.0, y as f32 * size + h / 2.0, 0.0],
                    shape: ColliderShape::Box {
                        half_extents: [w / 2.0, h / 2.0, 0.5],
                    },
                };
                (collider, one_way)
            })
        };
        if self.one_way_tiles.is_empty() {
            return boxes(self.solid_rectangles(max_run), false).collect();
        }
        let solid = self.rectangles_of(max_run, |cell| cell != 0 && !one_way(cell));
        let platforms = self.rectangles_of(max_run, |cell| cell != 0 && one_way(cell));
        boxes(solid, false).chain(boxes(platforms, true)).collect()
    }
}

/// Meshes a draw plan builds from components, keyed by the mesh ID its
/// draws name. Absent, not empty, in a scene without any.
#[derive(Clone, Debug, Default)]
pub struct GeneratedMeshes(Option<Arc<std::collections::BTreeMap<String, Arc<Mesh>>>>);

impl GeneratedMeshes {
    pub const NONE: Self = Self(None);

    pub fn new(meshes: std::collections::BTreeMap<String, Arc<Mesh>>) -> Self {
        Self((!meshes.is_empty()).then(|| Arc::new(meshes)))
    }

    pub fn get(&self, id: &str) -> Option<&Arc<Mesh>> {
        self.0.as_deref()?.get(id)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(width: u32, height: u32, painted: &[(u32, u32, u16)]) -> Tilemap {
        let mut tilemap = Tilemap {
            columns: 4,
            rows: 2,
            width,
            height,
            ..Tilemap::default()
        };
        tilemap.cells = tilemap.painted(painted.iter().copied()).unwrap();
        tilemap
    }

    #[test]
    fn a_tilemap_round_trips_and_is_validated_by_field() {
        let tilemap = Tilemap {
            texture: Some("tiles".into()),
            collision: true,
            sorting_order: -2,
            ..map(3, 2, &[(0, 0, 1), (2, 1, 8)])
        };
        tilemap.validate("ground").unwrap();
        let wire = serde_json::to_value(&tilemap).unwrap();
        // Six little-endian u16 values: 1, 0, 0, 0, 0, 8.
        assert_eq!(wire["cells"], "AQAAAAAAAAAAAAgA");
        let back: Tilemap = serde_json::from_value(wire).unwrap();
        assert_eq!(back, tilemap);
        assert_eq!(
            (back.cell(0, 0), back.cell(2, 1), back.cell(1, 0)),
            (1, 8, 0)
        );
        assert_eq!(back.cell(9, 9), 0);
        let empty: Tilemap = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Tilemap::default());
        empty.validate("t").unwrap();
        let keys: Vec<_> = serde_json::to_value(&empty)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(
            keys,
            [
                "cell_size",
                "color",
                "columns",
                "height",
                "rows",
                "texture",
                "width"
            ]
        );
        let reject = |field: &str, change: fn(&mut Tilemap)| {
            let mut bad = tilemap.clone();
            change(&mut bad);
            let error = bad.validate("ground").unwrap_err().to_string();
            assert!(
                error.contains(&format!("ground has invalid {field}")),
                "{error}"
            );
        };
        reject("columns", |t| t.columns = 0);
        reject("rows", |t| t.rows = 257);
        reject("cell_size", |t| t.cell_size = 0.0);
        reject("cell_size", |t| t.cell_size = f32::NAN);
        reject("width", |t| t.width = 257);
        reject("height", |t| t.height = 0);
        // A grid of another size no longer matches the stored cells.
        reject("cells", |t| t.width = 4);
        // A tile past the sheet's eight.
        reject("cells", |t| {
            t.cells = TileCells::new(vec![9, 0, 0, 0, 0, 0])
        });
        reject("sorting_order", |t| t.sorting_order = 40_000);
        reject("color", |t| t.color[3] = 2.0);
        // Untrusted text: not base64, an odd byte, or past the largest grid.
        for bad in ["\"%%\"", "\"AQ==\"", "7"] {
            let text = format!(r#"{{"cells":{bad}}}"#);
            let error = serde_json::from_str::<Tilemap>(&text)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("cells") || error.contains("string"),
                "{error}"
            );
        }
        let huge = base64::engine::general_purpose::STANDARD.encode(vec![0u8; MAX_CELLS * 2 + 2]);
        let error = TileCells::decode(&huge).unwrap_err();
        assert!(error.contains("cells"), "{error}");
        assert!(serde_json::from_str::<Tilemap>(r#"{"tiles":3}"#).is_err());
    }

    #[test]
    fn painting_refuses_cells_off_the_grid_and_tiles_off_the_sheet() {
        let tilemap = map(3, 2, &[]);
        assert!(tilemap.painted([(3, 0, 1)]).unwrap_err().contains("(3, 0)"));
        assert!(tilemap.painted([(0, 0, 9)]).unwrap_err().contains("Tile 9"));
        let resized = Tilemap {
            cells: tilemap.painted([(2, 1, 5), (0, 0, 2)]).unwrap(),
            ..tilemap.clone()
        }
        .resized(2, 3);
        assert_eq!(resized.as_slice(), [2, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn one_cell_is_a_quad_with_its_tile_inset_in_the_sheet() {
        // Tile 7 is sheet cell 6: column 2, row 1 of a 4 by 2 sheet.
        let tilemap = Tilemap {
            cell_size: 2.0,
            ..map(3, 2, &[(1, 1, 7)])
        };
        let mesh = tilemap.mesh().unwrap();
        rot_assets::validate_mesh(&mesh).unwrap();
        assert_eq!((mesh.vertices.len(), mesh.indices.len()), (4, 6));
        let corners: Vec<_> = mesh.vertices.iter().map(|v| v.position).collect();
        assert_eq!(
            corners,
            [
                [2.0, 2.0, 0.0],
                [4.0, 2.0, 0.0],
                [4.0, 4.0, 0.0],
                [2.0, 4.0, 0.0]
            ]
        );
        assert!(mesh.vertices.iter().all(|v| v.normal == [0.0, 0.0, 1.0]));
        // What the shader samples: (u, 1 - v), v = 0 at the sheet's top.
        let sampled: Vec<[f32; 2]> = mesh
            .texcoords
            .as_ref()
            .unwrap()
            .iter()
            .map(|[u, v]| [*u, 1.0 - v])
            .collect();
        let inset = 1.0 / 256.0;
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        // Bottom-left samples the tile's bottom-left; top-right its top-right.
        assert!(
            near(sampled[0][0], (2.0 + inset) / 4.0) && near(sampled[0][1], (2.0 - inset) / 2.0)
        );
        assert!(
            near(sampled[2][0], (3.0 - inset) / 4.0) && near(sampled[2][1], (1.0 + inset) / 2.0)
        );
        // Counter-clockwise from +Z.
        let [a, b, c] = [0, 1, 2].map(|i| glam::Vec3::from(corners[mesh.indices[i] as usize]));
        assert!((b - a).cross(c - a).z > 0.0);
        let material = tilemap.material();
        assert_eq!(material.filter, TextureFilter::Nearest);
        assert_eq!(material.alpha_mode, AlphaMode::Blend);
        assert_eq!(material.response, MaterialResponse::Unlit);
        assert_eq!(Tilemap::draw_id("ground"), "tilemap.ground");
        assert!(map(3, 2, &[]).mesh().is_none());
    }

    #[test]
    fn the_mesh_is_rebuilt_only_when_the_cells_or_layout_change() {
        let tilemap = map(3, 2, &[(0, 0, 1)]);
        let first = tilemap.mesh().unwrap();
        // A copy, a colour or an order shares the mesh.
        let copy = Tilemap {
            color: [0.5; 4],
            sorting_order: 3,
            collision: true,
            ..tilemap.clone()
        };
        assert!(Arc::ptr_eq(&first, &copy.mesh().unwrap()));
        // Layout or a painted cell builds another.
        let wider = Tilemap {
            cell_size: 2.0,
            ..tilemap.clone()
        };
        assert!(!Arc::ptr_eq(&first, &wider.mesh().unwrap()));
        let repainted = Tilemap {
            cells: tilemap.painted([(1, 0, 2)]).unwrap(),
            ..tilemap.clone()
        };
        assert_eq!(repainted.mesh().unwrap().vertices.len(), 8);
    }

    #[test]
    fn one_way_tiles_make_their_own_boxes_after_the_solid_ones() {
        // Tile 2 is a one-way ledge beside solid tile 1 on one row.
        let mut tilemap = map(4, 2, &[(0, 0, 1), (1, 0, 1), (2, 0, 2), (3, 0, 2)]);
        tilemap.collision = true;
        let plain = tilemap.colliders();
        assert_eq!(plain.len(), 1, "without One Way the row is one box");
        assert!(!plain[0].1);
        tilemap.one_way_tiles = vec![2];
        tilemap.validate("ledge").unwrap();
        let boxes = tilemap.colliders();
        assert_eq!(
            boxes
                .iter()
                .map(|(b, one_way)| (b.offset, *one_way))
                .collect::<Vec<_>>(),
            [([1.0, 0.5, 0.0], false), ([3.0, 0.5, 0.0], true)]
        );
        // Saved only when set; bad lists are refused by name.
        let json = serde_json::to_value(&tilemap).unwrap();
        assert_eq!(json["one_way_tiles"], serde_json::json!([2]));
        tilemap.one_way_tiles.clear();
        assert!(serde_json::to_value(&tilemap)
            .unwrap()
            .get("one_way_tiles")
            .is_none());
        for bad in [vec![0], vec![9], vec![2, 2]] {
            tilemap.one_way_tiles = bad;
            let error = tilemap.validate("ledge").unwrap_err().to_string();
            assert!(error.contains("one_way_tiles"), "{error}");
        }
    }

    #[test]
    fn a_region_is_the_joined_cells_of_one_tile_and_is_bounded() {
        // 1 1 . .
        // 1 . 1 .   row 1
        // 1 1 1 .   row 0
        let tilemap = map(
            4,
            3,
            &[
                (0, 0, 1),
                (1, 0, 1),
                (2, 0, 1),
                (0, 1, 1),
                (2, 1, 1),
                (0, 2, 1),
                (1, 2, 1),
            ],
        );
        let mut ones = tilemap.region(0, 0, 100).unwrap();
        assert_eq!(ones[0], (0, 0));
        ones.sort_unstable();
        assert_eq!(
            ones,
            [(0, 0), (0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)]
        );
        // The empty hole at (1, 1) touches no other empty cell side by side.
        assert_eq!(tilemap.region(1, 1, 100).unwrap(), [(1, 1)]);
        let mut empty = tilemap.region(3, 0, 100).unwrap();
        empty.sort_unstable();
        assert_eq!(empty, [(2, 2), (3, 0), (3, 1), (3, 2)]);
        // The bound refuses a larger region; off the map is refused.
        assert!(tilemap.region(0, 0, 7).is_ok());
        let error = tilemap.region(0, 0, 6).unwrap_err();
        assert!(error.contains("more than 6 cells"), "{error}");
        assert!(tilemap.region(4, 0, 100).unwrap_err().contains("outside"));
        // The largest map fills whole within the map's own cell count.
        let big = Tilemap {
            width: 256,
            height: 256,
            ..Tilemap::default()
        };
        assert_eq!(big.region(10, 10, MAX_CELLS).unwrap().len(), MAX_CELLS);
    }

    #[test]
    fn an_l_shape_merges_into_two_rectangles() {
        // ###
        // #..
        // #..
        let tilemap = map(
            3,
            3,
            &[(0, 0, 1), (0, 1, 1), (0, 2, 1), (1, 2, 1), (2, 2, 1)],
        );
        assert_eq!(tilemap.solid_rectangles(256), [[0, 0, 1, 3], [1, 2, 2, 1]]);
        // A full row merges, and a run limit splits it.
        let row = map(
            5,
            1,
            &[(0, 0, 1), (1, 0, 1), (2, 0, 1), (3, 0, 1), (4, 0, 1)],
        );
        assert_eq!(row.solid_rectangles(256), [[0, 0, 5, 1]]);
        assert_eq!(
            row.solid_rectangles(2),
            [[0, 0, 2, 1], [2, 0, 2, 1], [4, 0, 1, 1]]
        );
        // Colliders: none without Collision; boxes one unit deep around each.
        assert!(tilemap.colliders().is_empty());
        let solid = Tilemap {
            collision: true,
            cell_size: 2.0,
            ..tilemap
        };
        let boxes: Vec<_> = solid.colliders().into_iter().map(|(b, _)| b).collect();
        assert_eq!(boxes.len(), 2);
        assert_eq!(boxes[0].offset, [1.0, 3.0, 0.0]);
        assert_eq!(
            boxes[0].shape,
            ColliderShape::Box {
                half_extents: [1.0, 3.0, 0.5]
            }
        );
        assert_eq!(boxes[1].offset, [4.0, 5.0, 0.0]);
        boxes.iter().for_each(|b| b.validate().unwrap());
        // The largest map of the largest cells keeps each box in range.
        let mut big = Tilemap {
            collision: true,
            cell_size: 32.0,
            width: 256,
            height: 256,
            ..Tilemap::default()
        };
        big.cells = TileCells::new(vec![1; MAX_CELLS]);
        big.validate("big").unwrap();
        let boxes: Vec<_> = big.colliders().into_iter().map(|(b, _)| b).collect();
        assert!(boxes.iter().all(|b| b.validate().is_ok()));
        let area: f32 = boxes
            .iter()
            .map(|b| match b.shape {
                ColliderShape::Box { half_extents } => half_extents[0] * half_extents[1] * 4.0,
                _ => 0.0,
            })
            .sum();
        assert_eq!(area, (256.0 * 32.0) * (256.0 * 32.0));
        rot_assets::validate_mesh(&big.mesh().unwrap()).unwrap();
    }

    #[test]
    fn the_draw_plan_draws_one_generated_mesh_kept_across_unrelated_edits() {
        use crate::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
        use crate::ComponentDrawPlan;
        let object = |id: &str, components| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            parent: None,
            transform: crate::Transform::default(),
            enabled: true,
            components,
        };
        let mut scene = ComponentScene::from_legacy(
            &crate::Session::new(crate::Scene::empty("tiles")).unwrap(),
        )
        .unwrap();
        scene.objects = vec![object("crate", Vec::new())];
        let plan = |scene: &ComponentScene| {
            let hierarchy = scene.validate().unwrap();
            let indices = scene
                .objects
                .iter()
                .enumerate()
                .map(|(index, object)| (object.id.clone(), index))
                .collect();
            ComponentDrawPlan::new(scene, &hierarchy, &indices, 1, &Default::default()).unwrap()
        };
        let frame = |scene: &ComponentScene| {
            let hierarchy = scene.validate().unwrap();
            let world = scene.world_matrices_in(&hierarchy).unwrap();
            let rotations = vec![glam::DQuat::IDENTITY; scene.objects.len()];
            plan(scene).build_frame(scene, &world, &rotations).unwrap()
        };
        // No tilemap: no table at all.
        assert!(frame(&scene).generated_meshes().is_empty());
        let tilemap = Tilemap {
            texture: Some("tiles".into()),
            sorting_order: -1,
            ..map(3, 2, &[(0, 0, 1), (1, 0, 2)])
        };
        scene.objects.push(object(
            "ground",
            vec![ComponentInstance {
                id: "ground-tiles".into(),
                enabled: true,
                kind: Component::Tilemap(tilemap),
            }],
        ));
        let drawn = frame(&scene);
        let draws = &drawn.scene().objects;
        assert_eq!(draws.len(), 1);
        assert_eq!(draws[0].mesh.as_deref(), Some("tilemap.ground-tiles"));
        assert_eq!(draws[0].material.as_deref(), Some("tilemap.ground-tiles"));
        let material = &drawn.scene().materials["tilemap.ground-tiles"];
        assert_eq!(material.filter, TextureFilter::Nearest);
        assert_eq!(material.base_color_texture.as_deref(), Some("tiles"));
        let mesh = drawn
            .generated_meshes()
            .get("tilemap.ground-tiles")
            .unwrap()
            .clone();
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(
            drawn
                .sprites()
                .unwrap()
                .get("tilemap.ground-tiles")
                .unwrap()
                .sorting_order,
            -1
        );
        // An unrelated edit rebuilds the plan but not the mesh.
        scene.objects[0].name = "Crate".into();
        scene.objects[1].transform.translation = [4.0, 0.0, 0.0];
        let again = frame(&scene);
        let kept = again
            .generated_meshes()
            .get("tilemap.ground-tiles")
            .unwrap();
        assert!(
            Arc::ptr_eq(&mesh, kept),
            "an unrelated edit re-uploads the tilemap"
        );
        // A painted cell does.
        let Component::Tilemap(tilemap) = &mut scene.objects[1].components[0].kind else {
            unreachable!()
        };
        tilemap.cells = tilemap.painted([(2, 1, 3)]).unwrap();
        let repainted = frame(&scene);
        let changed = repainted
            .generated_meshes()
            .get("tilemap.ground-tiles")
            .unwrap();
        assert!(!Arc::ptr_eq(&mesh, changed));
        assert_eq!(changed.vertices.len(), 12);
        // A disabled or empty map draws nothing and builds no table.
        scene.objects[1].components[0].enabled = false;
        assert!(frame(&scene).generated_meshes().is_empty());
        assert!(frame(&scene).scene().objects.is_empty());
        // Water beside a Tilemap is allowed: each keeps its own draw.
        scene.objects[1].components[0].enabled = true;
        scene.objects[1].components.push(ComponentInstance {
            id: "pond".into(),
            enabled: true,
            kind: Component::Water(crate::water::Water::default()),
        });
        let both = frame(&scene);
        let materials: Vec<_> = both
            .scene()
            .objects
            .iter()
            .map(|draw| draw.material.clone().unwrap())
            .collect();
        assert_eq!(materials.len(), 2, "{materials:?}");
        assert!(materials.contains(&"tilemap.ground-tiles".to_owned()));
        assert!(both
            .generated_meshes()
            .get("tilemap.ground-tiles")
            .is_some());
    }
}
