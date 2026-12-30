//! Explicit choices for a new game, an update from an older build, or a fork.
use super::super::project_startup::{GameIdentity, Observation};
use crate::{strings::Text, ui_kit};
use eframe::egui;

pub(super) fn show(
    ui: &mut egui::Ui,
    observed: &Observation,
    previous: &mut String,
    editable: bool,
) -> Option<Result<GameIdentity, String>> {
    let mut choice = None;
    let current = observed.game_identity();
    let label = match current {
        None => Text::GameIdUnset.plain().to_owned(),
        Some(GameIdentity::Id(id)) => id.clone(),
        Some(GameIdentity::LegacyName(name)) => {
            Text::GameIdUsingName.plain().replace("{name}", name)
        }
    };
    ui_kit::property_row(ui, Text::GameId.plain(), |ui| {
        ui.horizontal(|ui| {
            let button = if current.is_some() {
                Text::GameIdChange
            } else {
                Text::GameIdSet
            };
            let trigger = ui
                .add_enabled(editable, egui::Button::new(button.plain()))
                .on_disabled_hover_text(Text::StartupSaveFirst.plain());
            egui::Popup::menu(&trigger)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    if !editable {
                        ui.close();
                        return;
                    }
                    ui.set_max_width(340.0);
                    ui.set_min_width(278.0);
                    if current.is_some() {
                        ui.add(egui::Label::new(Text::GameIdUpdate.plain()).wrap());
                    }
                    ui.add(egui::Label::new(Text::GameIdExplanation.plain()).wrap());
                    if ui.button(Text::GameIdCreate.plain()).clicked() {
                        choice = Some(GameIdentity::fresh());
                        ui.close();
                    }
                    if current.is_none() {
                        ui.separator();
                        ui.add(egui::Label::new(Text::GameIdPreviousHint.plain()).wrap());
                        ui.add(egui::Label::new(Text::GameIdShared.plain()).wrap());
                        let title = ui.label(Text::GameIdPreviousName.plain());
                        let field = ui
                            .add(
                                egui::TextEdit::singleline(previous)
                                    .desired_width(f32::INFINITY)
                                    .char_limit(1024),
                            )
                            .labelled_by(title.id);
                        let submit = field.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter));
                        let keep = ui.add_enabled(
                            !previous.is_empty(),
                            egui::Button::new(Text::GameIdKeep.plain()),
                        );
                        if keep.clicked() || (submit && !previous.is_empty()) {
                            choice = Some(Ok(GameIdentity::LegacyName(previous.clone())));
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button(Text::ComponentCancel.plain()).clicked() {
                        ui.close();
                    }
                });
            ui.add(egui::Label::new(&label).truncate())
                .on_hover_text(&label);
        });
    });
    choice
}
