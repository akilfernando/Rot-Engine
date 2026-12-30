//! The Game view's Language menu: Project Start, one column of the
//! project's `strings.csv`, or **Test: Long Text**. The stopped view's Canvas
//! shows the chosen column, as the game would start in it, and the next Play
//! starts in it over the saved choice. Test: Long Text shows the base
//! language's strings lengthened ([`pseudo`]) and reports the base language
//! to scripts. The choice lasts for the session and writes nothing to the
//! project, the table or the play save.
use super::*;
use rot_scene::game_ui::UiFrame;
use rot_scene::input::{ActionPrompts, InputDevice, SessionBindings};
use rot_scene::localization::{
    assets::{AssetChoices, LanguageAssets},
    direction::{right_to_left, LanguageDirection, TextDirection},
    pseudo,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A language's strings, its name, and whether it reads from right to left.
type Strings = (Arc<BTreeMap<String, String>>, Arc<str>, bool);

/// What the Language menu shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::scene_editor) enum PreviewChoice {
    #[default]
    ProjectStart,
    Language(String),
    /// The base language's strings, lengthened. Not a column.
    LongText,
}

#[derive(Default)]
pub(in crate::scene_editor) struct LanguagePreview {
    choice: PreviewChoice,
    /// The table as last read, with the chosen language's strings; read when
    /// first needed and again after the table or the Player profile changes.
    table: Option<PreviewTable>,
}

struct PreviewTable {
    table: Arc<rot_scene::localization::StringTable>,
    fallback: Option<String>,
    /// What Test: Long Text lengthens; `None` for a table with no columns.
    base: Option<String>,
    strings: Option<Strings>,
    /// Which way the project says its languages read.
    directions: BTreeMap<String, LanguageDirection>,
    /// The project's pictures and sounds by language, when it has any.
    assets: Option<Arc<LanguageAssets>>,
    /// What the chosen language uses from `assets`.
    choices: Option<Arc<AssetChoices>>,
}

impl GameView {
    /// Read the table and the fallback language again before the next use.
    pub(in crate::scene_editor) fn forget_language_table(&mut self) {
        self.language.table = None;
    }
}

impl ComponentWorkspace {
    /// Which way a Text starts in the previewed language; by its first letter
    /// while none is.
    pub(in crate::scene_editor) fn preview_text_direction(&mut self) -> TextDirection {
        match self.preview_strings() {
            Some((_, _, true)) => TextDirection::RightToLeft,
            Some(_) => TextDirection::LeftToRight,
            None => TextDirection::Automatic,
        }
    }

    /// The chosen preview column; `None` is Project Start or Test: Long Text.
    pub(in crate::scene_editor) fn preview_language(&self) -> Option<&str> {
        match &self.game_view.language.choice {
            PreviewChoice::Language(language) => Some(language),
            _ => None,
        }
    }

    pub(in crate::scene_editor) fn preview_choice(&self) -> &PreviewChoice {
        &self.game_view.language.choice
    }

    /// Choose the column the stopped Game view and the next Play show;
    /// `None` is Project Start.
    pub(in crate::scene_editor) fn set_preview_language(&mut self, choice: Option<String>) {
        self.set_preview_choice(
            choice.map_or(PreviewChoice::ProjectStart, PreviewChoice::Language),
        );
    }

    /// Choose what the stopped Game view and the next Play show.
    pub(in crate::scene_editor) fn set_preview_choice(&mut self, choice: PreviewChoice) {
        let preview = &mut self.game_view.language;
        if preview.choice != choice {
            preview.choice = choice;
            if let Some(table) = &mut preview.table {
                table.strings = None;
                table.choices = None;
            }
        }
        let long_text = self.game_view.language.choice == PreviewChoice::LongText;
        self.runtime
            .set_preview_language(self.preview_language().map(str::to_owned), long_text);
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
            let assets = self
                .startup_project
                .as_ref()
                .ok()
                .and_then(|project| project.read_language_assets().ok().flatten())
                .map(|(_, assets)| assets);
            let settings = self.localization_languages();
            let fallback = settings.fallback(&table.languages);
            let base = pseudo::base_language(&settings, &table.languages);
            let removed = match &self.game_view.language.choice {
                PreviewChoice::Language(choice) => !table.languages.contains(choice),
                PreviewChoice::LongText => table.languages.is_empty(),
                PreviewChoice::ProjectStart => false,
            };
            self.game_view.language.table = Some(PreviewTable {
                table,
                fallback,
                base,
                strings: None,
                directions: settings.directions,
                assets,
                choices: None,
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
    /// Edit Canvas and captures), own over fallback as Play starts with them,
    /// or the base language's lengthened; `None` for Project Start.
    pub(in crate::scene_editor) fn preview_strings(&mut self) -> Option<Strings> {
        self.preview_table();
        let preview = &mut self.game_view.language;
        let table = preview.table.as_mut()?;
        let directions = &table.directions;
        if table.strings.is_none() {
            table.strings = match &preview.choice {
                PreviewChoice::ProjectStart => None,
                PreviewChoice::Language(choice) => Some((
                    table.table.shown_strings(choice, table.fallback.as_deref()),
                    Arc::from(choice.as_str()),
                    right_to_left(directions, choice),
                )),
                PreviewChoice::LongText => table.base.as_deref().map(|base| {
                    let own = table.table.shown_strings(base, None);
                    (
                        Arc::new(pseudo::lengthen_all(&own)),
                        Arc::from(base),
                        right_to_left(directions, base),
                    )
                }),
            };
        }
        table.strings.clone()
    }

    /// The pictures the chosen language shows in a stopped view, as Play
    /// starts with them; `None` for Project Start, which shows the originals.
    pub(in crate::scene_editor) fn preview_assets(&mut self) -> Option<Arc<AssetChoices>> {
        self.preview_table();
        let preview = &mut self.game_view.language;
        let table = preview.table.as_mut()?;
        if table.choices.is_none() {
            let (language, fallback) = match &preview.choice {
                PreviewChoice::ProjectStart => return None,
                PreviewChoice::Language(choice) => (choice.as_str(), table.fallback.as_deref()),
                // As Play runs it: in the base language.
                PreviewChoice::LongText => (table.base.as_deref()?, table.fallback.as_deref()),
            };
            table.choices = Some(Arc::new(table.assets.as_ref()?.choices(language, fallback)));
        }
        table.choices.clone()
    }

    /// Give a stopped frame, such as a capture's, the preview language's
    /// strings and pictures. Placeholders and plural forms show as written, as Play shows
    /// a Text with no values.
    pub(in crate::scene_editor) fn preview_frame(&mut self, frame: &mut SceneDrawFrame) {
        if frame.ui().is_some() || frame.ui_world().is_some() {
            if let Some((strings, language, right_to_left)) = self.preview_strings() {
                frame.set_ui_strings((&strings, &language, right_to_left));
            }
        }
        frame.set_language_assets(self.preview_assets().as_ref());
        if let Some(prompts) = self.frame_prompts(frame) {
            frame.set_ui_prompts(&prompts);
        }
    }

    /// Show the Canvases in the world of a stopped Game view in the preview
    /// language, or as authored for Project Start.
    pub(in crate::scene_editor) fn preview_world_language(&mut self) {
        let shown = |(_, frame): &mut (u64, Result<SceneDrawFrame, _>)| {
            (frame.as_ref()).is_ok_and(|frame| frame.ui_world().is_some())
        };
        let Some((revision, Ok(mut frame))) = self.game_view.preview.take_if(shown) else {
            return;
        };
        let (strings, language, right_to_left) = self
            .preview_strings()
            .unwrap_or_else(|| (Arc::default(), Arc::from(""), false));
        frame.set_ui_strings((&strings, &language, right_to_left));
        if let Some(prompts) = self.frame_prompts(&frame) {
            frame.set_ui_prompts(&prompts);
        }
        self.game_view.preview = Some((revision, Ok(frame)));
    }

    /// [`Self::preview_prompts`] for the Canvas of a frame on screen and those
    /// in its world.
    pub(in crate::scene_editor) fn frame_prompts(
        &self,
        frame: &SceneDrawFrame,
    ) -> Option<Arc<ActionPrompts>> {
        let world = frame.ui_world().and_then(|world| {
            let mut canvases = (0..world.plan.canvases.len()).map(|index| world.ui(index));
            canvases.find(UiFrame::has_prompts)
        });
        let canvas = frame.ui().filter(|canvas| canvas.has_prompts());
        let canvas = canvas.or(world.as_ref()).or(frame.ui())?;
        Some(self.preview_prompts(canvas))
    }

    /// What a stopped Canvas's `{action:jump}` places show: the authored
    /// bindings on the keyboard and mouse, as Play starts.
    pub(in crate::scene_editor) fn preview_prompts(&self, canvas: &UiFrame) -> Arc<ActionPrompts> {
        if !canvas.has_prompts() {
            return Arc::default();
        }
        let prompts = ActionPrompts::new(
            &SessionBindings::new(self.input_action_map.clone()),
            InputDevice::Keyboard,
            self.runtime.input_settings().gamepad_labels,
            &|key| canvas.strings.get(key).cloned(),
        );
        // A stopped Canvas shows its Touch Only controls too.
        Arc::new(prompts.without_player())
    }
}

/// The Language menu, drawn only when the project has a table and disabled
/// during Play. Returns the new choice when one is made.
pub(super) fn choice_menu(
    ui: &mut egui::Ui,
    choice: &PreviewChoice,
    languages: &[String],
    enabled: bool,
) -> Option<PreviewChoice> {
    if languages.is_empty() {
        return None;
    }
    let project_start = Text::GameLanguageProjectStart.plain();
    let long_text = Text::GameLanguageLong.plain();
    let mut chosen = None;
    let combo = ui
        .add_enabled_ui(enabled, |ui| {
            egui::ComboBox::from_id_salt("game-language")
                .selected_text(match choice {
                    PreviewChoice::ProjectStart => project_start,
                    PreviewChoice::Language(language) => language,
                    PreviewChoice::LongText => long_text,
                })
                .height(480.0)
                .show_ui(ui, |ui| {
                    let mut item = |ui: &mut egui::Ui, item: PreviewChoice, label: &str| {
                        let response = ui.selectable_label(*choice == item, label);
                        if response.clicked() {
                            chosen = Some(item);
                        }
                        response
                    };
                    item(ui, PreviewChoice::ProjectStart, project_start);
                    ui.separator();
                    for language in languages {
                        item(ui, PreviewChoice::Language(language.clone()), language);
                    }
                    ui.separator();
                    item(ui, PreviewChoice::LongText, long_text)
                        .on_hover_text(Text::GameLanguageLongHint.plain());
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

/// The menu by column name alone; `None` is Project Start.
#[cfg(test)]
pub(super) fn menu(
    ui: &mut egui::Ui,
    choice: Option<&str>,
    languages: &[String],
    enabled: bool,
) -> Option<Option<String>> {
    let choice = choice.map_or(PreviewChoice::ProjectStart, |choice| {
        PreviewChoice::Language(choice.to_owned())
    });
    choice_menu(ui, &choice, languages, enabled).map(|chosen| match chosen {
        PreviewChoice::Language(language) => Some(language),
        _ => None,
    })
}

#[cfg(test)]
#[path = "game_language_tests.rs"]
mod tests;
