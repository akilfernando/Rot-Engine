//! Match a creator-reviewed build to its request without changing native build history.

use super::{BuildFailureKind, BuildOutcome, BuildUi, PublishError};
use crate::bridge::Authority;
use rot_assets::{AssetStateIdentity, AssetStore};
use rot_scene::component_scene::ComponentSession;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub(super) const REVIEW_ORIGIN_INTERVAL: Duration = Duration::from_millis(500);

pub(in crate::scene_editor) struct RequestedBuild {
    pub(in crate::scene_editor) id: u64,
    pub(in crate::scene_editor) origin: Authority,
    pub(in crate::scene_editor) app: Option<String>,
    pub(in crate::scene_editor) scene_revision: u64,
    pub(in crate::scene_editor) asset_revision: u64,
    pub(in crate::scene_editor) asset_identity: Option<AssetStateIdentity>,
}

#[derive(Default)]
pub(super) struct RequestedBuilds {
    pub(super) review: Option<RequestedBuild>,
    terminal: Option<(u64, Value)>,
    last_origin_check: Option<Instant>,
    /// A failed reviewed submission can show details until it is closed.
    /// Opening a fresh manual Build card is a separate action.
    pub(super) failed_card: bool,
}

impl BuildUi {
    pub(in crate::scene_editor) fn attach_requested_build(
        &mut self,
        request: RequestedBuild,
    ) -> bool {
        if !self.is_open() || self.requested.review.is_some() || self.requested.failed_card {
            return false;
        }
        self.requested.review = Some(request);
        self.requested.last_origin_check = None;
        true
    }

    pub(in crate::scene_editor) fn requested_build_status(&self, id: u64) -> Option<Value> {
        if self
            .requested
            .review
            .as_ref()
            .is_some_and(|review| review.id == id)
        {
            return Some(json!({"request_id": id, "state": "reviewing", "published": false}));
        }
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.request_id == Some(id))
        {
            return Some(json!({
                "request_id": id,
                "state": "running",
                "stage": self.progress().map(|(stage, _)| stage.plain()),
                "output_format": self.format.wire(),
                "published": false,
            }));
        }
        self.requested
            .terminal
            .as_ref()
            .filter(|(request, _)| *request == id)
            .map(|(_, outcome)| outcome.clone())
    }

    pub(in crate::scene_editor) fn has_requested_worker(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| worker.request_id.is_some())
    }

    pub(in crate::scene_editor) fn cancel_requested_worker(&self) {
        if self.has_requested_worker() {
            self.cancel_progress();
        }
    }

    pub(super) fn poll_requested_review(&mut self) {
        let Some(review) = &self.requested.review else {
            return;
        };
        if review.origin.explicitly_disconnected() {
            self.cancel_unstarted_requested_build(None);
            return;
        }
        let now = Instant::now();
        if self
            .requested
            .last_origin_check
            .is_some_and(|checked| now.duration_since(checked) < REVIEW_ORIGIN_INTERVAL)
        {
            return;
        }
        // Remembered trust can require reading its store. Keep that check off
        // the per-frame path while still reflecting revocation on an idle card.
        self.requested.last_origin_check = Some(now);
        if !review.origin.review_origin_valid() {
            self.cancel_unstarted_requested_build(None);
        }
    }

    /// Cancel a review without touching any worker that was already admitted.
    pub(in crate::scene_editor) fn cancel_unstarted_requested_build(&mut self, app: Option<&str>) {
        let Some(review) = self.requested.review.as_ref() else {
            return;
        };
        if self.worker.is_some() || app.is_some_and(|app| review.app.as_deref() != Some(app)) {
            return;
        }
        let id = review.id;
        self.requested.review = None;
        self.requested.terminal = Some((
            id,
            json!({"request_id": id, "state": "cancelled", "published": false}),
        ));
        self.close_card();
    }

    pub(super) fn admit_requested_build(
        &self,
        session: &ComponentSession,
        assets: Option<&AssetStore>,
        draft_dirty: bool,
    ) -> Result<Option<u64>, PublishError> {
        let Some(review) = &self.requested.review else {
            return Ok(None);
        };
        if draft_dirty || session.revision() != review.scene_revision {
            return Err(BuildFailureKind::SceneUnavailable
                .detail("The scene changed after the build request. Ask for a new request.")
                .into());
        }
        if assets.map_or(0, AssetStore::revision) != review.asset_revision
            || assets.map(AssetStore::state_identity) != review.asset_identity
        {
            return Err(BuildFailureKind::AssetUnavailable
                .detail("The asset catalog changed after the build request. Ask for a new request.")
                .into());
        }
        session
            .saved_pin()
            .ok_or_else(|| {
                BuildFailureKind::SceneUnavailable
                    .detail("Save the current scene and ask for a new build request.")
            })?
            .with_verified_saved(|| ())
            .map_err(|error| BuildFailureKind::SceneUnavailable.detail(error))?;
        // Snapshot capture and file verification come first. Once admitted,
        // the worker is locally owned and ordinary Build cancellation applies.
        review
            .origin
            .admit_local_review(|| Some(review.id))
            .ok_or(PublishError::Cancelled)
    }

    pub(super) fn record_requested_build(&mut self, id: u64) {
        let state = match self.outcome {
            Some(BuildOutcome::Built) => "completed",
            Some(BuildOutcome::Cancelled) => "cancelled",
            _ => "failed",
        };
        let mut outcome = self.inspect();
        outcome["request_id"] = id.into();
        outcome["state"] = state.into();
        self.requested.terminal = Some((id, outcome));
        self.requested.failed_card = state == "failed";
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BuildArtifact, BuildFailure, BuildStage, BuildWorker, FolderArtifact};
    use super::*;
    use rot_scene::{component_scene::ComponentScene, Scene, Session};
    use std::fs;
    use std::path::Path;
    use std::sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc, Arc,
    };

    fn project() -> tempfile::TempDir {
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&scratch).unwrap();
        tempfile::tempdir_in(scratch.canonicalize().unwrap()).unwrap()
    }

    fn request(id: u64, asset: Option<&AssetStore>) -> RequestedBuild {
        RequestedBuild {
            id,
            origin: Authority::test_approved(),
            app: Some("Creator assistant".into()),
            scene_revision: 0,
            asset_revision: asset.map_or(0, AssetStore::revision),
            asset_identity: asset.map(AssetStore::state_identity),
        }
    }

    fn worker(
        ui: &mut BuildUi,
        id: Option<u64>,
    ) -> mpsc::SyncSender<Result<BuildArtifact, PublishError>> {
        let (sender, result) = mpsc::sync_channel(1);
        ui.worker = Some(BuildWorker {
            result,
            cancel: Arc::new(AtomicBool::new(false)),
            stage: Arc::new(AtomicU8::new(BuildStage::Preparing as u8)),
            started: Instant::now(),
            run: false,
            request_id: id,
            warnings: Vec::new(),
            log_path: None,
        });
        sender
    }

    #[test]
    fn requested_build_receipt_belongs_to_the_admitted_worker() {
        let project = project();
        let destination = project.path().join("package");
        fs::create_dir(&destination).unwrap();
        let mut ui = BuildUi::default();
        assert!(!ui.attach_requested_build(request(11, None)));
        ui.path = Some(destination.display().to_string());
        assert!(ui.attach_requested_build(request(11, None)));
        assert!(!ui.attach_requested_build(request(12, None)));
        ui.cancel_unstarted_requested_build(Some("Another app"));
        assert_eq!(ui.requested_build_status(11).unwrap()["state"], "reviewing");
        ui.cancel_unstarted_requested_build(Some("Creator assistant"));
        assert!(!ui.is_open());
        assert_eq!(ui.requested_build_status(11).unwrap()["state"], "cancelled");

        ui.path = Some(destination.display().to_string());
        assert!(ui.attach_requested_build(request(12, None)));
        ui.requested.review.take().unwrap();
        let sender = worker(&mut ui, Some(12));
        ui.cancel_unstarted_requested_build(None);
        assert!(!ui.worker.as_ref().unwrap().cancel.load(Ordering::Relaxed));
        assert_eq!(ui.requested_build_status(12).unwrap()["state"], "running");
        assert!(ui.requested_build_status(13).is_none());
        assert!(ui.has_requested_worker());
        assert!(sender
            .send(Ok(BuildArtifact::Folder(FolderArtifact {
                path: destination.clone(),
                directory: crate::platform::build::PublishedFolder::fixture(&destination).unwrap(),
                check_warning: None,
            })))
            .is_ok());
        ui.cancel_requested_worker();
        assert!(ui.worker.as_ref().unwrap().cancel.load(Ordering::Relaxed));
        assert!(ui.has_requested_worker());
        assert_eq!(ui.requested_build_status(12).unwrap()["state"], "running");
        ui.poll();
        assert!(!ui.has_requested_worker());
        let receipt = ui.requested_build_status(12).unwrap();
        assert_eq!(receipt["state"], "completed");
        assert_eq!(receipt["request_id"], 12);
        assert_eq!(receipt["published"], true);
        assert_eq!(receipt["destination"], destination.display().to_string());
        assert!(ui.requested_build_status(11).is_none());

        let manual = worker(&mut ui, None);
        assert!(!ui.has_requested_worker());
        ui.cancel_requested_worker();
        assert!(!ui.worker.as_ref().unwrap().cancel.load(Ordering::Relaxed));
        assert!(manual
            .send(Err(BuildFailureKind::DestinationOccupied
                .detail("occupied")
                .into()))
            .is_ok());
        ui.poll();
        assert_eq!(ui.inspect()["state"], "failed");
        assert_eq!(ui.requested_build_status(12), Some(receipt));
    }

    #[test]
    fn retiring_workspace_does_not_consume_manual_build_and_run() {
        use crate::scene_editor::{Host, SceneEditor};
        use eframe::egui;

        let project = project();
        let scene_file = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("test")).unwrap()).unwrap();
        scene.save_new(&scene_file).unwrap();
        let session = ComponentSession::open(&scene_file).unwrap();
        let destination = project.path().join("package");
        fs::create_dir(&destination).unwrap();
        let mut host = Host {
            editor: SceneEditor::with_component_for_test(scene_file, session),
            input: Default::default(),
            bridge: None,
        };
        let build = host.editor.component.as_mut().unwrap().build_ui_for_test();
        let result = worker(build, None);
        build.worker.as_mut().unwrap().run = true;
        // The fixture has no executable, even if the ordinary completion
        // handler is accidentally called during retirement.
        assert!(result
            .send(Ok(BuildArtifact::Folder(FolderArtifact {
                directory: crate::platform::build::PublishedFolder::fixture(&destination).unwrap(),
                path: destination,
                check_warning: None,
            })))
            .is_ok());
        host.editor.component_recovery_close = Some(u64::MAX);
        host.logic_tick(&egui::Context::default());
        assert_eq!(host.editor.component_recovery_close, Some(u64::MAX));
        let build = host.editor.component.as_mut().unwrap().build_ui_for_test();
        let manual = build.worker.as_ref().expect("manual worker must remain");
        assert!(manual.run);
        assert!(matches!(manual.result.try_recv(), Ok(Ok(_))));
        assert!(build.outcome.is_none());
        host.editor.component_recovery_close = None;
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn attached_build_review_survives_eof_and_closes_on_disconnect() {
        use crate::bridge::{tests::approved, Bridge};
        use eframe::egui;

        let bridge = Bridge::start(egui::Context::default()).unwrap();
        let (client, _) = approved(&bridge);
        let peer = bridge.approved_peers().pop().unwrap();
        let mut review = request(41, None);
        review.origin = bridge.peer_for(&peer.key).unwrap();
        let mut ui = BuildUi {
            path: Some("package".into()),
            ..BuildUi::default()
        };
        assert!(ui.attach_requested_build(review));
        drop(client);
        let deadline = Instant::now() + Duration::from_secs(3);
        while ui.requested.review.as_ref().unwrap().origin.live() {
            assert!(Instant::now() < deadline, "the peer did not reach EOF");
            std::thread::sleep(Duration::from_millis(2));
        }
        ui.poll();
        assert!(ui.is_open());
        assert_eq!(ui.requested_build_status(41).unwrap()["state"], "reviewing");

        ui.cancel_unstarted_requested_build(None);
        let (_client, _) = approved(&bridge);
        let peer = bridge.approved_peers().pop().unwrap();
        let mut review = request(42, None);
        review.origin = bridge.peer_for(&peer.key).unwrap();
        ui.path = Some("package".into());
        assert!(ui.attach_requested_build(review));
        ui.poll();
        assert!(ui.requested.last_origin_check.is_some());
        assert!(bridge.disconnect_peer(&peer.key));
        ui.poll();
        assert!(!ui.is_open());
        assert_eq!(ui.requested_build_status(42).unwrap()["state"], "cancelled");
    }

    #[test]
    fn reviewed_build_requires_an_assigned_unchanged_game_identity() {
        use crate::scene_editor::project_startup::{GameIdentity, Observation};
        let project = project();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("test")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let review = |id| {
            let mut ui = BuildUi::default();
            ui.open(&path, &scene.id, Observation::read(project.path()));
            let mut requested = request(id, None);
            requested.scene_revision = session.revision();
            assert!(ui.attach_requested_build(requested));
            ui
        };
        let ui = review(10);
        let Err(failure) = ui.capture_project_request(&session, None) else {
            panic!("An app request bypassed the Game ID check");
        };
        assert!(failure.diagnostic.contains("Game ID"), "{failure:?}");
        assert!(!project.path().join(".rot-project.json").exists());
        let assign = || {
            Observation::read(project.path())
                .unwrap()
                .set_game_identity(GameIdentity::fresh().unwrap())
                .unwrap();
        };
        assign();
        let old = review(11);
        let expected = old
            .capture_project_request(&session, None)
            .unwrap()
            .game_name;
        assign();
        assert!(old.capture_project_request(&session, None).is_err());
        let updated = review(12).capture_project_request(&session, None).unwrap();
        assert_ne!(expected, updated.game_name);
        assert_eq!(
            updated.game_name,
            Some(
                Observation::read(project.path())
                    .unwrap()
                    .build_game_key()
                    .unwrap()
            )
        );
    }

    #[test]
    fn requested_build_requires_the_exact_saved_source_and_catalog() {
        let project = project();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("test")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let original = AssetStore::open(project.path()).unwrap();
        let replacement = AssetStore::open(project.path()).unwrap();
        assert_eq!(original.revision(), replacement.revision());
        let mut request = request(21, Some(&original));
        request.scene_revision = session.revision();
        let mut ui = BuildUi {
            path: Some("package".into()),
            ..BuildUi::default()
        };
        assert!(ui.attach_requested_build(request));
        assert_eq!(
            ui.admit_requested_build(&session, Some(&original), false)
                .unwrap(),
            Some(21)
        );
        assert!(matches!(
            ui.admit_requested_build(&session, Some(&replacement), false),
            Err(PublishError::Failed(BuildFailure {
                kind: BuildFailureKind::AssetUnavailable,
                ..
            }))
        ));
        assert!(matches!(
            ui.admit_requested_build(&session, Some(&original), true),
            Err(PublishError::Failed(BuildFailure {
                kind: BuildFailureKind::SceneUnavailable,
                ..
            }))
        ));
        fs::write(&path, "new external contents").unwrap();
        assert!(matches!(
            ui.admit_requested_build(&session, Some(&original), false),
            Err(PublishError::Failed(BuildFailure {
                kind: BuildFailureKind::SceneUnavailable,
                ..
            }))
        ));
        assert!(ui.worker.is_none());
    }

    #[test]
    fn requested_build_requires_a_fresh_confirmation_after_opening_review() {
        use crate::scene_editor::project_startup::ProjectDirectory;
        use eframe::egui;

        let project = project();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("test")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let startup = ProjectDirectory::capture(project.path()).unwrap().observe();
        let mut ui = BuildUi::default();
        ui.open(&path, "test", startup);
        let mut reviewed = request(33, None);
        reviewed.scene_revision = session.revision();
        assert!(ui.attach_requested_build(reviewed));

        let ctx = egui::Context::default();
        for repeat in [false, true] {
            let input = egui::RawInput {
                focused: true,
                events: vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    modifiers: egui::Modifiers::NONE,
                    pressed: true,
                    repeat,
                }],
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |root| {
                ui.show(root.ctx(), &session, None, false, false)
            });
            output.textures_delta.clear();
            assert_eq!(ui.requested_build_status(33).unwrap()["state"], "reviewing");
            assert!(ui.worker.is_none());
        }
        assert!(!project.path().join("test-build").exists());
    }
}
