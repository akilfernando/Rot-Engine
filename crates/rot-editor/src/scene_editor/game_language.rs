//! The Game view's Language menu: Project Start or one column of the
//! project's `strings.csv`. The stopped view's Canvas shows the chosen
//! column, as the game would start in it, and the next Play starts in it
//! over the saved choice. The choice lasts for the session and writes
//! nothing to the project, the table or the play save.
use super::*;
use std::collections::BTreeMap;
use std::sync::Arc;

type Strings = (Arc<BTreeMap<String, String>>, Arc<str>);

#[derive(Default)]
pub(in crate::scene_editor) struct LanguagePreview {
    /// The chosen column; `None` is Project Start.
    choice: Option<String>,
    /// The table as last read, with the chosen language's strings; read when
    /// first needed and again after the table or the Player profile changes.
    table: Option<PreviewTable>,
}

struct PreviewTable {
    table: Arc<rot_scene::localization::StringTable>,
    fallback: Option<String>,
    strings: Option<Strings>,
}

impl GameView {
    /// Read the table and the fallback language again before the next use.
    pub(in crate::scene_editor) fn forget_language_table(&mut self) {
        self.language.table = None;
    }
}

impl ComponentWorkspace {
    /// The chosen preview language; `None` is Project Start.
    pub(in crate::scene_editor) fn preview_language(&self) -> Option<&str> {
        self.game_view.language.choice.as_deref()
    }

    /// Choose the language the stopped Game view and the next Play show.
    pub(in crate::scene_editor) fn set_preview_language(&mut self, choice: Option<String>) {
        let preview = &mut self.game_view.language;
        if preview.choice != choice {
            preview.choice = choice;
            if let Some(table) = &mut preview.table {
                table.strings = None;
            }
        }
        self.runtime
            .set_preview_language(self.game_view.language.choice.clone());
    }

    /// The table's columns, read once; empty when the project has no table
    /// or it cannot be read. A chosen column that is gone is Project Start.
    fn preview_table(&mut self) -> &PreviewTable {
        if self.game_view.language.table.is_none() {
            let table = self
                .startup_project
                .as_ref()
                .ok()
                .and_then(|project| project.read_strings().ok().flatten())
                .map(|(_, table)| table)
                .unwrap_or_default();
            let fallback = self.localization_languages().fallback(&table.languages);
            let removed = self
                .game_view
                .language
                .choice
                .as_ref()
                .is_some_and(|choice| !table.languages.contains(choice));
            self.game_view.language.table = Some(PreviewTable {
                table,
                fallback,
                strings: None,
            });
            if removed {
                self.set_preview_language(None);
            }
        }
        self.game_view.language.table.as_ref().unwrap()
    }

    /// The project's languages for the Language menu.
    pub(in crate::scene_editor) fn preview_languages(&mut self) -> Vec<String> {
        self.preview_table().table.languages.clone()
    }

    /// The chosen language's strings for a stopped Canvas (the Game view,
    /// Edit Canvas and captures), own over fallback as Play starts with them;
    /// `None` for Project Start.
    pub(in crate::scene_editor) fn preview_strings(&mut self) -> Option<Strings> {
        self.preview_table();
        let preview = &mut self.game_view.language;
        let choice = preview.choice.as_deref()?;
        let table = preview.table.as_mut()?;
        Some(
            table
                .strings
                .get_or_insert_with(|| {
                    (
                        table.table.shown_strings(choice, table.fallback.as_deref()),
                        Arc::from(choice),
                    )
                })
                .clone(),
        )
    }

    /// Give a stopped frame, such as a capture's, the preview language's
    /// strings. Placeholders and plural forms show as written, as Play shows
    /// a Text with no values.
    pub(in crate::scene_editor) fn preview_frame(&mut self, frame: &mut SceneDrawFrame) {
        if frame.ui().is_some() {
            if let Some((strings, language)) = self.preview_strings() {
                frame.set_ui_strings((&strings, &language));
            }
        }
    }
}

/// The Language menu, drawn only when the project has a table and disabled
/// during Play. Returns the new choice when one is made.
pub(super) fn menu(
    ui: &mut egui::Ui,
    choice: Option<&str>,
    languages: &[String],
    enabled: bool,
) -> Option<Option<String>> {
    if languages.is_empty() {
        return None;
    }
    let project_start = Text::GameLanguageProjectStart.plain();
    let mut chosen = None;
    let combo = ui
        .add_enabled_ui(enabled, |ui| {
            egui::ComboBox::from_id_salt("game-language")
                .selected_text(choice.unwrap_or(project_start))
                .height(480.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(choice.is_none(), project_start)
                        .clicked()
                    {
                        chosen = Some(None);
                    }
                    ui.separator();
                    for language in languages {
                        if ui
                            .selectable_label(choice == Some(language.as_str()), language)
                            .clicked()
                        {
                            chosen = Some(Some(language.clone()));
                        }
                    }
                    if chosen.is_some() {
                        ui.close();
                        ui.ctx().request_repaint();
                    }
                })
        })
        .inner;
    let response = combo
        .response
        .on_hover_text(Text::GameLanguageHint.plain())
        .on_disabled_hover_text(Text::GameLanguageStopPlay.plain());
    editor_theme::paint_focus_ring(ui, &response);
    chosen
}

#[cfg(test)]
#[path = "game_language_tests.rs"]
mod tests;
