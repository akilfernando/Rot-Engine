//! Sprite Renderer frames and clips in the Inspector, and the Sprite
//! Editor: cut the sheet into frames by grid or by islands of opaque
//! pixels, drag rectangles and pivots, then Apply them as one Undo step.
//! Cancel leaves the scene unchanged.
use crate::scene_editor::component_field;
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_assets::{AssetStore, TextureFormat};
use rot_scene::sprite::{SheetFrame, SpriteRenderer};
use rot_scene::sprite_clip::{format_frame_list, parse_frame_list, ClipMode, SpriteClip};
use rot_scene::sprite_slice::{self, GridCells, GridSlice};
use std::sync::Arc;

const PIVOTS: [(Text, [f32; 2]); 9] = [
    (Text::SpritePivotCenter, [0.5, 0.5]),
    (Text::SpritePivotTopLeft, [0.0, 1.0]),
    (Text::SpritePivotTop, [0.5, 1.0]),
    (Text::SpritePivotTopRight, [1.0, 1.0]),
    (Text::SpritePivotLeft, [0.0, 0.5]),
    (Text::SpritePivotRight, [1.0, 0.5]),
    (Text::SpritePivotBottomLeft, [0.0, 0.0]),
    (Text::SpritePivotBottom, [0.5, 0.0]),
    (Text::SpritePivotBottomRight, [1.0, 0.0]),
];

pub(in crate::scene_editor) fn number<N: component_field::FieldNumber>(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut N,
    speed: f64,
    range: std::ops::RangeInclusive<N>,
    hint: Text,
) -> bool {
    let before = *value;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number(ui, value, label, speed, range)
            .labelled_by(id)
            .on_hover_text(hint.plain());
    });
    before != *value
}

pub(in crate::scene_editor) fn button(
    ui: &mut egui::Ui,
    label: Text,
    enabled: bool,
    hint: Text,
) -> bool {
    let response = ui
        .add_enabled(enabled, egui::Button::new(label.plain()))
        .on_hover_text(hint.plain())
        .on_disabled_hover_text(hint.plain());
    editor_theme::paint_focus_ring(ui, &response);
    #[cfg(test)]
    component_field::remember_test_field(ui, label, response.id);
    response.clicked()
}

/// Pixels Per Unit and the frame count when the sheet is cut, and Edit
/// Frames…, which opens the Sprite Editor on the loaded Texture.
pub(super) fn frame_fields(
    ui: &mut egui::Ui,
    value: &mut SpriteRenderer,
    assets: Option<&AssetStore>,
) {
    if !value.frames.is_empty() {
        ui_kit::property_row_with_label(ui, Text::SpriteFrames.plain(), |ui, _| {
            let count = Text::SpriteFrameCount
                .plain()
                .replace("{n}", &value.frames.len().to_string());
            ui.label(count);
        });
        number(
            ui,
            Text::SpritePixelsPerUnit,
            &mut value.pixels_per_unit,
            0.5,
            SpriteRenderer::PIXELS_PER_UNIT_RANGE,
            Text::SpritePixelsPerUnitHint,
        );
    }
    let editor = ui.make_persistent_id("sprite-editor");
    let texture = value
        .texture
        .as_deref()
        .and_then(|id| Some((id, assets?.texture(id)?)));
    let open = ui
        .horizontal(|ui| {
            let hint = if texture.is_some() {
                Text::SpriteEditFramesHint
            } else {
                Text::SpriteEditFramesNeedsTexture
            };
            button(ui, Text::SpriteEditFrames, texture.is_some(), hint)
        })
        .inner;
    // The draft lives on the heap in egui's memory between frames.
    if let Some((id, texture)) = texture.filter(|_| open) {
        let draft = Box::new(Draft::open(ui.ctx(), value, id, texture));
        ui.data_mut(|data| data.insert_temp(editor, draft));
    }
    let Some(mut draft) = ui.data(|data| data.get_temp::<Box<Draft>>(editor)) else {
        return;
    };
    let keep = match draft.show(ui.ctx()) {
        Some(Close::Apply) => match draft.applied(value) {
            Ok(applied) => {
                *value = applied;
                component_field::note(ui, Text::SpriteEditFrames);
                false
            }
            Err(error) => {
                draft.error = Some(error);
                true
            }
        },
        Some(Close::Cancel) => false,
        None => true,
    };
    ui.data_mut(|data| {
        if keep {
            data.insert_temp(editor, draft);
        } else {
            data.remove::<Box<Draft>>(editor);
        }
    });
}

/// Clips: Name, Clip Frames, rate and Mode for each, Add Clip, and the
/// Default Clip. Frames typed as "0-3,5" are kept only when they parse.
pub(super) fn clip_fields(ui: &mut egui::Ui, value: &mut SpriteRenderer) {
    ui.push_id("sprite_clips", |ui| {
        ui_kit::section_title(ui, Text::SpriteClips.plain());
        let count = value.frame_count();
        let mut remove = None;
        for (index, clip) in value.clips.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                clip_rows(ui, clip, count, || remove = Some(index))
            });
        }
        if let Some(index) = remove {
            let name = value.clips.remove(index).name;
            if value.default_clip.as_deref() == Some(name.as_str()) {
                value.default_clip = None;
            }
            component_field::note(ui, Text::SpriteClipRemove);
        }
        let room = value.clips.len() < SpriteClip::MAX_CLIPS;
        let hint = if room {
            Text::SpriteClipAddHint
        } else {
            Text::SpriteClipsFull
        };
        if button(ui, Text::SpriteClipAdd, room, hint) {
            let name = (1..)
                .map(|n| {
                    Text::SpriteClipDefaultName
                        .plain()
                        .replace("{n}", &n.to_string())
                })
                .find(|name| value.clip_index(name).is_none())
                .unwrap_or_default();
            value.clips.push(SpriteClip {
                name,
                frames: (0..count.min(SpriteClip::MAX_FRAMES as u32)).collect(),
                ..SpriteClip::default()
            });
            component_field::note(ui, Text::SpriteClipAdd);
        }
        if !value.clips.is_empty() {
            default_clip_field(ui, value);
        }
    });
}

fn clip_rows(ui: &mut egui::Ui, clip: &mut SpriteClip, count: u32, mut remove: impl FnMut()) {
    ui_kit::property_row_with_label(ui, Text::SpriteClipName.plain(), |ui, id| {
        let mut name = clip.name.clone();
        let width = ui.available_width();
        component_field::text(ui, &mut name, |edit| {
            edit.desired_width(width).char_limit(SpriteClip::MAX_NAME)
        })
        .labelled_by(id)
        .on_hover_text(Text::SpriteClipNameHint.plain());
        let name = name.trim();
        if !name.is_empty() && name != clip.name {
            clip.name = name.to_owned();
            component_field::note(ui, Text::SpriteClipName);
        }
    });
    let error = ui.make_persistent_id("frames-error");
    ui_kit::property_row_with_label(ui, Text::SpriteClipFrames.plain(), |ui, id| {
        let shown = format_frame_list(&clip.frames);
        let mut typed = shown.clone();
        let width = ui.available_width();
        let response = component_field::text(ui, &mut typed, |edit| edit.desired_width(width))
            .labelled_by(id)
            .on_hover_text(Text::SpriteClipFramesHint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::SpriteClipFrames, response.id);
        let _ = response;
        if typed != shown {
            match parse_frame_list(&typed, count) {
                Ok(frames) => {
                    ui.data_mut(|data| data.remove::<String>(error));
                    if frames != clip.frames {
                        clip.frames = frames;
                        component_field::note(ui, Text::SpriteClipFrames);
                    }
                }
                Err(message) => {
                    ui.data_mut(|data| data.insert_temp(error, message));
                }
            }
        }
    });
    if let Some(message) = ui.data(|data| data.get_temp::<String>(error)) {
        ui_kit::status_warning(ui, &message);
    }
    number(
        ui,
        Text::SpriteClipFps,
        &mut clip.fps,
        0.1,
        rot_scene::sprite::SpriteAnimation::FPS,
        Text::SpriteClipFps,
    );
    ui_kit::property_row_with_label(ui, Text::SpriteClipMode.plain(), |ui, id| {
        let before = clip.mode;
        let caption = mode_label(clip.mode);
        egui::ComboBox::from_id_salt("clip-mode")
            .width(ui.available_width())
            .selected_text(caption.plain())
            .show_ui(ui, |ui| {
                for mode in [ClipMode::Loop, ClipMode::PingPong, ClipMode::Once] {
                    ui.selectable_value(&mut clip.mode, mode, mode_label(mode).plain());
                }
            })
            .response
            .labelled_by(id)
            .on_hover_text(Text::SpriteClipMode.plain());
        if clip.mode != before {
            component_field::note(ui, Text::SpriteClipMode);
        }
    });
    if button(ui, Text::SpriteClipRemove, true, Text::SpriteClipRemove) {
        remove();
    }
}

fn mode_label(mode: ClipMode) -> Text {
    match mode {
        ClipMode::Loop => Text::SpriteClipLoop,
        ClipMode::PingPong => Text::SpriteClipPingPong,
        ClipMode::Once => Text::SpriteClipOnce,
    }
}

fn default_clip_field(ui: &mut egui::Ui, value: &mut SpriteRenderer) {
    ui_kit::property_row_with_label(ui, Text::SpriteDefaultClip.plain(), |ui, id| {
        let before = value.default_clip.clone();
        let caption = before.as_deref().unwrap_or(Text::SpriteNoClip.plain());
        egui::ComboBox::from_id_salt("default-clip")
            .width(ui.available_width())
            .truncate()
            .selected_text(caption)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut value.default_clip, None, Text::SpriteNoClip.plain());
                for clip in &value.clips {
                    let name = Some(clip.name.clone());
                    ui.selectable_value(&mut value.default_clip, name, &clip.name);
                }
            })
            .response
            .labelled_by(id)
            .on_hover_text(Text::SpriteDefaultClipHint.plain());
        if value.default_clip != before {
            component_field::note(ui, Text::SpriteDefaultClip);
        }
    });
}

/// Keep clips and the Animation inside a new frame count: frames past it
/// leave each clip, and a clip left empty keeps frame 0.
pub(super) fn fit_to_frames(value: &mut SpriteRenderer) {
    let last = value.frame_count() - 1;
    value.frame = value.frame.min(last);
    for clip in &mut value.clips {
        clip.frames.retain(|&frame| frame <= last);
        if clip.frames.is_empty() {
            clip.frames.push(0);
        }
    }
    if let Some(animation) = &mut value.animation {
        animation.first = animation.first.min(last);
        animation.last = animation
            .last
            .map(|frame| frame.clamp(animation.first, last));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Close {
    Apply,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A new frame from this sheet pixel.
    Create([f32; 2]),
    /// The selected frame, grabbed this far from its top-left corner.
    Move([f32; 2]),
    Resize,
    Pivot,
}

/// The Sprite Editor's working copy: nothing reaches the scene until Apply.
#[derive(Clone)]
pub(super) struct Draft {
    sheet: [u32; 2],
    frames: Vec<SheetFrame>,
    selected: Option<usize>,
    by_size: bool,
    count: [u32; 2],
    cell: [u32; 2],
    offset: [u32; 2],
    padding: [u32; 2],
    min_size: u32,
    /// The pivot new frames get.
    pivot: [f32; 2],
    image: Option<egui::TextureHandle>,
    /// The first mip's pixels and size, for Auto Slice, when uncompressed.
    pixels: Option<Arc<([u32; 2], Vec<u8>)>>,
    drag: Option<Drag>,
    error: Option<String>,
}

impl Draft {
    /// Frames already cut keep their sheet size; a sheet cut for the first
    /// time is measured from the Texture as loaded.
    fn open(
        ctx: &egui::Context,
        value: &SpriteRenderer,
        id: &str,
        texture: &rot_assets::Texture,
    ) -> Self {
        let loaded = [texture.width.max(1), texture.height.max(1)];
        let sheet = if value.frames.is_empty() {
            loaded.map(|side| side.min(SpriteRenderer::MAX_SHEET))
        } else {
            value.sheet_size
        };
        let rgba = matches!(
            texture.format,
            TextureFormat::Rgba8Srgb | TextureFormat::Rgba8Unorm
        );
        let image = rgba
            .then(|| {
                let mip = texture
                    .mips
                    .iter()
                    .find(|mip| mip.width <= 2048 && mip.height <= 2048)?;
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [mip.width as usize, mip.height as usize],
                    &mip.bytes,
                );
                Some(ctx.load_texture(
                    format!("sprite-editor-{id}"),
                    image,
                    egui::TextureOptions::NEAREST,
                ))
            })
            .flatten();
        let pixels = rgba
            .then(|| texture.mips.first())
            .flatten()
            .map(|mip| Arc::new(([mip.width, mip.height], mip.bytes.clone())));
        let cells = [value.columns, value.rows];
        Self {
            sheet,
            frames: value.frames.clone(),
            selected: None,
            by_size: false,
            count: cells,
            cell: [0, 1].map(|side| (sheet[side] / cells[side].max(1)).max(1)),
            offset: [0, 0],
            padding: [0, 0],
            min_size: 2,
            pivot: SheetFrame::CENTER,
            image,
            pixels,
            drag: None,
            error: None,
        }
    }

    /// The sprite with these frames, its clips and Animation kept inside
    /// them; an error when the result is not a valid Sprite Renderer.
    fn applied(&self, value: &SpriteRenderer) -> Result<SpriteRenderer, String> {
        let mut applied = value.clone();
        applied.frames.clone_from(&self.frames);
        applied.sheet_size = if self.frames.is_empty() {
            [0, 0]
        } else {
            self.sheet
        };
        fit_to_frames(&mut applied);
        applied
            .validate("sprite")
            .map(|()| applied)
            .map_err(|error| error.to_string())
    }

    fn slice_grid(&mut self) {
        let cells = if self.by_size {
            GridCells::Size(self.cell)
        } else {
            GridCells::Count(self.count)
        };
        let grid = GridSlice {
            cells,
            offset: self.offset,
            padding: self.padding,
        };
        self.replace(grid.rects(self.sheet));
    }

    fn auto_slice(&mut self) {
        let Some(pixels) = self.pixels.clone() else {
            return;
        };
        let (size, bytes) = pixels.as_ref();
        // Islands are found in the loaded pixels, then scaled outwards to
        // the sheet's size when the import made the texture smaller.
        let scale = [0, 1].map(|side| f64::from(self.sheet[side]) / f64::from(size[side]));
        let rects = sprite_slice::islands(*size, bytes, self.min_size)
            .into_iter()
            .map(|[x, y, w, h]| {
                let low = |v: u32, side: usize| (f64::from(v) * scale[side]).floor() as u32;
                let high = |v: u32, side: usize| {
                    ((f64::from(v) * scale[side]).ceil() as u32).min(self.sheet[side])
                };
                let (left, top) = (low(x, 0), low(y, 1));
                [left, top, high(x + w, 0) - left, high(y + h, 1) - top]
            })
            .collect();
        self.replace(rects);
    }

    fn replace(&mut self, rects: Vec<[u32; 4]>) {
        self.frames = rects
            .into_iter()
            .map(|rect| SheetFrame {
                rect,
                pivot: self.pivot,
            })
            .collect();
        self.selected = None;
        self.error = None;
    }

    fn show(&mut self, ctx: &egui::Context) -> Option<Close> {
        let modal = egui::Modal::new(egui::Id::unique("sprite-editor"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                let screen = ui.ctx().content_rect();
                ui.set_width((screen.width() - 96.0).clamp(360.0, 980.0));
                ui.heading(Text::SpriteEditor.plain());
                let height = (screen.height() - 220.0).clamp(220.0, 640.0);
                ui.horizontal_top(|ui| {
                    let canvas = (ui.available_width() - 300.0).max(200.0);
                    ui.vertical(|ui| {
                        self.canvas(ui, egui::vec2(canvas, height));
                        ui.label(egui::RichText::new(Text::SpriteEditorCanvasHint.plain()).weak());
                    });
                    ui.vertical(|ui| {
                        ui.set_width(280.0);
                        egui::ScrollArea::vertical()
                            .max_height(height)
                            .show(ui, |ui| self.side(ui));
                    });
                });
                if let Some(error) = &self.error {
                    ui_kit::status_warning(ui, error).on_hover_text(error);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let apply = editor_theme::primary_button(ui, Text::SpriteApplyFrames.plain());
                    #[cfg(test)]
                    component_field::remember_test_field(ui, Text::SpriteApplyFrames, apply.id);
                    let cancel = ui_kit::button(ui, Text::ComponentCancel.plain());
                    #[cfg(test)]
                    component_field::remember_test_field(ui, Text::ComponentCancel, cancel.id);
                    if apply.clicked() {
                        Some(Close::Apply)
                    } else if cancel.clicked() {
                        Some(Close::Cancel)
                    } else {
                        None
                    }
                })
                .inner
            });
        let escape = modal.is_top_modal
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape {
            Some(Close::Cancel)
        } else {
            modal.inner
        }
    }

    fn side(&mut self, ui: &mut egui::Ui) {
        ui_kit::section_title(ui, Text::SpriteSliceGrid.plain());
        ui_kit::property_row_with_label(ui, Text::SpriteSliceBy.plain(), |ui, _| {
            ui.selectable_value(&mut self.by_size, false, Text::SpriteCellCount.plain());
            ui.selectable_value(&mut self.by_size, true, Text::SpriteCellSize.plain());
        });
        let sheet = SpriteRenderer::MAX_SHEET;
        if self.by_size {
            let [width, height] = &mut self.cell;
            number(
                ui,
                Text::SpriteCellWidth,
                width,
                0.1,
                1..=sheet,
                Text::SpriteCellWidth,
            );
            number(
                ui,
                Text::SpriteCellHeight,
                height,
                0.1,
                1..=sheet,
                Text::SpriteCellHeight,
            );
        } else {
            let [columns, rows] = &mut self.count;
            let most = SpriteRenderer::MAX_FRAMES as u32;
            number(
                ui,
                Text::SpriteColumns,
                columns,
                0.05,
                1..=most,
                Text::SpriteColumns,
            );
            number(ui, Text::SpriteRows, rows, 0.05, 1..=most, Text::SpriteRows);
        }
        let [x, y] = &mut self.offset;
        number(
            ui,
            Text::SpriteOffsetX,
            x,
            0.1,
            0..=sheet,
            Text::SpriteOffsetX,
        );
        number(
            ui,
            Text::SpriteOffsetY,
            y,
            0.1,
            0..=sheet,
            Text::SpriteOffsetY,
        );
        let [x, y] = &mut self.padding;
        number(
            ui,
            Text::SpritePaddingX,
            x,
            0.1,
            0..=sheet,
            Text::SpritePaddingX,
        );
        number(
            ui,
            Text::SpritePaddingY,
            y,
            0.1,
            0..=sheet,
            Text::SpritePaddingY,
        );
        if button(ui, Text::SpriteSliceGrid, true, Text::SpriteSliceGridHint) {
            self.slice_grid();
        }
        ui_kit::section_title(ui, Text::SpriteAutoSlice.plain());
        number(
            ui,
            Text::SpriteMinimumSize,
            &mut self.min_size,
            0.1,
            1..=sheet,
            Text::SpriteMinimumSizeHint,
        );
        let readable = self.pixels.is_some();
        let hint = if readable {
            Text::SpriteAutoSliceHint
        } else {
            Text::SpriteAutoSliceCompressed
        };
        if button(ui, Text::SpriteAutoSlice, readable, hint) {
            self.auto_slice();
        }
        ui_kit::section_title(ui, Text::SpriteFrames.plain());
        ui.label(
            Text::SpriteFramesCount
                .plain()
                .replace("{n}", &self.frames.len().to_string()),
        );
        self.pivot_field(ui);
        self.selected_fields(ui);
        let any = !self.frames.is_empty();
        if button(
            ui,
            Text::SpriteClearFrames,
            any,
            Text::SpriteClearFramesHint,
        ) {
            self.replace(Vec::new());
        }
    }

    /// A preset sets the selected frame's pivot, or every frame's and new
    /// frames' when none is selected.
    fn pivot_field(&mut self, ui: &mut egui::Ui) {
        let current = match self.selected {
            Some(index) => self.frames[index].pivot,
            None => self.pivot,
        };
        let caption = PIVOTS
            .iter()
            .find(|(_, pivot)| *pivot == current)
            .map_or(Text::SpritePivotCustom, |(label, _)| *label);
        let mut chosen = None;
        ui_kit::property_row_with_label(ui, Text::SpritePivot.plain(), |ui, id| {
            egui::ComboBox::from_id_salt("sprite-pivot")
                .width(ui.available_width())
                .selected_text(caption.plain())
                .show_ui(ui, |ui| {
                    for (label, pivot) in PIVOTS {
                        if ui
                            .selectable_label(pivot == current, label.plain())
                            .clicked()
                        {
                            chosen = Some(pivot);
                        }
                    }
                })
                .response
                .labelled_by(id)
                .on_hover_text(Text::SpritePivotHint.plain());
        });
        if let Some(pivot) = chosen {
            self.set_pivot(pivot);
        }
    }

    fn set_pivot(&mut self, pivot: [f32; 2]) {
        match self.selected {
            Some(index) => self.frames[index].pivot = pivot,
            None => {
                self.pivot = pivot;
                for frame in &mut self.frames {
                    frame.pivot = pivot;
                }
            }
        }
    }

    fn selected_fields(&mut self, ui: &mut egui::Ui) {
        let Some(index) = self.selected.filter(|&index| index < self.frames.len()) else {
            ui.label(egui::RichText::new(Text::SpriteNoFrameSelected.plain()).weak());
            return;
        };
        ui.label(
            Text::SpriteSelectedFrame
                .plain()
                .replace("{n}", &index.to_string()),
        );
        let sheet = self.sheet;
        let frame = &mut self.frames[index];
        let [x, y, w, h] = &mut frame.rect;
        number(
            ui,
            Text::SpriteFrameLeft,
            x,
            0.1,
            0..=sheet[0] - 1,
            Text::SpriteFrameLeft,
        );
        number(
            ui,
            Text::SpriteFrameTop,
            y,
            0.1,
            0..=sheet[1] - 1,
            Text::SpriteFrameTop,
        );
        let (most_w, most_h) = (sheet[0] - *x, sheet[1] - *y);
        number(
            ui,
            Text::SpriteFrameWidth,
            w,
            0.1,
            1..=most_w,
            Text::SpriteFrameWidth,
        );
        number(
            ui,
            Text::SpriteFrameHeight,
            h,
            0.1,
            1..=most_h,
            Text::SpriteFrameHeight,
        );
        *w = (*w).min(sheet[0] - *x);
        *h = (*h).min(sheet[1] - *y);
        let [px, py] = &mut frame.pivot;
        number(
            ui,
            Text::SpritePivotX,
            px,
            0.01,
            SheetFrame::PIVOT,
            Text::SpritePivotX,
        );
        number(
            ui,
            Text::SpritePivotY,
            py,
            0.01,
            SheetFrame::PIVOT,
            Text::SpritePivotY,
        );
        if button(ui, Text::SpriteRemoveFrame, true, Text::SpriteRemoveFrame) {
            self.frames.remove(index);
            self.selected = None;
        }
    }

    /// The sheet fitted into `size`, its frames outlined and numbered, and
    /// the selected frame's pivot dot and corner handle.
    fn canvas(&mut self, ui: &mut egui::Ui, size: egui::Vec2) {
        let (area, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, ui.visuals().extreme_bg_color);
        let [sw, sh] = self.sheet.map(|side| side as f32);
        let scale = (area.width() / sw).min(area.height() / sh);
        let image = egui::Rect::from_center_size(area.center(), egui::vec2(sw, sh) * scale);
        if let Some(texture) = &self.image {
            let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            painter.image(texture.id(), image, uv, egui::Color32::WHITE);
        }
        let to_screen = |x: f32, y: f32| image.min + egui::vec2(x, y) * scale;
        let to_sheet = |pos: egui::Pos2| {
            let local = (pos - image.min) / scale;
            [local.x.clamp(0.0, sw), local.y.clamp(0.0, sh)]
        };
        let screen_rect = |frame: &SheetFrame| {
            let [x, y, w, h] = frame.rect.map(|v| v as f32);
            egui::Rect::from_min_max(to_screen(x, y), to_screen(x + w, y + h))
        };
        // The pivot is measured from the frame's bottom-left corner, up.
        let pivot_at = |frame: &SheetFrame| {
            let rect = screen_rect(frame);
            egui::pos2(
                rect.left() + frame.pivot[0] * rect.width(),
                rect.bottom() - frame.pivot[1] * rect.height(),
            )
        };
        if let Some(pos) = response.interact_pointer_pos() {
            if response.drag_started() {
                self.begin_drag(pos, to_sheet(pos), &screen_rect, &pivot_at);
            } else if response.dragged() {
                self.continue_drag(to_sheet(pos), &screen_rect);
            }
        }
        if response.drag_stopped() {
            self.drag = None;
        }
        if response.clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                self.selected = self.frame_at(pos, &screen_rect);
            }
        }
        let line = ui.visuals().widgets.noninteractive.fg_stroke.color;
        let accent = ui.visuals().selection.stroke.color;
        for (index, frame) in self.frames.iter().enumerate() {
            let selected = self.selected == Some(index);
            let (width, color) = if selected { (2.0, accent) } else { (1.0, line) };
            let rect = screen_rect(frame);
            painter.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(width, color),
                egui::StrokeKind::Inside,
            );
            painter.text(
                rect.left_top() + egui::vec2(2.0, 1.0),
                egui::Align2::LEFT_TOP,
                index.to_string(),
                egui::FontId::proportional(ui_kit::tokens::TEXT_SMALL),
                color,
            );
            if selected {
                painter.circle_filled(pivot_at(frame), 4.0, accent);
                let handle =
                    egui::Rect::from_center_size(rect.right_bottom(), egui::vec2(8.0, 8.0));
                painter.rect_filled(handle, 0.0, accent);
            }
        }
    }

    fn frame_at(
        &self,
        pos: egui::Pos2,
        screen_rect: &dyn Fn(&SheetFrame) -> egui::Rect,
    ) -> Option<usize> {
        self.frames
            .iter()
            .rposition(|frame| screen_rect(frame).contains(pos))
    }

    fn begin_drag(
        &mut self,
        pos: egui::Pos2,
        at: [f32; 2],
        screen_rect: &dyn Fn(&SheetFrame) -> egui::Rect,
        pivot_at: &dyn Fn(&SheetFrame) -> egui::Pos2,
    ) {
        let near = |a: egui::Pos2, b: egui::Pos2| a.distance(b) <= 8.0;
        if let Some(frame) = self.selected.and_then(|index| self.frames.get(index)) {
            if near(pos, pivot_at(frame)) {
                self.drag = Some(Drag::Pivot);
                return;
            }
            if near(pos, screen_rect(frame).right_bottom()) {
                self.drag = Some(Drag::Resize);
                return;
            }
        }
        if let Some(index) = self.frame_at(pos, screen_rect) {
            self.selected = Some(index);
            let [x, y, ..] = self.frames[index].rect;
            self.drag = Some(Drag::Move([at[0] - x as f32, at[1] - y as f32]));
            return;
        }
        if self.frames.len() < SpriteRenderer::MAX_FRAMES {
            let [x, y] = at.map(|v| v.floor() as u32);
            let x = x.min(self.sheet[0] - 1);
            let y = y.min(self.sheet[1] - 1);
            self.frames.push(SheetFrame {
                rect: [x, y, 1, 1],
                pivot: self.pivot,
            });
            self.selected = Some(self.frames.len() - 1);
            self.drag = Some(Drag::Create([x as f32, y as f32]));
        }
    }

    fn continue_drag(&mut self, at: [f32; 2], _: &dyn Fn(&SheetFrame) -> egui::Rect) {
        let (Some(drag), Some(index)) = (self.drag, self.selected) else {
            return;
        };
        let sheet = self.sheet;
        let Some(frame) = self.frames.get_mut(index) else {
            return;
        };
        let [x, y, w, h] = frame.rect;
        match drag {
            Drag::Create(start) => {
                let (left, right) = (start[0].min(at[0]), start[0].max(at[0]));
                let (top, bottom) = (start[1].min(at[1]), start[1].max(at[1]));
                let left = left.floor() as u32;
                let top = top.floor() as u32;
                let right = (right.ceil() as u32).clamp(left + 1, sheet[0]);
                let bottom = (bottom.ceil() as u32).clamp(top + 1, sheet[1]);
                frame.rect = [left, top, right - left, bottom - top];
            }
            Drag::Move(grab) => {
                let left = (at[0] - grab[0]).round().max(0.0) as u32;
                let top = (at[1] - grab[1]).round().max(0.0) as u32;
                frame.rect = [left.min(sheet[0] - w), top.min(sheet[1] - h), w, h];
            }
            Drag::Resize => {
                let right = (at[0].round() as u32).clamp(x + 1, sheet[0]);
                let bottom = (at[1].round() as u32).clamp(y + 1, sheet[1]);
                frame.rect = [x, y, right - x, bottom - y];
            }
            Drag::Pivot => {
                let px = (at[0] - x as f32) / w as f32;
                let py = (y as f32 + h as f32 - at[1]) / h as f32;
                let round = |v: f32| ((v * 100.0).round() / 100.0).clamp(0.0, 1.0);
                frame.pivot = [round(px), round(py)];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The canvas at 4 screen points per sheet pixel, from the origin.
    const SCALE: f32 = 4.0;

    fn screen(frame: &SheetFrame) -> egui::Rect {
        let [x, y, w, h] = frame.rect.map(|v| v as f32 * SCALE);
        egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
    }

    fn pivot(frame: &SheetFrame) -> egui::Pos2 {
        let rect = screen(frame);
        egui::pos2(
            rect.left() + frame.pivot[0] * rect.width(),
            rect.bottom() - frame.pivot[1] * rect.height(),
        )
    }

    fn drag(draft: &mut Draft, from: [f32; 2], to: [f32; 2]) {
        let pos = egui::pos2(from[0] * SCALE, from[1] * SCALE);
        draft.begin_drag(pos, from, &screen, &pivot);
        draft.continue_drag(to, &screen);
        draft.drag = None;
    }

    #[test]
    fn drags_add_move_resize_and_set_the_pivot_and_a_preset_sets_every_frame() {
        let mut draft = Draft {
            sheet: [64, 32],
            frames: Vec::new(),
            selected: None,
            by_size: false,
            count: [4, 2],
            cell: [1, 1],
            offset: [0, 0],
            padding: [0, 0],
            min_size: 2,
            pivot: SheetFrame::CENTER,
            image: None,
            pixels: None,
            drag: None,
            error: None,
        };
        // On an empty part of the sheet a drag adds a frame, whole pixels
        // covering the drag.
        drag(&mut draft, [2.0, 3.0], [10.4, 12.6]);
        assert_eq!(draft.frames.len(), 1);
        assert_eq!(draft.frames[0].rect, [2, 3, 9, 10]);
        assert_eq!(draft.selected, Some(0));
        // Inside it, a drag moves it; at its corner, a drag resizes it.
        drag(&mut draft, [3.0, 4.0], [13.0, 6.0]);
        assert_eq!(draft.frames[0].rect, [12, 5, 9, 10]);
        drag(&mut draft, [21.0, 15.0], [30.0, 20.0]);
        assert_eq!(draft.frames[0].rect, [12, 5, 18, 15]);
        // At its dot, a drag moves the pivot: to the bottom middle.
        drag(&mut draft, [21.0, 12.5], [21.0, 20.0]);
        assert_eq!(draft.frames[0].pivot, [0.5, 0.0]);
        // A slice by cell size with offset and padding replaces the frames.
        (draft.by_size, draft.cell) = (true, [10, 10]);
        (draft.offset, draft.padding) = ([2, 2], [2, 2]);
        draft.slice_grid();
        assert_eq!(draft.frames.len(), 10);
        assert_eq!(draft.frames[6].rect, [14, 14, 10, 10]);
        // With nothing selected, a preset sets every frame's pivot.
        draft.set_pivot([0.0, 1.0]);
        assert!(draft.frames.iter().all(|frame| frame.pivot == [0.0, 1.0]));
        // Apply keeps clips inside the new frames.
        let sprite = SpriteRenderer {
            clips: vec![SpriteClip {
                name: "walk".into(),
                frames: vec![0, 12, 9],
                ..SpriteClip::default()
            }],
            ..SpriteRenderer::default()
        };
        let applied = draft.applied(&sprite).unwrap();
        assert_eq!(applied.sheet_size, [64, 32]);
        assert_eq!(applied.clips[0].frames, [0, 9]);
    }
}
