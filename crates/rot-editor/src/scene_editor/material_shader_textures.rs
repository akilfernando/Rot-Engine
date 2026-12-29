//! A material surface shader's own textures: a row per one the shader reads
//! (`texture_a`, `texture_b`) in the material editor, and the same in
//! `material_inspect`.
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{OpaqueMaterial, ShaderTexture, MAX_SHADER_TEXTURES, SHADER_TEXTURE_NAMES};
use std::collections::BTreeMap;

const ROWS: [Text; MAX_SHADER_TEXTURES] =
    [Text::MaterialShaderTextureA, Text::MaterialShaderTextureB];

/// The choices for a slot: colour textures (Base Color) and data textures
/// (Linear Data), and each one's source file, so the tick can move a slot
/// to the other import of the same image.
pub(super) struct Choices<'a> {
    pub colour: &'a BTreeMap<String, String>,
    pub data: &'a BTreeMap<String, String>,
    pub sources: &'a BTreeMap<String, String>,
}

/// A texture picker and a Linear Data tick for each slot the shader reads.
/// A slot it does not read is not shown and keeps its value. Returns
/// whether a slot changed.
pub(super) fn show(
    ui: &mut egui::Ui,
    used: [bool; MAX_SHADER_TEXTURES],
    slots: &mut Vec<ShaderTexture>,
    choices: &Choices,
) -> bool {
    if !used.contains(&true) {
        return false;
    }
    ui_kit::section_title(ui, Text::MaterialShaderTextures.plain());
    let mut changed = false;
    for (index, text) in ROWS.into_iter().enumerate() {
        if !used[index] {
            continue;
        }
        let stored = slots.get(index).cloned().unwrap_or_default();
        let mut slot = stored.clone();
        ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
            ui.horizontal(|ui| {
                let tick = ui
                    .checkbox(&mut slot.linear, Text::MaterialLinearData.plain())
                    .on_hover_text(Text::MaterialLinearDataTip.plain());
                if tick.changed() {
                    slot.texture = counterpart(stored.texture.as_deref(), slot.linear, choices);
                }
                let listed = if slot.linear {
                    choices.data
                } else {
                    choices.colour
                };
                let selected = slot
                    .texture
                    .as_deref()
                    .map_or(Text::ComponentNoTexture.plain(), |id| {
                        listed.get(id).map_or(id, String::as_str)
                    });
                let field = egui::ComboBox::from_id_salt(("shader_texture", index))
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut slot.texture,
                            None,
                            Text::ComponentNoTexture.plain(),
                        );
                        for (id, name) in listed {
                            ui.selectable_value(&mut slot.texture, Some(id.clone()), name)
                                .on_hover_text(id);
                        }
                    })
                    .response
                    .labelled_by(label)
                    .on_hover_text(SHADER_TEXTURE_NAMES[index]);
                if let Some(id) = &slot.texture {
                    field.on_hover_text(id);
                }
            });
        });
        if slot != stored {
            if slots.len() <= index {
                slots.resize_with(index + 1, ShaderTexture::default);
            }
            slots[index] = slot;
            while slots.last() == Some(&ShaderTexture::default()) {
                slots.pop();
            }
            changed = true;
        }
    }
    if changed {
        component_field::note(ui, Text::MaterialShaderTextures);
    }
    changed
}

/// The import of the same image in the other colour space, if there is one.
fn counterpart(id: Option<&str>, linear: bool, choices: &Choices) -> Option<String> {
    let source = choices.sources.get(id?)?;
    let listed = if linear { choices.data } else { choices.colour };
    listed
        .keys()
        .find(|other| choices.sources.get(*other) == Some(source))
        .cloned()
}

/// Each Base Color and Linear Data texture's source file.
pub(super) fn sources(assets: Option<&rot_assets::AssetStore>) -> BTreeMap<String, String> {
    use rot_assets::TextureRole;
    assets.map_or_else(BTreeMap::new, |assets| {
        assets
            .infos()
            .filter(|info| {
                matches!(
                    info.texture_role,
                    Some(TextureRole::BaseColor | TextureRole::Data)
                )
            })
            .map(|info| (info.id.clone(), info.source.clone()))
            .collect()
    })
}

/// Add the material's shader textures, and which ones its shader reads, to
/// its `material_inspect` row.
pub(super) fn inspect(
    material: &OpaqueMaterial,
    source: Option<&str>,
    row: &mut serde_json::Value,
) {
    use serde_json::json;
    if !material.shader_textures.is_empty() {
        row["material"]["shader_textures"] = json!(material.shader_textures);
    }
    let used = rot_render::surface_shader_texture_uses(source);
    if used.contains(&true) {
        row["shader_textures_used"] = SHADER_TEXTURE_NAMES
            .into_iter()
            .zip(used)
            .filter_map(|(name, used)| used.then_some(name))
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use rot_scene::component_scene::ComponentSession;
    use serde_json::json;

    const DISSOLVE: &str =
        include_str!("../../../../examples/content/material-shader/dissolve.wgsl");

    fn write_png(path: &std::path::Path) {
        let file = std::fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[128; 16])
            .unwrap();
    }

    #[test]
    fn shader_textures_mcp_edit_lists_used_slots_saves_and_refuses_conflicts() {
        let directory = tempfile::tempdir().unwrap();
        let initial = ComponentScene::read_json(
            &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
        )
        .unwrap();
        let path = directory.path().join("compare.scene.json");
        write_png(&directory.path().join("noise.png"));
        let mut assets = AssetStore::open(directory.path()).unwrap();
        assets
            .import_texture("noise", "noise.png", rot_assets::TextureRole::Data)
            .unwrap();
        assets
            .import_texture("decal", "noise.png", rot_assets::TextureRole::BaseColor)
            .unwrap();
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
        let base = json!({
            "name": "Lit", "tint": initial.materials["lit"].tint, "base_color_texture": null,
            "filter": "linear", "address": "repeat", "response": initial.materials["lit"].response,
        });
        let row = |editor: &mut ComponentWorkspace| {
            let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
            inspect["result"]["materials"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["material_id"] == "lit")
                .unwrap()
                .clone()
        };
        let plain = row(&mut editor);
        assert!(plain["material"].get("shader_textures").is_none());
        assert!(plain.get("shader_textures_used").is_none());

        let mut set = base.clone();
        set["surface_shader"] = json!(DISSOLVE);
        set["shader_parameters"] = json!({"amount": 0.4});
        set["shader_textures"] = json!([{"texture": "noise", "linear": true}]);
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, set));
        assert_eq!(reply["ok"], true, "{reply}");
        let shown = row(&mut editor);
        assert_eq!(shown["shader_textures_used"], json!(["texture_a"]));
        assert_eq!(
            shown["material"]["shader_textures"],
            json!([{"texture": "noise", "linear": true}])
        );

        // Omitted keeps them; they survive Save and reopen.
        let mut renamed = base.clone();
        renamed["name"] = json!("Dissolve");
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, renamed));
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(
            row(&mut editor)["material"]["shader_textures"],
            json!([{"texture": "noise", "linear": true}])
        );
        assert!(editor.save());
        let reopened = ComponentSession::open(&path).unwrap();
        assert_eq!(
            reopened.scene().materials["lit"].shader_textures,
            [ShaderTexture {
                texture: Some("noise".into()),
                linear: true
            }]
        );

        // A colour slot must name a colour import, and terrain layers
        // cannot share the bindings. Neither changes anything.
        let revision = editor.session.revision();
        for (slots, extra, expected) in [
            (
                json!([{"texture": "noise", "linear": false}]),
                json!({}),
                "unavailable",
            ),
            (
                json!([{"texture": "decal", "linear": true}]),
                json!({}),
                "unavailable",
            ),
            (
                json!([{"texture": "noise", "linear": true}]),
                json!({"terrain_layers": ["decal"]}),
                "terrain_layers and shader_textures",
            ),
            (json!([{}, {}, {}]), json!({}), "up to two"),
        ] {
            let mut bad = base.clone();
            bad["shader_textures"] = slots.clone();
            for (key, value) in extra.as_object().unwrap() {
                bad[key] = value.clone();
            }
            let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, bad));
            assert_eq!(reply["ok"], false, "{slots}: {reply}");
            assert!(
                reply["error"]["message"]
                    .as_str()
                    .is_some_and(|message| message.contains(expected)),
                "{slots}: {reply}"
            );
        }
        assert_eq!(editor.session.revision(), revision);

        // Null clears them in one Undo step.
        let mut cleared = base.clone();
        cleared["name"] = json!("Dissolve");
        cleared["shader_textures"] = serde_json::Value::Null;
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, cleared));
        assert_eq!(reply["ok"], true, "{reply}");
        assert!(row(&mut editor)["material"]
            .get("shader_textures")
            .is_none());
        editor.session.undo(editor.session.revision()).unwrap();
        assert_eq!(
            row(&mut editor)["material"]["shader_textures"],
            json!([{"texture": "noise", "linear": true}])
        );
    }

    #[test]
    fn rows_show_only_used_slots_and_the_tick_moves_to_the_other_import() {
        let colour = BTreeMap::from([("decal".to_owned(), "noise.png".to_owned())]);
        let data = BTreeMap::from([("noise".to_owned(), "noise.png".to_owned())]);
        let sources = BTreeMap::from([
            ("decal".to_owned(), "Assets/noise.png".to_owned()),
            ("noise".to_owned(), "Assets/noise.png".to_owned()),
        ]);
        let choices = Choices {
            colour: &colour,
            data: &data,
            sources: &sources,
        };
        let context = egui::Context::default();
        let mut slots = Vec::new();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            assert!(!show(ui, [false, true], &mut slots, &choices));
        });
        assert!(slots.is_empty(), "drawing alone writes nothing");
        output.textures_delta.clear();
        let shapes = format!("{:?}", output.shapes);
        for text in ["Shader Textures", "Texture B", "Linear data"] {
            assert!(shapes.contains(text), "{text} is drawn");
        }
        assert!(!shapes.contains("Texture A"), "an unused slot is hidden");
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            assert!(!show(ui, [false, false], &mut slots, &choices));
        });
        output.textures_delta.clear();
        assert!(!format!("{:?}", output.shapes).contains("Shader Textures"));

        // The tick finds the same image's other import, or none.
        assert_eq!(
            counterpart(Some("decal"), true, &choices).as_deref(),
            Some("noise")
        );
        assert_eq!(
            counterpart(Some("noise"), false, &choices).as_deref(),
            Some("decal")
        );
        let lonely = BTreeMap::new();
        let alone = Choices {
            data: &lonely,
            ..choices
        };
        assert_eq!(counterpart(Some("decal"), true, &alone), None);
        assert_eq!(counterpart(None, true, &choices), None);
    }
}
