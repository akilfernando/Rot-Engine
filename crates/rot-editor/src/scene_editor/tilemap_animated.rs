//! The Tilemap's Animated Tiles list in the Inspector, under the Tile
//! Palette: add the palette's tile as an animated tile, pick one, add the
//! palette's tile as its next frame or remove its last, and set its speed.
//! Each change is one Undo step.
use super::{ComponentWorkspace, Tool, PALETTE_TILE};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    component_scene::Component,
    tilemap::{AnimatedTile, Tilemap},
};

/// One change to the animated tile list.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene_editor::component_workspace) enum AnimatedEdit {
    /// Animate this tile, showing itself until frames are added.
    Add(u16),
    Remove(usize),
    /// Add this tile as the last frame.
    AddFrame(usize, u16),
    RemoveLastFrame(usize),
    Fps(usize, f32),
}

impl AnimatedEdit {
    fn label(&self) -> Text {
        match self {
            Self::Add(_) => Text::TilemapAnimatedAdd,
            Self::Remove(_) => Text::TilemapAnimatedRemove,
            Self::AddFrame(..) => Text::TilemapAnimatedAddFrame,
            Self::RemoveLastFrame(_) => Text::TilemapAnimatedRemoveFrame,
            Self::Fps(..) => Text::TilemapAnimatedFps,
        }
    }

    /// Apply to a map, returning the animated tile to pick after, or why
    /// not.
    fn apply(self, map: &mut Tilemap) -> Result<usize, String> {
        // Changed on a copy, so a refused edit leaves the map as it was.
        let mut edited = map.clone();
        let tilemap = &mut edited;
        let count = tilemap.animated_tiles.len();
        let missing = || Text::TilemapMissing.plain().to_owned();
        let picked = match self {
            Self::Add(tile) => {
                if count >= Tilemap::MAX_ANIMATED_TILES || tilemap.animated_tile_of(tile).is_some()
                {
                    return Err(Text::TilemapAnimatedTaken.plain().into());
                }
                tilemap.animated_tiles.push(AnimatedTile {
                    tile,
                    frames: vec![tile],
                    fps: AnimatedTile::DEFAULT_FPS,
                });
                count
            }
            Self::Remove(index) => {
                (index < count).then_some(()).ok_or_else(missing)?;
                tilemap.animated_tiles.remove(index);
                index.min(count.saturating_sub(2))
            }
            Self::AddFrame(index, tile) => {
                let item = tilemap.animated_tiles.get_mut(index).ok_or_else(missing)?;
                if item.frames.len() >= Tilemap::MAX_TILE_FRAMES {
                    return Err(Text::TilemapAnimatedFramesFull.plain().into());
                }
                item.frames.push(tile);
                index
            }
            Self::RemoveLastFrame(index) => {
                let item = tilemap.animated_tiles.get_mut(index).ok_or_else(missing)?;
                if item.frames.len() <= 1 {
                    return Err(Text::TilemapAnimatedLastFrame.plain().into());
                }
                item.frames.pop();
                index
            }
            Self::Fps(index, fps) => {
                let item = tilemap.animated_tiles.get_mut(index).ok_or_else(missing)?;
                item.fps = fps.clamp(*Tilemap::TILE_FPS.start(), *Tilemap::TILE_FPS.end());
                index
            }
        };
        tilemap
            .validate("tilemap")
            .map_err(|_| Text::TilemapAnimatedTaken.plain().to_owned())?;
        *map = edited;
        Ok(picked)
    }
}

impl Tool {
    /// The picked animated tile of a map with these animated tiles.
    fn animated(&self, tilemap: &Tilemap) -> usize {
        self.animated
            .min(tilemap.animated_tiles.len().saturating_sub(1))
    }

    /// The tile the palette has picked: what Add Animated Tile and Add
    /// Frame take.
    fn palette_tile(&self) -> u16 {
        self.tile
    }
}

/// A sheet tile's rectangle in the palette image.
pub(super) fn tile_uv(tilemap: &Tilemap, tile: u16) -> egui::Rect {
    let (columns, rows) = (tilemap.columns.max(1), tilemap.rows.max(1));
    let cell = u32::from(tile.max(1)) - 1;
    let (u, v) = (
        (cell % columns) as f32 / columns as f32,
        (cell / columns) as f32 / rows as f32,
    );
    egui::Rect::from_min_size(
        egui::pos2(u, v),
        egui::vec2(1.0 / columns as f32, 1.0 / rows as f32),
    )
}

/// The palette button's name: "Tile 5", or "Tile 5, animated".
pub(super) fn palette_name(tilemap: &Tilemap, tile: u16) -> String {
    let text = if tilemap.animated_tile_of(tile).is_some() {
        Text::TilemapTileAnimated
    } else {
        Text::TilemapTile
    };
    text.plain().replace("{n}", &tile.to_string())
}

/// Mark an animated tile's palette button: a small filled corner.
pub(super) fn paint_animated_mark(ui: &egui::Ui, rect: egui::Rect) {
    let color = ui.visuals().selection.stroke.color;
    let corner = rect.right_top();
    let size = 9.0;
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            corner,
            corner + egui::vec2(0.0, size),
            corner - egui::vec2(size, 0.0),
        ],
        color,
        egui::Stroke::NONE,
    ));
}

impl ComponentWorkspace {
    /// Change a Tilemap's animated tiles as one Undo entry.
    pub(in crate::scene_editor::component_workspace) fn edit_animated_tiles(
        &mut self,
        owner: &str,
        component: &str,
        edit: AnimatedEdit,
        revision: u64,
    ) -> Result<(), String> {
        if self.session.revision() != revision {
            return Err(Text::TilemapSceneChanged.plain().into());
        }
        if self.runtime.in_play_mode() {
            return Err(Text::TilemapStopPlay.plain().into());
        }
        if self.authored_edit_pending() || self.ai_transition_pending() {
            return Err(Text::TilemapWait.plain().into());
        }
        let scene = self.session.scene();
        let Some(row) = scene.objects.iter().position(|object| object.id == owner) else {
            return Err(Text::TilemapMissing.plain().into());
        };
        let mut object = scene.objects[row].clone();
        let Some(Component::Tilemap(tilemap)) = object
            .components
            .iter_mut()
            .find(|part| part.id == component)
            .map(|part| &mut part.kind)
        else {
            return Err(Text::TilemapMissing.plain().into());
        };
        let before = tilemap.clone();
        let label = edit.label();
        let picked = edit.apply(tilemap)?;
        if *tilemap != before {
            self.session
                .put_object(revision, object)
                .map_err(|error| error.to_string())?;
            self.session.label_edit(revision, label.plain());
            self.refresh();
        }
        self.tile_tool.animated = picked;
        Ok(())
    }

    /// The Animated Tiles list for the inspected Tilemap, under the Tile
    /// Palette, with the sheet image when there is one.
    pub(in crate::scene_editor::component_workspace) fn draw_animated_tiles(
        &mut self,
        ui: &mut egui::Ui,
        (owner, component): (&str, &str),
        tilemap: &Tilemap,
        image: Option<egui::TextureId>,
        available: bool,
    ) {
        let picked = self.tile_tool.animated(tilemap);
        let palette = self.tile_tool.palette_tile();
        let revision = self.session.revision();
        let mut edit = None;
        let mut pick = None;
        let thumbnail = |tile: u16| {
            image.map(|texture| {
                egui::Image::new((texture, egui::Vec2::splat(PALETTE_TILE)))
                    .uv(tile_uv(tilemap, tile))
            })
        };
        ui.push_id("animated_tiles", |ui| {
            ui_kit::section_title(ui, Text::TilemapAnimatedTiles.plain());
            ui.add_enabled_ui(available, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (index, item) in tilemap.animated_tiles.iter().enumerate() {
                        let label = Text::TilemapTile
                            .plain()
                            .replace("{n}", &item.tile.to_string());
                        let name = Text::TilemapAnimatedPick
                            .plain()
                            .replace("{n}", &item.tile.to_string());
                        let button = match thumbnail(item.tile) {
                            Some(image) => egui::Button::image_and_text(image, label),
                            None => egui::Button::new(label),
                        };
                        let selected = index == picked;
                        let response = ui.add(button.selected(selected));
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::Button, true, selected, &name)
                        });
                        crate::editor_theme::paint_focus_ring(ui, &response);
                        if response
                            .on_hover_text(Text::TilemapAnimatedPickHint.plain())
                            .clicked()
                        {
                            pick = Some(index);
                        }
                    }
                });
                if let Some(item) = tilemap.animated_tiles.get(picked) {
                    ui_kit::property_row_with_label(
                        ui,
                        Text::TilemapAnimatedFrames.plain(),
                        |ui, _| {
                            ui.horizontal_wrapped(|ui| {
                                for (position, &frame) in item.frames.iter().enumerate() {
                                    let tip = Text::TilemapAnimatedFrame
                                        .plain()
                                        .replace("{k}", &(position + 1).to_string())
                                        .replace("{n}", &frame.to_string());
                                    match thumbnail(frame) {
                                        Some(image) => ui.add(image),
                                        None => ui.label(frame.to_string()),
                                    }
                                    .on_hover_text(tip);
                                }
                            });
                        },
                    );
                    ui_kit::property_row_with_label(
                        ui,
                        Text::TilemapAnimatedFps.plain(),
                        |ui, id| {
                            // A drag changes the speed once, on release.
                            let drag_id = ui.make_persistent_id(("animated_fps", picked));
                            let mut fps = ui
                                .data(|data| data.get_temp::<f32>(drag_id))
                                .unwrap_or(item.fps);
                            let range = *Tilemap::TILE_FPS.start()..=*Tilemap::TILE_FPS.end();
                            let response = ui
                                .add(egui::DragValue::new(&mut fps).speed(0.1).range(range))
                                .labelled_by(id)
                                .on_hover_text(Text::TilemapAnimatedFpsHint.plain());
                            if response.dragged() {
                                ui.data_mut(|data| data.insert_temp(drag_id, fps));
                            } else {
                                ui.data_mut(|data| data.remove::<f32>(drag_id));
                                if fps != item.fps {
                                    edit = Some(AnimatedEdit::Fps(picked, fps));
                                }
                            }
                        },
                    );
                }
                let button = |ui: &mut egui::Ui, enabled, text: Text, hint: Text, off: Text| {
                    let response = ui
                        .add_enabled(enabled, egui::Button::new(text.plain()))
                        .on_hover_text(hint.plain())
                        .on_disabled_hover_text(off.plain());
                    crate::editor_theme::paint_focus_ring(ui, &response);
                    response.clicked()
                };
                let item = tilemap.animated_tiles.get(picked);
                ui.horizontal_wrapped(|ui| {
                    if let Some(item) = item {
                        if button(
                            ui,
                            item.frames.len() < Tilemap::MAX_TILE_FRAMES,
                            Text::TilemapAnimatedAddFrame,
                            Text::TilemapAnimatedAddFrameHint,
                            Text::TilemapAnimatedFramesFull,
                        ) {
                            edit = Some(AnimatedEdit::AddFrame(picked, palette));
                        }
                        if button(
                            ui,
                            item.frames.len() > 1,
                            Text::TilemapAnimatedRemoveFrame,
                            Text::TilemapAnimatedRemoveFrameHint,
                            Text::TilemapAnimatedLastFrame,
                        ) {
                            edit = Some(AnimatedEdit::RemoveLastFrame(picked));
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let free = tilemap.animated_tiles.len() < Tilemap::MAX_ANIMATED_TILES
                        && tilemap.animated_tile_of(palette).is_none();
                    if button(
                        ui,
                        free,
                        Text::TilemapAnimatedAdd,
                        Text::TilemapAnimatedAddHint,
                        Text::TilemapAnimatedTaken,
                    ) {
                        edit = Some(AnimatedEdit::Add(palette));
                    }
                    if item.is_some()
                        && button(
                            ui,
                            true,
                            Text::TilemapAnimatedRemove,
                            Text::TilemapAnimatedRemoveHint,
                            Text::TilemapAnimatedRemoveHint,
                        )
                    {
                        edit = Some(AnimatedEdit::Remove(picked));
                    }
                });
            });
        });
        if let Some(index) = pick {
            self.tile_tool.animated = index;
        }
        if let Some(edit) = edit {
            if let Err(message) = self.edit_animated_tiles(owner, component, edit, revision) {
                self.error = Some(message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animated_edits_add_frames_set_speed_and_refuse_by_name() {
        let mut tilemap = Tilemap {
            columns: 4,
            rows: 2,
            ..Tilemap::default()
        };
        assert_eq!(AnimatedEdit::Add(3).apply(&mut tilemap), Ok(0));
        assert_eq!(tilemap.animated_tiles[0].frames, [3]);
        let twice = AnimatedEdit::Add(3).apply(&mut tilemap);
        assert_eq!(twice, Err(Text::TilemapAnimatedTaken.plain().into()));
        assert_eq!(AnimatedEdit::AddFrame(0, 4).apply(&mut tilemap), Ok(0));
        assert_eq!(tilemap.animated_tiles[0].frames, [3, 4]);
        assert_eq!(AnimatedEdit::Fps(0, 1000.0).apply(&mut tilemap), Ok(0));
        assert_eq!(tilemap.animated_tiles[0].fps, 240.0);
        assert_eq!(AnimatedEdit::RemoveLastFrame(0).apply(&mut tilemap), Ok(0));
        let last = AnimatedEdit::RemoveLastFrame(0).apply(&mut tilemap);
        assert_eq!(last, Err(Text::TilemapAnimatedLastFrame.plain().into()));
        assert_eq!(AnimatedEdit::Add(5).apply(&mut tilemap), Ok(1));
        assert_eq!(AnimatedEdit::Remove(1).apply(&mut tilemap), Ok(0));
        // A tile past the sheet is refused on apply.
        let past = AnimatedEdit::AddFrame(0, 9).apply(&mut tilemap);
        assert!(past.is_err());
        tilemap.validate("tiles").unwrap();
        assert_eq!(palette_name(&tilemap, 3), "Tile 3, animated");
        assert_eq!(palette_name(&tilemap, 4), "Tile 4");
    }
}
