//! Inspector rows for a Camera Area: Size, Camera, Target or Target Tag,
//! Priority, Blend In and Blend Out. The box is drawn in the Scene view while
//! its object is selected (`component_markers.rs`).
use super::component_ai_controller::{tag_picker, Tags};
use super::{combo_focus::ComboFocus, component_field};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::camera_area::CameraArea;
use rot_scene::camera_output::CameraOutput;
use rot_scene::component_scene::{Component, ObjectNode};

/// The id of a picker item in the last frame, for keyboard tests.
#[cfg(test)]
pub(super) fn test_item(ctx: &egui::Context, label: &str) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(egui::Id::unique("camera-area-item").with(label)))
}

#[cfg(test)]
fn remember_item(ui: &egui::Ui, label: &str, id: egui::Id) {
    ui.data_mut(|data| data.insert_temp(egui::Id::unique("camera-area-item").with(label), id));
}

/// One picker row: `choices` are (value, shown name) after the empty choice.
#[allow(clippy::too_many_arguments)]
fn picker(
    ui: &mut egui::Ui,
    label: Text,
    tip: Text,
    salt: &str,
    empty: &str,
    value: &mut Option<String>,
    choices: &[(String, String)],
) -> bool {
    let name = |id: Option<&String>| match id {
        None => empty.to_owned(),
        Some(id) => choices
            .iter()
            .find(|(value, _)| value == id)
            .map_or_else(|| id.clone(), |(_, name)| name.clone()),
    };
    let mut changed = false;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        let focus = ComboFocus::capture(ui, salt);
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(name(value.as_ref()))
            .show_ui(ui, |ui| {
                let options =
                    std::iter::once(None).chain(choices.iter().map(|(value, _)| Some(value)));
                for option in options {
                    let selected = value.as_ref() == option;
                    let shown = name(option);
                    let item = ui.selectable_label(selected, &shown);
                    #[cfg(test)]
                    remember_item(ui, &format!("{}/{shown}", label.plain()), item.id);
                    if item.clicked() {
                        if !selected {
                            component_field::note(ui, label);
                            *value = option.cloned();
                            changed = true;
                        }
                        picked = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(row)
            .on_hover_text(tip.plain());
        focus.restore(ui, &response, picked);
        #[cfg(test)]
        component_field::remember_test_field(ui, label, response.id);
    });
    changed
}

fn seconds(ui: &mut egui::Ui, label: Text, tip: Text, value: &mut f32) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number(ui, value, label, 0.05, 0.0..=CameraArea::MAX_BLEND)
            .labelled_by(id)
            .on_hover_text(tip.plain());
    });
}

/// Draw the rows. The draft changes in place; each change is one edit.
pub(super) fn fields(
    ui: &mut egui::Ui,
    area: &mut CameraArea,
    owner: &str,
    component_id: &str,
    objects: &[ObjectNode],
) {
    use super::component_inspector::vector;
    vector(
        ui,
        Text::ComponentSize,
        &mut area.size,
        0.05,
        0.01..=CameraArea::MAX_SIZE,
    );
    // Cameras that can be the gameplay camera, named by their object.
    let cameras: Vec<_> = objects
        .iter()
        .flat_map(|object| {
            object
                .components
                .iter()
                .filter_map(|component| match &component.kind {
                    Component::Camera { output, .. }
                        if CameraOutput::is_primary(output.as_ref()) =>
                    {
                        Some((component.id.clone(), object.name.clone()))
                    }
                    _ => None,
                })
        })
        .collect();
    picker(
        ui,
        Text::CameraAreaCamera,
        Text::CameraAreaCameraHint,
        &format!("camera-area-camera-{component_id}"),
        Text::TwoBoneIkNone.plain(),
        &mut area.camera,
        &cameras,
    );
    let targets: Vec<_> = objects
        .iter()
        .filter(|object| object.id != owner)
        .map(|object| (object.id.clone(), object.name.clone()))
        .collect();
    if picker(
        ui,
        Text::CameraAreaTarget,
        Text::CameraAreaTargetHint,
        &format!("camera-area-target-{component_id}"),
        Text::CameraAreaByTag.plain(),
        &mut area.target,
        &targets,
    ) && area.target.is_some()
    {
        area.tag = None;
    }
    if area.target.is_none() {
        let mut tag = area.tag.clone().unwrap_or_default();
        tag_picker(ui, &mut tag, &Tags { objects, owner });
        area.tag = (!tag.is_empty()).then_some(tag);
    }
    ui_kit::property_row_with_label(ui, Text::CameraPriority.plain(), |ui, id| {
        component_field::number(
            ui,
            &mut area.priority,
            Text::CameraPriority,
            1.0,
            CameraArea::PRIORITY,
        )
        .labelled_by(id)
        .on_hover_text(Text::CameraAreaPriorityHint.plain());
    });
    seconds(
        ui,
        Text::CameraAreaBlendIn,
        Text::CameraAreaBlendInHint,
        &mut area.blend_in,
    );
    seconds(
        ui,
        Text::CameraAreaBlendOut,
        Text::CameraAreaBlendOutHint,
        &mut area.blend_out,
    );
    if area.camera.is_none() || (area.target.is_none() && area.tag.is_none()) {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            Text::CameraAreaIncomplete.plain(),
        );
    } else {
        ui.weak(Text::CameraAreaPlayOnly.plain());
    }
}
