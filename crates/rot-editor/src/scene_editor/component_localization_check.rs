//! Project Settings → Localization → Check: every Text or Dropdown option
//! with words and no key, every key a Text uses that the table lacks, every
//! `{action:jump}` place that names no Input Action, every key with no
//! string in a language, and every entry of `localized-assets.csv` whose
//! asset is missing or of another kind. The open scene is read from the
//! editor as it is now; **Check Scenes in Build** reads the other saved
//! scenes from disk on a worker thread, one file at a time, and changes
//! nothing. `project_localization_inspect` returns the same rows.
use super::super::super::{
    localized_assets::{self, Problem},
    project_startup::{ProjectDirectory, SceneStamp},
};
use super::{ComponentWorkspace, LocalizationSettings as Page};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::localization::{
    assets::LanguageAssets,
    check::{self, Finding, TextUse},
    StringTable,
};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    mpsc, Arc,
};

/// One saved scene as the build check read it.
struct SceneScan {
    file: String,
    uses: Result<Vec<TextUse>, String>,
    #[cfg(any(target_os = "linux", windows))]
    pin: Option<super::super::super::project_startup::ScenePin>,
}

struct BuildScan {
    /// The files and stamps it was started for, to tell when it is stale.
    started: Vec<(String, Option<SceneStamp>)>,
    total: usize,
    read: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    receiver: Option<mpsc::Receiver<Vec<SceneScan>>>,
    scenes: Option<Vec<SceneScan>>,
}

impl Drop for BuildScan {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
    }
}

impl BuildScan {
    fn poll(&mut self) {
        if let Some(receiver) = &self.receiver {
            match receiver.try_recv() {
                Ok(scenes) => self.scenes = Some(scenes),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => self.scenes = Some(Vec::new()),
            }
            self.receiver = None;
        }
    }
}

/// Where a row is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    Open,
    Scene(usize),
    Table,
}

struct Row {
    place: Place,
    finding: Found,
}

enum Found {
    Text(Finding),
    /// An entry of `localized-assets.csv` the game passes over.
    Asset(Problem),
    /// A scene that could not be read.
    Unreadable(String),
}

impl Found {
    fn kind(&self) -> &'static str {
        match self {
            Self::Text(finding) => finding.kind(),
            Self::Asset(problem) => problem.reason.name(),
            Self::Unreadable(_) => "unreadable_scene",
        }
    }
}

/// The check's state, kept for the session.
#[derive(Default)]
pub(in crate::scene_editor) struct LocalizationCheck {
    /// The open scene's Texts, by document and revision.
    open: Option<((u64, u64), Vec<TextUse>)>,
    build: Option<BuildScan>,
    /// `localized-assets.csv` as last read; read when first needed.
    assets: Option<Option<Arc<LanguageAssets>>>,
}

impl LocalizationCheck {
    /// Read `localized-assets.csv` again before the next use.
    pub(super) fn forget_assets(&mut self) {
        self.assets = None;
    }
}

/// What choosing a row asks for.
enum Pick {
    Select(String),
    #[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
    Open(usize, String),
    Key(String, Option<String>),
    /// Show an original in Pictures and Sounds.
    Asset(String),
}

impl ComponentWorkspace {
    fn open_scene_uses(&mut self) -> &[TextUse] {
        let key = (self.document_epoch, self.host_session().revision());
        let seen = self.localization_check.open.as_ref().map(|(seen, _)| *seen);
        if seen != Some(key) {
            let uses = check::text_uses(self.host_session().scene());
            self.localization_check.open = Some((key, uses));
        }
        &self.localization_check.open.as_ref().unwrap().1
    }

    fn open_scene_file(&self) -> String {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned()
    }

    /// Read Scenes in Build again on a worker thread, all but the open one.
    fn start_build_check(&mut self) -> Result<(), String> {
        let project: ProjectDirectory = self.startup_project.clone()?;
        let started = project.build_scene_stamps()?;
        let open = self.open_scene_file();
        let files: Vec<String> = started
            .iter()
            .map(|(file, _)| file.clone())
            .filter(|file| *file != open)
            .collect();
        let read = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::sync_channel(1);
        let total = files.len();
        let (progress, cancelled) = (read.clone(), cancel.clone());
        std::thread::Builder::new()
            .name("rot-localization-check".into())
            .spawn(move || {
                let mut scenes = Vec::with_capacity(files.len());
                for file in files {
                    if cancelled.load(Relaxed) {
                        return;
                    }
                    let read = project.read_scene_for_check(&file);
                    #[cfg(any(target_os = "linux", windows))]
                    let pin = read.as_ref().ok().and_then(|scene| scene.pin.clone());
                    scenes.push(SceneScan {
                        file,
                        uses: read.map(|scene| check::text_uses(&scene.scene)),
                        #[cfg(any(target_os = "linux", windows))]
                        pin,
                    });
                    progress.fetch_add(1, Relaxed);
                }
                let _ = sender.send(scenes);
            })
            .map_err(|error| error.to_string())?;
        self.localization_check.build = Some(BuildScan {
            started,
            total,
            read,
            cancel,
            receiver: Some(receiver),
            scenes: None,
        });
        Ok(())
    }

    /// The rows, open scene first, then the other scenes in build order,
    /// then the table.
    fn check_rows(&mut self, table: &StringTable) -> Vec<Row> {
        let actions = self.input_action_map.clone();
        let mut rows: Vec<Row> = check::use_findings(self.open_scene_uses(), table, &actions)
            .map(|finding| Row {
                place: Place::Open,
                finding: Found::Text(finding),
            })
            .collect();
        if let Some(build) = &mut self.localization_check.build {
            build.poll();
            for (index, scene) in build.scenes.iter().flatten().enumerate() {
                let place = Place::Scene(index);
                match &scene.uses {
                    Ok(uses) => rows.extend(check::use_findings(uses, table, &actions).map(
                        |finding| Row {
                            place: place.clone(),
                            finding: Found::Text(finding),
                        },
                    )),
                    Err(error) => rows.push(Row {
                        place,
                        finding: Found::Unreadable(error.clone()),
                    }),
                }
            }
        }
        let strings = check::action_findings(table, &actions).chain(check::table_findings(table));
        rows.extend(strings.map(|finding| Row {
            place: Place::Table,
            finding: Found::Text(finding),
        }));
        // An unreadable file is named on the Pictures and Sounds page.
        if self.localization_check.assets.is_none() {
            let read = self
                .localization_project()
                .and_then(|project| project.read_language_assets());
            let assets = read.ok().flatten().map(|(_, assets)| assets);
            self.localization_check.assets = Some(assets);
        }
        let assets = self.localization_check.assets.clone().flatten();
        if let (Some(assets), Some(_)) = (assets, &self.assets) {
            let problems =
                localized_assets::problems(&assets, &table.languages, self.assets.as_ref());
            rows.extend(problems.into_iter().map(|problem| Row {
                place: Place::Table,
                finding: Found::Asset(problem),
            }));
        }
        rows
    }

    fn scene_name(&self, place: &Place) -> Option<&str> {
        match place {
            Place::Scene(index) => self
                .localization_check
                .build
                .as_ref()?
                .scenes
                .as_ref()?
                .get(*index)
                .map(|scene| scene.file.as_str()),
            _ => None,
        }
    }

    /// `project_localization_inspect`'s `check` page. The first page reads
    /// Scenes in Build again when a file changed since the last read.
    pub(super) fn inspect_localization_check(
        &mut self,
        table: &StringTable,
        offset: usize,
        limit: usize,
    ) -> Value {
        if offset == 0 {
            self.localization_check.forget_assets();
            let current = self
                .startup_project
                .as_ref()
                .ok()
                .and_then(|project| project.build_scene_stamps().ok());
            let stale = self
                .localization_check
                .build
                .as_ref()
                .is_none_or(|build| current.as_ref() != Some(&build.started));
            if stale {
                let _ = self.start_build_check();
            }
        }
        let rows = self.check_rows(table);
        let open = self.open_scene_file();
        let page: Vec<Value> = rows
            .iter()
            .skip(offset)
            .take(limit)
            .map(|row| {
                let scene = match &row.place {
                    Place::Open => Some(open.as_str()),
                    Place::Scene(_) => self.scene_name(&row.place),
                    Place::Table => None,
                };
                let mut value = match &row.finding {
                    Found::Text(Finding::NoKey(text) | Finding::MissingKey(text)) => json!({
                        "object_id": text.object, "name": text.name, "key": text.key,
                        "text": text.text, "option": text.option,
                    }),
                    Found::Text(Finding::UnknownAction { text, action }) => json!({
                        "object_id": text.object, "name": text.name, "key": text.key,
                        "text": text.text, "action": action,
                    }),
                    Found::Text(Finding::UnknownActionInString {
                        key,
                        language,
                        action,
                    }) => json!({"key": key, "language": language, "action": action}),
                    Found::Text(Finding::Untranslated { key, language }) => {
                        json!({"key": key, "language": language})
                    }
                    Found::Asset(problem) => json!({
                        "asset": problem.asset, "language": problem.language,
                        "replacement": problem.id,
                    }),
                    Found::Unreadable(problem) => json!({"problem": problem}),
                };
                value["kind"] = json!(row.finding.kind());
                if let Some(scene) = scene {
                    value["scene"] = json!(scene);
                    value["open"] = json!(row.place == Place::Open);
                }
                value
            })
            .collect();
        let next = offset + page.len();
        let build = self.localization_check.build.as_ref();
        json!({
            "rows": page,
            "total": rows.len(),
            "next_check": (next < rows.len()).then_some(next),
            "scenes_read": build.map_or(0, |build| build.read.load(Relaxed)),
            "scenes_total": build.map_or(0, |build| build.total),
            "complete": build.is_some_and(|build| build.scenes.is_some()),
        })
    }

    /// The Check view, in place of the table.
    pub(super) fn show_localization_check(&mut self, ui: &mut egui::Ui, page: &mut Page) {
        let Ok(file) = &page.file else {
            return;
        };
        let table = file.table.clone();
        let reading = self.localization_check.build.as_mut().and_then(|build| {
            build.poll();
            build
                .scenes
                .is_none()
                .then(|| (build.read.load(Relaxed), build.total))
        });
        ui.horizontal_wrapped(|ui| {
            let check_build = ui
                .add_enabled(
                    reading.is_none(),
                    egui::Button::new(Text::LocalizationCheckBuild.plain()),
                )
                .on_hover_text(Text::LocalizationCheckBuildHint.plain());
            #[cfg(test)]
            super::component_field::remember_test_field(
                ui,
                Text::LocalizationCheckBuild,
                check_build.id,
            );
            if let Some((read, total)) = reading {
                ui.spinner();
                ui.label(
                    Text::LocalizationCheckReading
                        .plain()
                        .replace("{read}", &read.to_string())
                        .replace("{total}", &total.to_string()),
                );
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
            if check_build.clicked() {
                if let Err(error) = self.start_build_check() {
                    page.error = Some(error);
                }
            }
        });
        let rows = self.check_rows(&table);
        if rows.is_empty() {
            ui.weak(Text::LocalizationCheckNone.plain());
            return;
        }
        ui.weak(
            Text::LocalizationCheckCount
                .plain()
                .replace("{count}", &rows.len().to_string()),
        );
        let mut pick = None;
        let height = ui.available_height().max(64.0);
        egui::ScrollArea::vertical()
            .id_salt("localization-check")
            .max_height(height)
            .auto_shrink([false, true])
            .show_rows(
                ui,
                ui_kit::tokens::CONTROL_HEIGHT,
                rows.len(),
                |ui, range| {
                    for (index, row) in rows[range.clone()].iter().enumerate() {
                        let (label, hover, _action) = self.row_text(row);
                        ui.push_id(("check-row", range.start + index), |ui| {
                            let response = ui
                                .add(egui::Button::selectable(false, label).truncate().min_size(
                                    egui::vec2(
                                        ui.available_width(),
                                        ui_kit::tokens::CONTROL_HEIGHT,
                                    ),
                                ))
                                .on_hover_text(hover);
                            #[cfg(test)]
                            if let Some(action) = _action {
                                super::component_field::remember_test_field(
                                    ui,
                                    action,
                                    response.id,
                                );
                            }
                            if response.clicked() {
                                pick = self.row_pick(row);
                            }
                        });
                    }
                    crate::focus::scroll_focus_into_view(ui);
                },
            );
        match pick {
            Some(Pick::Select(object)) => {
                if self.prefab_stage.is_none() {
                    self.select_and_reveal_hierarchy(object, ui.ctx());
                }
            }
            #[cfg(any(target_os = "linux", windows))]
            Some(Pick::Open(index, object)) => {
                let pin = self
                    .localization_check
                    .build
                    .as_ref()
                    .and_then(|build| build.scenes.as_ref()?.get(index)?.pin.clone());
                match (pin, self.startup_project.clone()) {
                    (Some(pin), Ok(project)) => {
                        match super::super::super::project_scenes::Picker::open_requested(
                            ui.ctx(),
                            project,
                            &self.path,
                            pin.selecting(object),
                        ) {
                            Ok(picker) => self.scene_picker = Some(picker),
                            Err(error) => page.error = Some(error),
                        }
                    }
                    _ => page.error = Some(Text::LocalizationCheckChanged.plain().into()),
                }
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            Some(Pick::Open(..)) => {}
            Some(Pick::Key(key, language)) => page.show_key(key, language),
            Some(Pick::Asset(asset)) => page.show_asset(asset),
            None => {}
        }
    }

    fn row_pick(&self, row: &Row) -> Option<Pick> {
        match (&row.place, &row.finding) {
            (_, Found::Unreadable(_)) => None,
            (_, Found::Asset(problem)) => Some(Pick::Asset(problem.asset.clone())),
            (
                _,
                Found::Text(
                    Finding::Untranslated { key, language }
                    | Finding::UnknownActionInString { key, language, .. },
                ),
            ) => Some(Pick::Key(key.clone(), Some(language.clone()))),
            (
                place,
                Found::Text(
                    Finding::NoKey(text)
                    | Finding::MissingKey(text)
                    | Finding::UnknownAction { text, .. },
                ),
            ) => match place {
                Place::Open => Some(Pick::Select(text.object.clone())),
                Place::Scene(index) => Some(Pick::Open(*index, text.object.clone())),
                Place::Table => None,
            },
        }
    }

    /// A row's label, hover text and what choosing it does.
    fn row_text(&self, row: &Row) -> (String, String, Option<Text>) {
        let place = self.scene_name(&row.place).map(|file| format!("{file} · "));
        let place = place.as_deref().unwrap_or("");
        let object = |text: &TextUse| match text.option {
            Some(option) => Text::LocalizationCheckOption
                .plain()
                .replace("{name}", &text.name)
                .replace("{number}", &(option + 1).to_string()),
            None => text.name.clone(),
        };
        let action = match row.place {
            Place::Open => Text::LocalizationCheckSelect,
            Place::Scene(_) => Text::LocalizationCheckOpen,
            Place::Table => Text::LocalizationCheckShowKey,
        };
        match &row.finding {
            Found::Text(Finding::NoKey(text)) => (
                format!(
                    "{place}{} · {} · “{}”",
                    Text::LocalizationCheckNoKey.plain(),
                    object(text),
                    text.text
                ),
                action.plain().into(),
                Some(action),
            ),
            Found::Text(Finding::MissingKey(text)) => (
                format!(
                    "{place}{} · {} · {}",
                    Text::LocalizationCheckMissingKey.plain(),
                    object(text),
                    text.key
                ),
                action.plain().into(),
                Some(action),
            ),
            Found::Text(Finding::UnknownAction { text, action: id }) => (
                format!(
                    "{place}{} · {} · {id}",
                    Text::LocalizationCheckUnknownAction.plain(),
                    object(text),
                ),
                action.plain().into(),
                Some(action),
            ),
            Found::Text(Finding::UnknownActionInString {
                key,
                language,
                action: id,
            }) => (
                format!(
                    "{} · {key} · {language} · {id}",
                    Text::LocalizationCheckUnknownAction.plain()
                ),
                action.plain().into(),
                Some(action),
            ),
            Found::Text(Finding::Untranslated { key, language }) => (
                format!(
                    "{} · {key} · {language}",
                    Text::LocalizationCheckUntranslated.plain()
                ),
                action.plain().into(),
                Some(action),
            ),
            Found::Asset(problem) => {
                let store = self.assets.as_ref();
                let names = [
                    localized_assets::asset_name(store, &problem.asset),
                    problem.language.as_deref().unwrap_or(""),
                    localized_assets::asset_name(store, &problem.id),
                ];
                let mut names: Vec<_> = names.into_iter().filter(|name| !name.is_empty()).collect();
                names.dedup();
                (
                    format!("{} · {}", names.join(" · "), problem.reason.text()),
                    Text::LocalizedAssetShow.plain().into(),
                    Some(Text::LocalizedAssetShow),
                )
            }
            Found::Unreadable(problem) => (
                format!("{place}{}", Text::LocalizationCheckUnreadable.plain()),
                problem.clone(),
                None,
            ),
        }
    }
}

#[cfg(test)]
#[path = "component_localization_check_tests.rs"]
mod tests;
