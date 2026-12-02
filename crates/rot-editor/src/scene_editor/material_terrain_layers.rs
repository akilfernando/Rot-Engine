//! The material editor's Terrain Layers list: up to three ground textures a
//! terrain paints over its Base Color map.
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use std::collections::BTreeMap;

const ROWS: [Text; rot_scene::MAX_TERRAIN_LAYERS] = [
    Text::MaterialTerrainLayer1,
    Text::MaterialTerrainLayer2,
    Text::MaterialTerrainLayer3,
];

/// One texture picker per layer, plus an empty one to add the next. Choosing
/// None removes that layer; the ones after it move up.
pub(super) fn show(
    ui: &mut egui::Ui,
    layers: &mut Vec<String>,
    choices: &BTreeMap<String, String>,
) {
    ui_kit::section_title(ui, Text::MaterialTerrainLayers.plain());
    let shown = (layers.len() + 1).min(ROWS.len());
    for (index, text) in ROWS.into_iter().enumerate().take(shown) {
        ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
            let current = layers.get(index).cloned();
            let mut chosen = current.clone();
            let selected = current
                .as_deref()
                .map_or(Text::ComponentNoTexture.plain(), |id| {
                    choices.get(id).map_or(id, String::as_str)
                });
            let field = egui::ComboBox::from_id_salt(("terrain_layer", index))
                .width(ui.available_width())
                .truncate()
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, None, Text::ComponentNoTexture.plain());
                    for (id, name) in choices {
                        ui.selectable_value(&mut chosen, Some(id.clone()), name)
                            .on_hover_text(id);
                    }
                })
                .response
                .labelled_by(label);
            if let Some(id) = &current {
                field.on_hover_text(id);
            }
            if chosen != current {
                match chosen {
                    Some(id) if index < layers.len() => layers[index] = id,
                    Some(id) => layers.push(id),
                    None => {
                        layers.remove(index);
                    }
                }
                component_field::note(ui, Text::MaterialTerrainLayers);
            }
        });
    }
}
