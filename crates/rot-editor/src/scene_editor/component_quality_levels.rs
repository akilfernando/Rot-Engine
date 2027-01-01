//! Project Settings -> Player: the values of the Low, Medium and High levels.
use crate::scene_editor::combo_focus::ComboFocus;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::quality::{
    LodBias, PlayerQuality, QualityLevel, QualityLevels, RenderScale, MAX_LOD_BIAS,
    MAX_RENDER_SCALE, MIN_LOD_BIAS, MIN_RENDER_SCALE, SHADOW_RESOLUTIONS,
};
use rot_scene::{ReflectionLimit, ShaftLimit};

fn title(level: PlayerQuality) -> Text {
    match level {
        PlayerQuality::Low => Text::PlayerQualityLowLevel,
        PlayerQuality::Medium => Text::PlayerQualityMediumLevel,
        _ => Text::PlayerQualityHighLevel,
    }
}

fn samples_label(samples: u32) -> Text {
    match samples {
        1 => Text::ScenePostAaOff,
        2 => Text::ScenePostAaMsaa2x,
        _ => Text::ScenePostAaMsaa4x,
    }
}

/// One collapsed section per level; edits keep only what differs from the
/// level's defaults.
pub(super) fn levels(ui: &mut egui::Ui, levels: &mut QualityLevels) {
    for level in PlayerQuality::LEVELS {
        ui_kit::section(ui, title(level).plain(), false, |ui| {
            let mut values = levels.level(level);
            fields(ui, level, &mut values);
            if values != levels.level(level) {
                levels.set_edits(level, values);
            }
        });
    }
}

fn choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &str,
    label: Text,
    hint: Option<Text>,
    value: &mut Option<T>,
    options: &[T],
    text: impl Fn(T) -> String,
) {
    let current = value.unwrap_or(options[0]);
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let focus = ComboFocus::capture(ui, id);
        let mut selected = false;
        let combo = egui::ComboBox::from_id_salt(id)
            .selected_text(text(current))
            .show_ui(ui, |ui| {
                for &option in options {
                    if ui
                        .selectable_label(current == option, text(option))
                        .clicked()
                    {
                        selected = true;
                        *value = Some(option);
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &combo.response, selected);
        let response = combo.response.labelled_by(label_id);
        if let Some(hint) = hint {
            response.on_hover_text(hint.plain());
        }
    });
}

fn fields(ui: &mut egui::Ui, level: PlayerQuality, values: &mut QualityLevel) {
    choice(
        ui,
        &format!("player-{}-anti-aliasing", level.name()),
        Text::ScenePostAntiAliasing,
        None,
        &mut values.anti_aliasing,
        &[1, 2, 4],
        |samples| samples_label(samples).plain().to_owned(),
    );
    let mut scale = values.render_scale.unwrap_or_default().get();
    ui_kit::property_row_with_label(ui, Text::PlayerRenderScale.plain(), |ui, label| {
        component_field::number(
            ui,
            &mut scale,
            Text::PlayerRenderScale,
            0.01,
            MIN_RENDER_SCALE..=MAX_RENDER_SCALE,
        )
        .labelled_by(label)
        .on_hover_text(Text::PlayerLevelRenderScaleHint.plain());
    });
    if let Ok(scale) = RenderScale::new(f64::from(scale)) {
        values.render_scale = Some(scale);
    }
    choice(
        ui,
        &format!("player-{}-shadow-resolution", level.name()),
        Text::PlayerShadowResolution,
        Some(Text::PlayerShadowResolutionHint),
        &mut values.shadow_resolution,
        &SHADOW_RESOLUTIONS,
        |size| size.to_string(),
    );
    let mut bias = values.lod_bias.unwrap_or_default().get();
    ui_kit::property_row_with_label(ui, Text::PlayerLodBias.plain(), |ui, label| {
        component_field::number(
            ui,
            &mut bias,
            Text::PlayerLodBias,
            0.01,
            MIN_LOD_BIAS..=MAX_LOD_BIAS,
        )
        .labelled_by(label)
        .on_hover_text(Text::PlayerLodBiasHint.plain());
    });
    if let Ok(bias) = LodBias::new(f64::from(bias)) {
        values.lod_bias = Some(bias);
    }
    choice(
        ui,
        &format!("player-{}-light-shafts", level.name()),
        Text::LightShafts,
        Some(Text::PlayerLightShaftsHint),
        &mut values.light_shafts,
        &ShaftLimit::ALL,
        |limit| limit.name().to_owned(),
    );
    choice(
        ui,
        &format!("player-{}-screen-reflections", level.name()),
        Text::ScenePostReflections,
        Some(Text::PlayerReflectionsHint),
        &mut values.screen_reflections,
        &ReflectionLimit::ALL,
        |limit| limit.name().to_owned(),
    );
}
