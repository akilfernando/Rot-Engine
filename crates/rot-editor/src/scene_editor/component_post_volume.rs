//! The Post Process Volume Inspector card: the volume's box and blend, then
//! one row per post-processing value with an Override checkbox.
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::post_effects::{PostKind, PostValue, POST_FIELDS};
use rot_scene::post_volume::{overridable, PostProcessVolume};
use rot_scene::PostProcess;

/// The Scene Display label for a post-processing value.
fn label(path: &str) -> Text {
    match path {
        "ssao.enabled" => Text::ScenePostSsao,
        "ssao.radius" => Text::ScenePostRadius,
        "ssao.intensity" | "bloom.intensity" => Text::ScenePostIntensity,
        "ssao.bias" => Text::ScenePostBias,
        "bloom.enabled" => Text::ScenePostBloom,
        "bloom.threshold" => Text::ScenePostThreshold,
        "bloom.soft_knee" => Text::ScenePostSoftKnee,
        "grading.tonemapper" => Text::ScenePostTonemapper,
        "grading.saturation" => Text::ScenePostSaturation,
        "grading.contrast" => Text::ScenePostContrast,
        "grading.temperature" => Text::ScenePostTemperature,
        "grading.tint" => Text::ScenePostTint,
        "grading.vignette" => Text::ScenePostVignette,
        "depth_of_field.enabled" => Text::ScenePostDepthOfField,
        "depth_of_field.focus_distance" => Text::ScenePostFocusDistance,
        "depth_of_field.focus_range" => Text::ScenePostFocusRange,
        "depth_of_field.blur" => Text::ScenePostBlur,
        "auto_exposure.enabled" => Text::ScenePostAutoExposure,
        "auto_exposure.min_stops" => Text::ScenePostMinStops,
        "auto_exposure.max_stops" => Text::ScenePostMaxStops,
        "auto_exposure.speed" => Text::ScenePostAdaptSpeed,
        "color_lookup.strength" => Text::ScenePostLookupStrength,
        "film_grain.strength" => Text::ScenePostGrain,
        "film_grain.size" => Text::ScenePostGrainSize,
        "chromatic_aberration.strength" => Text::ScenePostAberration,
        _ => Text::ScenePost,
    }
}

fn tonemapper_label(name: &str) -> Text {
    match name {
        "aces_fitted" => Text::ScenePostTmAces,
        "reinhard" => Text::ScenePostTmReinhard,
        "none" => Text::ScenePostTmNone,
        _ => Text::ScenePostTmPbrNeutral,
    }
}

pub(in crate::scene_editor) fn fields(ui: &mut egui::Ui, volume: &mut PostProcessVolume) {
    use crate::scene_editor::component_inspector::vector;
    ui_kit::property_row_with_label(ui, Text::PostVolumeGlobal.plain(), |ui, label| {
        if ui
            .checkbox(&mut volume.global, "")
            .labelled_by(label)
            .on_hover_text(Text::PostVolumeGlobalHint.plain())
            .changed()
        {
            component_field::note(ui, Text::PostVolumeGlobal);
        }
    });
    if !volume.global {
        vector(
            ui,
            Text::ComponentSize,
            &mut volume.size,
            0.05,
            0.01..=PostProcessVolume::MAX_SIZE,
        );
        ui_kit::property_row_with_label(ui, Text::ReflectionProbeBlend.plain(), |ui, id| {
            component_field::number(
                ui,
                &mut volume.blend_distance,
                Text::ReflectionProbeBlend,
                0.05,
                0.0..=PostProcessVolume::MAX_BLEND,
            )
            .labelled_by(id)
            .on_hover_text(Text::PostVolumeBlendHint.plain());
        });
    }
    ui_kit::property_row_with_label(ui, Text::PostVolumeWeight.plain(), |ui, id| {
        component_field::number(
            ui,
            &mut volume.weight,
            Text::PostVolumeWeight,
            0.01,
            0.0..=1.0,
        )
        .labelled_by(id)
        .on_hover_text(Text::PostVolumeWeightHint.plain());
    });
    ui_kit::property_row_with_label(ui, Text::CameraPriority.plain(), |ui, id| {
        component_field::number(
            ui,
            &mut volume.priority,
            Text::CameraPriority,
            1.0,
            PostProcessVolume::PRIORITY,
        )
        .labelled_by(id)
        .on_hover_text(Text::PostVolumePriorityHint.plain());
    });
    let defaults = PostProcess::default();
    let mut group = "";
    for (index, field) in POST_FIELDS.iter().enumerate() {
        if !overridable(field) {
            continue;
        }
        if field.group != group {
            group = field.group;
            ui.separator();
        }
        let text = label(&field.path());
        ui_kit::property_row_with_label(ui, text.plain(), |ui, id| {
            ui.horizontal(|ui| {
                let mut on = volume.overrides.get(index).is_some();
                if ui
                    .checkbox(&mut on, "")
                    .on_hover_text(Text::PostVolumeOverrideHint.plain())
                    .changed()
                {
                    volume
                        .overrides
                        .set(index, on.then(|| (field.get)(&defaults)));
                    component_field::note(ui, Text::PostVolumeOverride);
                }
                let mut value = volume
                    .overrides
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| (field.get)(&defaults));
                let changed = ui
                    .add_enabled_ui(on, |ui| control(ui, field.kind, text, &mut value, id))
                    .inner;
                if changed && on {
                    volume.overrides.set(index, Some(value));
                }
            });
        });
    }
}

/// The value's own control. Returns whether it changed.
fn control(
    ui: &mut egui::Ui,
    kind: PostKind,
    text: Text,
    value: &mut PostValue,
    label: egui::Id,
) -> bool {
    match (kind, value) {
        (PostKind::Number { min, max }, PostValue::Number(number)) => {
            let before = *number;
            let speed = f64::from(max - min) / 200.0;
            component_field::number(ui, number, text, speed, min..=max).labelled_by(label);
            *number != before
        }
        (PostKind::Toggle, PostValue::Toggle(on)) => {
            let changed = ui.checkbox(on, "").labelled_by(label).changed();
            if changed {
                component_field::note(ui, text);
            }
            changed
        }
        (PostKind::Choice(names), PostValue::Choice(chosen)) => {
            let mut changed = false;
            egui::ComboBox::from_id_salt(("post-volume", text.plain()))
                .selected_text(tonemapper_label(chosen).plain())
                .show_ui(ui, |ui| {
                    for name in names {
                        if ui
                            .selectable_label(*chosen == *name, tonemapper_label(name).plain())
                            .clicked()
                        {
                            *chosen = name;
                            changed = true;
                            component_field::note(ui, text);
                            ui.close();
                        }
                    }
                })
                .response
                .labelled_by(label);
            changed
        }
        _ => false,
    }
}
