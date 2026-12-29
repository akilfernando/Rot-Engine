//! Project Settings → Localization → Pictures and Sounds: which picture or
//! sound each language uses instead of another. It edits
//! `localized-assets.csv`, one Undo step a change. An original keeps its row
//! until it is removed, so its languages can be set one at a time.
use super::super::super::{
    combo_focus::ComboFocus,
    localized_assets::{asset_name, kind, replacement_reason, Kind},
    project_startup::language_assets::{LanguageAssetsFile, ASSETS_CHANGED},
};
#[cfg(test)]
use super::component_field;
use super::{ComponentWorkspace, LocalizationSettings as Page};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::AssetStore;
use rot_scene::{
    component_scene::{ProjectFileEdit, ProjectStringsEdit},
    localization::{
        assets::{LanguageAssets, LanguageAssetsEdit, ASSETS_FILE},
        MAX_FILE_BYTES,
    },
    SceneError,
};
use std::sync::Arc;

/// The table as last read, and the original shown.
#[derive(Default)]
pub(super) struct AssetsPage {
    file: Option<Result<Option<LanguageAssetsFile>, String>>,
    selected: Option<String>,
    error: Option<String>,
}

impl AssetsPage {
    /// Read the file again before the next use.
    pub(super) fn forget(&mut self) {
        self.file = None;
        self.error = None;
    }

    pub(super) fn select(&mut self, asset: String) {
        self.selected = Some(asset);
    }

    fn table(&self) -> Arc<LanguageAssets> {
        match &self.file {
            Some(Ok(Some((_, table)))) => table.clone(),
            _ => Arc::default(),
        }
    }
}

impl ComponentWorkspace {
    fn publish_language_assets(
        &mut self,
        observed: Option<&LanguageAssetsFile>,
        edit: LanguageAssetsEdit,
        languages: &[String],
    ) -> Result<LanguageAssetsFile, String> {
        let project = self.localization_project()?.clone();
        let mut table =
            observed.map_or_else(LanguageAssets::default, |(_, table)| (**table).clone());
        if !edit.apply(&mut table, languages)? {
            return observed
                .cloned()
                .ok_or_else(|| Text::LocalizedAssetsNone.plain().into());
        }
        let bytes = table.to_csv().into_bytes();
        if bytes.len() > MAX_FILE_BYTES {
            return Err(format!("{ASSETS_FILE} exceeds the 4 MiB size limit."));
        }
        let after: Arc<[u8]> = bytes.into();
        let edit = ProjectStringsEdit {
            before: observed.map(|(bytes, _)| bytes.clone()),
            after: Some(after.clone()),
        };
        self.session
            .edit_project_file(
                self.session.revision(),
                Text::LocalizedAssets.plain(),
                ProjectFileEdit::LanguageAssets(edit.clone()),
                || {
                    project
                        .replace_language_assets(&edit)
                        .map_err(SceneError::Invalid)
                },
            )
            .map_err(|error| error.to_string())?;
        self.game_view.forget_language_table();
        self.localization_check.forget_assets();
        Ok((after, Arc::new(table)))
    }

    /// The Pictures and Sounds view, in place of the string table.
    pub(super) fn show_localized_assets(
        &mut self,
        ui: &mut egui::Ui,
        editable: bool,
        page: &mut Page,
    ) {
        let languages = page
            .file
            .as_ref()
            .map(|file| file.table.languages.clone())
            .unwrap_or_default();
        let assets = &mut page.assets;
        if assets.file.is_none() {
            let read = self
                .localization_project()
                .and_then(|project| project.read_language_assets());
            assets.file = Some(read);
        }
        let problem = match &assets.file {
            Some(Err(error)) => Some(error),
            _ => assets.error.as_ref(),
        };
        if let Some(problem) = problem {
            ui_kit::status_warning(ui, problem);
        }
        if matches!(assets.file, Some(Err(_))) {
            return;
        }
        if languages.is_empty() {
            ui.weak(Text::LocalizedAssetsNoLanguages.plain());
            return;
        }
        let table = assets.table();
        if assets
            .selected
            .as_ref()
            .is_none_or(|asset| !table.rows.contains_key(asset))
        {
            assets.selected = table.rows.keys().next().cloned();
        }
        let store = self.assets.as_ref();
        let mut edit = None;
        ui.add_enabled_ui(editable && store.is_some(), |ui| {
            edit = add_row(ui, &table, store);
        });
        if table.rows.is_empty() {
            ui.weak(Text::LocalizedAssetsNone.plain());
        } else {
            let mut selected = assets.selected.clone();
            let change = show_table(ui, editable, &table, &languages, store, &mut selected);
            assets.selected = selected;
            edit = edit.or(change);
        }
        let Some(edit) = edit else {
            return;
        };
        let added = match &edit {
            LanguageAssetsEdit::AddAsset { asset } => Some(asset.clone()),
            _ => None,
        };
        let observed = match &assets.file {
            Some(Ok(file)) => file.clone(),
            _ => None,
        };
        match self.publish_language_assets(observed.as_ref(), edit, &languages) {
            Ok(file) => {
                assets.file = Some(Ok(Some(file)));
                assets.selected = added.or(assets.selected.take());
                assets.error = None;
            }
            Err(error) => {
                if error.contains(ASSETS_CHANGED) {
                    assets.file = None;
                }
                assets.error = Some(error);
            }
        }
        ui.ctx().request_repaint();
    }
}

/// The ready pictures and sounds, by file path.
fn choices(
    store: &AssetStore,
    wanted: impl Fn(&str, Kind) -> bool,
) -> impl Iterator<Item = (&str, &str, Kind)> {
    store.infos().filter_map(move |info| {
        let kind = kind(store, &info.id)?;
        wanted(&info.id, kind).then_some((info.id.as_str(), info.source.as_str(), kind))
    })
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Texture(_) => Text::LocalizedAssetPicture,
        Kind::Sound => Text::LocalizedAssetSound,
    }
    .plain()
}

fn add_row(
    ui: &mut egui::Ui,
    table: &LanguageAssets,
    store: Option<&AssetStore>,
) -> Option<LanguageAssetsEdit> {
    let mut edit = None;
    ui_kit::property_row_with_label(ui, Text::LocalizedAssetsAdd.plain(), |ui, label| {
        let id = "localized-assets-add";
        let focus = ComboFocus::capture(ui, id);
        let combo = egui::ComboBox::from_id_salt(id)
            .selected_text(Text::LocalizedAssetsChoose.plain())
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for (id, path, kind) in store
                    .into_iter()
                    .flat_map(|store| choices(store, |id, _| !table.rows.contains_key(id)))
                {
                    if ui
                        .selectable_label(false, format!("{} · {path}", kind_name(kind)))
                        .clicked()
                    {
                        edit = Some(LanguageAssetsEdit::AddAsset { asset: id.into() });
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &combo.response, edit.is_some());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::LocalizedAssetsAdd, combo.response.id);
        combo
            .response
            .labelled_by(label)
            .on_hover_text(Text::LocalizedAssetsAddHint.plain());
    });
    edit
}

fn show_table(
    ui: &mut egui::Ui,
    editable: bool,
    table: &LanguageAssets,
    languages: &[String],
    store: Option<&AssetStore>,
    selected: &mut Option<String>,
) -> Option<LanguageAssetsEdit> {
    ui.separator();
    let list_width = (ui.available_width() * 0.30).clamp(100.0, 165.0);
    let height = ui.available_height().max(64.0);
    let mut edit = None;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(list_width);
            let originals: Vec<&String> = table.rows.keys().collect();
            egui::ScrollArea::vertical()
                .id_salt("localized-assets")
                .max_height(height)
                .show_rows(
                    ui,
                    ui_kit::tokens::CONTROL_HEIGHT,
                    originals.len(),
                    |ui, rows| {
                        for asset in &originals[rows] {
                            let path = asset_name(store, asset);
                            let name = path.rsplit('/').next().unwrap_or(path);
                            ui.push_id(asset, |ui| {
                                let row = egui::Button::selectable(
                                    selected.as_ref() == Some(*asset),
                                    name,
                                )
                                .truncate()
                                .min_size(egui::vec2(list_width, ui_kit::tokens::CONTROL_HEIGHT));
                                if ui.add(row).on_hover_text(path).clicked() {
                                    *selected = Some((*asset).clone());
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
                .id_salt("localized-asset-languages")
                .max_height(height)
                .show(ui, |ui| {
                    if let Some(asset) = selected.as_deref() {
                        edit = show_languages(ui, editable, table, languages, store, asset);
                    }
                    crate::focus::scroll_focus_into_view(ui);
                });
        });
    });
    edit
}

/// One original: a picker of the same kind for each language, and Remove.
fn show_languages(
    ui: &mut egui::Ui,
    editable: bool,
    table: &LanguageAssets,
    languages: &[String],
    store: Option<&AssetStore>,
    asset: &str,
) -> Option<LanguageAssetsEdit> {
    let mut edit = None;
    let path = asset_name(store, asset);
    ui.add(egui::Label::new(egui::RichText::new(path).strong()).truncate())
        .on_hover_text(path);
    let original = store.and_then(|store| kind(store, asset));
    if store.is_some() && original.is_none() {
        let reason = Text::LocalizedAssetMissing.plain();
        ui_kit::status_warning(ui, &format!("{path}: {reason}"));
    }
    ui.add_enabled_ui(editable, |ui| {
        for language in languages {
            let current = table.replacement(asset, language);
            if let Some(replacement) =
                replacement_row(ui, language, current, original, store, asset)
            {
                edit = Some(LanguageAssetsEdit::SetReplacement {
                    asset: asset.to_owned(),
                    language: language.clone(),
                    replacement,
                });
            }
        }
        let remove = ui
            .button(Text::LocalizedAssetsRemove.plain())
            .on_hover_text(Text::LocalizedAssetsRemoveHint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::LocalizedAssetsRemove, remove.id);
        if remove.clicked() {
            edit = Some(LanguageAssetsEdit::RemoveAsset {
                asset: asset.to_owned(),
            });
        }
    });
    edit
}

/// The picker for one language: the chosen asset's ID, or empty for None.
fn replacement_row(
    ui: &mut egui::Ui,
    language: &str,
    current: Option<&str>,
    original: Option<Kind>,
    store: Option<&AssetStore>,
    asset: &str,
) -> Option<String> {
    let mut chosen = None;
    let none = Text::LocalizedAssetsOriginal.plain();
    ui_kit::property_row_with_label(ui, language, |ui, label| {
        let id = format!("localized-asset-{asset}-{language}");
        let focus = ComboFocus::capture(ui, &id);
        let combo = egui::ComboBox::from_id_salt(id.as_str())
            .selected_text(current.map_or(none, |id| asset_name(store, id)))
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), none).clicked() {
                    chosen = Some(String::new());
                    ui.close();
                }
                for (id, path, _) in store
                    .into_iter()
                    .flat_map(|store| choices(store, |_, kind| Some(kind) == original))
                {
                    if ui.selectable_label(current == Some(id), path).clicked() {
                        chosen = Some(id.to_owned());
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &combo.response, chosen.is_some());
        #[cfg(test)]
        component_field::remember_test_field(
            ui,
            Text::LocalizedAssetReplacementHint,
            combo.response.id,
        );
        combo
            .response
            .labelled_by(label)
            .on_hover_text(Text::LocalizedAssetReplacementHint.plain());
    });
    if let (Some(original), Some(id)) = (original, current.filter(|id| *id != asset)) {
        if let Some(reason) = replacement_reason(store, original, id) {
            let name = asset_name(store, id);
            ui_kit::status_warning(ui, &format!("{name}: {}", reason.text()));
        }
    }
    chosen.filter(|chosen| current.unwrap_or("") != chosen)
}

#[cfg(test)]
#[path = "component_localization_assets_tests.rs"]
mod tests;
