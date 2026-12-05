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

use scan::{FileKind, ProjectUses, Query};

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
}

impl Search {
    pub(in crate::scene_editor) fn start(
        ctx: &egui::Context,
        root: PathBuf,
        id: String,
        source: String,
        open_scene: usize,
        unsaved: bool,
        window: bool,
    ) -> Self {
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
                let found = scan::find(
                    &root,
                    &Query {
                        id: &query_id,
                        source: &query_source,
                    },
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
        if self.open_scene > 0 {
            let label = if self.unsaved {
                Text::ProjectUsesOpenSceneUnsaved
            } else {
                Text::ProjectUsesOpenScene
            };
            if ui
                .selectable_label(false, format!("{} · {}", label.plain(), self.open_scene))
                .clicked()
            {
                pick = Some(Pick::OpenSceneUses);
            }
        }
        egui::ScrollArea::vertical()
            .max_height(280.0)
            .id_salt("project_uses_rows")
            .show(ui, |ui| {
                for row in &result.uses {
                    let clicked = ui
                        .selectable_label(false, row_label(row.kind, &row.file, row.count))
                        .clicked();
                    if clicked {
                        pick = match row.kind {
                            FileKind::Scene => Some(Pick::OpenScene(row.file.clone())),
                            FileKind::Prefab | FileKind::Material => {
                                Some(Pick::Select(row.file.clone()))
                            }
                            FileKind::ProjectSettings => None,
                        };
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
        let open_scene = open_scene_uses(self.session.scene(), &id, &source);
        self.asset_browser.project_uses = Some(Search::start(
            ctx,
            root,
            id,
            source,
            open_scene,
            self.session.is_dirty(),
            window,
        ));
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
        let id = search.id.clone();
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
        if close {
            self.asset_browser.project_uses = None;
        }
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
            let allowed: &[&str] = if op == "asset_find_uses" {
                &["asset_id"]
            } else {
                &[
                    "expected_session_token",
                    "expected_revision",
                    "asset_id",
                    "import_scale",
                ]
            };
            if map.keys().any(|key| !allowed.contains(&key.as_str()))
                || allowed.iter().any(|key| !map.contains_key(*key))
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
            if op == "asset_import_scale" {
                let scale = map["import_scale"]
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
                return Ok(json!({
                    "asset_id": id,
                    "source": source,
                    "import_scale": scale.0,
                    "reimport": "The Assets watcher re-imports the asset from its sidecar.",
                }));
            }
            let found = scan::find(
                &root,
                &Query {
                    id: &id,
                    source: &source,
                },
                &|| false,
            );
            let open = open_scene_uses(self.session.scene(), &id, &source);
            let kind = |kind: FileKind| match kind {
                FileKind::Scene => "scene",
                FileKind::Prefab => "prefab",
                FileKind::Material => "material",
                FileKind::ProjectSettings => "project_settings",
            };
            Ok(json!({
                "asset_id": id,
                "source": source,
                "open_scene": {"uses": open, "unsaved_changes": self.session.is_dirty()},
                "files": found.uses.iter().map(|row| json!({
                    "kind": kind(row.kind), "file": row.file, "uses": row.count,
                })).collect::<Vec<_>>(),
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
