//! Find Uses across the project: a background search of the saved scenes,
//! prefabs, materials and project settings, plus the open scene, for one
//! asset. The Delete dialog shows the same list.
use super::ComponentWorkspace;
use crate::{editor_theme, strings::Text};
use eframe::egui;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

pub(in crate::scene_editor) use super::project_uses_scan as scan;

use scan::{FileKind, InstanceUse, Instances, ProjectUses, Query};

/// One running or finished search.
pub(in crate::scene_editor) struct Search {
    pub(in crate::scene_editor) id: String,
    pub(in crate::scene_editor) source: String,
    /// Uses in the open scene, counted when the search started.
    open_scene: usize,
    unsaved: bool,
    result: Arc<Mutex<Option<ProjectUses>>>,
    cancel: Arc<AtomicBool>,
    /// Show the Find Uses window; a Delete search only feeds its dialog.
    pub(in crate::scene_editor) window: bool,
    /// Offer Select All Instances: a Find Uses window over an open scene,
    /// not a prefab open in Prefab Mode.
    select_all: bool,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// A row's text, such as `Scene · level-1.scene.json · 3 uses`.
fn row_label(kind: FileKind, file: &str, count: usize) -> String {
    let kind = match kind {
        FileKind::Scene => Text::ProjectUsesScene,
        FileKind::Prefab => Text::ProjectUsesPrefab,
        FileKind::Material => Text::ProjectUsesMaterial,
        FileKind::ProjectSettings => Text::ProjectUsesSettings,
    };
    format!("{} · {file} · {count}", kind.plain())
}

/// What a click on a row asks for.
pub(in crate::scene_editor) enum Pick {
    OpenScene(String),
    Select(String),
    OpenSceneUses,
    /// Open a saved scene, then select this object in it.
    OpenSceneObject(String, String),
    /// Open a prefab in Prefab Mode, then select this object in it.
    OpenPrefabObject(String, String),
    /// Select this object in the open scene.
    SelectObject(String),
    /// Select these objects in the open scene.
    SelectAll(Vec<String>),
}

/// An instance row's text: `Lantern · Market Stall`, with `inside Market
/// Stall` when another prefab placed in the file brings it.
fn instance_label(instance: &InstanceUse) -> String {
    let path = if instance.path.is_empty() {
        Text::ComponentSceneRoot.plain().to_owned()
    } else {
        let prefix = if instance.path_truncated {
            "… / "
        } else {
            ""
        };
        format!("{prefix}{}", instance.path.join(" / "))
    };
    let mut text = format!("{} · {path}", instance.name);
    if let Some(inside) = &instance.inside {
        text.push_str(" · ");
        text.push_str(
            &Text::ProjectUsesInside
                .plain()
                .replace("{prefab}", super::prefab_marks::display_name(inside)),
        );
    }
    text
}

/// An indented instance row. Outside the Find Uses window (the Delete and
/// Apply All dialogs) it is text to read, not a control.
fn instance_row(ui: &mut egui::Ui, instance: &InstanceUse, hover: Option<Text>) -> bool {
    ui.horizontal(|ui| {
        ui.add_space(crate::ui_kit::tokens::SPACE_L);
        match hover {
            Some(hover) => ui
                .selectable_label(false, instance_label(instance))
                .on_hover_text(hover.plain())
                .clicked(),
            None => {
                ui.label(instance_label(instance));
                false
            }
        }
    })
    .inner
}

impl Search {
    /// Start the search on a background thread. With `instances` (a
    /// prefab) it also lists the prefab's instances.
    pub(in crate::scene_editor) fn start_with(
        ctx: &egui::Context,
        root: PathBuf,
        (id, source): (String, String),
        (open_scene, unsaved): (usize, bool),
        window: bool,
        instances: Option<Instances>,
    ) -> Self {
        let select_all = window
            && instances
                .as_ref()
                .is_some_and(|instances| instances.open_scene.is_some());
        let result = Arc::new(Mutex::new(None));
        let cancel = Arc::new(AtomicBool::new(false));
        let (sink, stop, ctx, query_id, query_source) = (
            Arc::clone(&result),
            Arc::clone(&cancel),
            ctx.clone(),
            id.clone(),
            source.clone(),
        );
        let spawned = std::thread::Builder::new()
            .name("rot-find-uses".into())
            .spawn(move || {
                let found = scan::find_with(
                    &root,
                    &Query {
                        id: &query_id,
                        source: &query_source,
                    },
                    instances.as_ref(),
                    &|| stop.load(Ordering::Relaxed),
                );
                if let Ok(mut slot) = sink.lock() {
                    *slot = Some(found);
                }
                ctx.request_repaint();
            });
        if spawned.is_err() {
            if let Ok(mut slot) = result.lock() {
                *slot = Some(ProjectUses {
                    unreadable: vec![(String::new(), "Couldn't start the search.".into())],
                    ..ProjectUses::default()
                });
            }
        }
        Self {
            id,
            source,
            open_scene,
            unsaved,
            result,
            cancel,
            window,
            select_all,
        }
    }

    pub(in crate::scene_editor) fn result(&self) -> Option<ProjectUses> {
        self.result.lock().ok()?.clone()
    }

    /// The list, shared by Find Uses and Delete. Returns a clicked row.
    pub(in crate::scene_editor) fn list_ui(&self, ui: &mut egui::Ui) -> Option<Pick> {
        let mut pick = None;
        let Some(result) = self.result() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(Text::ProjectUsesSearching.plain());
            });
            return None;
        };
        if self.open_scene > 0 || !result.open_instances.is_empty() {
            let label = if self.unsaved {
                Text::ProjectUsesOpenSceneUnsaved
            } else {
                Text::ProjectUsesOpenScene
            };
            let label = if self.open_scene > 0 {
                format!("{} · {}", label.plain(), self.open_scene)
            } else {
                label.plain().to_owned()
            };
            if ui.selectable_label(false, label).clicked() {
                pick = Some(Pick::OpenSceneUses);
            }
            for instance in &result.open_instances {
                if instance_row(
                    ui,
                    instance,
                    self.window.then_some(Text::ProjectUsesSelectHover),
                ) {
                    pick = Some(Pick::SelectObject(instance.object.clone()));
                }
            }
            if self.select_all && !result.open_instances.is_empty() {
                let select = ui
                    .horizontal(|ui| {
                        ui.add_space(crate::ui_kit::tokens::SPACE_L);
                        crate::ui_kit::button(ui, Text::ProjectUsesSelectAll.plain())
                            .on_hover_text(Text::ProjectUsesSelectAllHover.plain())
                    })
                    .inner;
                if select.clicked() {
                    pick = Some(Pick::SelectAll(
                        result
                            .open_instances
                            .iter()
                            .map(|instance| instance.object.clone())
                            .collect(),
                    ));
                }
            }
        }
        egui::ScrollArea::vertical()
            .max_height(280.0)
            .id_salt("project_uses_rows")
            .show(ui, |ui| {
                for row in &result.uses {
                    let mut label = row_label(row.kind, &row.file, row.count);
                    if row.count == 0 {
                        // Only instances inside another prefab name it here.
                        label.truncate(label.len() - " · 0".len());
                    }
                    let clicked = ui.selectable_label(false, label).clicked();
                    if clicked {
                        pick = match row.kind {
                            FileKind::Scene => Some(Pick::OpenScene(row.file.clone())),
                            FileKind::Prefab | FileKind::Material => {
                                Some(Pick::Select(row.file.clone()))
                            }
                            FileKind::ProjectSettings => None,
                        };
                    }
                    let hover = match row.kind {
                        FileKind::Scene => Text::ProjectUsesOpenSceneHover,
                        _ => Text::ProjectUsesOpenPrefabHover,
                    };
                    for instance in &row.instances {
                        if instance_row(ui, instance, self.window.then_some(hover)) {
                            let (file, object) = (row.file.clone(), instance.object.clone());
                            pick = Some(match row.kind {
                                FileKind::Scene => Pick::OpenSceneObject(file, object),
                                _ => Pick::OpenPrefabObject(file, object),
                            });
                        }
                    }
                }
            });
        if result.uses.is_empty() && self.open_scene == 0 {
            ui.label(Text::ProjectUsesNone.plain());
        }
        for (file, reason) in &result.unreadable {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{} {file}: {reason}", Text::ProjectUsesUnreadable.plain()),
            );
        }
        if result.truncated {
            ui.colored_label(ui.visuals().warn_fg_color, Text::ProjectUsesPartial.plain());
        }
        pick
    }
}

/// Count the open scene's uses of `id` or `source` the same way the saved
/// files are counted.
pub(in crate::scene_editor) fn open_scene_uses(
    scene: &rot_scene::component_scene::ComponentScene,
    id: &str,
    source: &str,
) -> usize {
    serde_json::to_value(scene)
        .map(|value| scan::count(&value, &Query { id, source }))
        .unwrap_or(0)
}

impl ComponentWorkspace {
    /// Start a search for the asset at `source`; `window` opens Find Uses.
    pub(in crate::scene_editor) fn begin_project_uses(
        &mut self,
        ctx: &egui::Context,
        id: String,
        source: String,
        window: bool,
    ) {
        let Some(root) = self.assets.as_ref().map(|store| store.root().to_owned()) else {
            return;
        };
        self.asset_browser.project_uses = Some(self.uses_search(ctx, root, id, source, window));
    }

    /// What a prefab search needs: the prefab files the editor holds and,
    /// outside Prefab Mode, the open scene. `None` for any other asset.
    pub(in crate::scene_editor) fn prefab_instances_query(
        &self,
        id: &str,
        open_scene: Option<Value>,
    ) -> Option<Instances> {
        self.prefab_files.contains_key(id).then(|| Instances {
            prefabs: self
                .prefab_files
                .values()
                .map(|file| (file.id.clone(), file.source.clone(), file.bytes.clone()))
                .collect(),
            // In Prefab Mode the open document is the prefab, not a scene.
            open_scene: open_scene.filter(|_| self.prefab_stage.is_none()),
        })
    }

    /// A search for the asset `id` at `source`. For a prefab it also lists
    /// the prefab's instances in the saved files and the open scene.
    pub(in crate::scene_editor) fn uses_search(
        &self,
        ctx: &egui::Context,
        root: PathBuf,
        id: String,
        source: String,
        window: bool,
    ) -> Search {
        let value = serde_json::to_value(self.session.scene()).ok();
        let open_scene = value.as_ref().map_or(0, |value| {
            scan::count(
                value,
                &Query {
                    id: &id,
                    source: &source,
                },
            )
        });
        let instances = self.prefab_instances_query(&id, value);
        Search::start_with(
            ctx,
            root,
            (id, source),
            (open_scene, self.session.is_dirty()),
            window,
            instances,
        )
    }

    /// Select `ids` in the open scene, as Select All does for the Hierarchy.
    pub(in crate::scene_editor) fn select_instances(&mut self, ids: Vec<String>) {
        if self.prefab_stage.is_some() {
            return;
        }
        let present: std::collections::HashSet<&str> = self
            .session
            .scene()
            .objects
            .iter()
            .map(|object| object.id.as_str())
            .collect();
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| present.contains(id.as_str()))
            .collect();
        if ids.is_empty() {
            return;
        }
        self.asset_browser.selected = None;
        self.hierarchy_search_reveal = ids.first().cloned();
        self.selection_anchor = ids.first().cloned();
        self.selection = ids.into_iter().collect();
        self.rebuild_draft();
    }

    pub(in crate::scene_editor) fn show_project_uses(&mut self, ctx: &egui::Context) {
        let Some(search) = self
            .asset_browser
            .project_uses
            .as_ref()
            .filter(|search| search.window)
        else {
            return;
        };
        let mut close = false;
        let mut pick = None;
        egui::Modal::new(egui::Id::unique("project_uses"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 48.0).clamp(260.0, 520.0));
                ui.heading(Text::ProjectUsesTitle.plain());
                ui.label(&search.source);
                pick = search.list_ui(ui);
                close = ui.button(Text::TextureUsesClose.plain()).clicked();
            });
        close |= ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        close |= self.pick_project_use(pick, ctx);
        if close {
            self.asset_browser.project_uses = None;
        }
    }

    /// Act on a Find Uses row. True when the window should close.
    pub(in crate::scene_editor) fn pick_project_use(
        &mut self,
        pick: Option<Pick>,
        ctx: &egui::Context,
    ) -> bool {
        let id = self
            .asset_browser
            .project_uses
            .as_ref()
            .map(|search| search.id.clone())
            .unwrap_or_default();
        let mut close = false;
        match pick {
            Some(Pick::OpenScene(file)) => {
                if let Some(store) = self.assets.as_ref() {
                    self.open_path = Some(store.root().join(file).display().to_string());
                }
                close = true;
            }
            Some(Pick::Select(file)) => {
                if let Some(row) = self.asset_browser.row_id_for(&file) {
                    self.asset_browser.selected = Some(row);
                }
                close = true;
            }
            Some(Pick::OpenSceneObject(file, object)) => {
                let path = super::project_directory(&self.path).join(file);
                let here = path == self.path
                    && self.prefab_stage.is_none()
                    && self
                        .session
                        .scene()
                        .objects
                        .iter()
                        .any(|item| item.id == object);
                if here {
                    self.select_and_reveal_hierarchy(object, ctx);
                } else {
                    // The Open Scene path asks about unsaved changes first.
                    self.open_path = Some(path.display().to_string());
                    self.asset_browser.uses_reveal = Some((path, object));
                }
                close = true;
            }
            Some(Pick::OpenPrefabObject(file, object)) => {
                let asset = self
                    .prefab_files
                    .values()
                    .find(|prefab| prefab.source == file)
                    .map(|prefab| prefab.id.clone());
                if let Some(asset) = asset {
                    let result = self.open_prefab_stage(&asset);
                    if result.is_ok() {
                        self.select_and_reveal_hierarchy(object, ctx);
                    }
                    self.report_prefab_result(Text::PrefabOpenError, result);
                }
                close = true;
            }
            Some(Pick::SelectObject(object)) => {
                if self.prefab_stage.is_none() {
                    self.select_and_reveal_hierarchy(object, ctx);
                }
                close = true;
            }
            Some(Pick::SelectAll(ids)) => {
                self.select_instances(ids);
                close = true;
            }
            Some(Pick::OpenSceneUses) => {
                if let Some(kind) = self
                    .assets
                    .as_ref()
                    .and_then(|store| store.asset_info(&id))
                    .map(|info| info.kind)
                    .filter(|kind| {
                        matches!(
                            kind,
                            rot_assets::AssetKind::Texture | rot_assets::AssetKind::Script
                        )
                    })
                {
                    self.begin_asset_uses(id, kind);
                    close = true;
                }
            }
            None => {}
        }
        close
    }

    /// The asset's project path from the catalog, its models, or the
    /// browser's rows (materials and prefabs).
    fn asset_source(&self, id: &str) -> Option<String> {
        let store = self.assets.as_ref()?;
        store
            .asset_info(id)
            .map(|info| info.source.clone())
            .or_else(|| store.model(id).map(|model| model.source.clone()))
            .or_else(|| self.asset_browser.row_source_for(id))
            .or_else(|| self.prefab_files.get(id).map(|file| file.source.clone()))
    }

    /// MCP `asset_find_uses` and `asset_import_scale`. Find Uses reads the
    /// saved files on this call, within the scan's bounds.
    pub(in crate::scene_editor) fn dispatch_asset_project_op(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Value {
        let failed = |code: &str, message: &str| (code.to_owned(), message.to_owned());
        let result = (|| {
            let map = args
                .as_object()
                .ok_or_else(|| failed("invalid_arguments", "Expected object arguments"))?;
            let (required, optional): (&[&str], &[&str]) = if op == "asset_find_uses" {
                (&["asset_id"], &[])
            } else {
                (
                    &["expected_session_token", "expected_revision", "asset_id"],
                    &["import_scale", "lods", "retarget_from"],
                )
            };
            if map
                .keys()
                .any(|key| !required.contains(&key.as_str()) && !optional.contains(&key.as_str()))
                || required.iter().any(|key| !map.contains_key(*key))
                || !optional.is_empty() && !optional.iter().any(|key| map.contains_key(*key))
            {
                return Err(failed("invalid_arguments", "Unknown or missing argument"));
            }
            if op == "asset_import_scale" {
                if map["expected_session_token"].as_str() != Some(token) {
                    return Err(failed("stale_session", "Inspect the open scene again."));
                }
                let revision = crate::scene_editor::asset_commands::decimal(
                    &map["expected_revision"],
                    "expected_revision",
                )?;
                if revision != self.session.revision() {
                    return Err(failed(
                        "stale_revision",
                        "Inspect the current scene revision again.",
                    ));
                }
            }
            let id = map["asset_id"]
                .as_str()
                .ok_or_else(|| failed("invalid_arguments", "asset_id must be a string"))?
                .to_owned();
            let store = self.assets.as_ref().ok_or_else(|| {
                failed("assets_unavailable", "Wait for the project assets to load.")
            })?;
            let root = store.root().to_owned();
            let source = self
                .asset_source(&id)
                .ok_or_else(|| failed("unknown_asset", "No asset has this ID."))?;
            if let Some(from) = map.get("retarget_from") {
                if map.contains_key("import_scale") || map.contains_key("lods") {
                    return Err(failed(
                        "invalid_arguments",
                        "Set retarget_from in its own call.",
                    ));
                }
                let from = from
                    .as_array()
                    .and_then(|from| {
                        from.iter()
                            .map(|id| id.as_str().map(str::to_owned))
                            .collect::<Option<Vec<_>>>()
                    })
                    .ok_or_else(|| {
                        failed(
                            "invalid_arguments",
                            "retarget_from must be a list of model IDs",
                        )
                    })?;
                self.set_model_retarget(&id, &from)
                    .map_err(|message| failed("asset_error", &message))?;
                return Ok(json!({
                    "asset_id": id,
                    "source": source,
                    "retarget_from": from,
                    "reimport": "The Assets watcher re-imports the model and bakes its copies.",
                }));
            }
            if op == "asset_import_scale" {
                let lods = map
                    .get("lods")
                    .map(|lods| {
                        lods.as_array()
                            .and_then(|lods| {
                                lods.iter()
                                    .map(|ratio| ratio.as_f64().map(|ratio| ratio as f32))
                                    .collect::<Option<Vec<_>>>()
                            })
                            .ok_or_else(|| {
                                failed("invalid_arguments", "lods must be a list of numbers")
                            })
                    })
                    .transpose()?;
                let Some(scale) = map.get("import_scale") else {
                    let lods = lods.unwrap_or_default();
                    self.set_model_lods(&id, &lods)
                        .map_err(|message| failed("asset_error", &message))?;
                    return Ok(json!({
                        "asset_id": id,
                        "source": source,
                        "lods": lods,
                        "reimport": "The Assets watcher re-imports the model from its sidecar.",
                    }));
                };
                let scale = scale
                    .as_f64()
                    .map(|scale| rot_assets::ImportScale(scale as f32))
                    .ok_or_else(|| failed("invalid_arguments", "import_scale must be a number"))?;
                // The same check as the Inspector, read on this call. The
                // full list of files follows the refusal.
                let saved = self
                    .assets
                    .as_ref()
                    .map(|store| super::component_import_scale::saved_placements(store, &id))
                    .unwrap_or_else(|| Ok(Vec::new()));
                self.set_import_scale(&id, Some(scale), &saved)
                    .map_err(|message| {
                        let detail = match &saved {
                            Ok(files)
                                if super::component_import_scale::saved_refusal(&saved)
                                    .as_ref()
                                    == Some(&message) =>
                            {
                                format!("{message} Files: {}.", files.join(", "))
                            }
                            _ => message,
                        };
                        failed("asset_error", &detail)
                    })?;
                if let Some(lods) = &lods {
                    self.set_model_lods(&id, lods)
                        .map_err(|message| failed("asset_error", &message))?;
                }
                return Ok(json!({
                    "asset_id": id,
                    "source": source,
                    "import_scale": scale.0,
                    "lods": lods,
                    "reimport": "The Assets watcher re-imports the asset from its sidecar.",
                }));
            }
            let open_value = serde_json::to_value(self.session.scene()).ok();
            let instances = self.prefab_instances_query(&id, open_value);
            let found = scan::find_with(
                &root,
                &Query {
                    id: &id,
                    source: &source,
                },
                instances.as_ref(),
                &|| false,
            );
            let open = open_scene_uses(self.session.scene(), &id, &source);
            // Instances of a prefab, only when there are any.
            let listed = |instances: &[InstanceUse]| {
                (!instances.is_empty()).then(|| {
                    instances
                        .iter()
                        .map(|instance| {
                            let mut item = json!({
                                "object_id": instance.object,
                                "name": instance.name,
                                "path": instance.path,
                            });
                            if instance.path_truncated {
                                item["path_truncated"] = json!(true);
                            }
                            if let Some(inside) = &instance.inside {
                                item["inside_prefab"] = json!(inside);
                            }
                            item
                        })
                        .collect::<Vec<_>>()
                })
            };
            let kind = |kind: FileKind| match kind {
                FileKind::Scene => "scene",
                FileKind::Prefab => "prefab",
                FileKind::Material => "material",
                FileKind::ProjectSettings => "project_settings",
            };
            let mut open_scene = json!({"uses": open, "unsaved_changes": self.session.is_dirty()});
            if let Some(instances) = listed(&found.open_instances) {
                open_scene["instances"] = json!(instances);
            }
            Ok(json!({
                "asset_id": id,
                "source": source,
                "open_scene": open_scene,
                "files": found.uses.iter().map(|row| {
                    let mut file = json!({
                        "kind": kind(row.kind), "file": row.file, "uses": row.count,
                    });
                    if let Some(instances) = listed(&row.instances) {
                        file["instances"] = json!(instances);
                    }
                    file
                }).collect::<Vec<_>>(),
                "unreadable": found.unreadable.iter().map(|(file, reason)| json!({
                    "file": file, "reason": reason,
                })).collect::<Vec<_>>(),
                "files_read": found.files_read,
                "partial": found.truncated,
            }))
        })();
        self.ai_response(token, result)
    }
}

#[cfg(test)]
#[path = "project_uses_instances_tests.rs"]
mod instance_tests;
