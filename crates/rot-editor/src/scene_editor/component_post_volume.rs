//! The Post Process Volume Inspector card: the volume's box and blend, then
//! one row per post-processing value with an Override checkbox. A Camera's
//! Post-processing choice shows the same rows when it is Own.
use crate::{
    scene_editor::{combo_focus::ComboFocus, component_field},
    strings::Text,
    ui_kit,
};
use eframe::egui;
use rot_scene::camera_output::CameraOutput;
use rot_scene::camera_post::CameraPostProcessing;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::post_effects::{PostKind, PostValue, POST_FIELDS};
use rot_scene::post_volume::{overridable, PostOverrides, PostProcessVolume};
use rot_scene::PostProcess;

#[cfg(test)]
fn test_tick_id(path: &str) -> egui::Id {
    egui::Id::unique("post-override-tick").with(path)
}

/// The id of a value's Override checkbox in the last frame, for tests.
#[cfg(test)]
pub(in crate::scene_editor) fn test_tick(ctx: &egui::Context, path: &str) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(test_tick_id(path)))
}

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
        "motion_blur.strength" => Text::ScenePostMotionBlur,
        "motion_blur.quality" => Text::ScenePostMotionQuality,
        _ => Text::ScenePost,
    }
}

/// The label of a named value: a tonemapper or a motion blur quality.
fn choice_label(name: &str) -> Text {
    match name {
        "aces_fitted" => Text::ScenePostTmAces,
        "reinhard" => Text::ScenePostTmReinhard,
        "none" => Text::ScenePostTmNone,
        "low" => Text::PlayerQualityLow,
        "medium" => Text::PlayerQualityMedium,
        "high" => Text::PlayerQualityHigh,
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
    override_rows(
        ui,
        &mut volume.overrides,
        "post-volume",
        Text::PostVolumeOverrideHint,
    );
}

/// One row per value a volume or a camera may set, each with an Override
/// checkbox; unticked rows show the default, greyed out.
fn override_rows(ui: &mut egui::Ui, overrides: &mut PostOverrides, salt: &'static str, hint: Text) {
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
                let mut on = overrides.get(index).is_some();
                let tick = ui.checkbox(&mut on, "").on_hover_text(hint.plain());
                #[cfg(test)]
                ui.data_mut(|data| data.insert_temp(test_tick_id(&field.path()), tick.id));
                if tick.changed() {
                    overrides.set(index, on.then(|| (field.get)(&defaults)));
                    component_field::note(ui, Text::PostVolumeOverride);
                }
                let mut value = overrides
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| (field.get)(&defaults));
                let changed = ui
                    .add_enabled_ui(on, |ui| control(ui, field.kind, text, &mut value, id, salt))
                    .inner;
                if changed && on {
                    overrides.set(index, Some(value));
                }
            });
        });
    }
}

/// A Camera's Post-processing choice, and with Own the same override rows
/// a Post Process Volume shows. A render texture camera names the ticked
/// values it does not draw.
pub(in crate::scene_editor) fn camera_fields(
    ui: &mut egui::Ui,
    post: &mut CameraPostProcessing,
    output: Option<&CameraOutput>,
) {
    let mode = |post: &CameraPostProcessing| match post {
        CameraPostProcessing::Scene => Text::CameraPostScene,
        CameraPostProcessing::Off => Text::CameraPostOff,
        CameraPostProcessing::Own(_) => Text::CameraPostOwn,
    };
    let original = mode(post);
    let mut chosen = original;
    const CHOICE: &str = "camera-post-processing";
    ui_kit::property_row_with_label(ui, Text::ScenePost.plain(), |ui, label| {
        let focus = ComboFocus::capture(ui, CHOICE);
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt(CHOICE)
            .width(ui.available_width())
            .selected_text(chosen.plain())
            .show_ui(ui, |ui| {
                for choice in [
                    Text::CameraPostScene,
                    Text::CameraPostOff,
                    Text::CameraPostOwn,
                ] {
                    let item = ui.selectable_value(&mut chosen, choice, choice.plain());
                    #[cfg(test)]
                    component_field::remember_test_field(ui, choice, item.id);
                    picked |= item.clicked();
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::CameraPostHint.plain());
        focus.restore(ui, &response, picked);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::ScenePost, response.id);
    });
    if chosen != original {
        *post = match chosen {
            Text::CameraPostOff => CameraPostProcessing::Off,
            Text::CameraPostOwn => CameraPostProcessing::Own(PostOverrides::default()),
            _ => CameraPostProcessing::Scene,
        };
        component_field::note(ui, Text::ScenePost);
    }
    let CameraPostProcessing::Own(overrides) = post else {
        return;
    };
    if matches!(output, Some(CameraOutput::Texture { .. })) {
        let skipped: Vec<_> = overrides
            .iter()
            .filter(|(field, _)| {
                matches!(
                    field.group,
                    "color_lookup" | "film_grain" | "chromatic_aberration" | "motion_blur"
                )
            })
            .map(|(field, _)| label(&field.path()).plain())
            .collect();
        if !skipped.is_empty() {
            ui.label(
                egui::RichText::new(format!(
                    "{} {}",
                    Text::CameraPostFeedSkips.plain(),
                    skipped.join(", ")
                ))
                .color(ui.visuals().warn_fg_color),
            );
        }
    }
    override_rows(ui, overrides, "camera-post", Text::CameraPostOverrideHint);
}

/// A Camera's Post-processing, when an AI app replaces the camera without
/// naming it: kept, as an omitted Cast Shadows is.
pub(in crate::scene_editor) fn camera_post_to_keep(
    object: &ObjectNode,
    fields: &serde_json::Value,
) -> Option<(String, CameraPostProcessing)> {
    if fields.get("post_processing").is_some() || fields["type"] != "camera" {
        return None;
    }
    let id = fields["id"].as_str()?;
    object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Camera {
                post_processing, ..
            } if component.id == id && !post_processing.is_scene() => {
                Some((id.to_owned(), post_processing.clone()))
            }
            _ => None,
        })
}

pub(in crate::scene_editor) fn keep_camera_post(
    object: &mut ObjectNode,
    id: &str,
    post: CameraPostProcessing,
) {
    for component in &mut object.components {
        if let Component::Camera {
            post_processing, ..
        } = &mut component.kind
        {
            if component.id == id {
                *post_processing = post;
                return;
            }
        }
    }
}

/// The value's own control. Returns whether it changed.
fn control(
    ui: &mut egui::Ui,
    kind: PostKind,
    text: Text,
    value: &mut PostValue,
    label: egui::Id,
    salt: &'static str,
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
            egui::ComboBox::from_id_salt((salt, text.plain()))
                .selected_text(choice_label(chosen).plain())
                .show_ui(ui, |ui| {
                    for name in names {
                        if ui
                            .selectable_label(*chosen == *name, choice_label(name).plain())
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
