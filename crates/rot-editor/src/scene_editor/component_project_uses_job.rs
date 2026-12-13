//! A Find Uses request belongs to one document and one accepted asset.
//! Share the same background work between the dialog and approved clients.
use super::{scan, ComponentWorkspace, ProjectUses, Query};
use crate::bridge::RequestLease;
use crate::scene_editor::{project_scenes::Job, project_startup::ProjectDirectory};
use eframe::egui;
use serde_json::Value;
use std::{cell::OnceCell, path::PathBuf, sync::atomic::Ordering};

#[derive(PartialEq, Eq)]
struct Asset {
    source: String,
    hash: Option<String>,
}

#[derive(PartialEq, Eq)]
struct Scope {
    incarnation: u64,
    epoch: u64,
    project: Result<ProjectDirectory, String>,
    path: PathBuf,
    revision: u64,
    dirty: bool,
    prefab: bool,
    catalog: Option<rot_assets::AssetStateIdentity>,
    asset: Option<Asset>,
}

impl Scope {
    fn capture(editor: &ComponentWorkspace, id: &str) -> Self {
        Self {
            incarnation: editor.workspace_incarnation,
            epoch: editor.document_epoch,
            project: editor.startup_project.clone(),
            path: editor.path.clone(),
            revision: editor.session.revision(),
            dirty: editor.session.is_dirty(),
            prefab: editor.prefab_stage.is_some(),
            catalog: editor.assets.as_ref().map(|store| store.state_identity()),
            asset: editor.search_asset(id),
        }
    }
}

pub(in crate::scene_editor) struct Search {
    pub(in crate::scene_editor) id: String,
    pub(in crate::scene_editor) source: String,
    /// Delete and Apply All only use the embedded list.
    pub(in crate::scene_editor) window: bool,
    pub(super) select_all: bool,
    pub(super) show_scene_details: bool,
    scope: Scope,
    job: Result<Job<ProjectUses>, String>,
    result: OnceCell<ProjectUses>,
}

impl Search {
    pub(super) fn unsaved(&self) -> bool {
        self.scope.dirty
    }

    pub(super) fn current(&self, editor: &ComponentWorkspace) -> bool {
        self.scope == Scope::capture(editor, &self.id)
            && self
                .scope
                .asset
                .as_ref()
                .is_some_and(|asset| asset.source == self.source)
    }

    pub(in crate::scene_editor) fn result(&self) -> Option<&ProjectUses> {
        if self.result.get().is_none() {
            let report = match &self.job {
                Ok(job) => job.poll()?,
                Err(message) => Err(message.clone()),
            };
            let _ = self.result.set(report.unwrap_or_else(ProjectUses::failure));
        }
        self.result.get()
    }
}

pub(in crate::scene_editor) struct PendingUses {
    token: String,
    request: RequestLease,
    search: Search,
}

fn failed(code: &str, message: &str) -> (String, String) {
    (code.to_owned(), message.to_owned())
}

impl ComponentWorkspace {
    fn search_asset(&self, id: &str) -> Option<Asset> {
        if self.asset_browser.ambiguous_search_id(id) {
            return None;
        }
        if let Some(store) = &self.assets {
            if let Some(info) = store.asset_info(id) {
                return Some(Asset {
                    source: info.source.clone(),
                    hash: info.hash.clone(),
                });
            }
            if let Some(model) = store.model(id) {
                return Some(Asset {
                    source: model.source.clone(),
                    hash: Some(model.hash.clone()),
                });
            }
        }
        let (source, hash) = if let Some(file) = self.prefab_files.get(id) {
            (&file.source, &file.hash)
        } else if let Some(file) = self.material_files.get(id) {
            (&file.source, &file.hash)
        } else if let Some((file, _)) = self.broken_material_files.get(id) {
            (&file.source, &file.hash)
        } else {
            let file = self
                .animation_clip_files
                .get(id)
                .or_else(|| self.timeline_files.get(id))?;
            (&file.source, &file.hash)
        };
        Some(Asset {
            source: source.clone(),
            hash: Some(hash.clone()),
        })
    }

    pub(in crate::scene_editor) fn selected_uses_asset(&self) -> Option<(String, String)> {
        let id = self.asset_browser.selected.as_ref()?;
        let asset = self.search_asset(id)?;
        self.asset_browser
            .matches_search_row(id, &asset.source)
            .then(|| (id.clone(), asset.source))
    }

    pub(in crate::scene_editor) fn uses_search(
        &self,
        ctx: &egui::Context,
        id: String,
        source: String,
        window: bool,
    ) -> Search {
        let scope = Scope::capture(self, &id);
        let show_scene_details = window
            && self
                .assets
                .as_ref()
                .and_then(|store| store.asset_info(&id))
                .is_some_and(|info| {
                    matches!(
                        info.kind,
                        rot_assets::AssetKind::Texture | rot_assets::AssetKind::Script
                    )
                });
        let scene = self.session.shared_scene();
        let mut instances = self.prefab_instances_query(&id, None);
        let select_all = window && !scope.prefab && instances.is_some();
        let path = self.path.clone();
        let project = scope.project.clone();
        let prefab = scope.prefab;
        let (query_id, query_source) = (id.clone(), source.clone());
        let job = Job::start(ctx, move |cancel| {
            let project = project?;
            let stopped = || cancel.load(Ordering::Relaxed);
            if stopped() {
                return Err("Search cancelled.".into());
            }
            let active = if window && !prefab {
                if !project.direct_sibling(&path) {
                    return Err("The open scene is outside the current project.".into());
                }
                Some(
                    path.file_name()
                        .and_then(|s| s.to_str())
                        .ok_or("The open scene name is invalid.")?,
                )
            } else {
                None
            };
            let query = Query {
                id: &query_id,
                source: &query_source,
            };
            let value = serde_json::to_value(scene.as_ref()).map_err(|e| e.to_string())?;
            let open = scan::count(&value, &query);
            if let Some(links) = &mut instances {
                if !prefab {
                    links.open_scene = Some(value);
                }
            }
            let mut found = scan::find_in(&project, active, &query, instances.as_ref(), &stopped);
            found.open_scene = open;
            Ok(found)
        });
        Search {
            id,
            source,
            window,
            scope,
            select_all,
            show_scene_details,
            job,
            result: OnceCell::new(),
        }
    }

    pub(in crate::scene_editor) fn clear_ai_uses(&mut self) {
        self.ai_asset_uses = None;
    }

    pub(in crate::scene_editor) fn dispatch_ai_uses(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        request: RequestLease,
    ) {
        if request.is_expired() {
            return;
        }
        self.poll_ai_uses();
        let job = (|| {
            if self.ai_asset_uses.is_some() {
                return Err(failed(
                    "asset_search_busy",
                    "A reference search is already running.",
                ));
            }
            if self.prefab_stage.is_some() {
                return Err(failed(
                    "prefab_stage_active",
                    "Return to the project scene to find uses.",
                ));
            }
            let map = args
                .as_object()
                .ok_or_else(|| failed("invalid_arguments", "Expected object arguments"))?;
            if map.len() != 1 || !map.contains_key("asset_id") {
                return Err(failed("invalid_arguments", "Unknown or missing argument"));
            }
            let id = map["asset_id"]
                .as_str()
                .ok_or_else(|| failed("invalid_arguments", "asset_id must be a string"))?;
            if self.assets.is_none() {
                return Err(failed(
                    "assets_unavailable",
                    "Wait for the project assets to load.",
                ));
            }
            let asset = self
                .search_asset(id)
                .ok_or_else(|| failed("unknown_asset", "No unique asset has this ID."))?;
            Ok(self.uses_search(ctx, id.to_owned(), asset.source, true))
        })();
        match job {
            Ok(search) => {
                self.ai_asset_uses = Some(PendingUses {
                    token: token.into(),
                    request,
                    search,
                })
            }
            Err(error) => {
                request.respond(self.ai_response(token, Err(error)));
            }
        }
    }

    pub(in crate::scene_editor) fn poll_ai_uses(&mut self) {
        let Some(pending) = self.ai_asset_uses.take() else {
            return;
        };
        if pending.request.is_expired() {
            return;
        }
        let answer = if !pending.search.current(self) {
            Err(failed(
                "stale_session",
                "The scene or asset changed. Inspect it again.",
            ))
        } else if let Some(result) = pending.search.result() {
            Ok(super::uses_reply(&pending.search, result))
        } else {
            self.ai_asset_uses = Some(pending);
            return;
        };
        if !pending.request.is_expired() {
            pending
                .request
                .respond(self.ai_response(&pending.token, answer));
        }
    }
}
