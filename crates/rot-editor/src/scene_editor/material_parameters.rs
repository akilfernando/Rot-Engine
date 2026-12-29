//! A material surface shader's named parameters: one Inspector-style row
//! each in the material editor, and their names, types and values in
//! `material_inspect`.
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_render::{ShaderParameter, ShaderParameterKind};
use rot_scene::OpaqueMaterial;
use std::collections::BTreeMap;

const LANES: [&str; 4] = ["X", "Y", "Z", "W"];

/// A row per declared parameter: a colour picker for `vec3<f32>`, otherwise
/// one number per lane. A value the shader no longer declares is kept.
/// Returns whether a value changed.
pub(super) fn rows(
    ui: &mut egui::Ui,
    declared: &[ShaderParameter],
    values: &mut BTreeMap<String, [f32; 4]>,
) -> bool {
    if declared.is_empty() {
        return false;
    }
    let text = Text::MaterialShaderParameters;
    ui_kit::section_title(ui, text.plain());
    let mut changed = false;
    for parameter in declared {
        let stored = values.get(&parameter.name).copied().unwrap_or_default();
        let mut value = stored;
        ui_kit::property_row_with_label(ui, &parameter.name, |ui, label| {
            value_field(ui, parameter, &mut value, label);
        });
        if value != stored {
            values.insert(parameter.name.clone(), value);
            changed = true;
        }
    }
    if changed {
        component_field::note(ui, text);
    }
    changed
}

/// The control for one parameter's value: a colour picker for
/// `vec3<f32>`, otherwise one number per lane.
pub(super) fn value_field(
    ui: &mut egui::Ui,
    parameter: &ShaderParameter,
    value: &mut [f32; 4],
    label: egui::Id,
) {
    let text = Text::MaterialShaderParameters;
    let kind = format!(
        "{} {}",
        Text::MaterialShaderParameterType.plain(),
        parameter.kind.wgsl()
    );
    if parameter.kind == ShaderParameterKind::Vec3 {
        let mut color = [value[0], value[1], value[2]];
        if ui
            .color_edit_button_rgb(&mut color)
            .labelled_by(label)
            .on_hover_text(&kind)
            .changed()
        {
            value[..3].copy_from_slice(&color);
        }
        return;
    }
    ui.horizontal(|ui| {
        let lanes = parameter.kind.lanes();
        for (axis, lane) in LANES.into_iter().zip(value.iter_mut()).take(lanes) {
            if lanes > 1 {
                ui.label(axis);
            }
            let name = if lanes > 1 {
                format!("{} {axis}", parameter.name)
            } else {
                parameter.name.clone()
            };
            let response = component_field::number(ui, lane, text, 0.01, f32::MIN..=f32::MAX)
                .labelled_by(label);
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::drag_value(ui.is_enabled(), f64::from(*lane));
                info.label = Some(name.clone());
                info
            });
            response.on_hover_text(format!("{name}: {kind}"));
        }
    });
}

/// Add the material's parameter values, and the parameters its shader
/// declares, to its `material_inspect` row. `source` is the shader as it
/// compiles in this project.
pub(super) fn inspect(
    material: &OpaqueMaterial,
    source: Option<&str>,
    row: &mut serde_json::Value,
) {
    use serde_json::json;
    if !material.shader_parameters.is_empty() {
        row["material"]["shader_parameters"] = json!(material.shader_parameters);
    }
    if let Some(source) = source {
        let declared = rot_render::surface_shader_parameters(source).unwrap_or_default();
        row["shader_parameters_declared"] = declared
            .iter()
            .map(|parameter| json!({"name": parameter.name, "type": parameter.kind.wgsl()}))
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use rot_scene::component_scene::ComponentSession;
    use serde_json::json;

    const STRIPED: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, stripe: vec3<f32>, speed: f32) -> vec3<f32> {
    return mix(base, stripe, step(0.5, fract(uv.x * 4.0 + time * speed)));
}";

    #[test]
    fn shader_parameters_mcp_edit_lists_declarations_keeps_clears_and_saves() {
        let directory = tempfile::tempdir().unwrap();
        let initial = ComponentScene::read_json(
            &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
        )
        .unwrap();
        let path = directory.path().join("compare.scene.json");
        let mut editor = ComponentWorkspace::new(
            path.clone(),
            ComponentSession::new(initial.clone()).unwrap(),
        );
        editor.assets = Some(AssetStore::open(directory.path()).unwrap());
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
        assert!(plain["material"].get("shader_parameters").is_none());
        assert!(plain.get("shader_parameters_declared").is_none());

        let mut set = base.clone();
        set["surface_shader"] = json!(STRIPED);
        set["shader_parameters"] =
            json!({"stripe": [0.9, 0.1, 0.1], "speed": 2, "old": [5, 6, 7, 8]});
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, set));
        assert_eq!(reply["ok"], true, "{reply}");
        let shown = row(&mut editor);
        assert_eq!(
            shown["shader_parameters_declared"],
            json!([{"name": "stripe", "type": "vec3<f32>"}, {"name": "speed", "type": "f32"}])
        );
        let values = json!({"old": [5.0, 6.0, 7.0, 8.0], "speed": [2.0, 0.0, 0.0, 0.0], "stripe": [0.8999999761581421, 0.10000000149011612, 0.10000000149011612, 0.0]});
        assert_eq!(
            shown["material"]["shader_parameters"], values,
            "padded with zeros; a value with no declaration is kept"
        );

        // Omitted keeps the values, as it keeps the shader.
        let mut renamed = base.clone();
        renamed["name"] = json!("Striped");
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, renamed));
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(row(&mut editor)["material"]["shader_parameters"], values);
        assert!(editor.save());
        let reopened = ComponentSession::open(&path).unwrap();
        assert_eq!(
            reopened.scene().materials["lit"].shader_parameters["speed"],
            [2.0, 0.0, 0.0, 0.0]
        );

        // Bad values change nothing.
        let revision = editor.session.revision();
        for invalid in [
            json!({"speed": "fast"}),
            json!({"speed": [1, 2, 3, 4, 5]}),
            json!({"2fast": 1}),
            json!([1, 2]),
        ] {
            let mut bad = base.clone();
            bad["shader_parameters"] = invalid.clone();
            let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, bad));
            assert_eq!(
                reply["error"]["code"], "invalid_arguments",
                "{invalid}: {reply}"
            );
        }
        assert_eq!(editor.session.revision(), revision);

        // Null clears them in one Undo step.
        let mut cleared = base.clone();
        cleared["name"] = json!("Striped");
        cleared["shader_parameters"] = serde_json::Value::Null;
        let reply = editor.ai_command("scene", "scene_material_set", &request(&editor, cleared));
        assert_eq!(reply["ok"], true, "{reply}");
        assert!(row(&mut editor)["material"]
            .get("shader_parameters")
            .is_none());
        editor.session.undo(editor.session.revision()).unwrap();
        assert_eq!(row(&mut editor)["material"]["shader_parameters"], values);
    }

    #[test]
    fn rows_show_one_field_per_declared_parameter_and_keep_undeclared_values() {
        let declared = rot_render::surface_shader_parameters(STRIPED).unwrap();
        let mut values = BTreeMap::from([("old".to_owned(), [5.0, 0.0, 0.0, 0.0])]);
        let context = egui::Context::default();
        let mut changed = None;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            changed = Some(rows(ui, &declared, &mut values));
        });
        assert_eq!(changed, Some(false), "drawing alone changes nothing");
        assert_eq!(
            values,
            BTreeMap::from([("old".to_owned(), [5.0, 0.0, 0.0, 0.0])]),
            "no value is written for a parameter nobody set"
        );
        output.textures_delta.clear();
        let shapes = format!("{:?}", output.shapes);
        for text in ["Shader Parameters", "stripe", "speed"] {
            assert!(shapes.contains(text), "{text} is drawn");
        }
        // Nothing declared, nothing drawn.
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            assert!(!rows(ui, &[], &mut values));
        });
        output.textures_delta.clear();
        assert!(!format!("{:?}", output.shapes).contains("Shader Parameters"));
    }
}
