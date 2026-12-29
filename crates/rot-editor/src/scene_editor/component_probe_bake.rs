//! The Reflection and Light Probe bake jobs belong to the scene document. GPU
//! work only reads captured edit-time inputs. Only the owner can admit
//! publication.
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
use rot_render::{
    bake_inputs, light_probe_volume,
    probe_capture::{ProbeBaker, ProbeCaptureInputs},
};
use rot_scene::{component_scene::Component, BakedProbeVolume, ComponentDrawPlan, LightProbeSh};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc, PoisonError,
    },
    time::{Duration, Instant},
};

/// Six faces a probe.
const FACES: u32 = 6;

type Failure = (String, String);
type AssetResult = Result<PublishedReflection, (&'static str, String)>;
type CaptureJob = Box<dyn FnOnce(&mut ProbeBaker) + Send>;

/// One sleeping worker and private GPU cache per open document/device.
/// Dropping the sender releases the cache on the worker thread.
pub(super) struct ProbeWorker(SyncSender<CaptureJob>);

impl ProbeWorker {
    fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        workers: &rot_render::GpuWorkers,
    ) -> Result<Self, Failure> {
        let (send, queued) = mpsc::sync_channel::<CaptureJob>(1);
        let worker = std::thread::Builder::new()
            .name("rot-probe-bake".into())
            .spawn(move || {
                let mut baker = ProbeBaker::new(device, queue);
                while let Ok(job) = queued.recv() {
                    job(&mut baker);
                }
            })
            .map_err(|error| fail("bake_unavailable", error.to_string()))?;
        workers.track(worker);
        Ok(Self(send))
    }
}

fn fail(code: &str, message: impl Into<String>) -> Failure {
    (code.into(), message.into())
}

#[derive(Clone)]
struct Target {
    object: String,
    component: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Reflection,
    Light,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Reflection => "Reflection Probe",
            Self::Light => "Light Probe",
        }
    }
}

/// What a bake asks for: one Reflection Probe, one Light Probe, or every
/// enabled Light Probe in the scene.
enum Request {
    Reflection(Target),
    Light(Option<Target>),
}

enum Output {
    Panorama(Vec<u8>),
    Irradiance(Vec<LightProbeSh>),
    /// Single Light Probes' coefficients and Light Probe Volumes' files, each
    /// in target order.
    Light {
        probes: Vec<LightProbeSh>,
        volumes: Vec<VolumeBake>,
    },
}

/// One baked Light Probe Volume, before its file publishes.
struct VolumeBake {
    hdr: Vec<u8>,
    inputs: String,
    unusable: usize,
}

/// Where a bake captures one target: one point, or a volume's probes.
struct Spot {
    target: Target,
    positions: Vec<[f64; 3]>,
    volume: bool,
}

struct Pin {
    kind: Kind,
    /// In capture order; a Light Probe bake may hold several.
    targets: Vec<Target>,
    /// Points captured, a volume's probes each counted.
    probes: u32,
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
    faces: Arc<AtomicU32>,
    receiver: Receiver<Result<Output, String>>,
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
    /// Light Probe Volume files publish one after another.
    Volumes {
        probes: Vec<LightProbeSh>,
        volumes: Vec<VolumeBake>,
        published: Vec<PublishedReflection>,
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
        matches!(self.phase, Phase::Publishing { .. } | Phase::Volumes { .. })
    }

    fn progress(&self) -> Progress {
        match &self.phase {
            Phase::Capturing(capture) if capture.cancel.load(Ordering::Acquire) => {
                Progress::Cancelling
            }
            Phase::Capturing(capture) => Progress::Capturing {
                faces: capture.faces.load(Ordering::Relaxed),
                total: FACES * self.pin.probes,
            },
            Phase::Publishing { .. } | Phase::Volumes { .. } => Progress::Publishing,
        }
    }
}

impl ComponentWorkspace {
    #[cfg(test)]
    pub(in crate::scene_editor) fn install_probe_queue_for_test(
        &mut self,
    ) -> impl FnOnce(Duration) -> Result<(), mpsc::RecvTimeoutError> + Send + 'static {
        let (send, queued) = mpsc::sync_channel::<CaptureJob>(1);
        self.probe_worker = Some(ProbeWorker(send));
        move |timeout| queued.recv_timeout(timeout).map(|_| ())
    }

    pub(in crate::scene_editor) fn retire_probe_worker(&mut self) {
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
        // Stop accepting work before the last editor owner joins the thread.
        self.probe_worker = None;
    }

    pub(super) fn probe_bake_controls(&self, enabled: bool) -> Controls {
        Controls {
            can_bake: enabled
                && self.prefab_stage.is_none()
                && self.screen_color_renderer.is_some()
                && self.assets.is_some()
                && self.asset_watcher.is_some(),
            active: self.probe_bake.as_ref().map(|job| {
                (
                    job.pin
                        .targets
                        .iter()
                        .map(|target| target.component.clone())
                        .collect(),
                    job.progress(),
                )
            }),
        }
    }

    pub(super) fn edit_reflection_probe(
        &mut self,
        ctx: &egui::Context,
        component: String,
        edit: Edit,
    ) {
        self.edit_probe(ctx, component, edit, Kind::Reflection);
    }

    pub(super) fn edit_light_probe(&mut self, ctx: &egui::Context, component: String, edit: Edit) {
        self.edit_probe(ctx, component, edit, Kind::Light);
    }

    fn edit_probe(&mut self, ctx: &egui::Context, component: String, edit: Edit, kind: Kind) {
        match edit {
            Edit::Bake => {
                let Some(owner) = self
                    .inspected_index
                    .and_then(|row| self.session.scene().objects.get(row))
                else {
                    return;
                };
                let target = Target {
                    object: owner.id.clone(),
                    component,
                };
                let request = match kind {
                    Kind::Reflection => Request::Reflection(target),
                    Kind::Light => Request::Light(Some(target)),
                };
                if let Err((_, message)) = self.start_probe_bake(ctx, request, None) {
                    self.error = Some(message);
                }
            }
            Edit::Cancel => self.cancel_probe_bake(),
        }
        ctx.request_repaint();
    }

    fn cancel_probe_bake(&mut self) {
        if let Some(ProbeBake {
            pin,
            phase: Phase::Capturing(capture),
        }) = &mut self.probe_bake
        {
            let message = match pin.kind {
                Kind::Reflection => "Reflection bake cancelled.",
                Kind::Light => "Light Probe bake cancelled.",
            };
            capture.refusal = Some(fail("cancelled", message));
            capture.cancel.store(true, Ordering::Release);
        }
    }

    /// Bake All Light Probes, or cancel the running bake of them.
    pub(super) fn bake_all_light_probes(&mut self, ctx: &egui::Context) {
        if let Err((_, message)) = self.start_probe_bake(ctx, Request::Light(None), None) {
            self.error = Some(message);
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
        self.start_probe_bake(ctx, Request::Reflection(target), Some(remote))
            .ok();
    }

    /// `scene_light_probe_bake`: one Light Probe, or every enabled one when
    /// the owner and component are both left out.
    pub(in crate::scene_editor) fn dispatch_light_probe_bake(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        let target = match self.light_probe_bake_arguments(token, args) {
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
        self.start_probe_bake(ctx, Request::Light(target), Some(remote))
            .ok();
    }

    fn scene_guards(&self, token: &str, args: &Value) -> Result<(), Failure> {
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(fail("stale_session", "Inspect the open scene again."));
        }
        let revision = asset_commands::decimal(&args["expected_revision"], "expected_revision")?;
        if self.session.revision() != revision {
            return Err(fail("stale_revision", "Inspect the current scene again."));
        }
        Ok(())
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
        self.scene_guards(token, args)?;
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
        target_argument(args)?.ok_or_else(invalid)
    }

    fn light_probe_bake_arguments(
        &self,
        token: &str,
        args: &Value,
    ) -> Result<Option<Target>, Failure> {
        args.as_object()
            .filter(|fields| {
                crate::scene_editor::material_commands::exact_keys(
                    fields,
                    &["expected_session_token", "expected_revision"],
                    &["object_id", "component_id"],
                )
            })
            .ok_or_else(|| {
                fail(
                    "invalid_arguments",
                    "Pass the current scene guards, and an owner with its Light Probe or neither.",
                )
            })?;
        self.scene_guards(token, args)?;
        target_argument(args)
    }

    fn start_probe_bake(
        &mut self,
        ctx: &egui::Context,
        request: Request,
        remote: Option<Remote<RequestLease>>,
    ) -> Result<(), Failure> {
        let kind = match &request {
            Request::Reflection(_) => Kind::Reflection,
            Request::Light(_) => Kind::Light,
        };
        let request = (|| {
            if self.probe_bake.is_some() {
                return Err(fail(
                    "bake_busy",
                    match kind {
                        Kind::Reflection => "Another reflection bake is still running.",
                        Kind::Light => "Another probe bake is still running.",
                    },
                ));
            }
            if self.prefab_stage.is_some() || self.runtime.in_play_mode() {
                return Err(fail(
                    "edit_required",
                    format!("Bake a {} in the scene while in Edit mode.", kind.name()),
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
            if self.screen_color_renderer.is_none() {
                return Err(fail(
                    "renderer_unavailable",
                    "The Vulkan renderer is unavailable.",
                ));
            }
            let spots: Vec<Spot> = match request {
                Request::Reflection(target) => {
                    let (target, position) = self.probe_target(kind, target)?;
                    vec![Spot {
                        target,
                        positions: vec![position],
                        volume: false,
                    }]
                }
                Request::Light(Some(target)) => vec![self.light_spot(target)?],
                Request::Light(None) => {
                    let mut all: Vec<Spot> = self
                        .enabled_light_probes()
                        .into_iter()
                        .map(|(target, position)| Spot {
                            target,
                            positions: vec![position],
                            volume: false,
                        })
                        .collect();
                    all.extend(self.enabled_light_probe_volumes());
                    if all.is_empty() {
                        return Err(fail(
                            "probe_unavailable",
                            Text::LightProbeBakeAllNone.plain(),
                        ));
                    }
                    all
                }
            };
            let targets: Vec<Target> = spots.iter().map(|spot| spot.target.clone()).collect();
            let probes = spots.iter().map(|spot| spot.positions.len() as u32).sum();
            let positions: Vec<(Vec<[f64; 3]>, bool)> = spots
                .into_iter()
                .map(|spot| (spot.positions, spot.volume))
                .collect();
            // A bake sees the ground as it is in the file.
            #[cfg(any(target_os = "linux", windows))]
            self.close_terrain_shape();
            let scenery = positions
                .iter()
                .any(|(_, volume)| *volume)
                .then(|| (self.terrain_meshes(), self.bake_digests()));
            let renderer = self
                .screen_color_renderer
                .as_ref()
                .expect("renderer checked above");
            let revision = self.session.revision();
            // Forking the session retains the Arc-backed authored scene. No
            // projection, draw building or deep resource copy runs on the UI thread.
            let authored = self.session.detached_copy();
            let meshes = self.meshes.clone();
            let textures = self.textures.clone();
            let shader_values = self.shader_values.shown();
            let cancel = Arc::new(AtomicBool::new(false));
            let faces = Arc::new(AtomicU32::new(0));
            let worker_cancel = Arc::clone(&cancel);
            let worker_faces = Arc::clone(&faces);
            let wake = ctx.clone();
            let (reply, receiver) = mpsc::sync_channel(1);
            if self.probe_worker.is_none() {
                self.probe_worker = Some(ProbeWorker::new(
                    renderer.device.clone(),
                    renderer.queue.clone(),
                    &self.gpu_workers,
                )?);
            }
            let job = Box::new(move |baker: &mut ProbeBaker| {
                if worker_cancel.load(Ordering::Acquire) {
                    let _ = reply.send(Err(format!("{} bake cancelled", kind.name())));
                    wake.request_repaint();
                    return;
                }
                let outcome = ComponentDrawPlan::build_initial_frame(
                    authored.scene(),
                    revision,
                    &Default::default(),
                )
                .map_err(|error| error.to_string())
                .and_then(|mut frame| {
                    frame.set_shader_values(shader_values);
                    let inputs = |position| ProbeCaptureInputs {
                        frame: &frame,
                        meshes: &meshes,
                        textures: &textures,
                        position,
                    };
                    let progress = |done: u32| {
                        let (faces, wake) = (&worker_faces, &wake);
                        move |complete: u8| {
                            faces.store(done + u32::from(complete), Ordering::Relaxed);
                            wake.request_repaint();
                        }
                    };
                    match kind {
                        Kind::Reflection => baker
                            .bake(inputs(positions[0].0[0]), &worker_cancel, progress(0))
                            .map(Output::Panorama),
                        Kind::Light => {
                            let scenery = scenery.as_ref().map(|(terrains, digests)| {
                                bake_inputs::collect(
                                    &frame,
                                    &meshes,
                                    &textures,
                                    &|id| terrains.contains(id),
                                    &mut digests.lock().unwrap_or_else(PoisonError::into_inner),
                                    authored.scene().texels_per_metre(),
                                )
                            });
                            bake_light(
                                &positions,
                                scenery.as_ref(),
                                &worker_cancel,
                                |position, done| {
                                    baker.bake_irradiance(
                                        inputs(position),
                                        &worker_cancel,
                                        progress(FACES * done),
                                    )
                                },
                                |done| progress(FACES * done)(FACES as u8),
                            )
                        }
                    }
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
                    "The probe capture worker stopped. Bake again.",
                ));
            }
            let pin = Pin {
                kind,
                targets,
                probes,
                project,
                epoch: self.document_epoch,
                revision,
                catalog,
            };
            Ok((pin, cancel, faces, receiver))
        })();
        match request {
            Ok((pin, cancel, faces, receiver)) => {
                // Thirty seconds a probe by hand; an AI request keeps its lease.
                let local = Duration::from_secs(30) * pin.probes;
                let deadline = remote
                    .as_ref()
                    .map_or_else(|| Instant::now() + local, |remote| remote.lease.deadline());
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
                        Some(fail(
                            "cancelled",
                            match pin.kind {
                                Kind::Reflection => "The reflection bake deadline expired.",
                                Kind::Light => "The Light Probe bake deadline expired.",
                            },
                        ))
                    } else if capture.remote.is_some() && paused {
                        Some(fail("ai_paused", "The creator paused AI edits."))
                    } else {
                        self.probe_pin_is_current(&pin, capture.remote.is_some())
                            .err()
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
                    Err(TryRecvError::Disconnected) => {
                        Err(fail("capture_failed", "The probe capture worker stopped."))
                    }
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
                let output = match result {
                    Ok(output) => output,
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
                let bytes = match output {
                    Output::Panorama(bytes) => bytes,
                    Output::Irradiance(baked) => {
                        self.finish_light_bake(&pin, remote, baked, Vec::new());
                        ctx.request_repaint();
                        return;
                    }
                    Output::Light { probes, volumes } => {
                        self.publish_volumes(pin, remote, probes, volumes, Vec::new());
                        ctx.request_repaint();
                        return;
                    }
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
                        self.complete_probe_bake(&pin, remote, Err(fail("asset_error", message)))
                    }
                }
                ctx.request_repaint();
            }
            Phase::Volumes {
                probes,
                volumes,
                mut published,
                receiver,
                remote,
            } => {
                let outcome = match receiver.try_recv() {
                    Ok(result) => result.map_err(|(code, message)| fail(code, message)),
                    Err(TryRecvError::Empty) => {
                        self.probe_bake = Some(ProbeBake {
                            pin,
                            phase: Phase::Volumes {
                                probes,
                                volumes,
                                published,
                                receiver,
                                remote,
                            },
                        });
                        return;
                    }
                    Err(TryRecvError::Disconnected) => {
                        Err(fail("asset_error", "The project asset worker stopped."))
                    }
                };
                self.poll_assets(ctx);
                self.reconcile_materials();
                match outcome {
                    Ok(file) => {
                        published.push(file);
                        self.publish_volumes(pin, remote, probes, volumes, published);
                    }
                    Err(failure) => self.complete_probe_bake(&pin, remote, Err(failure)),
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
                        "object_id": pin.targets[0].object,
                        "component_id": pin.targets[0].component,
                        "asset_id": published.id,
                        "source": published.source,
                        "digest": published.digest,
                        "asset_revision": self.material_asset_revision().to_string(),
                        "changed": revision != pin.revision,
                    }))
                });
                self.complete_probe_bake(&pin, remote, result);
                ctx.request_repaint();
            }
        }
    }

    /// Publish the next volume's file, or store everything once all have.
    fn publish_volumes(
        &mut self,
        pin: Pin,
        remote: Option<Remote<CommitLease>>,
        probes: Vec<LightProbeSh>,
        mut volumes: Vec<VolumeBake>,
        published: Vec<PublishedReflection>,
    ) {
        let next = published.len();
        if next == volumes.len() {
            let stored = self.accept_volume_files(&pin, &volumes, &published);
            match stored {
                Ok(baked) => self.finish_light_bake(&pin, remote, probes, baked),
                Err(failure) => self.complete_probe_bake(&pin, remote, Err(failure)),
            }
            return;
        }
        let catalog = published
            .last()
            .map_or_else(|| pin.catalog.clone(), |file| file.catalog.clone());
        let bytes = std::mem::take(&mut volumes[next].hdr);
        let outcome = self
            .asset_watcher
            .as_ref()
            .ok_or_else(|| "The project asset worker is unavailable.".to_owned())
            .and_then(|worker| worker.publish_baked_lighting(bytes, catalog));
        match outcome {
            Ok(receiver) => {
                self.probe_bake = Some(ProbeBake {
                    pin,
                    phase: Phase::Volumes {
                        probes,
                        volumes,
                        published,
                        receiver,
                        remote,
                    },
                })
            }
            Err(message) => {
                self.complete_probe_bake(&pin, remote, Err(fail("asset_error", message)))
            }
        }
    }

    /// Every published volume file is imported as published: what the
    /// volumes store, with the count of unusable probes.
    fn accept_volume_files(
        &self,
        pin: &Pin,
        volumes: &[VolumeBake],
        published: &[PublishedReflection],
    ) -> Result<Vec<(BakedProbeVolume, usize)>, Failure> {
        pin.project
            .verify()
            .map_err(|message| fail("stale_session", message))?;
        let assets = self
            .assets
            .as_ref()
            .filter(|assets| {
                published
                    .last()
                    .is_some_and(|file| assets.matches_identity(&file.catalog))
            })
            .ok_or_else(|| {
                fail(
                    "stale_asset_revision",
                    "Project assets changed during the bake. Bake again.",
                )
            })?;
        volumes
            .iter()
            .zip(published)
            .map(|(volume, file)| {
                let ready = component_reflection_probe::ready_panorama(assets, &file.id)
                    .is_some_and(|info| {
                        info.source == file.source
                            && info.hash.as_deref() == Some(file.digest.as_str())
                    });
                if !ready {
                    return Err(fail(
                        "stale_asset_revision",
                        "The baked probe file changed before it was stored. Bake again.",
                    ));
                }
                Ok((
                    BakedProbeVolume {
                        texture: file.id.clone(),
                        inputs: volume.inputs.clone(),
                    },
                    volume.unusable,
                ))
            })
            .collect()
    }

    /// Store a Light Probe bake and answer the agent that asked for it.
    fn finish_light_bake(
        &mut self,
        pin: &Pin,
        remote: Option<Remote<CommitLease>>,
        probes: Vec<LightProbeSh>,
        volumes: Vec<(BakedProbeVolume, usize)>,
    ) {
        let files: Vec<_> = volumes
            .iter()
            .map(|(baked, unusable)| (baked.texture.clone(), *unusable))
            .collect();
        let stored = volumes.into_iter().map(|(baked, _)| baked).collect();
        let result = self.assign_light_bake(pin, probes, stored).map(|revision| {
            if let Some(remote) = &remote {
                self.note_ai_edit(pin.revision, light_label(pin), remote.app.clone());
            }
            let volumes = self.volume_targets(pin);
            json!({
                "probes": pin.targets.iter().map(|target| json!({
                    "object_id": target.object,
                    "component_id": target.component,
                })).collect::<Vec<_>>(),
                "volumes": volumes.iter().zip(&files).map(|(target, (texture, unusable))| json!({
                    "object_id": target.object,
                    "component_id": target.component,
                    "texture": texture,
                    "unusable_probes": unusable,
                })).collect::<Vec<_>>(),
                "changed": revision != pin.revision,
            })
        });
        self.complete_probe_bake(pin, remote, result);
    }

    /// The bake's targets that are Light Probe Volumes, in order.
    fn volume_targets<'p>(&self, pin: &'p Pin) -> Vec<&'p Target> {
        let scene = self.session.scene();
        pin.targets
            .iter()
            .filter(|target| {
                scene
                    .objects
                    .iter()
                    .find(|object| object.id == target.object)
                    .and_then(|object| {
                        object
                            .components
                            .iter()
                            .find(|component| component.id == target.component)
                    })
                    .is_some_and(|component| {
                        matches!(component.kind, Component::LightProbeVolume(_))
                    })
            })
            .collect()
    }

    fn probe_pin_is_current(&self, pin: &Pin, remote: bool) -> Result<(), Failure> {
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
        let transition_pending = if remote {
            self.remote_publication_blocked()
        } else {
            self.ai_transition_pending()
        };
        if self.runtime.in_play_mode() || self.authored_edit_pending() || transition_pending {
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
            .find(|object| object.id == pin.targets[0].object)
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
            .find(|component| component.id == pin.targets[0].component)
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
        pin: &Pin,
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
                let (source, message) = match pin.kind {
                    Kind::Reflection => (
                        Text::ReflectionProbe.plain(),
                        Text::ReflectionProbeBaked.plain().to_owned(),
                    ),
                    Kind::Light => (
                        Text::LightProbe.plain(),
                        Text::LightProbeBakeDone
                            .plain()
                            .replace("{count}", &pin.targets.len().to_string()),
                    ),
                };
                self.console
                    .push(crate::console::Level::Info, source, message);
            }
            Err((_, message)) => self.error = Some(message),
        }
    }

    /// One named probe of `kind`, enabled with every ancestor, and where it is.
    fn probe_target(&self, kind: Kind, target: Target) -> Result<(Target, [f64; 3]), Failure> {
        let name = kind.name();
        let scene = self.session.scene();
        let (row, owner) = scene
            .objects
            .iter()
            .enumerate()
            .find(|(_, object)| object.id == target.object)
            .ok_or_else(|| {
                fail(
                    "object_not_found",
                    format!("Choose the object that owns this {name}."),
                )
            })?;
        let component = owner
            .components
            .iter()
            .find(|component| component.id == target.component)
            .filter(|component| match kind {
                Kind::Reflection => matches!(component.kind, Component::ReflectionProbe(_)),
                Kind::Light => matches!(component.kind, Component::LightProbe(_)),
            })
            .ok_or_else(|| {
                fail(
                    "component_not_found",
                    format!("Choose the exact {name} component."),
                )
            })?;
        if !component.enabled || !self.effectively_enabled(row) {
            return Err(fail(
                "probe_disabled",
                format!("Enable the {name} and its object before baking."),
            ));
        }
        let position = self
            .preview_world
            .get(row)
            .map(|world| world.w_axis.truncate().to_array())
            .ok_or_else(|| {
                fail(
                    "probe_unavailable",
                    format!("The {name} position is unavailable."),
                )
            })?;
        Ok((target, position))
    }

    fn effectively_enabled(&self, row: usize) -> bool {
        let objects = &self.session.scene().objects;
        let mut ancestor = Some(row);
        !std::iter::from_fn(|| {
            let index = ancestor?;
            ancestor = self.parents[index];
            Some(index)
        })
        .any(|index| !objects[index].enabled)
    }

    /// One named Light Probe or Light Probe Volume, enabled with every
    /// ancestor, and where it captures.
    fn light_spot(&self, target: Target) -> Result<Spot, Failure> {
        let volume = self
            .session
            .scene()
            .objects
            .iter()
            .enumerate()
            .find(|(_, object)| object.id == target.object)
            .and_then(|(row, object)| {
                let component = object
                    .components
                    .iter()
                    .find(|component| component.id == target.component)?;
                match &component.kind {
                    Component::LightProbeVolume(volume) => Some((row, component.enabled, volume)),
                    _ => None,
                }
            });
        let Some((row, enabled, volume)) = volume else {
            let (target, position) = self.probe_target(Kind::Light, target)?;
            return Ok(Spot {
                target,
                positions: vec![position],
                volume: false,
            });
        };
        if !enabled || !self.effectively_enabled(row) {
            return Err(fail(
                "probe_disabled",
                "Enable the Light Probe Volume and its object before baking.",
            ));
        }
        let world = self.preview_world.get(row).ok_or_else(|| {
            fail(
                "probe_unavailable",
                "The Light Probe Volume position is unavailable.",
            )
        })?;
        Ok(Spot {
            target,
            positions: volume.probe_positions(*world),
            volume: true,
        })
    }

    /// Every enabled Light Probe Volume on an enabled object, in scene order.
    fn enabled_light_probe_volumes(&self) -> Vec<Spot> {
        let objects = &self.session.scene().objects;
        let mut spots = Vec::new();
        for (row, object) in objects.iter().enumerate() {
            let Some(world) = self.preview_world.get(row) else {
                continue;
            };
            if !self.effectively_enabled(row) {
                continue;
            }
            for component in &object.components {
                if let (true, Component::LightProbeVolume(volume)) =
                    (component.enabled, &component.kind)
                {
                    spots.push(Spot {
                        target: Target {
                            object: object.id.clone(),
                            component: component.id.clone(),
                        },
                        positions: volume.probe_positions(*world),
                        volume: true,
                    });
                }
            }
        }
        spots
    }

    /// Every enabled Light Probe on an enabled object, in scene order.
    fn enabled_light_probes(&self) -> Vec<(Target, [f64; 3])> {
        let objects = &self.session.scene().objects;
        objects
            .iter()
            .enumerate()
            .filter(|&(row, _)| self.effectively_enabled(row))
            .flat_map(|(row, object)| {
                let position = self
                    .preview_world
                    .get(row)
                    .map(|world| world.w_axis.truncate().to_array());
                object.components.iter().filter_map(move |component| {
                    (component.enabled && matches!(component.kind, Component::LightProbe(_)))
                        .then_some(())?;
                    Some((
                        Target {
                            object: object.id.clone(),
                            component: component.id.clone(),
                        },
                        position?,
                    ))
                })
            })
            .collect()
    }

    /// Store every baked probe's coefficients and every volume's file in
    /// one revision and Undo step.
    fn assign_light_bake(
        &mut self,
        pin: &Pin,
        baked: Vec<LightProbeSh>,
        volumes: Vec<BakedProbeVolume>,
    ) -> Result<u64, Failure> {
        if self.document_epoch != pin.epoch || self.prefab_stage.is_some() {
            return Err(fail("stale_session", "The open scene changed. Bake again."));
        }
        if self.session.revision() != pin.revision
            || baked.len() + volumes.len() != pin.targets.len()
        {
            return Err(fail(
                "stale_revision",
                "The scene changed during the bake. Bake again.",
            ));
        }
        let mut objects: Vec<rot_scene::component_scene::ObjectNode> = Vec::new();
        let (mut baked, mut volumes) = (baked.into_iter(), volumes.into_iter());
        for target in &pin.targets {
            let index = match objects.iter().position(|object| object.id == target.object) {
                Some(index) => index,
                None => {
                    let object = self
                        .session
                        .scene()
                        .objects
                        .iter()
                        .find(|object| object.id == target.object)
                        .ok_or_else(|| {
                            fail("object_not_found", "The Light Probe owner is unavailable.")
                        })?;
                    objects.push(object.clone());
                    objects.len() - 1
                }
            };
            let kind = objects[index]
                .components
                .iter_mut()
                .find(|component| component.id == target.component)
                .map(|component| &mut component.kind);
            let stored = match kind {
                Some(Component::LightProbe(probe)) => baked.next().map(|sh| probe.sh = Some(sh)),
                Some(Component::LightProbeVolume(volume)) => {
                    volumes.next().map(|baked| volume.baked = Some(baked))
                }
                _ => None,
            };
            if stored.is_none() {
                return Err(fail(
                    "component_not_found",
                    "The Light Probe is unavailable.",
                ));
            }
        }
        let scene = self.session.scene();
        objects.retain(|object| !scene.objects.iter().any(|old| old == object));
        if objects.is_empty() {
            return Ok(pin.revision);
        }
        let next = self
            .session
            .put_objects(pin.revision, objects)
            .map_err(|error| fail("probe_unavailable", error.to_string()))?;
        if next != pin.revision {
            self.session
                .label_edit(pin.revision, light_label(pin).plain());
            self.refresh();
        }
        Ok(next)
    }
}

/// Capture every single Light Probe and every usable probe of each volume.
/// A volume's probe inside solid static scenery is marked unusable and not
/// captured. `capture(position, done)` bakes one point after `done`
/// others; `skip(done)` reports a point left out.
fn bake_light(
    targets: &[(Vec<[f64; 3]>, bool)],
    scenery: Option<&bake_inputs::Collected<'_>>,
    cancel: &AtomicBool,
    mut capture: impl FnMut([f64; 3], u32) -> Result<LightProbeSh, String>,
    mut skip: impl FnMut(u32),
) -> Result<Output, String> {
    let mut probes = Vec::new();
    let mut volumes = Vec::new();
    let mut done = 0;
    for (positions, volume) in targets {
        if !volume {
            probes.push(capture(positions[0], done)?);
            done += 1;
            continue;
        }
        let scenery = scenery.ok_or("The static scenery is unavailable.")?;
        let points: Vec<_> = positions
            .iter()
            .map(|position| glam::DVec3::from_array(*position).as_vec3())
            .collect();
        let buried = scenery.buried(&points);
        let mut baked = Vec::with_capacity(positions.len());
        for (&position, buried) in positions.iter().zip(buried) {
            if cancel.load(Ordering::Acquire) {
                return Err("Light probe bake cancelled".into());
            }
            baked.push(if buried {
                skip(done);
                None
            } else {
                Some(capture(position, done)?)
            });
            done += 1;
        }
        volumes.push(VolumeBake {
            hdr: light_probe_volume::encode(&baked),
            inputs: light_probe_volume::inputs(scenery.inputs(), positions),
            unusable: baked.iter().filter(|probe| probe.is_none()).count(),
        });
    }
    Ok(if volumes.is_empty() {
        Output::Irradiance(probes)
    } else {
        Output::Light { probes, volumes }
    })
}

/// The Undo and AI activity label of a Light Probe bake.
fn light_label(pin: &Pin) -> Text {
    if pin.targets.len() == 1 {
        Text::ReflectionProbeBake
    } else {
        Text::LightProbeBakeAll
    }
}

/// `object_id` and `component_id` together, or neither.
fn target_argument(args: &Value) -> Result<Option<Target>, Failure> {
    let id = |key: &str| match &args[key] {
        Value::Null => Ok(None),
        value => value
            .as_str()
            .filter(|id| rot_scene::validate_id(id).is_ok())
            .map(|id| Some(id.to_owned()))
            .ok_or_else(|| fail("invalid_arguments", format!("{key} must be an ID."))),
    };
    match (id("object_id")?, id("component_id")?) {
        (Some(object), Some(component)) => Ok(Some(Target { object, component })),
        (None, None) => Ok(None),
        _ => Err(fail(
            "invalid_arguments",
            "Pass object_id and component_id together, or neither to bake every Light Probe.",
        )),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{scene_editor::component_light_probe_volume, workspace::Action};
    use rot_scene::component_scene::{ComponentScene, ComponentSession};

    fn panorama(red: u8) -> Vec<u8> {
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        bytes.extend([red, 100, 80, 129].repeat(2));
        bytes
    }

    fn queue_capture(editor: &mut ComponentWorkspace, bytes: Vec<u8>, lease: Option<RequestLease>) {
        let target = Target {
            object: "room".into(),
            component: "probe".into(),
        };
        queue_output(
            editor,
            Kind::Reflection,
            vec![target],
            Output::Panorama(bytes),
            lease,
        );
    }

    fn queue_output(
        editor: &mut ComponentWorkspace,
        kind: Kind,
        targets: Vec<Target>,
        output: Output,
        lease: Option<RequestLease>,
    ) {
        let (send, receiver) = mpsc::sync_channel(1);
        send.try_send(Ok(output)).unwrap();
        editor.probe_bake = Some(ProbeBake {
            pin: Pin {
                kind,
                probes: targets.len() as u32,
                targets,
                project: editor.startup_project.clone().unwrap(),
                epoch: editor.document_epoch,
                revision: editor.session.revision(),
                catalog: editor.assets.as_ref().unwrap().state_identity(),
            },
            phase: Phase::Capturing(Capture {
                cancel: Arc::new(AtomicBool::new(false)),
                faces: Arc::new(AtomicU32::new(6)),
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
        queue_capture(&mut editor, panorama(120), Some(lease));
        assert!(editor.queue_native_close());
        editor.defer_native_close_for_input();
        poll(&mut editor, &ctx);
        assert_eq!(response().unwrap()["error"]["code"], "drafts_pending");
        assert_eq!(assignment(&editor), None);
        assert_eq!(editor.session.revision(), 0);
        editor.native_close = None;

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

    fn light_sh(editor: &ComponentWorkspace, object: usize) -> Option<LightProbeSh> {
        let Component::LightProbe(probe) =
            &editor.session.scene().objects[object].components[0].kind
        else {
            panic!("missing test Light Probe")
        };
        probe.sh
    }

    #[test]
    fn light_probe_bake_all_stores_coefficients_in_one_undo_step() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&scratch).unwrap();
        let project = tempfile::Builder::new()
            .prefix("light-probe-")
            .tempdir_in(std::fs::canonicalize(scratch).unwrap())
            .unwrap();
        let object = |id: &str, x: f32, enabled: bool| {
            json!({"id":id,"name":id,"enabled":true,"parent":null,
                "transform":{"translation":[x,1,0],"rotation":[0,0,0],"scale":[1,1,1]},
                "components":[{"id":format!("{id}-light"),"enabled":enabled,"type":"light_probe"}]})
        };
        let bytes = serde_json::to_vec(&json!({"format":"rot-scene","format_version":23,"scene":{
            "id":"light-bake","objects":[object("kiln",0.,true),object("yard",10.,true),
                object("shed",20.,false)]
        }}))
        .unwrap();
        let scene = ComponentScene::read_json(bytes.as_slice()).unwrap();
        let mut editor = ComponentWorkspace::new(
            project.path().join("scene.json"),
            ComponentSession::new(scene).unwrap(),
        );
        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(8);
        while editor.assets.is_none() {
            editor.poll_assets(&ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }

        // Bake All takes every enabled probe, with its world position.
        let all = editor.enabled_light_probes();
        let found: Vec<_> = all
            .iter()
            .map(|(target, position)| (target.component.as_str(), *position))
            .collect();
        assert_eq!(
            found,
            [("kiln-light", [0., 1., 0.]), ("yard-light", [10., 1., 0.])]
        );
        let targets: Vec<_> = all.into_iter().map(|(target, _)| target).collect();
        let amber = [[0.9, 0.5, 0.1]; 9];
        let blue = [[0.1, 0.2, 0.6]; 9];

        let (lease, mut response, _authority) =
            crate::bridge::owned_test_lease(Instant::now() + Duration::from_secs(8));
        queue_output(
            &mut editor,
            Kind::Light,
            targets.clone(),
            Output::Irradiance(vec![amber, blue]),
            Some(lease),
        );
        poll(&mut editor, &ctx);
        let response = response().expect("completion receipt");
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(
            response["result"]["probes"][1]["component_id"],
            "yard-light"
        );
        assert_eq!(
            (light_sh(&editor, 0), light_sh(&editor, 1)),
            (Some(amber), Some(blue))
        );
        assert_eq!(light_sh(&editor, 2), None, "a disabled probe is left alone");
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::LightProbeBakeAll.plain())
        );
        editor.command(Action::Undo);
        assert_eq!((light_sh(&editor, 0), light_sh(&editor, 1)), (None, None));
        editor.command(Action::Redo);
        assert_eq!(light_sh(&editor, 1), Some(blue));

        // Baking one probe again is its own step; the same light is no change.
        let before = editor.session.revision();
        queue_output(
            &mut editor,
            Kind::Light,
            targets[..1].to_vec(),
            Output::Irradiance(vec![amber]),
            None,
        );
        poll(&mut editor, &ctx);
        assert_eq!(editor.error, None);
        assert_eq!(editor.session.revision(), before);
        queue_output(
            &mut editor,
            Kind::Light,
            targets[..1].to_vec(),
            Output::Irradiance(vec![blue]),
            None,
        );
        poll(&mut editor, &ctx);
        assert_eq!(light_sh(&editor, 0), Some(blue));
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::ReflectionProbeBake.plain())
        );

        // Cancel and a stale scene keep the stored light.
        let revision = editor.session.revision();
        queue_output(
            &mut editor,
            Kind::Light,
            targets.clone(),
            Output::Irradiance(vec![amber, amber]),
            None,
        );
        editor.edit_light_probe(&ctx, "kiln-light".into(), Edit::Cancel);
        poll(&mut editor, &ctx);
        assert_eq!(editor.error.as_deref(), Some("Light Probe bake cancelled."));
        queue_output(
            &mut editor,
            Kind::Light,
            targets,
            Output::Irradiance(vec![amber, amber]),
            None,
        );
        editor.probe_bake.as_mut().unwrap().pin.revision = revision - 1;
        poll(&mut editor, &ctx);
        assert_eq!(
            editor.error.as_deref(),
            Some("The scene changed during the bake. Bake again.")
        );
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(light_sh(&editor, 1), Some(blue));
    }

    #[test]
    fn light_probe_bake_arguments_take_one_probe_or_all() {
        let target = |args: Value| target_argument(&args).map(|t| t.map(|t| t.component));
        assert_eq!(target(json!({})), Ok(None));
        assert_eq!(
            target(json!({"object_id":"kiln","component_id":"light"})),
            Ok(Some("light".into()))
        );
        assert_eq!(
            target(json!({"object_id":"kiln"})).unwrap_err().0,
            "invalid_arguments"
        );
        assert_eq!(
            target(json!({"object_id":"kiln","component_id":"../x"}))
                .unwrap_err()
                .0,
            "invalid_arguments"
        );
    }

    fn volume_workspace() -> (tempfile::TempDir, ComponentWorkspace, egui::Context) {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&scratch).unwrap();
        let project = tempfile::Builder::new()
            .prefix("light-volume-")
            .tempdir_in(std::fs::canonicalize(scratch).unwrap())
            .unwrap();
        let object = |id: &str, at: [f32; 3], scale: f32, parts: Value| {
            json!({"id":id,"name":id,"enabled":true,"parent":null,
                "transform":{"translation":at,"rotation":[0,0,0],"scale":[scale,scale,scale]},
                "components":parts})
        };
        let volume = |id: &str| {
            json!([{"id":id,"enabled":true,"type":"light_probe_volume",
                "size":[2,2,2],"probes":[2,2,2]}])
        };
        // A static block over the room's +X +Y +Z corner probe.
        let wall = json!([{"id":"wall-mesh","enabled":true,"type":"mesh_renderer",
            "geometry":{"type":"cube"},"tint":[1,1,1,1],"static":true}]);
        let bytes = serde_json::to_vec(&json!({"format":"rot-scene","format_version":23,"scene":{
            "id":"light-volume","objects":[
                object("room",[0.,1.,0.],1.,volume("room-volume")),
                object("wall",[1.,2.,1.],0.6,wall),
                object("shed",[10.,1.,0.],1.,volume("shed-volume"))]
        }}))
        .unwrap();
        let scene = ComponentScene::read_json(bytes.as_slice()).unwrap();
        let mut editor = ComponentWorkspace::new(
            project.path().join("scene.json"),
            ComponentSession::new(scene).unwrap(),
        );
        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(8);
        while editor.assets.is_none() {
            editor.poll_assets(&ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        (project, editor, ctx)
    }

    fn stored_volume(editor: &ComponentWorkspace) -> Option<BakedProbeVolume> {
        let Component::LightProbeVolume(volume) =
            &editor.session.scene().objects[0].components[0].kind
        else {
            panic!("missing test Light Probe Volume")
        };
        volume.baked.clone()
    }

    fn hdr_count(project: &tempfile::TempDir) -> usize {
        std::fs::read_dir(project.path().join("Assets/BakedLighting")).map_or(0, |entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "hdr"))
                .count()
        })
    }

    #[test]
    fn light_probe_volume_bake_skips_a_probe_in_a_wall_cancels_and_undoes_in_one_step() {
        let (project, mut editor, ctx) = volume_workspace();
        let spots = editor.enabled_light_probe_volumes();
        assert_eq!(spots.len(), 2);
        assert_eq!(spots[0].target.component, "room-volume");
        assert_eq!(spots[0].positions.len(), 8);
        assert_eq!(spots[0].positions[7], [1.0, 2.0, 1.0]);
        let targets: Vec<_> = spots
            .iter()
            .map(|spot| (spot.positions.clone(), spot.volume))
            .collect();
        let frame =
            ComponentDrawPlan::build_initial_frame(editor.session.scene(), 0, &Default::default())
                .unwrap();
        let scenery = bake_inputs::collect(
            &frame,
            &editor.meshes,
            &editor.textures,
            &|_| false,
            &mut Default::default(),
            editor.session.scene().texels_per_metre(),
        );
        let amber = [[0.9, 0.5, 0.1]; 9];

        // The probe inside the static block is marked, not captured.
        let mut captured = Vec::new();
        let cancel = AtomicBool::new(false);
        let output = bake_light(
            &targets,
            Some(&scenery),
            &cancel,
            |position, _| {
                captured.push(position);
                Ok(amber)
            },
            |_| {},
        )
        .unwrap();
        let Output::Light { probes, volumes } = output else {
            panic!("a volume bake publishes files")
        };
        assert!(probes.is_empty());
        assert_eq!((volumes[0].unusable, volumes[1].unusable), (1, 0));
        assert_eq!(captured.len(), 15);
        assert!(!captured.contains(&[1.0, 2.0, 1.0]));
        let texture = rot_assets::decode_texture_source(
            rot_assets::TextureSourceFormat::Hdr,
            &volumes[0].hdr,
            rot_assets::TextureRole::BaseColor,
        )
        .unwrap();
        let read = light_probe_volume::decode(Some(&texture), 8).unwrap();
        assert_eq!(read[7], None);
        assert!(read[..7].iter().all(Option::is_some));

        // Cancel part way: the capture stops and nothing comes back.
        let mut count = 0;
        let cancelled = bake_light(
            &targets,
            Some(&scenery),
            &cancel,
            |_, _| {
                count += 1;
                if count == 3 {
                    cancel.store(true, Ordering::Release);
                }
                Ok(amber)
            },
            |_| {},
        );
        assert!(cancelled.is_err());
        assert_eq!(count, 3);
        drop(scenery);

        // The bake publishes the file and stores it in one Undo step.
        let room = Target {
            object: "room".into(),
            component: "room-volume".into(),
        };
        let mut volumes = volumes;
        volumes.truncate(1);
        let inputs = volumes[0].inputs.clone();
        let (lease, mut response, _authority) =
            crate::bridge::owned_test_lease(Instant::now() + Duration::from_secs(8));
        queue_output(
            &mut editor,
            Kind::Light,
            vec![room.clone()],
            Output::Light {
                probes: Vec::new(),
                volumes,
            },
            Some(lease),
        );
        poll(&mut editor, &ctx);
        let response = response().expect("completion receipt");
        assert_eq!(response["ok"], true, "{response}");
        let file = &response["result"]["volumes"][0];
        assert_eq!(file["component_id"], "room-volume");
        assert_eq!(file["unusable_probes"], 1);
        let stored = stored_volume(&editor).expect("the volume is baked");
        assert_eq!(file["texture"], stored.texture.as_str());
        assert_eq!(stored.inputs, inputs);
        assert_eq!(hdr_count(&project), 1);
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::ReflectionProbeBake.plain())
        );
        let Component::LightProbeVolume(volume) =
            &editor.session.scene().objects[0].components[0].kind
        else {
            unreachable!()
        };
        assert_eq!(
            component_light_probe_volume::state(volume, editor.assets.as_ref()),
            component_light_probe_volume::State::Baked(1)
        );
        editor.command(Action::Undo);
        assert_eq!(stored_volume(&editor), None);
        editor.command(Action::Redo);
        assert_eq!(stored_volume(&editor), Some(stored.clone()));

        // A cancelled bake stores and publishes nothing.
        let revision = editor.session.revision();
        queue_output(
            &mut editor,
            Kind::Light,
            vec![room],
            Output::Light {
                probes: Vec::new(),
                volumes: vec![VolumeBake {
                    hdr: light_probe_volume::encode(&[Some([[0.1, 0.2, 0.6]; 9]); 8]),
                    inputs: "ab".repeat(32),
                    unusable: 0,
                }],
            },
            None,
        );
        editor.edit_light_probe(&ctx, "room-volume".into(), Edit::Cancel);
        poll(&mut editor, &ctx);
        assert_eq!(editor.error.as_deref(), Some("Light Probe bake cancelled."));
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(stored_volume(&editor), Some(stored));
        assert_eq!(hdr_count(&project), 1);
    }
}
