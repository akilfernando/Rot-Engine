//! Inspector fields for the Tilemap component, and Object > 2D > Tilemap.
use super::component_field;
use super::component_game_ui::texture_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::AssetStore;
use rot_scene::tilemap::Tilemap;
use std::ops::RangeInclusive;

fn number<N: component_field::FieldNumber>(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut N,
    speed: f64,
    range: RangeInclusive<N>,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number(ui, value, label, speed, range)
            .labelled_by(id)
            .on_hover_text(label.plain());
    });
}

/// The One Way Tiles list as text: tile numbers separated by commas. A
/// list that does not parse, or names a tile the sheet lacks, is not kept.
fn one_way_tiles_field(ui: &mut egui::Ui, value: &mut Tilemap) {
    let shown = value
        .one_way_tiles
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    ui_kit::property_row_with_label(ui, Text::TilemapOneWayTiles.plain(), |ui, label| {
        let id = ui.scope_id().with("one_way_tiles");
        let mut text = ui
            .data(|data| data.get_temp::<String>(id))
            .unwrap_or_else(|| shown.clone());
        let response = ui
            .add(egui::TextEdit::singleline(&mut text).desired_width(ui.available_width()))
            .labelled_by(label)
            .on_hover_text(Text::TilemapOneWayTilesHint.plain());
        if response.changed() {
            if let Some(tiles) = parse_tiles(&text, value) {
                if tiles != value.one_way_tiles {
                    value.one_way_tiles = tiles;
                    component_field::note(ui, Text::TilemapOneWayTiles);
                }
            }
        }
        if response.has_focus() {
            ui.data_mut(|data| data.insert_temp(id, text));
        } else {
            ui.data_mut(|data| data.remove::<String>(id));
        }
    });
}

fn parse_tiles(text: &str, value: &Tilemap) -> Option<Vec<u16>> {
    let tiles = text
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<u16>().ok())
        .collect::<Option<Vec<_>>>()?;
    let candidate = Tilemap {
        one_way_tiles: tiles,
        ..value.clone()
    };
    candidate.validate("tilemap").ok()?;
    Some(candidate.one_way_tiles)
}

/// Rule Tiles: each one's Name, Top-Left Tile and Remove, then Add Rule
/// Tile, which takes the first free 4 by 4 block of the sheet. An edit
/// that leaves two blocks overlapping is refused when it is applied.
fn rule_tiles_field(ui: &mut egui::Ui, value: &mut Tilemap) {
    ui.push_id("rule_tiles", |ui| {
        ui_kit::section_title(ui, Text::TilemapRuleTiles.plain());
        let tiles = value.tiles();
        let mut remove = None;
        for (index, rule) in value.rule_tiles.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui_kit::property_row_with_label(ui, Text::TilemapRuleTileName.plain(), |ui, id| {
                    let mut name = rule.name.clone();
                    let width = ui.available_width();
                    component_field::text(ui, &mut name, |edit| edit.desired_width(width))
                        .labelled_by(id)
                        .on_hover_text(Text::TilemapRuleTileNameHint.plain());
                    let mut name = name.trim().to_owned();
                    while name.len() > *Tilemap::RULE_TILE_NAME.end() {
                        name.pop();
                    }
                    if !name.is_empty() && name != rule.name {
                        rule.name = name;
                        component_field::note(ui, Text::TilemapRuleTiles);
                    }
                });
                ui_kit::property_row_with_label(ui, Text::TilemapRuleTileTop.plain(), |ui, id| {
                    let mut tile = u32::from(rule.tile);
                    let range = 1..=tiles.min(u32::from(u16::MAX));
                    component_field::number(ui, &mut tile, Text::TilemapRuleTileTop, 0.05, range)
                        .labelled_by(id)
                        .on_hover_text(Text::TilemapRuleTileTopHint.plain());
                    let tile = tile.min(u32::from(u16::MAX)) as u16;
                    if tile != rule.tile {
                        rule.tile = tile;
                        component_field::note(ui, Text::TilemapRuleTiles);
                    }
                });
                let response = ui
                    .button(Text::TilemapRuleTileRemove.plain())
                    .on_hover_text(Text::TilemapRuleTileRemove.plain());
                crate::editor_theme::paint_focus_ring(ui, &response);
                if response.clicked() {
                    remove = Some(index);
                }
            });
        }
        if let Some(index) = remove {
            value.rule_tiles.remove(index);
            component_field::note(ui, Text::TilemapRuleTiles);
        }
        let free = (value.rule_tiles.len() < Tilemap::MAX_RULE_TILES)
            .then(|| value.free_rule_block())
            .flatten();
        let response = ui
            .add_enabled(
                free.is_some(),
                egui::Button::new(Text::TilemapRuleTileAdd.plain()),
            )
            .on_hover_text(Text::TilemapRuleTileAddHint.plain())
            .on_disabled_hover_text(Text::TilemapRuleTileFull.plain());
        crate::editor_theme::paint_focus_ring(ui, &response);
        if let Some(tile) = free.filter(|_| response.clicked()) {
            let name = (1..)
                .map(|n| {
                    Text::TilemapRuleTileDefault
                        .plain()
                        .replace("{n}", &n.to_string())
                })
                .find(|name| value.rule_tiles.iter().all(|rule| rule.name != *name))
                .unwrap_or_default();
            value
                .rule_tiles
                .push(rot_scene::tilemap::RuleTile { name, tile });
            component_field::note(ui, Text::TilemapRuleTiles);
        }
    });
}

/// Texture, sheet grid, cell size, map size, One Way Tiles, Rule Tiles,
/// Sorting Order, Color and Lit. Animated Tiles are under the Tile Palette. A new map size keeps each painted cell where it
/// was, on every layer.
pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    value: &mut Tilemap,
    assets: Option<&AssetStore>,
    layers: &rot_scene::sorting_layers::SortingLayers,
) {
    texture_field(ui, &mut value.texture, assets, false);
    let sheet_size = (value.columns, value.rows);
    let sheet = 1..=Tilemap::MAX_SHEET;
    number(
        ui,
        Text::SpriteColumns,
        &mut value.columns,
        0.05,
        sheet.clone(),
    );
    number(ui, Text::SpriteRows, &mut value.rows, 0.05, sheet);
    let size = Tilemap::CELL_SIZE;
    number(ui, Text::TilemapCellSize, &mut value.cell_size, 0.01, size);
    let (width, height) = (value.width, value.height);
    let side = 1..=Tilemap::MAX_SIDE;
    number(ui, Text::UiWidth, &mut value.width, 0.05, side.clone());
    number(ui, Text::UiHeight, &mut value.height, 0.05, side);
    if (value.width, value.height) != (width, height) {
        let (new_width, new_height) = (value.width, value.height);
        (value.width, value.height) = (width, height);
        value.resize(new_width, new_height);
    }
    // Tiles past a smaller sheet would no longer exist; clear them.
    let tiles = value.tiles();
    for layer in &mut value.layers {
        if layer
            .cells
            .as_slice()
            .iter()
            .any(|&cell| u32::from(cell) > tiles)
        {
            let cleared = layer
                .cells
                .as_slice()
                .iter()
                .map(|&cell| if u32::from(cell) > tiles { 0 } else { cell })
                .collect();
            layer.cells = rot_scene::tilemap::TileCells::new(cleared);
        }
    }
    // Rule tiles whose block left the sheet go the same way, as do
    // animated tiles and frames past it.
    if sheet_size != (value.columns, value.rows) {
        value.keep_fitting_rule_tiles();
        value.keep_fitting_animated_tiles();
    }
    // Each layer's Collision is in the Layers list below.
    if value.collides() {
        one_way_tiles_field(ui, value);
    }
    rule_tiles_field(ui, value);
    crate::scene_editor::component_workspace::component_sorting_layers::sorting_layer_field(
        ui,
        &mut value.sorting_layer,
        layers,
    );
    let order = Tilemap::SORTING_ORDER;
    number(
        ui,
        Text::SpriteSortingOrder,
        &mut value.sorting_order,
        0.05,
        order,
    );
    ui_kit::property_row_with_label(ui, Text::UiColor.plain(), |ui, label| {
        let mut edited = value.color;
        if ui
            .color_edit_button_rgba_unmultiplied(&mut edited)
            .labelled_by(label)
            .on_hover_text(Text::UiColor.plain())
            .changed()
        {
            value.color = edited.map(|channel| channel.clamp(0.0, 1.0));
            component_field::note(ui, Text::UiColor);
        }
    });
    crate::scene_editor::component_workspace::component_light_2d::lit_field(ui, &mut value.lit);
}
