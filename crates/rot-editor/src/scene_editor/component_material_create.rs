//! Project material creation on Windows. Keep the editor's selection, binding
//! and approved reply pending until the asset worker confirms the new file.
use super::ComponentWorkspace;
use crate::bridge::{CommitLease, RequestLease};
use crate::scene_editor::material_commands::{exact_keys, id};
use crate::scene_editor::project_assets::{
    material_filename, material_starter_bytes, ConfirmedMaterial, MaterialRequest,
    MaterialRollback, MaterialSubmission,
};
use crate::scene_editor::project_startup::ProjectDirectory;
use crate::strings::Text;
use eframe::egui;
use rot_assets::{AssetStateIdentity, MaterialFile, MATERIAL_EXTENSION};
use rot_scene::SceneError;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

type Error = (String, String);

pub(super) struct ManualMaterialTarget {
    project: ProjectDirectory,
    ancestors: Vec<MaterialFile>,
    folder_id: Option<[u64; 3]>,
}

enum Caller {
    Assets,
    Promote(String),
    Approved { token: String, commit: CommitLease },
}

struct Admission {
    target: ManualMaterialTarget,
    prepared: MaterialSubmission,
}

pub(super) struct Pending {
    caller: Caller,
    target: ManualMaterialTarget,
    revision: u64,
    epoch: u64,
    reply: Receiver<Result<ConfirmedMaterial, Error>>,
    rollback: Option<Box<MaterialRollback>>,
}

fn unavailable(message: impl ToString) -> Error {
    ("material_unavailable".into(), message.to_string())
}

impl ManualMaterialTarget {
    pub(super) fn base(project: &ProjectDirectory, folder_id: Option<[u64; 3]>) -> Self {
        Self {
            project: project.clone(),
            ancestors: Vec::new(),
            folder_id,
        }
    }

    fn verify(&self, editor: &ComponentWorkspace) -> Result<(), String> {
        if editor.startup_project.as_ref().ok() != Some(&self.project)
            || editor
                .assets
                .as_ref()
                .is_none_or(|store| store.root() != self.project.root())
            || self.ancestors.iter().any(|file| {
                editor.material_files.get(&file.id) != Some(file)
                    || !editor.material_resolved.contains_key(&file.id)
            })
        {
            return Err(Text::AssetChanged.plain().into());
        }
        Ok(())
    }
}

impl ComponentWorkspace {
    pub(super) fn manual_material_target<'a>(
        &'a self,
        folder: &Path,
        mut parent: Option<&'a str>,
    ) -> Result<ManualMaterialTarget, String> {
        let project = self.startup_project.clone()?;
        let mut ancestors = Vec::new();
        while let Some(id) = parent {
            let file = self
                .material_files
                .get(id)
                .ok_or(Text::MaterialTargetChanged.plain())?;
            let resolved = self
                .material_resolved
                .get(id)
                .ok_or(Text::MaterialTargetChanged.plain())?;
            ancestors.push(file.clone());
            parent = resolved
                .instance
                .as_ref()
                .map(|instance| instance.parent.as_str());
        }
        let folder_id = self.asset_browser.folder_ids.get(folder).copied();
        let target = ManualMaterialTarget {
            project,
            ancestors,
            folder_id,
        };
        target.verify(self)?;
        Ok(target)
    }

    pub(in crate::scene_editor) fn material_create_publishing(&self) -> bool {
        self.material_create.is_some()
    }

    pub(super) fn manual_material_create_publishing(&self) -> bool {
        self.material_create
            .as_ref()
            .is_some_and(|job| matches!(job.caller, Caller::Assets))
    }

    fn prepare_new_material(
        &self,
        target: ManualMaterialTarget,
        mut request: MaterialRequest,
    ) -> Result<Admission, Error> {
        if !self.can_start_asset_creation() {
            return Err((
                "assets_busy".into(),
                Text::AssetOperationBusy.plain().into(),
            ));
        }
        target.verify(self).map_err(unavailable)?;
        request.ancestors.clone_from(&target.ancestors);
        let prepared = MaterialSubmission {
            project: target.project.clone(),
            folder_id: target.folder_id,
            request,
            catalog: self
                .assets
                .as_ref()
                .expect("checked store")
                .state_identity(),
        };
        Ok(Admission { target, prepared })
    }

    fn queue_new_material(&mut self, job: Admission, caller: Caller) -> Result<(), String> {
        let reply = self
            .asset_watcher
            .as_ref()
            .expect("checked worker")
            .create_material(job.prepared);
        match reply {
            Ok(reply) => {
                self.asset_import_error = None;
                self.material_create = Some(Pending {
                    target: job.target,
                    caller,
                    reply,
                    revision: self.session.revision(),
                    epoch: self.document_epoch,
                    rollback: None,
                });
                Ok(())
            }
            Err(error) => {
                if let Caller::Approved { token, commit } = caller {
                    commit.complete(self.ai_response(&token, Err(unavailable(&error))));
                }
                Err(error)
            }
        }
    }

    pub(super) fn submit_new_material(
        &mut self,
        catalog: &AssetStateIdentity,
        target: ManualMaterialTarget,
        parent: PathBuf,
        name: String,
    ) -> Result<(), String> {
        if self
            .assets
            .as_ref()
            .is_none_or(|store| !store.matches_identity(catalog))
        {
            return Err(Text::AssetChanged.plain().into());
        }
        let filename = material_filename(&name)?;
        let stem = filename
            .strip_suffix(MATERIAL_EXTENSION)
            .expect("material file");
        let bytes =
            material_starter_bytes(stem, target.ancestors.first().map(|file| file.id.clone()))?;
        let request = MaterialRequest {
            parent,
            name,
            id: self.new_material_asset_id(stem),
            bytes,
            numbered: false,
            create_assets: false,
            ancestors: Vec::new(),
        };
        let admitted = self
            .prepare_new_material(target, request)
            .map_err(|(_, error)| error)?;
        self.queue_new_material(admitted, Caller::Assets)
    }

    pub(super) fn queue_material_promotion(
        &mut self,
        revision: u64,
        old_id: &str,
        id: String,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<(), SceneError> {
        if self.session.revision() != revision {
            return Err(SceneError::Invalid(
                Text::MaterialTargetChanged.plain().into(),
            ));
        }
        let target = self
            .manual_material_target(Path::new("Assets"), None)
            .map_err(SceneError::Invalid)?;
        let admitted = self
            .prepare_new_material(
                target,
                MaterialRequest {
                    parent: PathBuf::from("Assets"),
                    name: name.to_owned(),
                    id,
                    bytes,
                    numbered: true,
                    create_assets: true,
                    ancestors: Vec::new(),
                },
            )
            .map_err(|(_, e)| SceneError::Invalid(e))?;
        self.queue_new_material(admitted, Caller::Promote(old_id.to_owned()))
            .map_err(SceneError::Invalid)
    }

    fn prepare_approved_material(&self, token: &str, args: &Value) -> Result<Admission, Error> {
        let invalid = || {
            (
                "invalid_arguments".into(),
                "Pass a parent, overrides and a new material ID.".into(),
            )
        };
        let map = args.as_object().ok_or_else(invalid)?;
        if !exact_keys(
            map,
            &[
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision",
                "material_id",
                "parent",
                "overrides",
            ],
            &[],
        ) {
            return Err(invalid());
        }
        self.guard_material_write(token, args)?;
        if self.prefab_stage.is_some() {
            return Err((
                "prefab_stage_active".into(),
                Text::PrefabFinishStage.plain().into(),
            ));
        }
        if self.remote_publication_blocked() {
            return Err((
                "drafts_pending".into(),
                Text::AssetOperationBusy.plain().into(),
            ));
        }
        let material_id = id(&args["material_id"])?;
        let parent = id(&args["parent"])?;
        let source = self.new_instance_source(material_id, parent, &args["overrides"])?;
        let target = self
            .manual_material_target(&source.folder, Some(parent))
            .map_err(unavailable)?;
        self.prepare_new_material(
            target,
            MaterialRequest {
                parent: source.folder,
                name: source.stem,
                id: material_id.to_owned(),
                bytes: source.bytes,
                numbered: true,
                create_assets: false,
                ancestors: Vec::new(),
            },
        )
    }

    pub(in crate::scene_editor) fn dispatch_material_create(
        &mut self,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        let admitted = match self.prepare_approved_material(token, args) {
            Ok(admitted) => admitted,
            Err(error) => {
                lease.respond(self.ai_response(token, Err(error)));
                return;
            }
        };
        let Ok(commit) = lease.try_commit() else {
            return;
        };
        // A queue failure completes the same lease with an error.
        let _ = self.queue_new_material(
            admitted,
            Caller::Approved {
                token: token.to_owned(),
                commit,
            },
        );
    }

    pub(in crate::scene_editor) fn poll_material_create(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<String> {
        let mut pending = self.material_create.take()?;
        if let Some(rollback) = pending.rollback.take() {
            let worker = self
                .asset_watcher
                .as_ref()
                .expect("creation retains its worker");
            match worker.discard_material(rollback) {
                Ok(reply) => pending.reply = reply,
                Err(rollback) => {
                    pending.rollback = Some(rollback);
                    self.material_create = Some(pending);
                    ctx.request_repaint_after(std::time::Duration::from_millis(20));
                    return None;
                }
            }
        }
        let mut confirmed = match pending.reply.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
                self.material_create = Some(pending);
                return None;
            }
            Err(TryRecvError::Disconnected) => {
                Err(unavailable(Text::AssetProjectUnavailable.plain()))
            }
            Ok(result) => result,
        };
        self.poll_assets(ctx);
        // Keep the complete receipt, including the held directories and files,
        // alive through the scene binding, browser selection or app response.
        let outcome = confirmed
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|created| {
                let file = &created.file;
                pending.target.verify(self).map_err(unavailable)?;
                if pending.epoch != self.document_epoch
                    || pending.revision != self.session.revision()
                {
                    return Err((
                        "stale_revision".into(),
                        format!("The scene changed before Rot could use {}.", file.source),
                    ));
                }
                if self.material_files.get(&file.id) != Some(file)
                    || !self.material_resolved.contains_key(&file.id)
                {
                    return Err(unavailable(format!(
                        "Could not confirm {} in Assets. Check the file before retrying.",
                        file.source
                    )));
                }
                Ok(file)
            });
        let result = outcome.and_then(|file| {
            match &pending.caller {
                Caller::Assets => {
                    self.select_created_material(file.id.clone(), Path::new(&file.source));
                    self.show_pane(super::Pane::Assets, false);
                }
                Caller::Promote(old_id) => {
                    let value = self.material_resolved[&file.id].material.clone();
                    self.validate_material_promotion(pending.revision, old_id, &value)
                        .map_err(unavailable)?;
                    self.bind_promoted_material(pending.revision, old_id, file.id.clone(), value)
                        .map_err(unavailable)?;
                    self.mark_materials_applied([&file.id]);
                    self.refresh();
                }
                Caller::Approved { .. } => {}
            }
            Ok(file.id.clone())
        });
        match (&mut confirmed, &result) {
            (Ok(created), Ok(_)) => created.accept(),
            (Ok(_), Err(error)) => {
                // A negative answer must allow an immediate retry with the
                // same ID. Wait for both held-file rollback and a fresh scan.
                pending.rollback = Some(Box::new(MaterialRollback {
                    receipt: confirmed.expect("confirmed publication"),
                    error: error.clone(),
                }));
                self.material_create = Some(pending);
                ctx.request_repaint();
                return None;
            }
            (Err(_), _) => {}
        }
        if let Caller::Approved { token, commit } = pending.caller {
            let receipt =
                result.map(|id| self.instance_report(&id, pending.revision, pending.revision));
            commit.complete(self.ai_response(&token, receipt));
            return None;
        }
        self.asset_import_error = result.err().map(|(_, message)| message);
        if self.asset_import_error.is_some() {
            self.stop_close_on_creation_failure();
        }
        self.asset_import_error.clone()
    }
}

#[cfg(test)]
#[path = "component_material_create/tests.rs"]
mod tests;
