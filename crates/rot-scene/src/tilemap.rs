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

#[path = "tilemap_animated.rs"]
mod animated;
pub use animated::AnimatedTile;

/// Paints cells of a sheet texture on a grid in the object's XY plane.
/// Cell (0, 0)'s bottom-left corner is the object's origin; rows count up.
///
/// The grid holds 1 to 8 layers, each with its own cells, drawn in list
/// order. A map with one plain layer saves its cells and Collision at the
/// top, as before layers; with more, they save under `layers`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "TilemapFile", into = "TilemapFile")]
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
    /// The layers, drawn first to last. Never empty.
    pub layers: Vec<TileLayer>,
    /// Tile numbers, as in `cells`, whose cells are one-way platforms:
    /// bodies land on them from above and pass through from below and the
    /// sides. Only on layers with Collision.
    pub one_way_tiles: Vec<u16>,
    /// Named 4 × 4 blocks of the sheet whose cells pick their tile from
    /// their neighbours as they are painted.
    pub rule_tiles: Vec<RuleTile>,
    /// Tiles that show other sheet tiles in turn wherever they are painted.
    pub animated_tiles: Vec<AnimatedTile>,
    /// Higher draws over lower, before distance is considered.
    pub sorting_order: i32,
    /// The project Sorting Layer by ID; layers draw before Sorting Order.
    pub sorting_layer: u32,
    /// Multiplies the texture, alpha included.
    pub color: [f32; 4],
    /// Light 2Ds light it; off shows the sheet's own colours.
    pub lit: bool,
}

/// One layer of a Tilemap's grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileLayer {
    pub name: String,
    /// Row 0 first, at the bottom. 0 is empty; n shows sheet tile n - 1,
    /// counted left to right, then top to bottom.
    #[serde(default, skip_serializing_if = "TileCells::is_empty")]
    pub cells: TileCells,
    /// Added to the Tilemap's Sorting Order for this layer's draw.
    #[serde(default, skip_serializing_if = "is_zero_order")]
    pub order: i32,
    /// Hidden layers neither draw nor take paint.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub visible: bool,
    /// Painted cells block like Box Colliders one unit deep.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collision: bool,
}

impl TileLayer {
    /// The first layer's name in a new map.
    pub const FIRST_NAME: &'static str = "Layer 1";

    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            cells: TileCells::default(),
            order: 0,
            visible: true,
            collision: false,
        }
    }

    /// A layer that saves in the shape a map had before layers.
    fn is_plain(&self) -> bool {
        self.name == Self::FIRST_NAME && self.order == 0 && self.visible
    }

    /// Whether any cell holds a tile.
    pub fn has_tiles(&self) -> bool {
        self.cells.as_slice().iter().any(|&cell| cell != 0)
    }
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_zero_order(value: &i32) -> bool {
    *value == 0
}

/// The saved shape: one plain layer's cells and Collision at the top, or
/// a `layers` list.
#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TilemapFile {
    texture: Option<String>,
    columns: u32,
    rows: u32,
    cell_size: f32,
    width: u32,
    height: u32,
    #[serde(skip_serializing_if = "TileCells::is_empty")]
    cells: TileCells,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    collision: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    layers: Vec<TileLayer>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    one_way_tiles: Vec<u16>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    rule_tiles: Vec<RuleTile>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    animated_tiles: Vec<AnimatedTile>,
    #[serde(skip_serializing_if = "is_zero_order")]
    sorting_order: i32,
    #[serde(skip_serializing_if = "crate::sorting_layers::is_default_layer")]
    sorting_layer: u32,
    color: [f32; 4],
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    lit: bool,
}

impl Default for TilemapFile {
    fn default() -> Self {
        Tilemap::default().into()
    }
}

impl From<Tilemap> for TilemapFile {
    fn from(map: Tilemap) -> Self {
        let mut layers = map.layers;
        let (cells, collision) = match layers.as_slice() {
            [only] if only.is_plain() => {
                let only = layers.pop().expect("one layer");
                (only.cells, only.collision)
            }
            _ => (TileCells::default(), false),
        };
        Self {
            texture: map.texture,
            columns: map.columns,
            rows: map.rows,
            cell_size: map.cell_size,
            width: map.width,
            height: map.height,
            cells,
            collision,
            layers,
            one_way_tiles: map.one_way_tiles,
            rule_tiles: map.rule_tiles,
            animated_tiles: map.animated_tiles,
            sorting_order: map.sorting_order,
            sorting_layer: map.sorting_layer,
            color: map.color,
            lit: map.lit,
        }
    }
}

impl TryFrom<TilemapFile> for Tilemap {
    type Error = String;

    fn try_from(file: TilemapFile) -> Result<Self, String> {
        let layers = if file.layers.is_empty() {
            vec![TileLayer {
                cells: file.cells,
                collision: file.collision,
                ..TileLayer::new(TileLayer::FIRST_NAME)
            }]
        } else if !file.cells.is_empty() || file.collision {
            return Err(
                "A Tilemap with layers keeps cells and collision in each layer, not at the top."
                    .into(),
            );
        } else {
            file.layers
        };
        Ok(Self {
            texture: file.texture,
            columns: file.columns,
            rows: file.rows,
            cell_size: file.cell_size,
            width: file.width,
            height: file.height,
            layers,
            one_way_tiles: file.one_way_tiles,
            rule_tiles: file.rule_tiles,
            animated_tiles: file.animated_tiles,
            sorting_order: file.sorting_order,
            sorting_layer: file.sorting_layer,
            color: file.color,
            lit: file.lit,
        })
    }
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
            layers: vec![TileLayer::new(TileLayer::FIRST_NAME)],
            one_way_tiles: Vec::new(),
            rule_tiles: Vec::new(),
            animated_tiles: Vec::new(),
            sorting_order: 0,
            sorting_layer: 0,
            color: [1.0; 4],
            lit: false,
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
    mesh: Mutex<Option<(MeshKey, LayerMeshes)>>,
}

#[derive(Clone, Debug, PartialEq)]
struct MeshKey {
    columns: u32,
    rows: u32,
    cell_size: u32,
    width: u32,
    height: u32,
    /// Each animated tile and the frame its cells are built with; empty,
    /// and not allocated, in a map without animated tiles.
    animated: Vec<(u16, u16)>,
}

/// A layer's meshes: its still cells, and the cells of each animated tile
/// on it by position in `animated_tiles`, built with its first frame.
#[derive(Clone, Debug, Default)]
struct LayerMeshes {
    still: Option<Arc<Mesh>>,
    animated: Vec<(usize, Arc<Mesh>)>,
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
    /// How many layers one map holds.
    pub const LAYERS: std::ops::RangeInclusive<usize> = 1..=8;
    /// Bytes in a layer's name.
    pub const LAYER_NAME: std::ops::RangeInclusive<usize> = 1..=64;

    /// Why a layer name is refused: empty, too long, padded or with
    /// control characters.
    pub fn valid_layer_name(name: &str) -> Result<(), String> {
        if name.trim().is_empty() {
            return Err("a layer needs a name".into());
        }
        if !Self::LAYER_NAME.contains(&name.len()) {
            return Err(format!(
                "layer names are at most {} bytes",
                Self::LAYER_NAME.end()
            ));
        }
        if name != name.trim() || name.chars().any(char::is_control) {
            return Err("layer names cannot start or end with spaces".into());
        }
        Ok(())
    }

    /// The layer by name, or the first without one. An unknown name is
    /// refused, listing the names there are.
    pub fn layer_index(&self, name: Option<&str>) -> Result<usize, String> {
        let Some(name) = name else {
            return Ok(0);
        };
        self.layers
            .iter()
            .position(|layer| layer.name == name)
            .ok_or_else(|| {
                let names: Vec<_> = self.layers.iter().map(|l| l.name.as_str()).collect();
                format!(
                    "This Tilemap has no layer named \"{name}\"; its layers are {}.",
                    names.join(", ")
                )
            })
    }

    /// A name no layer has yet: "Layer 2", "Layer 3" and so on.
    pub fn free_layer_name(&self) -> String {
        (1..)
            .map(|n| format!("Layer {n}"))
            .find(|name| !self.layers.iter().any(|layer| &layer.name == name))
            .expect("a free name")
    }

    /// The layer's cells, or no cells for an index past the list.
    fn layer_cells(&self, layer: usize) -> &TileCells {
        static EMPTY: std::sync::OnceLock<TileCells> = std::sync::OnceLock::new();
        self.layers
            .get(layer)
            .map(|layer| &layer.cells)
            .unwrap_or_else(|| EMPTY.get_or_init(TileCells::default))
    }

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
        if !Self::LAYERS.contains(&self.layers.len()) {
            return Err(invalid("layers"));
        }
        let tiles = self.tiles();
        for (index, layer) in self.layers.iter().enumerate() {
            if let Err(problem) = Self::valid_layer_name(&layer.name) {
                return Err(SceneError::Invalid(format!(
                    "Tilemap {id} has invalid layer name: {problem}"
                )));
            }
            if self.layers[..index].iter().any(|l| l.name == layer.name) {
                return Err(SceneError::Invalid(format!(
                    "Tilemap {id} has two layers named \"{}\".",
                    layer.name
                )));
            }
            let cells = layer.cells.as_slice();
            if !cells.is_empty() && cells.len() != (self.width * self.height) as usize {
                return Err(invalid("cells"));
            }
            if cells.iter().any(|&cell| u32::from(cell) > tiles) {
                return Err(invalid("cells"));
            }
            if !Self::SORTING_ORDER.contains(&layer.order) {
                return Err(invalid("layer order"));
            }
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
        if !self.animated_tiles_valid() {
            return Err(invalid("animated_tiles"));
        }
        if !Self::SORTING_ORDER.contains(&self.sorting_order) {
            return Err(invalid("sorting_order"));
        }
        if !self.color.iter().all(|value| (0.0..=1.0).contains(value)) {
            return Err(invalid("color"));
        }
        Ok(())
    }

    /// The tile at a cell of a layer, 0 for empty or outside the grid.
    pub fn cell(&self, layer: usize, x: u32, y: u32) -> u16 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let index = (y * self.width + x) as usize;
        self.layer_cells(layer)
            .as_slice()
            .get(index)
            .copied()
            .unwrap_or(0)
    }

    /// A copy of a layer's cells with these set. Cells outside the grid and
    /// tiles past the sheet are refused, naming the first.
    pub fn painted(
        &self,
        layer: usize,
        edits: impl IntoIterator<Item = (u32, u32, u16)>,
    ) -> Result<TileCells, String> {
        let mut cells = self.layer_cells(layer).as_slice().to_vec();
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

    /// Every layer's cells on a grid of another size, kept by position.
    pub fn resize(&mut self, width: u32, height: u32) {
        for index in 0..self.layers.len() {
            if self.layers[index].cells.is_empty() {
                continue;
            }
            let mut cells = vec![0; (width * height) as usize];
            for y in 0..height.min(self.height) {
                for x in 0..width.min(self.width) {
                    cells[(y * width + x) as usize] = self.cell(index, x, y);
                }
            }
            self.layers[index].cells = TileCells::new(cells);
        }
        self.width = width;
        self.height = height;
    }

    /// Where its first layer draws among blended draws: Sorting Layer, then
    /// Order.
    pub fn sort_key(&self, layers: &crate::sorting_layers::SortingLayers) -> i32 {
        self.layer_sort_key(0, layers)
    }

    /// Where a layer draws: the Tilemap's Sorting Order plus the layer's.
    pub fn layer_sort_key(
        &self,
        layer: usize,
        layers: &crate::sorting_layers::SortingLayers,
    ) -> i32 {
        let offset = self.layers.get(layer).map_or(0, |layer| layer.order);
        let order = self
            .sorting_order
            .saturating_add(offset)
            .clamp(*Self::SORTING_ORDER.start(), *Self::SORTING_ORDER.end());
        layers.sort_key(self.sorting_layer, order)
    }

    /// The ID the first layer's mesh and material take in a draw plan.
    pub fn draw_id(component_id: &str) -> String {
        format!("tilemap.{component_id}")
    }

    /// The ID a layer's mesh and material take: `tilemap.<component id>`
    /// for the first, with `#<index>` after it for the others.
    pub fn layer_draw_id(component_id: &str, layer: usize) -> String {
        if layer == 0 {
            Self::draw_id(component_id)
        } else {
            format!("tilemap.{component_id}#{layer}")
        }
    }

    /// The ID the cells of animated tile `item` on a layer draw under: the
    /// layer's, with `~<item>` after it.
    pub fn animated_draw_id(component_id: &str, layer: usize, item: usize) -> String {
        format!("{}~{item}", Self::layer_draw_id(component_id, layer))
    }

    /// One draw per shown layer with still tiles, first to last, under the
    /// object's pose, each followed by one draw per animated tile painted
    /// on that layer. Each names its generated mesh and material by
    /// `layer_draw_id` or `animated_draw_id` and carries its layer's sort
    /// key. A map without animated tiles draws one mesh per layer.
    pub fn draws(
        &self,
        object: &crate::component_scene::ObjectNode,
        component_id: &str,
        sorting: &crate::sorting_layers::SortingLayers,
    ) -> Vec<TileDraw> {
        let draw = |id: String, mesh: Arc<Mesh>, sort_key: i32| {
            let mut draw =
                crate::Object::procedural(object.id.clone(), Some(object.name.clone()), None);
            draw.transform = object.transform.clone();
            draw.color = [1.0; 4];
            draw.mesh = Some(id.clone());
            draw.material = Some(id);
            TileDraw {
                object: draw,
                mesh,
                sort_key,
            }
        };
        let mut draws = Vec::new();
        for index in (0..self.layers.len()).filter(|&index| self.layers[index].visible) {
            let Some(meshes) = self.layer_meshes(index) else {
                continue;
            };
            let sort_key = self.layer_sort_key(index, sorting);
            if let Some(mesh) = meshes.still {
                draws.push(draw(
                    Self::layer_draw_id(component_id, index),
                    mesh,
                    sort_key,
                ));
            }
            for (item, mesh) in meshes.animated {
                let id = Self::animated_draw_id(component_id, index, item);
                draws.push(draw(id, mesh, sort_key));
            }
        }
        draws
    }

    /// The animated tiles' draws `draws` makes, as (draw ID, layer, item
    /// in `animated_tiles`); none in a map without animated tiles.
    pub fn animated_draws(&self, component_id: &str) -> Vec<(String, usize, usize)> {
        if self.animated_tiles.is_empty() {
            return Vec::new();
        }
        (0..self.layers.len())
            .filter(|&index| self.layers[index].visible)
            .flat_map(|index| {
                let meshes = self.layer_meshes(index).unwrap_or_default();
                meshes.animated.into_iter().map(move |(item, _)| {
                    let id = Self::animated_draw_id(component_id, index, item);
                    (id, index, item)
                })
            })
            .collect()
    }

    /// Unlit or lit by Light 2Ds, blended and seen from both sides, sampling texels as squares.
    pub fn material(&self) -> OpaqueMaterial {
        OpaqueMaterial {
            tint: [self.color[0], self.color[1], self.color[2]],
            opacity: self.color[3],
            alpha_mode: AlphaMode::Blend,
            double_sided: true,
            base_color_texture: self.texture.clone(),
            address: TextureAddress::Clamp,
            filter: TextureFilter::Nearest,
            response: MaterialResponse::sprite(self.lit),
            ..OpaqueMaterial::default()
        }
    }

    /// The first layer's mesh; see `layer_mesh`.
    pub fn mesh(&self) -> Option<Arc<Mesh>> {
        self.layer_mesh(0)
    }

    /// One quad per painted cell of a layer that holds no animated tile,
    /// facing +Z, or none when there is no such cell. Built once per set of
    /// cells and layout; copies of the scene share the result.
    pub fn layer_mesh(&self, layer: usize) -> Option<Arc<Mesh>> {
        self.layer_meshes(layer)?.still
    }

    /// A layer's still and animated meshes, built once per set of cells,
    /// layout and animated tiles' first frames.
    fn layer_meshes(&self, layer: usize) -> Option<LayerMeshes> {
        let cells = self.layers.get(layer)?.cells.clone();
        let key = MeshKey {
            columns: self.columns,
            rows: self.rows,
            cell_size: self.cell_size.to_bits(),
            width: self.width,
            height: self.height,
            animated: self
                .animated_tiles
                .iter()
                .map(|item| (item.tile, item.frames.first().copied().unwrap_or(item.tile)))
                .collect(),
        };
        let mut cached = cells.0.mesh.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((built, meshes)) = cached.as_ref() {
            if *built == key {
                return Some(meshes.clone());
            }
        }
        let meshes = self.build_meshes(&cells, &key.animated);
        *cached = Some((key, meshes.clone()));
        Some(meshes)
    }

    /// The still mesh of cells holding no animated tile, then one mesh per
    /// animated tile painted on the layer, its quads sampling its first
    /// frame. Without animated tiles, one mesh of every painted cell.
    fn build_meshes(&self, cells: &TileCells, animated: &[(u16, u16)]) -> LayerMeshes {
        if animated.is_empty() {
            return LayerMeshes {
                still: self.build_mesh(cells, Some).map(Arc::new),
                animated: Vec::new(),
            };
        }
        let still = |cell: u16| (!animated.iter().any(|&(tile, _)| tile == cell)).then_some(cell);
        LayerMeshes {
            still: self.build_mesh(cells, still).map(Arc::new),
            animated: animated
                .iter()
                .enumerate()
                .filter_map(|(item, &(tile, first))| {
                    let mesh = self.build_mesh(cells, |cell| (cell == tile).then_some(first))?;
                    Some((item, Arc::new(mesh)))
                })
                .collect(),
        }
    }

    /// One quad per painted cell `pick` keeps, sampling the sheet tile it
    /// returns.
    fn build_mesh(&self, cells: &TileCells, pick: impl Fn(u16) -> Option<u16>) -> Option<Mesh> {
        let painted = cells
            .as_slice()
            .iter()
            .filter(|&&c| c != 0 && pick(c).is_some())
            .count();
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
        for (index, &cell) in cells.as_slice().iter().enumerate() {
            if cell == 0 {
                continue;
            }
            let Some(cell) = pick(cell) else {
                continue;
            };
            let tile = (u32::from(cell.max(1)) - 1).min(columns * rows - 1);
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
            shapes: Vec::new(),
            terrain: false,
        })
    }

    /// The cells joined to (x, y) side by side that hold its tile, or any
    /// tile of its rule tile, (x, y) first. Refused off the map, or when the region has more than `limit`
    /// cells: the walk stops there, so it never visits more.
    pub fn region(
        &self,
        layer: usize,
        x: u32,
        y: u32,
        limit: usize,
    ) -> Result<Vec<(u32, u32)>, String> {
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
        let target = class(self.cell(layer, x, y));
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
                if !seen[index] && class(self.cell(layer, nx, ny)) == target {
                    seen[index] = true;
                    stack.push((nx, ny));
                }
            }
        }
        Ok(region)
    }

    /// A layer's painted cells as few rectangles: each grows right, then
    /// up, over cells no earlier rectangle took. A side never passes
    /// `max_run` cells.
    pub fn solid_rectangles(&self, layer: usize, max_run: u32) -> Vec<CellRect> {
        self.rectangles_of(layer, max_run, |cell| cell != 0)
    }

    /// Like `solid_rectangles`, over the cells `keep` accepts.
    fn rectangles_of(
        &self,
        layer: usize,
        max_run: u32,
        keep: impl Fn(u16) -> bool,
    ) -> Vec<CellRect> {
        let (width, height) = (self.width, self.height);
        let cells = self.layer_cells(layer).as_slice();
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

    /// Whether any layer has Collision on.
    pub fn collides(&self) -> bool {
        self.layers.iter().any(|layer| layer.collision)
    }

    /// The boxes of every layer with Collision on, layer by layer. Each
    /// layer's boxes are its own; boxes of two layers may overlap.
    pub fn colliders(&self) -> Vec<(Collider, bool)> {
        (0..self.layers.len())
            .filter(|&index| self.layers[index].collision)
            .flat_map(|index| self.layer_colliders(index))
            .collect()
    }

    /// One blocking box per painted rectangle of a layer, one unit deep.
    /// Each side stays within a Box Collider's limits.
    ///
    /// Each box says whether it is a one-way platform. Solid boxes come
    /// first, so a map without One Way tiles keeps its boxes and their order.
    fn layer_colliders(&self, layer: usize) -> Vec<(Collider, bool)> {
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
            return boxes(self.solid_rectangles(layer, max_run), false).collect();
        }
        let solid = self.rectangles_of(layer, max_run, |cell| cell != 0 && !one_way(cell));
        let platforms = self.rectangles_of(layer, max_run, |cell| cell != 0 && one_way(cell));
        boxes(solid, false).chain(boxes(platforms, true)).collect()
    }
}

/// One layer's draw: the draw row, its generated mesh and its sort key.
pub struct TileDraw {
    pub object: crate::Object,
    pub mesh: Arc<Mesh>,
    pub sort_key: i32,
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

    /// These and `more`, which take the place of any with the same ID.
    pub(crate) fn with(&self, more: impl IntoIterator<Item = (String, Arc<Mesh>)>) -> Self {
        let mut meshes = self.0.as_deref().cloned().unwrap_or_default();
        meshes.extend(more);
        Self::new(meshes)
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
        tilemap.layers[0].cells = tilemap.painted(0, painted.iter().copied()).unwrap();
        tilemap
    }

    fn solid(mut tilemap: Tilemap) -> Tilemap {
        tilemap.layers[0].collision = true;
        tilemap
    }

    #[test]
    fn a_tilemap_round_trips_and_is_validated_by_field() {
        let tilemap = solid(Tilemap {
            texture: Some("tiles".into()),
            sorting_order: -2,
            ..map(3, 2, &[(0, 0, 1), (2, 1, 8)])
        });
        tilemap.validate("ground").unwrap();
        let wire = serde_json::to_value(&tilemap).unwrap();
        // Six little-endian u16 values: 1, 0, 0, 0, 0, 8.
        assert_eq!(wire["cells"], "AQAAAAAAAAAAAAgA");
        let back: Tilemap = serde_json::from_value(wire).unwrap();
        assert_eq!(back, tilemap);
        assert_eq!(
            (back.cell(0, 0, 0), back.cell(0, 2, 1), back.cell(0, 1, 0)),
            (1, 8, 0)
        );
        assert_eq!(back.cell(0, 9, 9), 0);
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
            t.layers[0].cells = TileCells::new(vec![9, 0, 0, 0, 0, 0])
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
        assert!(tilemap
            .painted(0, [(3, 0, 1)])
            .unwrap_err()
            .contains("(3, 0)"));
        assert!(tilemap
            .painted(0, [(0, 0, 9)])
            .unwrap_err()
            .contains("Tile 9"));
        let mut resized = tilemap.clone();
        resized.layers[0].cells = tilemap.painted(0, [(2, 1, 5), (0, 0, 2)]).unwrap();
        resized.resize(2, 3);
        assert_eq!(resized.layers[0].cells.as_slice(), [2, 0, 0, 0, 0, 0]);
        assert_eq!((resized.width, resized.height), (2, 3));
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
        let copy = solid(Tilemap {
            color: [0.5; 4],
            sorting_order: 3,
            ..tilemap.clone()
        });
        assert!(Arc::ptr_eq(&first, &copy.mesh().unwrap()));
        // Layout or a painted cell builds another.
        let wider = Tilemap {
            cell_size: 2.0,
            ..tilemap.clone()
        };
        assert!(!Arc::ptr_eq(&first, &wider.mesh().unwrap()));
        let mut repainted = tilemap.clone();
        repainted.layers[0].cells = tilemap.painted(0, [(1, 0, 2)]).unwrap();
        assert_eq!(repainted.mesh().unwrap().vertices.len(), 8);
    }

    #[test]
    fn one_way_tiles_make_their_own_boxes_after_the_solid_ones() {
        // Tile 2 is a one-way ledge beside solid tile 1 on one row.
        let mut tilemap = map(4, 2, &[(0, 0, 1), (1, 0, 1), (2, 0, 2), (3, 0, 2)]);
        tilemap.layers[0].collision = true;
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
        let mut ones = tilemap.region(0, 0, 0, 100).unwrap();
        assert_eq!(ones[0], (0, 0));
        ones.sort_unstable();
        assert_eq!(
            ones,
            [(0, 0), (0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)]
        );
        // The empty hole at (1, 1) touches no other empty cell side by side.
        assert_eq!(tilemap.region(0, 1, 1, 100).unwrap(), [(1, 1)]);
        let mut empty = tilemap.region(0, 3, 0, 100).unwrap();
        empty.sort_unstable();
        assert_eq!(empty, [(2, 2), (3, 0), (3, 1), (3, 2)]);
        // The bound refuses a larger region; off the map is refused.
        assert!(tilemap.region(0, 0, 0, 7).is_ok());
        let error = tilemap.region(0, 0, 0, 6).unwrap_err();
        assert!(error.contains("more than 6 cells"), "{error}");
        assert!(tilemap
            .region(0, 4, 0, 100)
            .unwrap_err()
            .contains("outside"));
        // The largest map fills whole within the map's own cell count.
        let big = Tilemap {
            width: 256,
            height: 256,
            ..Tilemap::default()
        };
        assert_eq!(big.region(0, 10, 10, MAX_CELLS).unwrap().len(), MAX_CELLS);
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
        assert_eq!(
            tilemap.solid_rectangles(0, 256),
            [[0, 0, 1, 3], [1, 2, 2, 1]]
        );
        // A full row merges, and a run limit splits it.
        let row = map(
            5,
            1,
            &[(0, 0, 1), (1, 0, 1), (2, 0, 1), (3, 0, 1), (4, 0, 1)],
        );
        assert_eq!(row.solid_rectangles(0, 256), [[0, 0, 5, 1]]);
        assert_eq!(
            row.solid_rectangles(0, 2),
            [[0, 0, 2, 1], [2, 0, 2, 1], [4, 0, 1, 1]]
        );
        // Colliders: none without Collision; boxes one unit deep around each.
        assert!(tilemap.colliders().is_empty());
        let blocking = solid(Tilemap {
            cell_size: 2.0,
            ..tilemap
        });
        let boxes: Vec<_> = blocking.colliders().into_iter().map(|(b, _)| b).collect();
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
        let mut big = solid(Tilemap {
            cell_size: 32.0,
            width: 256,
            height: 256,
            ..Tilemap::default()
        });
        big.layers[0].cells = TileCells::new(vec![1; MAX_CELLS]);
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
        tilemap.layers[0].cells = tilemap.painted(0, [(2, 1, 3)]).unwrap();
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

#[cfg(test)]
#[path = "tilemap_layers_tests.rs"]
mod layers_tests;
