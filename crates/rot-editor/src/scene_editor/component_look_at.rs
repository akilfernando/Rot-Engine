//! Inspector rows for Look At: Target, Forward Axis, Weight, the two
//! limits, Turn Speed and Parent Share.
use super::{combo_focus::ComboFocus, component_field};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::ObjectNode;
use rot_scene::look_at::{BoneAxis, LookAt, MAX_SPEED};

/// The axis as the Forward Axis list names it.
pub(super) fn axis_label(axis: BoneAxis) -> Text {
    match axis {
        BoneAxis::X => Text::LookAtAxisX,
        BoneAxis::NegX => Text::LookAtAxisNegX,
        BoneAxis::Y => Text::LookAtAxisY,
        BoneAxis::NegY => Text::LookAtAxisNegY,
        BoneAxis::Z => Text::LookAtAxisZ,
        BoneAxis::NegZ => Text::LookAtAxisNegZ,
    }
}

fn axis_field(ui: &mut egui::Ui, value: &mut BoneAxis, salt: &str) {
    ui_kit::property_row_with_label(ui, Text::LookAtForwardAxis.plain(), |ui, row| {
        let focus = ComboFocus::capture(ui, salt);
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .selected_text(axis_label(*value).plain())
            .show_ui(ui, |ui| {
                for axis in BoneAxis::ALL {
                    let selected = *value == axis;
                    let item = ui.selectable_label(selected, axis_label(axis).plain());
                    #[cfg(test)]
                    super::component_two_bone_ik::remember_item(
                        ui,
                        &format!(
                            "{}/{}",
                            Text::LookAtForwardAxis.plain(),
                            axis_label(axis).plain()
                        ),
                        item.id,
                    );
                    if item.clicked() {
                        if !selected {
                            component_field::note(ui, Text::LookAtForwardAxis);
                            *value = axis;
                        }
                        picked = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(row)
            .on_hover_text(Text::LookAtForwardAxisTip.plain());
        focus.restore(ui, &response, picked);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::LookAtForwardAxis, response.id);
    });
}

/// Draw the rows. The draft changes in place; each change is one edit.
pub(super) fn fields(
    ui: &mut egui::Ui,
    look: &mut LookAt,
    owner: &str,
    component_id: &str,
    objects: &[ObjectNode],
) {
    let parent = objects
        .iter()
        .find(|object| object.id == owner)
        .and_then(|object| object.parent.as_deref());
    let choices: Vec<_> = objects
        .iter()
        .filter(|object| {
            object.id != owner && !(look.parent_share > 0.0 && Some(object.id.as_str()) == parent)
        })
        .collect();
    super::component_two_bone_ik::object_field(
        ui,
        Text::LookAtTarget,
        Text::LookAtTargetTip,
        &format!("look-at-target-{component_id}"),
        &mut look.target,
        &choices,
    );
    axis_field(
        ui,
        &mut look.forward_axis,
        &format!("look-at-axis-{component_id}"),
    );
    let rows = [
        (
            Text::LookAtWeight,
            Text::LookAtWeightTip,
            &mut look.weight,
            0.01,
            0.0..=1.0,
            "",
        ),
        (
            Text::LookAtLeftRight,
            Text::LookAtLeftRightTip,
            &mut look.left_right_limit,
            0.5,
            0.0..=180.0,
            "°",
        ),
        (
            Text::LookAtUpDown,
            Text::LookAtUpDownTip,
            &mut look.up_down_limit,
            0.5,
            0.0..=90.0,
            "°",
        ),
        (
            Text::LookAtSpeed,
            Text::LookAtSpeedTip,
            &mut look.speed,
            1.0,
            1.0..=MAX_SPEED,
            "°/s",
        ),
        (
            Text::LookAtParentShare,
            Text::LookAtParentShareTip,
            &mut look.parent_share,
            0.01,
            0.0..=1.0,
            "",
        ),
    ];
    for (label, tip, value, speed, range, suffix) in rows {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
            // Typing or a whole drag is one edit.
            component_field::number_with_suffix(ui, value, label, speed, range, suffix)
                .labelled_by(row)
                .on_hover_text(tip.plain());
        });
    }
    if look.parent_share > 0.0 && parent.is_none() {
        ui.colored_label(ui.visuals().warn_fg_color, Text::LookAtNeedsParent.plain());
    } else {
        ui.weak(Text::LookAtPlayOnly.plain());
    }
}
