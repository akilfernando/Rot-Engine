//! The Reflection Probe bake job belongs to the scene document. GPU work only
//! reads captured edit-time inputs. Only the owner can admit publication.
use super::ComponentWorkspace;
use crate::{
    bridge::{CommitLease, RequestLease},
    scene_editor::{
        asset_commands,
        component_reflection_probe::{self, Controls, Edit, Progress},
        project_assets::PublishedReflection,
        project_startup::ProjectDirectory,
    },
    strings::Text,
};
use eframe::egui;
use rot_assets::AssetStateIdentity;
use rot_render::probe_capture::{ProbeBaker, ProbeCaptureInputs};
use rot_scene::{component_scene::Component, ComponentDrawPlan};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

type Failure = (String, String);
type AssetResult = Result<PublishedReflection, (&'static str, String)>;
type CaptureJob = Box<dyn FnOnce(&mut ProbeBaker) + Send>;

/// One sleeping worker and private GPU cache per open document/device.
/// Dropping the sender releases the cache on the worker thread.
pub(super) struct ProbeWorker(SyncSender<CaptureJob>);

impl ProbeWorker {
    fn new(device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, Failure> {
        let (send, queued) = mpsc::sync_channel::<CaptureJob>(1);
        std::thread::Builder::new()
            .name("rot-probe-bake".into())
            .spawn(move || {
                let mut baker = ProbeBaker::new(device, queue);
                while let Ok(job) = queued.recv() {
                    job(&mut baker);
                }
            })
            .map_err(|error| fail("bake_unavailable", error.to_string()))?;
        Ok(Self(send))
    }
}

fn fail(code: &str, message: impl Into<String>) -> Failure {
    (code.into(), message.into())
}

struct Target {
    object: String,
    component: String,
}

struct Pin {
    target: Target,
    project: ProjectDirectory,
    epoch: u64,
    revision: u64,
    catalog: AssetStateIdentity,
}

struct Remote<T> {
    token: String,
    app: Option<String>,
    lease: T,
}

struct Capture {
    cancel: Arc<AtomicBool>,
    faces: Arc<AtomicU8>,
    receiver: Receiver<Result<Vec<u8>, String>>,
    deadline: Instant,
    refusal: Option<Failure>,
    remote: Option<Remote<RequestLease>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

enum Phase {
    Capturing(Capture),
    Publishing {
        receiver: Receiver<AssetResult>,
        remote: Option<Remote<CommitLease>>,
    },
}

pub(super) struct ProbeBake {
    pin: Pin,
    phase: Phase,
}

impl ProbeBake {
    pub(super) fn publishing(&self) -> bool {
        matches!(self.phase, Phase::Publishing { .. })
    }

    fn progress(&self) -> Progress {
        match &self.phase {
            Phase::Capturing(capture) if capture.cancel.load(Ordering::Acquire) => {
                Progress::Cancelling
            }
            Phase::Capturing(capture) => Progress::Capturing(capture.faces.load(Ordering::Relaxed)),
            Phase::Publishing { .. } => Progress::Publishing,
        }
    }
}

impl ComponentWorkspace {
    pub(super) fn retire_probe_worker(&mut self) {
        self.probe_worker = None;
        if let Some(ProbeBake {
            phase: Phase::Capturing(capture),
            ..
        }) = &mut self.probe_bake
        {
            capture.refusal = Some(fail(
                "renderer_unavailable",
                "The renderer changed. Bake again.",
            ));
            capture.cancel.store(true, Ordering::Release);
        }
    }

    pub(super) fn probe_bake_controls(&self, enabled: bool) -> Controls {
        Controls {
            can_bake: enabled
                && self.prefab_stage.is_none()
                && self.screen_color_renderer.is_some()
                && self.assets.is_some()
                && self.asset_watcher.is_some(),
            active: self
                .probe_bake
                .as_ref()
                .map(|job| (job.pin.target.component.clone(), job.progress())),
        }
    }

    pub(super) fn edit_reflection_probe(
        &mut self,
        ctx: &egui::Context,
        component: String,
        edit: Edit,
    ) {
        match edit {
            Edit::Bake => {
                let Some(owner) = self
                    .selected_index
                    .and_then(|row| self.session.scene().objects.get(row))
                else {
                    return;
                };
                let target = Target {
                    object: owner.id.clone(),
                    component,
                };
                if let Err((_, message)) = self.start_probe_bake(ctx, target, None) {
                    self.error = Some(message);
                }
            }
            Edit::Cancel => {
                if let Some(ProbeBake {
                    phase: Phase::Capturing(capture),
                    ..
                }) = &mut self.probe_bake
                {
                    capture.refusal = Some(fail("cancelled", "Reflection bake cancelled."));
                    capture.cancel.store(true, Ordering::Release);
                }
            }
        }
        ctx.request_repaint();
    }

    pub(in crate::scene_editor) fn dispatch_probe_bake(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        let target = match self.probe_bake_arguments(token, args) {
            Ok(target) => target,
            Err(failure) => {
                lease.respond(self.ai_response(token, Err(failure)));
                return;
            }
        };
        let remote = Remote {
            app: lease.client_display_name(),
            token: token.into(),
            lease,
        };
        self.start_probe_bake(ctx, target, Some(remote)).ok();
    }

    fn probe_bake_arguments(&self, token: &str, args: &Value) -> Result<Target, Failure> {
        const REQUIRED: [&str; 5] = [
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
            "object_id",
            "component_id",
        ];
        let invalid = || {
            fail("invalid_arguments", "Pass the owner, exact Reflection Probe component and current scene and asset guards.")
        };
        args.as_object()
            .filter(|fields| {
                crate::scene_editor::material_commands::exact_keys(fields, &REQUIRED, &[])
            })
            .ok_or_else(invalid)?;
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(fail("stale_session", "Inspect the open scene again."));
        }
        let revision = asset_commands::decimal(&args["expected_revision"], "expected_revision")?;
        if self.session.revision() != revision {
            return Err(fail("stale_revision", "Inspect the current scene again."));
        }
        let revision =
            asset_commands::decimal(&args["expected_asset_revision"], "expected_asset_revision")?;
        if self
            .assets
            .as_ref()
            .is_none_or(|assets| assets.revision() != revision)
        {
            return Err(fail(
                "stale_asset_revision",
                "Inspect the project assets again.",
            ));
        }
        let id = |key: &str| {
            args[key]
                .as_str()
                .filter(|id| rot_scene::validate_id(id).is_ok())
                .map(str::to_owned)
                .ok_or_else(invalid)
        };
        Ok(Target {
            object: id("object_id")?,
            component: id("component_id")?,
        })
    }

    fn start_probe_bake(
        &mut self,
        ctx: &egui::Context,
        target: Target,
        remote: Option<Remote<RequestLease>>,
    ) -> Result<(), Failure> {
        let request = (|| {
            if self.probe_bake.is_some() {
                return Err(fail(
                    "bake_busy",
                    "Another reflection bake is still running.",
                ));
            }
            if self.prefab_stage.is_some() || self.runtime.in_play_mode() {
                return Err(fail(
                    "edit_required",
                    "Bake a Reflection Probe in the scene while in Edit mode.",
                ));
            }
            if self.authored_edit_pending() || self.ai_transition_pending() {
                return Err(fail(
                    "drafts_pending",
                    "Finish the pending editor change first.",
                ));
            }
            let project = self
                .startup_project
                .as_ref()
                .map_err(|message| fail("project_unavailable", message))?
                .clone();
            let catalog = self
                .assets
                .as_ref()
                .filter(|_| self.asset_watcher.is_some())
                .ok_or_else(|| fail("assets_unavailable", "Wait for project assets to load."))?
                .state_identity();
            let renderer = self.screen_color_renderer.as_ref().ok_or_else(|| {
                fail(
                    "renderer_unavailable",
                    "The Vulkan renderer is unavailable.",
                )
            })?;
            let scene = self.session.scene();
            let (row, owner) = scene
                .objects
                .iter()
                .enumerate()
                .find(|(_, object)| object.id == target.object)
                .ok_or_else(|| {
                    fail(
                        "object_not_found",
                        "Choose the object that owns this Reflection Probe.",
                    )
                })?;
            let Some(component) = owner
                .components
                .iter()
                .find(|component| component.id == target.component)
            else {
                return Err(fail(
                    "component_not_found",
                    "Choose the exact Reflection Probe component.",
                ));
            };
            if !matches!(component.kind, Component::ReflectionProbe(_)) {
                return Err(fail(
                    "component_not_found",
                    "Choose the exact Reflection Probe component.",
                ));
            }
            let mut ancestor = Some(row);
            if !component.enabled
                || std::iter::from_fn(|| {
                    let index = ancestor?;
                    ancestor = self.parents[index];
                    Some(index)
                })
                .any(|index| !scene.objects[index].enabled)
            {
                return Err(fail(
                    "probe_disabled",
                    "Enable the Reflection Probe and its object before baking.",
                ));
            }
            let position = self
                .preview_world
                .get(row)
                .map(|world| world.w_axis.truncate().to_array())
                .ok_or_else(|| {
                    fail(
                        "probe_unavailable",
                        "The Reflection Probe position is unavailable.",
                    )
                })?;
            let revision = self.session.revision();
            // Forking the session retains the Arc-backed authored scene. No
            // projection, draw building or deep resource copy runs on the UI thread.
            let authored = self.session.detached_copy();
            let meshes = self.meshes.clone();
            let textures = self.textures.clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let faces = Arc::new(AtomicU8::new(0));
            let worker_cancel = Arc::clone(&cancel);
            let worker_faces = Arc::clone(&faces);
            let wake = ctx.clone();
            let (reply, receiver) = mpsc::sync_channel(1);
            if self.probe_worker.is_none() {
                self.probe_worker = Some(ProbeWorker::new(
                    renderer.device.clone(),
                    renderer.queue.clone(),
                )?);
            }
            let job = Box::new(move |baker: &mut ProbeBaker| {
                if worker_cancel.load(Ordering::Acquire) {
                    let _ = reply.send(Err("Reflection probe bake cancelled".into()));
                    wake.request_repaint();
                    return;
                }
                let outcome = ComponentDrawPlan::build_initial_frame(authored.scene(), revision)
                    .map_err(|error| error.to_string())
                    .and_then(|frame| {
                        baker.bake(
                            ProbeCaptureInputs {
                                frame: &frame,
                                meshes: &meshes,
                                textures: &textures,
                                position,
                            },
                            &worker_cancel,
                            |complete| {
                                worker_faces.store(complete, Ordering::Relaxed);
                                wake.request_repaint();
                            },
                        )
                    });
                let _ = reply.send(outcome);
                wake.request_repaint();
            });
            if !self
                .probe_worker
                .as_ref()
                .is_some_and(|worker| worker.0.try_send(job).is_ok())
            {
                self.probe_worker = None;
                return Err(fail(
                    "bake_unavailable",
                    "The reflection capture worker stopped. Bake again.",
                ));
            }
            let pin = Pin {
                target,
                project,
                epoch: self.document_epoch,
                revision,
                catalog,
            };
            Ok((pin, cancel, faces, receiver))
        })();
        match request {
            Ok((pin, cancel, faces, receiver)) => {
                let deadline = remote.as_ref().map_or_else(
                    || Instant::now() + Duration::from_secs(30),
                    |remote| remote.lease.deadline(),
                );
                self.probe_bake = Some(ProbeBake {
                    pin,
                    phase: Phase::Capturing(Capture {
                        cancel,
                        faces,
                        receiver,
                        deadline,
                        refusal: None,
                        remote,
                    }),
                });
                self.error = None;
                ctx.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
                ctx.request_repaint();
                Ok(())
            }
            Err(failure) => {
                if let Some(remote) = remote {
                    remote
                        .lease
                        .respond(self.ai_response(&remote.token, Err(failure.clone())));
                }
                Err(failure)
            }
        }
    }

    pub(in crate::scene_editor) fn poll_probe_bake(&mut self, ctx: &egui::Context, paused: bool) {
        let Some(ProbeBake { pin, phase }) = self.probe_bake.take() else {
            return;
        };
        match phase {
            Phase::Capturing(mut capture) => {
                self.poll_assets(ctx);
                self.reconcile_materials();
                if capture.refusal.is_none() {
                    capture.refusal = if Instant::now() >= capture.deadline
                        || capture
                            .remote
                            .as_ref()
                            .is_some_and(|remote| remote.lease.is_expired())
                    {
                        Some(fail("cancelled", "The reflection bake deadline expired."))
                    } else if capture.remote.is_some() && paused {
                        Some(fail("ai_paused", "The creator paused AI edits."))
                    } else {
                        self.probe_pin_is_current(&pin).err()
                    };
                    if capture.refusal.is_some() {
                        capture.cancel.store(true, Ordering::Release);
                    }
                }
                let result = match capture.receiver.try_recv() {
                    Ok(outcome) => outcome.map_err(|message| fail("capture_failed", message)),
                    Err(TryRecvError::Empty) => {
                        self.probe_bake = Some(ProbeBake {
                            pin,
                            phase: Phase::Capturing(capture),
                        });
                        return;
                    }
                    Err(TryRecvError::Disconnected) => Err(fail(
                        "capture_failed",
                        "The reflection capture worker stopped.",
                    )),
                };
                let result = capture
                    .refusal
                    .take()
                    .map_or(result, Err)
                    .and_then(|bytes| {
                        pin.project
                            .verify()
                            .map_err(|message| fail("stale_session", message))?;
                        Ok(bytes)
                    });
                let bytes = match result {
                    Ok(bytes) => bytes,
                    Err(failure) => {
                        if let Some(remote) = capture.remote.take() {
                            remote
                                .lease
                                .respond(self.ai_response(&remote.token, Err(failure.clone())));
                        }
                        self.error = Some(failure.1);
                        return;
                    }
                };
                let remote = match capture.remote.take() {
                    Some(remote) => {
                        let Ok(lease) = remote.lease.try_commit() else {
                            return;
                        };
                        Some(Remote {
                            token: remote.token,
                            app: remote.app,
                            lease,
                        })
                    }
                    None => None,
                };
                let outcome = self
                    .asset_watcher
                    .as_ref()
                    .ok_or_else(|| "The project asset worker is unavailable.".to_owned())
                    .and_then(|worker| worker.publish_reflection(bytes, pin.catalog.clone()));
                match outcome {
                    Ok(receiver) => {
                        self.probe_bake = Some(ProbeBake {
                            pin,
                            phase: Phase::Publishing { receiver, remote },
                        })
                    }
                    Err(message) => {
                        self.complete_probe_bake(remote, Err(fail("asset_error", message)))
                    }
                }
                ctx.request_repaint();
            }
            Phase::Publishing { receiver, remote } => {
                let outcome = match receiver.try_recv() {
                    Ok(result) => result.map_err(|(code, message)| fail(code, message)),
                    Err(TryRecvError::Empty) => {
                        self.probe_bake = Some(ProbeBake {
                            pin,
                            phase: Phase::Publishing { receiver, remote },
                        });
                        return;
                    }
                    Err(TryRecvError::Disconnected) => {
                        Err(fail("asset_error", "The project asset worker stopped."))
                    }
                };
                self.poll_assets(ctx);
                self.reconcile_materials();
                let result = outcome.and_then(|published| {
                    let revision = self.assign_baked_panorama(&pin, &published)?;
                    if let Some(remote) = &remote {
                        self.note_ai_edit(
                            pin.revision,
                            Text::ReflectionProbeBake,
                            remote.app.clone(),
                        );
                    }
                    Ok(json!({
                        "object_id": pin.target.object,
                        "component_id": pin.target.component,
                        "asset_id": published.id,
                        "source": published.source,
                        "digest": published.digest,
                        "asset_revision": self.material_asset_revision().to_string(),
                        "changed": revision != pin.revision,
                    }))
                });
                self.complete_probe_bake(remote, result);
                ctx.request_repaint();
            }
        }
    }

    fn probe_pin_is_current(&self, pin: &Pin) -> Result<(), Failure> {
        if self.document_epoch != pin.epoch || self.prefab_stage.is_some() {
            return Err(fail("stale_session", "The open scene changed. Bake again."));
        }
        if self.session.revision() != pin.revision {
            return Err(fail(
                "stale_revision",
                "The scene changed during the bake. Bake again.",
            ));
        }
        if self
            .assets
            .as_ref()
            .is_none_or(|assets| !assets.matches_identity(&pin.catalog))
        {
            return Err(fail(
                "stale_asset_revision",
                "Project assets changed during the bake. Bake again.",
            ));
        }
        if self.runtime.in_play_mode()
            || self.authored_edit_pending()
            || self.ai_transition_pending()
        {
            return Err(fail(
                "drafts_pending",
                "Finish the pending editor change before baking again.",
            ));
        }
        Ok(())
    }

    fn assign_baked_panorama(
        &mut self,
        pin: &Pin,
        published: &PublishedReflection,
    ) -> Result<u64, Failure> {
        if self.document_epoch != pin.epoch || self.prefab_stage.is_some() {
            return Err(fail("stale_session", "The open scene changed. Bake again."));
        }
        pin.project
            .verify()
            .map_err(|message| fail("stale_session", message))?;
        let accepted = self
            .assets
            .as_ref()
            .filter(|assets| assets.matches_identity(&published.catalog))
            .and_then(|assets| component_reflection_probe::ready_panorama(assets, &published.id));
        if accepted.is_none_or(|info| {
            info.source != published.source
                || info.hash.as_deref() != Some(published.digest.as_str())
        }) {
            return Err(fail(
                "stale_asset_revision",
                "The published panorama changed before assignment. Bake again.",
            ));
        }
        if self.session.revision() != pin.revision {
            return Err(fail(
                "stale_revision",
                "The scene changed during publication. Bake again.",
            ));
        }
        let mut object = self
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == pin.target.object)
            .ok_or_else(|| {
                fail(
                    "object_not_found",
                    "The Reflection Probe owner is unavailable.",
                )
            })?
            .clone();
        let kind = object
            .components
            .iter_mut()
            .find(|component| component.id == pin.target.component)
            .map(|component| &mut component.kind);
        let Some(Component::ReflectionProbe(probe)) = kind else {
            return Err(fail(
                "component_not_found",
                "The Reflection Probe is unavailable.",
            ));
        };
        probe.panorama = Some(published.id.clone());
        let next = self
            .session
            .put_object(pin.revision, object)
            .map_err(|error| fail("probe_unavailable", error.to_string()))?;
        if next != pin.revision {
            self.session
                .label_edit(pin.revision, Text::ReflectionProbeBake.plain());
            self.refresh();
        }
        Ok(next)
    }

    fn complete_probe_bake(
        &mut self,
        remote: Option<Remote<CommitLease>>,
        result: Result<Value, Failure>,
    ) {
        if let Some(remote) = remote {
            remote
                .lease
                .complete(self.ai_response(&remote.token, result.clone()));
        }
        match result {
            Ok(_) => {
                self.error = None;
                self.console.push(
                    crate::console::Level::Info,
                    Text::ReflectionProbe.plain(),
                    Text::ReflectionProbeBaked.plain(),
                );
            }
            Err((_, message)) => self.error = Some(message),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::workspace::Action;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};

    fn panorama(red: u8) -> Vec<u8> {
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        bytes.extend([red, 100, 80, 129].repeat(2));
        bytes
    }

    fn queue_capture(editor: &mut ComponentWorkspace, bytes: Vec<u8>, lease: Option<RequestLease>) {
        let (send, receiver) = mpsc::sync_channel(1);
        send.try_send(Ok(bytes)).unwrap();
        editor.probe_bake = Some(ProbeBake {
            pin: Pin {
                target: Target {
                    object: "room".into(),
                    component: "probe".into(),
                },
                project: editor.startup_project.clone().unwrap(),
                epoch: editor.document_epoch,
                revision: editor.session.revision(),
                catalog: editor.assets.as_ref().unwrap().state_identity(),
            },
            phase: Phase::Capturing(Capture {
                cancel: Arc::new(AtomicBool::new(false)),
                faces: Arc::new(AtomicU8::new(6)),
                receiver,
                deadline: Instant::now() + Duration::from_secs(8),
                refusal: None,
                remote: lease.map(|lease| Remote {
                    token: "test".into(),
                    app: None,
                    lease,
                }),
            }),
        });
    }

    fn poll(editor: &mut ComponentWorkspace, ctx: &egui::Context) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while editor.probe_bake.is_some() {
            assert!(Instant::now() < deadline, "the probe job did not finish");
            editor.poll_probe_bake(ctx, false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn assignment(editor: &ComponentWorkspace) -> Option<&str> {
        let Component::ReflectionProbe(probe) =
            &editor.session.scene().objects[0].components[0].kind
        else {
            panic!("missing test probe")
        };
        probe.panorama.as_deref()
    }

    #[test]
    fn reflection_probe_bake_adopts_hash_and_undoes_without_rewriting_hdr() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&scratch).unwrap();
        let scratch = std::fs::canonicalize(scratch).unwrap();
        let project = tempfile::Builder::new()
            .prefix("reflection-")
            .tempdir_in(scratch)
            .unwrap();
        let bytes = serde_json::to_vec(&json!({"format":"rot-scene","format_version":23,"scene":{
            "id":"bake-test","objects":[{"id":"room","name":"Room","enabled":true,"parent":null,
                "transform":{"translation":[0,0,0],"rotation":[0,0,0],"scale":[1,1,1]},
                "components":[{"id":"probe","enabled":true,"type":"reflection_probe"}]
            }]
        }}))
        .unwrap();
        let scene = ComponentScene::read_json(bytes.as_slice()).unwrap();
        let mut editor = ComponentWorkspace::new(
            project.path().join("scene.json"),
            ComponentSession::new(scene).unwrap(),
        );
        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            editor.poll_assets(&ctx);
            if editor.assets.is_some() {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let (lease, mut response, _authority) =
            crate::bridge::owned_test_lease(Instant::now() + Duration::from_secs(8));
        let empty_catalog = editor.assets.as_ref().unwrap().state_identity();
        let first = panorama(190);
        queue_capture(&mut editor, first.clone(), Some(lease));
        poll(&mut editor, &ctx);
        let response = response().expect("completion receipt");
        assert_eq!(response["ok"], true, "{response}");
        let id = response["result"]["asset_id"].as_str().unwrap();
        let source = project
            .path()
            .join(response["result"]["source"].as_str().unwrap());
        let digest = response["result"]["digest"].as_str().unwrap();
        assert_eq!(source.file_stem().unwrap(), digest);
        assert_eq!(std::fs::read(&source).unwrap(), first);
        assert_eq!(assignment(&editor), Some(id));
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::ReflectionProbeBake.plain())
        );

        queue_capture(&mut editor, first.clone(), None);
        poll(&mut editor, &ctx);
        assert_eq!(editor.error, None);
        assert_eq!(
            editor.session.revision(),
            1,
            "identical bytes reuse the same ID"
        );
        editor.command(Action::Undo);
        assert_eq!(assignment(&editor), None);
        assert_eq!(std::fs::read(&source).unwrap(), first);
        editor.command(Action::Redo);
        assert_eq!(assignment(&editor), Some(id));

        queue_capture(&mut editor, panorama(240), None);
        editor.edit_reflection_probe(&ctx, "probe".into(), Edit::Cancel);
        poll(&mut editor, &ctx);
        assert_eq!(assignment(&editor), Some(id));
        let revision = editor.session.revision();
        queue_capture(&mut editor, panorama(220), None);
        editor.probe_bake.as_mut().unwrap().pin.revision = revision - 1;
        poll(&mut editor, &ctx);
        assert_eq!(
            editor.error.as_deref(),
            Some("The scene changed during the bake. Bake again.")
        );
        queue_capture(&mut editor, panorama(230), None);
        editor.probe_bake.as_mut().unwrap().pin.catalog = empty_catalog;
        poll(&mut editor, &ctx);
        assert_eq!(
            editor.error.as_deref(),
            Some("Project assets changed during the bake. Bake again.")
        );
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(assignment(&editor), Some(id));
        assert_eq!(std::fs::read(&source).unwrap(), first);
        assert_eq!(
            std::fs::read_dir(source.parent().unwrap())
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "hdr"))
                .count(),
            1
        );
    }
}
