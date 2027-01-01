//! Screen-space UI components and the immutable paint order shared by editor and player.
use crate::component_scene::{Component, ComponentScene, ObjectHierarchy};
use crate::{validate_id, SceneError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

#[path = "game_ui_fit.rs"]
pub mod fit;
#[path = "game_ui_follow.rs"]
pub mod follow;
#[path = "game_ui_mirror.rs"]
pub mod mirror;
#[path = "game_ui_on_screen.rs"]
mod on_screen;
#[path = "game_ui_safe_area.rs"]
pub mod safe_area;
pub use on_screen::{UiOnScreenControl, UiOnScreenKind};
#[path = "game_ui_prompt.rs"]
pub mod prompt;
#[path = "game_ui_rich.rs"]
pub mod rich;
#[path = "game_ui_world.rs"]
pub mod world;

pub const MAX_UI_TEXT_BYTES: usize = 16 * 1024;
/// Longest localization key, in bytes.
pub const MAX_UI_KEY_BYTES: usize = 128;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiCanvas {
    pub sort_order: i32,
    pub reference_height: f32,
    /// Present when its Space is World: a surface of a size in metres at its
    /// object, instead of the whole screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<world::UiWorldCanvas>,
    /// On screen, its elements keep clear of a phone's notch and system
    /// bars. A canvas in the world does not use it.
    #[serde(skip_serializing_if = "is_false")]
    pub safe_area: bool,
    /// While the shown language reads from right to left, left and right
    /// change places in its anchors, layouts and text alignment. Pictures
    /// are never turned round.
    #[serde(skip_serializing_if = "is_false")]
    pub mirror_right_to_left: bool,
}

impl Default for UiCanvas {
    fn default() -> Self {
        Self {
            sort_order: 0,
            reference_height: 1080.0,
            world: None,
            safe_area: false,
            mirror_right_to_left: false,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiRect {
    pub anchor_min: [f32; 2],
    pub anchor_max: [f32; 2],
    pub offset_min: [f32; 2],
    pub offset_max: [f32; 2],
    /// How opaque the element and its children are, from 0 to 1. It
    /// multiplies down the tree; at 0 they take no pointer input and focus
    /// skips them.
    #[serde(skip_serializing_if = "is_one")]
    pub opacity: f32,
    /// Its children and their descendants are drawn and take the pointer
    /// only inside this rectangle, as a scrolling list's are inside its
    /// viewport.
    #[serde(skip_serializing_if = "is_false")]
    pub clip_children: bool,
    /// On a top-level element: each frame its anchor point is placed where
    /// this object appears on screen. Its size and children are unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<follow::UiFollow>,
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

impl Default for UiRect {
    fn default() -> Self {
        Self {
            anchor_min: [0.5; 2],
            anchor_max: [0.5; 2],
            offset_min: [-100.0, -30.0],
            offset_max: [100.0, 30.0],
            opacity: 1.0,
            clip_children: false,
            follow: None,
        }
    }
}

/// The fields every Rect Transform has always had, then only the newer
/// ones that are set, so a draw plan without them prints as it always did.
impl std::fmt::Debug for UiRect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("UiRect");
        out.field("anchor_min", &self.anchor_min)
            .field("anchor_max", &self.anchor_max)
            .field("offset_min", &self.offset_min)
            .field("offset_max", &self.offset_max)
            .field("opacity", &self.opacity);
        if self.clip_children {
            out.field("clip_children", &self.clip_children);
        }
        if let Some(follow) = &self.follow {
            out.field("follow", follow);
        }
        out.finish()
    }
}

impl UiRect {
    pub fn anchored(
        min: [f32; 2],
        max: [f32; 2],
        offset_min: [f32; 2],
        offset_max: [f32; 2],
    ) -> Self {
        Self {
            anchor_min: min,
            anchor_max: max,
            offset_min,
            offset_max,
            ..Self::default()
        }
    }

    /// The centre's offset from the anchors, in reference units, as Unity's
    /// anchored position with a centred pivot: on an axis whose anchors
    /// meet, the Inspector's Pos X or Pos Y.
    pub fn position(&self) -> [f32; 2] {
        std::array::from_fn(|axis| (self.offset_min[axis] + self.offset_max[axis]) * 0.5)
    }

    /// The width and height beyond the anchors, in reference units, as
    /// Unity's size delta: on an axis whose anchors meet, the Inspector's
    /// Width or Height; on a stretched axis, how much larger than the
    /// anchors it is (negative when inset).
    pub fn size(&self) -> [f32; 2] {
        std::array::from_fn(|axis| self.offset_max[axis] - self.offset_min[axis])
    }

    /// This rectangle with its centre and size replaced, anchors kept.
    pub fn placed(&self, position: [f32; 2], size: [f32; 2]) -> Self {
        Self {
            offset_min: std::array::from_fn(|axis| position[axis] - size[axis] * 0.5),
            offset_max: std::array::from_fn(|axis| position[axis] + size[axis] * 0.5),
            ..self.clone()
        }
    }
}

/// Which way a Layout Group stacks its children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiLayoutDirection {
    /// From the top down.
    #[default]
    Vertical,
    /// From the left.
    Horizontal,
    /// Equal cells in a set number of columns, left to right, then down.
    Grid,
}

/// How a Layout Group places a child across its direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiChildAlign {
    /// Fill the padded width (vertical) or height (horizontal).
    #[default]
    Stretch,
    /// Left for a vertical group, top for a horizontal one.
    Start,
    Center,
    /// Right for a vertical group, bottom for a horizontal one.
    End,
}

/// Arranges the direct children that have a Rect Transform in a column, a
/// row or a grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiLayout {
    pub direction: UiLayoutDirection,
    /// Gap between children, in reference units.
    pub spacing: f32,
    /// Left, top, right, bottom, in reference units.
    pub padding: [f32; 4],
    pub child_align: UiChildAlign,
    /// Cells across, for a grid.
    pub columns: u32,
    /// Width and height of each cell in reference units, for a grid.
    pub cell_size: [f32; 2],
    /// Clip the children to the group's padded rect and scroll them along
    /// the direction when they do not fit.
    pub scroll: bool,
}

impl Default for UiLayout {
    fn default() -> Self {
        Self {
            direction: UiLayoutDirection::default(),
            spacing: 0.0,
            padding: [0.0; 4],
            child_align: UiChildAlign::default(),
            columns: 3,
            cell_size: [100.0; 2],
            scroll: false,
        }
    }
}

impl UiLayout {
    pub const LIMIT: f32 = 10_000.0;
    /// Most columns a grid may have.
    pub const MAX_COLUMNS: u32 = 64;

    pub fn is_valid(&self) -> bool {
        (-Self::LIMIT..=Self::LIMIT).contains(&self.spacing)
            && self
                .padding
                .iter()
                .all(|side| (0.0..=Self::LIMIT).contains(side))
            && (1..=Self::MAX_COLUMNS).contains(&self.columns)
            && self
                .cell_size
                .iter()
                .all(|side| *side > 0.0 && *side <= Self::LIMIT)
    }

    /// Whether the children run across, so a scrolling group scrolls sideways.
    pub fn horizontal(&self) -> bool {
        self.direction == UiLayoutDirection::Horizontal
    }

    /// Trailing padding, in reference units, that holds the scroll bar
    /// clear of the children: its 4-unit width and a unit either side.
    pub const SCROLL_BAR_SPACE: f32 = 6.0;

    /// Whether a scroll bar would sit over the children's trailing edge:
    /// Scroll is on and the right padding of a column or grid, or the bottom
    /// padding of a row, is under `SCROLL_BAR_SPACE`.
    pub fn scroll_bar_covers_children(&self) -> bool {
        let trailing = self.padding[if self.horizontal() { 3 } else { 2 }];
        self.scroll && trailing < Self::SCROLL_BAR_SPACE
    }

    /// How long the children run along the direction, without padding, given
    /// the offset `place` returned after the last one.
    pub fn content_length(&self, offset: f32) -> f32 {
        if self.direction == UiLayoutDirection::Grid {
            let rows = (offset.max(0.0) as u32).div_ceil(self.columns.max(1)) as f32;
            (rows * (self.cell_size[1] + self.spacing) - self.spacing).max(0.0)
        } else {
            (offset - self.spacing).max(0.0)
        }
    }

    /// The rect a child gets `offset` units along the direction, keeping its
    /// own size along it, and how far the next child starts. For a grid the
    /// offset counts the children placed and each takes the cell size.
    pub fn place(&self, offset: f32, child: &UiRect) -> (UiRect, f32) {
        let [left, top, right, bottom] = self.padding;
        if self.direction == UiLayoutDirection::Grid {
            let index = offset.max(0.0) as u32;
            let columns = self.columns.max(1);
            let [cell_width, cell_height] = self.cell_size;
            let x = left + (index % columns) as f32 * (cell_width + self.spacing);
            let y = top + (index / columns) as f32 * (cell_height + self.spacing);
            return (
                UiRect::anchored(
                    [0.0, 1.0],
                    [0.0, 1.0],
                    [x, -y - cell_height],
                    [x + cell_width, -y],
                ),
                offset + 1.0,
            );
        }
        let width = (child.offset_max[0] - child.offset_min[0]).max(0.0);
        let height = (child.offset_max[1] - child.offset_min[1]).max(0.0);
        // Anchors and offsets along one axis: (anchor min, anchor max,
        // offset min, offset max). Y runs up, so a top edge is anchor 1.
        let across = |size: f32, near: f32, far: f32| match self.child_align {
            UiChildAlign::Stretch => (0.0, 1.0, near, -far),
            UiChildAlign::Start => (0.0, 0.0, near, near + size),
            UiChildAlign::Center => {
                let shift = (near - far) / 2.0;
                (0.5, 0.5, shift - size / 2.0, shift + size / 2.0)
            }
            UiChildAlign::End => (1.0, 1.0, -far - size, -far),
        };
        match self.direction {
            UiLayoutDirection::Vertical => {
                let (min, max, low, high) = across(width, left, right);
                let start = top + offset;
                (
                    UiRect::anchored(
                        [min, 1.0],
                        [max, 1.0],
                        [low, -start - height],
                        [high, -start],
                    ),
                    offset + height + self.spacing,
                )
            }
            UiLayoutDirection::Grid => unreachable!("placed above"),
            UiLayoutDirection::Horizontal => {
                // Start is the top, so the near side across is the bottom
                // only once the axis is flipped.
                let (min, max, low, high) = match self.child_align {
                    UiChildAlign::Start => (1.0, 1.0, -top - height, -top),
                    UiChildAlign::End => (0.0, 0.0, bottom, bottom + height),
                    _ => across(height, bottom, top),
                };
                let start = left + offset;
                (
                    UiRect::anchored([0.0, min], [0.0, max], [start, low], [start + width, high]),
                    offset + width + self.spacing,
                )
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiAlignX {
    Left,
    #[default]
    Center,
    Right,
    /// The side the shown language starts on: left, or right for one that
    /// reads from right to left.
    Start,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiAlignY {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiText {
    pub text: String,
    /// Localization key: while a game has a string for it in the current
    /// language, that string is shown in place of `text`. Empty for none.
    pub key: String,
    pub font_size: f32,
    pub color: [f32; 4],
    pub align_x: UiAlignX,
    pub align_y: UiAlignY,
    pub wrap: bool,
    /// The project path of one of the Game Fonts to draw with first, or
    /// empty for the list's own order. A character it lacks comes from the
    /// rest of the list, then the built-in font.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font: String,
    /// Read the tags in [`rich`] from the text. Off, `<` is a character.
    #[serde(skip_serializing_if = "is_false")]
    pub rich_text: bool,
    /// The Game Font that bold runs draw with; empty draws them with the
    /// Text's own font.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bold_font: String,
    /// The Game Font that italic runs draw with; empty slants the Text's
    /// own font.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub italic_font: String,
    /// The Rect Transform's width follows the measured text plus padding.
    #[serde(skip_serializing_if = "is_false")]
    pub fit_width: bool,
    /// The Rect Transform's height follows the measured text plus padding.
    #[serde(skip_serializing_if = "is_false")]
    pub fit_height: bool,
    /// Space added on each side of a fitted axis, in reference units: left
    /// and right, then top and bottom.
    #[serde(skip_serializing_if = "no_padding")]
    pub fit_padding: [f32; 2],
    /// The parent's Rect Transform takes the fitted size too, so a button
    /// fits its label. A parent with a Layout Group ignores it.
    #[serde(skip_serializing_if = "is_false")]
    pub fit_parent: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn no_padding(padding: &[f32; 2]) -> bool {
    *padding == [0.0; 2]
}

impl Default for UiText {
    fn default() -> Self {
        Self {
            text: "Text".into(),
            key: String::new(),
            font_size: 24.0,
            color: [1.0; 4],
            align_x: UiAlignX::Center,
            align_y: UiAlignY::Center,
            wrap: true,
            font: String::new(),
            rich_text: false,
            bold_font: String::new(),
            italic_font: String::new(),
            fit_width: false,
            fit_height: false,
            fit_padding: [0.0; 2],
            fit_parent: false,
        }
    }
}

/// The fields every Text has always had, then only the newer ones that are
/// set, so a Text that uses none of them prints as it always did.
impl std::fmt::Debug for UiText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("UiText");
        out.field("text", &self.text)
            .field("key", &self.key)
            .field("font_size", &self.font_size)
            .field("color", &self.color)
            .field("align_x", &self.align_x)
            .field("align_y", &self.align_y)
            .field("wrap", &self.wrap)
            .field("font", &self.font);
        if self.rich_text {
            out.field("rich_text", &self.rich_text);
        }
        if !self.bold_font.is_empty() {
            out.field("bold_font", &self.bold_font);
        }
        if !self.italic_font.is_empty() {
            out.field("italic_font", &self.italic_font);
        }
        if self.fits() {
            out.field("fit_width", &self.fit_width)
                .field("fit_height", &self.fit_height)
                .field("fit_padding", &self.fit_padding)
                .field("fit_parent", &self.fit_parent);
        }
        out.finish()
    }
}

impl UiText {
    /// Largest Fit Padding on a side, in reference units.
    pub const MAX_FIT_PADDING: f32 = 1000.0;

    /// Whether the Text sizes its Rect Transform on either axis.
    pub fn fits(&self) -> bool {
        self.fit_width || self.fit_height
    }

    pub fn is_valid(&self) -> bool {
        valid_text(&self.text)
            && self.key.len() <= MAX_UI_KEY_BYTES
            && !self.key.contains('\0')
            && valid_color(self.color)
            && (1.0..=1024.0).contains(&self.font_size)
            && valid_font(&self.font)
            && valid_font(&self.bold_font)
            && valid_font(&self.italic_font)
            && self
                .fit_padding
                .iter()
                .all(|side| (0.0..=Self::MAX_FIT_PADDING).contains(side))
    }
}

/// A Text's or Input Field's Font: empty, or a project path a Game Font
/// could have.
pub fn valid_font(font: &str) -> bool {
    font.is_empty() || crate::localization::validate_font_path(font).is_ok()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiFillDirection {
    Left,
    #[default]
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiImage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    pub color: [f32; 4],
    pub fill: f32,
    pub fill_direction: UiFillDirection,
    /// How the texture covers the rectangle: stretched whole, or in nine
    /// parts whose corners keep their size.
    #[serde(skip_serializing_if = "UiImageDrawAs::is_simple")]
    pub draw_as: UiImageDrawAs,
    /// Left, right, top and bottom borders of a Sliced image, in texture
    /// pixels. A texture pixel is one Canvas reference unit.
    #[serde(skip_serializing_if = "no_border")]
    pub border: [f32; 4],
    /// Whether a Sliced image draws its middle part.
    #[serde(skip_serializing_if = "is_true")]
    pub fill_center: bool,
}

impl Default for UiImage {
    fn default() -> Self {
        Self {
            texture: None,
            color: [1.0; 4],
            fill: 1.0,
            fill_direction: UiFillDirection::Right,
            draw_as: UiImageDrawAs::Simple,
            border: [0.0; 4],
            fill_center: true,
        }
    }
}

/// How an Image draws its texture, like Unity's Image Type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiImageDrawAs {
    /// The whole texture stretched over the rectangle.
    #[default]
    Simple,
    /// Corners at their own size, edges stretched along one axis and the
    /// middle along both.
    Sliced,
}

impl UiImageDrawAs {
    pub fn is_simple(&self) -> bool {
        *self == Self::Simple
    }
}

fn no_border(border: &[f32; 4]) -> bool {
    *border == [0.0; 4]
}

fn is_true(value: &bool) -> bool {
    *value
}

impl UiImage {
    /// Largest border on any side, in texture pixels.
    pub const MAX_BORDER: f32 = 16384.0;

    /// Whether the borders fit a texture of this size: left and right
    /// together within its width, top and bottom within its height.
    pub fn border_fits(&self, width: u32, height: u32) -> bool {
        let [left, right, top, bottom] = self.border;
        left + right <= width as f32 && top + bottom <= height as f32
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiButton {
    pub interactable: bool,
    pub normal: [f32; 4],
    pub highlighted: [f32; 4],
    pub pressed: [f32; 4],
    pub disabled: [f32; 4],
}

impl Default for UiButton {
    fn default() -> Self {
        Self {
            interactable: true,
            normal: [1.0; 4],
            highlighted: [245.0 / 255.0, 245.0 / 255.0, 245.0 / 255.0, 1.0],
            pressed: [200.0 / 255.0, 200.0 / 255.0, 200.0 / 255.0, 1.0],
            disabled: [200.0 / 255.0, 200.0 / 255.0, 200.0 / 255.0, 128.0 / 255.0],
        }
    }
}

/// A draggable value, like Unity's UI Slider. The same-object Image is its
/// track; the slider paints its own fill and handle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiSlider {
    pub interactable: bool,
    pub min_value: f32,
    pub max_value: f32,
    pub value: f32,
    pub whole_numbers: bool,
    /// The direction in which the value grows.
    pub direction: UiFillDirection,
    pub fill_color: [f32; 4],
    pub handle_color: [f32; 4],
    pub normal: [f32; 4],
    pub highlighted: [f32; 4],
    pub pressed: [f32; 4],
    pub disabled: [f32; 4],
}

impl Default for UiSlider {
    fn default() -> Self {
        let tints = UiButton::default();
        Self {
            interactable: true,
            min_value: 0.0,
            max_value: 1.0,
            value: 0.0,
            whole_numbers: false,
            direction: UiFillDirection::Right,
            fill_color: [0.25, 0.55, 0.95, 1.0],
            handle_color: [1.0; 4],
            normal: tints.normal,
            highlighted: tints.highlighted,
            pressed: tints.pressed,
            disabled: tints.disabled,
        }
    }
}

impl UiSlider {
    /// Largest range a slider may span.
    pub const LIMIT: f32 = 1e9;

    pub fn is_valid(&self) -> bool {
        self.min_value >= -Self::LIMIT
            && self.max_value <= Self::LIMIT
            && self.min_value < self.max_value
            && (self.min_value..=self.max_value).contains(&self.value)
            && [
                self.fill_color,
                self.handle_color,
                self.normal,
                self.highlighted,
                self.pressed,
                self.disabled,
            ]
            .into_iter()
            .all(valid_color)
    }

    /// Bring any number into the range, rounded when Whole Numbers is on.
    /// A non-finite number becomes the minimum.
    pub fn clamp(&self, value: f32) -> f32 {
        let value = if value.is_finite() {
            value
        } else {
            self.min_value
        };
        let value = if self.whole_numbers {
            value.round()
        } else {
            value
        };
        value.clamp(self.min_value, self.max_value)
    }

    /// Where a value sits in the range, 0 to 1.
    pub fn fraction(&self, value: f32) -> f32 {
        ((self.clamp(value) - self.min_value) / (self.max_value - self.min_value)).clamp(0.0, 1.0)
    }

    /// One press of an arrow key or the D-pad: a tenth of the range, or 1.
    pub fn step(&self) -> f32 {
        if self.whole_numbers {
            1.0
        } else {
            (self.max_value - self.min_value) / 10.0
        }
    }

    fn tints(&self) -> UiButton {
        UiButton {
            interactable: self.interactable,
            normal: self.normal,
            highlighted: self.highlighted,
            pressed: self.pressed,
            disabled: self.disabled,
        }
    }
}

/// A checkbox, like Unity's UI Toggle. The same-object Image is its box;
/// the toggle paints its own check mark while it is on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiToggle {
    pub interactable: bool,
    pub is_on: bool,
    /// Toggles with the same group name are one choice: a player turning
    /// one on turns the others off. Empty for none.
    pub group: String,
    pub check_color: [f32; 4],
    pub normal: [f32; 4],
    pub highlighted: [f32; 4],
    pub pressed: [f32; 4],
    pub disabled: [f32; 4],
}

impl Default for UiToggle {
    fn default() -> Self {
        let tints = UiButton::default();
        Self {
            interactable: true,
            is_on: false,
            group: String::new(),
            check_color: [0.12, 0.12, 0.14, 1.0],
            normal: tints.normal,
            highlighted: tints.highlighted,
            pressed: tints.pressed,
            disabled: tints.disabled,
        }
    }
}

impl UiToggle {
    /// Longest group name, in bytes.
    pub const MAX_GROUP_BYTES: usize = 64;

    pub fn is_valid(&self) -> bool {
        self.group.len() <= Self::MAX_GROUP_BYTES
            && self.group.trim() == self.group
            && [
                self.check_color,
                self.normal,
                self.highlighted,
                self.pressed,
                self.disabled,
            ]
            .into_iter()
            .all(valid_color)
    }

    fn tints(&self) -> UiButton {
        UiButton {
            interactable: self.interactable,
            normal: self.normal,
            highlighted: self.highlighted,
            pressed: self.pressed,
            disabled: self.disabled,
        }
    }
}

/// How Enter acts in an Input Field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiInputLineType {
    /// Enter submits.
    #[default]
    SingleLine,
    /// Enter submits and Shift+Enter inserts a line break.
    MultiLineSubmit,
    /// Enter inserts a line break.
    MultiLineNewline,
}

impl UiInputLineType {
    fn is_single_line(&self) -> bool {
        *self == Self::SingleLine
    }
}

/// How an Input Field displays its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiInputContentType {
    #[default]
    Standard,
    /// Masks the display of a single line of text.
    Password,
}

impl UiInputContentType {
    fn is_standard(&self) -> bool {
        *self == Self::Standard
    }
}

/// A box a player types into, like Unity's Input Field. The same-object
/// Image is its background; the field paints its own text and caret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiInputField {
    pub interactable: bool,
    /// What the field holds when Play starts.
    pub text: String,
    /// Shown, in its own colour, while the field is empty.
    pub placeholder: String,
    /// Most characters a player may enter.
    pub max_length: u32,
    pub font_size: f32,
    pub text_color: [f32; 4],
    pub placeholder_color: [f32; 4],
    pub normal: [f32; 4],
    pub highlighted: [f32; 4],
    pub pressed: [f32; 4],
    pub disabled: [f32; 4],
    /// As a Text's Font.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font: String,
    #[serde(skip_serializing_if = "UiInputLineType::is_single_line")]
    pub line_type: UiInputLineType,
    #[serde(skip_serializing_if = "UiInputContentType::is_standard")]
    pub content_type: UiInputContentType,
}

impl Default for UiInputField {
    fn default() -> Self {
        let tints = UiButton::default();
        Self {
            interactable: true,
            text: String::new(),
            placeholder: "Enter text".into(),
            max_length: 32,
            font_size: 20.0,
            text_color: [0.1, 0.1, 0.1, 1.0],
            placeholder_color: [0.1, 0.1, 0.1, 0.5],
            normal: tints.normal,
            highlighted: tints.highlighted,
            pressed: tints.pressed,
            disabled: tints.disabled,
            font: String::new(),
            line_type: UiInputLineType::SingleLine,
            content_type: UiInputContentType::Standard,
        }
    }
}

impl UiInputField {
    /// Most characters any field may allow.
    pub const MAX_LENGTH: u32 = 4096;
    pub const MAX_PLACEHOLDER_LENGTH: usize = 256;

    pub fn is_valid(&self) -> bool {
        self.valid_types()
            && (1..=Self::MAX_LENGTH).contains(&self.max_length)
            && self.accepts(&self.text)
            && self.placeholder.chars().count() <= Self::MAX_PLACEHOLDER_LENGTH
            && !self.placeholder.chars().any(char::is_control)
            && (1.0..=1024.0).contains(&self.font_size)
            && valid_font(&self.font)
            && [
                self.text_color,
                self.placeholder_color,
                self.normal,
                self.highlighted,
                self.pressed,
                self.disabled,
            ]
            .into_iter()
            .all(valid_color)
    }

    fn valid_types(&self) -> bool {
        self.content_type.is_standard() || self.line_type.is_single_line()
    }

    pub fn allows_newlines(&self) -> bool {
        self.content_type.is_standard() && !self.line_type.is_single_line()
    }

    fn accepts_char(&self, character: char) -> bool {
        !character.is_control() || character == '\n' && self.allows_newlines()
    }

    /// Whether the field may hold this text within its length and line type.
    pub fn accepts(&self, text: &str) -> bool {
        text.chars().count() <= self.max_length as usize
            && text.chars().all(|character| self.accepts_char(character))
    }

    /// Keep the characters a player can type or paste into this field. In a
    /// multiline field, dropping CR leaves one LF from each Windows line ending.
    pub fn typed_chars<'a>(&'a self, typed: &'a str) -> impl Iterator<Item = char> + 'a {
        typed
            .chars()
            .filter(move |&character| self.accepts_char(character))
    }

    /// The text after a player enters `typed`, up to the length limit.
    pub fn typed(&self, text: &str, typed: &str) -> String {
        let room = (self.max_length as usize).saturating_sub(text.chars().count());
        let mut next = text.to_owned();
        next.extend(self.typed_chars(typed).take(room));
        next
    }

    fn tints(&self) -> UiButton {
        UiButton {
            interactable: self.interactable,
            normal: self.normal,
            highlighted: self.highlighted,
            pressed: self.pressed,
            disabled: self.disabled,
        }
    }
}

/// The longest a timed change may take, in seconds.
pub const MAX_UI_TWEEN_SECONDS: f32 = 3600.0;
/// The most timed changes that may run at once in a game.
pub const MAX_UI_TWEENS: usize = 1024;

/// A value moving over time on the fixed tick: from where it was when the
/// change began to where it goes, shaped by one of the Timeline's eases.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiTween {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub seconds: f32,
    pub elapsed: f32,
    pub ease: crate::timeline::TimelineEase,
}

impl UiTween {
    /// The value after `elapsed` seconds; `to` once the time is up.
    pub fn sample(&self) -> [f32; 2] {
        if self.elapsed >= self.seconds {
            return self.to;
        }
        let shaped = self
            .ease
            .shape((self.elapsed / self.seconds).clamp(0.0, 1.0));
        std::array::from_fn(|axis| self.from[axis] + (self.to[axis] - self.from[axis]) * shaped)
    }
}

/// A Rect Transform's running timed changes: at most one per value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UiTweens {
    pub position: Option<UiTween>,
    pub size: Option<UiTween>,
    pub opacity: Option<UiTween>,
}

impl UiTweens {
    pub fn running(&self) -> usize {
        [self.position, self.size, self.opacity]
            .iter()
            .filter(|tween| tween.is_some())
            .count()
    }
}

/// One choice of a Dropdown: its text, or the current language's string for
/// its key when there is one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiDropdownOption {
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
}

impl UiDropdownOption {
    /// Longest option text, in characters.
    pub const MAX_CHARS: usize = 256;

    pub fn is_valid(&self) -> bool {
        self.text.chars().count() <= Self::MAX_CHARS
            && !self.text.chars().any(char::is_control)
            && self.key.len() <= MAX_UI_KEY_BYTES
            && !self.key.chars().any(char::is_control)
    }
}

/// A list of choices that opens over the Canvas, like Unity's Dropdown. The
/// same-object Image is its box; it paints the chosen option's text and an
/// arrow, and while open its list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiDropdown {
    pub interactable: bool,
    pub options: Vec<UiDropdownOption>,
    /// The chosen option, counted from 0.
    pub value: u32,
    pub font_size: f32,
    pub text_color: [f32; 4],
    /// The open list's background.
    pub list_color: [f32; 4],
    /// The row under the pointer or keyboard focus in the open list.
    pub highlight_color: [f32; 4],
    pub normal: [f32; 4],
    pub highlighted: [f32; 4],
    pub pressed: [f32; 4],
    pub disabled: [f32; 4],
}

impl Default for UiDropdown {
    fn default() -> Self {
        let tints = UiButton::default();
        let option = |text: &str| UiDropdownOption {
            text: text.into(),
            key: String::new(),
        };
        Self {
            interactable: true,
            options: vec![option("Option A"), option("Option B"), option("Option C")],
            value: 0,
            font_size: 20.0,
            text_color: [0.1, 0.1, 0.1, 1.0],
            list_color: [1.0; 4],
            highlight_color: [0.78, 0.86, 1.0, 1.0],
            normal: tints.normal,
            highlighted: tints.highlighted,
            pressed: tints.pressed,
            disabled: tints.disabled,
        }
    }
}

impl UiDropdown {
    /// Most options a Dropdown may hold.
    pub const MAX_OPTIONS: usize = 64;
    /// Rows the open list shows before it scrolls.
    pub const VISIBLE_ROWS: usize = 6;

    pub fn is_valid(&self) -> bool {
        Self::valid_options(&self.options)
            && (self.value as usize) < self.options.len().max(1)
            && (1.0..=1024.0).contains(&self.font_size)
            && [
                self.text_color,
                self.list_color,
                self.highlight_color,
                self.normal,
                self.highlighted,
                self.pressed,
                self.disabled,
            ]
            .into_iter()
            .all(valid_color)
    }

    pub fn valid_options(options: &[UiDropdownOption]) -> bool {
        options.len() <= Self::MAX_OPTIONS && options.iter().all(UiDropdownOption::is_valid)
    }

    fn tints(&self) -> UiButton {
        UiButton {
            interactable: self.interactable,
            normal: self.normal,
            highlighted: self.highlighted,
            pressed: self.pressed,
            disabled: self.disabled,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiSession {
    pub paused: bool,
    pub menu_enabled: bool,
    pub focus: Option<(u64, String)>,
    /// A script's last request to open (true) or close a Dropdown's list:
    /// the request's revision and the Dropdown's object.
    pub dropdown: Option<(u64, String, bool)>,
    /// The game's fixed tick count, filled in by the host for the frame it
    /// shows: an Input Field's caret blinks on it.
    pub tick: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiEffect {
    pub start: bool,
    pub quit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiInput {
    Click(String),
    /// A slider's owner object and its new value, or a toggle's and 1 for
    /// on, 0 for off.
    ValueChanged(String, f32),
    /// An input field's owner object and its new text.
    TextChanged(String, String),
    /// Enter in an input field: its owner object.
    Submit(String),
    /// A player moved a scrolling Layout Group: its owner object and its
    /// position from 0 at the start to 1 at the end.
    Scrolled(String, f32),
    Menu,
    BindingChange,
    /// The player picked up the other device while the game does not tick.
    DeviceChange,
    CancelCapture,
}

pub fn valid_color(color: [f32; 4]) -> bool {
    color.iter().all(|v| (0.0..=1.0).contains(v))
}

pub fn valid_text(text: &str) -> bool {
    text.len() <= MAX_UI_TEXT_BYTES && !text.contains('\0')
}

/// Whether the component is one of the screen-space UI kinds.
pub fn is_ui_component(component: &Component) -> bool {
    matches!(
        component,
        Component::UiCanvas(_)
            | Component::UiRect(_)
            | Component::UiText(_)
            | Component::UiImage(_)
            | Component::UiButton(_)
            | Component::UiSlider(_)
            | Component::UiInputField(_)
            | Component::UiToggle(_)
            | Component::UiLayout(_)
            | Component::UiDropdown(_)
            | Component::UiOnScreenControl(_)
    )
}

/// Whether a UI Canvas may sit on object `index`: none of its ancestors
/// holds a UI component, so it is not inside another canvas's tree.
pub(crate) fn canvas_allowed(
    objects: &[crate::component_scene::ObjectNode],
    parents: &[Option<usize>],
    index: usize,
) -> bool {
    std::iter::successors(parents[index], |&parent| parents[parent]).all(|ancestor| {
        !objects[ancestor]
            .components
            .iter()
            .any(|component| is_ui_component(&component.kind))
    })
}

/// `canvas_allowed` is whether a UI Canvas may sit on this object (see
/// [`canvas_allowed`]).
pub(crate) fn validate_ui(
    components: &[crate::component_scene::ComponentInstance],
    canvas_allowed: bool,
) -> Result<(), SceneError> {
    let mut kinds = [0usize; 11];
    for item in components {
        let (kind, valid) = match &item.kind {
            Component::UiCanvas(value) => {
                if value.world.as_ref().is_some_and(|world| !world.is_valid()) {
                    return Err(SceneError::Invalid(format!(
                        "Canvas {} in the world needs a size of 0.01 to 100 metres, 1 to 8192 pixels per metre and a reach of 0 to 1000 metres.",
                        item.id
                    )));
                }
                (
                    0,
                    canvas_allowed && (1.0..=16384.0).contains(&value.reference_height),
                )
            }
            Component::UiRect(value) => {
                if let Some(follow) = &value.follow {
                    // A missing object is not refused: the element hides,
                    // as it does when its object is destroyed in Play.
                    follow.validate(&item.id)?;
                }
                (
                    1,
                    (0.0..=1.0).contains(&value.opacity)
                        && (0..2).all(|axis| {
                            (0.0..=value.anchor_max[axis]).contains(&value.anchor_min[axis])
                                && (0.0..=1.0).contains(&value.anchor_max[axis])
                        })
                        && value
                            .offset_min
                            .iter()
                            .chain(&value.offset_max)
                            .all(|v| (-1e6..=1e6).contains(v)),
                )
            }
            Component::UiText(value) => (2, value.is_valid()),
            Component::UiImage(value) => {
                if let Some(id) = &value.texture {
                    validate_id(id)?;
                }
                (
                    3,
                    valid_color(value.color)
                        && (0.0..=1.0).contains(&value.fill)
                        && value
                            .border
                            .iter()
                            .all(|side| (0.0..=UiImage::MAX_BORDER).contains(side)),
                )
            }
            Component::UiButton(value) => (
                4,
                [
                    value.normal,
                    value.highlighted,
                    value.pressed,
                    value.disabled,
                ]
                .into_iter()
                .all(valid_color),
            ),
            Component::UiSlider(value) => (5, value.is_valid()),
            Component::UiLayout(value) => (6, value.is_valid()),
            Component::UiInputField(value) => {
                if !value.valid_types() {
                    return Err(SceneError::Invalid(format!(
                        "Input Field {} requires Single Line for Password.",
                        item.id
                    )));
                }
                (7, value.is_valid())
            }
            Component::UiToggle(value) => (8, value.is_valid()),
            Component::UiDropdown(value) => (9, value.is_valid()),
            Component::UiOnScreenControl(value) => (10, value.is_valid()),
            _ => continue,
        };
        if !valid {
            return Err(SceneError::Invalid(format!("Invalid UI fields on {}. Canvas needs a root object, and UI dimensions and colors must be in range.", item.id)));
        }
        kinds[kind] += 1;
    }
    if kinds[4] > 0 && kinds[1] == 0 {
        return Err(SceneError::Invalid(
            "A Button requires a Rect Transform on the same object.".into(),
        ));
    }
    if kinds[5] > 0 && kinds[1] == 0 {
        return Err(SceneError::Invalid(
            "A Slider requires a Rect Transform on the same object.".into(),
        ));
    }
    if kinds[6] > 0 && kinds[1] == 0 {
        return Err(SceneError::Invalid(
            "A Layout Group requires a Rect Transform on the same object.".into(),
        ));
    }
    if kinds[7] > 0 && kinds[1] == 0 {
        return Err(SceneError::Invalid(
            "An Input Field requires a Rect Transform on the same object.".into(),
        ));
    }
    if kinds[8] > 0 && kinds[1] == 0 {
        return Err(SceneError::Invalid(
            "A Toggle requires a Rect Transform on the same object.".into(),
        ));
    }
    if kinds[9] > 0 && kinds[1] == 0 {
        return Err(SceneError::Invalid(
            "A Dropdown requires a Rect Transform on the same object.".into(),
        ));
    }
    if kinds[9] == 1 && kinds[4] + kinds[5] + kinds[7] + kinds[8] > 0 {
        return Err(SceneError::Invalid(
            "A Dropdown cannot share an object with a Button, a Slider, an Input Field or a Toggle."
                .into(),
        ));
    }
    if kinds[10] > 0 && kinds[1] == 0 {
        return Err(SceneError::Invalid(
            "An On-Screen Control requires a Rect Transform on the same object.".into(),
        ));
    }
    if kinds[10] == 1 && kinds[4] + kinds[5] + kinds[7] + kinds[8] + kinds[9] > 0 {
        return Err(SceneError::Invalid(
            "An On-Screen Control cannot share an object with a Button, a Slider, an Input Field, a Toggle or a Dropdown."
                .into(),
        ));
    }
    let interactive = [kinds[4], kinds[5], kinds[7], kinds[8]];
    if interactive.iter().sum::<usize>() > 1 && interactive.iter().all(|count| *count <= 1) {
        return Err(SceneError::Invalid(
            "An object accepts one of a Button, a Slider, an Input Field and a Toggle.".into(),
        ));
    }
    if kinds.into_iter().any(|count| count > 1) {
        return Err(SceneError::Invalid(
            "An object accepts one of each UI component.".into(),
        ));
    }
    Ok(())
}

/// Values with each text value escaped for a Rich Text; borrowed when none
/// holds a `<` or `&`.
fn escape_values(
    values: &crate::localization::format::FormatValues,
) -> std::borrow::Cow<'_, crate::localization::format::FormatValues> {
    use crate::localization::format::FormatValue;
    use std::borrow::Cow;
    let needs =
        |value: &FormatValue| matches!(value, FormatValue::Text(text) if text.contains(['<', '&']));
    if !values.values().any(needs) {
        return Cow::Borrowed(values);
    }
    Cow::Owned(
        values
            .iter()
            .map(|(name, value)| {
                let value = match value {
                    FormatValue::Text(text) => FormatValue::Text(rich::escape(text).into_owned()),
                    other => other.clone(),
                };
                (name.clone(), value)
            })
            .collect(),
    )
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiOverride {
    pub text: Option<Arc<str>>,
    /// The last committed Input Field edit, including replacements with the same visible text.
    pub input_text_change: Option<UiInputTextChange>,
    pub color: Option<[f32; 4]>,
    pub fill: Option<f32>,
    pub interactable: Option<bool>,
    /// A slider's value during Play, or a toggle's: 1 for on, 0 for off;
    /// a scrolling Layout Group's position from 0 to 1.
    pub value: Option<f32>,
    /// Values for the places in a keyed Text's string, from `set_values`.
    /// Empty shows the string as written. A script's text replaces them.
    pub values: Option<Arc<crate::localization::format::FormatValues>>,
    /// Where a script placed the centre of this Text's or Image's object, in
    /// physical pixels from the top left of the Game content.
    pub position: Option<[f32; 2]>,
    /// A Dropdown's options from `set_options`.
    pub options: Option<Arc<[UiDropdownOption]>>,
    /// A Rect Transform's centre offset from its anchors, from a script.
    pub anchored: Option<[f32; 2]>,
    /// A Rect Transform's size beyond its anchors, from a script.
    pub size: Option<[f32; 2]>,
    /// A Rect Transform's opacity, from a script.
    pub opacity: Option<f32>,
    /// A Rect Transform's running timed changes. `Some` with none running
    /// clears them when merged.
    pub tweens: Option<UiTweens>,
    /// A Text's Rich Text, from `set_rich_text`.
    pub rich_text: Option<bool>,
    /// A Rect Transform's Clip Children, from `set_clip_children`.
    pub clip_children: Option<bool>,
    /// A Rect Transform's Follow from `set_follow`; `Some(None)` after
    /// `clear_follow`.
    pub follow: Option<Option<follow::UiFollow>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiInputTextChange {
    pub revision: u64,
    pub scripted: bool,
}

#[derive(Clone, Debug)]
pub enum UiElement {
    Text {
        id: String,
        value: UiText,
    },
    Image {
        id: String,
        value: UiImage,
    },
    OnScreen {
        id: String,
        value: UiOnScreenControl,
    },
}

impl UiElement {
    /// The component's ID.
    pub fn id(&self) -> &str {
        match self {
            Self::Text { id, .. } | Self::Image { id, .. } | Self::OnScreen { id, .. } => id,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ButtonEntry {
    pub id: String,
    pub owner: String,
    /// State tints. A slider supplies its own.
    pub style: UiButton,
    /// Present when this interactive row is a slider.
    pub slider: Option<UiSlider>,
    /// Present when it is an input field.
    pub input: Option<UiInputField>,
    /// Present when it is a toggle.
    pub toggle: Option<UiToggle>,
    /// Present when it is a dropdown.
    pub dropdown: Option<UiDropdown>,
}

/// A Layout Group row whose children scroll inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct UiScroll {
    /// The group's object ID: the key of its scroll position.
    pub id: String,
    /// The Layout Group component's ID: the key of its Play scroll position.
    pub component: String,
    /// Sideways for a row; down for a column or a grid.
    pub horizontal: bool,
    /// Left, top, right, bottom: the viewport is the rect inside these.
    pub padding: [f32; 4],
    /// How long the children run along the direction, in reference units.
    pub content: f32,
    /// Mirrored for a right-to-left language: a row's first child is at the
    /// right and scrolling shows what is further left; a column's bar is on
    /// the left.
    pub mirrored: bool,
}

impl UiScroll {
    /// The farthest the content can scroll in a viewport this long, both in
    /// reference units.
    pub fn limit(&self, viewport: f32) -> f32 {
        (self.content - viewport).max(0.0)
    }
}

#[derive(Clone, Debug)]
pub struct UiRow {
    /// Index into the scene that supplied this draw plan.
    pub owner_index: usize,
    /// The Rect Transform component's ID: the key of its Play values.
    pub rect_id: String,
    /// The parent row's Layout Group placed this row.
    pub layout_controlled: bool,
    pub parent: Option<usize>,
    pub rect: Option<UiRect>,
    pub elements: Vec<UiElement>,
    pub button: Option<ButtonEntry>,
    /// Present when this row's children scroll inside it.
    pub scroll: Option<UiScroll>,
    /// The nearest row above this one that clips it: a scrolling group,
    /// whose viewport cuts it, or a Clip Children rect, whose rectangle
    /// does. Read it through [`UiFrame::clip_parent`], which also counts a
    /// script's Clip Children.
    pub clip: Option<usize>,
    /// It is reflected inside its parent, for a right-to-left language.
    pub mirrored: bool,
}

/// Whether a row cuts its children: it scrolls them, or its Clip Children
/// is on, a script's choice (`script`) over the authored one.
fn clips(row: &UiRow, script: Option<bool>) -> bool {
    row.scroll.is_some()
        || script.unwrap_or_else(|| row.rect.as_ref().is_some_and(|rect| rect.clip_children))
}

#[derive(Clone, Debug)]
pub struct UiLayer {
    pub canvas: String,
    pub order: usize,
    pub reference_height: f32,
    /// Its elements are placed inside the screen's safe area.
    pub safe_area: bool,
    /// Its Mirror for Right-to-Left is on.
    pub mirror: bool,
    pub rows: Vec<UiRow>,
}

#[derive(Clone, Debug)]
pub struct UiDrawPlan {
    pub layers: Vec<UiLayer>,
    pub has_buttons: bool,
}

impl UiDrawPlan {
    /// The canvases on screen of [`Self::plans`].
    #[cfg(test)]
    pub(crate) fn new(scene: &ComponentScene, hierarchy: &ObjectHierarchy) -> Option<Arc<Self>> {
        Self::plans(scene, hierarchy).0
    }

    /// One layer per enabled canvas at any depth whose whole chain of parents
    /// is enabled, by sort order and then object index. A canvas on screen
    /// fills it; its parents' transforms do not move it. Canvases in the
    /// world come apart from those, each in a plan of its own.
    pub(crate) fn plans(
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
    ) -> (Option<Arc<Self>>, Option<Arc<world::UiWorldPlan>>) {
        let mut roots: Vec<_> = scene
            .objects
            .iter()
            .enumerate()
            .filter_map(|(index, object)| {
                if !hierarchy.effectively_enabled[index] {
                    return None;
                }
                object
                    .components
                    .iter()
                    .find_map(|component| match &component.kind {
                        Component::UiCanvas(value) if component.enabled => Some((index, value)),
                        _ => None,
                    })
            })
            .collect();
        if roots.is_empty() {
            return (None, None);
        }
        roots.sort_by_key(|(root, canvas)| (canvas.sort_order, *root));
        let mut children = vec![Vec::new(); scene.objects.len()];
        for (index, parent) in hierarchy.parents.iter().enumerate() {
            if let Some(parent) = parent {
                children[*parent].push(index);
            }
        }
        let mut layers = Vec::new();
        let mut has_buttons = false;
        let mut world = Vec::new();
        for (index, canvas) in roots {
            let screen_buttons = has_buttons;
            has_buttons = false;
            let mut rows = Vec::new();
            // Per row: its Layout Group and how far its next child starts.
            let mut layouts: Vec<Option<(UiLayout, f32, String)>> = Vec::new();
            let mut pending: Vec<_> = children[index]
                .iter()
                .rev()
                .map(|&child| (child, None))
                .collect();
            while let Some((child, parent)) = pending.pop() {
                let object = &scene.objects[child];
                if !object.enabled {
                    continue;
                }
                let mut rect = None;
                let mut rect_id = String::new();
                let mut layout = None;
                let mut layout_id = String::new();
                let mut elements = Vec::new();
                let mut button = None;
                for component in object
                    .components
                    .iter()
                    .filter(|component| component.enabled)
                {
                    match &component.kind {
                        Component::UiRect(value) => {
                            rect = Some(value.clone());
                            rect_id.clone_from(&component.id);
                        }
                        Component::UiLayout(value) => {
                            layout = Some(value.clone());
                            layout_id.clone_from(&component.id);
                        }
                        Component::UiText(value) => elements.push(UiElement::Text {
                            id: component.id.clone(),
                            value: value.clone(),
                        }),
                        Component::UiImage(value) => elements.push(UiElement::Image {
                            id: component.id.clone(),
                            value: value.clone(),
                        }),
                        Component::UiOnScreenControl(value) => {
                            elements.push(UiElement::OnScreen {
                                id: component.id.clone(),
                                value: value.clone(),
                            });
                        }
                        Component::UiButton(style) => {
                            button = Some(ButtonEntry {
                                id: component.id.clone(),
                                owner: object.id.clone(),
                                style: style.clone(),
                                slider: None,
                                input: None,
                                toggle: None,
                                dropdown: None,
                            });
                        }
                        Component::UiSlider(slider) => {
                            button = Some(ButtonEntry {
                                id: component.id.clone(),
                                owner: object.id.clone(),
                                style: slider.tints(),
                                slider: Some(slider.clone()),
                                input: None,
                                toggle: None,
                                dropdown: None,
                            });
                        }
                        Component::UiInputField(field) => {
                            button = Some(ButtonEntry {
                                id: component.id.clone(),
                                owner: object.id.clone(),
                                style: field.tints(),
                                slider: None,
                                input: Some(field.clone()),
                                toggle: None,
                                dropdown: None,
                            });
                        }
                        Component::UiToggle(toggle) => {
                            button = Some(ButtonEntry {
                                id: component.id.clone(),
                                owner: object.id.clone(),
                                style: toggle.tints(),
                                slider: None,
                                input: None,
                                toggle: Some(toggle.clone()),
                                dropdown: None,
                            });
                        }
                        Component::UiDropdown(dropdown) => {
                            button = Some(ButtonEntry {
                                id: component.id.clone(),
                                owner: object.id.clone(),
                                style: dropdown.tints(),
                                slider: None,
                                input: None,
                                toggle: None,
                                dropdown: Some(dropdown.clone()),
                            });
                        }
                        _ => {}
                    }
                }
                let next_parent = if let Some(mut rect) = rect {
                    // A Layout Group on the parent row decides where this goes.
                    let mut layout_controlled = false;
                    if let Some((group, offset, _)) =
                        parent.and_then(|row: usize| layouts[row].as_mut())
                    {
                        let clip_children = rect.clip_children;
                        (rect, *offset) = group.place(*offset, &rect);
                        // The group places it; whether it cuts its own
                        // children is still its own choice.
                        rect.clip_children = clip_children;
                        layout_controlled = true;
                    }
                    layouts.push(layout.map(|group| (group, 0.0, layout_id)));
                    has_buttons |= button.is_some();
                    let row = rows.len();
                    rows.push(UiRow {
                        owner_index: child,
                        rect_id,
                        layout_controlled,
                        parent,
                        rect: Some(rect),
                        elements,
                        button,
                        scroll: None,
                        clip: None,
                        mirrored: false,
                    });
                    Some(row)
                } else {
                    parent
                };
                pending.extend(
                    children[child]
                        .iter()
                        .rev()
                        .map(|&index| (index, next_parent)),
                );
            }
            // Every child is placed: a scrolling group knows its content, and
            // each row the nearest row that clips it, a scrolling group or a
            // Clip Children rect. Parents come first.
            for row in 0..rows.len() {
                if let Some((group, offset, component)) =
                    layouts[row].as_ref().filter(|(group, ..)| group.scroll)
                {
                    rows[row].scroll = Some(UiScroll {
                        id: scene.objects[rows[row].owner_index].id.clone(),
                        component: component.clone(),
                        horizontal: group.horizontal(),
                        padding: group.padding,
                        content: group.content_length(*offset),
                        mirrored: false,
                    });
                }
                rows[row].clip = rows[row].parent.and_then(|parent| {
                    if clips(&rows[parent], None) {
                        Some(parent)
                    } else {
                        rows[parent].clip
                    }
                });
            }
            let layer = (!rows.is_empty()).then(|| UiLayer {
                canvas: scene.objects[index].id.clone(),
                order: index,
                reference_height: canvas.reference_height,
                safe_area: canvas.safe_area && canvas.world.is_none(),
                mirror: canvas.mirror_right_to_left,
                rows,
            });
            if canvas.world.is_some() {
                world.extend(layer.map(|layer| {
                    let plan = Self {
                        layers: vec![layer],
                        has_buttons,
                    };
                    (canvas, plan)
                }));
                has_buttons = screen_buttons;
            } else {
                layers.extend(layer);
                has_buttons |= screen_buttons;
            }
        }
        let screen = (!layers.is_empty()).then(|| {
            Arc::new(Self {
                layers,
                has_buttons,
            })
        });
        let world = (!world.is_empty())
            .then(|| world::UiWorldPlan::new(scene, world))
            .flatten();
        (screen, world)
    }
}

#[derive(Clone, Debug)]
pub struct UiFrame {
    pub plan: Arc<UiDrawPlan>,
    pub overrides: Arc<BTreeMap<String, UiOverride>>,
    /// The current language's strings, by localization key.
    pub strings: Arc<BTreeMap<String, String>>,
    /// The current language, whose rules choose plural forms.
    pub language: Arc<str>,
    /// What each `{action:jump}` place shows for the device in use.
    pub prompts: Arc<crate::input::ActionPrompts>,
    /// Which way the shown language reads, and the Canvases it mirrors.
    pub direction: mirror::UiDirection,
}

impl UiFrame {
    /// What a Text shows: a script's own text first, then the current
    /// language's string for its key, filled with the script's values, then
    /// the authored text. A place such as `{action:jump}` in any of them
    /// shows that action's prompt.
    pub fn text<'a>(&'a self, id: &str, value: &'a UiText) -> std::borrow::Cow<'a, str> {
        use std::borrow::Cow;
        let prompt = |text: &'a str| {
            // Most Texts have no place and stop here.
            if prompt::has_place(text) {
                prompt::fill(text, &self.prompts, self.rich_text(id, value))
            } else {
                Cow::Borrowed(text)
            }
        };
        let entry = self.overrides.get(id);
        if let Some(text) = entry.and_then(|entry| entry.text.as_deref()) {
            return prompt(text);
        }
        if !value.key.is_empty() {
            if let Some(text) = self.strings.get(&value.key) {
                return match entry.and_then(|entry| entry.values.as_deref()) {
                    Some(values) if !values.is_empty() => {
                        // A value is data: on a Rich Text its brackets are
                        // drawn, never read as tags.
                        let escaped;
                        let rich_text = self.rich_text(id, value);
                        let values = if rich_text {
                            escaped = escape_values(values);
                            escaped.as_ref()
                        } else {
                            values
                        };
                        let prompts = |action: &str| {
                            prompt::shown(&self.prompts, action, rich_text).map(Cow::into_owned)
                        };
                        crate::localization::format::format_with(
                            text,
                            values,
                            &self.language,
                            &prompts,
                        )
                        .text
                    }
                    _ => prompt(text),
                };
            }
        }
        prompt(&value.text)
    }

    /// Whether a Text may show a prompt now.
    pub fn has_prompts(&self) -> bool {
        let keyed = |value: &UiText| {
            let text = self.strings.get(&value.key);
            text.is_some_and(|text| prompt::has_place(text)) || prompt::has_place(&value.text)
        };
        let rows = self.plan.layers.iter().flat_map(|layer| &layer.rows);
        rows.flat_map(|row| &row.elements)
            .any(|element| matches!(element, UiElement::Text { value, .. } if keyed(value)))
    }

    /// Whether a Text reads tags now: a script's choice, else its own.
    pub fn rich_text(&self, id: &str, value: &UiText) -> bool {
        self.overrides
            .get(id)
            .and_then(|entry| entry.rich_text)
            .unwrap_or(value.rich_text)
    }

    /// A row's Rect Transform as it is now: a script's position and size
    /// over the authored ones. A Layout Group places its children itself. A
    /// mirrored row puts a script's position as far to the other side.
    pub fn row_rect<'a>(&'a self, row: &'a UiRow) -> Option<std::borrow::Cow<'a, UiRect>> {
        use std::borrow::Cow;
        let rect = row.rect.as_ref()?;
        let change = self.overrides.get(&row.rect_id).filter(|change| {
            !row.layout_controlled && (change.anchored.is_some() || change.size.is_some())
        });
        Some(match change {
            Some(change) => Cow::Owned(rect.placed(
                change.anchored.map_or_else(
                    || rect.position(),
                    |[x, y]| [if row.mirrored { -x } else { x }, y],
                ),
                change.size.unwrap_or_else(|| rect.size()),
            )),
            None => Cow::Borrowed(rect),
        })
    }

    /// A row's own opacity now: a script's, else the authored one.
    pub fn row_opacity(&self, row: &UiRow) -> f32 {
        self.overrides
            .get(&row.rect_id)
            .and_then(|change| change.opacity)
            .or_else(|| row.rect.as_ref().map(|rect| rect.opacity))
            .unwrap_or(1.0)
    }

    /// Whether a row cuts its children to its own rectangle now: a
    /// script's Clip Children, else the authored one. A scrolling group
    /// cuts them to its viewport whatever this says.
    pub fn clips_children(&self, row: &UiRow) -> bool {
        self.overrides
            .get(&row.rect_id)
            .and_then(|change| change.clip_children)
            .unwrap_or_else(|| row.rect.as_ref().is_some_and(|rect| rect.clip_children))
    }

    /// Each row's nearest clipping row above it, as [`UiRow::clip`], when a
    /// script has changed a Clip Children in this layer; none when the
    /// plan's own `clip` holds. Ask once per layer and read
    /// [`Self::clip_parent`].
    pub fn clip_parents(&self, layer: &UiLayer) -> Option<Vec<Option<usize>>> {
        if !self
            .overrides
            .values()
            .any(|change| change.clip_children.is_some())
        {
            return None;
        }
        let rows = &layer.rows;
        let mut parents: Vec<Option<usize>> = Vec::with_capacity(rows.len());
        for row in rows {
            let clip = row.parent.and_then(|parent| {
                let script = self
                    .overrides
                    .get(&rows[parent].rect_id)
                    .and_then(|change| change.clip_children);
                if clips(&rows[parent], script) {
                    Some(parent)
                } else {
                    parents[parent]
                }
            });
            parents.push(clip);
        }
        Some(parents)
    }

    /// The nearest row above row `index` of `layer` that clips it: a
    /// scrolling group or a Clip Children rect. `parents` is what
    /// [`Self::clip_parents`] gave for the layer.
    pub fn clip_parent(
        layer: &UiLayer,
        parents: Option<&[Option<usize>]>,
        index: usize,
    ) -> Option<usize> {
        parents.map_or(layer.rows[index].clip, |parents| parents[index])
    }

    pub fn interactable(&self, button: &ButtonEntry) -> bool {
        self.overrides
            .get(&button.id)
            .and_then(|change| change.interactable)
            .unwrap_or(button.style.interactable)
    }

    pub fn has_buttons(&self) -> bool {
        self.plan.has_buttons
    }

    /// Whether a scrolling Layout Group is shown. It takes the wheel and
    /// drags whatever its children are.
    pub fn has_scroll_views(&self) -> bool {
        self.plan
            .layers
            .iter()
            .any(|layer| layer.rows.iter().any(|row| row.scroll.is_some()))
    }

    /// Whether an On-Screen Control is on the Canvas, shown or not.
    pub fn has_on_screen_controls(&self) -> bool {
        let rows = self.plan.layers.iter().flat_map(|layer| &layer.rows);
        rows.flat_map(|row| &row.elements)
            .any(|element| matches!(element, UiElement::OnScreen { .. }))
    }

    /// Whether an On-Screen Control shows and works now.
    pub fn shows_control(&self, control: &UiOnScreenControl) -> bool {
        control.shows(self.prompts.device())
    }

    /// Whether the Game UI takes pointer input: a control or a scrolling group.
    pub fn takes_pointer(&self) -> bool {
        self.has_buttons() || self.has_scroll_views() || self.has_on_screen_controls()
    }

    /// An interactable Button on this object. Sliders, input fields and
    /// toggles do not click.
    pub fn button(&self, owner: &str) -> Option<&ButtonEntry> {
        self.interactive(owner).filter(|entry| {
            entry.slider.is_none()
                && entry.input.is_none()
                && entry.toggle.is_none()
                && entry.dropdown.is_none()
        })
    }

    /// An interactable Dropdown on this object, with its settings.
    pub fn dropdown(&self, owner: &str) -> Option<(&ButtonEntry, &UiDropdown)> {
        let entry = self.interactive(owner)?;
        Some((entry, entry.dropdown.as_ref()?))
    }

    /// A Dropdown's options now: a script's, else the authored ones.
    pub fn dropdown_options<'a>(&'a self, entry: &'a ButtonEntry) -> &'a [UiDropdownOption] {
        self.overrides
            .get(&entry.id)
            .and_then(|change| change.options.as_deref())
            .or_else(|| {
                entry
                    .dropdown
                    .as_ref()
                    .map(|dropdown| dropdown.options.as_slice())
            })
            .unwrap_or_default()
    }

    /// A Dropdown's chosen option now, from 0: the Play value, else the
    /// authored one, kept within its options.
    pub fn dropdown_value(&self, entry: &ButtonEntry) -> Option<u32> {
        let dropdown = entry.dropdown.as_ref()?;
        let value = self
            .overrides
            .get(&entry.id)
            .and_then(|change| change.value)
            .map_or(dropdown.value, |value| value.max(0.0) as u32);
        let count = self.dropdown_options(entry).len() as u32;
        Some(value.min(count.saturating_sub(1)))
    }

    /// What an option shows: the current language's string for its key,
    /// else its text.
    pub fn option_text<'a>(&'a self, option: &'a UiDropdownOption) -> &'a str {
        (!option.key.is_empty())
            .then(|| self.strings.get(&option.key))
            .flatten()
            .map_or(&option.text, String::as_str)
    }

    /// An interactable Toggle on this object, with its settings.
    pub fn toggle(&self, owner: &str) -> Option<(&ButtonEntry, &UiToggle)> {
        let entry = self.interactive(owner)?;
        Some((entry, entry.toggle.as_ref()?))
    }

    /// Whether a toggle is on now: the Play state, else the authored one.
    pub fn toggle_on(&self, entry: &ButtonEntry) -> Option<bool> {
        let toggle = entry.toggle.as_ref()?;
        Some(
            self.overrides
                .get(&entry.id)
                .and_then(|change| change.value)
                .map_or(toggle.is_on, |value| value >= 0.5),
        )
    }

    /// An interactable Input Field on this object, with its settings.
    pub fn input_field(&self, owner: &str) -> Option<(&ButtonEntry, &UiInputField)> {
        let entry = self.interactive(owner)?;
        Some((entry, entry.input.as_ref()?))
    }

    /// An input field's text now: the Play text, else the authored one.
    pub fn input_text<'a>(&'a self, entry: &'a ButtonEntry) -> Option<&'a str> {
        let field = entry.input.as_ref()?;
        Some(
            self.overrides
                .get(&entry.id)
                .and_then(|change| change.text.as_deref())
                .unwrap_or(&field.text),
        )
    }

    /// An interactable Slider on this object, with its settings.
    pub fn slider(&self, owner: &str) -> Option<(&ButtonEntry, &UiSlider)> {
        let entry = self.interactive(owner)?;
        Some((entry, entry.slider.as_ref()?))
    }

    /// A slider's value now: the Play value, else the authored one.
    pub fn slider_value(&self, entry: &ButtonEntry) -> Option<f32> {
        let slider = entry.slider.as_ref()?;
        Some(
            slider.clamp(
                self.overrides
                    .get(&entry.id)
                    .and_then(|change| change.value)
                    .unwrap_or(slider.value),
            ),
        )
    }

    /// The scrolling Layout Group on this object.
    pub fn scroll(&self, owner: &str) -> Option<&UiScroll> {
        self.plan
            .layers
            .iter()
            .flat_map(|layer| &layer.rows)
            .filter_map(|row| row.scroll.as_ref())
            .find(|scroll| scroll.id == owner)
    }

    /// Where a scrolling group is during Play, from 0 to 1, when a player
    /// or a script has moved it.
    pub fn scroll_value(&self, scroll: &UiScroll) -> Option<f32> {
        self.overrides
            .get(&scroll.component)
            .and_then(|change| change.value)
    }

    fn interactive(&self, owner: &str) -> Option<&ButtonEntry> {
        self.plan
            .layers
            .iter()
            .flat_map(|layer| &layer.rows)
            .filter_map(|row| row.button.as_ref())
            .find(|button| button.owner == owner && self.interactable(button))
    }
}

#[cfg(test)]
#[path = "game_ui_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "game_ui_nesting_tests.rs"]
mod nesting_tests;

#[cfg(test)]
#[path = "game_ui_clip_tests.rs"]
mod clip_tests;

#[cfg(test)]
#[path = "game_ui_on_screen_tests.rs"]
mod on_screen_tests;
