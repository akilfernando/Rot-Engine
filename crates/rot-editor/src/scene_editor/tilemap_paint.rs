//! The tile brush, the Tile Palette and the shared editor/MCP paint edit.
//!
//! A stroke collects cells while the primary button is held and commits once
//! on release as one Undo entry. Escape cancels the stroke, or the tool when
//! no stroke is in progress.

use super::{ComponentWorkspace, Projector};
use crate::{strings::Text, ui_kit, workspace::Action};
use eframe::egui;
use glam::{DMat4, DVec3};
use rot_assets::TextureFormat;
use rot_render::ViewportInteraction;
use rot_scene::{
    component_scene::{Component, ComponentInstance, ObjectNode},
    tilemap::Tilemap,
};
use std::collections::BTreeSet;

#[path = "tilemap_layers.rs"]
mod layers;

/// The most cells one MCP edit may name.
pub(in crate::scene_editor::component_workspace) const MAX_PAINT_CELLS: usize = 4096;
/// Rows an inspect page returns stay under this many cells.
const INSPECT_PAGE_CELLS: u32 = 4096;
const PALETTE_TILE: f32 = 32.0;
/// The most cells one Fill may change: every cell of the largest map.
pub(in crate::scene_editor::component_workspace) const FILL_LIMIT: usize =
    rot_scene::tilemap::MAX_CELLS;

/// How the brush or eraser covers cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::scene_editor::component_workspace) enum Shape {
    /// The cells dragged over.
    #[default]
    Brush,
    /// The rectangle between press and release.
    Box,
    /// The joined cells of the clicked cell's tile.
    Fill,
}

pub(in crate::scene_editor::component_workspace) struct Tool {
    owner: Option<String>,
    erase: bool,
    tile: u16,
    /// The rule tile Paint uses instead of `tile`, by name.
    rule: Option<String>,
    shape: Shape,
    stroke: Option<Stroke>,
    palette: Option<(String, usize, egui::TextureHandle)>,
    /// The layer the brushes paint, by position; kept within the list.
    layer: usize,
}

impl Default for Tool {
    fn default() -> Self {
        Self {
            owner: None,
            erase: false,
            tile: 1,
            rule: None,
            shape: Shape::Brush,
            stroke: None,
            palette: None,
            layer: 0,
        }
    }
}

struct Stroke {
    revision: u64,
    component: String,
    layer: usize,
    cells: BTreeSet<(u32, u32)>,
    /// Where a Box began.
    first: (u32, u32),
    last: (u32, u32),
}

impl Stroke {
    /// The Box between the first and last cells: lower corner, upper corner.
    fn corners(&self) -> ((u32, u32), (u32, u32)) {
        (
            (self.first.0.min(self.last.0), self.first.1.min(self.last.1)),
            (self.first.0.max(self.last.0), self.first.1.max(self.last.1)),
        )
    }
}

impl Tool {
    pub(in crate::scene_editor::component_workspace) fn exit(&mut self) {
        self.owner = None;
        self.stroke = None;
    }

    /// The picked layer of a map with these layers.
    fn layer(&self, tilemap: &Tilemap) -> usize {
        self.layer.min(tilemap.layers.len().saturating_sub(1))
    }

    /// A stroke is held: the brush owns the pointer until release.
    pub(in crate::scene_editor::component_workspace) fn stroking(&self) -> bool {
        self.stroke.is_some()
    }

    /// What one stroke paints: the tile, or 0 with the eraser, and the
    /// rule tile Paint is armed with.
    fn brush(&self) -> (u16, Option<String>) {
        if self.erase {
            (0, None)
        } else {
            (self.tile, self.rule.clone())
        }
    }

    fn mode(&self, owner: &str) -> Option<Action> {
        (self.owner.as_deref() == Some(owner)).then_some(if self.erase {
            Action::EraseTiles
        } else {
            Action::PaintTiles
        })
    }
}

/// The cell under a screen point, from the ray meeting the map's plane.
fn cell_at(
    projector: Projector,
    cursor: egui::Pos2,
    world: DMat4,
    tilemap: &Tilemap,
) -> Option<(u32, u32)> {
    let rect = projector.rect;
    let x = 2.0 * f64::from((cursor.x - rect.left()) / rect.width()) - 1.0;
    let y = 1.0 - 2.0 * f64::from((cursor.y - rect.top()) / rect.height());
    let local = world.inverse();
    let near = local.transform_point3(projector.inverse.project_point3(DVec3::new(x, y, 0.0)));
    let far = local.transform_point3(projector.inverse.project_point3(DVec3::new(x, y, 0.99)));
    let depth = far.z - near.z;
    if !near.is_finite() || !far.is_finite() || depth.abs() < 1e-12 {
        return None;
    }
    let hit = near + (far - near) * (-near.z / depth);
    let size = f64::from(tilemap.cell_size);
    let (column, row) = ((hit.x / size).floor(), (hit.y / size).floor());
    ((0.0..f64::from(tilemap.width)).contains(&column)
        && (0.0..f64::from(tilemap.height)).contains(&row))
    .then_some((column as u32, row as u32))
}

/// Cells on the line between two cells, so a quick drag leaves no gaps.
fn line(from: (u32, u32), to: (u32, u32)) -> impl Iterator<Item = (u32, u32)> {
    let (dx, dy) = (
        i64::from(to.0) - i64::from(from.0),
        i64::from(to.1) - i64::from(from.1),
    );
    let steps = dx.abs().max(dy.abs()).max(1);
    (0..=steps).map(move |step| {
        let along = |start: u32, delta: i64| {
            (i64::from(start) + (delta * step + delta.signum() * steps / 2) / steps) as u32
        };
        (along(from.0, dx), along(from.1, dy))
    })
}

fn outline(
    painter: &egui::Painter,
    projector: Projector,
    world: DMat4,
    size: f64,
    cell: (u32, u32),
    stroke: egui::Stroke,
    fill: Option<egui::Color32>,
) {
    outline_cells(painter, projector, world, size, (cell, cell), stroke, fill);
}

/// One quad over the cells from the lower corner to the upper one.
fn outline_cells(
    painter: &egui::Painter,
    projector: Projector,
    world: DMat4,
    size: f64,
    ((x, y), (right, top)): ((u32, u32), (u32, u32)),
    stroke: egui::Stroke,
    fill: Option<egui::Color32>,
) {
    let (across, up) = (f64::from(right - x + 1), f64::from(top - y + 1));
    let corners = [(0.0, 0.0), (across, 0.0), (across, up), (0.0, up)].map(|(u, v)| {
        let local = DVec3::new((f64::from(x) + u) * size, (f64::from(y) + v) * size, 0.0);
        projector
            .screen(world.transform_point3(local))
            .map(|(point, _)| point)
    });
    let [Some(a), Some(b), Some(c), Some(d)] = corners else {
        return;
    };
    match fill {
        Some(fill) => {
            painter.add(egui::Shape::convex_polygon(vec![a, b, c, d], fill, stroke));
        }
        None => {
            painter.add(egui::Shape::closed_line(vec![a, b, c, d], stroke));
        }
    }
}

impl ComponentWorkspace {
    /// The selected object's enabled Tilemap, when the brush may paint it.
    fn tile_target(&self, row: usize) -> Option<&ComponentInstance> {
        if !self.foliage_object_available(row) {
            return None;
        }
        self.session.scene().objects[row]
            .components
            .iter()
            .find(|part| part.enabled && matches!(part.kind, Component::Tilemap(_)))
    }

    pub(in crate::scene_editor::component_workspace) fn can_paint_tiles(&self) -> bool {
        !self.runtime.in_play_mode()
            && self.scene_view_active()
            && self.selection.len() == 1
            && self.current_animation_preview().is_none()
            && self
                .selected_index
                .is_some_and(|row| self.tile_target(row).is_some())
    }

    /// Paint Tiles and Erase Tiles: choose that brush, or put it away when it
    /// is already the active one.
    pub(in crate::scene_editor::component_workspace) fn toggle_tile_tool(&mut self, erase: bool) {
        let selected = self
            .selected_index
            .map(|row| &self.session.scene().objects[row].id);
        if selected == self.tile_tool.owner.as_ref() && self.tile_tool.erase == erase {
            self.tile_tool.exit();
        } else if self.can_paint_tiles() {
            self.tile_tool.owner = selected.cloned();
            self.tile_tool.erase = erase;
            self.tile_tool.stroke = None;
            self.transform_tool.cancel_surface();
            self.transform_tool.enabled = false;
            self.collider_tool.exit();
            self.foliage_tool.exit();
            #[cfg(target_os = "linux")]
            self.terrain_tool.exit();
        }
    }

    /// The Tile Palette under the selected Tilemap's fields: the two brushes
    /// and one button per sheet tile.
    pub(in crate::scene_editor::component_workspace) fn draw_tilemap_inspector(
        &mut self,
        ui: &mut egui::Ui,
        blocked: bool,
    ) {
        // The brushes paint the selection; a locked Inspector may show another
        // Tilemap, whose palette then stays disabled.
        let detached = self.inspector_detached();
        let Some(row) = self.inspected_index else {
            return;
        };
        let object = &self.session.scene().objects[row];
        let Some((component, tilemap)) =
            object.components.iter().find_map(|part| match &part.kind {
                Component::Tilemap(tilemap) => Some((part.id.clone(), tilemap)),
                _ => None,
            })
        else {
            return;
        };
        let active = self.tile_tool.mode(&object.id);
        let tiles = tilemap.tiles();
        let (columns, rows) = (tilemap.columns.max(1), tilemap.rows.max(1));
        let texture = tilemap.texture.clone();
        let available = !blocked && !detached && self.can_paint_tiles();
        self.tile_tool.tile = self.tile_tool.tile.clamp(1, tiles.min(65535) as u16);
        // Each rule tile's name and the sheet rectangle of its block.
        let rules: Vec<(String, egui::Rect)> = tilemap
            .rule_tiles
            .iter()
            .filter_map(|rule| {
                let (column, row) = tilemap.rule_block(rule.tile)?;
                let min = egui::pos2(column as f32 / columns as f32, row as f32 / rows as f32);
                let size = egui::vec2(
                    Tilemap::RULE_BLOCK as f32 / columns as f32,
                    Tilemap::RULE_BLOCK as f32 / rows as f32,
                );
                Some((rule.name.clone(), egui::Rect::from_min_size(min, size)))
            })
            .collect();
        if self
            .tile_tool
            .rule
            .as_ref()
            .is_some_and(|armed| rules.iter().all(|(name, _)| name != armed))
        {
            self.tile_tool.rule = None;
        }
        let (owner, component) = (object.id.clone(), component.clone());
        let tilemap = tilemap.clone();
        self.draw_tile_layers(ui, &owner, &component, &tilemap, available);
        let image = texture.and_then(|id| self.palette_image(ui.ctx(), &id));
        let mut command = None;
        ui.push_id("tile_palette", |ui| {
            ui_kit::section_title(ui, Text::TilemapPalette.plain());
            ui.add_enabled_ui(available, |ui| {
                ui.horizontal(|ui| {
                    for (action, hint) in [
                        (Action::PaintTiles, Text::TilemapPaintHint),
                        (Action::EraseTiles, Text::TilemapEraseHint),
                    ] {
                        let shortcut = self.workspace.shortcut_hint(action);
                        let response = ui
                            .add(
                                egui::Button::selectable(active == Some(action), action.label())
                                    .min_size(egui::vec2(0.0, 24.0)),
                            )
                            .on_hover_text(format!("{}\n{shortcut}", hint.plain()));
                        let response = if detached {
                            response.on_disabled_hover_text(Text::InspectorLockedTool.plain())
                        } else {
                            response
                        };
                        if response.clicked() {
                            command = Some(action);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    for (shape, label, hint) in [
                        (Shape::Brush, Text::TilemapBrush, Text::TilemapBrushHint),
                        (Shape::Box, Text::TilemapBox, Text::TilemapBoxHint),
                        (Shape::Fill, Text::TilemapFill, Text::TilemapFillHint),
                    ] {
                        let selected = self.tile_tool.shape == shape;
                        if ui
                            .add(
                                egui::Button::selectable(selected, label.plain())
                                    .min_size(egui::vec2(0.0, 24.0)),
                            )
                            .on_hover_text(hint.plain())
                            .clicked()
                        {
                            self.tile_tool.shape = shape;
                            self.tile_tool.stroke = None;
                            if active.is_none() {
                                command = Some(Action::PaintTiles);
                            }
                        }
                    }
                });
                // One button per rule tile, showing its block; it arms Paint.
                if !rules.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for (name, uv) in &rules {
                            let selected = self.tile_tool.rule.as_ref() == Some(name)
                                && active == Some(Action::PaintTiles);
                            let button = match image {
                                Some(texture) => egui::Button::image_and_text(
                                    egui::Image::new((texture, egui::Vec2::splat(PALETTE_TILE)))
                                        .uv(*uv),
                                    name.as_str(),
                                ),
                                None => egui::Button::new(name.as_str())
                                    .min_size(egui::vec2(0.0, PALETTE_TILE)),
                            };
                            let response = ui.add(button.selected(selected));
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(egui::Role::Button, true, selected, name)
                            });
                            if response
                                .on_hover_text(Text::TilemapRuleTileHint.plain())
                                .clicked()
                            {
                                self.tile_tool.rule = Some(name.clone());
                                if active != Some(Action::PaintTiles) {
                                    command = Some(Action::PaintTiles);
                                }
                            }
                        }
                    });
                }
                // Whole buttons only: the tile, its padding and the gap after it.
                let spacing = ui.spacing();
                let step = PALETTE_TILE + 2.0 * spacing.button_padding.x + spacing.item_spacing.x;
                let width = ui.available_width() - 16.0 + spacing.item_spacing.x;
                let per_row = ((width / step).floor() as u32).max(1);
                let lines = tiles.div_ceil(per_row) as usize;
                egui::ScrollArea::vertical()
                    .max_height(6.0 * (PALETTE_TILE + 6.0))
                    .auto_shrink([false, true])
                    .show_rows(ui, PALETTE_TILE + 6.0, lines, |ui, range| {
                        for line in range {
                            ui.horizontal(|ui| {
                                let first = line as u32 * per_row;
                                for tile in first + 1..=(first + per_row).min(tiles) {
                                    let name =
                                        Text::TilemapTile.plain().replace("{n}", &tile.to_string());
                                    let selected = self.tile_tool.tile == tile as u16
                                        && self.tile_tool.rule.is_none()
                                        && active == Some(Action::PaintTiles);
                                    let size = egui::Vec2::splat(PALETTE_TILE);
                                    let button = match image {
                                        Some(texture) => {
                                            let cell = tile - 1;
                                            let (u, v) = (
                                                (cell % columns) as f32 / columns as f32,
                                                (cell / columns) as f32 / rows as f32,
                                            );
                                            let uv = egui::Rect::from_min_size(
                                                egui::pos2(u, v),
                                                egui::vec2(1.0 / columns as f32, 1.0 / rows as f32),
                                            );
                                            egui::Button::image(
                                                egui::Image::new((texture, size)).uv(uv),
                                            )
                                        }
                                        None => egui::Button::new(tile.to_string()).min_size(size),
                                    };
                                    let response = ui.add(button.selected(selected));
                                    response.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::Role::Button,
                                            true,
                                            selected,
                                            &name,
                                        )
                                    });
                                    if response.on_hover_text(&name).clicked() {
                                        self.tile_tool.tile = tile as u16;
                                        self.tile_tool.rule = None;
                                        if active != Some(Action::PaintTiles) {
                                            command = Some(Action::PaintTiles);
                                        }
                                    }
                                }
                            });
                        }
                    });
            });
        });
        if let Some(action) = command {
            self.command(action);
        }
    }

    /// The sheet as an egui texture for the palette, from its first mip no
    /// wider than 1024 pixels. Compressed sheets show numbered tiles.
    fn palette_image(&mut self, ctx: &egui::Context, id: &str) -> Option<egui::TextureId> {
        let texture = self.textures.get(id)?;
        let key = std::sync::Arc::as_ptr(texture) as usize;
        if let Some((cached, pointer, handle)) = &self.tile_tool.palette {
            if cached == id && *pointer == key {
                return Some(handle.id());
            }
        }
        if !matches!(
            texture.format,
            TextureFormat::Rgba8Srgb | TextureFormat::Rgba8Unorm
        ) {
            return None;
        }
        let mip = texture
            .mips
            .iter()
            .find(|mip| mip.width <= 1024)
            .or(texture.mips.last())?;
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [mip.width as usize, mip.height as usize],
            &mip.bytes,
        );
        let handle = ctx.load_texture(
            format!("tile-palette-{id}"),
            image,
            egui::TextureOptions::NEAREST,
        );
        let texture_id = handle.id();
        self.tile_tool.palette = Some((id.to_owned(), key, handle));
        Some(texture_id)
    }

    /// Hover outline, stroke preview, and the stroke itself. Returns true
    /// while the brush owns clicks and drags in the view.
    pub(in crate::scene_editor::component_workspace) fn draw_tile_tool(
        &mut self,
        ui: &egui::Ui,
        viewport: &ViewportInteraction,
        blocked: bool,
    ) -> bool {
        let Some(owner) = self.tile_tool.owner.clone() else {
            return false;
        };
        let Some(row) = self
            .selected_index
            .filter(|&row| self.can_paint_tiles() && self.session.scene().objects[row].id == owner)
        else {
            self.tile_tool.exit();
            return false;
        };
        if ui.input(|input| input.key_pressed(egui::Key::Escape))
            && !ui.ctx().egui_wants_keyboard_input()
        {
            self.escape_tile_tool();
            return true;
        }
        let Some(component) = self.tile_target(row) else {
            return true;
        };
        let Component::Tilemap(tilemap) = &component.kind else {
            unreachable!()
        };
        let (tilemap, component) = (tilemap.clone(), component.id.clone());
        let tilemap = &tilemap;
        let Some(&world) = self.preview_world.get(row) else {
            return true;
        };
        let projector = Projector::new(viewport);
        let (cursor, pressed, held, alt) = ui.input(|input| {
            (
                input.pointer.hover_pos(),
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.modifiers.alt,
            )
        });
        let hovering = cursor.filter(|cursor| {
            viewport.rect.contains(*cursor) && viewport.response.contains_pointer()
        });
        let cell = hovering.and_then(|cursor| cell_at(projector, cursor, world, tilemap));
        let painter = ui.painter().with_clip_rect(viewport.rect);
        let accent = ui.visuals().selection.bg_fill;
        let size = f64::from(tilemap.cell_size);
        let layer = self.tile_tool.layer(tilemap);
        if let Some(cell) = cell.filter(|_| held && self.tile_tool.stroke.is_some()) {
            self.stroke_tile(&component, layer, cell);
        }
        if let Some(stroke) = &self.tile_tool.stroke {
            let fill = if self.tile_tool.erase {
                egui::Color32::from_rgba_unmultiplied(220, 60, 60, 60)
            } else {
                accent.gamma_multiply(0.35)
            };
            if self.tile_tool.shape == Shape::Box {
                outline_cells(
                    &painter,
                    projector,
                    world,
                    size,
                    stroke.corners(),
                    egui::Stroke::NONE,
                    Some(fill),
                );
            }
            for &cell in &stroke.cells {
                outline(
                    &painter,
                    projector,
                    world,
                    size,
                    cell,
                    egui::Stroke::NONE,
                    Some(fill),
                );
            }
        }
        if let Some(cell) = cell {
            outline(
                &painter,
                projector,
                world,
                size,
                cell,
                egui::Stroke::new(2.0, accent),
                None,
            );
        }
        if pressed && !alt && !blocked && self.tile_tool.stroke.is_none() {
            if let Some(cell) = cell {
                if self.tile_tool.shape == Shape::Fill {
                    self.fill_tiles(&owner, &component, layer, cell);
                } else {
                    self.stroke_tile(&component, layer, cell);
                }
            }
        } else if !held {
            self.finish_tile_stroke();
        }
        true
    }

    /// Add a cell to the stroke, starting one if none is held. Cells between
    /// this and the last one join it, so a quick drag leaves no gaps.
    /// A Box keeps only its corners.
    fn stroke_tile(&mut self, component: &str, layer: usize, cell: (u32, u32)) {
        let boxed = self.tile_tool.shape == Shape::Box;
        match &mut self.tile_tool.stroke {
            Some(stroke) => {
                if !boxed {
                    stroke.cells.extend(line(stroke.last, cell));
                }
                stroke.last = cell;
            }
            None => {
                self.tile_tool.stroke = Some(Stroke {
                    revision: self.session.revision(),
                    component: component.to_owned(),
                    layer,
                    cells: if boxed {
                        BTreeSet::new()
                    } else {
                        BTreeSet::from([cell])
                    },
                    first: cell,
                    last: cell,
                });
            }
        }
    }

    /// Fill: the brush's tile, or empty with the eraser, over the joined
    /// cells holding the clicked cell's tile, as one edit.
    fn fill_tiles(&mut self, owner: &str, component: &str, layer: usize, cell: (u32, u32)) {
        let (tile, rule) = self.tile_tool.brush();
        let revision = self.session.revision();
        self.error = self
            .flood_tiles(
                owner,
                component,
                layer,
                cell,
                tile,
                rule.as_deref(),
                revision,
            )
            .err()
            .map(|(_, message)| message);
    }

    /// The region `Tilemap::region` finds from `cell` on `layer`, set to
    /// `tile` (or the rule tile `rule`) as one Undo entry, bounded by
    /// `FILL_LIMIT`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::scene_editor::component_workspace) fn flood_tiles(
        &mut self,
        owner: &str,
        component: &str,
        layer: usize,
        (x, y): (u32, u32),
        tile: u16,
        rule: Option<&str>,
        revision: u64,
    ) -> Result<(bool, usize), (&'static str, String)> {
        let region = self
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == owner)
            .and_then(|object| object.components.iter().find(|part| part.id == component))
            .and_then(|part| match &part.kind {
                Component::Tilemap(tilemap) => Some(tilemap.region(layer, x, y, FILL_LIMIT)),
                _ => None,
            })
            .ok_or_else(|| {
                (
                    "component_not_found",
                    Text::TilemapMissing.plain().to_owned(),
                )
            })?
            .map_err(|message| ("invalid_arguments", message))?;
        let edits = region.into_iter().map(|(x, y)| (x, y, tile)).collect();
        self.paint_tiles(owner, component, layer, edits, rule, revision)
    }

    /// The Tilemap `component` on the object `owner`, if there is one.
    fn tilemap_named(&self, owner: &str, component: &str) -> Option<&Tilemap> {
        self.session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == owner)?
            .components
            .iter()
            .find(|part| part.id == component)
            .and_then(|part| match &part.kind {
                Component::Tilemap(tilemap) => Some(tilemap),
                _ => None,
            })
    }

    /// Escape drops the stroke without an edit, or puts the brush away.
    fn escape_tile_tool(&mut self) {
        if self.tile_tool.stroke.take().is_none() {
            self.tile_tool.exit();
        }
    }

    /// The button is up: write the stroke as one edit.
    fn finish_tile_stroke(&mut self) {
        let (Some(stroke), Some(owner)) =
            (self.tile_tool.stroke.take(), self.tile_tool.owner.clone())
        else {
            return;
        };
        let (tile, rule) = self.tile_tool.brush();
        let edits = if self.tile_tool.shape == Shape::Box {
            let ((x0, y0), (x1, y1)) = stroke.corners();
            (y0..=y1)
                .flat_map(|y| (x0..=x1).map(move |x| (x, y, tile)))
                .collect()
        } else {
            stroke
                .cells
                .into_iter()
                .map(|(x, y)| (x, y, tile))
                .collect()
        };
        self.error = self
            .paint_tiles(
                &owner,
                &stroke.component,
                stroke.layer,
                edits,
                rule.as_deref(),
                stroke.revision,
            )
            .err()
            .map(|(_, message)| message);
    }

    /// Set cells on one layer of a Tilemap as one Undo entry, with the rule
    /// tile `rule` for every non-zero tile when given; neighbouring
    /// rule-tile cells pick again in the same entry. A hidden layer is
    /// refused. Returns whether anything changed and how many cells of the
    /// layer are painted after.
    pub(in crate::scene_editor::component_workspace) fn paint_tiles(
        &mut self,
        owner: &str,
        component: &str,
        layer: usize,
        edits: Vec<(u32, u32, u16)>,
        rule: Option<&str>,
        revision: u64,
    ) -> Result<(bool, usize), (&'static str, String)> {
        if self.session.revision() != revision {
            return Err(("stale_revision", Text::TilemapSceneChanged.plain().into()));
        }
        if self.runtime.in_play_mode() {
            return Err(("play_active", Text::TilemapStopPlay.plain().into()));
        }
        if self.authored_edit_pending() || self.ai_transition_pending() {
            return Err(("drafts_pending", Text::TilemapWait.plain().into()));
        }
        let scene = self.session.scene();
        let missing = || ("object_not_found", Text::TilemapMissing.plain().to_owned());
        let row = scene
            .objects
            .iter()
            .position(|object| object.id == owner)
            .ok_or_else(missing)?;
        let mut object = scene.objects[row].clone();
        let Some(Component::Tilemap(tilemap)) = object
            .components
            .iter_mut()
            .find(|part| part.id == component)
            .map(|part| &mut part.kind)
        else {
            return Err(("component_not_found", Text::TilemapMissing.plain().into()));
        };
        let Some(target) = tilemap.layers.get(layer) else {
            return Err(("invalid_arguments", Text::TilemapMissing.plain().into()));
        };
        if !target.visible {
            let message = Text::TilemapLayerHidden
                .plain()
                .replace("{name}", &target.name);
            return Err(("layer_hidden", message));
        }
        let erase = edits.iter().all(|&(_, _, tile)| tile == 0);
        let cells = tilemap
            .painted_with_rules(layer, edits, rule)
            .map_err(|message| ("invalid_arguments", message))?;
        let before = &tilemap.layers[layer].cells;
        if cells.as_slice() == before.as_slice()
            || cells.as_slice().iter().all(|&cell| cell == 0) && before.is_empty()
        {
            let count = cells.as_slice().iter().filter(|&&cell| cell != 0).count();
            return Ok((false, count));
        }
        let count = cells.as_slice().iter().filter(|&&cell| cell != 0).count();
        tilemap.layers[layer].cells = if count == 0 {
            Default::default()
        } else {
            cells
        };
        let label = if erase {
            Text::TilemapErase
        } else {
            Text::TilemapPaint
        };
        self.session
            .put_object(revision, object)
            .map_err(|error| ("invalid_arguments", error.to_string()))?;
        self.session.label_edit(revision, label.plain());
        self.refresh();
        Ok((true, count))
    }

    /// The `paint_tiles` edit: `cells` as `[x, y, tile]` triples (at most
    /// 4096) and/or `fill` as `[x0, y0, x1, y1, tile]`, or `flood` alone as
    /// `[x, y, tile]`: the editor's Fill from that cell. With `rule_tile`,
    /// any non-zero tile paints that rule tile; an unknown name is refused.
    pub(in crate::scene_editor::component_workspace) fn paint_tiles_from_mcp(
        &mut self,
        edit: &serde_json::Value,
        revision: u64,
    ) -> Result<serde_json::Value, (&'static str, String)> {
        let invalid = |field: &str| {
            (
                "invalid_arguments",
                format!("{} ({field})", Text::TilemapInvalidPaint.plain()),
            )
        };
        let fields = edit.as_object().ok_or_else(|| invalid("edit"))?;
        if fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "operation"
                    | "object_id"
                    | "component_id"
                    | "cells"
                    | "fill"
                    | "flood"
                    | "rule_tile"
                    | "layer"
            )
        }) || ["cells", "fill", "flood"]
            .iter()
            .all(|key| !fields.contains_key(*key))
            || fields.contains_key("flood")
                && (fields.contains_key("cells") || fields.contains_key("fill"))
        {
            return Err(invalid("edit"));
        }
        let rule = match fields.get("rule_tile") {
            None => None,
            Some(name) => Some(name.as_str().ok_or_else(|| invalid("rule_tile"))?),
        };
        let id = |key: &'static str| {
            edit[key]
                .as_str()
                .filter(|id| rot_scene::validate_id(id).is_ok())
                .ok_or_else(|| invalid(key))
        };
        let (owner, component) = (id("object_id")?, id("component_id")?);
        let layer_name = match fields.get("layer") {
            None => None,
            Some(name) => Some(name.as_str().ok_or_else(|| invalid("layer"))?),
        };
        // A missing map is reported by the paint itself.
        let layer = match self.tilemap_named(owner, component) {
            Some(tilemap) => tilemap
                .layer_index(layer_name)
                .map_err(|message| ("invalid_arguments", message))?,
            None => 0,
        };
        let number = |value: &serde_json::Value, field| {
            value
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| invalid(field))
        };
        let tile = |value: &serde_json::Value, field| {
            number(value, field).and_then(|tile| u16::try_from(tile).map_err(|_| invalid(field)))
        };
        if let Some(flood) = fields.get("flood") {
            let [x, y, value] = flood
                .as_array()
                .and_then(|flood| <&[_; 3]>::try_from(flood.as_slice()).ok())
                .ok_or_else(|| invalid("flood"))?;
            let cell = (number(x, "flood")?, number(y, "flood")?);
            let value = tile(value, "flood")?;
            let (changed, count) =
                self.flood_tiles(owner, component, layer, cell, value, rule, revision)?;
            return Ok(serde_json::json!({
                "object_id":owner, "component_id":component, "changed":changed,
                "painted_count":count, "dirty":self.session.is_dirty(),
            }));
        }
        let mut edits = Vec::new();
        if let Some(cells) = fields.get("cells") {
            let cells = cells
                .as_array()
                .filter(|cells| cells.len() <= MAX_PAINT_CELLS)
                .ok_or_else(|| invalid("cells"))?;
            for cell in cells {
                let [x, y, value] = cell
                    .as_array()
                    .and_then(|cell| <&[_; 3]>::try_from(cell.as_slice()).ok())
                    .ok_or_else(|| invalid("cells"))?;
                edits.push((
                    number(x, "cells")?,
                    number(y, "cells")?,
                    tile(value, "cells")?,
                ));
            }
        }
        if let Some(fill) = fields.get("fill") {
            let [x0, y0, x1, y1, value] = fill
                .as_array()
                .and_then(|fill| <&[_; 5]>::try_from(fill.as_slice()).ok())
                .ok_or_else(|| invalid("fill"))?;
            let (x0, y0, x1, y1) = (
                number(x0, "fill")?,
                number(y0, "fill")?,
                number(x1, "fill")?,
                number(y1, "fill")?,
            );
            let value = tile(value, "fill")?;
            if x0 > x1 || y0 > y1 || x1 >= Tilemap::MAX_SIDE || y1 >= Tilemap::MAX_SIDE {
                return Err(invalid("fill"));
            }
            edits.extend((y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y, value))));
        }
        let (changed, count) = self.paint_tiles(owner, component, layer, edits, rule, revision)?;
        Ok(serde_json::json!({
            "object_id":owner, "component_id":component, "changed":changed,
            "painted_count":count, "dirty":self.session.is_dirty(),
        }))
    }
}

/// The grid size and rows as number arrays, bottom row first, paged so one
/// reply stays under 4096 cells. One layer gives `rows`; with more, each
/// entry of `component.layers` carries its own `rows` in place of `cells`.
pub(in crate::scene_editor::component_workspace) fn inspect(
    object: &ObjectNode,
    component: &ComponentInstance,
    tilemap: &Tilemap,
    offset: usize,
) -> Option<serde_json::Value> {
    let height = tilemap.height as usize;
    if offset > height {
        return None;
    }
    let layers = tilemap.layers.len() as u32;
    let per_page = (INSPECT_PAGE_CELLS / (tilemap.width.max(1) * layers)).max(1) as usize;
    let end = (offset + per_page).min(height);
    let rows = |layer: usize| -> Vec<Vec<u16>> {
        (offset..end)
            .map(|y| {
                (0..tilemap.width)
                    .map(|x| tilemap.cell(layer, x, y as u32))
                    .collect()
            })
            .collect()
    };
    let mut detail = serde_json::to_value(component).ok()?;
    if let Some(fields) = detail.as_object_mut() {
        fields.remove("cells");
    }
    if let Some(entries) = detail.get_mut("layers").and_then(|l| l.as_array_mut()) {
        for (index, entry) in entries.iter_mut().enumerate() {
            if let Some(entry) = entry.as_object_mut() {
                entry.remove("cells");
                entry.insert("rows".into(), serde_json::json!(rows(index)));
            }
        }
    } else {
        detail["rows"] = serde_json::json!(rows(0));
    }
    Some(serde_json::json!({
        "object_id":object.id,
        "parent_id":object.parent,
        "component":detail,
        "width":tilemap.width,
        "height":tilemap.height,
        "tiles":tilemap.tiles(),
        "first_row":offset,
        "next_placements_offset":(end < height).then(|| end.to_string()),
    }))
}

#[cfg(test)]
#[path = "tilemap_paint_tests.rs"]
mod tests;
