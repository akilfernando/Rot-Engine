//! Inspector rows for Two Bone IK: Target, Pole, Weight and Match Rotation.
//! The chain is the component's object and its two parents, so it has no row.
use super::{combo_focus::ComboFocus, component_field};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::ObjectNode;
use rot_scene::two_bone_ik::TwoBoneIk;

/// The id of a picker item in the last frame, for keyboard tests.
#[cfg(test)]
pub(super) fn test_item(ctx: &egui::Context, label: &str) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(egui::Id::unique("two-bone-ik-item").with(label)))
}

#[cfg(test)]
fn remember_item(ui: &egui::Ui, label: &str, id: egui::Id) {
    ui.data_mut(|data| data.insert_temp(egui::Id::unique("two-bone-ik-item").with(label), id));
}

/// The three bones: this object, its parent and its grandparent.
fn chain<'a>(owner: &'a str, objects: &'a [ObjectNode]) -> Vec<&'a str> {
    let mut bones = vec![owner];
    while bones.len() < 3 {
        let Some(parent) = objects
            .iter()
            .find(|object| object.id == bones[bones.len() - 1])
            .and_then(|object| object.parent.as_deref())
        else {
            break;
        };
        bones.push(parent);
    }
    bones
}

fn object_field(
    ui: &mut egui::Ui,
    label: Text,
    tip: Text,
    salt: &str,
    value: &mut Option<String>,
    choices: &[&ObjectNode],
) {
    let name = |id: Option<&str>| match id {
        None => Text::TwoBoneIkNone.plain().to_owned(),
        Some(id) => choices
            .iter()
            .find(|object| object.id == id)
            .map_or_else(|| id.to_owned(), |object| object.name.clone()),
    };
    ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        let focus = ComboFocus::capture(ui, salt);
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(name(value.as_deref()))
            .show_ui(ui, |ui| {
                let options =
                    std::iter::once(None).chain(choices.iter().map(|object| Some(&object.id)));
                for option in options {
                    let selected = value.as_ref() == option;
                    let shown = name(option.map(String::as_str));
                    let item = ui.selectable_label(selected, &shown);
                    #[cfg(test)]
                    remember_item(ui, &format!("{}/{shown}", label.plain()), item.id);
                    if item.clicked() {
                        if !selected {
                            component_field::note(ui, label);
                            *value = option.cloned();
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
}

/// Draw the rows. The draft changes in place; each change is one edit.
pub(super) fn fields(
    ui: &mut egui::Ui,
    ik: &mut TwoBoneIk,
    owner: &str,
    component_id: &str,
    objects: &[ObjectNode],
) {
    let bones = chain(owner, objects);
    let choices: Vec<_> = objects
        .iter()
        .filter(|object| !bones.contains(&object.id.as_str()))
        .collect();
    object_field(
        ui,
        Text::TwoBoneIkTarget,
        Text::TwoBoneIkTargetTip,
        &format!("two-bone-ik-target-{component_id}"),
        &mut ik.target,
        &choices,
    );
    object_field(
        ui,
        Text::TwoBoneIkPole,
        Text::TwoBoneIkPoleTip,
        &format!("two-bone-ik-pole-{component_id}"),
        &mut ik.pole,
        &choices,
    );
    ui_kit::property_row_with_label(ui, Text::TwoBoneIkWeight.plain(), |ui, row| {
        // Typing or a whole drag is one edit.
        component_field::number(ui, &mut ik.weight, Text::TwoBoneIkWeight, 0.01, 0.0..=1.0)
            .labelled_by(row)
            .on_hover_text(Text::TwoBoneIkWeightTip.plain());
    });
    let tick = ui
        .checkbox(&mut ik.match_rotation, Text::TwoBoneIkMatchRotation.plain())
        .on_hover_text(Text::TwoBoneIkMatchRotationTip.plain());
    if tick.changed() {
        component_field::note(ui, Text::TwoBoneIkMatchRotation);
    }
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::TwoBoneIkMatchRotation, tick.id);
    if bones.len() < 3 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            Text::TwoBoneIkNeedsChain.plain(),
        );
    } else {
        ui.weak(Text::TwoBoneIkPlayOnly.plain());
    }
}
