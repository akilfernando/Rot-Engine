//! Find Uses across the project: a background search of the saved scenes,
//! prefabs, materials and project settings, plus the open scene, for one
//! asset. The Delete dialog shows the same list.
use super::ComponentWorkspace;
use crate::{editor_theme, strings::Text};
use eframe::egui;
use serde_json::{json, Value};
#[path = "component_project_uses_job.rs"]
mod job;
pub(in crate::scene_editor) use job::{PendingUses, Scope, Search};

pub(in crate::scene_editor) use super::project_uses_scan as scan;

use scan::{FileKind, InstanceUse, Instances, ProjectUses, Query};

/// Direct links and placements differ when a prefab contains a prefab.
fn usage_label(label: &str, count: usize, instances: usize) -> String {
    let direct = if count == 1 {
        Text::ProjectUsesOneDirect.plain().to_owned()
    } else {
        Text::ProjectUsesDirect
            .plain()
            .replace("{count}", &count.to_string())
    };
    if instances == 0 {
        return format!("{label} · {direct}");
    }
    let placements = if instances == 1 {
        Text::ProjectUsesOneInstance.plain().to_owned()
    } else {
        Text::ProjectUsesInstances
            .plain()
            .replace("{count}", &instances.to_string())
    };
    if count == instances {
        format!("{label} · {placements}")
    } else {
        format!("{label} · {placements} · {direct}")
    }
}

fn row_label(kind: FileKind, file: &str, count: usize, instances: usize) -> String {
    let kind = match kind {
        FileKind::Scene => Text::ProjectUsesScene,
        FileKind::Prefab => Text::ProjectUsesPrefab,
        FileKind::Material => Text::ProjectUsesMaterial,
        FileKind::Atlas => Text::ProjectUsesAtlas,
        FileKind::ProjectSettings => Text::ProjectUsesSettings,
        FileKind::LocalizedAssets => Text::LocalizedAssets,
    };
    usage_label(&format!("{} · {file}", kind.plain()), count, instances)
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
    /// The list, shared by Find Uses and Delete. Returns a clicked row.
    pub(in crate::scene_editor) fn list_ui(&self, ui: &mut egui::Ui) -> Option<Pick> {
        let mut pick = None;
        let height = (ui.ctx().content_rect().height() - 260.0).clamp(96.0, 360.0);
        let Some(result) = self.result() else {
            // Reserve the same space as the results. Moving the Close
            // button or rows under a pointer during a search is surprising.
            let pending = if self.window {
                height
            } else {
                ui.spacing().interact_size.y
            };
            ui.allocate_ui(egui::vec2(ui.available_width(), pending), |ui| {
                ui.set_min_height(pending);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(Text::ProjectUsesSearching.plain());
                });
            });
            return None;
        };
        let partial = result.truncated || !result.unreadable.is_empty();
        if partial {
            ui.colored_label(ui.visuals().warn_fg_color, Text::ProjectUsesPartial.plain());
        }
        egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, !self.window])
            .id_salt(("project_uses_rows", &self.id))
            .show(ui, |ui| {
                if result.open_scene > 0 || !result.open_instances.is_empty() {
                    let label = if self.unsaved() {
                        Text::ProjectUsesOpenSceneUnsaved
                    } else {
                        Text::ProjectUsesOpenScene
                    };
                    let label = usage_label(
                        label.plain(),
                        result.open_scene,
                        result.open_instances.len(),
                    );
                    if !self.show_scene_details {
                        ui.label(egui::RichText::new(label).strong());
                    } else if ui.selectable_label(false, label).clicked() {
                        pick = Some(Pick::OpenSceneUses);
                    }
                    for instance in &result.open_instances {
                        if instance_row(
                            ui,
                            instance,
                            self.navigable().then_some(Text::ProjectUsesSelectHover),
                        ) {
                            pick = Some(Pick::SelectObject(instance.object.clone()));
                        }
                    }
                    if self.select_all && !result.open_instances.is_empty() {
                        let select = ui
                            .horizontal(|ui| {
                                ui.add_space(crate::ui_kit::tokens::SPACE_L);
                                if partial {
                                    crate::ui_kit::button(ui, Text::ProjectUsesListed.plain())
                                } else {
                                    crate::ui_kit::button(ui, Text::ProjectUsesSelectAll.plain())
                                        .on_hover_text(Text::ProjectUsesSelectAllHover.plain())
                                }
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
                for row in &result.uses {
                    let label = row_label(row.kind, &row.file, row.count, row.instances.len());
                    let opens = !matches!(
                        row.kind,
                        FileKind::ProjectSettings | FileKind::LocalizedAssets
                    );
                    let clicked = if self.navigable() && opens {
                        ui.add(egui::Button::selectable(false, label).wrap())
                            .clicked()
                    } else {
                        ui.label(label);
                        false
                    };
                    if clicked {
                        pick = match row.kind {
                            FileKind::Scene => Some(Pick::OpenScene(row.file.clone())),
                            FileKind::Prefab | FileKind::Material | FileKind::Atlas => {
                                Some(Pick::Select(row.file.clone()))
                            }
                            FileKind::ProjectSettings | FileKind::LocalizedAssets => None,
                        };
                    }
                    let hover = match row.kind {
                        FileKind::Scene => Text::ProjectUsesOpenSceneHover,
                        _ => Text::ProjectUsesOpenPrefabHover,
                    };
                    let actionable = self.navigable()
                        && !result.unreadable.iter().any(|(path, _)| path == &row.file);
                    for instance in &row.instances {
                        if instance_row(ui, instance, actionable.then_some(hover)) {
                            let (file, object) = (row.file.clone(), instance.object.clone());
                            pick = Some(match row.kind {
                                FileKind::Scene => Pick::OpenSceneObject(file, object),
                                _ => Pick::OpenPrefabObject(file, object),
                            });
                        }
                    }
                }
                if result.uses.is_empty()
                    && result.open_scene == 0
                    && result.open_instances.is_empty()
                    && !result.truncated
                    && result.unreadable.is_empty()
                {
                    ui.label(Text::ProjectUsesNone.plain());
                }
                for (file, reason) in &result.unreadable {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("{} {file}: {reason}", Text::ProjectUsesUnreadable.plain()),
                    );
                }
            });
        pick
    }
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn uses_asset_at(
        &self,
        source: &std::path::Path,
    ) -> Option<(String, String)> {
        let id = self.asset_browser.row_id_for(source.to_str()?)?;
        self.listed_uses_asset(&id)
            .filter(|(_, path)| std::path::Path::new(path) == source)
    }

    /// Start a search for the asset at `source`; `window` opens Find Uses.
    pub(in crate::scene_editor) fn begin_project_uses(
        &mut self,
        ctx: &egui::Context,
        id: String,
        source: String,
        window: bool,
    ) {
        self.asset_browser.project_uses = Some(self.uses_search(ctx, id, source, window));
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
        self.current_folder = None;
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
        if !search.current(self) {
            self.asset_browser.project_uses = None;
            self.error = Some(Text::ProjectUsesChanged.plain().into());
            return;
        }
        let mut close = false;
        let mut pick = None;
        egui::Modal::new(egui::Id::unique("project_uses"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 48.0).clamp(260.0, 520.0));
                crate::ui_kit::dialog_heading(ui, Text::ProjectUsesTitle.plain());
                ui.label(&search.source);
                if !search.navigable() {
                    ui.label(Text::ProjectUsesStage.plain());
                }
                pick = search.list_ui(ui);
                close = crate::ui_kit::button(ui, Text::TextureUsesClose.plain()).clicked();
            });
        close |= ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if !close {
            close = self.pick_project_use(pick, ctx);
        }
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
        let Some(search) = self.asset_browser.project_uses.as_ref() else {
            return false;
        };
        if !search.current(self) {
            self.error = Some(Text::ProjectUsesChanged.plain().into());
            return true;
        }
        if search.result().is_none() || !search.navigable() {
            return false;
        }
        let id = search.id.clone();
        let mut close = false;
        match pick {
            Some(Pick::OpenScene(file)) => {
                self.open_uses_scene(&file, None, ctx);
                close = true;
            }
            Some(Pick::Select(file)) => {
                if let Some((row, _)) = self.uses_asset_at(std::path::Path::new(&file)) {
                    self.asset_browser.select_only(row);
                } else {
                    self.error = Some(Text::ProjectUsesTargetUnavailable.plain().into());
                }
                close = true;
            }
            Some(Pick::OpenSceneObject(file, object)) => {
                self.open_uses_scene(&file, Some(object), ctx);
                close = true;
            }
            Some(Pick::OpenPrefabObject(file, object)) => {
                let asset = self
                    .prefab_files
                    .values()
                    .find(|prefab| prefab.source == file)
                    .map(|prefab| prefab.id.clone());
                if let Some(asset) = asset {
                    // The search modal owns input up to this explicit pick.
                    // Release it before the Prefab Mode exclusion check.
                    self.asset_browser.project_uses = None;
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

    fn open_uses_scene(&mut self, file: &str, object: Option<String>, ctx: &egui::Context) {
        let Some(search) = self.asset_browser.project_uses.as_ref() else {
            return;
        };
        let pin = search
            .result()
            .and_then(|report| report.scene_pins.get(file))
            .cloned();
        let Some(pin) = pin else {
            self.error = Some(Text::ProjectUsesChanged.plain().into());
            return;
        };
        match self.startup_project.clone().and_then(|project| {
            crate::scene_editor::project_scenes::Picker::open_requested(
                ctx,
                project,
                &self.path,
                pin.with_search_selection(object, search.scope.clone()),
            )
        }) {
            Ok(picker) => self.scene_picker = Some(picker),
            Err(reason) => self.error = Some(reason),
        }
    }

    /// The asset's project path from the catalog, its models, or the
    /// browser's rows (materials and prefabs).
    #[cfg(target_os = "linux")]
    fn asset_source(&self, id: &str) -> Option<String> {
        let store = self.assets.as_ref()?;
        store
            .asset_info(id)
            .map(|info| info.source.clone())
            .or_else(|| store.model(id).map(|model| model.source.clone()))
            .or_else(|| self.asset_browser.row_source_for(id))
            .or_else(|| self.prefab_files.get(id).map(|file| file.source.clone()))
    }

    /// The existing import settings command remains limited to Linux.
    #[cfg(target_os = "linux")]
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
            debug_assert_eq!(op, "asset_import_scale");
            let required = ["expected_session_token", "expected_revision", "asset_id"];
            let optional = ["import_scale", "lods", "retarget_from", "humanoid"];
            if map
                .keys()
                .any(|key| !required.contains(&key.as_str()) && !optional.contains(&key.as_str()))
                || required.iter().any(|key| !map.contains_key(*key))
                || !optional.iter().any(|key| map.contains_key(*key))
            {
                return Err(failed("invalid_arguments", "Unknown or missing argument"));
            }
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
            let id = map["asset_id"]
                .as_str()
                .ok_or_else(|| failed("invalid_arguments", "asset_id must be a string"))?
                .to_owned();
            self.assets.as_ref().ok_or_else(|| {
                failed("assets_unavailable", "Wait for the project assets to load.")
            })?;
            let source = self
                .asset_source(&id)
                .ok_or_else(|| failed("unknown_asset", "No asset has this ID."))?;
            if let Some(humanoid) = map.get("humanoid") {
                if map.len() != required.len() + 1 {
                    return Err(failed("invalid_arguments", "Set humanoid in its own call."));
                }
                return self
                    .set_model_humanoid_from_agent(&id, humanoid)
                    .map(|mut result| {
                        result["asset_id"] = json!(id);
                        result["source"] = json!(source);
                        result
                    })
                    .map_err(|(code, message)| failed(code, &message));
            }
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
                            if super::component_import_scale::saved_refusal(&saved).as_ref()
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
            Ok(json!({
                "asset_id": id,
                "source": source,
                "import_scale": scale.0,
                "lods": lods,
                "reimport": "The Assets watcher re-imports the asset from its sidecar.",
            }))
        })();
        self.ai_response(token, result)
    }
}

fn uses_reply(search: &Search, found: &ProjectUses) -> Value {
    let id = &search.id;
    let source = &search.source;
    let open = found.open_scene;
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
        FileKind::Atlas => "sprite_atlas",
        FileKind::ProjectSettings => "project_settings",
        FileKind::LocalizedAssets => "localized_assets",
    };
    let mut open_scene = json!({"uses": open, "unsaved_changes": search.unsaved()});
    if let Some(instances) = listed(&found.open_instances) {
        open_scene["instances"] = json!(instances);
    }
    json!({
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
        "partial": found.truncated || !found.unreadable.is_empty(),
    })
}

#[cfg(test)]
#[path = "project_uses_instances_tests.rs"]
mod instance_tests;
