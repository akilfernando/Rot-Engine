//! One change to the settings files of one or more assets: labels, or the
//! import settings of several textures or sounds. The project worker writes
//! every file or none and imports each changed file again. The change, its
//! Undo and its Redo are one step each.
use super::ComponentWorkspace;
use crate::bridge::CommitLease;
use crate::scene_editor::project_assets::{ImportEditsResult, ImportProgress, ProjectAssets};
use crate::strings::Text;
use eframe::egui;
use rot_assets::{ImportEdit, ImportValue};
use rot_scene::component_scene::{ProjectFileEdit, ProjectPlayerEdit};
use rot_scene::SceneError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

/// One side of a batch's Undo step: each asset's own value, not the file.
/// The field name differs from the other histories', so each history entry
/// reads back as its own kind.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportEditsHistory {
    import_edits: Vec<ImportState>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportState {
    id: String,
    source: String,
    value: ImportValue,
}

impl ImportEditsHistory {
    fn edit(edits: &[ImportEdit]) -> Result<ProjectPlayerEdit, SceneError> {
        let side = |value: fn(&ImportEdit) -> &ImportValue| {
            serde_json::to_vec(&Self {
                import_edits: edits
                    .iter()
                    .map(|edit| ImportState {
                        id: edit.id.clone(),
                        source: edit.source.clone(),
                        value: value(edit).clone(),
                    })
                    .collect(),
            })
            .map(Into::into)
            .map_err(|error| SceneError::Invalid(error.to_string()))
        };
        Ok(ProjectPlayerEdit {
            before: side(|edit| &edit.before)?,
            after: side(|edit| &edit.after)?,
        })
    }

    /// The edits a history entry makes, or `None` for another kind of entry.
    /// `source` finds a file that moved since.
    pub(super) fn edits(
        edit: &ProjectPlayerEdit,
        source: impl Fn(&str) -> Option<String>,
    ) -> Option<Vec<ImportEdit>> {
        let before: Self = serde_json::from_slice(&edit.before).ok()?;
        let after: Self = serde_json::from_slice(&edit.after).ok()?;
        Some(
            before
                .import_edits
                .into_iter()
                .zip(after.import_edits)
                .map(|(before, after)| ImportEdit {
                    source: source(&before.id).unwrap_or(before.source),
                    id: before.id,
                    before: before.value,
                    after: after.value,
                })
                .collect(),
        )
    }
}

pub(super) enum Purpose {
    Edit(Text),
    /// The next Undo or Redo step, on the way to history position `target`.
    History {
        undo: bool,
        revision: u64,
        target: usize,
    },
}

/// The AI request that asked for a batch.
struct Reply {
    token: String,
    commit: CommitLease,
    app: Option<String>,
}

/// A batch on the project worker. Dropping it with its scene cancels it: the
/// files go back to what the scene's history says.
pub(super) struct PendingImports {
    pub(super) cancel: Arc<AtomicBool>,
    progress: Arc<ImportProgress>,
    result: Receiver<ImportEditsResult>,
    finished: Option<ImportEditsResult>,
    edits: Vec<ImportEdit>,
    /// Files the batch writes, which its progress counts.
    files: usize,
    purpose: Purpose,
    reply: Option<Reply>,
}

impl Drop for PendingImports {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl PendingImports {
    pub(super) fn status(&self) -> String {
        let files = match self.progress.total.load(Ordering::Acquire) {
            0 => self.files,
            total => total,
        };
        Text::AssetBatchProgress
            .plain()
            .replace(
                "{done}",
                &self.progress.done.load(Ordering::Acquire).to_string(),
            )
            .replace("{total}", &files.to_string())
    }
}

type Failure = (String, String);

fn distinct<'a>(values: impl Iterator<Item = &'a str>) -> usize {
    values.collect::<BTreeSet<_>>().len()
}

fn failed(code: &str, message: &str) -> Failure {
    (code.to_owned(), message.to_owned())
}

impl ComponentWorkspace {
    /// An import, a file operation or a batch is on the project worker.
    pub(super) fn asset_worker_busy(&self) -> bool {
        self.asset_import.is_some() || self.asset_batch.is_some()
    }

    /// Start a batch from the editor. Values that stay the same are left out.
    pub(super) fn queue_import_edits(&mut self, label: Text, edits: Vec<ImportEdit>) {
        match self.start_import_edits(Purpose::Edit(label), edits) {
            Ok(()) => self.asset_import_error = None,
            Err((_, message)) => self.asset_import_error = Some(message),
        }
    }

    /// Start a batch for an AI request, which is answered when it is done.
    #[cfg(target_os = "linux")]
    pub(super) fn queue_import_edits_for(
        &mut self,
        token: &str,
        label: Text,
        edits: Vec<ImportEdit>,
        lease: crate::bridge::RequestLease,
    ) {
        if let Err(failure) = self.check_import_edits(&edits) {
            lease.respond(self.ai_response(token, Err(failure)));
            return;
        }
        let app = lease.client_display_name();
        let Ok(commit) = lease.try_commit() else {
            return;
        };
        if edits.iter().all(|edit| edit.before == edit.after) {
            commit.complete(self.ai_response(token, Ok(self.batch_reply(0))));
            return;
        }
        match self.start_import_edits(Purpose::Edit(label), edits) {
            Ok(()) => {
                if let Some(pending) = &mut self.asset_batch {
                    pending.reply = Some(Reply {
                        token: token.to_owned(),
                        commit,
                        app,
                    });
                }
            }
            Err(failure) => commit.complete(self.ai_response(token, Err(failure))),
        }
    }

    /// `asset_texture_settings` for several assets, sounds or labels.
    #[cfg(target_os = "linux")]
    pub(super) fn dispatch_asset_batch(
        &mut self,
        token: &str,
        args: &Value,
        lease: crate::bridge::RequestLease,
    ) {
        let browser = &self.asset_browser;
        let edits = self.guarded_store(token, args).and_then(|store| {
            crate::scene_editor::asset_commands::import_edits(store, args, |id| {
                browser
                    .can_label(&[id.to_owned()])
                    .then(|| browser.row_source_for(id))
                    .flatten()
                    .map(|source| crate::scene_editor::asset_commands::Named {
                        source,
                        labels: browser.labels_of(id).to_vec(),
                        address: browser.address_of(id).to_owned(),
                    })
            })
        });
        match edits {
            Ok(edits) => {
                let labels = edits
                    .iter()
                    .all(|edit| matches!(edit.after, ImportValue::Labels(_)));
                let addresses = edits
                    .iter()
                    .all(|edit| matches!(edit.after, ImportValue::Address(_)));
                let label = if labels {
                    Text::AssetLabels
                } else if addresses {
                    Text::AssetAddress
                } else {
                    Text::AssetImportSettings
                };
                self.queue_import_edits_for(token, label, edits, lease);
            }
            Err(failure) => {
                lease.respond(self.ai_response(token, Err(failure)));
            }
        }
    }

    fn batch_reply(&self, changed: usize) -> Value {
        json!({
            "changed": changed,
            "asset_revision": self
                .assets
                .as_ref()
                .map_or(0, rot_assets::AssetStore::revision)
                .to_string(),
        })
    }

    fn check_import_edits(&self, edits: &[ImportEdit]) -> Result<(), Failure> {
        if self.prefab_stage.is_some() {
            return Err(failed(
                "prefab_stage_active",
                Text::PrefabFinishStage.plain(),
            ));
        }
        if self.asset_import_busy() || self.ai_visual_script_write.is_some() {
            return Err(failed("asset_busy", Text::AssetOperationBusy.plain()));
        }
        if self.authored_edit_pending() {
            return Err(failed(
                "drafts_pending",
                "Finish the pending editor change first.",
            ));
        }
        // Labels and addresses change nothing a running game reads: Play
        // took the addresses it has when it started.
        if self.runtime.in_play_mode() && edits.iter().any(|edit| edit.after.changes_import()) {
            return Err(failed("play_active", Text::AssetBatchStopPlay.plain()));
        }
        if self.asset_watcher.is_none() {
            return Err(failed(
                "assets_unavailable",
                "The project asset worker is unavailable.",
            ));
        }
        Ok(())
    }

    fn start_import_edits(
        &mut self,
        purpose: Purpose,
        mut edits: Vec<ImportEdit>,
    ) -> Result<(), Failure> {
        edits.retain(|edit| edit.before != edit.after);
        if edits.is_empty() {
            return Ok(());
        }
        let job = edits.clone();
        self.start_batch(purpose, edits, |worker, cancel, progress| {
            worker.edit_imports(job, cancel, progress)
        })
    }

    /// Hand a batch to the project worker. `edits` are the ones known now.
    pub(super) fn start_batch(
        &mut self,
        purpose: Purpose,
        edits: Vec<ImportEdit>,
        submit: impl FnOnce(
            &mut ProjectAssets,
            Arc<AtomicBool>,
            Arc<ImportProgress>,
        ) -> Result<Receiver<ImportEditsResult>, String>,
    ) -> Result<(), Failure> {
        self.check_import_edits(&edits)?;
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(ImportProgress::default());
        let worker = self.asset_watcher.as_mut().expect("checked above");
        let result = submit(worker, cancel.clone(), progress.clone())
            .map_err(|error| failed("asset_busy", &error))?;
        self.asset_batch = Some(PendingImports {
            cancel,
            progress,
            result,
            finished: None,
            files: distinct(edits.iter().map(|edit| edit.source.as_str())),
            edits,
            purpose,
            reply: None,
        });
        Ok(())
    }

    /// Start the next Undo or Redo step when it is a batch, which would hold
    /// up the editor for as long as its files take to write.
    pub(super) fn start_import_history(&mut self, undo: bool, target: usize) -> bool {
        let Some(ProjectFileEdit::Player(edit)) = self.session.pending_project_file(undo) else {
            return false;
        };
        let Some(edits) =
            ImportEditsHistory::edits(edit, |id| self.asset_browser.row_source_for(id))
        else {
            return false;
        };
        let purpose = Purpose::History {
            undo,
            revision: self.session.revision(),
            target,
        };
        if let Err((_, message)) = self.start_import_edits(purpose, edits) {
            self.error = Some(message);
        }
        true
    }

    pub(in crate::scene_editor) fn poll_import_edits(&mut self, ctx: &egui::Context) {
        let Some(mut pending) = self.asset_batch.take() else {
            return;
        };
        if pending.finished.is_none() {
            pending.finished = match pending.result.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err(super::super::project_assets::ImportEditsFailure {
                        message: "The project asset worker stopped.".into(),
                        cancelled: false,
                    }))
                }
            };
        }
        // A drag in progress keeps the revision it started from.
        if pending.finished.is_none() || self.authored_edit_pending() {
            self.asset_batch = Some(pending);
            return;
        }
        // The worker sends its snapshot before the result.
        self.poll_assets(ctx);
        let outcome = match pending.finished.take().expect("checked above") {
            Ok(None) => self.finish_import_edits(&pending),
            Ok(Some(mut plan)) => {
                pending.edits = std::mem::take(&mut plan.edits);
                let changed = distinct(pending.edits.iter().map(|edit| edit.id.as_str()));
                let finished = if changed == 0 {
                    Ok(())
                } else {
                    self.finish_import_edits(&pending)
                };
                self.report_import_scripts(&plan, changed);
                finished
            }
            Err(failure) if failure.cancelled && pending.reply.is_none() => {
                self.console.push(
                    crate::console::Level::Info,
                    "Assets",
                    Text::AssetBatchCancelled.plain(),
                );
                Ok(())
            }
            Err(failure) => Err(failure.message),
        };
        // One asset can have both its labels and its settings changed.
        let changed = distinct(pending.edits.iter().map(|edit| edit.id.as_str()));
        match pending.reply.take() {
            Some(reply) => {
                let answer = outcome
                    .map(|()| self.batch_reply(changed))
                    .map_err(|message| ("asset_error".to_owned(), message));
                reply
                    .commit
                    .complete(self.ai_response(&reply.token, answer));
            }
            None => match (outcome, &pending.purpose) {
                (Ok(()), Purpose::Edit(_)) => self.asset_import_error = None,
                (Ok(()), Purpose::History { .. }) => {}
                (Err(message), Purpose::Edit(_)) => self.asset_import_error = Some(message),
                (Err(message), Purpose::History { .. }) => self.error = Some(message),
            },
        }
        ctx.request_repaint();
    }

    /// Give a written batch its history step.
    fn finish_import_edits(&mut self, pending: &PendingImports) -> Result<(), String> {
        let current = self.session.revision();
        let text = |error: SceneError| error.to_string();
        let history = ImportEditsHistory::edit(&pending.edits).map_err(text)?;
        match pending.purpose {
            Purpose::History {
                undo,
                revision,
                target,
            } if revision == current => {
                self.session
                    .move_history_with_project(
                        current,
                        undo,
                        |_| Err(SceneError::Invalid("Not a prefab step.".into())),
                        |_| Ok(()),
                    )
                    .map_err(text)?;
                self.refresh();
                self.navigate_history(target);
            }
            // The scene was edited meanwhile, so the step is no longer next.
            // The files changed back: that is a step of its own.
            Purpose::History { .. } => {
                self.session
                    .edit_project_player(
                        current,
                        Text::AssetImportSettings.plain(),
                        history,
                        || Ok(()),
                    )
                    .map_err(text)?;
            }
            Purpose::Edit(label) => {
                self.session
                    .edit_project_player(current, label.plain(), history, || Ok(()))
                    .map_err(text)?;
                if let Some(reply) = &pending.reply {
                    self.note_ai_edit(current, label, reply.app.clone());
                }
            }
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "component_asset_batch_tests.rs"]
mod tests;
