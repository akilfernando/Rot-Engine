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

/// Texture, sheet grid, cell size, map size, Collision, Sorting Order and
/// Color. A new map size keeps each painted cell where it was.
pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    value: &mut Tilemap,
    assets: Option<&AssetStore>,
    layers: &rot_scene::sorting_layers::SortingLayers,
) {
    texture_field(ui, &mut value.texture, assets, false);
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
        let grid = Tilemap {
            width,
            height,
            ..value.clone()
        };
        value.cells = grid.resized(value.width, value.height);
    }
    // Tiles past a smaller sheet would no longer exist; clear them.
    let tiles = value.tiles();
    if value
        .cells
        .as_slice()
        .iter()
        .any(|&cell| u32::from(cell) > tiles)
    {
        let cleared = value
            .cells
            .as_slice()
            .iter()
            .map(|&cell| if u32::from(cell) > tiles { 0 } else { cell })
            .collect();
        value.cells = rot_scene::tilemap::TileCells::new(cleared);
    }
    if ui
        .checkbox(&mut value.collision, Text::TilemapCollision.plain())
        .on_hover_text(Text::TilemapCollisionHint.plain())
        .changed()
    {
        component_field::note(ui, Text::TilemapCollision);
    }
    if value.collision {
        one_way_tiles_field(ui, value);
    }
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
}
