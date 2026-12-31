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
use std::sync::Arc;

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
        "screen_reflections.enabled" => Text::ScenePostReflections,
        "screen_reflections.intensity" => Text::ScenePostReflectionIntensity,
        "screen_reflections.distance" => Text::ScenePostReflectionDistance,
        "screen_reflections.roughness_limit" => Text::ScenePostReflectionRoughness,
        "screen_reflections.thickness" => Text::ScenePostReflectionThickness,
        "screen_reflections.quality" => Text::ScenePostReflectionQuality,
        _ => Text::ScenePost,
    }
}

/// The label of a named value: a tonemapper or an effect's quality.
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
    shader_field(
        ui,
        volume.overrides.screen_color_mut(),
        "post-volume",
        Text::PostVolumeScreenColorHint,
    );
}

/// The shader a draft was started from, its text and the last refusal.
#[derive(Clone)]
struct ShaderDraft {
    base: Option<Arc<str>>,
    text: String,
    error: Option<String>,
}

/// A camera's or a volume's own Screen Color Shader: WGSL checked as Scene
/// Display checks it, set with Compile and Apply or Ctrl+Enter and removed
/// with Clear, each one Undo step. Escape discards the draft.
fn shader_field(ui: &mut egui::Ui, source: &mut Option<Arc<str>>, salt: &'static str, hint: Text) {
    use super::component_display::{shader_diagnostic_location, IDENTITY};
    let id = ui.make_persistent_id((salt, "screen-color-draft"));
    let fresh = |source: &Option<Arc<str>>| ShaderDraft {
        base: source.clone(),
        text: source.as_deref().unwrap_or(IDENTITY).to_owned(),
        error: None,
    };
    // An Undo or an AI edit replaces a draft started from another shader.
    let mut draft = ui
        .data(|data| data.get_temp::<ShaderDraft>(id))
        .filter(|draft| draft.base == *source)
        .unwrap_or_else(|| fresh(source));
    ui.separator();
    let header = egui::CollapsingHeader::new(Text::ScreenColorShader.plain())
        .id_salt((salt, "screen-color"))
        .default_open(source.is_some())
        .show(ui, |ui| {
            let field_id = ui.make_persistent_id((salt, "screen-color-source"));
            let apply_key = ui.memory(|memory| memory.has_focus(field_id))
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
            let label = ui.label(Text::ScreenColorSource.plain()).id;
            let field = ui
                .add(
                    egui::TextEdit::multiline(&mut draft.text)
                        .id(field_id)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(6),
                )
                .labelled_by(label)
                .on_hover_text(hint.plain());
            #[cfg(test)]
            component_field::remember_test_field(ui, Text::ScreenColorSource, field.id);
            if field.changed() {
                draft.error = None;
            }
            if field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                draft = fresh(source);
            }
            let mut apply = apply_key;
            let mut clear = false;
            ui.horizontal(|ui| {
                let button = ui_kit::button(ui, Text::ScreenColorApply.plain())
                    .on_hover_text(Text::ScreenColorApplyShortcut.plain());
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::ScreenColorApply, button.id);
                apply |= button.clicked();
                let button = ui
                    .add_enabled_ui(source.is_some(), |ui| {
                        ui_kit::button(ui, Text::ScreenColorClear.plain())
                            .on_hover_text(Text::ScreenColorClearHint.plain())
                    })
                    .inner;
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::ScreenColorClear, button.id);
                clear = button.clicked();
            });
            if apply {
                match rot_render::validate_screen_color(&draft.text) {
                    Ok(()) => {
                        *source = Some(Arc::from(draft.text.as_str()));
                        component_field::note(ui, Text::ScreenColorShader);
                        draft.base = source.clone();
                        draft.error = None;
                    }
                    Err(error) => draft.error = Some(error),
                }
            } else if clear {
                *source = None;
                component_field::note(ui, Text::ScreenColorShader);
                draft = fresh(source);
            }
            if let Some(error) = &draft.error {
                let first_line = error.lines().next().unwrap_or(error);
                let summary = shader_diagnostic_location(error).map(|(line, column)| {
                    let detail = first_line
                        .split_once(": ")
                        .map_or(first_line, |(_, detail)| detail);
                    Text::ScreenColorDiagnostic
                        .plain()
                        .replace("{line}", &line.to_string())
                        .replace("{column}", &column.to_string())
                        .replace("{detail}", detail)
                });
                ui_kit::status_warning(ui, summary.as_deref().unwrap_or(first_line))
                    .on_hover_text(error);
            }
        });
    let header = header.header_response.on_hover_text(hint.plain());
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::ScreenColorShader, header.id);
    #[cfg(not(test))]
    let _ = header;
    ui.data_mut(|data| data.insert_temp(id, draft));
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
        let mut skipped = skipped;
        if overrides.screen_color().is_some() {
            skipped.push(Text::ScreenColorShader.plain());
        }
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
    shader_field(
        ui,
        overrides.screen_color_mut(),
        "camera-post",
        Text::CameraScreenColorHint,
    );
}

/// The component ID and source of each camera's or volume's own Screen
/// Color Shader in `after` that `before` does not have.
pub(in crate::scene_editor) fn changed_shaders<'a>(
    before: &'a ObjectNode,
    after: &'a ObjectNode,
) -> impl Iterator<Item = (&'a str, &'a str)> {
    let shader =
        |component: &'a rot_scene::component_scene::ComponentInstance| match &component.kind {
            Component::Camera {
                post_processing: CameraPostProcessing::Own(own),
                ..
            } => own.screen_color(),
            Component::PostProcessVolume(volume) => volume.overrides.screen_color(),
            _ => None,
        };
    after.components.iter().filter_map(move |component| {
        let source = shader(component)?;
        let unchanged = before
            .components
            .iter()
            .any(|old| old.id == component.id && shader(old) == Some(source));
        (!unchanged).then_some((component.id.as_str(), source.as_ref()))
    })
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
