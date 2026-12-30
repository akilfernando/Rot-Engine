//! Project localization authoring shared by Project Settings and MCP.
use super::super::project_startup::{ProjectDirectory, StringsFile, STRINGS_CHANGED};
use super::{component_field, component_text_preview, ComponentWorkspace};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    component_scene::{ProjectFileEdit, ProjectStringsEdit},
    game_ui::{MAX_UI_KEY_BYTES, MAX_UI_TEXT_BYTES},
    localization::{
        direction::{right_to_left, TextDirection},
        StringTable, StringTableEdit, MAX_FILE_BYTES, MAX_LANGUAGE_BYTES, STRINGS_FILE,
    },
    SceneError,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{ops::Bound, sync::Arc};

const MAX_KEY_PAGE: usize = 64;

#[path = "component_localization_assets.rs"]
mod assets;
#[path = "component_localization_check.rs"]
mod check;
#[path = "component_localization_languages.rs"]
mod languages;
pub(super) use check::LocalizationCheck;

struct StringsSnapshot {
    bytes: Option<Arc<[u8]>>,
    table: Arc<StringTable>,
}

impl StringsSnapshot {
    fn new(file: Option<StringsFile>) -> Self {
        let (bytes, table) = file.map_or_else(
            || (None, Arc::default()),
            |(bytes, table)| (Some(bytes), table),
        );
        Self { bytes, table }
    }

    fn identity(&self) -> String {
        self.bytes.as_deref().map_or_else(
            || "missing".into(),
            |bytes| format!("{:x}", Sha256::digest(bytes)),
        )
    }
}

pub(super) struct LocalizationSettings {
    file: Result<StringsSnapshot, String>,
    keys: Vec<String>,
    selected: Option<String>,
    search: String,
    adding: Option<AddField>,
    error: Option<String>,
    /// The Player profile holding the default and fallback languages.
    player: Option<Result<super::super::project_startup::Observation, String>>,
    /// Font files under Assets, found when the Player profile is read.
    font_files: Vec<String>,
    /// The Check list shows in place of the table.
    checking: bool,
    /// Pictures and Sounds shows in place of the table.
    showing_assets: bool,
    assets: assets::AssetsPage,
    /// The translation cell to focus once, chosen from the Check list.
    focus_language: Option<String>,
}

#[derive(Clone, Copy)]
enum AddField {
    Language,
    Key,
}

impl LocalizationSettings {
    fn set_file(&mut self, file: Result<StringsSnapshot, String>) {
        self.file = file;
        if let Ok(file) = &self.file {
            if self
                .selected
                .as_ref()
                .is_none_or(|key| !file.table.rows.contains_key(key))
            {
                self.selected = file.table.rows.keys().next().cloned();
            }
        }
        self.rebuild_keys();
        self.error = None;
    }

    /// Show a key's translations, from a Check row, focusing one cell.
    fn show_key(&mut self, key: String, language: Option<String>) {
        self.checking = false;
        self.search.clear();
        self.selected = Some(key);
        self.focus_language = language;
        self.rebuild_keys();
    }

    /// Show an original in Pictures and Sounds, from a Check row.
    fn show_asset(&mut self, asset: String) {
        self.checking = false;
        self.showing_assets = true;
        self.assets.select(asset);
    }

    fn rebuild_keys(&mut self) {
        self.keys.clear();
        if let Ok(file) = &self.file {
            let search = self.search.to_lowercase();
            self.keys.extend(
                file.table
                    .rows
                    .keys()
                    .filter(|key| search.is_empty() || key.to_lowercase().contains(&search))
                    .cloned(),
            );
        }
    }
}

impl ComponentWorkspace {
    fn localization_project(&self) -> Result<&ProjectDirectory, String> {
        self.startup_project.as_ref().map_err(Clone::clone)
    }

    fn read_localization(&self) -> Result<StringsSnapshot, String> {
        self.localization_project()?
            .read_strings()
            .map(StringsSnapshot::new)
    }

    pub(super) fn refresh_localization_settings(&mut self) {
        if let Some(mut settings) = self.localization_settings.take() {
            settings.set_file(self.read_localization());
            settings.player = None;
            settings.assets.forget();
            self.localization_settings = Some(settings);
        }
        self.game_view.forget_language_table();
        self.localization_check.forget_assets();
    }

    fn publish_localization(
        &mut self,
        observed: &StringsSnapshot,
        edit: StringTableEdit,
    ) -> Result<Option<StringsSnapshot>, (&'static str, String)> {
        if !self.input_action_editable() {
            return Err(("play_active", Text::LocalizationStopPlay.plain().into()));
        }
        let project = self
            .localization_project()
            .map_err(|error| ("localization_unavailable", error))?
            .clone();
        let mut table = (*observed.table).clone();
        let changed = edit
            .apply(&mut table)
            .map_err(|error| ("invalid_arguments", error))?;
        let after = if changed {
            let bytes = table.to_csv().into_bytes();
            if bytes.len() > MAX_FILE_BYTES {
                return Err((
                    "invalid_arguments",
                    format!("{STRINGS_FILE} exceeds the 4 MiB size limit."),
                ));
            }
            Some(Arc::from(bytes))
        } else {
            observed.bytes.clone()
        };
        let edit = ProjectStringsEdit {
            before: observed.bytes.clone(),
            after: after.clone(),
        };
        let mut failure = None;
        let mut publish = || {
            project.replace_strings(&edit).map_err(|error| {
                failure = Some(if error == STRINGS_CHANGED {
                    "stale_string_table"
                } else {
                    "localization_unavailable"
                });
                SceneError::Invalid(error)
            })
        };
        if changed {
            self.session
                .edit_project_file(
                    self.session.revision(),
                    Text::LocalizationPage.plain(),
                    ProjectFileEdit::Strings(edit.clone()),
                    publish,
                )
                .map(|_| ())
        } else {
            publish()
        }
        .map_err(|error| (failure.unwrap_or("invalid_arguments"), error.to_string()))?;
        if changed {
            self.game_view.forget_language_table();
        }
        Ok(changed.then(|| StringsSnapshot {
            bytes: after,
            table: Arc::new(table),
        }))
    }

    pub(super) fn inspect_project_localization(
        &mut self,
        args: &Value,
    ) -> Result<Value, (&'static str, String)> {
        let invalid = || {
            (
                "invalid_arguments",
                "Invalid localization inspection.".into(),
            )
        };
        let map = args.as_object().ok_or_else(invalid)?;
        if map.keys().any(|key| {
            !matches!(
                key.as_str(),
                "after_key" | "limit" | "key" | "language" | "check"
            )
        }) {
            return Err(invalid());
        }
        let bounded = |field: &str, max| {
            map.get(field)
                .map(|value| {
                    value
                        .as_str()
                        .filter(|text| !text.is_empty() && text.len() <= max)
                        .ok_or_else(invalid)
                })
                .transpose()
        };
        let key = bounded("key", MAX_UI_KEY_BYTES)?;
        let language = bounded("language", MAX_LANGUAGE_BYTES)?;
        let after = bounded("after_key", MAX_UI_KEY_BYTES)?;
        let limit = map
            .get("limit")
            .map_or(Some(MAX_KEY_PAGE), |value| {
                usize::try_from(value.as_u64()?)
                    .ok()
                    .filter(|limit| (1..=MAX_KEY_PAGE).contains(limit))
            })
            .ok_or_else(invalid)?;
        let check = map
            .get("check")
            .map(|value| {
                value
                    .as_u64()
                    .and_then(|offset| usize::try_from(offset).ok())
            })
            .map(|offset| offset.ok_or_else(invalid))
            .transpose()?;
        if key.is_some() && (after.is_some() || map.contains_key("limit"))
            || key.is_none() && language.is_some()
            || check.is_some() && (key.is_some() || after.is_some())
        {
            return Err(invalid());
        }

        let observed = self
            .read_localization()
            .map_err(|error| ("localization_unavailable", error))?;
        let table = &observed.table;
        let languages = self.localization_languages();
        let none: &[&str] = &[];
        let mut result = json!({
            "present": observed.bytes.is_some(),
            "table_identity": observed.identity(),
            "languages": table.languages,
            "default_language": languages.start_language(&table.languages, none),
            "fallback_language": languages.fallback(&table.languages),
            "fonts": languages.fonts,
            // The Game view's Language menu; null is Project Start.
            "preview_language": self
                .preview_language()
                .filter(|choice| table.languages.iter().any(|name| name == choice)),
            // Test: Long Text, which is not a column.
            "preview_long_text": *self.preview_choice() == super::component_game::PreviewChoice::LongText,
        });
        if let Some(offset) = check {
            let table = observed.table.clone();
            result["check"] = self.inspect_localization_check(&table, offset, limit);
        } else if let Some(key) = key {
            let cells = table.rows.get(key).ok_or_else(|| {
                (
                    "localization_key_missing",
                    format!("Key {key:?} does not exist."),
                )
            })?;
            result["key"] = json!(key);
            if let Some(language) = language {
                let column = table
                    .languages
                    .iter()
                    .position(|name| name == language)
                    .ok_or_else(|| {
                        (
                            "localization_language_missing",
                            format!("Language {language:?} does not exist."),
                        )
                    })?;
                result["language"] = json!(language);
                result["text"] = json!(cells[column]);
            } else {
                result["translated_languages"] = json!(table
                    .languages
                    .iter()
                    .zip(cells)
                    .filter_map(|(name, text)| (!text.is_empty()).then_some(name))
                    .collect::<Vec<_>>());
            }
        } else {
            let start = after.map_or(Bound::Unbounded, Bound::Excluded);
            let mut keys = table.rows.range::<str, _>((start, Bound::Unbounded));
            let page: Vec<_> = keys.by_ref().take(limit).map(|(key, _)| key).collect();
            result["next_after_key"] = json!(keys.next().and_then(|_| page.last()));
            result["keys"] = json!(page);
            result["total_keys"] = json!(table.rows.len());
        }
        Ok(result)
    }

    pub(super) fn edit_project_localization(
        &mut self,
        expected: &str,
        edit: StringTableEdit,
    ) -> Result<Value, (&'static str, String)> {
        if !self.input_action_editable() {
            return Err(("play_active", Text::LocalizationStopPlay.plain().into()));
        }
        let observed = self
            .read_localization()
            .map_err(|error| ("localization_unavailable", error))?;
        if observed.identity() != expected {
            return Err(("stale_string_table", STRINGS_CHANGED.into()));
        }
        let updated = self.publish_localization(&observed, edit)?;
        let changed = updated.is_some();
        let current = updated.unwrap_or(observed);
        let result = json!({"changed": changed, "table_identity": current.identity()});
        if changed {
            if let Some(settings) = &mut self.localization_settings {
                settings.set_file(Ok(current));
            }
        }
        Ok(result)
    }

    pub(super) fn show_localization_settings(&mut self, ui: &mut egui::Ui, editable: bool) {
        let mut settings = self.localization_settings.take().unwrap_or_else(|| {
            let mut settings = LocalizationSettings {
                file: Ok(StringsSnapshot::new(None)),
                keys: Vec::new(),
                selected: None,
                search: String::new(),
                adding: None,
                error: None,
                player: None,
                font_files: Vec::new(),
                checking: false,
                showing_assets: false,
                assets: Default::default(),
                focus_language: None,
            };
            settings.set_file(self.read_localization());
            settings
        });

        languages::show(self, ui, editable, &mut settings);
        let fonts = self.game_project_fonts().fonts.clone();
        component_text_preview::set_fonts(ui.ctx(), fonts, TextDirection::Automatic);
        let (refresh, edit) = settings.show(ui, editable);
        if settings.checking && settings.file.is_ok() {
            ui.separator();
            self.show_localization_check(ui, &mut settings);
        } else if settings.showing_assets && settings.file.is_ok() {
            ui.separator();
            self.show_localized_assets(ui, editable, &mut settings);
        }
        if refresh && edit.is_none() {
            settings.set_file(self.read_localization());
            settings.player = None;
            settings.assets.forget();
            self.game_view.forget_language_table();
            self.localization_check.forget_assets();
        }
        if let Some(edit) = edit {
            let key = match &edit {
                StringTableEdit::AddKey { key } => Some(key.clone()),
                _ => None,
            };
            if let Ok(observed) = &settings.file {
                match self.publish_localization(observed, edit) {
                    Ok(updated) => {
                        if let Some(updated) = updated {
                            if key.is_some() {
                                settings.selected = key;
                                settings.search.clear();
                            }
                            settings.set_file(Ok(updated));
                        }
                        settings.error = None;
                    }
                    Err((_, error)) => settings.error = Some(error),
                }
            }
        }
        self.localization_settings = Some(settings);
    }
}

impl LocalizationSettings {
    fn show(&mut self, ui: &mut egui::Ui, editable: bool) -> (bool, Option<StringTableEdit>) {
        let mut edit = None;
        let mut focus_add = false;
        let has_language = self
            .file
            .as_ref()
            .is_ok_and(|file| !file.table.languages.is_empty());
        let refresh = ui
            .horizontal_wrapped(|ui| {
                ui.add_enabled_ui(editable && self.file.is_ok(), |ui| {
                    if localization_button(ui, Text::LocalizationAddLanguage).clicked() {
                        self.adding = Some(AddField::Language);
                        focus_add = true;
                    }
                    ui.add_enabled_ui(has_language, |ui| {
                        if localization_button(ui, Text::LocalizationAddKey).clicked() {
                            self.adding = Some(AddField::Key);
                            focus_add = true;
                        }
                    });
                });
                let refresh = localization_button(ui, Text::LocalizationRefresh).clicked();
                let check = ui
                    .selectable_label(self.checking, Text::LocalizationCheck.plain())
                    .on_hover_text(Text::LocalizationCheckHint.plain());
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::LocalizationCheck, check.id);
                if check.clicked() {
                    self.checking = !self.checking;
                    self.showing_assets = false;
                }
                let assets = ui
                    .selectable_label(self.showing_assets, Text::LocalizedAssets.plain())
                    .on_hover_text(Text::LocalizedAssetsHint.plain());
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::LocalizedAssets, assets.id);
                if assets.clicked() {
                    self.showing_assets = !self.showing_assets;
                    self.checking = false;
                }
                refresh
            })
            .inner;

        if !editable {
            ui.weak(Text::LocalizationStopPlay.plain());
        }
        let error = self.error.as_ref().or_else(|| self.file.as_ref().err());
        if let Some(error) = error {
            ui_kit::status_warning(ui, error);
        }
        if let Some(adding) = self.adding.filter(|_| editable) {
            let (label, max) = match adding {
                AddField::Language => (Text::LocalizationLanguageName, MAX_LANGUAGE_BYTES),
                AddField::Key => (Text::LocalizationKey, MAX_UI_KEY_BYTES),
            };
            let id = ui.make_persistent_id(("add-localization", label.plain()));
            let mut value = String::new();
            let response = ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
                component_field::text_with_id(ui, id, &mut value, |field| {
                    field
                        .desired_width(f32::INFINITY)
                        .char_limit(max)
                        .hint_text(label.plain())
                })
                .labelled_by(label_id)
                .on_hover_text(Text::LocalizationSubmitHint.plain())
            });
            if focus_add {
                // A keyboard-activated Add button shares this frame's Enter
                // event with the new field. Focus it after that field draws.
                response.request_focus();
            }
            #[cfg(test)]
            component_field::remember_test_field(ui, label, response.id);
            if !focus_add && response.lost_focus() {
                self.adding = None;
                if !value.is_empty() {
                    edit = Some(match adding {
                        AddField::Language => StringTableEdit::AddLanguage { language: value },
                        AddField::Key => StringTableEdit::AddKey { key: value },
                    });
                }
            }
        }
        if self.checking || self.showing_assets {
            return (refresh, edit);
        }
        if let Ok(file) = &self.file {
            if !has_language {
                ui.weak(Text::LocalizationNoLanguages.plain());
            } else if file.table.rows.is_empty() {
                ui.weak(Text::LocalizationNoKeys.plain());
            } else {
                self.show_table(ui, editable, &mut edit);
            }
        }
        (refresh, edit)
    }

    fn show_table(
        &mut self,
        ui: &mut egui::Ui,
        editable: bool,
        edit: &mut Option<StringTableEdit>,
    ) {
        ui.separator();
        let list_width = (ui.available_width() * 0.30).clamp(100.0, 165.0);
        let height = ui.available_height();
        let mut selected = None;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(list_width);
                let search = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(Text::LocalizationSearch.plain())
                            .desired_width(list_width)
                            .char_limit(MAX_UI_KEY_BYTES),
                    )
                    .on_hover_text(Text::LocalizationSearch.plain());
                if search.changed() {
                    self.rebuild_keys();
                }
                if self.keys.is_empty() {
                    ui.weak(Text::LocalizationNoResults.plain());
                }
                egui::ScrollArea::vertical()
                    .id_salt("localization-keys")
                    .max_height(
                        (height - search.rect.height() - ui.spacing().item_spacing.y).max(32.0),
                    )
                    .show_rows(
                        ui,
                        ui_kit::tokens::CONTROL_HEIGHT,
                        self.keys.len(),
                        |ui, rows| {
                            for key in &self.keys[rows] {
                                ui.push_id(key, |ui| {
                                    let response = ui
                                        .add(
                                            egui::Button::selectable(
                                                self.selected.as_ref() == Some(key),
                                                key,
                                            )
                                            .truncate()
                                            .min_size(
                                                egui::vec2(
                                                    list_width,
                                                    ui_kit::tokens::CONTROL_HEIGHT,
                                                ),
                                            ),
                                        )
                                        .on_hover_text(key);
                                    if response.clicked() {
                                        selected = Some(key.clone());
                                    }
                                });
                            }
                            crate::focus::scroll_focus_into_view(ui);
                        },
                    );
            });
            ui.separator();
            ui.vertical(|ui| {
                egui::ScrollArea::vertical()
                    .id_salt("localization-translations")
                    .max_height(height)
                    .show(ui, |ui| {
                        let focus = self.focus_language.take();
                        self.show_translations(ui, editable, edit, focus.as_deref());
                        crate::focus::scroll_focus_into_view(ui);
                    });
            });
        });
        if selected.is_some() {
            self.selected = selected;
        }
    }

    /// Which way the table's texts in a language start, as in the game.
    fn direction(&self, language: &str) -> TextDirection {
        let directions = match &self.player {
            Some(Ok(observed)) => observed.raw_player_window().ok(),
            _ => None,
        }
        .map(|player| player.localization.directions)
        .unwrap_or_default();
        if right_to_left(&directions, language) {
            TextDirection::RightToLeft
        } else {
            TextDirection::LeftToRight
        }
    }

    fn show_translations(
        &self,
        ui: &mut egui::Ui,
        editable: bool,
        edit: &mut Option<StringTableEdit>,
        focus: Option<&str>,
    ) {
        let (Ok(file), Some(key)) = (&self.file, &self.selected) else {
            return;
        };
        let Some(cells) = file.table.rows.get(key) else {
            return;
        };
        ui.add(egui::Label::new(egui::RichText::new(key).strong()).truncate())
            .on_hover_text(key);
        ui.add_enabled_ui(editable, |ui| {
            for (language, current) in file.table.languages.iter().zip(cells) {
                let id = ui.make_persistent_id(("localization-cell", key, language));
                let direction = self.direction(language);
                let clear_width = 44.0;
                ui_kit::property_row_with_label(ui, language, |ui, label| {
                    let mut value = current.clone();
                    let width = (ui.available_width() - clear_width - ui.spacing().item_spacing.x)
                        .max(20.0);
                    let right_to_left = direction == TextDirection::RightToLeft;
                    let font = component_text_preview::field_font(ui, current, right_to_left);
                    let _response = component_field::multiline_text(ui, id, &mut value, |field| {
                        field
                            .font(font)
                            .desired_width(width)
                            .char_limit(MAX_UI_TEXT_BYTES)
                            .hint_text(Text::LocalizationTranslation.plain())
                    })
                    .labelled_by(label)
                    .on_hover_text(Text::LocalizationTranslationHint.plain());
                    if focus == Some(language.as_str()) {
                        _response.request_focus();
                        _response.scroll_to_me(None);
                    }
                    #[cfg(test)]
                    if Some(language) == file.table.languages.first() {
                        component_field::remember_test_field(
                            ui,
                            Text::LocalizationTranslation,
                            _response.id,
                        );
                    }
                    let clear = ui
                        .add_enabled(
                            !current.is_empty(),
                            egui::Button::new(Text::LocalizationClear.plain())
                                .min_size(egui::vec2(clear_width, 0.0)),
                        )
                        .on_hover_text(Text::LocalizationClearTranslation.plain());
                    if clear.clicked() {
                        *edit = Some(StringTableEdit::ClearTranslation {
                            key: key.clone(),
                            language: language.clone(),
                        });
                    } else if value != *current {
                        *edit = Some(StringTableEdit::SetTranslation {
                            key: key.clone(),
                            language: language.clone(),
                            text: value,
                        });
                    }
                });
                // As wide as the field, which has Clear beside it.
                ui.scope(|ui| {
                    let beside = clear_width + ui.spacing().item_spacing.x;
                    ui.set_max_width(ui.available_width() - beside);
                    component_text_preview::show_in(ui, current, "", direction);
                });
            }
        });
    }
}

fn localization_button(ui: &mut egui::Ui, label: Text) -> egui::Response {
    let button = ui.button(label.plain()).on_hover_text(label.plain());
    #[cfg(test)]
    component_field::remember_test_field(ui, label, button.id);
    button
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{
        component_scene::ComponentScene, component_scene::ComponentSession, Scene, Session,
    };
    use std::{fs, path::Path};

    fn editor() -> (tempfile::TempDir, ComponentWorkspace) {
        let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&tmp).unwrap();
        let dir = tempfile::Builder::new()
            .prefix("localization-mcp-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        let path = dir.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("menu")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        (dir, editor)
    }

    fn inspect(editor: &mut ComponentWorkspace, args: Value) -> Value {
        editor.ai_command("session", "project_localization_inspect", &args)
    }

    fn guarded(observed: &Value) -> Value {
        json!({
            "expected_session_token": observed["result"]["session_token"],
            "expected_revision": observed["result"]["revision"]
        })
    }

    fn edit(editor: &mut ComponentWorkspace, observed: &Value, change: Value) -> Value {
        let mut args = guarded(observed);
        args["expected_table_identity"] = observed["result"]["table_identity"].clone();
        args["edit"] = change;
        editor.ai_command("session", "project_localization_edit", &args)
    }

    fn history(editor: &mut ComponentWorkspace, undo: bool) -> Value {
        let observed = inspect(editor, json!({}));
        let op = if undo { "scene_undo" } else { "scene_redo" };
        editor.ai_command("session", op, &guarded(&observed))
    }

    #[test]
    fn localization_mcp_shares_history_and_checks_exact_strings_bytes() {
        let (dir, mut editor) = editor();
        let path = dir.path().join(STRINGS_FILE);
        let missing = inspect(&mut editor, json!({}));
        assert_eq!(missing["result"]["present"], false, "{missing}");
        assert_eq!(missing["result"]["table_identity"], "missing");
        assert_eq!(
            edit(
                &mut editor,
                &missing,
                json!({"action":"add_key","key":"play"})
            )["error"]["code"],
            "invalid_arguments"
        );
        assert!(!path.exists());
        let add = json!({"action":"add_language","language":"en"});
        assert_eq!(
            edit(&mut editor, &missing, add.clone())["result"]["changed"],
            true
        );
        assert_eq!(fs::read(&path).unwrap(), b"key,en\n");
        assert!(!editor.session.is_dirty());
        assert_eq!(
            edit(&mut editor, &missing, add)["error"]["code"],
            "stale_revision"
        );
        assert_eq!(history(&mut editor, true)["ok"], true);
        assert!(!path.exists());
        assert_eq!(history(&mut editor, false)["ok"], true);
        assert_eq!(fs::read(&path).unwrap(), b"key,en\n");

        let original = "\u{feff}key,en,fr\r\nquit,Quit,Quitter\r\nplay,Play,\r\n";
        fs::write(&path, original).unwrap();
        let first = inspect(&mut editor, json!({"limit":1}));
        assert_eq!(first["result"]["languages"], json!(["en", "fr"]));
        assert_eq!(first["result"]["default_language"], "en");
        assert_eq!(first["result"]["preview_language"], Value::Null);
        editor.set_preview_language(Some("fr".into()));
        assert_eq!(
            inspect(&mut editor, json!({}))["result"]["preview_language"],
            "fr"
        );
        editor.set_preview_language(None);
        assert_eq!(first["result"]["keys"], json!(["play"]));
        assert_eq!(first["result"]["next_after_key"], "play");
        let next = inspect(&mut editor, json!({"after_key":"play","limit":1}));
        assert_eq!(next["result"]["keys"], json!(["quit"]));
        assert!(next["result"]["next_after_key"].is_null());
        let play = inspect(&mut editor, json!({"key":"play"}));
        assert_eq!(play["result"]["translated_languages"], json!(["en"]));

        let no_op = edit(
            &mut editor,
            &play,
            json!({"action":"clear_translation","key":"play","language":"fr"}),
        );
        assert_eq!(no_op["result"]["changed"], false);
        assert_eq!(no_op["result"]["revision"], play["result"]["revision"]);
        assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
        for invalid in [
            json!({"action":"add_language","language":"en"}),
            json!({"action":"add_key","key":"play"}),
            json!({"action":"add_key","key":"\u{0}"}),
            json!({"action":"set_translation","key":"play","language":"fr","text":"\u{0}"}),
        ] {
            let invalid = edit(&mut editor, &play, invalid);
            assert_eq!(invalid["error"]["code"], "invalid_arguments", "{invalid}");
            assert_eq!(invalid["error"]["revision"], play["result"]["revision"]);
        }

        let translation = "Jouer, « vite » \"oui\"\r\nEncore";
        let set =
            json!({"action":"set_translation","key":"play","language":"fr","text":translation});
        let external = original.replace("Quitter", "Sortir");
        fs::write(&path, &external).unwrap();
        assert_eq!(
            edit(&mut editor, &play, set.clone())["error"]["code"],
            "stale_string_table"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), external);
        let valid = inspect(&mut editor, json!({}));
        assert_eq!(edit(&mut editor, &valid, set)["ok"], true);
        let changed = fs::read(&path).unwrap();
        assert_eq!(
            inspect(&mut editor, json!({"key":"play","language":"fr"}))["result"]["text"],
            translation
        );
        fs::write(&path, original).unwrap();
        assert_eq!(
            history(&mut editor, true)["error"]["code"],
            "stale_string_table"
        );
        assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
        fs::write(&path, &changed).unwrap();
        assert_eq!(history(&mut editor, true)["ok"], true);
        assert_eq!(fs::read(&path).unwrap(), external.as_bytes());
        fs::remove_file(&path).unwrap();
        assert_eq!(
            history(&mut editor, false)["error"]["code"],
            "stale_string_table"
        );
        assert!(!path.exists());
        fs::write(&path, &external).unwrap();
        assert_eq!(history(&mut editor, false)["ok"], true);
        assert_eq!(fs::read(&path).unwrap(), changed);

        let observed = inspect(&mut editor, json!({}));
        let malformed = b"key,en\nplay,\"open";
        fs::write(&path, malformed).unwrap();
        assert_eq!(
            inspect(&mut editor, json!({}))["error"]["code"],
            "localization_unavailable"
        );
        assert_eq!(
            edit(
                &mut editor,
                &observed,
                json!({"action":"add_key","key":"help"})
            )["ok"],
            false
        );
        let undo = editor.ai_command("session", "scene_undo", &guarded(&observed));
        assert_eq!(undo["error"]["code"], "stale_string_table");
        assert_eq!(fs::read(&path).unwrap(), malformed);
    }

    /// MCP alone sets the default and fallback languages through the Player
    /// profile; Undo puts the project file back byte for byte.
    #[test]
    fn mcp_sets_the_default_and_fallback_languages_in_shared_undo() {
        let (dir, mut editor) = editor();
        fs::write(
            dir.path().join(STRINGS_FILE),
            "key,en,fr\nplay,Play,Jouer\n",
        )
        .unwrap();
        let settings = dir.path().join(".rot-project.json");
        let original = br#"{"player":{"title":"Menu"}}"#;
        fs::write(&settings, original).unwrap();
        let before = inspect(&mut editor, json!({}));
        assert_eq!(before["result"]["default_language"], "en");
        assert!(before["result"]["fallback_language"].is_null());
        let scene = editor.ai_command("session", "scene_inspect", &json!({}));
        let profile = &scene["result"]["project_player"];
        assert_eq!(profile["profile"], json!({"title":"Menu"}));
        let edit = |editor: &mut ComponentWorkspace, scene: &Value, localization: Value| {
            editor.ai_command(
                "session",
                "project_player_edit",
                &json!({
                    "expected_session_token": scene["result"]["session_token"],
                    "expected_revision": scene["result"]["revision"],
                    "expected_player_fingerprint": scene["result"]["project_player"]["fingerprint"],
                    "profile": {"title":"Menu","localization":localization},
                }),
            )
        };
        let bad = edit(&mut editor, &scene, json!({"default_language":""}));
        assert_eq!(bad["ok"], false, "{bad}");
        let set = edit(
            &mut editor,
            &scene,
            json!({"default_language":"fr","fallback_language":"en"}),
        );
        assert_eq!(set["ok"], true, "{set}");
        let saved: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
        assert_eq!(
            saved["player"]["localization"],
            json!({"default_language":"fr","fallback_language":"en"})
        );
        let after = inspect(&mut editor, json!({}));
        assert_eq!(after["result"]["default_language"], "fr");
        assert_eq!(after["result"]["fallback_language"], "en");
        assert_eq!(history(&mut editor, true)["ok"], true);
        assert_eq!(fs::read(&settings).unwrap(), original);
        assert_eq!(
            inspect(&mut editor, json!({}))["result"]["default_language"],
            "en"
        );
        assert_eq!(history(&mut editor, false)["ok"], true);
        assert_eq!(
            inspect(&mut editor, json!({}))["result"]["default_language"],
            "fr"
        );
        // A default that is not a column reads as the first column.
        let scene = editor.ai_command("session", "scene_inspect", &json!({}));
        assert_eq!(
            edit(&mut editor, &scene, json!({"default_language":"de"}))["ok"],
            true
        );
        let missing = inspect(&mut editor, json!({}));
        assert_eq!(missing["result"]["default_language"], "en");
        assert!(missing["result"]["fallback_language"].is_null());
    }

    /// MCP alone sets the font list; a font that is not usable is named for
    /// the Game view and the page, and the editor's own fonts stay as they are.
    #[test]
    fn mcp_sets_the_game_font_list_and_a_bad_font_is_named() {
        let (dir, mut editor) = editor();
        fs::create_dir_all(dir.path().join("Assets/Fonts/Deep")).unwrap();
        fs::write(dir.path().join("Assets/Fonts/Broken.ttf"), b"not a font").unwrap();
        fs::write(dir.path().join("Assets/Fonts/Deep/B.OTF"), b"x").unwrap();
        fs::write(dir.path().join("Assets/Fonts/readme.txt"), b"x").unwrap();
        fs::write(dir.path().join("Assets/.hidden.ttf"), b"x").unwrap();
        assert_eq!(
            languages::font_files(dir.path()),
            ["Assets/Fonts/Broken.ttf", "Assets/Fonts/Deep/B.OTF"]
        );
        let settings = dir.path().join(".rot-project.json");
        fs::write(&settings, br#"{"player":{"title":"Menu"}}"#).unwrap();
        let edit = |editor: &mut ComponentWorkspace, localization: Value| {
            let scene = editor.ai_command("session", "scene_inspect", &json!({}));
            editor.ai_command(
                "session",
                "project_player_edit",
                &json!({
                    "expected_session_token": scene["result"]["session_token"],
                    "expected_revision": scene["result"]["revision"],
                    "expected_player_fingerprint": scene["result"]["project_player"]["fingerprint"],
                    "profile": {"title":"Menu","localization":localization},
                }),
            )
        };
        let refused = edit(&mut editor, json!({"fonts":["Assets/Fonts/a.woff2"]}));
        assert_eq!(refused["ok"], false, "{refused}");
        let fonts = json!(["Assets/Fonts/Broken.ttf", "Assets/Fonts/Missing.ttf"]);
        let set = edit(&mut editor, json!({"fonts": fonts}));
        assert_eq!(set["ok"], true, "{set}");
        let saved: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
        assert_eq!(saved["player"]["localization"], json!({"fonts": fonts}));
        assert_eq!(inspect(&mut editor, json!({}))["result"]["fonts"], fonts);
        let problems = editor.game_project_fonts().problems.clone();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].starts_with("Font Assets/Fonts/Broken.ttf "));
        assert!(problems[0].contains("not a TrueType or OpenType font"));
        assert!(problems[1].starts_with("Font Assets/Fonts/Missing.ttf "));
        // Undo empties the list, and the Game view reads it again.
        assert_eq!(history(&mut editor, true)["ok"], true);
        assert!(editor.game_project_fonts().problems.is_empty());
    }
}
