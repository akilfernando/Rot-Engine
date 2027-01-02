//! One isolated play-check job shared by the ordinary editor and native bridge.
use super::{
    component_workspace::{component_declared_properties, ComponentWorkspace},
    project_startup::ProjectDirectory,
    toolbar_icons::Icon,
};
use crate::strings::Text;
use crate::ui_kit::{self as kit, tokens::*};
use eframe::egui;
use rot_app::creation::RuntimeScene;
use rot_behavior::play_check::{
    self as check, CheckIdentity, Comparison, Expectation, PlayCheck, Report, Selection,
};
use rot_scene::{
    component_scene::{Component, SavedComponentPin},
    input::{ActionFrame, ActionValue, ButtonState},
    StateValue,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
    thread,
};

mod objects;
mod recording;
mod refresh;
mod scene_load;
pub(crate) mod suite;
mod trial;
pub(super) use refresh::RefreshStatus;

const RETAINED: usize = 8;
const FRAME_PAGE_SIZE: usize = 32;
type CommandResult = Result<Value, (String, String)>;
fn fail(code: &str, message: impl ToString) -> (String, String) {
    (
        code.into(),
        message.to_string().chars().take(1024).collect(),
    )
}
fn decimal(value: &Value) -> Option<u64> {
    let text = value.as_str()?;
    if text.is_empty()
        || text.len() > 20
        || (text != "0" && text.starts_with('0'))
        || !text.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    text.parse().ok()
}

#[derive(Default)]
pub(super) struct Host {
    pub(super) open: bool,
    page: Page,
    latest_run: Option<Result<u64, String>>,
    /// The scene the latest run was started for.
    latest_scene: Option<PathBuf>,
    edit_message: String,
    next: u64,
    active: Option<Job>,
    refresh: Option<refresh::Review>,
    receipts: VecDeque<Value>,
    draft: Option<PlayCheck>,
    destination_file: String,
    frame_page: usize,
    baseline: Option<Vec<u8>>,
    draft_path: Option<PathBuf>,
    message: String,
    repaint: Option<egui::Context>,
    pub(super) suite: suite::SuiteRun,
    /// The Results page shows the last Run All rather than the last single run.
    showing_suite: bool,
    /// Window → Run All Play Checks: start when the dialog next draws.
    pub(super) run_all_requested: bool,
    /// The open project's folder for Run All, or why it cannot run now.
    run_all_project: Option<Result<PathBuf, String>>,
    /// The open scene has unsaved changes, which a run does not test.
    scene_dirty: bool,
    /// A place in a result that was clicked, for the workspace to open.
    open_source: Option<crate::console::Location>,
    recording: recording::Recording,
    /// What an assertion can look at in the scene as last saved.
    saved_objects: objects::SavedObjects,
    /// An assertion's object that was clicked, for the workspace to select.
    reveal: Option<component_declared_properties::Reveal>,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Results,
    Edit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DialogAction {
    New,
    Reopen,
    Capture,
    Run,
    RunCurrentScene,
    RunAll,
    Save,
    Cancel,
    ArmRecording,
    UseRecording,
    DiscardRecording,
}

struct Job {
    id: u64,
    kind: &'static str,
    state: &'static str,
    dismissed: bool,
    /// The run tries the saved check on the current scene.
    trial: bool,
    path: PathBuf,
    cancel: Arc<AtomicBool>,
    receiver: Receiver<Result<Completion, String>>,
}
enum Completion {
    Captured(CheckIdentity),
    CapturedSceneLoad(CheckIdentity, check::ExpectedSceneLoad),
    Loaded(PlayCheck, Vec<u8>),
    Saved(PlayCheck, Vec<u8>),
    RefreshPrepared(refresh::Proposal),
    RecordingVerified(recording::Verified),
    Ran(Report),
    /// The saved check is out of date because of the scene alone, so it can
    /// be tried on the current scene.
    SceneChanged(String),
    Refused {
        status: &'static str,
        diagnostic: String,
    },
}
enum Work {
    Capture,
    CaptureSceneLoad {
        file: String,
        previous_scene_id: Option<String>,
    },
    Load,
    PrepareRefresh,
    Save(Box<PlayCheck>, Option<Vec<u8>>),
    VerifyRecording(recording::Verify),
    Run,
    /// Run the saved input and assertions on the current scene, once, without
    /// touching the saved check.
    RunCurrentScene,
}

impl Work {
    fn is_run(&self) -> bool {
        matches!(self, Self::Run | Self::RunCurrentScene)
    }
}
use super::script_prefab_assets::ScriptPrefabs;

struct Snapshot {
    saved: SavedComponentPin,
    path: PathBuf,
    assets: Option<Arc<rot_assets::PlayAssetSnapshot>>,
    project: Result<ProjectDirectory, String>,
}

impl Snapshot {
    fn store(&self) -> Option<&rot_assets::AssetStore> {
        self.assets.as_deref().map(AsRef::as_ref)
    }
}

#[derive(Default)]
pub(super) struct CheckResources {
    pub(super) assets: Option<rot_assets::ExportSnapshot>,
    pub(super) prefabs: ScriptPrefabs,
    pub(super) meshes: rot_behavior::CollisionMeshes,
    sound_durations: rot_behavior::SoundDurations,
    sound_beats: rot_behavior::SoundBeats,
    /// The project's Game Variables, part of the identity; a run starts at
    /// their defaults.
    game_variables: Arc<[rot_scene::game_variables::GameVariable]>,
    /// The project's Shader Values, part of the identity when it has any.
    shader_values: Arc<[rot_scene::shader_values::ShaderValue]>,
    /// The project's Input Actions, part of the identity; every scene the
    /// check runs gets them.
    actions: Arc<rot_scene::input::ActionMap>,
    /// What scripts can load by address, part of the identity when the
    /// project has any.
    pub(super) addressed: Option<super::PlayAddressed>,
}

type ScriptSources = BTreeMap<String, rot_scene::component_scene::ScriptFile>;

impl CheckResources {
    pub(super) fn with_game_variables(
        mut self,
        variables: &[rot_scene::game_variables::GameVariable],
    ) -> Self {
        self.game_variables = variables.into();
        self
    }

    pub(super) fn with_shader_values(
        mut self,
        values: &[rot_scene::shader_values::ShaderValue],
    ) -> Self {
        self.shader_values = values.into();
        self
    }

    pub(super) fn with_actions(mut self, actions: &rot_scene::input::ActionMap) -> Self {
        self.actions = Arc::new(actions.clone());
        self
    }

    pub(super) fn actions(&self) -> &rot_scene::input::ActionMap {
        &self.actions
    }

    pub(super) fn identity(
        &self,
        saved: &SavedComponentPin,
        physics: &rot_scene::physics_settings::PhysicsSettings,
    ) -> Result<(CheckIdentity, ScriptSources), String> {
        self.prefabs.verify()?;
        let mut scripts = BTreeMap::new();
        let hash = match self.assets.as_ref() {
            Some(assets) => assets
                .resource_identity_with_scripts(|id, text| {
                    let path = assets.script_path(id).expect("verified script path");
                    scripts.insert(id.to_owned(), super::script_assets::source(id, path, text));
                })
                .map_err(|error| error.to_string())?,
            None => rot_assets::empty_resource_identity(),
        };
        let hash = if self.prefabs.is_empty() {
            hash
        } else {
            use sha2::{Digest, Sha256};
            let identities: Vec<_> = self.prefabs.identities().collect();
            let input =
                serde_json::to_vec(&(hash, identities)).map_err(|error| error.to_string())?;
            format!("{:x}", Sha256::digest(input))
        };
        let hash = match &self.addressed {
            Some(addressed) => {
                use sha2::{Digest, Sha256};
                format!(
                    "{:x}",
                    Sha256::digest(format!("{hash}{}", addressed.identity))
                )
            }
            None => hash,
        };
        let identity = CheckIdentity::for_saved_scene(
            saved.sha256(),
            &self.actions,
            check::component_resource_identity(
                hash,
                physics,
                &self.game_variables,
                &self.shader_values,
            )?,
            rot_behavior::DEFAULT_FIXED_TICK.as_nanos() as u64,
        )?;
        Ok((identity, scripts))
    }

    fn clips(&self, runtime: &RuntimeScene) -> Result<rot_behavior::Clips, String> {
        if runtime
            .active_animation_clip_ids()
            .map_err(|error| error.to_string())?
            .is_empty()
        {
            return Ok(Default::default());
        }
        self.assets
            .as_ref()
            .map(|assets| rot_behavior::decode_clips(assets.clips()))
            .unwrap_or_else(|| Ok(Default::default()))
    }

    pub(super) fn for_run(
        &self,
        physics: &Arc<rot_scene::physics_settings::PhysicsSettings>,
    ) -> check::ComponentResources {
        let addressed = self.addressed.as_ref();
        let mut sound_durations = self.sound_durations.clone();
        let mut sound_beats = self.sound_beats.clone();
        if let Some(sounds) = addressed.map(|all| &all.sounds) {
            sound_durations.extend(rot_app::audio::sound_durations(sounds));
            sound_beats.extend(rot_app::audio::sound_beats(sounds));
        }
        check::ComponentResources {
            addressed: addressed.map(|all| Arc::clone(&all.assets)),
            meshes: Arc::clone(&self.meshes),
            sound_durations,
            sound_beats,
            physics: Arc::clone(physics),
            game_variables: Arc::clone(&self.game_variables),
            shader_values: Arc::clone(&self.shader_values),
        }
    }
}

pub(super) fn component_check_assets(
    scene: &rot_scene::component_scene::ComponentScene,
    store: Option<&rot_assets::AssetStore>,
) -> Result<CheckResources, String> {
    collect_check_assets(scene, store, ScriptPrefabs::capture(scene, store)?)
}

fn scene_load_assets(
    scene: &rot_scene::component_scene::ComponentScene,
    store: Option<&rot_assets::AssetStore>,
) -> Result<CheckResources, String> {
    let prefabs = ScriptPrefabs::capture_for_scene_load(scene, store)?;
    collect_check_assets(scene, store, prefabs)
}

fn collect_check_assets(
    scene: &rot_scene::component_scene::ComponentScene,
    store: Option<&rot_assets::AssetStore>,
    prefabs: ScriptPrefabs,
) -> Result<CheckResources, String> {
    let scene = prefabs.authored(scene)?;
    let scene = &scene;
    let mut dependencies = rot_app::creation::DrawDependencies::from_components(scene)?;
    dependencies.include_available_lods(store);
    let mut ids = dependencies.meshes.clone();
    ids.extend(dependencies.texture_roles.keys().cloned());
    let mut scripts = scene.script_asset_ids();
    scripts.extend(prefabs.scripts());
    ids.extend(
        store
            .into_iter()
            .flat_map(super::script_assets::module_ids)
            .map(str::to_owned),
    );
    let mut clips = BTreeSet::new();
    let mut sounds = BTreeSet::new();
    for component in scene
        .objects
        .iter()
        .filter(|object| object.enabled)
        .flat_map(|object| {
            object
                .components
                .iter()
                .filter(|component| component.enabled)
        })
    {
        match &component.kind {
            Component::Animator {
                binding,
                state_machine,
                ..
            } => {
                clips.insert(binding.clip.as_str());
                if let Some(sm) = state_machine {
                    clips.extend(sm.clip_ids());
                }
            }
            Component::Script { binding, .. } if binding.enabled => {
                sounds.extend(binding.properties.values().filter_map(|value| match value {
                    rot_scene::PropertyValue::SoundRef(cue) => cue.asset_id.as_deref(),
                    _ => None,
                }));
            }
            _ => {}
        }
    }
    clips.extend(
        scene
            .runtime_prefabs
            .values()
            .flat_map(|prefab| prefab.scene().all_animation_clip_ids()),
    );
    sounds.extend(
        scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .flat_map(|component| match &component.kind {
                Component::AudioSource(source) => Some(source.clip_ids()),
                _ => None,
            })
            .flatten(),
    );
    let prefab_sounds: BTreeSet<_> = scene
        .runtime_prefabs
        .values()
        .flat_map(|prefab| prefab.scene().sound_asset_references().assets)
        .collect();
    sounds.extend(prefab_sounds.iter().map(String::as_str));
    let addressed = store
        .map(super::PlayAddressed::capture)
        .transpose()?
        .flatten();
    if ids.is_empty() && scripts.is_empty() && clips.is_empty() && sounds.is_empty() {
        return Ok(CheckResources {
            addressed,
            prefabs,
            ..Default::default()
        });
    }
    ids.extend(
        scripts
            .iter()
            .chain(&clips)
            .chain(&sounds)
            .map(|id| (*id).to_owned()),
    );
    let store = store.ok_or("Project assets unavailable; reopen or repair content first.")?;
    let snapshot = store
        .export_snapshot(&ids)
        .map_err(|error| error.to_string())?;
    for (asset, role) in dependencies.texture_roles {
        if snapshot.texture_role(&asset) != Some(role) {
            return Err(format!("Texture {asset} needs the {role:?} import role."));
        }
    }
    let sound_durations = sounds
        .iter()
        .map(|id| {
            let clip = store
                .sound(id)
                .ok_or_else(|| format!("WAV {id} has no accepted audio."))?;
            Ok(((*id).to_owned(), clip.duration_seconds()))
        })
        .collect::<Result<_, String>>()?;
    let sound_beats = sounds
        .iter()
        .filter_map(|id| Some(((*id).to_owned(), snapshot.sound_beat(id)?)))
        .collect();
    for (assets, kind) in [
        (scripts, rot_assets::AssetKind::Script),
        (sounds, rot_assets::AssetKind::Sound),
        (
            dependencies.meshes.iter().map(String::as_str).collect(),
            rot_assets::AssetKind::Mesh,
        ),
    ] {
        for id in assets {
            if snapshot.kind(id) != Some(kind) {
                return Err(format!("Asset {id} needs the {kind:?} import type."));
            }
        }
    }
    if let Some(id) = clips
        .into_iter()
        .find(|id| !snapshot.clips().contains_key(*id))
    {
        return Err(format!("Animation clip {id} has no accepted content."));
    }
    let mut meshes = store.mesh_snapshots();
    meshes.retain(|id, _| dependencies.meshes.contains(id));
    Ok(CheckResources {
        assets: Some(snapshot),
        prefabs,
        meshes: Arc::new(meshes),
        sound_durations,
        sound_beats,
        game_variables: Arc::default(),
        shader_values: Arc::default(),
        actions: Arc::default(),
        addressed,
    })
}
impl Drop for Host {
    fn drop(&mut self) {
        if let Some(job) = &self.active {
            job.cancel.store(true, Ordering::Release);
        }
    }
}
impl Host {
    fn start(
        &mut self,
        snapshot: Snapshot,
        work: Work,
        ctx: Option<egui::Context>,
    ) -> Result<u64, String> {
        self.start_job(snapshot, work, ctx, None)
    }

    fn start_job(
        &mut self,
        snapshot: Snapshot,
        work: Work,
        ctx: Option<egui::Context>,
        approved_refresh: Option<u64>,
    ) -> Result<u64, String> {
        if self.active.is_some() || self.refresh.is_some() {
            return Err(
                "A play-check operation is already active; inspect it or cancel before retrying."
                    .into(),
            );
        }
        let id = match approved_refresh {
            Some(id) => id,
            None => self
                .next
                .checked_add(1)
                .ok_or("Play-check operation IDs exhausted")?,
        };
        let kind = match &work {
            Work::Capture | Work::CaptureSceneLoad { .. } => "capture",
            Work::VerifyRecording(_) => "verify recording",
            Work::Load => "load",
            Work::PrepareRefresh => "refresh",
            Work::Save(..) if approved_refresh.is_some() => "refresh",
            Work::Save(..) => "save",
            Work::Run | Work::RunCurrentScene => "run",
        };
        let trial = matches!(work, Work::RunCurrentScene);
        let state = if matches!(work, Work::PrepareRefresh) {
            "preparing"
        } else {
            "running"
        };
        let path = snapshot.path.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancellation = cancel.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("rot-play-check".into())
            .spawn(move || {
                let result =
                    execute_guarded(snapshot, work, cancellation, approved_refresh.is_some());
                let _ = sender.send(result);
                if let Some(ctx) = ctx {
                    ctx.request_repaint();
                }
            })
            .map_err(|e| e.to_string())?;
        self.next = self.next.max(id);
        if kind == "run" {
            self.latest_scene = Some(path.clone());
        }
        self.active = Some(Job {
            id,
            kind,
            state,
            dismissed: false,
            trial,
            path,
            cancel,
            receiver,
        });
        self.message = format!("Play check {kind} in progress…");
        if kind == "run" {
            self.latest_run = Some(Ok(id));
            self.showing_suite = false;
        } else {
            self.edit_message.clone_from(&self.message);
        }
        Ok(id)
    }
    pub(super) fn poll(&mut self) {
        self.suite.poll();
        let Some(job) = &self.active else { return };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("Play-check worker stopped without a result; inspect before retrying.".into())
            }
        };
        let job = self.active.take().expect("active completion");
        if job.dismissed {
            return;
        }
        let mut receipt =
            json!({"operation_id":job.id.to_string(),"operation":job.kind,"state":"complete"});
        if job.trial {
            trial::label(&mut receipt, &job.path);
        }
        match result {
            Ok(Completion::SceneChanged(diagnostic)) => {
                self.message = diagnostic.chars().take(1024).collect();
                receipt["report"] = json!({"status":"stale","diagnostic":self.message});
                trial::offer(&mut receipt, &job.path);
            }
            Ok(Completion::Refused { status, diagnostic }) => {
                self.message = diagnostic.chars().take(1024).collect();
                if job.kind == "refresh" {
                    receipt["state"] = json!(if status == "cancelled" {
                        "dismissed"
                    } else {
                        "failed"
                    });
                    receipt["diagnostic"] = json!(self.message);
                }
                receipt["report"] = json!({"status":status,"diagnostic":self.message});
            }
            Ok(Completion::Ran(report)) => {
                receipt["report"] = json!(report);
                let status = status_label(&receipt["report"]["status"]);
                let scene = if job.trial {
                    " on the current scene"
                } else {
                    ""
                };
                self.message = format!(
                    "Play check {}{scene} · {status} · completed tick {}",
                    report.name, report.completed_tick
                );
            }
            Ok(Completion::Captured(identity)) => {
                if self.draft_path.as_ref() == Some(&job.path) {
                    if let Some(draft) = &mut self.draft {
                        draft.identity = identity;
                        draft.scene_load = None;
                    }
                }
                self.message = Text::PlayChecksCapturedTheSavedScene.plain().into();
            }
            Ok(Completion::CapturedSceneLoad(identity, expected)) => {
                if self.draft_path.as_ref() == Some(&job.path) {
                    if let Some(draft) = &mut self.draft {
                        draft.identity = identity;
                        draft.scene_load = Some(expected);
                    }
                }
                self.message = Text::PlayChecksCapturedSceneLoad.plain().into();
            }
            Ok(Completion::Loaded(case, bytes)) | Ok(Completion::Saved(case, bytes)) => {
                receipt["case_name"] = json!(case.name);
                if job.kind == "refresh" {
                    receipt["identity"] = json!(case.identity);
                }
                if self.draft_path.as_ref() == Some(&job.path) {
                    self.recording.replace_draft();
                    self.destination_file = case
                        .scene_load
                        .as_ref()
                        .map_or_else(String::new, |load| load.file.clone());
                    self.draft = Some(case);
                    if job.kind == "load" {
                        self.frame_page = 0;
                    }
                    self.baseline = Some(bytes);
                }
                self.message = format!("Play check {} complete.", job.kind);
            }
            Ok(Completion::RefreshPrepared(proposal)) => {
                if job.cancel.load(Ordering::Acquire) {
                    self.record_refresh_end(
                        job.id,
                        "dismissed",
                        "Play Check refresh cancelled before review.",
                    );
                    return;
                }
                if proposal.changed.is_empty() {
                    receipt["case_name"] = json!(proposal.case.name);
                    receipt["identity"] = json!(proposal.case.identity);
                    receipt["changed"] = json!([]);
                    self.message = "The saved Play Check is already current.".into();
                } else {
                    self.refresh = Some(refresh::Review {
                        id: job.id,
                        path: job.path,
                        proposal,
                    });
                    self.message = "Play Check refresh awaiting review in AI Connection.".into();
                    self.edit_message.clone_from(&self.message);
                    return;
                }
            }
            Ok(Completion::RecordingVerified(verified)) => {
                if job.cancel.load(Ordering::Acquire) {
                    self.message = Text::PlayCheckRecordingVerificationCancelled.plain().into();
                    receipt["report"] = json!({"status":"cancelled","diagnostic":self.message});
                } else {
                    self.recording.verified = Some(verified);
                }
            }
            Err(error) => {
                self.message = error.chars().take(1024).collect();
                receipt["state"] = json!("failed");
                receipt["diagnostic"] = json!(self.message);
            }
        }
        if job.kind != "run" {
            self.edit_message.clone_from(&self.message);
        }
        self.retain_receipt(receipt);
    }
    fn retain_receipt(&mut self, receipt: Value) {
        self.receipts.push_back(receipt);
        while self.receipts.len() > RETAINED {
            self.receipts.pop_front();
        }
    }
    fn inspect(&self, id: Option<u64>, details: bool) -> Result<Value, String> {
        let mut value = if let Some(id) = id {
            if let Some(job) = self
                .active
                .as_ref()
                .filter(|job| job.id == id && !job.dismissed)
            {
                job.inspect()
            } else if let Some(review) = self.refresh.as_ref().filter(|review| review.id == id) {
                review.inspect()
            } else {
                self.receipts
                    .iter()
                    .find(|r| decimal(&r["operation_id"]) == Some(id))
                    .cloned()
                    .ok_or("Unknown or expired play-check operation ID")?
            }
        } else {
            let active = self
                .active
                .as_ref()
                .filter(|job| !job.dismissed)
                .map(Job::inspect)
                .or_else(|| self.refresh.as_ref().map(refresh::Review::inspect));
            json!({"active":active,"receipts":self.receipts,"retained_limit":RETAINED,"editor_draft":self.draft.as_ref().map(|case|json!({"name":case.name,"frames":case.frames.len(),"expectations":case.expectations.len(),"identity":case.identity})),"message":self.message})
        };
        if !details || id.is_none() {
            strip_details(&mut value);
        }
        Ok(value)
    }
}

impl Job {
    fn inspect(&self) -> Value {
        let mut value = json!({"operation_id":self.id.to_string(),"operation":self.kind,"state":self.state,"cancellation_requested":self.cancel.load(Ordering::Acquire)});
        if self.trial {
            trial::label(&mut value, &self.path);
        }
        value
    }
}
fn status_label(status: &Value) -> &'static str {
    match status.as_str().unwrap_or_default() {
        "passed" => "Passed",
        "assertion_failed" => "Assertion failed",
        "stale" => "Out of date",
        "invalid_case" => "Invalid check",
        "script_error" => "Script error",
        "cancelled" => "Cancelled",
        "timed_out" => "Timed out",
        _ => "Unknown",
    }
}

fn strip_details(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(results) = map.remove("results") {
                map.insert(
                    "assertion_count".into(),
                    json!(
                        results.as_array().map_or(0, Vec::len)
                            + usize::from(map.contains_key("scene_load"))
                    ),
                );
            }
            for value in map.values_mut() {
                strip_details(value);
            }
        }
        Value::Array(values) => {
            for value in values {
                strip_details(value);
            }
        }
        _ => {}
    }
}
pub(super) fn read_case(path: &std::path::Path) -> Result<Vec<u8>, String> {
    rot_assets::read_regular_file(path, check::MAX_CASE_BYTES).map_err(|e| e.to_string())
}
fn execute(snapshot: Snapshot, work: Work, cancel: Arc<AtomicBool>) -> Result<Completion, String> {
    execute_guarded(snapshot, work, cancel, false)
}

fn execute_guarded(
    snapshot: Snapshot,
    work: Work,
    cancel: Arc<AtomicBool>,
    refresh_publication: bool,
) -> Result<Completion, String> {
    let sidecar = check::sidecar_path(&snapshot.path);
    if cancel.load(Ordering::Acquire) {
        return Ok(Completion::Refused {
            status: "cancelled",
            diagnostic: "Play check cancelled before preparation.".into(),
        });
    }
    if matches!(work, Work::Load) {
        let bytes = read_case(&sidecar)?;
        let case = PlayCheck::decode(&bytes)?;
        return Ok(Completion::Loaded(case, bytes));
    }
    let refresh = if matches!(work, Work::PrepareRefresh) {
        Some(refresh::read_source(&sidecar)?)
    } else {
        None
    };
    let trial = matches!(work, Work::RunCurrentScene);
    let loaded = if work.is_run() {
        match PlayCheck::decode(&read_case(&sidecar)?) {
            Ok(case) => Some(case),
            Err(diagnostic) => {
                return Ok(Completion::Refused {
                    status: "invalid_case",
                    diagnostic,
                });
            }
        }
    } else {
        None
    };
    if trial {
        trial::check_single_scene(loaded.as_ref().expect("read saved case"))?;
    }
    let saved_load = match &work {
        Work::Save(case, _) => case.scene_load.as_ref(),
        _ => loaded.as_ref().and_then(|case| case.scene_load.as_ref()),
    };
    let target = match &work {
        Work::CaptureSceneLoad {
            file,
            previous_scene_id,
        } => Some((file.as_str(), previous_scene_id.as_deref())),
        _ => saved_load.map(|load| (load.file.as_str(), Some(load.scene_id.as_str()))),
    };
    let stale = |diagnostic| Completion::Refused {
        status: "stale",
        diagnostic,
    };
    if refresh.is_some() {
        if let Err(diagnostic) = refresh::verify_saved_scene(&snapshot) {
            return Ok(stale(diagnostic));
        }
    } else if target.is_none() && snapshot.saved.with_verified_saved(|| ()).is_err() {
        return Ok(stale(
            "The saved scene changed outside the editor. Reopen it.".into(),
        ));
    }
    let prepare = || {
        let project = snapshot.project.as_ref().map_err(Clone::clone)?;
        let physics = Arc::new(project.read_physics_settings()?);
        let observed = project.observe()?;
        let game_variables = observed.game_variables()?;
        let actions = observed.input_actions()?;
        let resources = if target.is_some() {
            scene_load_assets(snapshot.saved.scene(), snapshot.store())
        } else {
            component_check_assets(snapshot.saved.scene(), snapshot.store())
        }?
        .with_game_variables(&game_variables)
        .with_shader_values(&observed.shader_values()?)
        .with_actions(&actions);
        let (identity, scripts) = resources.identity(&snapshot.saved, &physics)?;
        Ok((project, physics, resources, identity, scripts))
    };
    let (project, physics, resources, identity, scripts) = match prepare() {
        Ok(prepared) => prepared,
        Err(error) if work.is_run() => {
            return Ok(stale(format!(
                "Check resources changed or are unavailable. {error}"
            )));
        }
        Err(error) => return Err(error),
    };
    if let Some(case) = &loaded {
        let fields = case.identity.stale_fields(&identity);
        let scene_only = trial::only_scene_changed(case, &identity);
        if trial && fields.is_empty() {
            return Err(Text::PlayChecksAlreadyCurrent.plain().into());
        }
        if !fields.is_empty() && !(trial && scene_only) {
            let diagnostic = format!(
                "Changed {}; re-pin the case explicitly without replacing its expectations.",
                fields.join(", ")
            );
            return Ok(if scene_only {
                Completion::SceneChanged(diagnostic)
            } else {
                stale(diagnostic)
            });
        }
    }
    let prepare_load = |(file, previous_scene_id)| {
        let target = scene_load::PreparedLoad::capture(
            &snapshot,
            file,
            previous_scene_id,
            &identity,
            &physics,
        )?;
        if let Some(saved) = saved_load {
            target.check_expected(saved)?;
        }
        Ok(target)
    };
    let load = match target.map(prepare_load).transpose() {
        Ok(load) => load,
        Err(error) if work.is_run() => return Ok(stale(error)),
        Err(error) => return Err(error),
    };
    if cancel.load(Ordering::Acquire) {
        return Ok(Completion::Refused {
            status: "cancelled",
            diagnostic: "Play check cancelled during preparation.".into(),
        });
    }
    match work {
        Work::Capture => Ok(Completion::Captured(identity)),
        Work::PrepareRefresh => {
            let (case, baseline) = refresh.expect("read single-scene check");
            Ok(Completion::RefreshPrepared(refresh::Proposal::new(
                case, baseline, identity,
            )))
        }
        Work::VerifyRecording(verified) => {
            if verified.identity() != &identity {
                return Err(Text::PlayCheckRecordingSourceChanged.plain().into());
            }
            snapshot
                .saved
                .with_verified_saved(|| ())
                .map_err(|error| error.to_string())?;
            if project.read_physics_settings().as_ref() != Ok(physics.as_ref()) {
                return Err(Text::PlayCheckRecordingSourceChanged.plain().into());
            }
            Ok(Completion::RecordingVerified(recording::Verified {
                action: verified,
                physics,
            }))
        }
        Work::CaptureSceneLoad { .. } => {
            let load = load.expect("captured scene load");
            load.verify(&snapshot.saved, &resources, &identity, &physics)?;
            Ok(Completion::CapturedSceneLoad(identity, load.expected))
        }
        Work::Run | Work::RunCurrentScene => {
            let mut case = loaded.expect("read saved case");
            if trial {
                // Only this run's copy; the saved check keeps its identity.
                case.identity.clone_from(&identity);
            }
            let runtime = component_check_runtime(
                &snapshot.saved,
                scripts,
                &resources.prefabs,
                resources.actions(),
            )?;
            let clips = resources.clips(&runtime)?;
            let report = if let Some(mut load) = load {
                let target = component_check_runtime(
                    &load.target,
                    std::mem::take(&mut load.scripts),
                    &load.resources.prefabs,
                    resources.actions(),
                )?;
                let target_clips = load.resources.clips(&target)?;
                let mut report = check::run_component_with_scene_load(
                    runtime.scene(),
                    &case,
                    identity.clone(),
                    &clips,
                    resources.for_run(&physics),
                    check::SceneLoadTarget {
                        source_file: load.source_file.clone(),
                        file: load.expected.file.clone(),
                        entries: load.scenes.clone(),
                        identity: load.expected.identity.clone(),
                        scene: target.scene(),
                        clips: &target_clips,
                        resources: load.resources.for_run(&physics),
                    },
                    cancel,
                );
                if report
                    .script
                    .as_ref()
                    .and_then(|script| script.scene_file.as_deref())
                    == Some(load.expected.file.as_str())
                {
                    name_script_file(&mut report, target.scene());
                } else {
                    name_script_file(&mut report, runtime.scene());
                }
                if report.status != check::Status::Cancelled {
                    if let Err(error) =
                        load.verify(&snapshot.saved, &resources, &identity, &physics)
                    {
                        return Ok(stale(error));
                    }
                }
                report
            } else {
                let mut report = check::run_component_with_resources(
                    runtime.scene(),
                    &case,
                    identity,
                    &clips,
                    resources.for_run(&physics),
                    cancel,
                );
                name_script_file(&mut report, runtime.scene());
                report
            };
            if report.status != check::Status::Cancelled
                && project.read_physics_settings().as_ref() != Ok(physics.as_ref())
            {
                return Ok(stale(
                    "Project collision settings changed during the check.".into(),
                ));
            }
            if trial
                && report.status != check::Status::Cancelled
                && snapshot.saved.with_verified_saved(|| ()).is_err()
            {
                return Ok(stale(
                    "The saved scene changed outside the editor. Reopen it.".into(),
                ));
            }
            Ok(Completion::Ran(report))
        }
        Work::Save(case, baseline) => {
            if case.identity != identity {
                return Err("The check is out of date. Capture the scene again, then save.".into());
            }
            let bytes = case.encode()?;
            let read_existing = || match std::fs::symlink_metadata(&sidecar) {
                Ok(_) => read_case(&sidecar).map(Some),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.to_string()),
            };
            if read_existing()? != baseline {
                return Err(
                    "Saved check changed externally. Reopen the check before replacing it.".into(),
                );
            }
            let mut temporary =
                tempfile::NamedTempFile::new_in(sidecar.parent().ok_or("Check directory missing")?)
                    .map_err(|e| e.to_string())?;
            temporary.write_all(&bytes).map_err(|e| e.to_string())?;
            temporary.as_file().sync_all().map_err(|e| e.to_string())?;
            if cancel.load(Ordering::Acquire) {
                return Err("Check save cancelled.".into());
            }
            snapshot
                .saved
                .with_verified_saved(|| {
                    if cancel.load(Ordering::Acquire) {
                        return Err("Check save cancelled.".into());
                    }
                    if project.read_physics_settings()? != *physics {
                        return Err(
                            "Project collision settings changed. Capture the scene again.".into(),
                        );
                    }
                    if let Some(load) = &load {
                        load.verify(&snapshot.saved, &resources, &identity, &physics)?;
                    }
                    if refresh_publication {
                        let observed = project.observe()?;
                        if observed.input_actions()? != *resources.actions()
                            || observed.game_variables()?.as_slice() != resources.game_variables.as_ref()
                            || observed.shader_values()?.as_slice() != resources.shader_values.as_ref()
                            || resources.identity(&snapshot.saved, &physics)?.0 != identity
                        {
                            return Err("Play Check inputs changed before publication. Request a new refresh.".into());
                        }
                    }
                    if read_existing()? != baseline {
                        return Err(
                            "Saved check changed during preparation. Reopen before replacing it."
                                .into(),
                        );
                    }
                    if cancel.load(Ordering::Acquire) {
                        return Err("Check save cancelled.".into());
                    }
                    if baseline.is_none() {
                        temporary
                            .persist_noclobber(&sidecar)
                            .map_err(|e| e.to_string())?;
                    } else {
                        temporary.persist(&sidecar).map_err(|e| e.to_string())?;
                    }
                    Ok::<_, String>(())
                })
                .map_err(|error| error.to_string())??;
            Ok(Completion::Saved(*case, bytes))
        }
        Work::Load => unreachable!(),
    }
}

/// A script error names the baked source (`file-lua-1`); name the Lua
/// asset and its project file instead.
fn name_script_file(report: &mut Report, scene: &rot_scene::component_scene::ComponentScene) {
    let Some(script) = &mut report.script else {
        return;
    };
    let Some(file) = scene.script_files.get(&script.source_id) else {
        return;
    };
    if let Some(diagnostic) = &mut report.diagnostic {
        for (from, to) in [
            (
                format!("rot/{}:", script.source_id),
                format!("{}:", file.path),
            ),
            (format!("{}:", script.source_id), format!("{}:", file.path)),
        ] {
            *diagnostic = diagnostic.replace(&from, &to);
        }
    }
    script.source_id.clone_from(&file.asset_id);
}

pub(super) fn component_check_runtime(
    pin: &SavedComponentPin,
    scripts: ScriptSources,
    prefabs: &ScriptPrefabs,
    actions: &rot_scene::input::ActionMap,
) -> Result<RuntimeScene, String> {
    let mut scene = pin.scene().clone();
    scene.actions.clone_from(actions);
    prefabs.bake(&mut scene, &scripts)?;
    super::script_assets::bake_verified_files(&mut scene, scripts)
        .map_err(|error| error.to_string())?;
    RuntimeScene::from_components(Box::new(scene))
}

impl Host {
    fn command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
        current: (u64, u64),
        snapshot: impl FnOnce() -> Result<Snapshot, String>,
        ctx: Option<egui::Context>,
    ) -> CommandResult {
        let (current_revision, current_asset_revision) = current;
        self.poll();
        let map = args
            .as_object()
            .ok_or_else(|| fail("invalid_arguments", "Expected object arguments"))?;
        let (allowed, required): (&[&str], &[&str]) = match op {
            "play_check_inspect" => (&["operation_id", "details"], &[]),
            "play_check_start" => (
                &[
                    "expected_session_token",
                    "expected_revision",
                    "expected_asset_revision",
                    "current_scene",
                ],
                &[
                    "expected_session_token",
                    "expected_revision",
                    "expected_asset_revision",
                ],
            ),
            "play_check_cancel" => (
                &["expected_session_token", "operation_id"],
                &["expected_session_token", "operation_id"],
            ),
            _ => return Err(fail("unsupported_operation", op)),
        };
        if map.keys().any(|key| !allowed.contains(&key.as_str()))
            || required.iter().any(|key| !map.contains_key(*key))
        {
            return Err(fail(
                "invalid_arguments",
                "Unknown or missing play-check argument",
            ));
        }
        let id = map
            .get("operation_id")
            .map(|value| {
                decimal(value).ok_or_else(|| {
                    fail(
                        "invalid_arguments",
                        "operation_id requires canonical decimal",
                    )
                })
            })
            .transpose()?;
        if op == "play_check_inspect" {
            let details = map
                .get("details")
                .map(|value| {
                    value
                        .as_bool()
                        .ok_or_else(|| fail("invalid_arguments", "details requires boolean"))
                })
                .transpose()?
                .unwrap_or(false);
            return self
                .inspect(id, details)
                .map_err(|e| fail("unknown_operation", e));
        }
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(fail(
                "stale_session",
                "Inspect the current scene session before retrying",
            ));
        }
        if op == "play_check_cancel" {
            let id = id.expect("required operation id");
            if self.refresh_status(id).is_some() {
                return Err(fail(
                    "review_required",
                    "Dismiss this Play Check refresh in AI Connection.",
                ));
            }
            if let Some(job) = self.active.as_ref().filter(|job| job.id == id) {
                job.cancel.store(true, Ordering::Release);
            }
            return self
                .inspect(Some(id), false)
                .map_err(|e| fail("unknown_operation", e));
        }
        let revision = decimal(&args["expected_revision"]).ok_or_else(|| {
            fail(
                "invalid_arguments",
                "expected_revision requires canonical decimal",
            )
        })?;
        let assets = decimal(&args["expected_asset_revision"]).ok_or_else(|| {
            fail(
                "invalid_arguments",
                "expected_asset_revision requires canonical decimal",
            )
        })?;
        if revision != current_revision {
            return Err(fail("stale_revision", "Inspect authored scene again"));
        }
        if assets != current_asset_revision {
            return Err(fail("stale_asset_revision", "Inspect asset catalog again"));
        }
        let work = match map.get("current_scene").map(Value::as_bool) {
            None | Some(Some(false)) => Work::Run,
            Some(Some(true)) => Work::RunCurrentScene,
            Some(None) => return Err(fail("invalid_arguments", "current_scene requires boolean")),
        };
        let snapshot = snapshot().map_err(|error| {
            if self.active.is_none() {
                self.latest_run = Some(Err(error.clone()));
            }
            fail("play_check_unavailable", error)
        })?;
        let id = self
            .start(snapshot, work, ctx)
            .map_err(|e| fail("play_check_busy", e))?;
        let mut receipt = json!({"operation_id":id.to_string(),"state":"running"});
        if let Some(job) = self.active.as_ref().filter(|job| job.trial) {
            trial::label(&mut receipt, &job.path);
        }
        Ok(receipt)
    }
}

fn asset_revision(assets: Option<&rot_assets::AssetStore>) -> u64 {
    assets.map_or(0, rot_assets::AssetStore::revision)
}

impl ComponentWorkspace {
    fn check_snapshot(&self, needs_assets: bool) -> Result<Snapshot, String> {
        if self.play_check_blocked() {
            return Err(
                "Wait for content, save, open or close operations before a play check.".into(),
            );
        }
        if needs_assets && self.assets_loading() {
            return Err(Text::PlayChecksWaitForAssets.plain().into());
        }
        let (session, store) = self.play_check_workspace();
        let pin = session
            .saved_pin()
            .ok_or("Save the scene before using its play check.")?;
        let path = session
            .path()
            .ok_or("Save the scene before creating a play check.")?;
        Ok(Snapshot {
            saved: pin,
            path: path.to_owned(),
            assets: store
                .filter(|_| needs_assets)
                .map(|store| Arc::new(store.play_snapshot())),
            project: self.play_check_project(),
        })
    }

    pub(super) fn component_play_check_command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> CommandResult {
        let mut host = std::mem::take(&mut self.play_checks);
        let (session, store) = self.play_check_workspace();
        let repaint = host.repaint.clone();
        let result = host.command(
            token,
            op,
            args,
            (session.revision(), asset_revision(store)),
            || self.check_snapshot(true),
            repaint,
        );
        self.play_checks = host;
        result
    }

    pub(super) fn component_play_checks_ui(&mut self, ctx: &egui::Context) {
        // Also while the dialog is closed, or it would miss a save made then.
        let mut host = std::mem::take(&mut self.play_checks);
        let (session, _) = self.play_check_workspace();
        host.saved_objects
            .refresh(session.path(), session.file_pin());
        self.play_checks = host;
        if !self.play_checks.open {
            return;
        }
        let mut host = std::mem::take(&mut self.play_checks);
        let (session, _) = self.play_check_workspace();
        host.scene_dirty = session.is_dirty();
        host.recording.revision = session.revision();
        let (can_arm, can_cancel) = self.play_recording_controls();
        host.recording.can_arm = can_arm && !session.is_dirty();
        host.recording.can_cancel_arm = can_cancel;
        host.run_all_project = Some(if self.play_check_blocked() {
            Err("Wait for content, save, open or close operations before a play check.".into())
        } else {
            self.play_check_project()
                .map(|project| project.root().to_owned())
                .map_err(|_| Text::PlayChecksNoProject.plain().to_owned())
        });
        let actions = self.input_action_map.clone();
        host.show(ctx, session.path(), &actions, |needs_assets| {
            self.check_snapshot(needs_assets)
        });
        let clicked = host.open_source.take();
        let reveal = host.reveal.take();
        self.play_checks = host;
        if let Some(location) = clicked {
            self.open_console_source(location);
        }
        if let Some(reveal) = reveal {
            self.reveal_script_reference(reveal);
        }
    }
}

impl Host {
    pub(super) fn open(&mut self, path: Option<PathBuf>) {
        self.open = true;
        self.page = Page::Results;
        if self.draft_path != path {
            self.recording.replace_draft();
            self.draft = None;
            self.destination_file.clear();
            self.frame_page = 0;
            self.baseline = None;
            self.edit_message.clear();
        }
        self.draft_path = path;
    }
    fn new_play_check(&mut self, path: Option<&std::path::Path>) {
        self.recording.replace_draft();
        let identity = CheckIdentity {
            scene_sha256: String::new(),
            action_map_sha256: String::new(),
            resources_sha256: String::new(),
            tick_nanos: rot_behavior::DEFAULT_FIXED_TICK.as_nanos() as u64,
        };
        self.draft = Some(PlayCheck {
            format: check::FORMAT.into(),
            version: check::VERSION,
            name: "Movement check".into(),
            identity,
            scene_load: None,
            frames: vec![ActionFrame::default(); 2],
            expectations: vec![Expectation {
                select: Selection::Tick,
                comparison: Comparison::Equals {
                    expected: StateValue::Number(2.),
                    tolerance: None,
                },
            }],
        });
        self.destination_file.clear();
        self.baseline = None;
        self.frame_page = 0;
        self.draft_path = path.map(std::path::Path::to_owned);
        self.page = Page::Edit;
        self.message = Text::PlayChecksNewCheckAddInput.plain().into();
        self.edit_message.clear();
    }
    fn show(
        &mut self,
        ctx: &egui::Context,
        path: Option<&std::path::Path>,
        actions: &rot_scene::input::ActionMap,
        snapshot: impl FnOnce(bool) -> Result<Snapshot, String>,
    ) {
        if !self.open {
            return;
        }
        self.repaint = Some(ctx.clone());
        let mut action = None;
        let mut close = false;
        let popup = egui::Popup::is_any_open(ctx);
        if !popup
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.open = false;
            return;
        }
        let busy = self.active.is_some() || self.suite.busy() || self.refresh.is_some();
        if std::mem::take(&mut self.run_all_requested) && !busy {
            action = Some(DialogAction::RunAll);
        }
        egui::Modal::new(egui::Id::unique("play_checks_dialog"))
            .frame(crate::editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 72.).clamp(240., 620.));
                kit::dialog_heading(ui, Text::PlayChecks.plain());
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.page,
                        Page::Results,
                        Text::PlayChecksResults.plain(),
                    );
                    ui.selectable_value(&mut self.page, Page::Edit, Text::PlayChecksEdit.plain());
                });
                ui.add_space(SPACE_XS);
                ui.separator();
                ui.add_space(SPACE_XS);
                if self.page == Page::Edit {
                    ui.horizontal_wrapped(|ui| {
                        for (label, command, available) in [
                            (Text::NewCheck, DialogAction::New, true),
                            (Text::ReopenCheck, DialogAction::Reopen, true),
                            (
                                Text::CaptureCurrentIdentity,
                                DialogAction::Capture,
                                self.draft.is_some(),
                            ),
                        ] {
                            if ui
                                .add_enabled(!busy && available, egui::Button::new(label.plain()))
                                .clicked()
                            {
                                action = Some(command);
                            }
                        }
                    });
                    ui.add_space(SPACE_M);
                }
                let page = self.page;
                let body_id = match page {
                    Page::Results => "play_check_results",
                    Page::Edit => "play_check_edit",
                };
                let body_height = (ctx.content_rect().height() - 220.0).clamp(90.0, 490.0);
                kit::dialog_body(ui, body_id, body_height, |ui| match page {
                    Page::Results => {
                        if self.scene_dirty {
                            ui.label(
                                egui::RichText::new(Text::PlayChecksUnsavedNotTested.plain())
                                    .small()
                                    .weak(),
                            );
                        }
                        if self.showing_suite {
                            self.open_source = self.suite.show(ui).or(self.open_source.take());
                        } else {
                            action = self.show_results(ui, path, busy).or(action.take());
                        }
                    }
                    Page::Edit => {
                        if !self.edit_message.is_empty() {
                            ui.label(&self.edit_message);
                        }
                        ui.add_enabled_ui(!busy, |ui| {
                            if let Some(case) = &mut self.draft {
                                kit::section_card(ui).show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    kit::property_row_with_label(
                                        ui,
                                        Text::CheckName.plain(),
                                        |ui, label| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut case.name)
                                                    .desired_width(f32::INFINITY)
                                                    .char_limit(128),
                                            )
                                            .labelled_by(label);
                                        },
                                    );
                                    kit::property_row_with_label(
                                        ui,
                                        Text::PlayChecksSceneLoadDestination.plain(),
                                        |ui, label| {
                                            let response = ui
                                                .add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.destination_file,
                                                    )
                                                    .desired_width(f32::INFINITY)
                                                    .char_limit(255)
                                                    .hint_text(
                                                        Text::PlayChecksSceneLoadOptional.plain(),
                                                    ),
                                                )
                                                .labelled_by(label);
                                            if response.changed() {
                                                case.scene_load = None;
                                            }
                                        },
                                    );
                                    if !self.destination_file.is_empty()
                                        && case.scene_load.is_none()
                                    {
                                        ui.label(Text::PlayChecksSceneLoadNeedsCapture.plain());
                                    }
                                    ui.label(
                                        egui::RichText::new(
                                            if case.identity.scene_sha256.is_empty() {
                                                Text::PlayCheckNoScene.plain()
                                            } else {
                                                Text::PlayCheckSceneCaptured.plain()
                                            },
                                        )
                                        .small()
                                        .weak(),
                                    );
                                });
                                ui.add_space(SPACE_M);
                                ui.horizontal_wrapped(|ui| {
                                    let status = self.recording.ready_status();
                                    let ready = status.is_some();
                                    if let Some(status) = status {
                                        ui.label(status);
                                        if ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new(
                                                    Text::PlayCheckUseRecording.plain(),
                                                ),
                                            )
                                            .clicked()
                                        {
                                            action = Some(DialogAction::UseRecording);
                                        }
                                    } else if !self.recording.active() {
                                        let can_record = self.recording.can_arm
                                            && !busy
                                            && self.destination_file.is_empty()
                                            && case.scene_load.is_none()
                                            && !case.identity.scene_sha256.is_empty();
                                        if ui
                                            .add_enabled(
                                                can_record,
                                                egui::Button::new(
                                                    Text::PlayCheckRecordInput.plain(),
                                                ),
                                            )
                                            .on_disabled_hover_text(
                                                Text::PlayCheckRecordingPrepare.plain(),
                                            )
                                            .clicked()
                                        {
                                            action = Some(DialogAction::ArmRecording);
                                        }
                                    }
                                    if (self.recording.can_cancel_arm || ready)
                                        && ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new(
                                                    Text::PlayCheckDiscardRecording.plain(),
                                                ),
                                            )
                                            .clicked()
                                    {
                                        action = Some(DialogAction::DiscardRecording);
                                    }
                                });
                                egui::CollapsingHeader::new(
                                    egui::RichText::new(format!(
                                        "{} ({})",
                                        Text::OrderedInputFrames.plain(),
                                        case.frames.len(),
                                    ))
                                    .font(kit::semibold(TEXT_TITLE)),
                                )
                                .id_salt("play_check_frames")
                                .default_open(case.frames.len() <= 8)
                                .show(ui, |ui| {
                                    edit_frames(ui, &mut case.frames, actions, &mut self.frame_page)
                                });
                                ui.add_space(SPACE_M);
                                // After a scene load the assertions read the
                                // destination, whose objects are not listed.
                                let routed =
                                    !self.destination_file.is_empty() || case.scene_load.is_some();
                                let objects = if routed {
                                    Err(Text::PlayChecksTypeObjectOther)
                                } else {
                                    self.saved_objects
                                        .choices(path)
                                        .ok_or(Text::PlayChecksTypeObjectSave)
                                };
                                let reveal = edit_expectations(
                                    ui,
                                    &mut case.expectations,
                                    check::MAX_EXPECTATIONS
                                        - usize::from(!self.destination_file.is_empty()),
                                    objects,
                                );
                                self.reveal = reveal.or(self.reveal.take());
                            } else {
                                ui.label(Text::PlayChecksNoDraft.plain());
                            }
                        });
                    }
                });
                let (label, command, enabled) = match page {
                    Page::Results => (Text::RunSavedCheck, DialogAction::Run, !busy),
                    Page::Edit => (
                        Text::SaveCheck,
                        DialogAction::Save,
                        !busy
                            && self.draft.as_ref().is_some_and(|case| {
                                self.destination_file.is_empty() || case.scene_load.is_some()
                            }),
                    ),
                };
                let mut buttons =
                    vec![Text::CancelOperation.plain(), Text::PlayChecksClose.plain()];
                if page == Page::Results {
                    buttons.push(Text::PlayChecksRunAll.plain());
                }
                buttons.push(label.plain());
                kit::dialog_footer(ui, &buttons[usize::from(!busy)..], |ui| {
                    let cancelling = match &self.active {
                        Some(job) => Some(job.cancel.load(Ordering::Acquire)),
                        None => self.suite.busy().then(|| self.suite.cancelling()),
                    };
                    if let Some(cancelling) = cancelling {
                        if ui
                            .add_enabled(
                                !cancelling,
                                egui::Button::new(Text::CancelOperation.plain()),
                            )
                            .clicked()
                        {
                            action = Some(DialogAction::Cancel);
                        }
                    }
                    close = kit::button(ui, Text::PlayChecksClose.plain()).clicked();
                    if page == Page::Results
                        && ui
                            .add_enabled_ui(!busy, |ui| {
                                kit::button(ui, Text::PlayChecksRunAll.plain())
                            })
                            .inner
                            .clicked()
                    {
                        action = Some(DialogAction::RunAll);
                    }
                    if ui
                        .add_enabled_ui(enabled, |ui| kit::primary_button(ui, label.plain()))
                        .inner
                        .clicked()
                    {
                        action = Some(command);
                    }
                });
            });
        if close {
            self.open = false;
        }
        if let Some(action) = action {
            self.dialog_action(ctx, path, action, snapshot);
        }
    }

    fn dialog_action(
        &mut self,
        ctx: &egui::Context,
        path: Option<&std::path::Path>,
        action: DialogAction,
        snapshot: impl FnOnce(bool) -> Result<Snapshot, String>,
    ) {
        if action == DialogAction::New {
            self.new_play_check(path);
            return;
        }
        if action == DialogAction::Cancel {
            if let Some(job) = &self.active {
                job.cancel.store(true, Ordering::Release);
            }
            self.suite.cancel();
            return;
        }
        if action == DialogAction::DiscardRecording {
            self.recording.discard();
            self.edit_message.clear();
            return;
        }
        if action == DialogAction::RunAll {
            self.page = Page::Results;
            self.showing_suite = true;
            match self.run_all_project.clone() {
                Some(Ok(project)) => self.suite.start(project, Some(ctx.clone())),
                Some(Err(error)) => self.suite.fail(error),
                None => self.suite.fail(Text::PlayChecksNoProject.plain().into()),
            }
            return;
        }
        if matches!(action, DialogAction::Run | DialogAction::RunCurrentScene) {
            self.page = Page::Results;
            self.showing_suite = false;
        }
        let result = (|| {
            let snapshot = snapshot(action != DialogAction::Reopen)?;
            if action == DialogAction::RunCurrentScene
                && self.latest_scene.as_ref() != Some(&snapshot.path)
            {
                return Err(Text::PlayChecksOtherScene.plain().into());
            }
            self.draft_path = Some(snapshot.path.clone());
            let work = match action {
                DialogAction::Reopen => Work::Load,
                DialogAction::Capture if !self.destination_file.is_empty() => {
                    Work::CaptureSceneLoad {
                        file: self.destination_file.clone(),
                        previous_scene_id: self
                            .draft
                            .as_ref()
                            .and_then(|case| case.scene_load.as_ref())
                            .map(|load| load.scene_id.clone()),
                    }
                }
                DialogAction::Capture => Work::Capture,
                DialogAction::ArmRecording => {
                    Work::VerifyRecording(self.verify_recording_arm(&snapshot)?)
                }
                DialogAction::UseRecording => Work::VerifyRecording(self.verify_recording_use()?),
                DialogAction::Run => Work::Run,
                DialogAction::RunCurrentScene => Work::RunCurrentScene,
                DialogAction::Save => Work::Save(
                    Box::new(self.draft.clone().ok_or("Create or reopen a check first")?),
                    self.baseline.clone(),
                ),
                DialogAction::New
                | DialogAction::Cancel
                | DialogAction::RunAll
                | DialogAction::DiscardRecording => {
                    unreachable!()
                }
            };
            self.start(snapshot, work, Some(ctx.clone()))?;
            Ok::<(), String>(())
        })();
        if let Err(error) = result {
            self.message.clone_from(&error);
            if matches!(action, DialogAction::Run | DialogAction::RunCurrentScene) {
                self.latest_run = Some(Err(error));
            } else {
                self.edit_message = error;
            }
        }
    }

    fn show_results(
        &self,
        ui: &mut egui::Ui,
        path: Option<&std::path::Path>,
        busy: bool,
    ) -> Option<DialogAction> {
        let id = match &self.latest_run {
            None => {
                kit::section_card(ui).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    kit::section_title(ui, Text::PlayChecksNoResults.plain());
                    ui.label(
                        egui::RichText::new(Text::PlayChecksIsolatedPreview.plain())
                            .small()
                            .weak(),
                    );
                });
                return None;
            }
            Some(Err(error)) => {
                kit::status_error(ui, Text::PlayChecksRunFailed.plain());
                ui.label(error);
                return None;
            }
            Some(Ok(id)) => *id,
        };
        if let Some(job) = self.active.as_ref().filter(|job| job.id == id) {
            ui.horizontal(|ui| {
                kit::motif::spinner(ui, ICON);
                kit::section_title(
                    ui,
                    if job.cancel.load(Ordering::Acquire) {
                        Text::PlayChecksCancelling
                    } else if job.trial {
                        Text::PlayChecksRunningCurrentScene
                    } else {
                        Text::PlayChecksRunning
                    }
                    .plain(),
                );
            });
            return None;
        }
        let Some(receipt) = self
            .receipts
            .iter()
            .find(|row| decimal(&row["operation_id"]) == Some(id))
        else {
            ui.label(Text::PlayChecksNoResults.plain());
            return None;
        };
        let trial = trial::is_trial(receipt);
        // A trial speaks for one scene only, so another scene never shows it.
        if trial && self.latest_scene.as_deref() != path {
            ui.label(Text::PlayChecksNoResults.plain());
            return None;
        }
        let Some(report) = receipt.get("report") else {
            let heading = if trial {
                Text::PlayChecksCurrentSceneFailed
            } else {
                Text::PlayChecksRunFailed
            };
            kit::status_error(ui, heading.plain());
            if let Some(diagnostic) = receipt["diagnostic"].as_str() {
                ui.label(diagnostic);
            }
            return None;
        };
        let name = report["name"]
            .as_str()
            .unwrap_or(Text::PlayChecksSavedCheck.plain());
        let status = status_label(&report["status"]);
        let rows = report["results"].as_array();
        let scene_load = report.get("scene_load").and_then(Value::as_object);
        let mut action = None;
        kit::section_card(ui)
            .fill(kit::colors(ui).background)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let palette = kit::colors(ui);
                    let color = match report["status"].as_str() {
                        Some("passed") => palette.success,
                        Some("assertion_failed" | "invalid_case" | "script_error") => palette.error,
                        _ => palette.warning,
                    };
                    ui.label(
                        egui::RichText::new(status)
                            .font(kit::semibold(TEXT_DIALOG_TITLE))
                            .color(color),
                    );
                    if let Some(tick) = report["completed_tick"].as_u64() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} {tick}",
                                    Text::CompletedTick.plain()
                                ))
                                .small()
                                .weak(),
                            );
                        });
                    }
                });
                kit::section_title(ui, name);
                if trial {
                    // A refusal has no completed tick, as nothing ran.
                    let line = if report["completed_tick"].is_u64() {
                        Text::PlayChecksCurrentSceneOnly
                    } else {
                        Text::PlayChecksCurrentSceneFailed
                    };
                    ui.label(line.plain());
                }
                let total = rows.map_or(0, Vec::len) + usize::from(scene_load.is_some());
                if total > 0 {
                    let passed = rows
                        .into_iter()
                        .flatten()
                        .filter(|row| row["passed"] == true)
                        .count()
                        + usize::from(scene_load.is_some_and(|load| {
                            load.get("passed").and_then(Value::as_bool) == Some(true)
                        }));
                    let counts = Text::PlayChecksAssertCount
                        .plain()
                        .replace("{passed}", &passed.to_string())
                        .replace("{total}", &total.to_string());
                    ui.label(egui::RichText::new(counts).small().weak());
                }
                if let Some(load) = scene_load {
                    ui.separator();
                    kit::section_title(ui, Text::PlayChecksSceneLoad.plain());
                    for (field, heading) in [
                        ("expected", Text::Expected),
                        ("actual", Text::PlayCheckActual),
                    ] {
                        if let Some(file) = load.get(field).and_then(|room| room["file"].as_str()) {
                            ui.label(format!("{}  {file}", heading.plain()));
                        }
                    }
                    if let Some(frame) = load.get("transition_frame").and_then(Value::as_u64) {
                        ui.label(
                            Text::PlayChecksSceneLoadFrame
                                .plain()
                                .replace("{frame}", &frame.to_string()),
                        );
                    }
                }
                if let Some(text) = report["diagnostic"].as_str() {
                    ui.label(text);
                }
                if report["status"] == "stale" || trial {
                    ui.label(Text::PlayChecksRefreshSaved.plain());
                }
                if trial::offered(receipt) && self.latest_scene.as_deref() == path {
                    let run = ui.add_enabled_ui(!busy && !self.scene_dirty, |ui| {
                        kit::button(ui, Text::PlayChecksRunCurrentScene.plain())
                            .on_hover_text(Text::PlayChecksRunCurrentSceneTip.plain())
                            .on_disabled_hover_text(Text::PlayChecksSaveSceneFirst.plain())
                    });
                    if run.inner.clicked() {
                        action = Some(DialogAction::RunCurrentScene);
                    }
                }
                if let Some(rows) = rows.filter(|rows| !rows.is_empty()) {
                    ui.add_space(SPACE_XS);
                    ui.separator();
                    for passed in [false, true] {
                        for row in rows.iter().filter(|row| (row["passed"] == true) == passed) {
                            show_assertion(ui, row, passed);
                        }
                    }
                }
            });
        action
    }
}

fn edit_frames(
    ui: &mut egui::Ui,
    frames: &mut Vec<ActionFrame>,
    actions: &rot_scene::input::ActionMap,
    page: &mut usize,
) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                frames.len() < check::MAX_FRAMES,
                egui::Button::new(Text::AddNeutralFrame.plain()),
            )
            .clicked()
        {
            frames.push(ActionFrame::default());
            *page = (frames.len() - 1) / FRAME_PAGE_SIZE;
        }
        if ui
            .add_enabled(
                !frames.is_empty() && frames.len() < check::MAX_FRAMES,
                egui::Button::new(Text::DuplicateLastFrame.plain()),
            )
            .clicked()
        {
            frames.push(frames.last().unwrap().clone());
            *page = (frames.len() - 1) / FRAME_PAGE_SIZE;
        }
        ui.label(
            egui::RichText::new(format!("{} / {}", frames.len(), check::MAX_FRAMES))
                .small()
                .weak(),
        );
    });
    ui.add_space(SPACE_XS);
    let pages = frames.len().div_ceil(FRAME_PAGE_SIZE).max(1);
    *page = (*page).min(pages - 1);
    if pages > 1 {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    *page > 0,
                    egui::Button::new(Text::PlayChecksPreviousFrames.plain()),
                )
                .clicked()
            {
                *page -= 1;
            }
            let mut displayed_page = *page + 1;
            let label = ui.label(Text::PlayChecksFramePage.plain());
            ui.add(egui::DragValue::new(&mut displayed_page).range(1..=pages))
                .labelled_by(label.id);
            *page = displayed_page - 1;
            ui.label(format!("/ {pages}"));
            if ui
                .add_enabled(
                    *page + 1 < pages,
                    egui::Button::new(Text::PlayChecksNextFrames.plain()),
                )
                .clicked()
            {
                *page += 1;
            }
        });
    }
    let mut remove = None;
    for (index, frame) in frames
        .iter_mut()
        .enumerate()
        .skip(*page * FRAME_PAGE_SIZE)
        .take(FRAME_PAGE_SIZE)
    {
        ui.push_id(("check_frame", index), |ui| {
            if edit_frame(ui, index, frame, actions) {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        frames.remove(index);
    }
}

fn edit_frame(
    ui: &mut egui::Ui,
    index: usize,
    frame: &mut ActionFrame,
    actions: &rot_scene::input::ActionMap,
) -> bool {
    let frame_number = index + 1;
    let label = format!("{} {frame_number:02}", Text::PlayChecksFrame.plain());
    let mut expanded = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id("expanded"),
        index == 0,
    );
    kit::inspector_card(ui)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let remove_frame = ui
                .horizontal(|ui| {
                    let palette = kit::colors(ui);
                    let mut title = egui::text::LayoutJob::default();
                    title.append(
                        &label,
                        0.0,
                        egui::TextFormat::simple(kit::semibold(TEXT_BODY), palette.text),
                    );
                    let count = frame.0.len();
                    if count > 0 {
                        let unit = if count == 1 {
                            Text::PlayChecksFrameAction
                        } else {
                            Text::PlayChecksFrameActions
                        };
                        title.append(
                            &format!("{count} {}", unit.plain()),
                            SPACE_S,
                            egui::TextFormat::simple(
                                egui::FontId::proportional(TEXT_SMALL),
                                palette.secondary,
                            ),
                        );
                    }
                    if kit::disclosure_button(ui, title, &label, expanded.is_open()).clicked() {
                        expanded.toggle(ui);
                    }
                    ui.add_space(
                        (ui.available_width() - 2.0 * (CONTROL_HEIGHT + SPACE_S)).max(0.0),
                    );
                    let add = crate::editor_theme::text_menu(ui, "+", |ui| {
                        for (id, definition) in actions {
                            if !frame.0.contains_key(id) && ui.button(id).clicked() {
                                frame.0.insert(
                                    id.clone(),
                                    match definition.kind {
                                        rot_scene::input::ActionKind::Button { .. } => {
                                            ActionValue::Button(ButtonState::default())
                                        }
                                        rot_scene::input::ActionKind::Axis1d { .. } => {
                                            ActionValue::Axis1d { value: 0.0 }
                                        }
                                        rot_scene::input::ActionKind::Axis2d { .. } => {
                                            ActionValue::Axis2d { x: 0.0, y: 0.0 }
                                        }
                                    },
                                );
                                expanded.set_open(true);
                                ui.close();
                            }
                        }
                        if actions.is_empty() {
                            ui.label(Text::NoSavedInputActions.plain());
                        }
                    });
                    let name = Text::AddCheckAction
                        .plain()
                        .replace("{frame}", &frame_number.to_string());
                    add.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, add.enabled(), &name)
                    });
                    add.on_hover_text(name);
                    Icon::Remove
                        .button(
                            ui,
                            true,
                            None,
                            &Text::PlayChecksRemoveFrame
                                .plain()
                                .replace("{frame}", &frame_number.to_string()),
                            "",
                        )
                        .clicked()
                })
                .inner;
            expanded.show_body_unindented(ui, |ui| {
                if !frame.0.is_empty() {
                    ui.separator();
                }
                frame.0.retain(|id, value| {
                    ui.push_id(id, |ui| edit_frame_action(ui, id, value, actions))
                        .inner
                });
            });
            remove_frame
        })
        .inner
}

fn edit_frame_action(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut ActionValue,
    actions: &rot_scene::input::ActionMap,
) -> bool {
    kit::property_row(ui, id, |ui| {
        ui.horizontal_wrapped(|ui| {
            match value {
                ActionValue::Axis1d { value } => {
                    let source = actions.get(id).map(|action| &action.kind);
                    let mouse = source.is_some_and(|kind| {
                        matches!(
                            kind,
                            rot_scene::input::ActionKind::Axis1d { mouse: Some(_), .. }
                        )
                    });
                    let field = egui::DragValue::new(value);
                    let gamepad = source.is_some_and(|kind| kind.uses_gamepad());
                    if mouse {
                        ui.add(field.speed(0.1).max_decimals_opt(None));
                    } else if gamepad {
                        ui.add(field.speed(0.01).range(-1..=1).max_decimals_opt(None));
                    } else {
                        ui.add(field.range(-1..=1));
                    }
                }
                ActionValue::Button(state) => {
                    ui.checkbox(&mut state.held, Text::Held.plain());
                    ui.checkbox(&mut state.pressed, Text::Pressed.plain());
                    ui.checkbox(&mut state.released, Text::Released.plain());
                }
                ActionValue::Axis2d { x, y } => {
                    let mouse = actions
                        .get(id)
                        .is_some_and(|action| action.kind.uses_mouse());
                    for value in [x, y] {
                        let field = egui::DragValue::new(value)
                            .speed(0.01)
                            .max_decimals_opt(None);
                        ui.add(if mouse { field } else { field.range(-1..=1) });
                    }
                }
                ActionValue::Keys(keys) => {
                    ui.label(keys.describe());
                }
                ActionValue::Pads(pads) => {
                    ui.label(pads.describe());
                }
                ActionValue::Commands { lines } => {
                    ui.label(lines.join(" · "));
                }
                ActionValue::Device { device } => {
                    ui.label(device.id());
                }
                ActionValue::Touches { touches } => {
                    ui.label(rot_scene::input::describe_touches(touches));
                }
            }
            !Icon::Remove
                .button(ui, true, None, Text::RemoveAction.plain(), "")
                .clicked()
        })
        .inner
    })
}

fn edit_expectations(
    ui: &mut egui::Ui,
    expectations: &mut Vec<Expectation>,
    limit: usize,
    objects: Result<&[rot_scene::component_scene::ObjectNode], Text>,
) -> Option<component_declared_properties::Reveal> {
    let mut reveal = None;
    kit::section_title(ui, Text::FinalExpectations.plain());
    let mut remove = None;
    for (index, expectation) in expectations.iter_mut().enumerate() {
        ui.push_id(("check_expectation", index), |ui| {
            kit::inspector_card(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    kit::section_title(
                        ui,
                        &format!("{} {}", Text::PlayChecksAssertion.plain(), index + 1),
                    );
                    egui::ComboBox::from_id_salt("selection")
                        .selected_text(match expectation.select {
                            Selection::Tick => Text::CompletedTick.plain(),
                            Selection::Translation { .. } => Text::ObjectLocalTranslation.plain(),
                            Selection::ObjectEnabled { .. } => Text::ObjectEnabled.plain(),
                            Selection::State { .. } => Text::CreatorState.plain(),
                        })
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    matches!(expectation.select, Selection::Tick),
                                    Text::CompletedTick.plain(),
                                )
                                .clicked()
                            {
                                if !matches!(expectation.select, Selection::Tick) {
                                    expectation.select = Selection::Tick;
                                    expectation.comparison = Comparison::Equals {
                                        expected: StateValue::Number(0.),
                                        tolerance: None,
                                    };
                                }
                                ui.close();
                            }
                            if ui
                                .selectable_label(
                                    matches!(expectation.select, Selection::Translation { .. }),
                                    Text::ObjectLocalTranslation.plain(),
                                )
                                .clicked()
                            {
                                if !matches!(expectation.select, Selection::Translation { .. }) {
                                    expectation.select = Selection::Translation {
                                        object_id: String::new(),
                                    };
                                    expectation.comparison = Comparison::Equals {
                                        expected: StateValue::Vec3([0.; 3]),
                                        tolerance: Some(0.0001),
                                    };
                                }
                                ui.close();
                            }
                            if ui
                                .selectable_label(
                                    matches!(expectation.select, Selection::ObjectEnabled { .. }),
                                    Text::ObjectEnabled.plain(),
                                )
                                .clicked()
                            {
                                if !matches!(expectation.select, Selection::ObjectEnabled { .. }) {
                                    expectation.select = Selection::ObjectEnabled {
                                        object_id: String::new(),
                                    };
                                    expectation.comparison = Comparison::Equals {
                                        expected: StateValue::Bool(true),
                                        tolerance: None,
                                    };
                                }
                                ui.close();
                            }
                            if ui
                                .selectable_label(
                                    matches!(expectation.select, Selection::State { .. }),
                                    Text::CreatorState.plain(),
                                )
                                .clicked()
                            {
                                if !matches!(expectation.select, Selection::State { .. }) {
                                    expectation.select = Selection::State {
                                        binding_id: String::new(),
                                        field: String::new(),
                                    };
                                }
                                ui.close();
                            }
                        });
                    if Icon::Remove
                        .button(ui, true, None, Text::PlayChecksRemoveAssertion.plain(), "")
                        .clicked()
                    {
                        remove = Some(index);
                    }
                });
                match &mut expectation.select {
                    Selection::Tick => {}
                    Selection::Translation { object_id }
                    | Selection::ObjectEnabled { object_id } => {
                        reveal = objects::edit(ui, object_id, objects).or(reveal.take());
                    }
                    Selection::State { binding_id, field } => {
                        ui.label(Text::ScriptAttachmentId.plain());
                        ui.add(egui::TextEdit::singleline(binding_id).char_limit(64));
                        ui.label(Text::StateField.plain());
                        ui.add(egui::TextEdit::singleline(field).char_limit(64));
                    }
                }
                if matches!(expectation.select, Selection::State { .. }) {
                    egui::ComboBox::from_id_salt("comparison")
                        .selected_text(match expectation.comparison {
                            Comparison::Equals { .. } => Text::Equals.plain(),
                            Comparison::Range { .. } => Text::NumericRange.plain(),
                        })
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    matches!(expectation.comparison, Comparison::Equals { .. }),
                                    Text::Equals.plain(),
                                )
                                .clicked()
                            {
                                if !matches!(expectation.comparison, Comparison::Equals { .. }) {
                                    expectation.comparison = Comparison::Equals {
                                        expected: StateValue::Number(0.),
                                        tolerance: None,
                                    };
                                }
                                ui.close();
                            }
                            if ui
                                .selectable_label(
                                    matches!(expectation.comparison, Comparison::Range { .. }),
                                    Text::NumericRange.plain(),
                                )
                                .clicked()
                            {
                                if !matches!(expectation.comparison, Comparison::Range { .. }) {
                                    expectation.comparison = Comparison::Range { min: 0., max: 1. };
                                }
                                ui.close();
                            }
                        });
                } else {
                    ui.label(Text::Equals.plain());
                }
                match &mut expectation.comparison {
                    Comparison::Range { min, max } => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(Text::Minimum.plain());
                            ui.add(egui::DragValue::new(min));
                            ui.label(Text::Maximum.plain());
                            ui.add(egui::DragValue::new(max));
                        });
                    }
                    Comparison::Equals {
                        expected,
                        tolerance,
                    } => {
                        if matches!(expectation.select, Selection::State { .. }) {
                            egui::ComboBox::from_id_salt("value_type")
                                .selected_text(match expected {
                                    StateValue::Number(_) => Text::Number.plain(),
                                    StateValue::Vec3(_) => Text::Vector.plain(),
                                    StateValue::Bool(_) => Text::Boolean.plain(),
                                    StateValue::Text(_) => Text::RuntimeStateTextLabel.plain(),
                                })
                                .show_ui(ui, |ui| {
                                    for (label, value) in [
                                        ("Number", StateValue::Number(0.)),
                                        ("Vector", StateValue::Vec3([0.; 3])),
                                        ("Boolean", StateValue::Bool(false)),
                                        ("Text", StateValue::Text(String::new())),
                                    ] {
                                        if ui
                                            .selectable_label(
                                                std::mem::discriminant(expected)
                                                    == std::mem::discriminant(&value),
                                                label,
                                            )
                                            .clicked()
                                        {
                                            if std::mem::discriminant(expected)
                                                != std::mem::discriminant(&value)
                                            {
                                                *expected = value;
                                            }
                                            ui.close();
                                        }
                                    }
                                });
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.label(Text::Expected.plain());
                            match expected {
                                StateValue::Number(value) => {
                                    ui.add(egui::DragValue::new(value));
                                }
                                StateValue::Vec3(values) => {
                                    for (axis, value) in ["X", "Y", "Z"].into_iter().zip(values) {
                                        ui.label(axis);
                                        ui.add(egui::DragValue::new(value));
                                    }
                                }
                                StateValue::Bool(value) => {
                                    ui.checkbox(value, Text::True.plain());
                                }
                                StateValue::Text(value) => {
                                    ui.add(egui::TextEdit::singleline(value).char_limit(256));
                                }
                            }
                        });
                        if !matches!(expectation.select, Selection::Tick)
                            && matches!(expected, StateValue::Number(_) | StateValue::Vec3(_))
                        {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(Text::Tolerance.plain());
                                ui.add(
                                    egui::DragValue::new(tolerance.get_or_insert(0.))
                                        .range(0.0..=1000.0)
                                        .speed(0.0001),
                                );
                            });
                        } else {
                            *tolerance = None;
                        }
                    }
                }
            })
        });
    }
    if let Some(index) = remove {
        expectations.remove(index);
    }
    if ui
        .add_enabled(
            expectations.len() < limit,
            egui::Button::new(Text::AddAssertion.plain()),
        )
        .clicked()
    {
        expectations.push(Expectation {
            select: Selection::Tick,
            comparison: Comparison::Equals {
                expected: StateValue::Number(0.),
                tolerance: None,
            },
        });
    }
    reveal
}

fn state_label(value: &StateValue) -> String {
    match value {
        StateValue::Number(v) => v.to_string(),
        StateValue::Vec3(v) => format!("({}, {}, {})", v[0], v[1], v[2]),
        StateValue::Bool(v) => v.to_string(),
        StateValue::Text(v) => v.clone(),
    }
}
fn show_assertion(ui: &mut egui::Ui, row: &Value, passed: bool) {
    let index = row["index"].as_u64().unwrap_or(0) + 1;
    let state = if passed {
        Text::PlayChecksPass
    } else {
        Text::PlayChecksFail
    };
    let Ok(expectation) = serde_json::from_value::<Expectation>(row["expectation"].clone()) else {
        ui.label(format!(
            "{} {index} · {}",
            Text::PlayChecksAssertion.plain(),
            state.plain()
        ));
        return;
    };
    let (selection, ids) = match expectation.select {
        Selection::Tick => (Text::CompletedTick, Vec::new()),
        Selection::Translation { object_id } => (
            Text::ObjectLocalTranslation,
            vec![(Text::ObjectId, object_id)],
        ),
        Selection::ObjectEnabled { object_id } => {
            (Text::ObjectEnabled, vec![(Text::ObjectId, object_id)])
        }
        Selection::State { binding_id, field } => (
            Text::CreatorState,
            vec![
                (Text::ScriptAttachmentId, binding_id),
                (Text::StateField, field),
            ],
        ),
    };
    let expected = match expectation.comparison {
        Comparison::Equals {
            expected,
            tolerance,
        } => format!(
            "{}{}",
            state_label(&expected),
            tolerance
                .map(|v| format!(" ({} {v})", Text::Tolerance.plain()))
                .unwrap_or_default()
        ),
        Comparison::Range { min, max } => format!("{min}–{max}"),
    };
    let mut actual = serde_json::from_value::<StateValue>(row["actual"].clone())
        .map(|v| state_label(&v))
        .unwrap_or_else(|_| Text::PlayChecksMissingValue.plain().into());
    if row["actual_truncated"] == true {
        actual.push('…');
    }
    let summary = format!(
        "{} {index} · {} · {}",
        Text::PlayChecksAssertion.plain(),
        selection.plain(),
        state.plain()
    );
    // A failed row also says when it was checked and where the object was.
    let tick = row["tick"]
        .as_u64()
        .map(|tick| (Text::ComponentPlayTick, tick.to_string()));
    let position = serde_json::from_value::<[f64; 3]>(row["world_position"].clone())
        .ok()
        .map(|position| {
            let value = state_label(&StateValue::Vec3(position));
            (Text::PlayCheckWorldPosition, value)
        });
    let values = |ui: &mut egui::Ui| {
        let rows = [
            (Text::Expected, expected.clone()),
            (Text::PlayCheckActual, actual.clone()),
        ];
        for (label, value) in rows.into_iter().chain(tick.clone()).chain(position.clone()) {
            ui.label(format!("{}  {value}", label.plain()));
        }
    };
    ui.push_id(index, |ui| {
        if passed || !ids.is_empty() {
            ui.collapsing(summary, |ui| {
                for (label, id) in ids {
                    ui.horizontal(|ui| {
                        ui.label(label.plain());
                        ui.add(egui::Label::new(id).selectable(true));
                    });
                }
                if passed {
                    values(ui);
                }
            });
        } else {
            ui.label(summary);
        }
        if !passed {
            values(ui);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::Session;
    use std::time::{Duration, Instant};

    /// Load and run a sample project's saved Play Check from a scratch copy.
    /// The saved identity must still match the content, so a sample edit
    /// that leaves the case out of date fails here, not only in Run All.
    fn saved_sample_check_passes(sample: &str, name: &str, scene: &str) {
        let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(sample);
        let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let scratch = tempfile::Builder::new()
            .prefix("saved-sample-check-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        let project = scratch.path().join(name);
        crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
        let path = project.join(scene);
        let session = rot_scene::component_scene::ComponentSession::open(&path).unwrap();
        let (assets, issues) = rot_assets::AssetStore::open_project(&project).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let run = |work| {
            execute(
                Snapshot {
                    saved: session.saved_pin().unwrap(),
                    path: path.clone(),
                    assets: Some(Arc::new(assets.play_snapshot())),
                    project: ProjectDirectory::capture(&project),
                },
                work,
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap()
        };
        let Completion::Loaded(case, _) = run(Work::Load) else {
            panic!("expected to load the saved {scene} Play Check");
        };
        let Completion::Captured(identity) = run(Work::Capture) else {
            panic!("expected to capture the current {scene} identity");
        };
        assert_eq!(case.identity, identity);
        let Completion::Ran(report) = run(Work::Run) else {
            panic!("expected the {scene} Play Check to run");
        };
        assert_eq!(report.status, check::Status::Passed, "{report:?}");
    }

    #[test]
    fn canopy_saved_flag_check_matches_current_content() {
        // The recorded input must still reach the flag with this content.
        saved_sample_check_passes("rot-platformer", "Canopy Crossing", "level-1.scene.json");
    }

    #[test]
    fn rot_yard_saved_gate_check_passes_on_current_content() {
        // Two press-and-release cycles of Space slide the gate to local X 3
        // by tick 120. The checked-in case is pinned to today's Rot Yard
        // content, so it runs as saved.
        saved_sample_check_passes("rot-yard", "Rot Yard", "lift.scene.json");
    }

    #[test]
    fn a_play_check_on_a_scene_that_binds_a_timeline_file_passes() {
        // The dock scene binds the shared Gate file's Door slot to its
        // hatch; the check bakes the file and sees the hatch open at 2 s.
        let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/timeline-files");
        let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let scratch = tempfile::Builder::new()
            .prefix("timeline-file-check-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        let project = scratch.path().join("Timeline Files");
        crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
        let path = project.join("dock.scene.json");
        let session = rot_scene::component_scene::ComponentSession::open(&path).unwrap();
        let (assets, issues) = rot_assets::AssetStore::open_project(&project).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let run = |work| {
            execute(
                Snapshot {
                    saved: session.saved_pin().unwrap(),
                    path: path.clone(),
                    assets: Some(Arc::new(assets.play_snapshot())),
                    project: ProjectDirectory::capture(&project),
                },
                work,
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap()
        };
        let Completion::Captured(identity) = run(Work::Capture) else {
            panic!("expected capture")
        };
        let case = PlayCheck {
            scene_load: None,
            format: check::FORMAT.into(),
            version: check::VERSION,
            name: "The hatch opens".into(),
            identity,
            frames: vec![ActionFrame::default(); 120],
            expectations: vec![Expectation {
                select: Selection::Translation {
                    object_id: "hatch".into(),
                },
                comparison: Comparison::Equals {
                    expected: StateValue::Vec3([0.0, 4.4, 0.0]),
                    tolerance: Some(0.001),
                },
            }],
        };
        assert!(matches!(
            run(Work::Save(Box::new(case), None)),
            Completion::Saved(..)
        ));
        let Completion::Ran(report) = run(Work::Run) else {
            panic!("expected report")
        };
        assert_eq!(report.status, check::Status::Passed, "{report:?}");
    }

    #[test]
    fn two_players_saved_check_passes_on_current_content() {
        // Recorded input for two gamepad slots, with slot 2's pad leaving
        // and coming back, moves both players to the checked places.
        saved_sample_check_passes("content/two-players", "Two Players", "players.scene.json");
    }

    #[test]
    fn stacked_floors_saved_check_passes_on_current_content() {
        // Twenty seconds with no input: the walker is on the path under the
        // bridge and the climber on the upper floor's marker.
        saved_sample_check_passes(
            "content/stacked-floors",
            "Stacked Floors",
            "stacked-floors.scene.json",
        );
    }

    #[test]
    fn guard_patrol_tree_saved_check_passes_on_current_content() {
        // Twelve seconds with no input: the Behavior Tree guard has chased
        // the visitor, lost it behind the wall and is back on patrol.
        saved_sample_check_passes(
            "content/guard-patrol",
            "Guard Patrol",
            "guard-patrol-tree.scene.json",
        );
    }

    #[test]
    fn result_shows_the_starting_room_when_the_replay_did_not_cross() {
        let mut host = Host::default();
        host.receipts.push_back(json!({"operation_id":"1","report":{
            "name":"Doorway crossing",
            "status":"assertion_failed",
            "completed_tick":21,
            "results":[],
            "scene_load":{
                "expected":{"file":"Atrium.scene.json"},
                "actual":{"file":"scene.json"},
                "passed":false
            }
        }}));
        host.latest_run = Some(Ok(1));
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            host.show_results(ui, None, false);
        });
        output.textures_delta.clear();
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.as_str()),
                _ => None,
            })
            .collect();
        for expected in [
            "Assertion failed",
            "0 of 1 assertions passed",
            "Expected  Atrium.scene.json",
            "Actual  scene.json",
        ] {
            assert!(
                labels.contains(&expected),
                "missing {expected:?}: {labels:?}"
            );
        }
        assert!(!labels
            .iter()
            .any(|label| label.starts_with("Crossed at frame")));
    }

    #[test]
    fn result_header_and_committed_dropdowns_stay_visible() {
        fn frame(
            ctx: &egui::Context,
            events: Vec<egui::Event>,
            mut paint: impl FnMut(&mut egui::Ui),
        ) -> Vec<egui::epaint::ClippedShape> {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960., 600.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| paint(ui),
            );
            output.textures_delta.clear();
            output.shapes
        }
        fn text_rect(shapes: &[egui::epaint::ClippedShape], prefix: &str) -> egui::Rect {
            shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text.starts_with(prefix) => {
                        let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                        assert!(
                            shape.clip_rect.contains_rect(rect),
                            "{prefix} must be fully visible: {rect:?} in {:?}",
                            shape.clip_rect
                        );
                        Some(rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {prefix}"))
        }
        fn edit_expectations(ui: &mut egui::Ui, expectations: &mut Vec<Expectation>) {
            super::edit_expectations(
                ui,
                expectations,
                check::MAX_EXPECTATIONS,
                Err(Text::PlayChecksTypeObjectSave),
            );
        }
        let ctx = egui::Context::default();
        let mut expectations = vec![Expectation {
            select: Selection::Tick,
            comparison: Comparison::Equals {
                expected: StateValue::Number(2.),
                tolerance: None,
            },
        }];
        let click = |point, pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut shapes = frame(&ctx, vec![], |ui| edit_expectations(ui, &mut expectations));
        for (current, choice) in [
            ("Completed Tick", "Creator State"),
            ("Equals", "Numeric Range"),
            ("Numeric Range", "Equals"),
            ("Number", "Boolean"),
        ] {
            let point = text_rect(&shapes, current).center();
            frame(
                &ctx,
                vec![egui::Event::PointerMoved(point), click(point, true)],
                |ui| edit_expectations(ui, &mut expectations),
            );
            frame(&ctx, vec![click(point, false)], |ui| {
                edit_expectations(ui, &mut expectations)
            });
            shapes = frame(&ctx, vec![], |ui| edit_expectations(ui, &mut expectations));
            assert!(egui::Popup::is_any_open(&ctx));
            let point = text_rect(&shapes, choice).center();
            frame(
                &ctx,
                vec![egui::Event::PointerMoved(point), click(point, true)],
                |ui| edit_expectations(ui, &mut expectations),
            );
            frame(&ctx, vec![click(point, false)], |ui| {
                edit_expectations(ui, &mut expectations)
            });
            shapes = frame(&ctx, vec![], |ui| edit_expectations(ui, &mut expectations));
            assert!(
                !egui::Popup::is_any_open(&ctx),
                "selection {choice} must close its popup"
            );
        }
        assert!(matches!(
            expectations[0].comparison,
            Comparison::Equals {
                expected: StateValue::Bool(false),
                ..
            }
        ));
        let selector = text_rect(&shapes, "Creator State").center();
        frame(
            &ctx,
            vec![egui::Event::PointerMoved(selector), click(selector, true)],
            |ui| edit_expectations(ui, &mut expectations),
        );
        frame(&ctx, vec![click(selector, false)], |ui| {
            edit_expectations(ui, &mut expectations)
        });
        let shapes = frame(&ctx, vec![], |ui| edit_expectations(ui, &mut expectations));
        let choice = text_rect(&shapes, "Object Enabled").center();
        frame(
            &ctx,
            vec![egui::Event::PointerMoved(choice), click(choice, true)],
            |ui| edit_expectations(ui, &mut expectations),
        );
        frame(&ctx, vec![click(choice, false)], |ui| {
            edit_expectations(ui, &mut expectations)
        });
        assert!(matches!(
            expectations[0].select,
            Selection::ObjectEnabled { .. }
        ));
        assert!(matches!(
            expectations[0].comparison,
            Comparison::Equals {
                expected: StateValue::Bool(true),
                tolerance: None,
            }
        ));
        let ctx = egui::Context::default();
        let mut host = Host::default();
        host.new_play_check(None);
        host.draft.as_mut().unwrap().frames = vec![ActionFrame::default(); 120];
        host.open(None);
        host.latest_run = Some(Ok(1));
        let assertion = Expectation {
            select: Selection::Translation {
                object_id: "exact-gate-leaf".into(),
            },
            comparison: Comparison::Equals {
                expected: StateValue::Vec3([3.0, 0.0, 0.0]),
                tolerance: None,
            },
        };
        host.receipts.push_back(json!({"operation_id":"1","report":{
            "name":"Gate travel","status":"assertion_failed","completed_tick":2,"results":[
                {"index":0,"passed":true,"expectation":assertion,"actual":StateValue::Vec3([3.0,0.0,0.0])},
                {"index":1,"passed":false,"expectation":assertion,"actual":StateValue::Vec3([2.0,0.0,0.0]),
                    "tick":2,"world_position":[2.0,1.5,0.0]}
            ]}}));
        let actions = rot_scene::input::ActionMap::default();
        let paint_host = |host: &mut Host, events| {
            frame(&ctx, events, |_| {
                host.show(
                    &ctx,
                    None,
                    &actions,
                    |_| Err("Save the scene first.".into()),
                )
            })
        };
        for _ in 0..3 {
            paint_host(&mut host, vec![]);
        }
        let shapes = paint_host(&mut host, vec![]);
        let result = text_rect(&shapes, "Assertion failed");
        text_rect(&shapes, "Completed Tick 2");
        text_rect(&shapes, "Gate travel");
        text_rect(&shapes, "1 of 2 assertions passed");
        let failed = text_rect(&shapes, "Assertion 2 · Object Local Translation · Fail");
        let passed = text_rect(&shapes, "Assertion 1 · Object Local Translation · Pass");
        assert!(failed.min.y < passed.min.y);
        assert!(result.max.y < failed.min.y);
        text_rect(&shapes, "Expected  (3, 0, 0)");
        text_rect(&shapes, "Actual  (2, 0, 0)");
        // A failed row also says when it was checked and where the object was.
        text_rect(&shapes, "Tick  2");
        text_rect(&shapes, "World Position  (2, 1.5, 0)");
        text_rect(&shapes, "Run Saved Check");
        let has_text = |shapes: &[egui::epaint::ClippedShape], expected: &str| {
            shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text.contains(expected)))
        };
        assert!(!has_text(&shapes, "exact-gate-leaf"));
        assert!(!has_text(&shapes, "Check Name"));
        assert!(!has_text(&shapes, "Cancel Operation"));

        let edit = text_rect(&shapes, "Edit Check").center();
        paint_host(
            &mut host,
            vec![egui::Event::PointerMoved(edit), click(edit, true)],
        );
        paint_host(&mut host, vec![click(edit, false)]);
        let shapes = paint_host(&mut host, vec![]);
        text_rect(&shapes, "Check Name");
        text_rect(&shapes, "Input Frames (120)");
        text_rect(&shapes, "Assertions");
        text_rect(&shapes, "Capture Saved Scene");
        text_rect(&shapes, "Save Check");
        text_rect(&shapes, "Close");
        assert!(!has_text(&shapes, "1 of 2 assertions passed"));

        paint_host(
            &mut host,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!host.open);
        assert_eq!(host.draft.as_ref().unwrap().frames.len(), 120);
        host.open(None);
        assert!(host.page == Page::Results);
        assert_eq!(host.draft.as_ref().unwrap().frames.len(), 120);

        let (sender, receiver) = mpsc::sync_channel(1);
        host.latest_run = Some(Ok(2));
        host.active = Some(Job {
            id: 2,
            kind: "run",
            state: "running",
            dismissed: false,
            trial: false,
            path: PathBuf::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            receiver,
        });
        let pending = paint_host(&mut host, vec![]);
        text_rect(&pending, "Running Saved Check");
        text_rect(&pending, "Cancel Operation");
        assert!(!has_text(&pending, "Gate travel"));
        sender
            .send(Ok(Completion::Refused {
                status: "stale",
                diagnostic: "Changed resources; re-pin the case explicitly without replacing its expectations.".into(),
            }))
            .unwrap();
        host.poll();
        // Allow the modal to size the result after the short pending state.
        paint_host(&mut host, vec![]);
        paint_host(&mut host, vec![]);
        let stale = paint_host(&mut host, vec![]);
        text_rect(&stale, "Saved Check");
        text_rect(&stale, "Out of date");
        let detail = text_rect(&stale, "Changed resources;");
        let recovery = text_rect(&stale, Text::PlayChecksRefreshSaved.plain());
        assert!(detail.max.y <= recovery.min.y);
        assert!(!has_text(&stale, "Gate travel"));
        host.dialog_action(&ctx, None, DialogAction::Run, |_| {
            Err(Text::PlayChecksWaitForAssets.plain().into())
        });
        let failed = paint_host(&mut host, vec![]);
        text_rect(&failed, "Couldn’t Run the Saved Check");
        text_rect(&failed, Text::PlayChecksWaitForAssets.plain());
        assert!(!has_text(&failed, "Gate travel"));
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn play_checks_wait_for_the_initial_asset_snapshot_and_keep_the_saved_case() {
        let project = suite::tests::Project::new();
        project.scene(
            "room",
            Some("return {on_update = function(o) return o end}"),
        );
        project.check("room", 2, 2.0);
        let path = project.root.join("room.scene.json");
        let sidecar = check::sidecar_path(&path);
        let saved_case = std::fs::read(&sidecar).unwrap();
        let session = rot_scene::component_scene::ComponentSession::open(&path).unwrap();
        let mut editor = ComponentWorkspace::new(path.clone(), session);
        let ctx = egui::Context::default();
        assert!(editor.assets_loading());
        editor.play_checks.open(Some(path.clone()));
        let act = |editor: &mut ComponentWorkspace, action| {
            let mut host = std::mem::take(&mut editor.play_checks);
            host.dialog_action(&ctx, Some(&path), action, |needs_assets| {
                editor.check_snapshot(needs_assets)
            });
            editor.play_checks = host;
        };
        let guards = |editor: &ComponentWorkspace| {
            let (session, store) = editor.play_check_workspace();
            json!({
                "expected_session_token":"test-token",
                "expected_revision":session.revision().to_string(),
                "expected_asset_revision":asset_revision(store).to_string(),
            })
        };
        let wait = Text::PlayChecksWaitForAssets.plain();
        act(&mut editor, DialogAction::Run);
        assert_eq!(editor.play_checks.latest_run, Some(Err(wait.into())));
        let pending = guards(&editor);
        let mut stale = pending.clone();
        stale["expected_asset_revision"] = json!("1");
        assert_eq!(
            editor
                .component_play_check_command("test-token", "play_check_start", &stale)
                .unwrap_err()
                .0,
            "stale_asset_revision"
        );
        assert_eq!(
            editor
                .component_play_check_command("test-token", "play_check_start", &pending)
                .unwrap_err(),
            fail("play_check_unavailable", wait)
        );
        let inspected = editor
            .component_play_check_command("test-token", "play_check_inspect", &json!({}))
            .unwrap();
        assert_eq!(inspected["active"], Value::Null);
        assert_eq!(inspected["receipts"], json!([]));

        // Poll only the check worker so Reopen is exercised before any catalog
        // has been received, without relying on the relative worker timings.
        let finish_check = |host: &mut Host| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while host.active.is_some() {
                assert!(Instant::now() < deadline, "check worker did not finish");
                thread::sleep(Duration::from_millis(2));
                host.poll();
            }
        };
        act(&mut editor, DialogAction::Reopen);
        finish_check(&mut editor.play_checks);
        assert!(editor.assets_loading());
        assert_eq!(editor.play_checks.receipts.len(), 1);
        for action in [DialogAction::Capture, DialogAction::Save] {
            act(&mut editor, action);
            assert_eq!(editor.play_checks.edit_message, wait);
            assert!(editor.play_checks.active.is_none());
            assert_eq!(
                editor.play_checks.draft.as_ref().unwrap().encode().unwrap(),
                saved_case
            );
        }
        assert_eq!(std::fs::read(&sidecar).unwrap(), saved_case);

        let deadline = Instant::now() + Duration::from_secs(5);
        while editor.assets_loading() {
            assert!(Instant::now() < deadline, "project assets did not load");
            editor.poll_runtime(&ctx);
            thread::sleep(Duration::from_millis(2));
        }
        assert!(editor.play_check_workspace().1.is_some());
        let ready = guards(&editor);
        let run = editor
            .component_play_check_command("test-token", "play_check_start", &ready)
            .unwrap();
        finish_check(&mut editor.play_checks);
        let inspected = editor
            .component_play_check_command(
                "test-token",
                "play_check_inspect",
                &json!({"operation_id": run["operation_id"], "details": true}),
            )
            .unwrap();
        assert_eq!(inspected["report"]["status"], "passed", "{inspected}");
        assert_eq!(std::fs::read(&sidecar).unwrap(), saved_case);
    }

    /// The Game view's Language preview is for editor Play only: a Play
    /// Check runs as it would with Project Start.
    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn a_language_preview_does_not_reach_a_play_check() {
        let project = suite::tests::Project::new();
        std::fs::write(
            project.root.join("strings.csv"),
            "key,en,fr\nmenu.play,Play,Jouer\n",
        )
        .unwrap();
        project.scene(
            "room",
            Some(
                r#"return { on_update = function(_, _, _, host)
                    if host.locale.language() == "fr" then error("the preview reached the check") end
                end }"#,
            ),
        );
        project.check("room", 2, 2.0);
        let path = project.root.join("room.scene.json");
        let session = rot_scene::component_scene::ComponentSession::open(&path).unwrap();
        let mut editor = ComponentWorkspace::new(path.clone(), session);
        let ctx = egui::Context::default();
        assert_eq!(editor.preview_languages(), ["en", "fr"]);
        editor.set_preview_language(Some("fr".into()));
        let deadline = Instant::now() + Duration::from_secs(5);
        while editor.assets_loading() {
            assert!(Instant::now() < deadline, "project assets did not load");
            editor.poll_runtime(&ctx);
            thread::sleep(Duration::from_millis(2));
        }
        let (session, store) = editor.play_check_workspace();
        let guards = json!({
            "expected_session_token":"test-token",
            "expected_revision":session.revision().to_string(),
            "expected_asset_revision":asset_revision(store).to_string(),
        });
        let run = editor
            .component_play_check_command("test-token", "play_check_start", &guards)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while editor.play_checks.active.is_some() {
            assert!(Instant::now() < deadline, "check worker did not finish");
            thread::sleep(Duration::from_millis(2));
            editor.play_checks.poll();
        }
        let inspected = editor
            .component_play_check_command(
                "test-token",
                "play_check_inspect",
                &json!({"operation_id": run["operation_id"], "details": true}),
            )
            .unwrap();
        assert_eq!(inspected["report"]["status"], "passed", "{inspected}");
        assert_eq!(editor.preview_language(), Some("fr"));
    }

    #[test]
    fn dense_flat_check_uses_static_play_and_observes_the_last_object() {
        use rot_scene::component_scene::{ComponentScene, ComponentSession};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dense.scene.json");
        let mut scene =
            ComponentScene::from_legacy(&Session::new(rot_scene::Scene::demo()).unwrap()).unwrap();
        let template = scene.objects[0].clone();
        scene.objects = (0..640)
            .map(|index| {
                let mut object = template.clone();
                object.id = format!("crate-{index}");
                object.transform.translation = [index as f32, 0.0, 0.0];
                for component in &mut object.components {
                    component.id = format!("{}-{index}", component.id);
                }
                object
            })
            .collect();
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let run = |work| {
            execute(
                Snapshot {
                    saved: session.saved_pin().unwrap(),
                    path: path.clone(),
                    assets: None,
                    project: ProjectDirectory::capture(path.parent().unwrap()),
                },
                work,
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap()
        };
        let Completion::Captured(identity) = run(Work::Capture) else {
            panic!("expected capture")
        };
        let case = PlayCheck {
            scene_load: None,
            format: check::FORMAT.into(),
            version: check::VERSION,
            name: "Flat storage".into(),
            identity,
            frames: vec![ActionFrame::default(); 120],
            expectations: vec![Expectation {
                select: Selection::Translation {
                    object_id: "crate-639".into(),
                },
                comparison: Comparison::Equals {
                    expected: StateValue::Vec3([639.0, 0.0, 0.0]),
                    tolerance: None,
                },
            }],
        };
        assert!(matches!(
            run(Work::Save(Box::new(case), None)),
            Completion::Saved(..)
        ));
        let Completion::Ran(report) = run(Work::Run) else {
            panic!("expected report")
        };
        assert_eq!(report.status, check::Status::Passed);
        assert_eq!(report.completed_tick, 120);
    }

    #[test]
    fn saved_hierarchy_check_observes_button_animation_in_parent_local_space() {
        use rot_assets::fixtures::{animated_glb, AnimatedFixture};
        use rot_scene::component_scene::{AnimatorStart, ComponentScene, ComponentSession};

        let root = tempfile::tempdir().unwrap();
        let assets = root.path().join("Assets");
        std::fs::create_dir(&assets).unwrap();
        std::fs::write(
            assets.join("Gate.glb"),
            animated_glb(AnimatedFixture {
                mid_angle: 0.0,
                clip_name: "Slide",
                ..Default::default()
            }),
        )
        .unwrap();
        let (store, _) = rot_assets::AssetStore::open_project(root.path()).unwrap();
        let model = store.models().next().unwrap();
        let mut legacy = rot_scene::Scene::empty("gate");
        let mut leaf = rot_scene::Object::cube("gate-leaf", Some("Gate Leaf".into()));
        leaf.mesh = model.nodes["Rig/Arm"].mesh_id.clone();
        assert!(leaf.mesh.is_some());
        legacy.objects.push(leaf);
        legacy.hierarchy.groups.insert(
            "gate-root".into(),
            rot_scene::Group {
                name: Some("Gate".into()),
                transform: rot_scene::Transform {
                    translation: [10.0, 0.0, 0.0],
                    ..Default::default()
                },
            },
        );
        legacy
            .hierarchy
            .parents
            .insert("gate-leaf".into(), "gate-root".into());
        legacy.animations.insert(
            "gate-root".into(),
            rot_scene::AnimationBinding {
                clip: model.clips["Slide"].id.clone(),
                looping: false,
                targets: BTreeMap::from([("Rig/Arm".into(), "gate-leaf".into())]),
            },
        );
        let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        scene.actions = serde_json::from_value(json!({
            "open-gate":{"kind":{"type":"button","keys":["f"]}}
        }))
        .unwrap();
        let assembly = scene
            .objects
            .iter_mut()
            .find(|object| object.id == "gate-root")
            .unwrap();
        let Component::Animator { start_playback, .. } = &mut assembly.components[0].kind else {
            panic!("gate assembly has an Animator")
        };
        *start_playback = AnimatorStart::OnButtonPress {
            action_id: "open-gate".into(),
        };
        let path = root.path().join("gate.scene.json");
        crate::scene_editor::save_scene_in_project(&scene, &path);
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());

        let deadline = Instant::now() + Duration::from_secs(5);
        let ctx = egui::Context::default();
        while editor.play_check_workspace().1.is_none() {
            assert!(Instant::now() < deadline, "project assets did not load");
            editor.poll_runtime(&ctx);
            thread::sleep(Duration::from_millis(2));
        }
        let run = |work| {
            execute(
                editor.check_snapshot(true).unwrap(),
                work,
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap()
        };
        let Completion::Captured(identity) = run(Work::Capture) else {
            panic!("expected a captured identity")
        };
        let mut frames = vec![ActionFrame::default(); 61];
        let mut baseline = None;
        for (label, expected) in [("Idle", 0.0), ("Opened", 1.0)] {
            let case = PlayCheck {
                scene_load: None,
                format: check::FORMAT.into(),
                version: check::VERSION,
                name: label.into(),
                identity: identity.clone(),
                frames: frames.clone(),
                expectations: vec![Expectation {
                    select: Selection::Translation {
                        object_id: "gate-leaf".into(),
                    },
                    comparison: Comparison::Equals {
                        expected: StateValue::Vec3([expected, 0.0, 0.0]),
                        tolerance: Some(1.0e-5),
                    },
                }],
            };
            let Completion::Saved(_, bytes) = run(Work::Save(Box::new(case), baseline)) else {
                panic!("expected a saved check")
            };
            baseline = Some(bytes);
            let Completion::Ran(report) = run(Work::Run) else {
                panic!("expected a report")
            };
            assert_eq!(report.status, check::Status::Passed, "{report:?}");
            assert_eq!(report.completed_tick, 61);
            frames[0] = ActionFrame(BTreeMap::from([(
                "open-gate".into(),
                ActionValue::Button(ButtonState {
                    pressed: true,
                    held: true,
                    released: false,
                }),
            )]));
        }
        let (session, _) = editor.play_check_workspace();
        // The scene's actions were saved to the project, not the scene.
        let mut saved = scene.clone();
        saved.actions.clear();
        assert_eq!(session.scene(), &saved);
        assert!(!session.is_dirty());
    }

    #[test]
    fn component_check_replays_a_long_filtered_probe_and_detects_project_collision_edits() {
        use rot_scene::component_scene::{
            ComponentInstance, ComponentScene, ComponentSession, ScriptSourceKind,
        };
        use rot_scene::{
            physics_settings::PhysicsSettings, BehaviorBinding, BindingTarget, ColliderRole,
            ColliderShape,
        };

        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("probe.scene.json");
        let mut legacy = rot_scene::Scene::empty("probe");
        legacy.objects.push(rot_scene::Object::cube("probe", None));
        legacy.objects.push(rot_scene::Object::cube("floor", None));
        legacy
            .objects
            .push(rot_scene::Object::cube("complete", None));
        let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        let mut physics = PhysicsSettings::default();
        physics.set_layer_name(7, Some("Ground".into())).unwrap();
        scene.objects[2].enabled = false;
        scene.objects[1].transform.translation = [5.0, 0.0, 0.0];
        scene.objects[1].set_layer_assignment(physics.assignment(7).unwrap());
        scene.objects[1].components.push(ComponentInstance {
            id: "floor-collider".into(),
            enabled: true,
            kind: Component::Collider {
                role: ColliderRole::Blocker,
                offset: [0.0; 3],
                shape: ColliderShape::Box {
                    half_extents: [0.5; 3],
                },
                friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        });
        let assets = root.path().join("Assets");
        std::fs::create_dir(&assets).unwrap();
        std::fs::write(
            assets.join("probe.lua"),
            r#"return {on_update = function(o, p, dt, h)
                if h.frame() == 180 and h.raycast({0,0,0}, {1,0,0}, 10, {layers = {"Ground"}}) then
                    assert(h.find("complete")):set_enabled(true)
                end
                return o
            end}"#,
        )
        .unwrap();
        let (store, _) = rot_assets::AssetStore::open_project(root.path()).unwrap();
        let script = store.infos().next().unwrap().id.clone();
        let unprofiled_resources = component_check_assets(&scene, Some(&store))
            .unwrap()
            .assets
            .unwrap()
            .resource_identity()
            .unwrap();
        scene.objects[0].components.push(ComponentInstance {
            id: "probe-script".into(),
            enabled: true,
            kind: Component::Script {
                source_kind: Some(ScriptSourceKind::Asset),
                movement: Default::default(),
                binding: BehaviorBinding {
                    target: BindingTarget::Object("probe".into()),
                    source_id: script,
                    enabled: true,
                    properties: Default::default(),
                    commands: Default::default(),
                    state_defaults: Default::default(),
                },
            },
        });
        scene.save_new(&path).unwrap();
        let project = ProjectDirectory::capture(root.path()).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let deadline = Instant::now() + Duration::from_secs(5);
        let ctx = egui::Context::default();
        while editor.play_check_workspace().1.is_none() {
            assert!(Instant::now() < deadline, "project assets did not load");
            editor.poll_runtime(&ctx);
            thread::sleep(Duration::from_millis(2));
        }
        let run = |work| {
            execute(
                editor.check_snapshot(true).unwrap(),
                work,
                Arc::new(AtomicBool::new(false)),
            )
        };
        let capture = || {
            let Completion::Captured(identity) = run(Work::Capture).unwrap() else {
                panic!("expected capture");
            };
            identity
        };
        let default_identity = capture();
        assert_eq!(default_identity.resources_sha256, unprofiled_resources);

        project
            .observe()
            .unwrap()
            .replace_physics_settings(&PhysicsSettings::default(), physics.clone())
            .unwrap();
        let identity = capture();
        assert_eq!(default_identity.stale_fields(&identity), vec!["resources"]);
        let mut case = PlayCheck {
            scene_load: None,
            format: check::FORMAT.into(),
            version: check::VERSION,
            name: "Find Ground on tick 180".into(),
            identity,
            frames: vec![ActionFrame::default(); 180],
            expectations: vec![Expectation {
                select: Selection::ObjectEnabled {
                    object_id: "complete".into(),
                },
                comparison: Comparison::Equals {
                    expected: StateValue::Bool(true),
                    tolerance: None,
                },
            }],
        };
        let Completion::Saved(_, baseline) = run(Work::Save(Box::new(case.clone()), None)).unwrap()
        else {
            panic!("expected save");
        };
        let Completion::Ran(report) = run(Work::Run).unwrap() else {
            panic!("expected report");
        };
        assert_eq!(report.status, check::Status::Passed, "{report:?}");
        assert_eq!(report.completed_tick, 180);
        assert_eq!(report.results[0].actual, Some(StateValue::Bool(true)));
        assert!(!editor.play_check_workspace().0.scene().objects[2].enabled);

        let mut edited = physics.clone();
        edited.set_layer_name(7, Some("Walls".into())).unwrap();
        edited.set_layer_name(8, Some("Ground".into())).unwrap();
        project
            .observe()
            .unwrap()
            .replace_physics_settings(&physics, edited)
            .unwrap();
        assert!(matches!(
            run(Work::Run),
            Ok(Completion::Refused {
                status: "stale",
                ..
            })
        ));
        assert!(run(Work::Save(Box::new(case.clone()), Some(baseline.clone()))).is_err());
        assert_eq!(std::fs::read(check::sidecar_path(&path)).unwrap(), baseline);

        case.identity = capture();
        assert_eq!(
            report.identity.stale_fields(&case.identity),
            vec!["resources"]
        );
        assert!(matches!(
            run(Work::Save(Box::new(case), Some(baseline))).unwrap(),
            Completion::Saved(..)
        ));
        let Completion::Ran(report) = run(Work::Run).unwrap() else {
            panic!("expected report after re-pinning");
        };
        assert_eq!(report.status, check::Status::AssertionFailed, "{report:?}");
        assert_eq!(report.results[0].actual, Some(StateValue::Bool(false)));
    }

    #[test]
    fn component_check_pins_saved_document_and_file_lua_without_rewriting_expectations() {
        use rot_scene::component_scene::{
            ComponentInstance, ComponentScene, ComponentSession, ScriptSourceKind,
        };
        use rot_scene::{BehaviorBinding, BindingTarget};

        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("studio.scene.json");
        let lua = root.path().join("conveyor.lua");
        let write_lua = |speed| {
            std::fs::write(
            &lua,
            format!("return {{update=function(o,p,dt,h) o.translation[1]=o.translation[1]+{speed}*h.axis('drive'); return o end}}")
        ).unwrap()
        };
        write_lua(1);
        let mut store = rot_assets::AssetStore::open(root.path()).unwrap();
        store.import("conveyor", "conveyor.lua").unwrap();
        let mut scene =
            ComponentScene::from_legacy(&Session::new(rot_scene::Scene::demo()).unwrap()).unwrap();
        let owner = scene.objects[0].id.clone();
        scene.objects[0].transform.translation = [0.0; 3];
        scene.objects[0].components.push(ComponentInstance {
            id: "drive-script".into(),
            enabled: true,
            kind: Component::Script {
                source_kind: Some(ScriptSourceKind::Asset),
                movement: Default::default(),
                binding: BehaviorBinding {
                    target: BindingTarget::Object(owner.clone()),
                    source_id: "conveyor".into(),
                    enabled: true,
                    properties: Default::default(),
                    commands: Default::default(),
                    state_defaults: Default::default(),
                },
            },
        });
        let actions: rot_scene::input::ActionMap = serde_json::from_value(json!({
            "drive":{"kind":{"type":"axis1d","negative":["a"],"positive":["d"]}}
        }))
        .unwrap();
        rot_scene::input::write_project_actions(root.path(), &actions).unwrap();
        scene.save_new(&path).unwrap();
        let mut session = ComponentSession::open(&path).unwrap();
        let snapshot = |session: &ComponentSession, store: &rot_assets::AssetStore| Snapshot {
            saved: session.saved_pin().unwrap(),
            path: path.clone(),
            assets: Some(Arc::new(store.play_snapshot())),
            project: ProjectDirectory::capture(path.parent().unwrap()),
        };
        let run = |session: &ComponentSession, store: &rot_assets::AssetStore, work| {
            execute(
                snapshot(session, store),
                work,
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap()
        };
        let capture = |session: &ComponentSession, store: &rot_assets::AssetStore| {
            let Completion::Captured(identity) = run(session, store, Work::Capture) else {
                panic!("expected a captured identity");
            };
            identity
        };
        let mut case = PlayCheck {
            scene_load: None,
            format: check::FORMAT.into(),
            version: check::VERSION,
            name: "Drive 30 ticks".into(),
            identity: capture(&session, &store),
            frames: vec![
                ActionFrame(BTreeMap::from([(
                    "drive".into(),
                    ActionValue::Axis1d { value: 1.0 }
                )]));
                30
            ],
            expectations: vec![Expectation {
                select: Selection::Translation { object_id: owner },
                comparison: Comparison::Equals {
                    expected: StateValue::Vec3([30.0, 0.0, 0.0]),
                    tolerance: None,
                },
            }],
        };
        let initial_revision = session.revision();
        let initial_doc = std::fs::read(&path).unwrap();
        let Completion::Saved(_, baseline) =
            run(&session, &store, Work::Save(Box::new(case.clone()), None))
        else {
            panic!("expected a saved check");
        };
        let Completion::Ran(report) = run(&session, &store, Work::Run) else {
            panic!("expected a report")
        };
        assert_eq!(report.status, check::Status::Passed);
        assert_eq!(report.completed_tick, 30);
        assert_eq!(session.revision(), initial_revision);
        assert_eq!(std::fs::read(&path).unwrap(), initial_doc);

        // Any change to the project's Input Actions makes the check stale
        // and names the input map (P5B-194); putting it back clears it.
        let mut rebound = actions.clone();
        rebound.get_mut("drive").unwrap().label = Some("Drive".into());
        rot_scene::input::write_project_actions(root.path(), &rebound).unwrap();
        let Completion::Refused { status, diagnostic } = run(&session, &store, Work::Run) else {
            panic!("expected a stale check");
        };
        assert_eq!(status, "stale");
        assert!(diagnostic.contains("input map"), "{diagnostic}");
        rot_scene::input::write_project_actions(root.path(), &actions).unwrap();
        assert!(matches!(
            run(&session, &store, Work::Run),
            Completion::Ran(report) if report.status == check::Status::Passed
        ));

        write_lua(2);
        assert!(matches!(
            run(&session, &store, Work::Run),
            Completion::Refused {
                status: "stale",
                ..
            }
        ));
        store.refresh("conveyor").unwrap();
        assert!(matches!(
            run(&session, &store, Work::Run),
            Completion::Refused {
                status: "stale",
                ..
            }
        ));
        let next = capture(&session, &store);
        assert_eq!(case.identity.scene_sha256, next.scene_sha256);
        assert_ne!(case.identity.resources_sha256, next.resources_sha256);
        case.identity = next;
        assert!(matches!(
            run(&session, &store, Work::Save(Box::new(case), Some(baseline))),
            Completion::Saved(..)
        ));
        let Completion::Ran(report) = run(&session, &store, Work::Run) else {
            panic!("expected a report")
        };
        assert_eq!(report.status, check::Status::AssertionFailed);
        assert_eq!(
            report.results[0].actual,
            Some(StateValue::Vec3([60.0, 0.0, 0.0]))
        );

        let mut edited = session.scene().objects[0].clone();
        edited.name = "New Conveyor Label".into();
        session.put_object(session.revision(), edited).unwrap();
        assert!(session.saved_pin().is_none());
        session.save(&path).unwrap();
        assert!(matches!(
            execute(
                Snapshot {
                    saved: session.saved_pin().unwrap(),
                    path: path.clone(),
                    assets: Some(Arc::new(store.play_snapshot())),
                    project: ProjectDirectory::capture(path.parent().unwrap()),
                },
                Work::Run,
                Arc::new(AtomicBool::new(true))
            )
            .unwrap(),
            Completion::Refused {
                status: "cancelled",
                ..
            }
        ));
    }

    /// Reopen, Run, edit, Save Check, Run, through the dialog's own actions
    /// on a scratch copy of Rot Yard: the second Run reports the saved edit.
    #[test]
    fn the_first_run_after_save_check_runs_the_saved_check() {
        let sample =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-yard");
        let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let scratch = tempfile::Builder::new()
            .prefix("save-then-run-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        let project = scratch.path().join("Rot Yard");
        crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
        let path = project.join("lift.scene.json");
        let mut editor = ComponentWorkspace::new(
            path.clone(),
            rot_scene::component_scene::ComponentSession::open(&path).unwrap(),
        );
        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(20);
        while editor.play_check_workspace().1.is_none() {
            assert!(Instant::now() < deadline, "project assets did not load");
            editor.poll_runtime(&ctx);
            thread::sleep(Duration::from_millis(2));
        }
        editor.play_checks.open(Some(path.clone()));
        let act = |editor: &mut ComponentWorkspace, action| {
            let mut host = std::mem::take(&mut editor.play_checks);
            host.dialog_action(&ctx, Some(&path), action, |needs_assets| {
                editor.check_snapshot(needs_assets)
            });
            editor.play_checks = host;
            let deadline = Instant::now() + Duration::from_secs(60);
            while editor.play_checks.active.is_some() {
                assert!(Instant::now() < deadline, "the job did not finish");
                editor.poll_runtime(&ctx);
                thread::sleep(Duration::from_millis(2));
            }
            editor.play_checks.receipts.back().cloned().unwrap()
        };
        let status = |receipt: &Value| receipt["report"]["status"].clone();
        let first = act(&mut editor, DialogAction::Run);
        assert_eq!(status(&first), "passed", "{first}");
        let reopened = act(&mut editor, DialogAction::Reopen);
        assert_eq!(reopened["state"], "complete", "{reopened}");

        // Expect the gate somewhere it never goes, then save the check.
        let draft = editor.play_checks.draft.as_mut().unwrap();
        let original = draft.expectations[0].comparison.clone();
        draft.expectations[0].comparison = Comparison::Equals {
            expected: StateValue::Vec3([99.0, 99.0, 99.0]),
            tolerance: None,
        };
        let saved = act(&mut editor, DialogAction::Save);
        assert_eq!(saved["state"], "complete", "{saved}");
        let second = act(&mut editor, DialogAction::Run);
        assert_eq!(status(&second), "assertion_failed", "{second}");

        // Again the way a person clicks: put the passing expectation back,
        // Save Check, then Results and the drawn Run Saved Check button.
        let draft = editor.play_checks.draft.as_mut().unwrap();
        draft.expectations[0].comparison = original;
        let saved = act(&mut editor, DialogAction::Save);
        assert_eq!(saved["state"], "complete", "{saved}");
        editor.play_checks.page = Page::Results;
        let frame = |editor: &mut ComponentWorkspace, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| editor.component_play_checks_ui(ui.ctx()),
            );
            output.textures_delta.clear();
            output.shapes
        };
        // A new window lays itself out over the first frames.
        frame(&mut editor, Vec::new());
        frame(&mut editor, Vec::new());
        let shapes = frame(&mut editor, Vec::new());
        let texts: Vec<String> = shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        let run = shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "Run Saved Check" => {
                    Some(egui::Rect::from_min_size(text.pos, text.galley.size()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no Run Saved Check button in {texts:?}"));
        let button = |pressed| egui::Event::PointerButton {
            pos: run,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut editor,
            vec![egui::Event::PointerMoved(run), button(true)],
        );
        frame(&mut editor, vec![button(false)]);
        let deadline = Instant::now() + Duration::from_secs(60);
        while editor.play_checks.active.is_some() {
            assert!(Instant::now() < deadline, "the jobs did not finish");
            editor.poll_runtime(&ctx);
            thread::sleep(Duration::from_millis(2));
        }
        let Some(Ok(latest)) = editor.play_checks.latest_run else {
            panic!(
                "expected a run result, got {:?}",
                editor.play_checks.latest_run
            );
        };
        let shown = editor
            .play_checks
            .receipts
            .iter()
            .find(|receipt| decimal(&receipt["operation_id"]) == Some(latest))
            .cloned()
            .unwrap();
        assert_eq!(status(&shown), "passed", "the Results page shows {shown}");
    }
}
