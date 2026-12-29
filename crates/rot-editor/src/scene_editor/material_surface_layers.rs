//! The material editor's Height Map and Coat rows, for a plain material and
//! an instance, and the same fields in `material_inspect`. A material with
//! Terrain Layers has neither, and one whose shader reads its own textures
//! has no coat maps, as they share texture slots: a line says so in place
//! of the rows.
use super::texture_choice_field;
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::TextureRole;
use rot_scene::{MaterialResponse, OpaqueMaterial, OverrideField};
use std::collections::BTreeMap;

/// Shows one row: its label, the field an instance overrides and what edits
/// it.
pub(super) type Row<'a> =
    dyn FnMut(&mut egui::Ui, Text, OverrideField, &mut dyn FnMut(&mut egui::Ui, egui::Id)) + 'a;

/// A row of a material that has no parent.
pub(super) fn plain_row(
    ui: &mut egui::Ui,
    text: Text,
    _: OverrideField,
    control: &mut dyn FnMut(&mut egui::Ui, egui::Id),
) {
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| control(ui, label));
}

fn number(
    ui: &mut egui::Ui,
    (text, field, tip): (Text, OverrideField, Text),
    limits: (f64, std::ops::RangeInclusive<f32>),
    value: &mut f32,
    row: &mut Row,
) {
    row(ui, text, field, &mut |ui, label| {
        component_field::number(ui, value, text, limits.0, limits.1.clone())
            .labelled_by(label)
            .on_hover_text(tip.plain());
    });
}

fn map(
    ui: &mut egui::Ui,
    (text, field, tip): (Text, OverrideField, Text),
    slot: &mut Option<String>,
    choices: &BTreeMap<String, String>,
    row: &mut Row,
) {
    row(ui, text, field, &mut |ui, label| {
        ui.scope(|ui| texture_choice_field(text, slot, choices)(ui, label))
            .response
            .on_hover_text(tip.plain());
    });
}

/// The Height Map, and its Height once it has one.
pub(super) fn height_rows(
    ui: &mut egui::Ui,
    material: &mut OpaqueMaterial,
    data: &BTreeMap<String, String>,
    row: &mut Row,
) {
    if !material.terrain_layers.is_empty() {
        ui.weak(rot_scene::surface_layers::LAYERS_SHARED_WITH_TERRAIN);
        return;
    }
    map(
        ui,
        (
            Text::MaterialHeightMap,
            OverrideField::HeightTexture,
            Text::MaterialHeightMapTip,
        ),
        &mut material.height_texture,
        data,
        row,
    );
    if material.height_texture.is_some() {
        number(
            ui,
            (
                Text::MaterialHeight,
                OverrideField::Height,
                Text::MaterialHeightTip,
            ),
            (0.002, 0.0..=rot_scene::MAX_HEIGHT),
            &mut material.height,
            row,
        );
    }
}

/// Coat, and its roughness and maps once it has one. Only a Nonmetallic
/// surface reflects, so only it has a coat.
pub(super) fn coat_rows(
    ui: &mut egui::Ui,
    material: &mut OpaqueMaterial,
    data: &BTreeMap<String, String>,
    row: &mut Row,
) {
    if !material.terrain_layers.is_empty()
        || !matches!(material.response, MaterialResponse::Dielectric { .. })
    {
        return;
    }
    number(
        ui,
        (
            Text::MaterialCoat,
            OverrideField::Coat,
            Text::MaterialCoatTip,
        ),
        (0.01, 0.0..=1.0),
        &mut material.coat,
        row,
    );
    let shader = material
        .surface_shader
        .as_deref()
        .is_some_and(|source| source.contains(rot_scene::surface_layers::COAT_FUNCTION));
    if material.coat <= 0.0 && !material.has_coat_map() && !shader {
        return;
    }
    number(
        ui,
        (
            Text::MaterialCoatRoughness,
            OverrideField::CoatRoughness,
            Text::MaterialCoatRoughnessTip,
        ),
        (0.01, 0.0..=1.0),
        &mut material.coat_roughness,
        row,
    );
    if material.uses_shader_textures() {
        ui.weak(rot_scene::surface_layers::COAT_MAPS_SHARED_WITH_SHADER);
        return;
    }
    map(
        ui,
        (
            Text::MaterialCoatMap,
            OverrideField::CoatTexture,
            Text::MaterialCoatMapTip,
        ),
        &mut material.coat_texture,
        data,
        row,
    );
    map(
        ui,
        (
            Text::MaterialCoatRoughnessMap,
            OverrideField::CoatRoughnessTexture,
            Text::MaterialCoatRoughnessMapTip,
        ),
        &mut material.coat_roughness_texture,
        data,
        row,
    );
}

/// Add the fields a material sets to its `material_inspect` row, and each
/// map's state as `texture` gives it.
pub(super) fn inspect(
    material: &OpaqueMaterial,
    row: &mut serde_json::Value,
    texture: impl Fn(&str, TextureRole) -> serde_json::Value,
) {
    use serde_json::json;
    if material.height_texture.is_some() {
        row["material"]["height"] = json!(material.height);
    }
    if material.coat > 0.0 || material.has_coat_map() {
        row["material"]["coat"] = json!(material.coat);
        row["material"]["coat_roughness"] = json!(material.coat_roughness);
    }
    for (key, id) in [
        ("height_texture", &material.height_texture),
        ("coat_texture", &material.coat_texture),
        ("coat_roughness_texture", &material.coat_roughness_texture),
    ] {
        if let Some(id) = id {
            row["material"][key] = json!(id);
            row[key] = texture(id, TextureRole::Data);
        }
    }
}

#[cfg(test)]
#[path = "material_surface_layers_tests.rs"]
mod tests;
