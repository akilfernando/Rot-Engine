//! A flat, unlit picture in the world: the Sprite Renderer component.
use crate::sprite_clip::{ClipFrames, ClipMode, Playback, SpriteClip};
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
    /// The sheet's width and height in pixels when its frames were cut.
    #[serde(skip_serializing_if = "is_no_size")]
    pub sheet_size: [u32; 2],
    /// Rectangles cut from the sheet. When there are any, Frame and clips
    /// count these instead of the grid's cells, and each sets its own size.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<SheetFrame>,
    /// A frame's pixels per scene unit; 100 as in Unity.
    #[serde(skip_serializing_if = "is_default_pixels_per_unit")]
    pub pixels_per_unit: f32,
    /// Named runs of frames that scripts play by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<SpriteClip>,
    /// The clip that plays when Play starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_clip: Option<String>,
    /// Light 2Ds light it; off shows the picture's own colours.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lit: bool,
    /// The 2D rig, a mesh asset, drawn in place of the rectangle and bent
    /// by the bones of the Skin beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
}

/// One frame cut from the sheet: a rectangle of its pixels and the point of
/// it that sits on the object's origin.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetFrame {
    /// Left, top, width and height in pixels from the sheet's top-left corner.
    pub rect: [u32; 4],
    /// Across from the left and up from the bottom, 0 to 1 inside the
    /// rectangle: [0.5, 0] is the bottom centre.
    #[serde(
        default = "SheetFrame::center",
        skip_serializing_if = "SheetFrame::is_center"
    )]
    pub pivot: [f32; 2],
}

impl SheetFrame {
    pub const CENTER: [f32; 2] = [0.5, 0.5];
    /// How far outside its rectangle a pivot may sit, in rectangle sizes.
    pub const PIVOT: std::ops::RangeInclusive<f32> = -10.0..=10.0;

    fn center() -> [f32; 2] {
        Self::CENTER
    }

    fn is_center(pivot: &[f32; 2]) -> bool {
        *pivot == Self::CENTER
    }

    pub fn new(rect: [u32; 4]) -> Self {
        Self {
            rect,
            pivot: Self::CENTER,
        }
    }
}

fn is_no_size(size: &[u32; 2]) -> bool {
    *size == [0; 2]
}

fn is_default_pixels_per_unit(value: &f32) -> bool {
    *value == SpriteRenderer::PIXELS_PER_UNIT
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
            sheet_size: [0; 2],
            frames: Vec::new(),
            pixels_per_unit: Self::PIXELS_PER_UNIT,
            clips: Vec::new(),
            default_clip: None,
            lit: false,
            rig: None,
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
    /// Scales and moves the drawn rectangle from the authored frame's to
    /// the shown frame's: x and y scale, then x and y offset, in the
    /// authored rectangle's widths and heights.
    pub quad: Option<[f32; 4]>,
    pub sorting_order: i32,
    /// The flips of a sprite with a rig, which mirror its bent mesh in
    /// place of its picture and rectangle.
    pub flips: Option<[bool; 2]>,
}

impl SpriteDraw {
    /// The matrix the renderer applies under the draw's own, in the built-in
    /// Plane's space (10 by 10 in XZ, with Z down the sprite).
    pub fn quad_matrix(&self) -> Option<glam::Mat4> {
        let [x, y, right, up] = self.quad?;
        Some(glam::Mat4::from_cols(
            glam::Vec4::new(x, 0.0, 0.0, 0.0),
            glam::Vec4::Y,
            glam::Vec4::new(0.0, 0.0, y, 0.0),
            glam::Vec4::new(10.0 * right, 0.0, -10.0 * up, 1.0),
        ))
    }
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
                    quad: None,
                    sorting_order,
                    flips: None,
                };
                (SpriteRenderer::material_id(id), draw)
            })
            .collect();
        (!draws.is_empty()).then(|| Arc::new(Self(draws)))
    }

    /// `table` with the non-zero sort keys of `(material id, key)` tilemap
    /// layers added.
    pub fn with_tilemap_orders(
        table: Option<Arc<Self>>,
        tilemaps: &[(String, i32)],
    ) -> Option<Arc<Self>> {
        let mut orders = tilemaps.iter().filter(|(_, order)| *order != 0).peekable();
        if orders.peek().is_none() {
            return table;
        }
        let mut table = table
            .map(|table| table.as_ref().clone())
            .unwrap_or_default();
        // An animated tile's entry keeps the frame it shows.
        for (id, order) in orders {
            table
                .0
                .entry(id.clone())
                .or_insert(SpriteDraw {
                    uv_transform: None,
                    quad: None,
                    sorting_order: 0,
                    flips: None,
                })
                .sorting_order = *order;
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
                quad: None,
                sorting_order,
                flips: None,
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
    /// Unity's default Pixels Per Unit.
    pub const PIXELS_PER_UNIT: f32 = 100.0;
    pub const PIXELS_PER_UNIT_RANGE: std::ops::RangeInclusive<f32> = 0.01..=100_000.0;
    /// Most frames cut from one sheet.
    pub const MAX_FRAMES: usize = 4096;
    /// Widest or tallest sheet, in pixels.
    pub const MAX_SHEET: u32 = 16_384;

    /// Cells in the sheet.
    pub fn cells(&self) -> u32 {
        self.columns.clamp(1, Self::MAX_CELLS) * self.rows.clamp(1, Self::MAX_CELLS)
    }

    /// Frames Frame and the clips count: the cut frames when there are
    /// any, else the grid's cells.
    pub fn frame_count(&self) -> u32 {
        if self.frames.is_empty() {
            self.cells()
        } else {
            self.frames.len() as u32
        }
    }

    /// The clip with this name, by index.
    pub fn clip_index(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|clip| clip.name == name)
    }

    /// The default clip's index, when it names one.
    pub fn default_clip_index(&self) -> Option<usize> {
        self.default_clip
            .as_deref()
            .and_then(|name| self.clip_index(name))
    }

    /// How a clip plays: a named clip by index, or with none the Animation,
    /// a clip from First Frame to Last Frame that loops or plays once.
    pub fn playback(&self, clip: Option<usize>) -> Option<Playback<'_>> {
        match clip {
            Some(index) => self.clips.get(index).map(|clip| Playback {
                frames: ClipFrames::List(&clip.frames),
                fps: clip.fps,
                mode: clip.mode,
            }),
            None => self.animation.as_ref().map(|animation| {
                let (first, last) = animation.range(self.frame_count());
                Playback {
                    frames: ClipFrames::Range(first, last),
                    fps: animation.fps,
                    mode: if animation.looping {
                        ClipMode::Loop
                    } else {
                        ClipMode::Once
                    },
                }
            }),
        }
    }

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid =
            |field| SceneError::Invalid(format!("Sprite Renderer {id} has invalid {field}."));
        for asset in self.texture.iter().chain(&self.rig) {
            validate_id(asset)?;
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
        self.validate_frames(id)?;
        let count = self.frame_count();
        if self.frame >= count {
            return Err(invalid("frame"));
        }
        if !Self::SORTING_ORDER.contains(&self.sorting_order) {
            return Err(invalid("sorting_order"));
        }
        if let Some(animation) = &self.animation {
            if !SpriteAnimation::FPS.contains(&animation.fps) {
                return Err(invalid("animation fps"));
            }
            let last = animation.last.unwrap_or(count - 1);
            if last >= count || animation.first > last {
                return Err(invalid("animation frames"));
            }
        }
        self.validate_clips(id, count)
    }

    fn validate_frames(&self, id: &str) -> Result<(), SceneError> {
        let invalid =
            |field| SceneError::Invalid(format!("Sprite Renderer {id} has invalid {field}."));
        if !Self::PIXELS_PER_UNIT_RANGE.contains(&self.pixels_per_unit) {
            return Err(invalid("pixels_per_unit"));
        }
        if self.frames.is_empty() {
            return Ok(());
        }
        let [width, height] = self.sheet_size;
        let sheet = 1..=Self::MAX_SHEET;
        if !sheet.contains(&width) || !sheet.contains(&height) {
            return Err(invalid("sheet_size"));
        }
        if self.frames.len() > Self::MAX_FRAMES {
            return Err(invalid("frames"));
        }
        for (index, frame) in self.frames.iter().enumerate() {
            let [x, y, w, h] = frame.rect.map(u64::from);
            let inside = w > 0 && h > 0 && x + w <= u64::from(width) && y + h <= u64::from(height);
            let drawn = |side: u64| (side as f32 / self.pixels_per_unit) <= Self::MAX_SIZE;
            if !inside || !drawn(w) || !drawn(h) {
                return Err(SceneError::Invalid(format!(
                    "Sprite Renderer {id} frame {index} does not fit its {width} by {height} sheet."
                )));
            }
            if !frame
                .pivot
                .iter()
                .all(|side| SheetFrame::PIVOT.contains(side))
            {
                return Err(invalid("frame pivot"));
            }
        }
        Ok(())
    }

    fn validate_clips(&self, id: &str, count: u32) -> Result<(), SceneError> {
        let invalid =
            |field| SceneError::Invalid(format!("Sprite Renderer {id} has invalid {field}."));
        if self.clips.len() > SpriteClip::MAX_CLIPS {
            return Err(invalid("clips"));
        }
        for (index, clip) in self.clips.iter().enumerate() {
            let name = clip.name.as_str();
            if name.trim().is_empty() || name.len() > SpriteClip::MAX_NAME {
                return Err(invalid("clip name"));
            }
            if self.clips[..index].iter().any(|other| other.name == name) {
                return Err(SceneError::Invalid(format!(
                    "Sprite Renderer {id} has two clips named \"{name}\"."
                )));
            }
            if !SpriteAnimation::FPS.contains(&clip.fps) {
                return Err(invalid("clip fps"));
            }
            if clip.frames.is_empty()
                || clip.frames.len() > SpriteClip::MAX_FRAMES
                || clip.frames.iter().any(|frame| *frame >= count)
            {
                return Err(SceneError::Invalid(format!(
                    "Sprite Renderer {id} clip \"{name}\" lists a frame it does not have."
                )));
            }
        }
        if let Some(name) = &self.default_clip {
            if self.clip_index(name).is_none() {
                return Err(SceneError::Invalid(format!(
                    "Sprite Renderer {id} has no clip named \"{name}\" to play by default."
                )));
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
        // A rig's mesh is mirrored whole.
        let (flip_x, flip_y) = if self.rig.is_some() {
            (false, false)
        } else {
            (flip_x, flip_y)
        };
        let axis = |start: f32, step: f32, flip: bool| {
            if flip {
                (-step, start + step)
            } else {
                (step, start)
            }
        };
        if let Some(cut) = self.sheet_frame(frame) {
            let [left, top, width, height] = cut.rect.map(|side| side as f32);
            let [sheet_width, sheet_height] = self.sheet_size.map(|side| side.max(1) as f32);
            let (x, u) = axis(left / sheet_width, width / sheet_width, flip_x);
            let (y, v) = axis(top / sheet_height, height / sheet_height, flip_y);
            return [x, y, u, v];
        }
        let columns = self.columns.clamp(1, Self::MAX_CELLS);
        let rows = self.rows.clamp(1, Self::MAX_CELLS);
        let frame = frame.min(columns * rows - 1);
        let cell = |cell: u32, count: u32, flip: bool| {
            let step = 1.0 / count as f32;
            axis(cell as f32 * step, step, flip)
        };
        let (x, u) = cell(frame % columns, columns, flip_x);
        let (y, v) = cell(frame / columns, rows, flip_y);
        [x, y, u, v]
    }

    /// The cut frame shown for `frame`, held inside the list; none on a
    /// grid sheet.
    pub fn sheet_frame(&self, frame: u32) -> Option<&SheetFrame> {
        let last = self.frames.len().checked_sub(1)?;
        self.frames.get((frame as usize).min(last))
    }

    /// The rectangle drawn for a frame in the object's XY plane: its width
    /// and height, then its centre. A grid cell is the sprite's size,
    /// centred. A cut frame is its pixels over Pixels Per Unit, placed so
    /// its pivot sits on the origin; a flip mirrors it about the origin.
    pub fn quad(&self, frame: u32, flip_x: bool, flip_y: bool) -> ([f32; 2], [f32; 2]) {
        let Some(cut) = self.sheet_frame(frame) else {
            return (self.size, [0.0; 2]);
        };
        let size = [cut.rect[2], cut.rect[3]].map(|side| side as f32 / self.pixels_per_unit);
        let mut center = [
            (0.5 - cut.pivot[0]) * size[0],
            (0.5 - cut.pivot[1]) * size[1],
        ];
        for (side, flip) in center.iter_mut().zip([flip_x, flip_y]) {
            if flip {
                *side = -*side;
            }
        }
        (size, center)
    }

    /// How a frame's rectangle differs from the authored one, as
    /// `SpriteDraw::quad`; none when it is the same.
    pub fn quad_change(&self, frame: u32, flip_x: bool, flip_y: bool) -> Option<[f32; 4]> {
        // A rig keeps the rectangle its bones were placed in.
        if self.rig.is_some() {
            return None;
        }
        let (authored, at) = self.quad(self.frame, self.flip_x, self.flip_y);
        let (size, center) = self.quad(frame, flip_x, flip_y);
        ((authored, at) != (size, center)).then(|| {
            [
                size[0] / authored[0],
                size[1] / authored[1],
                (center[0] - at[0]) / authored[0],
                (center[1] - at[1]) / authored[1],
            ]
        })
    }

    /// `SpriteDraw::flips` for these flips: some only with a rig.
    pub fn draw_flips(&self, flip_x: bool, flip_y: bool) -> Option<[bool; 2]> {
        self.rig.as_ref().map(|_| [flip_x, flip_y])
    }

    /// Unlit or lit by Light 2Ds, blended and seen from both sides, showing the authored cell.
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
            response: MaterialResponse::sprite(self.lit),
            ..OpaqueMaterial::default()
        }
    }

    /// Takes the built-in Plane, 10 by 10 in XZ facing +Y, to the authored
    /// frame's rectangle in XY facing +Z: the plane's X stays X and its Z
    /// becomes down, which puts the texture's top row on the sprite's top
    /// edge. The determinant is positive.
    ///
    /// With a rig it is the rectangle before any flip, which the skin then
    /// mirrors: see [`crate::sprite_rig`].
    pub fn plane_matrix(&self) -> DMat4 {
        let flat = self.rig.is_none();
        let ([width, height], [x, y]) =
            self.quad(self.frame, self.flip_x && flat, self.flip_y && flat);
        let [width, height] = [width, height].map(|side| f64::from(side) / 10.0);
        DMat4::from_cols(
            DVec4::new(width, 0.0, 0.0, 0.0),
            DVec4::new(0.0, 0.0, 1.0, 0.0),
            DVec4::new(0.0, -height, 0.0, 0.0),
            DVec4::new(f64::from(x), f64::from(y), 0.0, 1.0),
        )
    }
}

/// Whether a material in a draw plan is a Sprite Renderer's or a Tilemap's,
/// which show one picture inside its edges and can take it from an atlas.
pub fn draws_picture(material_id: &str) -> bool {
    material_id.starts_with("sprite.") || material_id.starts_with("tilemap.")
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
                quad: None,
                sorting_order: 3,
                flips: None,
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

    /// A 64 by 32 sheet with a wide frame and a tall one, feet down.
    fn cut_sheet() -> SpriteRenderer {
        SpriteRenderer {
            sheet_size: [64, 32],
            frames: vec![
                SheetFrame {
                    rect: [0, 0, 32, 16],
                    pivot: [0.5, 0.0],
                },
                SheetFrame::new([40, 4, 16, 28]),
            ],
            pixels_per_unit: 16.0,
            ..SpriteRenderer::default()
        }
    }

    #[test]
    fn cut_frames_set_the_uvs_and_a_bottom_centre_pivot_stands_on_the_origin() {
        let sheet = cut_sheet();
        sheet.validate("s").unwrap();
        assert_eq!(sheet.frame_count(), 2, "frames replace the grid's cells");
        assert_eq!(sheet.uv_transform(0), [0.5, 0.5, 0.0, 0.0]);
        assert_eq!(sheet.uv_transform(1), [0.25, 0.875, 0.625, 0.125]);
        // A flip stays inside the frame's own rectangle.
        assert_eq!(
            sheet.uv_transform_flipped(1, true, false),
            [-0.25, 0.875, 0.875, 0.125]
        );
        // 32 by 16 pixels at 16 per unit is 2 by 1, its bottom on the origin.
        assert_eq!(sheet.quad(0, false, false), ([2.0, 1.0], [0.0, 0.5]));
        let matrix = sheet.plane_matrix();
        let bottom = matrix.transform_point3(DVec3::new(-5.0, 0.0, 5.0));
        let top = matrix.transform_point3(DVec3::new(5.0, 0.0, -5.0));
        assert_eq!(bottom, DVec3::new(-1.0, 0.0, 0.0));
        assert_eq!(top, DVec3::new(1.0, 1.0, 0.0));
        assert!(matrix.determinant() > 0.0);
        // A flip mirrors the rectangle about the origin, so it still stands.
        assert_eq!(sheet.quad(0, false, true), ([2.0, 1.0], [0.0, -0.5]));
        let off_centre = SpriteRenderer {
            frames: vec![SheetFrame {
                rect: [0, 0, 16, 16],
                pivot: [0.0, 0.0],
            }],
            ..sheet.clone()
        };
        assert_eq!(off_centre.quad(0, true, false), ([1.0, 1.0], [-0.5, 0.5]));
        // A Frame past the list shows the last frame; a grid sprite keeps
        // its size, centred, and its old matrix.
        assert_eq!(sheet.quad(9, false, false), sheet.quad(1, false, false));
        let grid = SpriteRenderer {
            size: [2.0, 3.0],
            ..SpriteRenderer::default()
        };
        assert_eq!(grid.quad(0, true, true), ([2.0, 3.0], [0.0, 0.0]));
        assert_eq!(grid.plane_matrix().w_axis, DVec4::W);
    }

    #[test]
    fn a_quad_change_takes_the_authored_rectangle_to_the_shown_frames() {
        let sheet = cut_sheet();
        assert_eq!(sheet.quad_change(0, false, false), None);
        let shown = SpriteRenderer {
            frame: 1,
            flip_x: true,
            ..sheet.clone()
        };
        let change = sheet.quad_change(1, true, false).unwrap();
        let draw = SpriteDraw {
            uv_transform: None,
            quad: Some(change),
            sorting_order: 0,
            flips: None,
        };
        // The authored matrix times the change is the shown frame's matrix.
        let changed = sheet.plane_matrix().as_mat4() * draw.quad_matrix().unwrap();
        let expected = shown.plane_matrix().as_mat4();
        assert!(
            changed.abs_diff_eq(expected, 1e-6),
            "{changed:?} {expected:?}"
        );
        assert!(SpriteDraw { quad: None, ..draw }.quad_matrix().is_none());
    }

    #[test]
    fn frames_and_clips_round_trip_are_omitted_when_empty_and_are_validated() {
        use crate::sprite_clip::{ClipMode, SpriteClip};
        let sprite = SpriteRenderer {
            clips: vec![
                SpriteClip {
                    name: "idle".into(),
                    frames: vec![0],
                    fps: 4.0,
                    mode: ClipMode::Loop,
                },
                SpriteClip {
                    name: "run".into(),
                    frames: vec![1, 0],
                    fps: 12.0,
                    mode: ClipMode::PingPong,
                },
            ],
            default_clip: Some("idle".into()),
            ..cut_sheet()
        };
        sprite.validate("s").unwrap();
        let wire = serde_json::to_value(&sprite).unwrap();
        assert_eq!(wire["frames"][0]["pivot"], serde_json::json!([0.5, 0.0]));
        assert!(
            wire["frames"][1].get("pivot").is_none(),
            "a centre pivot is omitted"
        );
        assert_eq!(wire["clips"][1]["mode"], "ping_pong");
        assert_eq!(
            serde_json::from_value::<SpriteRenderer>(wire).unwrap(),
            sprite
        );
        assert_eq!(sprite.default_clip_index(), Some(0));
        let run = sprite.playback(Some(1)).unwrap();
        assert_eq!(run.frames, ClipFrames::List(&[1, 0]));
        assert_eq!(run.mode, ClipMode::PingPong);
        assert!(sprite.playback(None).is_none(), "no Animation");
        let animated = SpriteRenderer {
            animation: Some(SpriteAnimation {
                looping: false,
                ..SpriteAnimation::default()
            }),
            ..cut_sheet()
        };
        let implicit = animated.playback(None).unwrap();
        assert_eq!(implicit.frames, ClipFrames::Range(0, 1));
        assert_eq!(implicit.mode, ClipMode::Once);

        let reject = |field: &str, change: fn(&mut SpriteRenderer)| {
            let mut bad = sprite.clone();
            change(&mut bad);
            let error = bad.validate("s").unwrap_err().to_string();
            assert!(error.contains(field), "{field}: {error}");
        };
        reject("invalid sheet_size", |s| s.sheet_size = [0, 32]);
        reject("does not fit its 64 by 32", |s| s.frames[1].rect[3] = 29);
        reject("does not fit", |s| s.frames[0].rect[2] = 0);
        reject("invalid frame pivot", |s| s.frames[0].pivot[1] = f32::NAN);
        reject("invalid frame pivot", |s| s.frames[0].pivot[0] = 11.0);
        reject("invalid pixels_per_unit", |s| s.pixels_per_unit = 0.0);
        reject("invalid frame", |s| s.frame = 2);
        reject("two clips named \"idle\"", |s| {
            s.clips[1].name = "idle".into()
        });
        reject("invalid clip name", |s| s.clips[0].name = " ".into());
        reject("invalid clip fps", |s| s.clips[0].fps = 0.0);
        reject("\"run\" lists a frame", |s| s.clips[1].frames.push(2));
        reject("\"run\" lists a frame", |s| s.clips[1].frames.clear());
        reject("no clip named \"jump\"", |s| {
            s.default_clip = Some("jump".into())
        });
        assert!(
            serde_json::from_str::<SpriteRenderer>(r#"{"frames":[{"box":[0,0,1,1]}]}"#).is_err()
        );
    }

    /// Grid sheets without the new fields still load and save every key and
    /// value they had and nothing more; a second save is the same bytes.
    #[test]
    fn the_grid_sprite_samples_load_and_save_unchanged() {
        use crate::component_scene::ComponentScene;
        let samples = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/sprites")
            .canonicalize()
            .unwrap();
        for file in ["sheet.scene.json", "overlap.scene.json"] {
            let text = std::fs::read_to_string(samples.join(file)).unwrap();
            let save = |text: &str| {
                let scene = ComponentScene::read_json(text.as_bytes()).unwrap();
                let mut saved = Vec::new();
                scene.write_json(&mut saved).unwrap();
                String::from_utf8(saved).unwrap()
            };
            let saved = save(&text);
            let value = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
            assert_eq!(value(&saved), value(&text), "{file}");
            assert_eq!(save(&saved), saved, "{file}");
        }
    }
}
