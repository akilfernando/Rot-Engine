//! Project Settings → Localization: the default and fallback languages and
//! the fonts for game text. They are kept in the project's Player profile, so
//! the build carries them to the player and `project_player_edit` sets them
//! from an AI app.
use super::super::component_player;
use super::{ComponentWorkspace, LocalizationSettings as Page};
use crate::scene_editor::combo_focus::ComboFocus;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::localization::direction::{reads_right_to_left, LanguageDirection};

impl ComponentWorkspace {
    /// Read the Player profile again the next time the page draws. Undo and
    /// Redo of a project file come here too, so the Game view's language
    /// preview reads the table and its fallback again.
    pub(crate) fn localization_player_changed(&mut self) {
        if let Some(page) = &mut self.localization_settings {
            page.player = None;
        }
        self.game_view.forget_language_table();
    }

    /// The project's default and fallback languages, or none set when the
    /// Player profile cannot be read.
    pub(crate) fn localization_languages(&self) -> rot_scene::localization::LocalizationSettings {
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
    if page.player.is_none() {
        let observed = workspace.observe_player_settings();
        page.font_files = observed
            .as_ref()
            .map(|observed| font_files(observed.project_root()))
            .unwrap_or_default();
        // Files may have changed too: load the Game view's fonts again.
        workspace.game_view.clear_project_fonts();
        page.player = Some(observed);
    }
    let problems = workspace.game_project_fonts().problems.clone();
    let Some(observed) = page.player.as_mut() else {
        return;
    };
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
        directions(ui, &languages, &mut next.directions);
        fonts(ui, &page.font_files, &problems, &mut next.fonts);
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

/// Which way each language reads, under a heading that starts closed: a
/// language's tag says it, so this is for a column with another name.
fn directions(
    ui: &mut egui::Ui,
    languages: &[String],
    set: &mut std::collections::BTreeMap<String, LanguageDirection>,
) {
    if languages.is_empty() {
        return;
    }
    let side = |right| {
        if right {
            Text::LocalizationRightToLeft.plain()
        } else {
            Text::LocalizationLeftToRight.plain()
        }
    };
    let heading = egui::CollapsingHeader::new(Text::LocalizationDirections.plain())
        .id_salt("localization-directions")
        .show(ui, |ui| {
            for language in languages {
                let automatic = Text::LocalizationDirectionAuto
                    .plain()
                    .replace("{direction}", side(reads_right_to_left(language)));
                let name = |choice| match choice {
                    LanguageDirection::Automatic => automatic.as_str(),
                    LanguageDirection::LeftToRight => side(false),
                    LanguageDirection::RightToLeft => side(true),
                };
                let current = set.get(language).copied().unwrap_or_default();
                let mut chosen = None;
                ui_kit::property_row_with_label(ui, language, |ui, label_id| {
                    let id = format!("localization-direction-{language}");
                    let focus = ComboFocus::capture(ui, &id);
                    let combo = egui::ComboBox::from_id_salt(&id)
                        .selected_text(name(current))
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for choice in [
                                LanguageDirection::Automatic,
                                LanguageDirection::LeftToRight,
                                LanguageDirection::RightToLeft,
                            ] {
                                let row = ui.selectable_label(current == choice, name(choice));
                                if row.clicked() {
                                    chosen = Some(choice);
                                    ui.close();
                                }
                            }
                        });
                    focus.restore(ui, &combo.response, chosen.is_some());
                    combo
                        .response
                        .labelled_by(label_id)
                        .on_hover_text(Text::LocalizationDirectionsHint.plain());
                });
                match chosen {
                    Some(LanguageDirection::Automatic) => {
                        set.remove(language);
                    }
                    Some(choice) => {
                        set.insert(language.clone(), choice);
                    }
                    None => {}
                }
            }
        });
    heading
        .header_response
        .on_hover_text(Text::LocalizationDirectionsHint.plain());
}

/// Font files under the project's Assets folder, by project-relative path.
/// Hidden entries and links are skipped, and the search is bounded.
pub(super) fn font_files(root: &std::path::Path) -> Vec<String> {
    const MAX_ENTRIES: usize = 20_000;
    let mut found = Vec::new();
    let mut seen = 0;
    let mut folders = vec![String::from("Assets")];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(root.join(&folder)) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                break;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = format!("{folder}/{name}");
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file() && rot_scene::localization::validate_font_path(&path).is_ok() {
                found.push(path);
            }
        }
    }
    found.sort_unstable();
    found
}

/// The ordered font list: each font with Move Up, Move Down and Remove, the
/// problem with it if it cannot be used, and a dropdown to add one.
fn fonts(ui: &mut egui::Ui, files: &[String], problems: &[String], list: &mut Vec<String>) {
    use rot_scene::localization::MAX_FONTS;
    let action = |ui: &mut egui::Ui, enabled: bool, glyph: &str, label: &str| {
        let response = ui
            .add_enabled(enabled, egui::Button::new(glyph).small())
            .on_hover_text(label);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
        response.clicked()
    };
    ui.label(Text::LocalizationGameFonts.plain())
        .on_hover_text(Text::LocalizationGameFontsHint.plain());
    let mut change = None;
    let count = list.len();
    for (index, path) in list.iter().enumerate() {
        let title = format!("{} {}", Text::LocalizationFont.plain(), index + 1);
        ui_kit::property_row_with_label(ui, &title, |ui, label| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let remove = Text::LocalizationFontRemove.plain().replace("{font}", path);
                if action(ui, true, "\u{00d7}", &remove) {
                    change = Some((index, None));
                }
                if action(
                    ui,
                    index + 1 < count,
                    "\u{2193}",
                    Text::ListMoveDown.plain(),
                ) {
                    change = Some((index, Some(index + 1)));
                }
                if action(ui, index > 0, "\u{2191}", Text::ListMoveUp.plain()) {
                    change = Some((index, Some(index - 1)));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(path.as_str()).truncate())
                        .labelled_by(label);
                });
            });
        });
        let named = format!("Font {path} ");
        for problem in problems
            .iter()
            .filter(|problem| problem.starts_with(&named))
        {
            ui_kit::status_warning(ui, problem);
        }
    }
    match change {
        Some((index, None)) => {
            list.remove(index);
        }
        Some((from, Some(to))) => list.swap(from, to),
        None => {}
    }
    let addable: Vec<&String> = files.iter().filter(|file| !list.contains(file)).collect();
    if list.len() >= MAX_FONTS {
        ui.weak(Text::LocalizationFontLimit.plain());
    } else if files.is_empty() {
        ui.weak(Text::LocalizationNoFontFiles.plain());
    } else if !addable.is_empty() {
        ui_kit::property_row_with_label(ui, Text::LocalizationAddFont.plain(), |ui, label_id| {
            let id = "localization-add-font";
            let focus = ComboFocus::capture(ui, id);
            let mut selected = false;
            let combo = egui::ComboBox::from_id_salt(id)
                .selected_text(Text::LocalizationChooseFont.plain())
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for file in &addable {
                        if ui.selectable_label(false, file.as_str()).clicked() {
                            selected = true;
                            list.push((*file).clone());
                            ui.close();
                        }
                    }
                });
            focus.restore(ui, &combo.response, selected);
            combo.response.labelled_by(label_id);
        });
    }
}
