//! Project Settings → Localization: the default and fallback languages. They
//! are kept in the project's Player profile, so the build carries them to the
//! player and `project_player_edit` sets them from an AI app.
use super::super::component_player;
use super::{ComponentWorkspace, LocalizationSettings as Page};
use crate::scene_editor::combo_focus::ComboFocus;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;

impl ComponentWorkspace {
    /// Read the Player profile again the next time the page draws.
    pub(crate) fn localization_player_changed(&mut self) {
        if let Some(page) = &mut self.localization_settings {
            page.player = None;
        }
    }

    /// The project's default and fallback languages, or none set when the
    /// Player profile cannot be read.
    pub(super) fn localization_languages(&self) -> rot_scene::localization::LocalizationSettings {
        self.observe_player_settings()
            .and_then(|observed| observed.raw_player_window())
            .map(|player| player.localization)
            .unwrap_or_default()
    }
}

pub(super) fn show(
    workspace: &mut ComponentWorkspace,
    ui: &mut egui::Ui,
    editable: bool,
    page: &mut Page,
) {
    let observed = page
        .player
        .get_or_insert_with(|| workspace.observe_player_settings());
    let observed = match observed {
        Ok(observed) => observed,
        Err(error) => {
            ui_kit::status_warning(ui, error);
            return;
        }
    };
    if !observed.player_settings_editable() {
        component_field::warn(ui, Text::PlayerRepairSettings);
        return;
    }
    let player = match observed.raw_player_window() {
        Ok(player) => player,
        Err(error) => {
            ui_kit::status_warning(ui, &error);
            return;
        }
    };
    let languages = page
        .file
        .as_ref()
        .map(|file| file.table.languages.clone())
        .unwrap_or_default();
    let mut next = player.localization.clone();
    ui.add_enabled_ui(editable, |ui| {
        language_row(
            ui,
            "localization-default-language",
            [
                Text::LocalizationDefaultLanguage,
                Text::LocalizationDefaultLanguageHint,
                Text::LocalizationFirstColumn,
            ],
            &languages,
            &mut next.default_language,
        );
        language_row(
            ui,
            "localization-fallback-language",
            [
                Text::LocalizationFallbackLanguage,
                Text::LocalizationFallbackLanguageHint,
                Text::LocalizationNoFallback,
            ],
            &languages,
            &mut next.fallback_language,
        );
    });
    if next == player.localization {
        return;
    }
    let mut changed = player;
    changed.localization = next;
    match component_player::publish(
        &mut workspace.session,
        observed,
        changed,
        Text::LocalizationPage,
    ) {
        Ok(_) => {
            page.error = None;
            workspace.player_settings_changed();
            page.player = None;
        }
        Err(error) => page.error = Some(error.to_string()),
    }
    ui.ctx().request_repaint();
}

/// A dropdown of the table's languages with one entry for "unset". A saved
/// name the table does not have stays shown, with a warning.
fn language_row(
    ui: &mut egui::Ui,
    id: &str,
    [label, hint, unset]: [Text; 3],
    languages: &[String],
    value: &mut Option<String>,
) {
    let missing = value.as_ref().is_some_and(|name| !languages.contains(name));
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let focus = ComboFocus::capture(ui, id);
        let mut selected = false;
        let shown = value.clone().unwrap_or_else(|| unset.plain().to_owned());
        let combo = egui::ComboBox::from_id_salt(id)
            .selected_text(shown)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(value.is_none(), unset.plain())
                    .clicked()
                {
                    selected = true;
                    *value = None;
                    ui.close();
                }
                for language in languages {
                    if ui
                        .selectable_label(value.as_ref() == Some(language), language)
                        .clicked()
                    {
                        selected = true;
                        *value = Some(language.clone());
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &combo.response, selected);
        combo
            .response
            .labelled_by(label_id)
            .on_hover_text(hint.plain());
    });
    if missing {
        ui_kit::status_warning(ui, Text::LocalizationLanguageMissing.plain());
    }
}
