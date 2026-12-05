//! Author masked override layers on a placed Animator.
use super::{
    component_animator_motion::{clip_picker, option, picker, picker_with_hint, ClipChoice},
    component_field,
    component_inspector::sanitize_animator_name,
};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::ModelInfo;
use rot_scene::{
    AnimationBinding, AnimatorLayer, AnimatorLayerBlending, AnimatorParam, AnimatorStateMachine,
    MAX_ANIMATOR_LAYERS,
};
use std::collections::BTreeMap;

enum RowEdit {
    Swap(usize, usize),
    Remove(usize),
}

/// Edits the draft and reports whether its clip dependencies may have changed.
pub(super) fn fields(
    ui: &mut egui::Ui,
    component_id: &str,
    machine: &mut AnimatorStateMachine,
    binding: &AnimationBinding,
    model: Option<&ModelInfo>,
    clips: &[ClipChoice],
) -> bool {
    let mut clips_changed = false;
    egui::CollapsingHeader::new(format!(
        "{} ({})",
        Text::AnimatorLayers.plain(),
        machine.layers.len()
    ))
    .id_salt((component_id, "sm_layers"))
    .default_open(true)
    .show(ui, |ui| {
        let mut row_edit = None;
        let count = machine.layers.len();
        for (index, layer) in machine.layers.iter_mut().enumerate() {
            ui.push_id(("animator_layer", index), |ui| {
                ui.group(|ui| {
                    layer_name(ui, &mut layer.name);
                    if let Some(clip) = clip_picker(ui, &layer.clip, clips) {
                        layer.clip = clip.into();
                        component_field::note(ui, Text::Clip);
                        clips_changed = true;
                    }
                    mask_picker(ui, layer, binding, model);
                    ui_kit::property_row_with_label(
                        ui,
                        Text::AnimatorLayerWeight.plain(),
                        |ui, label| {
                            component_field::number(
                                ui,
                                &mut layer.weight,
                                Text::AnimatorLayerWeight,
                                0.01,
                                0.0..=1.0,
                            )
                            .labelled_by(label)
                        },
                    );
                    weight_parameter(ui, layer, &machine.parameters);
                    blending(ui, layer);
                    ui.horizontal_wrapped(|ui| {
                        if action_button(ui, Text::AnimatorLayerMoveUp, index > 0).clicked() {
                            row_edit = Some(RowEdit::Swap(index, index - 1));
                            component_field::note(ui, Text::AnimatorLayerMoveUp);
                        }
                        if action_button(ui, Text::AnimatorLayerMoveDown, index + 1 < count)
                            .clicked()
                        {
                            row_edit = Some(RowEdit::Swap(index, index + 1));
                            component_field::note(ui, Text::AnimatorLayerMoveDown);
                        }
                        if action_button(ui, Text::AnimatorRemoveLayer, true).clicked() {
                            row_edit = Some(RowEdit::Remove(index));
                            component_field::note(ui, Text::AnimatorRemoveLayer);
                        }
                    });
                });
            });
        }
        match row_edit {
            Some(RowEdit::Swap(index, target)) => machine.layers.swap(index, target),
            Some(RowEdit::Remove(index)) => {
                machine.layers.remove(index);
                clips_changed = true;
            }
            None => {}
        }

        let unavailable = if machine.layers.len() >= MAX_ANIMATOR_LAYERS {
            Some(Text::AnimatorLayerLimit)
        } else if binding.targets.is_empty() {
            Some(Text::AnimatorLayerNeedsTargets)
        } else if clips.is_empty() {
            Some(Text::AnimatorBlendNeedsClips)
        } else {
            None
        };
        let add = action_button(ui, Text::AnimatorAddLayer, unavailable.is_none());
        if let Some(reason) = unavailable {
            add.on_disabled_hover_text(reason.plain());
        } else if add.clicked() {
            let (_, clip, _) = clips
                .iter()
                .find(|(_, id, _)| id == &binding.clip)
                .unwrap_or(&clips[0]);
            let name = (1..)
                .map(|number| format!("Layer {number}"))
                .find(|name| !machine.layers.iter().any(|layer| layer.name == *name))
                .expect("a spare layer name");
            machine.layers.push(AnimatorLayer {
                name,
                clip: clip.clone(),
                mask_root: binding.targets.first_key_value().unwrap().0.clone(),
                weight: 1.0,
                weight_parameter: None,
                blending: Default::default(),
                reference_time: None,
            });
            component_field::note(ui, Text::AnimatorAddLayer);
            clips_changed = true;
        }
    });
    clips_changed
}

fn action_button(ui: &mut egui::Ui, text: Text, enabled: bool) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new(text.plain()).min_size(egui::vec2(
            ui_kit::tokens::MIN_HIT,
            ui_kit::tokens::CONTROL_HEIGHT,
        )),
    );
    #[cfg(test)]
    if enabled {
        component_field::remember_test_field(ui, text, response.id);
    }
    response
}

fn layer_name(ui: &mut egui::Ui, name: &mut String) {
    ui_kit::property_row_with_label(ui, Text::AnimatorLayerName.plain(), |ui, label| {
        let mut draft = name.clone();
        let width = ui.available_width();
        let response = component_field::text(ui, &mut draft, |edit| {
            edit.desired_width(width).clip_text(true)
        })
        .labelled_by(label);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::AnimatorLayerName, response.id);
        if draft != *name {
            let edited = sanitize_animator_name(&draft, name);
            if edited != *name {
                *name = edited;
                component_field::note(ui, Text::AnimatorLayerName);
            }
        }
        response
    });
}

fn mask_picker(
    ui: &mut egui::Ui,
    layer: &mut AnimatorLayer,
    binding: &AnimationBinding,
    model: Option<&ModelInfo>,
) {
    let title = |path: &str| {
        model
            .and_then(|model| model.nodes.get(path))
            .filter(|node| node.name != path)
            .map_or_else(|| path.to_owned(), |node| format!("{} · {path}", node.name))
    };
    let mut selection = None;
    picker(
        ui,
        "mask_root",
        Text::AnimatorLayerMaskRoot,
        &title(&layer.mask_root),
        |ui| {
            for path in binding.targets.keys() {
                if ui
                    .add(egui::Button::selectable(layer.mask_root == *path, title(path)).truncate())
                    .on_hover_text(path)
                    .clicked()
                {
                    selection = (layer.mask_root != *path).then_some(path);
                    ui.close();
                    return true;
                }
            }
            false
        },
    );
    if let Some(path) = selection {
        layer.mask_root.clone_from(path);
        component_field::note(ui, Text::AnimatorLayerMaskRoot);
    }
}

fn weight_parameter(
    ui: &mut egui::Ui,
    layer: &mut AnimatorLayer,
    parameters: &BTreeMap<String, AnimatorParam>,
) {
    let none = Text::AnimatorLayerConstantWeight.plain();
    let current = layer.weight_parameter.as_deref();
    let mut selection = current;
    picker_with_hint(
        ui,
        "weight_parameter",
        Text::AnimatorLayerWeightParameter,
        current.unwrap_or(none),
        Some(Text::AnimatorLayerWeightParameterTip),
        |ui| {
            if option(ui, current.is_none(), none) {
                selection = None;
                return true;
            }
            for (name, param) in parameters {
                let name = name.as_str();
                if matches!(param, AnimatorParam::Float { .. })
                    && option(ui, current == Some(name), name)
                {
                    selection = Some(name);
                    return true;
                }
            }
            false
        },
    );
    if selection != current {
        layer.weight_parameter = selection.map(str::to_owned);
        component_field::note(ui, Text::AnimatorLayerWeightParameter);
    }
}

/// Override or Additive, and an additive layer's reference time.
fn blending(ui: &mut egui::Ui, layer: &mut AnimatorLayer) {
    let label = |blending| match blending {
        AnimatorLayerBlending::Override => Text::AnimatorLayerOverride.plain(),
        AnimatorLayerBlending::Additive => Text::AnimatorLayerAdditive.plain(),
    };
    let mut selection = layer.blending;
    picker_with_hint(
        ui,
        "layer_blending",
        Text::AnimatorLayerBlending,
        label(layer.blending),
        Some(Text::AnimatorLayerBlendingTip),
        |ui| {
            for blending in [
                AnimatorLayerBlending::Override,
                AnimatorLayerBlending::Additive,
            ] {
                if option(ui, layer.blending == blending, label(blending)) {
                    selection = blending;
                    return true;
                }
            }
            false
        },
    );
    if selection != layer.blending {
        layer.blending = selection;
        layer.reference_time = None;
        component_field::note(ui, Text::AnimatorLayerBlending);
    }
    if layer.blending != AnimatorLayerBlending::Additive {
        return;
    }
    let mut seconds = layer.reference_time.unwrap_or(0.0);
    ui_kit::property_row_with_label(ui, Text::AnimatorLayerReferenceTime.plain(), |ui, label| {
        component_field::number(
            ui,
            &mut seconds,
            Text::AnimatorLayerReferenceTime,
            0.01,
            0.0..=f32::MAX,
        )
        .labelled_by(label)
        .on_hover_text(Text::AnimatorLayerReferenceTimeTip.plain())
    });
    // The first frame is the default and is not written.
    let next = (seconds > 0.0).then_some(seconds);
    if next != layer.reference_time {
        layer.reference_time = next;
        component_field::note(ui, Text::AnimatorLayerReferenceTime);
    }
}
