//! A material surface shader's switches: one checkbox row each in the
//! material editor, and their names, defaults and settings in
//! `material_inspect`. A material stores only the ones it changes.
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_render::ShaderSwitch;
use rot_scene::OpaqueMaterial;
use std::collections::BTreeMap;

/// The setting a material draws a switch with.
pub(super) fn held(switch: &ShaderSwitch, stored: &BTreeMap<String, bool>) -> bool {
    stored.get(&switch.name).copied().unwrap_or(switch.default)
}

/// The control for one switch.
pub(super) fn checkbox(ui: &mut egui::Ui, name: &str, on: &mut bool, label: egui::Id) {
    ui.checkbox(on, "")
        .labelled_by(label)
        .on_hover_text(format!("{name}: {}", Text::MaterialShaderSwitchTip.plain()));
}

/// A row per declared switch. Setting one back to the shader's default
/// stores nothing. Names the stored ones the shader does not declare.
/// Returns whether a setting changed.
pub(super) fn rows(
    ui: &mut egui::Ui,
    declared: &[ShaderSwitch],
    stored: &mut BTreeMap<String, bool>,
) -> bool {
    let kept = stored
        .keys()
        .filter(|name| !declared.iter().any(|switch| switch.name == **name))
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if declared.is_empty() && kept.is_empty() {
        return false;
    }
    let text = Text::MaterialShaderSwitches;
    ui_kit::section_title(ui, text.plain());
    let mut changed = false;
    for switch in declared {
        let before = held(switch, stored);
        let mut on = before;
        ui_kit::property_row_with_label(ui, &switch.name, |ui, label| {
            checkbox(ui, &switch.name, &mut on, label);
        });
        if on != before {
            if on == switch.default {
                stored.remove(&switch.name);
            } else {
                stored.insert(switch.name.clone(), on);
            }
            changed = true;
        }
    }
    if !kept.is_empty() {
        ui.weak(
            Text::MaterialShaderSwitchKept
                .plain()
                .replace("{names}", &kept),
        );
    }
    if changed {
        component_field::note(ui, text);
    }
    changed
}

/// Add the material's switches, and the ones its shader declares, to its
/// `material_inspect` row. `source` is the shader as it compiles in this
/// project.
pub(super) fn inspect(
    material: &OpaqueMaterial,
    source: Option<&str>,
    row: &mut serde_json::Value,
) {
    use serde_json::json;
    if !material.shader_switches.is_empty() {
        row["material"]["shader_switches"] = json!(material.shader_switches);
    }
    let declared = source
        .and_then(|source| rot_render::surface_shader_switches(source).ok())
        .unwrap_or_default();
    if !declared.is_empty() {
        row["shader_switches_declared"] = declared
            .iter()
            .map(|switch| json!({"name": switch.name, "default": switch.default}))
            .collect();
    }
}

#[cfg(test)]
#[path = "material_switches_tests.rs"]
mod tests;
