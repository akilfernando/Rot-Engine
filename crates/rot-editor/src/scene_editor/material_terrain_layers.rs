//! The material editor's Terrain Layers list: up to three ground textures a
//! terrain paints over its Base Color map, each with its own Tiling, normal
//! map and normal strength.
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

/// The texture choices of the list: colour textures for the layers and
/// normal maps for their normals.
pub(super) struct Choices<'a> {
    pub colour: &'a BTreeMap<String, String>,
    pub normal: &'a BTreeMap<String, String>,
}

/// One texture picker per layer, plus an empty one to add the next. A set
/// layer shows its Tiling, Normal Map and Normal Strength on rows of their
/// own. Choosing None removes that layer; the ones after it move up with
/// their settings.
pub(super) fn show(ui: &mut egui::Ui, material: &mut OpaqueMaterial, choices: &Choices) {
    ui_kit::section_title(ui, Text::MaterialTerrainLayers.plain());
    if material.terrain_layers.is_empty() && material.uses_layer_slots() {
        ui.weak(rot_scene::surface_layers::LAYERS_SHARED_WITH_TERRAIN);
        return;
    }
    let shown = (material.terrain_layers.len() + 1).min(ROWS.len());
    for (index, text) in ROWS.into_iter().enumerate().take(shown) {
        let current = material.terrain_layers.get(index).cloned();
        let mut chosen = current.clone();
        ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
            let selected = current
                .as_deref()
                .map_or(Text::ComponentNoTexture.plain(), |id| {
                    choices.colour.get(id).map_or(id, String::as_str)
                });
            let field = egui::ComboBox::from_id_salt(("terrain_layer", index))
                .width(ui.available_width())
                .truncate()
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, None, Text::ComponentNoTexture.plain());
                    for (id, name) in choices.colour {
                        ui.selectable_value(&mut chosen, Some(id.clone()), name)
                            .on_hover_text(id);
                    }
                })
                .response
                .labelled_by(label);
            if let Some(id) = &current {
                field.on_hover_text(id);
            }
        });
        if current.is_some() && chosen == current {
            tiling_row(ui, material, index, text);
            normal_rows(ui, material, index, text, choices.normal);
        }
        if chosen != current {
            set_layer(material, index, chosen);
            component_field::note(ui, Text::MaterialTerrainLayers);
        }
    }
}

/// Set, add or remove (None) layer `index`. A removed layer takes its
/// Tiling, normal map and strength with it.
pub(super) fn set_layer(material: &mut OpaqueMaterial, index: usize, texture: Option<String>) {
    match texture {
        Some(id) if index < material.terrain_layers.len() => material.terrain_layers[index] = id,
        Some(id) => material.terrain_layers.push(id),
        None if index < material.terrain_layers.len() => {
            material.terrain_layers.remove(index);
            for list in [
                &mut material.terrain_layer_tiling,
                &mut material.terrain_layer_normal_strength,
            ] {
                if index < list.len() {
                    list.remove(index);
                }
            }
            if index < material.terrain_layer_normals.len() {
                material.terrain_layer_normals.remove(index);
            }
        }
        None => {}
    }
}

/// Set layer `index`'s normal map, keeping the list as short as it can be.
pub(super) fn set_normal(material: &mut OpaqueMaterial, index: usize, texture: Option<String>) {
    let normals = &mut material.terrain_layer_normals;
    if normals.len() <= index {
        normals.resize(index + 1, None);
    }
    normals[index] = texture;
    while normals.last() == Some(&None) {
        normals.pop();
    }
}

/// Set a per-layer number whose default is 1, keeping trailing ones off.
pub(super) fn set_scale(list: &mut Vec<f32>, index: usize, value: f32) {
    if list.len() <= index {
        list.resize(index + 1, 1.0);
    }
    list[index] = value;
    while list.last() == Some(&1.0) {
        list.pop();
    }
}

/// Name a number field "Layer 1 Tiling" and so on for assistive tools and
/// the test driver, as the rows' own labels repeat for each layer.
fn name_number(ui: &egui::Ui, response: &egui::Response, layer: Text, field: Text, value: f32) {
    let name = format!("{} {}", layer.plain(), field.plain());
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::drag_value(ui.is_enabled(), f64::from(value));
        info.label = Some(name.clone());
        info
    });
}

/// The layer's Tiling multiplier; 1 repeats it as often as the Base Color.
fn tiling_row(ui: &mut egui::Ui, material: &mut OpaqueMaterial, index: usize, layer: Text) {
    let stored = material.terrain_layer_scale(index + 1);
    let mut value = stored;
    ui_kit::property_row_with_label(ui, Text::TextureTiling.plain(), |ui, label| {
        let range = rot_scene::TERRAIN_LAYER_TILING_RANGE;
        let response = component_field::number(ui, &mut value, Text::TextureTiling, 0.01, range)
            .labelled_by(label);
        name_number(ui, &response, layer, Text::TextureTiling, value);
        response.on_hover_text(Text::MaterialTerrainLayerTilingTip.plain());
    });
    if value != stored {
        set_scale(&mut material.terrain_layer_tiling, index, value);
        component_field::note(ui, Text::MaterialTerrainLayers);
    }
}

/// The layer's Normal Map picker, a note when the map is not a normal map,
/// and its Normal Strength once it has one.
fn normal_rows(
    ui: &mut egui::Ui,
    material: &mut OpaqueMaterial,
    index: usize,
    layer: Text,
    choices: &BTreeMap<String, String>,
) {
    let current = material.terrain_layer_normal(index + 1).map(str::to_owned);
    let mut chosen = current.clone();
    ui_kit::property_row_with_label(ui, Text::MaterialTerrainLayerNormal.plain(), |ui, label| {
        let selected = current
            .as_deref()
            .map_or(Text::ComponentNoTexture.plain(), |id| {
                choices.get(id).map_or(id, String::as_str)
            });
        let field = egui::ComboBox::from_id_salt(("terrain_layer_normal", index))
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
        let name = format!(
            "{} {}",
            layer.plain(),
            Text::MaterialTerrainLayerNormal.plain()
        );
        ui_kit::name_control(&field, egui::Role::ComboBox, &name, Some(selected));
        field.on_hover_text(Text::MaterialTerrainLayerNormalTip.plain());
    });
    if current
        .as_deref()
        .is_some_and(|id| !choices.contains_key(id))
    {
        ui_kit::status_warning(ui, Text::MaterialTerrainLayerNotNormal.plain());
    }
    if chosen != current {
        set_normal(material, index, chosen);
        component_field::note(ui, Text::MaterialTerrainLayers);
        return;
    }
    if current.is_none() {
        return;
    }
    let stored = material.terrain_layer_normal_strength(index + 1);
    let mut value = stored;
    ui_kit::property_row_with_label(
        ui,
        Text::MaterialTerrainLayerNormalStrength.plain(),
        |ui, label| {
            let range = rot_scene::TERRAIN_LAYER_NORMAL_STRENGTH_RANGE;
            let field = Text::MaterialTerrainLayerNormalStrength;
            let response =
                component_field::number(ui, &mut value, field, 0.01, range).labelled_by(label);
            name_number(ui, &response, layer, field, value);
            response.on_hover_text(Text::MaterialTerrainLayerNormalStrengthTip.plain());
        },
    );
    if value != stored {
        set_scale(&mut material.terrain_layer_normal_strength, index, value);
        component_field::note(ui, Text::MaterialTerrainLayers);
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::strings::Text;
    use eframe::egui;
    use rot_scene::component_scene::ComponentSession;
    use rot_scene::OpaqueMaterial;
    use serde_json::json;
    use std::collections::BTreeMap;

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

    /// Draw the list for `material` and return the accessible names of its
    /// controls and every text drawn.
    fn drawn(material: &mut OpaqueMaterial) -> (Vec<String>, Vec<String>) {
        let colour = BTreeMap::from([
            ("grass".to_owned(), "Grass.png".to_owned()),
            ("rock".to_owned(), "Rock.png".to_owned()),
        ]);
        let normal = BTreeMap::from([("ridge".to_owned(), "RidgeNormal.png".to_owned())]);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480., 1200.),
                )),
                ..Default::default()
            },
            |ui| {
                super::show(
                    ui,
                    material,
                    &super::Choices {
                        colour: &colour,
                        normal: &normal,
                    },
                )
            },
        );
        output.textures_delta.clear();
        let names = output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label().map(str::to_owned))
            .collect();
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        (names, texts)
    }

    #[test]
    fn each_layer_shows_tiling_normal_map_and_strength_rows_with_a_note() {
        // Layer 1 has a normal map, layer 2 a colour texture in its place.
        let mut material = OpaqueMaterial {
            terrain_layers: vec!["grass".into(), "rock".into()],
            terrain_layer_normals: vec![Some("ridge".into()), Some("rock".into())],
            ..Default::default()
        };
        let original = material.clone();
        let (names, texts) = drawn(&mut material);
        assert_eq!(material, original, "drawing changes nothing");
        for name in [
            "Layer 1 Tiling",
            "Layer 1 Normal Map",
            "Layer 1 Normal Strength",
            "Layer 2 Tiling",
            "Layer 2 Normal Map",
            "Layer 2 Normal Strength",
        ] {
            assert!(names.iter().any(|label| label == name), "{name}: {names:?}");
        }
        let count = |text: Text| texts.iter().filter(|drawn| *drawn == text.plain()).count();
        // Each set layer's rows have labels of their own.
        assert_eq!(count(Text::TextureTiling), 2, "{texts:?}");
        assert_eq!(count(Text::MaterialTerrainLayerNormal), 2, "{texts:?}");
        assert_eq!(count(Text::MaterialTerrainLayerNormalStrength), 2);
        assert_eq!(count(Text::MaterialTerrainLayerNotNormal), 1, "{texts:?}");

        // Without a map there is no strength row and no note; the empty
        // fourth picker has no rows under it.
        let mut plain = OpaqueMaterial {
            terrain_layers: vec!["grass".into()],
            ..Default::default()
        };
        let (names, texts) = drawn(&mut plain);
        assert!(names.iter().any(|label| label == "Layer 1 Normal Map"));
        assert!(!names.iter().any(|label| label.contains("Normal Strength")));
        assert!(!names.iter().any(|label| label.starts_with("Layer 2 ")));
        assert!(!texts.contains(&Text::MaterialTerrainLayerNotNormal.plain().to_owned()));
    }

    #[test]
    fn removing_a_layer_takes_its_normal_map_and_strength() {
        let mut material = OpaqueMaterial {
            terrain_layers: vec!["grass".into(), "rock".into()],
            terrain_layer_normals: vec![Some("ridge".into()), Some("ridge".into())],
            terrain_layer_normal_strength: vec![0.5, 1.5],
            ..Default::default()
        };
        super::set_layer(&mut material, 0, None);
        assert_eq!(material.terrain_layers, ["rock"]);
        assert_eq!(material.terrain_layer_normals, [Some("ridge".into())]);
        assert_eq!(material.terrain_layer_normal_strength, [1.5]);
        super::set_normal(&mut material, 0, None);
        assert!(material.terrain_layer_normals.is_empty());
        super::set_scale(&mut material.terrain_layer_normal_strength, 0, 1.0);
        assert!(material.terrain_layer_normal_strength.is_empty());
    }

    #[test]
    fn terrain_layer_normals_mcp_set_then_inspect_saves_and_refuses() {
        let directory = tempfile::tempdir().unwrap();
        let initial = ComponentScene::read_json(
            &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
        )
        .unwrap();
        let path = directory.path().join("compare.scene.json");
        let mut assets = AssetStore::open(directory.path()).unwrap();
        for (id, role) in [
            ("grass", rot_assets::TextureRole::BaseColor),
            ("rock", rot_assets::TextureRole::BaseColor),
            ("ridge", rot_assets::TextureRole::Normal),
        ] {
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
            assets.import_texture(id, &source, role).unwrap();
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
            "terrain_layers": ["grass", "rock"],
        });
        let reply = editor.ai_command(
            "scene",
            "scene_material_set",
            &request(&editor, base.clone()),
        );
        assert_eq!(reply["ok"], true, "{reply}");
        assert!(row(&mut editor).get("terrain_layer_normals").is_none());

        // Set, then inspect: one entry per layer.
        let mut set = base.clone();
        set["terrain_layer_normals"] = json!([null, "ridge"]);
        set["terrain_layer_normal_strength"] = json!([1.0, 0.5]);
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, set));
        assert_eq!(reply["ok"], true, "{reply}");
        let inspected = row(&mut editor);
        assert_eq!(inspected["terrain_layer_normals"], json!([null, "ridge"]));
        assert_eq!(
            inspected["terrain_layer_normal_strength"],
            json!([1.0, 0.5])
        );

        // Omitted keeps them; they survive Save and reopen.
        let reply = editor.ai_command(
            "scene",
            "scene_material_set",
            &request(&editor, base.clone()),
        );
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(
            row(&mut editor)["terrain_layer_normals"],
            json!([null, "ridge"])
        );
        assert!(editor.save());
        let reopened = ComponentSession::open(&path).unwrap();
        let saved = &reopened.scene().materials["lit"];
        assert_eq!(saved.terrain_layer_normals, [None, Some("ridge".into())]);
        assert_eq!(saved.terrain_layer_normal_strength, [1.0, 0.5]);

        // More values than layers, a strength out of range or a colour
        // texture as a normal map changes nothing.
        let revision = editor.session.revision();
        for (key, value) in [
            ("terrain_layer_normals", json!(["ridge", "ridge", "ridge"])),
            ("terrain_layer_normal_strength", json!([1.0, 1.0, 1.0])),
            ("terrain_layer_normal_strength", json!([2.5])),
            ("terrain_layer_normal_strength", json!(["big"])),
            ("terrain_layer_normals", json!(["grass"])),
        ] {
            let mut bad = base.clone();
            bad[key] = value.clone();
            let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, bad));
            assert_eq!(reply["ok"], false, "{key} {value}: {reply}");
        }
        assert_eq!(editor.session.revision(), revision);

        // Null clears them in one Undo step.
        let mut clear = base.clone();
        clear["terrain_layer_normals"] = serde_json::Value::Null;
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, clear));
        assert_eq!(reply["ok"], true, "{reply}");
        assert!(row(&mut editor).get("terrain_layer_normals").is_none());
        editor.session.undo(editor.session.revision()).unwrap();
        assert_eq!(
            row(&mut editor)["terrain_layer_normals"],
            json!([null, "ridge"])
        );
    }
}
