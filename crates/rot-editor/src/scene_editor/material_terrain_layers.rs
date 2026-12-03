//! The material editor's Terrain Layers list: up to three ground textures a
//! terrain paints over its Base Color map, each with its own Tiling.
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::OpaqueMaterial;
use std::collections::BTreeMap;

const ROWS: [Text; rot_scene::MAX_TERRAIN_LAYERS] = [
    Text::MaterialTerrainLayer1,
    Text::MaterialTerrainLayer2,
    Text::MaterialTerrainLayer3,
];

/// Width of a layer's Tiling field beside its texture picker.
const TILING_WIDTH: f32 = 56.0;

/// One texture picker per layer, plus an empty one to add the next. Choosing
/// None removes that layer; the ones after it move up with their Tiling.
pub(super) fn show(
    ui: &mut egui::Ui,
    material: &mut OpaqueMaterial,
    choices: &BTreeMap<String, String>,
) {
    ui_kit::section_title(ui, Text::MaterialTerrainLayers.plain());
    let OpaqueMaterial {
        terrain_layers: layers,
        terrain_layer_tiling: tiling,
        ..
    } = material;
    let shown = (layers.len() + 1).min(ROWS.len());
    for (index, text) in ROWS.into_iter().enumerate().take(shown) {
        ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
            let picker_width = if index < layers.len() {
                (ui.available_width() - TILING_WIDTH - ui.spacing().item_spacing.x).max(0.0)
            } else {
                ui.available_width()
            };
            let current = layers.get(index).cloned();
            let mut chosen = current.clone();
            let selected = current
                .as_deref()
                .map_or(Text::ComponentNoTexture.plain(), |id| {
                    choices.get(id).map_or(id, String::as_str)
                });
            let field = egui::ComboBox::from_id_salt(("terrain_layer", index))
                .width(picker_width)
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
                tiling_field(ui, tiling, index, text);
            }
            if chosen != current {
                match chosen {
                    Some(id) if index < layers.len() => layers[index] = id,
                    Some(id) => layers.push(id),
                    None => {
                        layers.remove(index);
                        if index < tiling.len() {
                            tiling.remove(index);
                        }
                    }
                }
                component_field::note(ui, Text::MaterialTerrainLayers);
            }
        });
    }
}

/// The layer's Tiling multiplier; 1 repeats it as often as the Base Color.
fn tiling_field(ui: &mut egui::Ui, tiling: &mut Vec<f32>, index: usize, layer: Text) {
    let mut value = tiling.get(index).copied().unwrap_or(1.0);
    let range = rot_scene::TERRAIN_LAYER_TILING_RANGE;
    let name = format!("{} {}", layer.plain(), Text::TextureTiling.plain());
    let response = ui
        .scope(|ui| {
            ui.set_width(TILING_WIDTH);
            component_field::number(ui, &mut value, Text::TextureTiling, 0.01, range)
        })
        .inner;
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::drag_value(ui.is_enabled(), f64::from(value));
        info.label = Some(name.clone());
        info
    });
    response.on_hover_text(Text::MaterialTerrainLayerTilingTip.plain());
    if value != tiling.get(index).copied().unwrap_or(1.0) {
        if tiling.len() <= index {
            tiling.resize(index + 1, 1.0);
        }
        tiling[index] = value;
        // Trailing ones are the default; keep the list as short as it can be.
        while tiling.last() == Some(&1.0) {
            tiling.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use rot_scene::component_scene::ComponentSession;
    use serde_json::json;

    #[test]
    fn terrain_layer_tiling_mcp_set_then_inspect_saves_and_refuses_by_name() {
        let directory = tempfile::tempdir().unwrap();
        let initial = ComponentScene::read_json(
            &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
        )
        .unwrap();
        let path = directory.path().join("compare.scene.json");
        let mut assets = AssetStore::open(directory.path()).unwrap();
        for id in ["grass", "rock"] {
            let source = format!("{id}.png");
            let file = std::fs::File::create(directory.path().join(&source)).unwrap();
            let mut encoder = png::Encoder::new(file, 2, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[128; 16])
                .unwrap();
            assets
                .import_texture(id, &source, rot_assets::TextureRole::BaseColor)
                .unwrap();
        }
        let mut editor = ComponentWorkspace::new(
            path.clone(),
            ComponentSession::new(initial.clone()).unwrap(),
        );
        editor.assets = Some(assets);
        let request = |editor: &ComponentWorkspace, material: serde_json::Value| {
            json!({
                "expected_session_token": "scene",
                "expected_revision": editor.session.revision().to_string(),
                "expected_asset_revision": editor.material_asset_revision().to_string(),
                "material_id": "lit",
                "material": material,
            })
        };
        let row = |editor: &mut ComponentWorkspace| {
            let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
            inspect["result"]["materials"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["material_id"] == "lit")
                .unwrap()["material"]
                .clone()
        };
        let base = json!({
            "name": "Ground", "tint": [1.0, 1.0, 1.0], "base_color_texture": null,
            "filter": "linear", "address": "repeat",
        });
        assert!(row(&mut editor).get("terrain_layer_tiling").is_none());

        // Set, then inspect: every layer's multiplier, 1 where unset.
        let mut set = base.clone();
        set["terrain_layers"] = json!(["grass", "rock"]);
        set["terrain_layer_tiling"] = json!([0.25]);
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, set));
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(row(&mut editor)["terrain_layer_tiling"], json!([0.25, 1.0]));

        // Omitted keeps them; they survive Save and reopen.
        let mut renamed = base.clone();
        renamed["name"] = json!("Hills");
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, renamed));
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(row(&mut editor)["terrain_layers"], json!(["grass", "rock"]));
        assert_eq!(row(&mut editor)["terrain_layer_tiling"], json!([0.25, 1.0]));
        assert!(editor.save());
        let reopened = ComponentSession::open(&path).unwrap();
        assert_eq!(
            reopened.scene().materials["lit"].terrain_layer_tiling,
            [0.25]
        );

        // Out of range, or more values than layers, changes nothing.
        let revision = editor.session.revision();
        for (tiling, expected) in [
            (json!([0.25, 1.0, 2.0]), "terrain_layer_tiling has 3 values"),
            (json!([100.0]), "terrain_layer_tiling value"),
            (json!(["big"]), "terrain_layer_tiling must be"),
        ] {
            let mut bad = base.clone();
            bad["terrain_layers"] = json!(["grass", "rock"]);
            bad["terrain_layer_tiling"] = tiling.clone();
            let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, bad));
            assert_eq!(reply["ok"], false, "{tiling}: {reply}");
            assert!(
                reply["error"]["message"]
                    .as_str()
                    .is_some_and(|message| message.contains(expected)),
                "{tiling}: {reply}"
            );
        }
        assert_eq!(editor.session.revision(), revision);

        // Null resets them to 1 in one Undo step.
        let mut reset = base.clone();
        reset["terrain_layer_tiling"] = serde_json::Value::Null;
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, reset));
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(row(&mut editor)["terrain_layer_tiling"], json!([1.0, 1.0]));
        editor.session.undo(editor.session.revision()).unwrap();
        assert_eq!(row(&mut editor)["terrain_layer_tiling"], json!([0.25, 1.0]));
    }
}
