//! A flat, unlit picture in the world: the Sprite Renderer component.
use crate::{validate_id, AlphaMode, MaterialResponse, OpaqueMaterial, SceneError, TextureAddress};
use glam::{DMat4, DVec4};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// Draws a texture on a quad in the object's XY plane. Where the texture
/// is transparent the sprite is too; nearer sprites draw over farther ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteRenderer {
    /// Base Color texture asset, or none for a plain rectangle.
    pub texture: Option<String>,
    /// Multiplies the texture, alpha included.
    pub color: [f32; 4],
    /// Width and height in scene units, before the object's scale.
    pub size: [f32; 2],
    pub flip_x: bool,
    pub flip_y: bool,
    /// The texture is a grid sheet of this many cells across.
    #[serde(skip_serializing_if = "is_one")]
    pub columns: u32,
    /// And this many down.
    #[serde(skip_serializing_if = "is_one")]
    pub rows: u32,
    /// The cell shown, counted left to right, then top to bottom.
    #[serde(skip_serializing_if = "is_zero")]
    pub frame: u32,
    /// Higher draws over lower, before distance is considered.
    #[serde(skip_serializing_if = "is_zero_order")]
    pub sorting_order: i32,
    /// The project Sorting Layer by ID; layers draw before Sorting Order.
    #[serde(skip_serializing_if = "crate::sorting_layers::is_default_layer")]
    pub sorting_layer: u32,
    /// Plays a run of cells without a script.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animation: Option<SpriteAnimation>,
}

fn is_one(value: &u32) -> bool {
    *value == 1
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

fn is_zero_order(value: &i32) -> bool {
    *value == 0
}

impl Default for SpriteRenderer {
    fn default() -> Self {
        Self {
            texture: None,
            color: [1.0; 4],
            size: [1.0; 2],
            flip_x: false,
            flip_y: false,
            columns: 1,
            rows: 1,
            frame: 0,
            sorting_order: 0,
            sorting_layer: 0,
            animation: None,
        }
    }
}

/// Steps through the cells from First Frame to Last Frame at a steady rate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteAnimation {
    /// Frames per second, 0.1 to 240.
    pub fps: f32,
    pub first: u32,
    /// The last cell played; none plays to the end of the sheet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<u32>,
    pub looping: bool,
    pub play_on_start: bool,
}

impl Default for SpriteAnimation {
    fn default() -> Self {
        Self {
            fps: 12.0,
            first: 0,
            last: None,
            looping: true,
            play_on_start: true,
        }
    }
}

impl SpriteAnimation {
    pub const FPS: std::ops::RangeInclusive<f32> = 0.1..=240.0;

    /// First and last cell played on a sheet of `cells`, ordered and inside it.
    pub fn range(&self, cells: u32) -> (u32, u32) {
        let end = cells.max(1) - 1;
        let last = self.last.unwrap_or(end).min(end);
        (self.first.min(last), last)
    }
}

/// What a frame draws differently for one sprite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteDraw {
    /// Replaces the material's texture transform: tiling, then offset.
    pub uv_transform: Option<[f32; 4]>,
    pub sorting_order: i32,
}

/// Per-frame sprite draws that differ from their materials, keyed by
/// material ID. A frame carries one only when a sprite animates, was changed
/// by a script, or has a Sorting Order other than 0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpriteFrame(pub HashMap<String, SpriteDraw>);

impl SpriteFrame {
    /// The authored Sorting Orders of `(component id, sprite)` pairs, or
    /// none when all are 0.
    pub fn sorting_orders<'a>(
        sprites: impl IntoIterator<Item = (&'a str, &'a SpriteRenderer)>,
        layers: &crate::sorting_layers::SortingLayers,
    ) -> Option<Arc<Self>> {
        let draws: HashMap<_, _> = sprites
            .into_iter()
            .map(|(id, sprite)| (id, sprite.sort_key(layers)))
            .filter(|(_, key)| *key != 0)
            .map(|(id, sorting_order)| {
                let draw = SpriteDraw {
                    uv_transform: None,
                    sorting_order,
                };
                (SpriteRenderer::material_id(id), draw)
            })
            .collect();
        (!draws.is_empty()).then(|| Arc::new(Self(draws)))
    }

    /// `table` with the non-zero Sorting Orders of `(component id, order)`
    /// tilemaps added, keyed by their material IDs.
    pub fn with_tilemap_orders(
        table: Option<Arc<Self>>,
        tilemaps: &[(&str, i32)],
    ) -> Option<Arc<Self>> {
        let mut orders = tilemaps.iter().filter(|(_, order)| *order != 0).peekable();
        if orders.peek().is_none() {
            return table;
        }
        let mut table = table
            .map(|table| table.as_ref().clone())
            .unwrap_or_default();
        for (id, order) in orders {
            let draw = SpriteDraw {
                uv_transform: None,
                sorting_order: *order,
            };
            table.0.insert(crate::tilemap::Tilemap::draw_id(id), draw);
        }
        Some(Arc::new(table))
    }

    /// `table` with the Sorting Orders of `(material id, order)` draws
    /// added, such as decals'.
    pub fn with_material_orders(
        table: Option<Arc<Self>>,
        orders: Vec<(String, i32)>,
    ) -> Option<Arc<Self>> {
        if orders.is_empty() {
            return table;
        }
        let mut table = table
            .map(|table| table.as_ref().clone())
            .unwrap_or_default();
        for (material, sorting_order) in orders {
            let draw = SpriteDraw {
                uv_transform: None,
                sorting_order,
            };
            table.0.insert(material, draw);
        }
        Some(Arc::new(table))
    }

    pub fn get(&self, material: &str) -> Option<&SpriteDraw> {
        self.0.get(material)
    }
}

impl SpriteRenderer {
    /// Where it draws among blended draws: Sorting Layer, then Order.
    pub fn sort_key(&self, layers: &crate::sorting_layers::SortingLayers) -> i32 {
        layers.sort_key(self.sorting_layer, self.sorting_order)
    }

    /// Largest side of a sprite, in scene units.
    pub const MAX_SIZE: f32 = 10_000.0;
    /// Most columns or rows in a sheet.
    pub const MAX_CELLS: u32 = 256;
    /// Unity's Order in Layer range.
    pub const SORTING_ORDER: std::ops::RangeInclusive<i32> = -32_768..=32_767;

    /// Cells in the sheet.
    pub fn cells(&self) -> u32 {
        self.columns.clamp(1, Self::MAX_CELLS) * self.rows.clamp(1, Self::MAX_CELLS)
    }

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid =
            |field| SceneError::Invalid(format!("Sprite Renderer {id} has invalid {field}."));
        if let Some(texture) = &self.texture {
            validate_id(texture)?;
        }
        if !self.color.iter().all(|value| (0.0..=1.0).contains(value)) {
            return Err(invalid("color"));
        }
        if !self
            .size
            .iter()
            .all(|side| *side > 0.0 && *side <= Self::MAX_SIZE)
        {
            return Err(invalid("size"));
        }
        let grid = 1..=Self::MAX_CELLS;
        if !grid.contains(&self.columns) {
            return Err(invalid("columns"));
        }
        if !grid.contains(&self.rows) {
            return Err(invalid("rows"));
        }
        let cells = self.cells();
        if self.frame >= cells {
            return Err(invalid("frame"));
        }
        if !Self::SORTING_ORDER.contains(&self.sorting_order) {
            return Err(invalid("sorting_order"));
        }
        if let Some(animation) = &self.animation {
            if !SpriteAnimation::FPS.contains(&animation.fps) {
                return Err(invalid("animation fps"));
            }
            let last = animation.last.unwrap_or(cells - 1);
            if last >= cells || animation.first > last {
                return Err(invalid("animation frames"));
            }
        }
        Ok(())
    }

    /// The ID its material takes in a draw plan.
    pub fn material_id(component_id: &str) -> String {
        format!("sprite.{component_id}")
    }

    /// The texture transform that shows one cell, as tiling then offset.
    /// Sampled v = 0 is the sprite's top edge. A flip negates that axis's
    /// tiling and starts from the cell's far edge, so it stays in the cell.
    pub fn uv_transform(&self, frame: u32) -> [f32; 4] {
        self.uv_transform_flipped(frame, self.flip_x, self.flip_y)
    }

    pub fn uv_transform_flipped(&self, frame: u32, flip_x: bool, flip_y: bool) -> [f32; 4] {
        let columns = self.columns.clamp(1, Self::MAX_CELLS);
        let rows = self.rows.clamp(1, Self::MAX_CELLS);
        let frame = frame.min(columns * rows - 1);
        let axis = |cell: u32, count: u32, flip: bool| {
            let step = 1.0 / count as f32;
            let start = cell as f32 * step;
            if flip {
                (-step, start + step)
            } else {
                (step, start)
            }
        };
        let (x, u) = axis(frame % columns, columns, flip_x);
        let (y, v) = axis(frame / columns, rows, flip_y);
        [x, y, u, v]
    }

    /// Unlit, blended and seen from both sides, showing the authored cell.
    /// Every cell, flipped or not, lies inside the texture, so it clamps.
    pub fn material(&self) -> OpaqueMaterial {
        let [x, y, u, v] = self.uv_transform(self.frame);
        OpaqueMaterial {
            tint: [self.color[0], self.color[1], self.color[2]],
            opacity: self.color[3],
            alpha_mode: AlphaMode::Blend,
            double_sided: true,
            base_color_texture: self.texture.clone(),
            uv_tiling: [x, y],
            uv_offset: [u, v],
            address: TextureAddress::Clamp,
            response: MaterialResponse::Unlit,
            ..OpaqueMaterial::default()
        }
    }

    /// Takes the built-in Plane, 10 by 10 in XZ facing +Y, to this sprite's
    /// rectangle in XY facing +Z: the plane's X stays X and its Z becomes
    /// down, which puts the texture's top row on the sprite's top edge. The
    /// determinant is positive.
    pub fn plane_matrix(&self) -> DMat4 {
        let [width, height] = self.size.map(|side| f64::from(side) / 10.0);
        DMat4::from_cols(
            DVec4::new(width, 0.0, 0.0, 0.0),
            DVec4::new(0.0, 0.0, 1.0, 0.0),
            DVec4::new(0.0, -height, 0.0, 0.0),
            DVec4::W,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn a_sprite_round_trips_and_is_bounded() {
        let sprite = SpriteRenderer {
            texture: Some("hero".into()),
            color: [1.0, 0.5, 0.25, 0.8],
            size: [2.0, 3.0],
            flip_x: true,
            flip_y: false,
            ..SpriteRenderer::default()
        };
        sprite.validate("s").unwrap();
        let wire = serde_json::to_value(&sprite).unwrap();
        assert_eq!(
            serde_json::from_value::<SpriteRenderer>(wire).unwrap(),
            sprite
        );
        let empty: SpriteRenderer = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, SpriteRenderer::default());
        empty.validate("s").unwrap();
        let reject = |field: &str, change: fn(&mut SpriteRenderer)| {
            let mut sprite = SpriteRenderer::default();
            change(&mut sprite);
            let error = sprite.validate("hero-sprite").unwrap_err().to_string();
            assert!(
                error.contains(&format!("hero-sprite has invalid {field}")),
                "{error}"
            );
        };
        reject("color", |s| s.color[3] = 1.5);
        reject("color", |s| s.color[0] = f32::NAN);
        reject("size", |s| s.size = [0.0, 1.0]);
        reject("size", |s| s.size = [1.0, -2.0]);
        reject("size", |s| s.size = [1.0, 10_001.0]);
        reject("size", |s| s.size = [f32::NAN, 1.0]);
        let bad = SpriteRenderer {
            texture: Some("bad id".into()),
            ..SpriteRenderer::default()
        };
        assert!(bad.validate("s").is_err());
    }

    #[test]
    fn its_material_is_unlit_blended_and_mirrors_for_a_flip() {
        let plain = SpriteRenderer {
            texture: Some("hero".into()),
            color: [0.2, 0.4, 0.6, 0.5],
            ..SpriteRenderer::default()
        };
        let material = plain.material();
        assert_eq!(material.response, MaterialResponse::Unlit);
        assert_eq!(material.alpha_mode, AlphaMode::Blend);
        assert!(material.double_sided);
        assert_eq!((material.tint, material.opacity), ([0.2, 0.4, 0.6], 0.5));
        assert_eq!(material.base_color_texture.as_deref(), Some("hero"));
        assert_eq!(material.uv_tiling, [1.0, 1.0]);
        assert_eq!(material.uv_offset, [0.0, 0.0]);
        assert_eq!(material.address, TextureAddress::Clamp);
        // A flip runs the coordinate from 1 down to 0, inside the texture.
        let flipped = SpriteRenderer {
            flip_x: true,
            ..plain.clone()
        }
        .material();
        assert_eq!(flipped.uv_tiling, [-1.0, 1.0]);
        assert_eq!(flipped.uv_offset, [1.0, 0.0]);
        assert_eq!(flipped.address, TextureAddress::Clamp);
        let both = SpriteRenderer {
            flip_x: true,
            flip_y: true,
            ..plain
        }
        .material();
        assert_eq!(both.uv_tiling, [-1.0, -1.0]);
        assert_eq!(both.uv_offset, [1.0, 1.0]);
        assert_eq!(
            SpriteRenderer::material_id("hero-sprite"),
            "sprite.hero-sprite"
        );
    }

    #[test]
    fn each_cell_of_a_four_by_two_sheet_maps_to_its_own_rectangle() {
        let sheet = SpriteRenderer {
            columns: 4,
            rows: 2,
            ..SpriteRenderer::default()
        };
        // The texture coordinates a corner of the sprite samples: the shader
        // computes (u, 1 - v) * tiling + offset, where 1 - v is 0 at the top.
        let corner = |[x, y, u, v]: [f32; 4], right: bool, bottom: bool| {
            let (s, t) = (f32::from(u8::from(right)), f32::from(u8::from(bottom)));
            [s * x + u, t * y + v]
        };
        for frame in 0..8 {
            let (column, row) = ((frame % 4) as f32, (frame / 4) as f32);
            let plain = sheet.uv_transform(frame);
            assert_eq!(corner(plain, false, false), [column / 4.0, row / 2.0]);
            assert_eq!(
                corner(plain, true, true),
                [(column + 1.0) / 4.0, (row + 1.0) / 2.0]
            );
            // A flip swaps the cell's edges and stays inside it.
            let flipped = sheet.uv_transform_flipped(frame, true, false);
            assert_eq!(
                corner(flipped, false, false),
                [(column + 1.0) / 4.0, row / 2.0]
            );
            assert_eq!(
                corner(flipped, true, true),
                [column / 4.0, (row + 1.0) / 2.0]
            );
            let upside_down = sheet.uv_transform_flipped(frame, false, true);
            assert_eq!(
                corner(upside_down, false, false),
                [column / 4.0, (row + 1.0) / 2.0]
            );
            assert_eq!(
                corner(upside_down, true, true),
                [(column + 1.0) / 4.0, row / 2.0]
            );
        }
        assert_eq!(sheet.uv_transform(5), [0.25, 0.5, 0.25, 0.5]);
        // The authored flips and frame reach the material.
        let authored = SpriteRenderer {
            frame: 6,
            flip_x: true,
            ..sheet.clone()
        };
        let material = authored.material();
        assert_eq!(material.uv_tiling, [-0.25, 0.5]);
        assert_eq!(material.uv_offset, [0.75, 0.5]);
        // An out-of-range frame shows the last cell rather than another texture region.
        assert_eq!(sheet.uv_transform(99), sheet.uv_transform(7));
    }

    #[test]
    fn sheet_fields_are_optional_validated_and_omitted_at_their_defaults() {
        let wire = serde_json::to_value(SpriteRenderer::default()).unwrap();
        let keys: Vec<_> = wire.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["color", "flip_x", "flip_y", "size", "texture"]);
        let sheet: SpriteRenderer = serde_json::from_str(
            r#"{"columns":4,"rows":2,"frame":3,"sorting_order":-2,
                "animation":{"fps":8,"first":1,"last":6,"looping":false}}"#,
        )
        .unwrap();
        sheet.validate("s").unwrap();
        let animation = sheet.animation.as_ref().unwrap();
        assert!(animation.play_on_start, "omitted fields take their default");
        assert_eq!(animation.range(sheet.cells()), (1, 6));
        assert_eq!(SpriteAnimation::default().range(8), (0, 7));
        let wire = serde_json::to_value(&sheet).unwrap();
        assert_eq!(
            serde_json::from_value::<SpriteRenderer>(wire).unwrap(),
            sheet
        );
        let reject = |field: &str, change: fn(&mut SpriteRenderer)| {
            let mut sprite = sheet.clone();
            change(&mut sprite);
            let error = sprite.validate("s").unwrap_err().to_string();
            assert!(error.contains(&format!("invalid {field}")), "{error}");
        };
        reject("columns", |s| s.columns = 0);
        reject("columns", |s| s.columns = 257);
        reject("rows", |s| s.rows = 0);
        reject("frame", |s| s.frame = 8);
        reject("sorting_order", |s| s.sorting_order = 40_000);
        reject("animation fps", |s| s.animation.as_mut().unwrap().fps = 0.0);
        reject("animation fps", |s| {
            s.animation.as_mut().unwrap().fps = f32::NAN
        });
        reject("animation frames", |s| {
            s.animation.as_mut().unwrap().last = Some(8)
        });
        reject("animation frames", |s| {
            s.animation.as_mut().unwrap().first = 7
        });
        assert!(serde_json::from_str::<SpriteRenderer>(r#"{"order":3}"#).is_err());
        assert!(serde_json::from_str::<SpriteRenderer>(r#"{"animation":{"speed":3}}"#).is_err());
    }

    #[test]
    fn sorting_orders_are_listed_only_when_one_is_not_zero() {
        let plain = SpriteRenderer::default();
        let front = SpriteRenderer {
            sorting_order: 3,
            ..SpriteRenderer::default()
        };
        let none = crate::sorting_layers::SortingLayers::default();
        assert!(SpriteFrame::sorting_orders([("a", &plain)], &none).is_none());
        // A layer the project does not have draws as Default, unchanged.
        let missing = SpriteRenderer {
            sorting_layer: 4,
            ..SpriteRenderer::default()
        };
        assert!(SpriteFrame::sorting_orders([("a", &missing)], &none).is_none());
        let frame = SpriteFrame::sorting_orders([("a", &plain), ("b", &front)], &none).unwrap();
        assert_eq!(frame.0.len(), 1);
        assert_eq!(
            frame.get("sprite.b"),
            Some(&SpriteDraw {
                uv_transform: None,
                sorting_order: 3
            })
        );
        // On a layer behind Default, order 3 sorts behind Default's order 0.
        let (layers, back) = none.added("Background").unwrap();
        let layers = layers
            .replaced(vec![
                layers.get(back).unwrap().clone(),
                layers.get(0).unwrap().clone(),
            ])
            .unwrap();
        let behind = SpriteRenderer {
            sorting_layer: back,
            ..front.clone()
        };
        let frame = SpriteFrame::sorting_orders([("a", &plain), ("b", &behind)], &layers).unwrap();
        assert!(frame.get("sprite.a").is_none());
        assert!(frame.get("sprite.b").unwrap().sorting_order < 0);
    }

    #[test]
    fn the_plane_becomes_the_sprites_rectangle_in_xy() {
        let sprite = SpriteRenderer {
            size: [2.0, 3.0],
            ..SpriteRenderer::default()
        };
        let matrix = sprite.plane_matrix();
        // The plane's far-left corner is the sprite's top left, and its
        // upward normal becomes the sprite's +Z face.
        let top_left = matrix.transform_point3(DVec3::new(-5.0, 0.0, -5.0));
        let bottom_right = matrix.transform_point3(DVec3::new(5.0, 0.0, 5.0));
        assert_eq!(matrix.transform_vector3(DVec3::Y), DVec3::Z);
        assert!(
            (top_left - DVec3::new(-1.0, 1.5, 0.0)).length() < 1e-12,
            "{top_left}"
        );
        assert!(
            (bottom_right - DVec3::new(1.0, -1.5, 0.0)).length() < 1e-12,
            "{bottom_right}"
        );
        assert!(matrix.determinant() > 0.0, "the renderer needs it positive");
    }
}
