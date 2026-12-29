//! Inspector rows for a Target Group: one section per member with its
//! object, Weight and Radius and a Remove button, then Add Member. Each
//! change is one edit and one Undo step. In Play the group's object stands
//! at the weighted centre of its members, so a camera can name it.
use super::{combo_focus::ComboFocus, component_field};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::ObjectNode;
use rot_scene::target_group::{GroupMember, TargetGroup, MAX_MEMBERS, MAX_RADIUS, MAX_WEIGHT};

/// The id of a picker item in the last frame, for keyboard tests.
#[cfg(test)]
pub(super) fn test_item(ctx: &egui::Context, label: &str) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(egui::Id::unique("target-group-item").with(label)))
}

#[cfg(test)]
fn remember_item(ui: &egui::Ui, label: &str, id: egui::Id) {
    ui.data_mut(|data| data.insert_temp(egui::Id::unique("target-group-item").with(label), id));
}

/// A member's object: any object but the group's own and the other members.
fn object_field(ui: &mut egui::Ui, salt: &str, value: &mut String, choices: &[&ObjectNode]) {
    let name = |id: &str| {
        choices
            .iter()
            .find(|object| object.id == id)
            .map_or_else(|| id.to_owned(), |object| object.name.clone())
    };
    let label = Text::TargetGroupObject;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        let focus = ComboFocus::capture(ui, salt);
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(name(value))
            .show_ui(ui, |ui| {
                for object in choices {
                    let selected = *value == object.id;
                    let item = ui.selectable_label(selected, &object.name);
                    #[cfg(test)]
                    remember_item(ui, &object.name, item.id);
                    if item.clicked() {
                        if !selected {
                            component_field::note(ui, label);
                            value.clone_from(&object.id);
                        }
                        picked = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(row)
            .on_hover_text(Text::TargetGroupObjectTip.plain());
        focus.restore(ui, &response, picked);
        #[cfg(test)]
        component_field::remember_test_field(ui, label, response.id);
    });
}

fn number(ui: &mut egui::Ui, label: Text, tip: Text, value: &mut f32, max: f32) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        component_field::number(ui, value, label, 0.05, 0.0..=max)
            .labelled_by(row)
            .on_hover_text(tip.plain());
    });
}

/// Draw the rows. The draft changes in place; each change is one edit.
pub(super) fn fields(
    ui: &mut egui::Ui,
    group: &mut TargetGroup,
    owner: &str,
    component_id: &str,
    objects: &[ObjectNode],
) {
    let count = group.members.len();
    let mut remove = None;
    for index in 0..count {
        let choices: Vec<&ObjectNode> = objects
            .iter()
            .filter(|object| {
                object.id != owner
                    && !group
                        .members
                        .iter()
                        .enumerate()
                        .any(|(other, member)| other != index && member.object == object.id)
            })
            .collect();
        let member = &mut group.members[index];
        let title = Text::TargetGroupMemberTitle
            .plain()
            .replace("{number}", &(index + 1).to_string());
        ui.push_id(("target-group-member", index), |ui| {
            egui::CollapsingHeader::new(title)
                .id_salt("member")
                .default_open(true)
                .show(ui, |ui| {
                    object_field(
                        ui,
                        &format!("target-group-object-{component_id}-{index}"),
                        &mut member.object,
                        &choices,
                    );
                    number(
                        ui,
                        Text::TargetGroupWeight,
                        Text::TargetGroupWeightTip,
                        &mut member.weight,
                        MAX_WEIGHT,
                    );
                    number(
                        ui,
                        Text::TargetGroupRadius,
                        Text::TargetGroupRadiusTip,
                        &mut member.radius,
                        MAX_RADIUS,
                    );
                    let response = ui
                        .button(Text::TargetGroupRemove.plain())
                        .on_hover_text(Text::TargetGroupRemoveTip.plain());
                    crate::editor_theme::paint_focus_ring(ui, &response);
                    #[cfg(test)]
                    component_field::remember_test_field(ui, Text::TargetGroupRemove, response.id);
                    if response.clicked() {
                        remove = Some(index);
                    }
                });
        });
    }
    if let Some(index) = remove {
        group.members.remove(index);
        component_field::note(ui, Text::TargetGroupRemove);
    }
    // The first object, in Hierarchy order, not yet in the group.
    let next = objects.iter().find(|object| {
        object.id != owner
            && !group
                .members
                .iter()
                .any(|member| member.object == object.id)
    });
    let response = ui
        .add_enabled(
            count < MAX_MEMBERS && next.is_some(),
            egui::Button::new(Text::TargetGroupAdd.plain()),
        )
        .on_hover_text(Text::TargetGroupAddTip.plain())
        .on_disabled_hover_text(Text::TargetGroupFull.plain());
    crate::editor_theme::paint_focus_ring(ui, &response);
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::TargetGroupAdd, response.id);
    if response.clicked() {
        if let Some(next) = next {
            group.members.push(GroupMember::new(next.id.clone()));
            component_field::note(ui, Text::TargetGroupAdd);
        }
    }
    ui.weak(Text::TargetGroupPlayOnly.plain());
}
