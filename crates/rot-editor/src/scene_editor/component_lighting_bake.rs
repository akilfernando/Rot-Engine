//! Bake Lighting: the sky and one bounce of light on static scenery, traced
//! on CPU worker threads from the scene at one revision. The texture
//! publishes like a probe panorama, and the scene stores it in one Undo
//! step. The workspace also checks whether the stored bake still matches
//! the scene, and says so in the Scene view.
use super::ComponentWorkspace;
use crate::{
    bridge::{CommitLease, RequestLease},
    console::Level,
    scene_editor::{
        asset_commands, component_reflection_probe, project_assets::PublishedReflection,
        project_startup::ProjectDirectory,
    },
    strings::Text,
};
use eframe::egui;
use rot_assets::AssetStateIdentity;
use rot_render::bake_inputs::{self, MeshDigests};
use rot_scene::{
    component_scene::{Component, ComponentScene},
    BakedLighting, BakedRenderer, ComponentDrawPlan,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    num::NonZeroUsize,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, TryRecvError},
        Arc, Mutex, PoisonError,
    },
    time::{Duration, Instant},
};

type Failure = (String, String);
type AssetResult = Result<PublishedReflection, (&'static str, String)>;

fn fail(code: &str, message: impl Into<String>) -> Failure {
    (code.into(), message.into())
}

struct Remote<T> {
    token: String,
    app: Option<String>,
    lease: T,
}

struct Pin {
    project: ProjectDirectory,
    epoch: u64,
    revision: u64,
    catalog: AssetStateIdentity,
}

/// A finished trace. The texture bytes leave when they publish.
struct Traced {
    hdr: Vec<u8>,
    renderers: Vec<BakedRenderer>,
    inputs: String,
    vertices: usize,
    /// Lightmap texels, and receiving renderers left per-vertex.
    texels: u64,
    per_vertex: usize,
    texels_per_metre: u32,
    seconds: f64,
}

struct Tracing {
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    receiver: Receiver<Result<Traced, String>>,
    refusal: Option<Failure>,
    remote: Option<Remote<RequestLease>>,
}

impl Drop for Tracing {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

enum Phase {
    Tracing(Tracing),
    Publishing {
        traced: Traced,
        receiver: Receiver<AssetResult>,
        remote: Option<Remote<CommitLease>>,
    },
}

pub(super) struct LightingBake {
    pin: Pin,
    phase: Phase,
}

impl LightingBake {
    pub(super) fn publishing(&self) -> bool {
        matches!(self.phase, Phase::Publishing { .. })
    }
}

/// How far a running bake is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Progress {
    Tracing { done: usize, total: usize },
    Cancelling,
    Publishing,
}

/// The document epoch, scene revision, asset state and loaded resource
/// counts a freshness check read.
type Key = (u64, u64, u64, usize, usize);

/// Whether the scene's stored bake still matches what a bake would read now.
#[derive(Default)]
pub(super) struct Freshness {
    checked: Option<Key>,
    out_of_date: bool,
    /// A baked Light Probe Volume no longer matches its scenery or place.
    volumes_out_of_date: bool,
    pending: Option<(Key, Receiver<Checked>)>,
    digests: Arc<Mutex<MeshDigests>>,
    /// Entries already reported, by texture and component.
    warned: BTreeSet<(String, String)>,
    /// Tools → Bake Lighting shows the bake's size: check even without a
    /// bake. Set each frame the menu draws.
    size_wanted: bool,
    /// The lightmap texels a bake would write, from the check of `checked`.
    texels: Option<u64>,
}

struct Checked {
    inputs: String,
    mismatched: Vec<String>,
    stale_volumes: bool,
    /// The lightmap texels a bake would write now.
    texels: u64,
}

/// Whether the scene has a Light Probe Volume with a bake to check.
fn has_baked_volume(scene: &ComponentScene) -> bool {
    scene.objects.iter().any(|object| {
        object.components.iter().any(|component| {
            matches!(&component.kind, Component::LightProbeVolume(volume) if volume.baked.is_some())
        })
    })
}

/// Every core but one: the result is the same for any count.
fn threads() -> NonZeroUsize {
    std::thread::available_parallelism()
        .map_or(1, |cores| cores.get().saturating_sub(1))
        .try_into()
        .unwrap_or(NonZeroUsize::MIN)
}

fn has_static_renderer(scene: &ComponentScene) -> bool {
    scene.objects.iter().any(|object| {
        object.components.iter().any(|component| {
            component.enabled
                && matches!(
                    component.kind,
                    Component::MeshRenderer {
                        is_static: true,
                        ..
                    }
                )
        })
    })
}

/// Trace the static scenery of `scene` at `revision`.
#[allow(clippy::too_many_arguments)]
fn trace(
    scene: &ComponentScene,
    revision: u64,
    meshes: &rot_app::MeshMap,
    textures: &rot_app::TextureMap,
    terrains: &BTreeSet<String>,
    digests: &Mutex<MeshDigests>,
    cancel: &AtomicBool,
    done: &AtomicUsize,
    total: &AtomicUsize,
) -> Result<Traced, String> {
    let start = Instant::now();
    let frame = ComponentDrawPlan::build_initial_frame(scene, revision, &Default::default())
        .map_err(|error| error.to_string())?;
    let collected = bake_inputs::collect(
        &frame,
        meshes,
        textures,
        &|id| terrains.contains(id),
        &mut digests.lock().unwrap_or_else(PoisonError::into_inner),
        scene.texels_per_metre(),
    );
    let vertices = collected.receiving_vertices();
    if vertices == 0 {
        return Err(Text::BakeLightingNone.plain().into());
    }
    let lightmaps = collected.lightmaps();
    if lightmaps.texels > rot_scene::baked_lighting::MAX_LIGHTMAP_TEXELS {
        return Err(too_large(lightmaps.texels));
    }
    total.store(collected.work(&lightmaps), Ordering::Relaxed);
    let baked = collected
        .bake(lightmaps, threads(), cancel, done)
        .map_err(|_| Text::BakeLightingCancelled.plain().to_owned())?;
    Ok(Traced {
        hdr: baked.hdr,
        renderers: baked.renderers,
        inputs: baked.inputs,
        vertices: baked.vertices,
        texels: baked.texels,
        per_vertex: baked.per_vertex,
        texels_per_metre: baked.texels_per_metre,
        seconds: start.elapsed().as_secs_f64(),
    })
}

/// A number with thousands separated by commas.
pub(super) fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn too_large(texels: u64) -> String {
    Text::BakeLightingTooLarge
        .plain()
        .replace("{texels}", &grouped(texels))
        .replace(
            "{limit}",
            &grouped(rot_scene::baked_lighting::MAX_LIGHTMAP_TEXELS),
        )
}

/// What a bake of `scene` would read now, the stored entries whose meshes
/// changed their vertex count, and whether a baked Light Probe Volume no
/// longer matches what it would read.
fn check(
    scene: &ComponentScene,
    baked: Option<&BakedLighting>,
    meshes: &rot_app::MeshMap,
    textures: &rot_app::TextureMap,
    terrains: &BTreeSet<String>,
    digests: &Mutex<MeshDigests>,
) -> Option<Checked> {
    let frame = ComponentDrawPlan::build_initial_frame(scene, 0, &Default::default()).ok()?;
    let mut digests = digests.lock().unwrap_or_else(PoisonError::into_inner);
    let collected = bake_inputs::collect(
        &frame,
        meshes,
        textures,
        &|id| terrains.contains(id),
        &mut digests,
        scene.texels_per_metre(),
    );
    let texels = collected.lightmaps().texels;
    let world = scene.world_matrices().ok()?;
    let stale_volumes = scene.objects.iter().zip(&world).any(|(object, world)| {
        object
            .components
            .iter()
            .any(|component| match &component.kind {
                Component::LightProbeVolume(volume) => {
                    volume.baked.as_ref().is_some_and(|stored| {
                        let positions = volume.probe_positions(*world);
                        rot_render::light_probe_volume::inputs(collected.inputs(), &positions)
                            != stored.inputs
                    })
                }
                _ => false,
            })
    });
    let checked = Checked {
        inputs: collected.inputs().to_owned(),
        mismatched: baked.map_or_else(Vec::new, |baked| {
            collected
                .mismatched(baked)
                .into_iter()
                .map(str::to_owned)
                .collect()
        }),
        stale_volumes,
        texels,
    };
    drop(collected);
    digests.trim();
    Some(checked)
}

impl ComponentWorkspace {
    /// Tools → Bake Lighting.
    pub(super) fn bake_lighting(&mut self, ctx: &egui::Context) {
        if let Err((_, message)) = self.start_lighting_bake(ctx, None) {
            self.error = Some(message);
        }
        ctx.request_repaint();
    }

    pub(super) fn cancel_lighting_bake(&mut self) {
        if let Some(LightingBake {
            phase: Phase::Tracing(tracing),
            ..
        }) = &mut self.lighting_bake
        {
            tracing.refusal = Some(fail("cancelled", Text::BakeLightingCancelled.plain()));
            tracing.cancel.store(true, Ordering::Release);
        }
    }

    pub(super) fn lighting_bake_progress(&self) -> Option<Progress> {
        self.lighting_bake.as_ref().map(|job| match &job.phase {
            Phase::Tracing(tracing) if tracing.cancel.load(Ordering::Acquire) => {
                Progress::Cancelling
            }
            Phase::Tracing(tracing) => Progress::Tracing {
                done: tracing.done.load(Ordering::Relaxed),
                total: tracing.total.load(Ordering::Relaxed),
            },
            Phase::Publishing { .. } => Progress::Publishing,
        })
    }

    /// The scene has a bake and the last check found it out of date.
    pub(super) fn baked_lighting_out_of_date(&self) -> bool {
        self.session.scene().baked_lighting.is_some() && self.lighting_freshness.out_of_date
    }

    /// A baked Light Probe Volume and the last check found one out of date.
    pub(super) fn light_probes_out_of_date(&self) -> bool {
        self.lighting_freshness.volumes_out_of_date && has_baked_volume(self.session.scene())
    }

    /// `scene_lighting_bake`: bake the open scene's static scenery.
    pub(in crate::scene_editor) fn dispatch_lighting_bake(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        if let Err(failure) = self.lighting_bake_arguments(token, args) {
            lease.respond(self.ai_response(token, Err(failure)));
            return;
        }
        let remote = Remote {
            app: lease.client_display_name(),
            token: token.into(),
            lease,
        };
        self.start_lighting_bake(ctx, Some(remote)).ok();
    }

    fn lighting_bake_arguments(&self, token: &str, args: &Value) -> Result<(), Failure> {
        args.as_object()
            .filter(|fields| {
                crate::scene_editor::material_commands::exact_keys(
                    fields,
                    &["expected_session_token", "expected_revision"],
                    &[],
                )
            })
            .ok_or_else(|| fail("invalid_arguments", "Pass the current scene guards."))?;
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(fail("stale_session", "Inspect the open scene again."));
        }
        let revision = asset_commands::decimal(&args["expected_revision"], "expected_revision")?;
        if self.session.revision() != revision {
            return Err(fail("stale_revision", "Inspect the current scene again."));
        }
        Ok(())
    }

    /// The mesh digests bakes and the freshness check share.
    pub(super) fn bake_digests(&self) -> Arc<Mutex<MeshDigests>> {
        Arc::clone(&self.lighting_freshness.digests)
    }

    /// Mesh assets imported from terrain files: terrain never bakes.
    pub(super) fn terrain_meshes(&self) -> BTreeSet<String> {
        let Some(assets) = self.assets.as_ref() else {
            return BTreeSet::new();
        };
        self.meshes
            .keys()
            .filter(|id| {
                assets.asset_info(id).is_some_and(|info| {
                    info.kind == rot_assets::AssetKind::Mesh && info.source.ends_with(".terrain")
                })
            })
            .cloned()
            .collect()
    }

    fn start_lighting_bake(
        &mut self,
        ctx: &egui::Context,
        remote: Option<Remote<RequestLease>>,
    ) -> Result<(), Failure> {
        let started = (|| {
            if self.lighting_bake.is_some() {
                return Err(fail("bake_busy", Text::BakeLightingBusy.plain()));
            }
            if self.prefab_stage.is_some() || self.runtime.in_play_mode() {
                return Err(fail("edit_required", Text::BakeLightingEditMode.plain()));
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
            if !has_static_renderer(self.session.scene()) {
                return Err(fail("nothing_static", Text::BakeLightingNone.plain()));
            }
            // A bake sees the ground as it is in the file.
            #[cfg(any(target_os = "linux", windows))]
            self.close_terrain_shape();
            let revision = self.session.revision();
            // The Arc-backed scene and resource maps; the worker builds the
            // frame, so the UI thread does no projection.
            let authored = self.session.detached_copy();
            let meshes = self.meshes.clone();
            let textures = self.textures.clone();
            let terrains = self.terrain_meshes();
            let digests = Arc::clone(&self.lighting_freshness.digests);
            let cancel = Arc::new(AtomicBool::new(false));
            let done = Arc::new(AtomicUsize::new(0));
            let total = Arc::new(AtomicUsize::new(0));
            let (worker_cancel, worker_done, worker_total) =
                (Arc::clone(&cancel), Arc::clone(&done), Arc::clone(&total));
            let wake = ctx.clone();
            let (reply, receiver) = mpsc::sync_channel(1);
            std::thread::Builder::new()
                .name("rot-lighting-bake".into())
                .spawn(move || {
                    let outcome = trace(
                        authored.scene(),
                        revision,
                        &meshes,
                        &textures,
                        &terrains,
                        &digests,
                        &worker_cancel,
                        &worker_done,
                        &worker_total,
                    );
                    let _ = reply.send(outcome);
                    wake.request_repaint();
                })
                .map_err(|error| fail("bake_unavailable", error.to_string()))?;
            let pin = Pin {
                project,
                epoch: self.document_epoch,
                revision,
                catalog,
            };
            Ok((pin, cancel, done, total, receiver))
        })();
        match started {
            Ok((pin, cancel, done, total, receiver)) => {
                self.lighting_bake = Some(LightingBake {
                    pin,
                    phase: Phase::Tracing(Tracing {
                        cancel,
                        done,
                        total,
                        receiver,
                        refusal: None,
                        remote,
                    }),
                });
                self.error = None;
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

    pub(in crate::scene_editor) fn poll_lighting_bake(
        &mut self,
        ctx: &egui::Context,
        paused: bool,
    ) {
        self.poll_lighting_freshness(ctx);
        let Some(LightingBake { pin, phase }) = self.lighting_bake.take() else {
            return;
        };
        match phase {
            Phase::Tracing(mut tracing) => {
                self.poll_assets(ctx);
                self.reconcile_materials();
                if tracing.refusal.is_none() {
                    tracing.refusal = if tracing
                        .remote
                        .as_ref()
                        .is_some_and(|remote| remote.lease.is_expired())
                    {
                        Some(fail("cancelled", "The lighting bake deadline expired."))
                    } else if tracing.remote.is_some() && paused {
                        Some(fail("ai_paused", "The creator paused AI edits."))
                    } else {
                        self.lighting_pin_is_current(&pin, tracing.remote.is_some())
                            .err()
                    };
                    if tracing.refusal.is_some() {
                        tracing.cancel.store(true, Ordering::Release);
                    }
                }
                let result = match tracing.receiver.try_recv() {
                    Ok(outcome) => outcome.map_err(|message| fail("bake_failed", message)),
                    Err(TryRecvError::Empty) => {
                        self.lighting_bake = Some(LightingBake {
                            pin,
                            phase: Phase::Tracing(tracing),
                        });
                        ctx.request_repaint_after(Duration::from_millis(100));
                        return;
                    }
                    Err(TryRecvError::Disconnected) => {
                        Err(fail("bake_failed", "The lighting bake stopped."))
                    }
                };
                let result = tracing
                    .refusal
                    .take()
                    .map_or(result, Err)
                    .and_then(|traced| {
                        pin.project
                            .verify()
                            .map_err(|message| fail("stale_session", message))?;
                        Ok(traced)
                    });
                let mut traced = match result {
                    Ok(traced) => traced,
                    Err(failure) => {
                        if let Some(remote) = tracing.remote.take() {
                            remote
                                .lease
                                .respond(self.ai_response(&remote.token, Err(failure.clone())));
                        }
                        self.error = Some(failure.1);
                        return;
                    }
                };
                let remote = match tracing.remote.take() {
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
                let bytes = std::mem::take(&mut traced.hdr);
                let outcome = self
                    .asset_watcher
                    .as_ref()
                    .ok_or_else(|| "The project asset worker is unavailable.".to_owned())
                    .and_then(|worker| worker.publish_baked_lighting(bytes, pin.catalog.clone()));
                match outcome {
                    Ok(receiver) => {
                        self.lighting_bake = Some(LightingBake {
                            pin,
                            phase: Phase::Publishing {
                                traced,
                                receiver,
                                remote,
                            },
                        })
                    }
                    Err(message) => self.complete_lighting_bake(
                        &traced,
                        remote,
                        Err(fail("asset_error", message)),
                    ),
                }
                ctx.request_repaint();
            }
            Phase::Publishing {
                traced,
                receiver,
                remote,
            } => {
                let outcome = match receiver.try_recv() {
                    Ok(result) => result.map_err(|(code, message)| fail(code, message)),
                    Err(TryRecvError::Empty) => {
                        self.lighting_bake = Some(LightingBake {
                            pin,
                            phase: Phase::Publishing {
                                traced,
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
                let result = outcome.and_then(|published| {
                    let revision = self.assign_baked_lighting(&pin, &traced, &published)?;
                    if let Some(remote) = &remote {
                        self.note_ai_edit(pin.revision, Text::BakeLighting, remote.app.clone());
                    }
                    Ok(json!({
                        "texture": published.id,
                        "source": published.source,
                        "renderers": traced.renderers.len(),
                        "vertices": traced.vertices,
                        "texels_per_metre": traced.texels_per_metre,
                        "lightmap_texels": traced.texels,
                        "per_vertex_renderers": traced.per_vertex,
                        "seconds": (traced.seconds * 100.0).round() / 100.0,
                        "changed": revision != pin.revision,
                    }))
                });
                self.complete_lighting_bake(&traced, remote, result);
                ctx.request_repaint();
            }
        }
    }

    fn lighting_pin_is_current(&self, pin: &Pin, remote: bool) -> Result<(), Failure> {
        if self.document_epoch != pin.epoch || self.prefab_stage.is_some() {
            return Err(fail("stale_session", "The open scene changed. Bake again."));
        }
        if self.session.revision() != pin.revision {
            return Err(fail("stale_revision", Text::BakeLightingChanged.plain()));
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

    /// Store the published bake with the scene in one Undo step.
    fn assign_baked_lighting(
        &mut self,
        pin: &Pin,
        traced: &Traced,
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
                "The baked lighting changed before it was stored. Bake again.",
            ));
        }
        if self.session.revision() != pin.revision {
            return Err(fail("stale_revision", Text::BakeLightingChanged.plain()));
        }
        let lightmaps = traced
            .renderers
            .iter()
            .any(|renderer| renderer.lightmap.is_some());
        let baked = BakedLighting {
            texture: published.id.clone(),
            inputs: traced.inputs.clone(),
            renderers: traced.renderers.clone(),
            layout: if lightmaps {
                rot_render::lightmap_layout::LAYOUT_VERSION
            } else {
                0
            },
        };
        let next = self
            .session
            .set_baked_lighting(pin.revision, Some(baked))
            .map_err(|error| fail("invalid_bake", error.to_string()))?;
        if next != pin.revision {
            self.session
                .label_edit(pin.revision, Text::BakeLighting.plain());
            self.refresh();
        }
        // The bake read this scene: it is current until something changes.
        // Light Probe Volumes saw the old lighting; the next check says so.
        self.lighting_freshness.out_of_date = false;
        Ok(next)
    }

    fn complete_lighting_bake(
        &mut self,
        traced: &Traced,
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
                let message = Text::BakeLightingDone
                    .plain()
                    .replace("{renderers}", &traced.renderers.len().to_string())
                    .replace("{texels}", &grouped(traced.texels))
                    .replace("{per_vertex}", &traced.per_vertex.to_string());
                self.console
                    .push(Level::Info, Text::BakeLightingSource.plain(), message);
            }
            Err((_, message)) => self.error = Some(message),
        }
    }

    fn freshness_key(&self) -> Key {
        (
            self.document_epoch,
            self.session.revision(),
            self.assets.as_ref().map_or(0, |assets| assets.revision()),
            self.meshes.len(),
            self.textures.len(),
        )
    }

    /// Check the stored bake against the scene on a worker thread, once per
    /// scene and asset change. Warn once about entries the renderer drops.
    fn poll_lighting_freshness(&mut self, ctx: &egui::Context) {
        let baked = self.session.scene().baked_lighting.clone();
        let size_wanted = std::mem::take(&mut self.lighting_freshness.size_wanted);
        if baked.is_none() && !has_baked_volume(self.session.scene()) && !size_wanted {
            let freshness = &mut self.lighting_freshness;
            freshness.checked = None;
            freshness.out_of_date = false;
            freshness.volumes_out_of_date = false;
            freshness.pending = None;
            freshness.texels = None;
            return;
        }
        let key = self.freshness_key();
        if let Some((checked, receiver)) = &self.lighting_freshness.pending {
            let checked = *checked;
            match receiver.try_recv() {
                Ok(result) => {
                    self.lighting_freshness.pending = None;
                    if checked == key {
                        self.lighting_freshness.checked = Some(key);
                        self.lighting_freshness.out_of_date = baked
                            .as_ref()
                            .is_some_and(|baked| result.inputs != baked.inputs);
                        self.lighting_freshness.volumes_out_of_date = result.stale_volumes;
                        self.lighting_freshness.texels = Some(result.texels);
                        let texture = baked.as_ref().map_or("", |baked| baked.texture.as_str());
                        for component in result.mismatched {
                            let warned = (texture.to_owned(), component.clone());
                            if self.lighting_freshness.warned.insert(warned) {
                                self.console.push(
                                    Level::Warning,
                                    Text::BakeLightingSource.plain(),
                                    Text::BakeLightingSkipped
                                        .plain()
                                        .replace("{component}", &component),
                                );
                            }
                        }
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.lighting_freshness.pending = None,
            }
        }
        if self.lighting_freshness.checked == Some(key) {
            return;
        }
        let authored = self.session.detached_copy();
        let meshes: rot_app::MeshMap = self.meshes.clone();
        let textures: rot_app::TextureMap = self.textures.clone();
        let terrains = self.terrain_meshes();
        let digests = Arc::clone(&self.lighting_freshness.digests);
        let wake = ctx.clone();
        let (reply, receiver) = mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("rot-lighting-check".into())
            .spawn(move || {
                if let Some(checked) = check(
                    authored.scene(),
                    baked.as_ref(),
                    &meshes,
                    &textures,
                    &terrains,
                    &digests,
                ) {
                    let _ = reply.send(checked);
                    wake.request_repaint();
                }
            });
        if spawned.is_ok() {
            self.lighting_freshness.pending = Some((key, receiver));
        } else {
            // Try again on the next change rather than every frame.
            self.lighting_freshness.checked = Some(key);
        }
    }

    /// Texels per Metre and the size of the next bake, under Tools → Bake
    /// Lighting. A changed value is one Undo step when the drag or edit ends.
    pub(super) fn lighting_bake_settings(&mut self, ui: &mut egui::Ui, blocked: bool) {
        use rot_scene::baked_lighting::{MAX_LIGHTMAP_TEXELS, TEXELS_PER_METRE_RANGE};
        self.lighting_freshness.size_wanted = true;
        let current = self.session.scene().texels_per_metre();
        let memory = egui::Id::unique("lighting-bake-texels-per-metre-draft");
        let mut value = ui
            .data(|data| data.get_temp::<u32>(memory))
            .unwrap_or(current);
        let editable = !blocked && self.lighting_bake.is_none() && !self.runtime.in_play_mode();
        let response = ui
            .add_enabled_ui(editable, |ui| {
                ui.horizontal(|ui| {
                    let label = ui.label(Text::BakeLightingTexelsPerMetre.plain());
                    ui.add(
                        egui::DragValue::new(&mut value)
                            .range(TEXELS_PER_METRE_RANGE)
                            .speed(0.1),
                    )
                    .labelled_by(label.id)
                    .on_hover_text(Text::BakeLightingTexelsPerMetreTip.plain())
                })
                .inner
            })
            .inner;
        if response.changed() {
            ui.data_mut(|data| data.insert_temp(memory, value));
        }
        if response.drag_stopped() || response.lost_focus() {
            ui.data_mut(|data| data.remove::<u32>(memory));
            if value != current {
                self.set_texels_per_metre(value);
            }
        }
        let checked = self.lighting_freshness.checked == Some(self.freshness_key());
        let size = match self.lighting_freshness.texels.filter(|_| checked) {
            Some(texels) => Text::BakeLightingSize
                .plain()
                .replace("{texels}", &grouped(texels)),
            None => Text::BakeLightingSizePending.plain().to_owned(),
        };
        let tip = Text::BakeLightingSizeTip
            .plain()
            .replace("{limit}", &grouped(MAX_LIGHTMAP_TEXELS));
        let over = self
            .lighting_freshness
            .texels
            .is_some_and(|texels| checked && texels > MAX_LIGHTMAP_TEXELS);
        if over {
            crate::ui_kit::status_warning(ui, &size).on_hover_text(tip);
        } else {
            ui.weak(size).on_hover_text(tip);
        }
    }

    /// Set the scene's Texels per Metre as one Undo step.
    pub(super) fn set_texels_per_metre(&mut self, value: u32) {
        let stored =
            (value != rot_scene::baked_lighting::DEFAULT_TEXELS_PER_METRE).then_some(value);
        let revision = self.session.revision();
        match self.session.set_lightmap_texels_per_metre(revision, stored) {
            Ok(next) if next != revision => {
                self.session
                    .label_edit(revision, Text::BakeLightingTexelsPerMetre.plain());
                self.refresh();
            }
            Ok(_) => {}
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    /// The running bake with Cancel, or "Out of date", over the Scene view.
    pub(super) fn lighting_overlay(&mut self, ui: &mut egui::Ui, rect: egui::Rect, blocked: bool) {
        self.poll_lighting_freshness(ui.ctx());
        let progress = self.lighting_bake_progress();
        let lighting_stale = self.baked_lighting_out_of_date();
        let probes_stale = self.light_probes_out_of_date();
        if progress.is_none() && !lighting_stale && !probes_stale {
            return;
        }
        use crate::ui_kit::tokens::{RADIUS_CONTROL, SPACE_S, SPACE_XS};
        let layer = egui::LayerId::new(ui.layer_id().order, ui.scope_id().with("lighting-overlay"));
        ui.ctx().set_sublayer(ui.layer_id(), layer);
        let mut overlay = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("lighting-overlay")
                .layer_id(layer)
                .max_rect(rect.shrink(SPACE_S))
                .layout(egui::Layout::bottom_up(egui::Align::Min)),
        );
        let mut cancel = false;
        egui::Frame::new()
            .fill(overlay.visuals().extreme_bg_color)
            .corner_radius(RADIUS_CONTROL)
            .inner_margin(SPACE_XS)
            .show(&mut overlay, |ui| {
                ui.horizontal(|ui| match progress {
                    Some(progress) => {
                        ui.add(egui::Spinner::new());
                        let text = match progress {
                            Progress::Tracing { done, total } => {
                                let percent = (done * 100).checked_div(total).unwrap_or(0);
                                Text::BakeLightingTracing
                                    .plain()
                                    .replace("{percent}", &percent.min(100).to_string())
                            }
                            Progress::Cancelling => Text::BakeLightingCancelling.plain().into(),
                            Progress::Publishing => Text::BakeLightingPublishing.plain().into(),
                        };
                        ui.label(text);
                        if matches!(progress, Progress::Tracing { .. }) {
                            cancel = ui
                                .add_enabled_ui(!blocked, |ui| {
                                    crate::ui_kit::button(ui, Text::BakeLightingCancel.plain())
                                })
                                .inner
                                .clicked();
                        }
                    }
                    None => {
                        if lighting_stale {
                            crate::ui_kit::status_warning(ui, Text::BakeLightingOutOfDate.plain())
                                .on_hover_text(Text::BakeLightingOutOfDateTip.plain());
                        }
                        if probes_stale {
                            crate::ui_kit::status_warning(
                                ui,
                                Text::LightProbeVolumeOutOfDate.plain(),
                            )
                            .on_hover_text(Text::LightProbeVolumeOutOfDateTip.plain());
                        }
                    }
                });
            });
        if cancel {
            self.cancel_lighting_bake();
        }
        if progress.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::workspace::Action;
    use rot_scene::component_scene::ComponentSession;

    fn renderer(id: &str, x: f32, is_static: bool) -> Value {
        json!({"id":id,"name":id,"enabled":true,"parent":null,
            "transform":{"translation":[x,0,0],"rotation":[0,0,0],"scale":[1,1,1]},
            "components":[{"id":format!("{id}-mesh"),"enabled":true,"type":"mesh_renderer",
                "geometry":{"type":"cube"},"tint":[1,1,1,1],"material":"stone",
                "static":is_static}]})
    }

    fn workspace(prefix: &str) -> (tempfile::TempDir, ComponentWorkspace, egui::Context) {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&scratch).unwrap();
        let project = tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(std::fs::canonicalize(scratch).unwrap())
            .unwrap();
        let bytes = serde_json::to_vec(&json!({"format":"rot-scene","format_version":23,"scene":{
            "id":"lighting-bake",
            "objects":[renderer("floor",0.,true),renderer("wall",2.,true),renderer("crate",-2.,false)],
            "materials":{"stone":{"tint":[0.6,0.5,0.4],
                "response":{"type":"dielectric","roughness":0.8},"metallic":0,
                "filter":"linear","address":"repeat"}},
            "sky":{"zenith":[0.11,0.28,0.63],"horizon":[0.45,0.69,0.9],
                "ground":[0.08,0.12,0.18],"intensity":0.95,"show_backdrop":true}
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

    fn poll(editor: &mut ComponentWorkspace, ctx: &egui::Context) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while editor.lighting_bake.is_some() {
            assert!(
                Instant::now() < deadline,
                "the lighting bake did not finish"
            );
            editor.poll_lighting_bake(ctx, false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Wait for the freshness check of the current scene.
    fn fresh(editor: &mut ComponentWorkspace, ctx: &egui::Context) -> bool {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            editor.poll_lighting_freshness(ctx);
            if editor.lighting_freshness.checked == Some(editor.freshness_key()) {
                return !editor.baked_lighting_out_of_date();
            }
            assert!(
                Instant::now() < deadline,
                "the freshness check did not finish"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn hdr_files(project: &tempfile::TempDir) -> Vec<std::path::PathBuf> {
        std::fs::read_dir(project.path().join("Assets/BakedLighting"))
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| path.extension().is_some_and(|ext| ext == "hdr"))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn lighting_bake_is_one_undo_step_that_keeps_its_file_and_tracks_changes() {
        let (project, mut editor, ctx) = workspace("lighting-");
        let (lease, mut response, _authority) =
            crate::bridge::owned_test_lease(Instant::now() + Duration::from_secs(30));
        let token = "test";
        let args = json!({"expected_session_token":token,"expected_revision":"0"});
        editor
            .lighting_bake_arguments(token, &args)
            .expect("current guards");
        editor
            .start_lighting_bake(
                &ctx,
                Some(Remote {
                    token: token.into(),
                    app: None,
                    lease,
                }),
            )
            .unwrap();
        poll(&mut editor, &ctx);
        let response = response().expect("completion receipt");
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["result"]["renderers"], 2);
        assert_eq!(response["result"]["vertices"], 48);
        assert_eq!(response["result"]["texels_per_metre"], 8);
        assert_eq!(response["result"]["per_vertex_renderers"], 0);
        assert!(response["result"]["lightmap_texels"].as_u64().unwrap() > 0);
        let baked = editor.session.scene().baked_lighting.clone().unwrap();
        assert_eq!(baked.texture, response["result"]["texture"]);
        let components: Vec<_> = baked
            .renderers
            .iter()
            .map(|r| r.component.as_str())
            .collect();
        assert_eq!(components, ["floor-mesh", "wall-mesh"]);
        assert_eq!(baked.layout, rot_render::lightmap_layout::LAYOUT_VERSION);
        assert!(baked.renderers.iter().all(|r| r.lightmap.is_some()));
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::BakeLighting.plain())
        );
        let files = hdr_files(&project);
        assert_eq!(files.len(), 1);
        let bytes = std::fs::read(&files[0]).unwrap();
        assert!(fresh(&mut editor, &ctx), "a new bake is current");

        // Undo removes the bake from the scene and keeps the file.
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().baked_lighting, None);
        assert_eq!(std::fs::read(&files[0]).unwrap(), bytes);
        editor.command(Action::Redo);
        assert_eq!(editor.session.scene().baked_lighting.as_ref(), Some(&baked));

        // The same scene bakes the same file and changes nothing.
        let revision = editor.session.revision();
        editor.bake_lighting(&ctx);
        poll(&mut editor, &ctx);
        assert_eq!(editor.error, None);
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(hdr_files(&project), files);

        // Moving the static wall leaves the bake drawn and out of date;
        // moving the crate does not.
        let mut crate_object = editor.session.scene().objects[2].clone();
        crate_object.transform.translation[0] = -3.0;
        let revision = editor.session.revision();
        editor.session.put_object(revision, crate_object).unwrap();
        editor.refresh();
        assert!(fresh(&mut editor, &ctx), "a moving object does not count");
        let mut wall = editor.session.scene().objects[1].clone();
        wall.transform.translation[0] = 3.0;
        let revision = editor.session.revision();
        editor.session.put_object(revision, wall).unwrap();
        editor.refresh();
        assert!(
            !fresh(&mut editor, &ctx),
            "a moved static wall is out of date"
        );
        assert_eq!(editor.session.scene().baked_lighting.as_ref(), Some(&baked));

        // An entry whose vertex count no longer matches is reported once.
        let before = editor.console.count(Level::Warning);
        let mut changed = baked.clone();
        changed.renderers[1].vertices = 8;
        let revision = editor.session.revision();
        editor
            .session
            .set_baked_lighting(revision, Some(changed))
            .unwrap();
        editor.refresh();
        fresh(&mut editor, &ctx);
        let warnings = editor.console.count(Level::Warning);
        assert_eq!(warnings, before + 1);
        let mut wall = editor.session.scene().objects[1].clone();
        wall.transform.translation[0] = 2.5;
        let revision = editor.session.revision();
        editor.session.put_object(revision, wall).unwrap();
        editor.refresh();
        fresh(&mut editor, &ctx);
        assert_eq!(editor.console.count(Level::Warning), warnings);
    }

    #[test]
    fn lighting_bake_refuses_a_changed_scene_and_cancel_leaves_it_unchanged() {
        let (project, mut editor, ctx) = workspace("lighting-refusal-");
        // A change during the bake refuses it.
        editor.bake_lighting(&ctx);
        assert!(editor.lighting_bake.is_some());
        let mut crate_object = editor.session.scene().objects[2].clone();
        crate_object.transform.translation[0] = -3.0;
        editor.session.put_object(0, crate_object).unwrap();
        editor.refresh();
        poll(&mut editor, &ctx);
        assert_eq!(
            editor.error.as_deref(),
            Some(Text::BakeLightingChanged.plain())
        );
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(editor.session.scene().baked_lighting, None);

        // Cancel stores nothing.
        editor.error = None;
        editor.bake_lighting(&ctx);
        assert!(matches!(
            editor.lighting_bake_progress(),
            Some(Progress::Tracing { .. })
        ));
        editor.cancel_lighting_bake();
        assert_eq!(editor.lighting_bake_progress(), Some(Progress::Cancelling));
        poll(&mut editor, &ctx);
        assert_eq!(
            editor.error.as_deref(),
            Some(Text::BakeLightingCancelled.plain())
        );
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(editor.session.scene().baked_lighting, None);
        assert!(hdr_files(&project).is_empty());

        // Stale guards and a scene with nothing static are refused.
        assert_eq!(
            editor
                .lighting_bake_arguments(
                    "test",
                    &json!({"expected_session_token":"test","expected_revision":"0"})
                )
                .unwrap_err()
                .0,
            "stale_revision"
        );
        assert_eq!(
            editor
                .lighting_bake_arguments("test", &json!({"expected_session_token":"test"}))
                .unwrap_err()
                .0,
            "invalid_arguments"
        );
        let objects: Vec<_> = editor
            .session
            .scene()
            .objects
            .iter()
            .map(|object| object.id.clone())
            .collect();
        for id in objects.iter().take(2) {
            let mut object = editor
                .session
                .scene()
                .objects
                .iter()
                .find(|object| &object.id == id)
                .unwrap()
                .clone();
            if let Component::MeshRenderer { is_static, .. } = &mut object.components[0].kind {
                *is_static = false;
            }
            let revision = editor.session.revision();
            editor.session.put_object(revision, object).unwrap();
        }
        editor.refresh();
        assert_eq!(
            editor.start_lighting_bake(&ctx, None).unwrap_err().0,
            "nothing_static"
        );
    }

    /// Wait for the check of the current scene, with Tools → Bake Lighting
    /// open; the size it found.
    fn size(editor: &mut ComponentWorkspace, ctx: &egui::Context) -> u64 {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            editor.lighting_freshness.size_wanted = true;
            editor.poll_lighting_freshness(ctx);
            if editor.lighting_freshness.checked == Some(editor.freshness_key()) {
                return editor.lighting_freshness.texels.expect("a size");
            }
            assert!(Instant::now() < deadline, "the size check did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn texels_per_metre_sizes_the_bake_marks_it_out_of_date_and_refuses_too_many() {
        let (_project, mut editor, ctx) = workspace("lighting-texels-");
        // The size shows before any bake.
        let at_eight = size(&mut editor, &ctx);
        assert!(at_eight > 0);
        editor.set_texels_per_metre(16);
        assert_eq!(editor.session.scene().lightmap_texels_per_metre, Some(16));
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::BakeLightingTexelsPerMetre.plain())
        );
        let at_sixteen = size(&mut editor, &ctx);
        // Each 1 metre face goes from 8 to 16 texels a side, plus its border.
        assert!(at_sixteen > at_eight * 2, "{at_sixteen} {at_eight}");

        // A bake at 16 is current; changing the setting puts it out of date.
        editor.bake_lighting(&ctx);
        poll(&mut editor, &ctx);
        assert_eq!(editor.error, None);
        assert!(fresh(&mut editor, &ctx));
        editor.set_texels_per_metre(4);
        assert!(!fresh(&mut editor, &ctx), "a new setting is out of date");
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().texels_per_metre(), 16);
        assert!(
            fresh(&mut editor, &ctx),
            "Undo restores the setting the bake read"
        );
        // The default stores nothing.
        editor.set_texels_per_metre(8);
        assert_eq!(editor.session.scene().lightmap_texels_per_metre, None);

        // Two 15 metre slabs at the most texels refuse with the figure.
        let revision = editor.session.revision();
        let mut wall = editor.session.scene().objects[1].clone();
        wall.transform.scale = [15.0, 1.0, 15.0];
        editor.session.put_object(revision, wall).unwrap();
        let revision = editor.session.revision();
        let mut floor = editor.session.scene().objects[0].clone();
        floor.transform.scale = [15.0, 1.0, 15.0];
        editor.session.put_object(revision, floor).unwrap();
        editor.refresh();
        editor.set_texels_per_metre(64);
        let texels = size(&mut editor, &ctx);
        assert!(
            texels > rot_scene::baked_lighting::MAX_LIGHTMAP_TEXELS,
            "{texels}"
        );
        let revision = editor.session.revision();
        editor.bake_lighting(&ctx);
        poll(&mut editor, &ctx);
        assert_eq!(editor.error, Some(too_large(texels)));
        assert!(editor.error.as_deref().unwrap().contains(&grouped(texels)));
        assert_eq!(editor.session.revision(), revision, "nothing is stored");
        assert_eq!(grouped(4_194_304), "4,194,304");
        assert_eq!(grouped(512), "512");
    }
}
