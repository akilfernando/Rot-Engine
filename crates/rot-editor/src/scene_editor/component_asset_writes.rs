//! Deferred asset writes on the active v23 project's worker.
use super::component_sound_audition::SoundSettingsHistory;
use super::ComponentWorkspace;
use crate::bridge::{CommitLease, RequestLease};
#[cfg(target_os = "linux")]
use crate::scene_editor::asset_commands;
use crate::scene_editor::{asset_inspection, project_assets::AssetWrite};
use crate::strings::Text;
use eframe::egui;
use rot_assets::{AssetMutation, AssetOutcome, AssetStateIdentity, SoundImportSettings};
use rot_scene::component_scene::ProjectPlayerEdit;
use serde_json::{json, Value};
use std::sync::mpsc::TryRecvError;

pub(super) struct PendingWrite {
    token: String,
    scene_revision: u64,
    catalog: AssetStateIdentity,
    worker: AssetWrite,
    phase: Phase,
    history: Option<ProjectPlayerEdit>,
    app: Option<String>,
}

enum Phase {
    Preparing(Option<RequestLease>),
    Publishing(Option<CommitLease>),
}

#[cfg(target_os = "linux")]
pub(in crate::scene_editor) fn supported(op: &str) -> bool {
    matches!(op, "asset_import" | "asset_refresh")
}

impl ComponentWorkspace {
    #[cfg(target_os = "linux")]
    pub(in crate::scene_editor) fn dispatch_asset_write(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        let result = (|| {
            let map = asset_commands::asset_arguments(op, args)?;
            if args["expected_session_token"].as_str() != Some(token) {
                return Err((
                    "stale_session".into(),
                    "Inspect the open scene again.".into(),
                ));
            }
            let revision =
                asset_commands::decimal(&args["expected_revision"], "expected_revision")?;
            let asset_revision = asset_commands::decimal(
                &args["expected_asset_revision"],
                "expected_asset_revision",
            )?;
            if revision != self.session.revision() {
                return Err((
                    "stale_revision".into(),
                    "Inspect the current scene revision again.".into(),
                ));
            }
            let store = self.assets.as_ref().ok_or_else(|| {
                (
                    "assets_unavailable".to_owned(),
                    "Wait for the project assets to load.".to_owned(),
                )
            })?;
            if asset_revision != store.revision() {
                return Err((
                    "stale_asset_revision".into(),
                    "Inspect the project assets again.".into(),
                ));
            }
            let mutation = asset_commands::asset_mutation(store, op, args, map)?;
            self.prepare_asset_write(mutation, lease.deadline())
        })();
        match result {
            Ok(mut pending) => {
                pending.token = token.into();
                pending.app = lease.client_display_name();
                pending.phase = Phase::Preparing(Some(lease));
                self.ai_asset_write = Some(pending);
            }
            Err(failure) => {
                lease.respond(self.ai_response(token, Err(failure)));
            }
        }
    }

    pub(super) fn queue_sound_settings(&mut self, id: String, settings: SoundImportSettings) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        match self.prepare_asset_write(AssetMutation::SetSoundSettings { id, settings }, deadline) {
            Ok(pending) => {
                self.ai_asset_write = Some(pending);
                self.asset_import_error = None;
            }
            Err((_, message)) => self.asset_import_error = Some(message),
        }
    }

    fn prepare_asset_write(
        &self,
        mutation: AssetMutation,
        deadline: std::time::Instant,
    ) -> Result<PendingWrite, (String, String)> {
        let failed = |code: &str, message: &str| (code.to_owned(), message.to_owned());
        #[cfg(target_os = "linux")]
        let importing = self.asset_import.is_some();
        #[cfg(windows)]
        let importing = false;
        if self.ai_asset_write.is_some() || importing {
            return Err(failed("asset_busy", "An asset operation is running."));
        }
        if self.ai_transition_pending() || self.authored_edit_pending() {
            return Err(failed(
                "drafts_pending",
                "Finish the pending editor change first.",
            ));
        }
        let store = self
            .assets
            .as_ref()
            .ok_or_else(|| failed("assets_unavailable", "Wait for the project assets to load."))?;
        let history = if let AssetMutation::SetSoundSettings { id, settings } = &mutation {
            if !self.input_action_editable() {
                return Err(failed("play_active", Text::AudioStopPlay.plain()));
            }
            let before = store
                .asset_info(id)
                .ok_or_else(|| failed("asset_error", "Sound asset is unavailable."))?;
            if before.source.starts_with("Assets/") {
                SoundSettingsHistory::edit(before, *settings)
                    .map_err(|error| failed("asset_error", &error.to_string()))?
            } else {
                // Catalog-only imports have no project sidecar history.
                None
            }
        } else {
            None
        };
        let scene_revision = self.session.revision();
        if history.is_some() {
            if scene_revision == u64::MAX {
                return Err(failed("asset_error", "The scene revision is exhausted."));
            }
            self.session
                .scene()
                .validate()
                .map_err(|error| failed("asset_error", &error.to_string()))?;
        }
        let request = store
            .request_at(store.revision(), mutation)
            .map_err(|error| failed("asset_error", &error.to_string()))?;
        let watcher = self.asset_watcher.as_ref().ok_or_else(|| {
            failed(
                "assets_unavailable",
                "The project asset worker is unavailable.",
            )
        })?;
        let worker = watcher
            .write_asset(request, deadline)
            .map_err(|error| failed("asset_busy", &error))?;
        Ok(PendingWrite {
            token: String::new(),
            scene_revision,
            catalog: store.state_identity(),
            worker,
            phase: Phase::Preparing(None),
            history,
            app: None,
        })
    }

    pub(in crate::scene_editor) fn poll_asset_write(&mut self, ctx: &egui::Context, paused: bool) {
        let Some(mut pending) = self.ai_asset_write.take() else {
            return;
        };
        // Snapshots are sent before completion. Take the most recent one
        // before checking an admission token or returning an accepted write.
        self.poll_assets(ctx);
        match pending.phase {
            Phase::Preparing(lease) => {
                if lease.as_ref().is_some_and(RequestLease::is_expired) {
                    return;
                }
                let refusal = if paused && lease.is_some() {
                    Some(("ai_paused", "The creator paused AI edits."))
                } else if self.session.revision() != pending.scene_revision {
                    Some((
                        "stale_revision",
                        "The scene changed during asset preparation.",
                    ))
                } else if self.ai_transition_pending()
                    || self.authored_edit_pending()
                    || (pending.history.is_some() && self.runtime.in_play_mode())
                {
                    Some(("drafts_pending", "Finish the pending editor change first."))
                } else if self
                    .assets
                    .as_ref()
                    .is_none_or(|store| !store.matches_identity(&pending.catalog))
                {
                    Some((
                        "stale_asset_revision",
                        "The project assets changed during preparation.",
                    ))
                } else {
                    None
                };
                if let Some((code, message)) = refusal {
                    self.asset_prepare_failure(
                        &pending.token,
                        lease,
                        (code.into(), message.into()),
                    );
                    return;
                }
                match pending.worker.prepared.try_recv() {
                    Ok(()) => {
                        let commit = match lease {
                            Some(lease) => match lease.try_commit() {
                                Ok(commit) => Some(commit),
                                Err(_) => return,
                            },
                            None => None,
                        };
                        if pending.worker.publish.try_send(()).is_ok() {
                            pending.phase = Phase::Publishing(commit);
                            self.ai_asset_write = Some(pending);
                            ctx.request_repaint();
                        } else {
                            self.asset_publish_reply(&pending.token, commit, Err(worker_stopped()));
                        }
                    }
                    Err(TryRecvError::Empty) => {
                        pending.phase = Phase::Preparing(lease);
                        self.ai_asset_write = Some(pending);
                    }
                    Err(TryRecvError::Disconnected) => match pending.worker.result.try_recv() {
                        Ok(Err(message)) => self.asset_prepare_failure(
                            &pending.token,
                            lease,
                            ("asset_error".into(), message),
                        ),
                        Err(TryRecvError::Empty) => {
                            pending.phase = Phase::Preparing(lease);
                            self.ai_asset_write = Some(pending);
                        }
                        _ => self.asset_prepare_failure(&pending.token, lease, worker_stopped()),
                    },
                }
            }
            Phase::Publishing(commit) => match pending.worker.result.try_recv() {
                Ok(outcome) => {
                    self.poll_assets(ctx);
                    let reply = outcome
                        .map_err(|message| ("asset_error".into(), message))
                        .and_then(|published| {
                            if let Some(history) = pending.history.take() {
                                self.session
                                    .edit_project_player(
                                        pending.scene_revision,
                                        Text::AssetImportSettings.plain(),
                                        history,
                                        || Ok(()),
                                    )
                                    .map_err(|error| ("asset_error".into(), error.to_string()))?;
                                if commit.is_some() {
                                    self.note_ai_edit(
                                        pending.scene_revision,
                                        Text::AssetImportSettings,
                                        pending.app.take(),
                                    );
                                }
                            }
                            let revision = self
                                .assets
                                .as_ref()
                                .map_or(0, rot_assets::AssetStore::revision);
                            let mut info = json!({"asset_revision":revision.to_string()});
                            if let Some(warning) = published.warning {
                                info["warning"] = json!(warning);
                            }
                            match published.outcome {
                                AssetOutcome::Asset(asset) => info["asset"] = json!(asset),
                                AssetOutcome::Model(model) => {
                                    info["model"] = asset_inspection::model_summary(&model)
                                }
                            }
                            Ok(info)
                        });
                    self.asset_publish_reply(&pending.token, commit, reply);
                }
                Err(TryRecvError::Empty) => {
                    pending.phase = Phase::Publishing(commit);
                    self.ai_asset_write = Some(pending);
                }
                Err(TryRecvError::Disconnected) => {
                    self.asset_publish_reply(&pending.token, commit, Err(worker_stopped()));
                }
            },
        }
    }

    fn asset_prepare_failure(
        &mut self,
        token: &str,
        lease: Option<RequestLease>,
        failure: (String, String),
    ) {
        if let Some(lease) = lease {
            lease.respond(self.ai_response(token, Err(failure)));
        } else {
            self.asset_import_error = Some(failure.1);
        }
    }

    fn asset_publish_reply(
        &mut self,
        token: &str,
        commit: Option<CommitLease>,
        reply: Result<Value, (String, String)>,
    ) {
        if let Some(commit) = commit {
            commit.complete(self.ai_response(token, reply));
        } else {
            self.asset_import_error = reply.err().map(|(_, message)| message);
        }
    }

    pub(super) fn sound_settings_busy(&self) -> bool {
        self.ai_asset_write.is_some()
    }

    pub(super) fn asset_publish_pending(&self) -> bool {
        self.ai_asset_write
            .as_ref()
            .is_some_and(|pending| matches!(pending.phase, Phase::Publishing(_)))
    }
}

fn worker_stopped() -> (String, String) {
    (
        "assets_unavailable".into(),
        "The asset worker stopped.".into(),
    )
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::workspace::Action;
    use rot_scene::{
        component_scene::{ComponentScene, ComponentSession, HistoryOrigin},
        Scene, Session,
    };
    use std::{
        fs,
        time::{Duration, Instant},
    };

    #[test]
    fn retiring_the_host_cancels_preparation_and_finishes_authorized_publication() {
        use crate::bridge::tests::{approved, frame};
        use crate::scene_editor::{Host, OpenedScene, SceneEditor};

        for (close, authorized) in [(false, false), (false, true), (true, false), (true, true)] {
            let old = tempfile::tempdir().unwrap();
            let next = tempfile::tempdir().unwrap();
            let source = old.path().join("scene.json");
            let destination = next.path().join("scene.json");
            for (path, id) in [(&source, "source"), (&destination, "destination")] {
                ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap())
                    .unwrap()
                    .save_new(path)
                    .unwrap();
            }
            fs::write(
                old.path().join("Triangle.obj"),
                "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
            )
            .unwrap();
            let ctx = egui::Context::default();
            let mut host = Host {
                editor: SceneEditor::with_component_for_test(
                    source.clone(),
                    ComponentSession::open(&source).unwrap(),
                ),
                input: Default::default(),
                bridge: None,
            };
            host.connect_adapter(&ctx).unwrap();
            let (mut client, binding) = approved(host.bridge.as_ref().unwrap());
            let nonce = host.editor.connection_incarnation.clone();
            let token = host.editor.scene_guard_token(&nonce);
            let deadline = Instant::now() + Duration::from_secs(5);
            let workspace = host.editor.component.as_mut().unwrap();
            while workspace.assets_loading() {
                assert!(Instant::now() < deadline);
                workspace.poll_assets(&ctx);
                std::thread::sleep(Duration::from_millis(1));
            }
            let request = frame(
                &binding,
                "asset_import",
                json!({
                    "expected_session_token": token,
                    "expected_revision": workspace.session.revision().to_string(),
                    "expected_asset_revision": workspace.assets.as_ref().unwrap().revision().to_string(),
                    "asset_id": "triangle",
                    "source": "Triangle.obj",
                }),
            );
            crate::connection::send(&mut client, &request).unwrap();
            assert_eq!(
                host.bridge
                    .as_mut()
                    .unwrap()
                    .wait_for_request(deadline)
                    .as_deref(),
                Some("asset_import")
            );
            host.service_bridge(&ctx);
            let workspace = host.editor.component.as_mut().unwrap();
            assert!(
                workspace.ai_asset_write.is_some(),
                "request never reached preparation"
            );
            if authorized {
                while !workspace.asset_publish_pending() {
                    assert!(Instant::now() < deadline);
                    workspace.poll_asset_write(&ctx, false);
                    assert!(
                        workspace.ai_asset_write.is_some(),
                        "request refused before publication"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            if close {
                host.disconnect_adapter();
                host.editor.component_recovery_close = Some(host.editor.recovery.retire());
                host.editor.component_close_maintenance(&ctx);
                assert!(!host.editor.close_ready_to_exit);
            } else {
                host.editor
                    .open_document(OpenedScene::open(&destination).unwrap());
                assert!(host.component_replacement_pending());
            }
            assert!(host.editor.connection_draining());
            while host.bridge.is_some()
                || host.component_replacement_pending()
                || (close && !host.editor.close_ready_to_exit)
            {
                assert!(
                    Instant::now() < deadline,
                    "old workspace failed to drain (close={close}, authorized={authorized})"
                );
                host.logic_tick(&ctx);
                std::thread::sleep(Duration::from_millis(1));
            }
            let receipts = host.terminal_connection_receipts();
            assert_eq!(
                receipts.len(),
                usize::from(authorized),
                "close={close}, authorized={authorized}, receipts={receipts:?}, published={}",
                old.path().join("Triangle.obj.rotmeta").exists()
            );
            if authorized {
                assert_eq!(
                    receipts[0]["result"]["asset"]["id"], "triangle",
                    "{receipts:?}"
                );
            }
            assert_eq!(old.path().join("Triangle.obj.rotmeta").exists(), authorized);
            assert!(!next.path().join("Triangle.obj.rotmeta").exists());
            assert_eq!(
                host.editor.component.as_ref().unwrap().ai_document().0,
                if close {
                    source.as_path()
                } else {
                    destination.as_path()
                }
            );
        }
    }

    #[test]
    fn native_and_approved_sound_edits_share_chronological_undo() {
        use rot_assets::{SoundEncoding, SoundLoadType};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("sound-edits")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        fs::create_dir(root.join("Assets")).unwrap();
        fs::write(
            root.join("Assets/beep.wav"),
            b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0@\x1f\0\0\x80>\0\0\x02\0\x10\0data\x02\0\0\0\0\0",
        ).unwrap();
        let sidecar = root.join("Assets/beep.wav.rotmeta");
        fs::write(&sidecar, br#"{"id":"beep"}"#).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let wait = |editor: &mut ComponentWorkspace,
                    mut done: Box<dyn FnMut(&ComponentWorkspace) -> bool>| {
            let limit = Instant::now() + Duration::from_secs(5);
            while !done(editor) {
                assert!(
                    Instant::now() < limit,
                    "waiting for accepted sound settings"
                );
                editor.poll_asset_write(&ctx, false);
                editor.poll_assets(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut editor, Box::new(|editor| !editor.assets_loading()));
        let high = SoundImportSettings {
            encoding: SoundEncoding::FlacHigh,
            ..Default::default()
        };
        let economy = SoundImportSettings {
            load_type: Some(SoundLoadType::Streaming),
            encoding: SoundEncoding::FlacEconomy,
        };
        let has_settings = |settings| {
            Box::new(move |editor: &ComponentWorkspace| {
                !editor.sound_settings_busy()
                    && editor
                        .assets
                        .as_ref()
                        .unwrap()
                        .asset_info("beep")
                        .unwrap()
                        .sound_settings()
                        == settings
            })
        };
        editor.queue_sound_settings("beep".into(), high);
        wait(&mut editor, has_settings(high));
        assert_eq!(editor.session.revision(), 1);
        assert!(!editor.session.is_dirty());
        editor.command(Action::CreateEmpty);
        assert!(editor.session.is_dirty());
        let args = json!({
            "expected_session_token":"test-token",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
            "asset_id":"beep", "sound_compression":"flac",
            "sound_quality":"economy", "sound_load_type":"streaming"
        });
        assert_eq!(editor.recent_ai_asset_edit(), None);
        let (lease, mut reply, _authority) = crate::bridge::owned_test_lease_from_app(
            Instant::now() + Duration::from_secs(5),
            Some("codex-mcp-client"),
        );
        editor.dispatch_asset_write("test-token", "asset_refresh", &args, lease);
        wait(&mut editor, has_settings(economy));
        assert_eq!(reply().unwrap()["ok"], true);
        assert_eq!(editor.session.revision(), 3);
        assert_eq!(editor.session.history_position(), (3, 3));
        assert_eq!(
            editor.session.history_action(0).unwrap().origin,
            HistoryOrigin::Editor
        );
        let published = editor.session.history_action(2).unwrap();
        assert_eq!(published.origin, HistoryOrigin::Ai);
        assert_eq!(published.label, Some(Text::AssetImportSettings.plain()));
        assert_eq!(
            editor.recent_ai_asset_edit(),
            Some(("Codex", 3, [].as_slice()))
        );
        editor.prefab_history(3, true).unwrap();
        wait(&mut editor, has_settings(high));
        assert_eq!(editor.session.scene().objects.len(), 1);
        editor.prefab_history(4, true).unwrap();
        assert_eq!(editor.session.scene().objects.len(), 0);
        editor.prefab_history(5, true).unwrap();
        wait(&mut editor, has_settings(SoundImportSettings::default()));
        editor.prefab_history(6, false).unwrap();
        wait(&mut editor, has_settings(high));

        fs::write(
            &sidecar,
            br#"{"id":"beep","sound_encoding":"flac_balanced"}"#,
        )
        .unwrap();
        assert!(editor.prefab_history(7, true).is_err());
        assert_eq!(editor.session.revision(), 7);
        assert!(fs::read_to_string(&sidecar)
            .unwrap()
            .contains("flac_balanced"));
    }

    #[test]
    fn v23_asset_publication_requires_current_document_catalog_and_connection() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path();
        let path = project.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("assets")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        fs::write(
            project.join("Triangle.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        fs::create_dir(project.join("Assets")).unwrap();
        fs::write(
            project.join("Assets/Missing.obj.rotmeta"),
            r#"{"id":"reserved"}"#,
        )
        .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let deadline = || Instant::now() + Duration::from_secs(5);
        let await_frame = |limit| {
            assert!(Instant::now() < limit, "asset worker did not finish");
            std::thread::sleep(Duration::from_millis(5));
        };
        let limit = deadline();
        while editor.assets_loading() {
            editor.poll_assets(&ctx);
            await_frame(limit);
        }
        let arguments = |editor: &ComponentWorkspace, id| {
            json!({
                "expected_session_token":"test-token",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
                "asset_id":id,
                "source":"Triangle.obj",
            })
        };
        let run_until_reply =
            |editor: &mut ComponentWorkspace, reply: &mut dyn FnMut() -> Option<Value>| {
                let limit = deadline();
                loop {
                    editor.poll_asset_write(&ctx, false);
                    if let Some(result) = reply() {
                        return result;
                    }
                    await_frame(limit);
                }
            };
        let assert_clean = || {
            assert!(!project.join(".rot-assets.json").exists());
            assert!(!project.join(".rot-cache").exists());
            assert!(!project.join("Triangle.obj.rotmeta").exists());
        };

        let (lease, mut reply) = crate::bridge::preparing_test_lease(deadline());
        let mut wrong_catalog = arguments(&editor, "triangle");
        wrong_catalog["expected_asset_revision"] = json!("100");
        editor.dispatch_asset_write("test-token", "asset_import", &wrong_catalog, lease);
        assert_eq!(reply().unwrap()["error"]["code"], "stale_asset_revision");
        assert_clean();

        let (lease, mut reply) = crate::bridge::preparing_test_lease(deadline());
        editor.dispatch_asset_write(
            "test-token",
            "asset_import",
            &arguments(&editor, "triangle"),
            lease,
        );
        editor
            .ai_asset_write
            .as_ref()
            .unwrap()
            .worker
            .prepared
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        editor.command(Action::CreateEmpty);
        assert_eq!(
            run_until_reply(&mut editor, &mut reply)["error"]["code"],
            "stale_revision"
        );
        assert_clean();

        let (lease, _reply, authority) = crate::bridge::owned_test_lease(deadline());
        editor.dispatch_asset_write(
            "test-token",
            "asset_import",
            &arguments(&editor, "triangle"),
            lease,
        );
        editor
            .ai_asset_write
            .as_ref()
            .unwrap()
            .worker
            .prepared
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        authority.revoke();
        editor.poll_asset_write(&ctx, false);
        assert!(editor.ai_asset_write.is_none());
        assert_clean();

        let (lease, mut reply) = crate::bridge::preparing_test_lease(deadline());
        editor.dispatch_asset_write(
            "test-token",
            "asset_import",
            &arguments(&editor, "reserved"),
            lease,
        );
        let result = run_until_reply(&mut editor, &mut reply);
        assert!(
            result["error"]["message"]
                .as_str()
                .unwrap()
                .contains("reserved by another sidecar"),
            "{result}"
        );
        assert_clean();

        let (lease, mut reply) = crate::bridge::preparing_test_lease(deadline());
        editor.dispatch_asset_write(
            "test-token",
            "asset_import",
            &arguments(&editor, "triangle"),
            lease,
        );
        let result = run_until_reply(&mut editor, &mut reply);
        assert_eq!(result["result"]["asset"]["id"], "triangle", "{result}");
        assert_eq!(result["result"]["asset_revision"], "1");
        assert!(editor.meshes.contains_key("triangle"));
        let sidecar = fs::read_to_string(project.join("Triangle.obj.rotmeta")).unwrap();
        assert!(sidecar.contains("triangle"));
        assert!(sidecar.contains("flat"));
    }
}
