//! Watch the open project's Assets tree without polling the filesystem.
#[cfg(target_os = "linux")]
use crate::behavior_files::LaunchSpec;
use crate::platform::watcher::{wake_channel, AssetWatcher, WakeReceiver, WakeSender};
use eframe::egui::Context;
use rot_assets::MATERIAL_EXTENSION;
use rot_assets::{AnimationClipFile, AssetStore, MaterialFile, PrefabFile, ProjectFileIssue};
use rot_assets::{AssetKind, AssetStatus};
#[cfg(target_os = "linux")]
use rustix::fd::OwnedFd;
#[cfg(target_os = "linux")]
use rustix::fs as at;
#[cfg(target_os = "linux")]
use rustix::io::Errno;
#[cfg(any(target_os = "linux", windows))]
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::io;
#[cfg(any(target_os = "linux", windows))]
use std::io::Read;
#[cfg(target_os = "linux")]
use std::io::Write;
#[cfg(target_os = "linux")]
use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    mpsc::{self, Receiver, SyncSender},
    Arc, Mutex,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod material_create;
#[cfg(windows)]
pub(super) use material_create::{ConfirmedMaterial, MaterialRequest, MaterialSubmission};
#[cfg(windows)]
mod move_windows;
#[cfg(windows)]
mod script_starter;
#[cfg(windows)]
mod windows_files;
#[cfg(windows)]
pub(super) use move_windows::MoveRequest;
#[cfg(windows)]
mod windows_import;
#[cfg(windows)]
pub(super) use script_starter::{CreatedScriptStarter, PreparedScriptStarter};
#[cfg(target_os = "linux")]
mod reviewed_source_write;

/// Animation Clip files, Timeline files, Material Function files, then
/// Physics Material files:
/// JSON files with a sidecar ID, carried in one list and told apart by
/// ending.
fn read_motion_files(store: &AssetStore) -> (Vec<AnimationClipFile>, Vec<ProjectFileIssue>) {
    let (mut files, mut issues) = store.read_project_animation_clips();
    let (timelines, timeline_issues) = store.read_project_timeline_files();
    files.extend(timelines);
    issues.extend(timeline_issues);
    let (functions, function_issues) = store.read_project_material_functions();
    files.extend(functions);
    issues.extend(function_issues);
    let (physics, physics_issues) = store.read_project_physics_materials();
    files.extend(physics);
    issues.extend(physics_issues);
    (files, issues)
}

pub(super) struct Snapshot {
    pub(super) store: AssetStore,
    pub(super) issues: Vec<ProjectFileIssue>,
    pub(super) warning: Option<String>,
    pub(super) folders: Vec<PathBuf>,
    #[cfg(windows)]
    pub(super) folder_ids: Arc<std::collections::BTreeMap<PathBuf, [u64; 3]>>,
    pub(super) prefabs: Vec<PrefabFile>,
    pub(super) materials: Vec<MaterialFile>,
    /// Animation Clip and Timeline files.
    pub(super) clips: Vec<AnimationClipFile>,
    pub(super) labels: AssetLabels,
}

/// Each labelled asset's labels, by asset ID.
pub(super) type AssetLabels = Arc<std::collections::BTreeMap<String, Vec<String>>>;

type Update = Result<Snapshot, String>;
type Mailbox = Arc<Mutex<Option<Update>>>;

#[cfg(any(target_os = "linux", windows))]
#[derive(Debug)]
pub(super) struct ImportResult {
    pub(super) errors: Vec<String>,
    pub(super) cancelled: bool,
    #[cfg(target_os = "linux")]
    pub(super) created_script: Option<(String, PathBuf)>,
    #[cfg(target_os = "linux")]
    pub(super) created_material: Option<(String, PathBuf)>,
    #[cfg(target_os = "linux")]
    /// The new terrain's mesh asset ID and file, once it has imported.
    pub(super) created_terrain: Option<(String, PathBuf)>,
    #[cfg(target_os = "linux")]
    /// The stroke a `SculptTerrain` wrote, for the shared Undo history.
    pub(super) terrain_stroke: Option<TerrainStroke>,
}

/// A `.terrain` file's bytes before and after one written stroke.
#[cfg(target_os = "linux")]
#[derive(Debug)]
pub(super) struct TerrainStroke {
    pub(super) source: PathBuf,
    pub(super) before: std::sync::Arc<[u8]>,
    pub(super) after: std::sync::Arc<[u8]>,
    /// What the step on Undo is called.
    pub(super) label: crate::strings::Text,
}

/// What Create Terrain may be told. Anything left out takes its default:
/// 64 by 64 units, 8 high, one sample per pixel up to the largest grid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct TerrainSettings {
    pub(super) size: Option<[f32; 2]>,
    pub(super) height: Option<f32>,
    pub(super) columns: Option<usize>,
    pub(super) rows: Option<usize>,
}

#[cfg(any(target_os = "linux", windows))]
struct ImportBatch {
    cancel: Arc<AtomicBool>,
    folder: PathBuf,
    files: Vec<PathBuf>,
    result: SyncSender<ImportResult>,
}

/// How far a batch of import edits is, for the status bar.
#[derive(Default)]
pub(super) struct ImportProgress {
    pub(super) done: AtomicUsize,
}

pub(super) struct ImportEditsFailure {
    pub(super) message: String,
    pub(super) cancelled: bool,
}

pub(super) type ImportEditsResult = Result<(), ImportEditsFailure>;

struct ImportEditsJob {
    edits: Vec<rot_assets::ImportEdit>,
    cancel: Arc<AtomicBool>,
    progress: Arc<ImportProgress>,
    result: SyncSender<ImportEditsResult>,
}

pub(super) struct PublishedAsset {
    pub(super) outcome: rot_assets::AssetOutcome,
    pub(super) warning: Option<String>,
}

type AssetResult = Result<PublishedAsset, String>;

pub(super) struct AssetWrite {
    pub(super) prepared: Receiver<()>,
    pub(super) publish: SyncSender<()>,
    pub(super) result: Receiver<AssetResult>,
}

struct AssetJob {
    deadline: Instant,
    request: rot_assets::AssetRequest,
    prepared: SyncSender<()>,
    publish: Receiver<()>,
    result: SyncSender<AssetResult>,
}

#[cfg(target_os = "linux")]
pub(super) enum FileAction {
    Reimport(PathBuf),
    InterpretRoughness(PathBuf),
    /// Import the image again as Linear Data, for a shader texture.
    InterpretData(PathBuf),
    /// Write a `.terrain` beside an image, with heights from its pixels, or
    /// without one a flat `Assets/Terrain.terrain` (then `Terrain 2`, ...).
    CreateTerrain {
        image: Option<PathBuf>,
        settings: TerrainSettings,
    },
    /// Apply a stroke of 1 to 256 brush stamps, in order, to a `.terrain`
    /// file with one write, and import the result. The result carries the
    /// bytes before and after, for one step on Edit > Undo.
    SculptTerrain {
        source: PathBuf,
        brushes: Vec<rot_assets::TerrainBrush>,
    },
    /// Level a `.terrain` along a line with one write, as a stroke is.
    LevelTerrain {
        source: PathBuf,
        path: rot_assets::TerrainPath,
    },
    /// Replace a `.vscript` with text that compiles, then reimport it.
    WriteVisualScript {
        source: PathBuf,
        expected_digest: String,
        text: String,
    },
    ClearFailedBaseColor {
        source: PathBuf,
        id: String,
    },
    Duplicate(PathBuf),
    Rename {
        source: PathBuf,
        stem: String,
    },
    Move {
        id: String,
        source: PathBuf,
        folder: PathBuf,
    },
    Trash(PathBuf),
    CreateFolder {
        parent: PathBuf,
        name: String,
    },
    CreateScript {
        parent: PathBuf,
        name: String,
        template: ScriptTemplate,
    },
    CreateMaterial {
        parent: PathBuf,
        name: String,
    },
    /// An empty Animation Clip file named `<name>.anim.json`.
    CreateAnimationClip {
        parent: PathBuf,
        name: String,
    },
    /// An empty Material Function file.
    CreateMaterialFunction {
        parent: PathBuf,
        name: String,
    },
    /// A Physics Material file with the plain Collider values.
    CreatePhysicsMaterial {
        parent: PathBuf,
        name: String,
    },
    /// A material file that takes everything from `instance_of`.
    CreateMaterialInstance {
        parent: PathBuf,
        name: String,
        instance_of: String,
    },
    RestoreMissingSource {
        id: String,
    },
    OpenScript {
        id: String,
        source: PathBuf,
        launch: LaunchSpec,
        diagnostic: Option<ScriptLocation>,
    },
}

#[cfg(target_os = "linux")]
pub(super) struct ScriptLocation {
    pub expected_hash: String,
    pub line: Option<u32>,
}

#[cfg(target_os = "linux")]
struct FileJob {
    action: FileAction,
    catalog: rot_assets::AssetStateIdentity,
    result: SyncSender<ImportResult>,
}

/// A source write admitted for this exact asset and catalog.
pub(super) struct VisualScriptWrite {
    pub(super) id: String,
    pub(super) source: String,
    pub(super) expected_digest: String,
    pub(super) text: String,
    pub(super) catalog: rot_assets::AssetStateIdentity,
}

pub(super) type VisualScriptResult = Result<(u64, String), (String, String)>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ReviewedScriptKind {
    Lua,
    VisualScript,
}

impl ReviewedScriptKind {
    pub(super) fn kind_name(self) -> &'static str {
        match self {
            Self::Lua => "Lua",
            Self::VisualScript => "Visual Script",
        }
    }
}

pub(super) struct ReviewedScriptWrite {
    pub(super) kind: ReviewedScriptKind,
    pub(super) id: String,
    pub(super) source: String,
    pub(super) expected_digest: String,
    pub(super) text: String,
    pub(super) catalog: rot_assets::AssetStateIdentity,
}

pub(super) type ReviewedScriptWriteResult = VisualScriptResult;

pub(super) struct PublishedReflection {
    pub(super) id: String,
    pub(super) source: String,
    pub(super) digest: String,
    pub(super) catalog: rot_assets::AssetStateIdentity,
}

type ReflectionResult = Result<PublishedReflection, (&'static str, String)>;

#[cfg(windows)]
pub(super) struct MaterialRollback {
    pub receipt: ConfirmedMaterial,
    pub error: (String, String),
}

enum Job {
    Refresh,
    #[cfg(any(target_os = "linux", windows))]
    ImportFiles(ImportBatch),
    #[cfg(target_os = "linux")]
    FileAction(FileJob),
    #[cfg(windows)]
    MoveAsset(Box<MoveRequest>, SyncSender<ImportResult>),
    AssetWrite(Box<AssetJob>),
    ImportEdits(ImportEditsJob),
    VisualScriptWrite(VisualScriptWrite, SyncSender<VisualScriptResult>),
    ReviewedScriptWrite(ReviewedScriptWrite, SyncSender<ReviewedScriptWriteResult>),
    #[cfg(windows)]
    CreateScriptStarter(PreparedScriptStarter, SyncSender<script_starter::Result>),
    #[cfg(windows)]
    CreateMaterial(Box<MaterialSubmission>, SyncSender<material_create::Result>),
    #[cfg(windows)]
    DiscardMaterial(Box<MaterialRollback>, SyncSender<material_create::Result>),
    PublishReflection {
        bytes: Vec<u8>,
        catalog: rot_assets::AssetStateIdentity,
        reply: SyncSender<ReflectionResult>,
        /// A lighting bake's texture rather than a probe panorama.
        lighting: bool,
    },
}

pub(super) struct ProjectAssets {
    // Both a wakeup for queued imports and a shutdown signal when dropped.
    signal: WakeSender,
    jobs: SyncSender<Job>,
    active: Arc<AtomicBool>,
    latest: Mailbox,
    worker: Option<JoinHandle<()>>,
    /// How many times `Editor/*.lua` changed on disk since the start.
    editor_changes: Arc<AtomicU64>,
}

impl ProjectAssets {
    pub(super) fn start(root: PathBuf, context: &Context) -> io::Result<Self> {
        let (signal, wake) = wake_channel()?;
        let (jobs, queued) = mpsc::sync_channel(1);
        let active = Arc::new(AtomicBool::new(true));
        let latest = Mailbox::default();
        let worker_active = active.clone();
        let worker_latest = latest.clone();
        let editor_changes = Arc::new(AtomicU64::new(0));
        let worker_editor_changes = editor_changes.clone();
        let ctx = context.clone();
        let worker = std::thread::Builder::new()
            .name("rot-project-assets".into())
            .spawn(move || {
                let mut send = |update| {
                    if worker_active.load(Ordering::Acquire) {
                        *worker_latest.lock().unwrap_or_else(|err| err.into_inner()) = Some(update);
                        ctx.request_repaint();
                    }
                };
                let editor = (&*worker_editor_changes, &ctx);
                if let Err(err) = run(&root, &wake, &worker_active, &queued, editor, &mut send) {
                    send(Err(err));
                }
            })?;
        Ok(Self {
            signal,
            jobs,
            active,
            latest,
            worker: Some(worker),
            editor_changes,
        })
    }

    /// How many times a script in `Editor/` changed on disk. Each change
    /// also repaints the editor, which compares this count.
    pub(super) fn editor_script_changes(&self) -> u64 {
        self.editor_changes.load(Ordering::Acquire)
    }

    pub(super) fn refresh(&self) -> Result<(), String> {
        self.submit(Job::Refresh)
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn import_files(
        &self,
        folder: PathBuf,
        files: Vec<PathBuf>,
        cancel: Arc<AtomicBool>,
    ) -> Result<Receiver<ImportResult>, String> {
        let (result, reply) = mpsc::sync_channel(1);
        self.submit(Job::ImportFiles(ImportBatch {
            cancel,
            folder,
            files,
            result,
        }))?;
        Ok(reply)
    }

    /// Change many sidecars as one, then import each changed file again.
    /// A cancel or a failure leaves every file as it was.
    pub(super) fn edit_imports(
        &self,
        edits: Vec<rot_assets::ImportEdit>,
        cancel: Arc<AtomicBool>,
        progress: Arc<ImportProgress>,
    ) -> Result<Receiver<ImportEditsResult>, String> {
        let (result, reply) = mpsc::sync_channel(1);
        self.submit(Job::ImportEdits(ImportEditsJob {
            edits,
            cancel,
            progress,
            result,
        }))?;
        Ok(reply)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn file_action(
        &self,
        action: FileAction,
        catalog: rot_assets::AssetStateIdentity,
    ) -> Result<Receiver<ImportResult>, String> {
        let (result, reply) = mpsc::sync_channel(1);
        self.submit(Job::FileAction(FileJob {
            action,
            catalog,
            result,
        }))?;
        Ok(reply)
    }

    #[cfg(windows)]
    pub(super) fn move_to_folder(
        &self,
        request: MoveRequest,
    ) -> Result<Receiver<ImportResult>, String> {
        let (result, reply) = mpsc::sync_channel(1);
        self.submit(Job::MoveAsset(Box::new(request), result))?;
        Ok(reply)
    }

    pub(super) fn write_asset(
        &self,
        request: rot_assets::AssetRequest,
        deadline: Instant,
    ) -> Result<AssetWrite, String> {
        let (prepared, ready) = mpsc::sync_channel(1);
        let (authorize, publish) = mpsc::sync_channel(1);
        let (result, reply) = mpsc::sync_channel(1);
        self.submit(Job::AssetWrite(Box::new(AssetJob {
            deadline,
            request,
            prepared,
            publish,
            result,
        })))?;
        Ok(AssetWrite {
            prepared: ready,
            publish: authorize,
            result: reply,
        })
    }

    pub(super) fn write_visual_script(
        &self,
        request: VisualScriptWrite,
    ) -> Result<Receiver<VisualScriptResult>, String> {
        let (result, reply) = mpsc::sync_channel(1);
        self.submit(Job::VisualScriptWrite(request, result))?;
        Ok(reply)
    }

    pub(super) fn write_reviewed_script(
        &self,
        request: ReviewedScriptWrite,
    ) -> Result<Receiver<ReviewedScriptWriteResult>, String> {
        let (result, reply) = mpsc::sync_channel(1);
        self.submit(Job::ReviewedScriptWrite(request, result))?;
        Ok(reply)
    }

    #[cfg(windows)]
    pub(super) fn prepare_script_starter(
        &self,
        store: &AssetStore,
        parent: PathBuf,
        name: String,
        template: ScriptTemplate,
    ) -> Result<PreparedScriptStarter, (String, String)> {
        if !self.active.load(Ordering::Acquire) {
            return Err((
                "assets_unavailable".into(),
                "The project asset worker is unavailable.".into(),
            ));
        }
        script_starter::prepare(store, &parent, &name, template)
    }

    #[cfg(windows)]
    pub(super) fn create_script_starter(
        &self,
        prepared: PreparedScriptStarter,
    ) -> Result<Receiver<script_starter::Result>, String> {
        let (result, reply) = mpsc::sync_channel(1);
        self.submit(Job::CreateScriptStarter(prepared, result))?;
        Ok(reply)
    }

    #[cfg(windows)]
    pub(super) fn create_material(
        &self,
        submission: MaterialSubmission,
    ) -> Result<Receiver<material_create::Result>, String> {
        let (result, reply) = mpsc::sync_channel(1);
        self.submit(Job::CreateMaterial(Box::new(submission), result))?;
        Ok(reply)
    }

    #[cfg(windows)]
    pub(super) fn discard_material(
        &self,
        rollback: Box<MaterialRollback>,
    ) -> Result<Receiver<material_create::Result>, Box<MaterialRollback>> {
        let (result, reply) = mpsc::sync_channel(1);
        match self.jobs.try_send(Job::DiscardMaterial(rollback, result)) {
            Ok(()) => {
                let _ = self.signal.signal();
            }
            Err(mpsc::TrySendError::Full(Job::DiscardMaterial(rollback, _))) => {
                return Err(rollback)
            }
            Err(mpsc::TrySendError::Disconnected(Job::DiscardMaterial(rollback, result))) => {
                // Even in worker shutdown, keep filesystem cleanup off the editor thread.
                let _ = std::thread::Builder::new()
                    .name("rot-discard-material".into())
                    .spawn(move || {
                        let MaterialRollback { receipt, error } = *rollback;
                        drop(receipt);
                        let _ = result.try_send(Err(error));
                    });
            }
            Err(_) => unreachable!("try_send returns the submitted discard job"),
        }
        Ok(reply)
    }

    pub(super) fn publish_reflection(
        &self,
        bytes: Vec<u8>,
        catalog: rot_assets::AssetStateIdentity,
    ) -> Result<Receiver<ReflectionResult>, String> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.submit(Job::PublishReflection {
            bytes,
            catalog,
            reply,
            lighting: false,
        })?;
        Ok(receiver)
    }

    /// Publish a lighting bake's HDR to `Assets/BakedLighting` the way a
    /// probe panorama publishes, and confirm its imported texture.
    pub(super) fn publish_baked_lighting(
        &self,
        bytes: Vec<u8>,
        catalog: rot_assets::AssetStateIdentity,
    ) -> Result<Receiver<ReflectionResult>, String> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.submit(Job::PublishReflection {
            bytes,
            catalog,
            reply,
            lighting: true,
        })?;
        Ok(receiver)
    }

    fn submit(&self, job: Job) -> Result<(), String> {
        self.jobs.try_send(job).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => "Another asset operation is waiting.",
            mpsc::TrySendError::Disconnected(_) => "The project asset worker is unavailable.",
        })?;
        self.signal.signal().map_err(|error| error.to_string())
    }

    pub(super) fn take_update(&self) -> Option<Update> {
        self.latest
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .take()
    }
}

impl Drop for ProjectAssets {
    fn drop(&mut self) {
        self.stop();
    }
}

impl ProjectAssets {
    fn stop(&mut self) {
        self.active.store(false, Ordering::Release);
        let _ = self.signal.signal();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// What the asset store says of a batch stopped between files.
const CANCELLED: &str = "Cancelled.";

/// Write every sidecar of a batch, then import the changed files one at a
/// time. A cancel or a failed import puts every sidecar back.
fn apply_import_edits(
    store: &mut AssetStore,
    job: &ImportEditsJob,
    keep: &(dyn Fn() -> bool + Sync),
    context: &Context,
) -> ImportEditsResult {
    let failed = |message: String| ImportEditsFailure {
        // A file that could not be put back is a failure to report.
        cancelled: message == CANCELLED,
        message,
    };
    let published = store
        .publish_import_edits(&job.edits, keep)
        .map_err(|error| failed(error.to_string()))?;
    // A label is not an import setting.
    if job
        .edits
        .iter()
        .all(|edit| matches!(edit.after, rot_assets::ImportValue::Labels(_)))
    {
        return Ok(());
    }
    for (index, source) in published.sources().enumerate() {
        let imported = if keep() {
            store
                .reimport_project_source(source, keep)
                .map_err(|error| error.to_string())
        } else {
            Err(CANCELLED.to_owned())
        };
        if let Err(mut message) = imported {
            if let Err(error) = store.restore_import_edits(&published) {
                message = format!("{message} {error}");
            }
            return Err(failed(message));
        }
        job.progress.done.store(index + 1, Ordering::Release);
        context.request_repaint();
    }
    Ok(())
}

/// Wait for changes under Assets. Changes to editor scripts are counted
/// for the editor, which reloads them; they are not asset changes.
fn wait(
    watcher: &mut AssetWatcher,
    wake: &WakeReceiver,
    editor_changes: &AtomicU64,
    context: &Context,
) -> Result<Option<BTreeSet<PathBuf>>, String> {
    let changed = watcher.wait(wake).map_err(|err| err.to_string())?;
    let events = watcher.take_editor_events();
    if events > 0 {
        editor_changes.fetch_add(events as u64, Ordering::AcqRel);
        context.request_repaint();
    }
    Ok(changed)
}

fn run(
    root: &Path,
    wake: &WakeReceiver,
    active: &AtomicBool,
    queued: &Receiver<Job>,
    (editor_changes, _context): (&AtomicU64, &Context),
    send: &mut impl FnMut(Update),
) -> Result<(), String> {
    let root = fs::canonicalize(root).map_err(|err| err.to_string())?;
    #[cfg(target_os = "linux")]
    let held_root = fs::File::open(&root).map_err(|err| err.to_string())?;
    #[cfg(target_os = "linux")]
    let metadata = held_root.metadata().map_err(|err| err.to_string())?;
    #[cfg(target_os = "linux")]
    let same_root = || {
        fs::symlink_metadata(&root).is_ok_and(|current| {
            current.is_dir() && current.ino() == metadata.ino() && current.dev() == metadata.dev()
        })
    };
    #[cfg(windows)]
    let project = super::project_startup::ProjectDirectory::capture(&root)?;
    #[cfg(windows)]
    let same_root = || project.verify().is_ok();
    let watcher = AssetWatcher::new(&root, wake);
    let attached = || active.load(Ordering::Acquire);
    let active = || attached() && same_root();
    let mut store = AssetStore::open(&root).map_err(|err| err.to_string())?;
    let mut paths = BTreeSet::new();
    let mut delivered = None;
    let mut labels = AssetLabels::default();
    let mut delivered_labels = AssetLabels::default();
    #[cfg(windows)]
    let mut delivered_folders = Arc::default();
    let mut watcher = match watcher {
        Ok(watcher) => watcher,
        Err(error) => {
            let mut issues = store.reconcile_project_files(&paths, active);
            let (prefabs, prefab_issues) = store.read_project_prefabs();
            issues.extend(prefab_issues);
            let (materials, material_issues) = store.read_project_materials();
            issues.extend(material_issues);
            let (clips, clip_issues) = read_motion_files(&store);
            issues.extend(clip_issues);
            let labels = Arc::new(store.read_project_labels());
            let warning = Some(format!("Couldn't watch Assets: {error}"));
            send(Ok(Snapshot {
                store,
                issues,
                warning,
                folders: Vec::new(),
                #[cfg(windows)]
                folder_ids: Arc::default(),
                prefabs,
                materials,
                clips,
                labels,
            }));
            return Ok(());
        }
    };
    while active() {
        let mut warning = None;
        if paths.remove(Path::new(".rot-assets.json"))
            && store.with_current_catalog(|| Ok(())).is_err()
        {
            match AssetStore::open(&root) {
                Ok(current) if current.revision() > store.revision() => {
                    store = current;
                    paths.insert(PathBuf::from("Assets"));
                }
                _ => {
                    warning = Some(
                        "The asset catalog changed externally. Reopen the project to reload it."
                            .into(),
                    )
                }
            }
        }
        let mut import = None;
        #[cfg(windows)]
        let mut import_destination = None;
        let mut asset_write = None;
        let mut visual_script_write = None;
        let mut reviewed_source_write = None;
        #[cfg(windows)]
        let mut script_starter = None;
        #[cfg(windows)]
        let mut material_publication = None;
        #[cfg(windows)]
        let mut material_result = None;
        let mut reflection_write = None;
        let mut import_edits = None;
        let mut reimport = None;
        let mut moved = None;
        #[cfg(target_os = "linux")]
        let mut restored = None;
        #[cfg(target_os = "linux")]
        let mut created_script = None;
        #[cfg(target_os = "linux")]
        let mut created_material = None;
        #[cfg(target_os = "linux")]
        let mut created_terrain = None;
        #[cfg(target_os = "linux")]
        let mut terrain_stroke = None;
        let mut import_cancelled = false;
        match queued.try_recv() {
            Ok(Job::Refresh) => {
                paths.insert(PathBuf::from("Assets"));
            }
            Ok(Job::ImportFiles(batch)) => {
                let copying = || attached() && !batch.cancel.load(Ordering::Acquire);
                let keep_copying = || copying() && same_root();
                #[cfg(target_os = "linux")]
                let failures = import_files(&batch.files, &mut paths, keep_copying, |file| {
                    copy_source(&root, &held_root, &batch.folder, file, false, keep_copying)
                });
                #[cfg(windows)]
                let failures = if keep_copying() {
                    match windows_import::ImportDestination::open(
                        &root,
                        &batch.folder,
                        |held_root| {
                            copying()
                                && project.conversation_identity().is_ok_and(|project_id| {
                                    crate::platform::file_identity::Identity::from_file(held_root)
                                        .is_ok_and(|held_id| {
                                            held_id.volume_and_file_id() == project_id
                                        })
                                })
                        },
                    ) {
                        Ok(destination) => {
                            let destination = import_destination.insert(destination);
                            import_files(&batch.files, &mut paths, copying, |file| {
                                destination.copy(&store, file, copying)
                            })
                        }
                        Err(error) if copying() => vec![error],
                        Err(_) => Vec::new(),
                    }
                } else {
                    Vec::new()
                };
                import_cancelled = batch.cancel.load(Ordering::Acquire);
                import = Some((batch.result, failures));
            }
            #[cfg(windows)]
            Ok(Job::MoveAsset(request, result)) => {
                // Rescan both names even on failure. A second rename may have failed
                // after settings were placed or another process changed a path.
                paths.insert(request.source.clone());
                if let Some(leaf) = request.source.file_name() {
                    paths.insert(request.folder.join(leaf));
                }
                let mut failures = Vec::new();
                match request.publish(&project, &store, active) {
                    Ok(receipt) => moved = Some(receipt),
                    Err(error) => failures.push(error),
                }
                import = Some((result, failures));
            }
            #[cfg(target_os = "linux")]
            Ok(Job::FileAction(job)) => {
                let script_template = match &job.action {
                    FileAction::CreateScript { template, .. } => Some(*template),
                    _ => None,
                };
                let is_create_material = matches!(
                    &job.action,
                    FileAction::CreateMaterial { .. } | FileAction::CreateMaterialInstance { .. }
                );
                let is_create_terrain = matches!(&job.action, FileAction::CreateTerrain { .. });
                let is_launch = matches!(&job.action, FileAction::OpenScript { .. });
                let explicit_reimport = matches!(
                    &job.action,
                    FileAction::Reimport(_)
                        | FileAction::SculptTerrain { .. }
                        | FileAction::LevelTerrain { .. }
                        | FileAction::WriteVisualScript { .. }
                );
                let move_source = match &job.action {
                    FileAction::Move { id, source, .. } => {
                        let hash = store
                            .asset_info(id)
                            .and_then(|info| info.hash.clone())
                            .or_else(|| store.model(id).map(|model| model.hash.clone()));
                        Some((id.clone(), source.clone(), hash))
                    }
                    _ => None,
                };
                let restore_id = match &job.action {
                    FileAction::RestoreMissingSource { id } => store
                        .asset_info(id)
                        .map(|info| (id.clone(), info.hash.clone())),
                    _ => None,
                };
                let outcome = if store.matches_identity(&job.catalog) && active() {
                    file_action(
                        &mut store,
                        &held_root,
                        &mut watcher,
                        &mut terrain_stroke,
                        job.action,
                        active,
                    )
                } else {
                    Err("The project or asset catalog changed. Try again.".into())
                };
                let failures = match outcome {
                    Ok(path) => {
                        if explicit_reimport {
                            reimport = Some(path.clone());
                        }
                        if let Some((id, source, hash)) = move_source {
                            paths.insert(source);
                            moved = Some((id, path.clone(), hash));
                        }
                        if let Some((id, hash)) = restore_id {
                            restored = Some((id, path.clone(), hash));
                        }
                        if let Some(template) = script_template {
                            created_script = Some((path.clone(), template));
                        }
                        if is_create_material {
                            created_material = Some(path.clone());
                        }
                        if is_create_terrain {
                            created_terrain = Some(path.clone());
                        }
                        if !is_launch {
                            paths.insert(path);
                        }
                        Vec::new()
                    }
                    Err(error) => vec![error],
                };
                import = Some((job.result, failures));
            }
            Ok(Job::VisualScriptWrite(job, result)) => {
                let outcome = publish_visual_script(&store, &job, active);
                if outcome.is_ok() {
                    let path = PathBuf::from(&job.source);
                    paths.insert(path.clone());
                    reimport = Some(path);
                }
                visual_script_write = Some((result, job, outcome));
            }
            Ok(Job::ReviewedScriptWrite(job, result)) => {
                #[cfg(target_os = "linux")]
                let outcome = reviewed_source_write::publish(&store, &held_root, &job, active);
                #[cfg(windows)]
                let outcome = publish_reviewed_source(&store, &job, active);
                if outcome.is_ok() {
                    let path = PathBuf::from(&job.source);
                    paths.insert(path.clone());
                    reimport = Some(path);
                }
                reviewed_source_write = Some((result, job, outcome));
            }
            #[cfg(windows)]
            Ok(Job::CreateScriptStarter(job, result)) => {
                if !paths.is_empty() {
                    store.reconcile_project_files(&paths, active);
                }
                let outcome = script_starter::publish(&store, job, active, |held_id| {
                    project
                        .conversation_identity()
                        .is_ok_and(|project_id| held_id == project_id)
                });
                if let Ok(published) = &outcome {
                    let path = PathBuf::from(&published.source);
                    paths.insert(path.clone());
                    reimport = Some(path);
                }
                script_starter = Some((result, outcome));
            }
            #[cfg(windows)]
            Ok(Job::DiscardMaterial(rollback, result)) => {
                let MaterialRollback { receipt, error } = *rollback;
                drop(receipt);
                paths.insert(PathBuf::from("Assets"));
                if let Err(issue) = watcher.refresh_asset_folders() {
                    warning = Some(issue.to_string());
                }
                material_result = Some((result, Err(error)));
            }
            #[cfg(windows)]
            Ok(Job::CreateMaterial(job, result)) => {
                if !paths.is_empty() {
                    store.reconcile_project_files(&paths, active);
                }
                let new_root = job.request.create_assets && job.folder_id.is_none();
                let outcome =
                    material_create::publish_submission(&store, *job, active, |held_id| {
                        project
                            .conversation_identity()
                            .is_ok_and(|id| held_id == id)
                    })
                    .and_then(|published| {
                        if new_root {
                            watcher.refresh_asset_folders().map_err(|error| {
                                ("assets_unavailable".into(), error.to_string())
                            })?;
                        }
                        Ok(published)
                    });
                match outcome {
                    Ok(published) => {
                        paths.insert(PathBuf::from(&published.file.source));
                        material_publication = Some((result, published));
                    }
                    Err(error) => material_result = Some((result, Err(error))),
                }
            }
            Ok(Job::PublishReflection {
                bytes,
                catalog,
                reply,
                lighting,
            }) => {
                // A queued disk event may have arrived while the GPU was busy.
                // Reconcile it before trusting the pinned accepted inputs.
                if !paths.is_empty() {
                    store.reconcile_project_files_with_reimport(&paths, None, active);
                }
                let outcome = if store.matches_identity(&catalog) {
                    if lighting {
                        store.publish_baked_lighting(&bytes, active)
                    } else {
                        store.publish_probe_panorama(&bytes, active)
                    }
                    .map_err(|error| ("asset_error", error.to_string()))
                } else {
                    Err((
                        "stale_asset_revision",
                        "Project assets changed during the bake. Bake again.".into(),
                    ))
                };
                if let Ok(source) = &outcome {
                    paths.clear();
                    paths.insert(PathBuf::from(&source.source));
                }
                reflection_write = Some((reply, outcome));
            }
            Ok(Job::ImportEdits(job)) => {
                let keep = || active() && !job.cancel.load(Ordering::Acquire);
                let outcome = apply_import_edits(&mut store, &job, &keep, _context);
                // One scan for the whole batch: it confirms the new files, or
                // imports the old settings again after a cancel.
                paths.extend(job.edits.iter().map(|edit| PathBuf::from(&edit.source)));
                import_edits = Some((job.result, outcome));
            }
            Ok(Job::AssetWrite(job)) => {
                let outcome = finish_asset_write(
                    &mut store,
                    _context,
                    active,
                    &job.prepared,
                    &job.publish,
                    job.request,
                    job.deadline,
                );
                asset_write = Some((job.result, outcome));
            }
            Err(_) => {}
        }
        let operation_pending = asset_write.is_some()
            || visual_script_write.is_some()
            || reviewed_source_write.is_some()
            || reflection_write.is_some()
            || import_edits.is_some()
            || import.is_some();
        #[cfg(windows)]
        let operation_pending =
            operation_pending || script_starter.is_some() || material_result.is_some();
        if paths.is_empty() && delivered.is_some() && warning.is_none() && !operation_pending {
            let Some(changed) = wait(&mut watcher, wake, editor_changes, _context)? else {
                break;
            };
            paths = changed;
            continue;
        }
        let write_succeeded = asset_write
            .as_ref()
            .is_some_and(|(_, outcome)| outcome.is_ok());
        let (issues, prefabs, materials, clips): (
            Vec<ProjectFileIssue>,
            Vec<PrefabFile>,
            Vec<MaterialFile>,
            Vec<AnimationClipFile>,
        ) = if !paths.is_empty() || delivered.is_none() || write_succeeded {
            let mut issues =
                store.reconcile_project_files_with_reimport(&paths, reimport.as_deref(), active);
            let (prefabs, prefab_issues) = store.read_project_prefabs();
            issues.extend(prefab_issues);
            let (clips, clip_issues) = read_motion_files(&store);
            issues.extend(clip_issues);
            let (materials, material_issues) = store.read_project_materials();
            #[cfg(windows)]
            let (materials, material_issues) =
                if let Some((reply, published)) = material_publication {
                    let result = published.confirm(&store, &materials, active);
                    let accepted = result.is_ok();
                    material_result = Some((reply, result));
                    if accepted {
                        (materials, material_issues)
                    } else {
                        // Confirmation dropped the held publication. Read again
                        // before exposing the catalog to the Assets browser.
                        store.read_project_materials()
                    }
                } else {
                    (materials, material_issues)
                };
            issues.extend(material_issues);
            labels = Arc::new(store.read_project_labels());
            (issues, prefabs, materials, clips)
        } else {
            delivered.as_ref().map_or_else(
                || (Vec::new(), Vec::new(), Vec::new(), Vec::new()),
                |(_, issues, _, _, prefabs, materials, clips): &(
                    _,
                    Vec<ProjectFileIssue>,
                    _,
                    _,
                    Vec<PrefabFile>,
                    Vec<MaterialFile>,
                    Vec<AnimationClipFile>,
                )| {
                    (
                        issues.clone(),
                        prefabs.clone(),
                        materials.clone(),
                        clips.clone(),
                    )
                },
            )
        };
        let write_warning = asset_write.as_ref().and_then(|(_, result)| {
            let source = match result.as_ref().ok()? {
                rot_assets::AssetOutcome::Asset(info) => &info.source,
                rot_assets::AssetOutcome::Model(model) => &model.source,
            };
            issues
                .iter()
                .find(|issue| &issue.path == source)
                .map(ToString::to_string)
        });
        let state = store.state_identity();
        let folders = watcher.folders();
        #[cfg(windows)]
        let folder_ids = watcher.folder_ids();
        #[cfg(windows)]
        let folders_replaced = folder_ids != delivered_folders;
        #[cfg(not(windows))]
        let folders_replaced = false;
        #[cfg(windows)]
        let move_failure =
            moved.and_then(|receipt| receipt.confirm(&store, &prefabs, &materials, &clips).err());
        #[cfg(target_os = "linux")]
        let moved = moved.map(|(id, path, hash)| {
            let matches = |key: &str, source: &str| key == id && Path::new(source) == path;
            let authored = materials.iter().any(|item| matches(&item.id, &item.source))
                || clips.iter().any(|item| matches(&item.id, &item.source))
                || prefabs.iter().any(|item| matches(&item.id, &item.source));
            (id, path, hash, authored)
        });
        let labels_changed = labels != delivered_labels;
        if labels_changed
            || delivered.as_ref().is_none_or(
                |(
                    previous,
                    previous_issues,
                    previous_warning,
                    previous_folders,
                    previous_prefabs,
                    previous_materials,
                    previous_clips,
                )| {
                    previous != &state
                        || previous_issues != &issues
                        || previous_warning != &warning
                        || folders_replaced
                        || previous_folders != &folders
                        || previous_prefabs != &prefabs
                        || previous_materials != &materials
                        || previous_clips != &clips
                },
            )
        {
            send(Ok(Snapshot {
                store: store.project_snapshot(),
                issues: issues.clone(),
                warning: warning.clone(),
                folders: folders.clone(),
                #[cfg(windows)]
                folder_ids: folder_ids.clone(),
                prefabs: prefabs.clone(),
                materials: materials.clone(),
                clips: clips.clone(),
                labels: labels.clone(),
            }));
            delivered_labels = labels.clone();
            #[cfg(windows)]
            {
                delivered_folders = folder_ids;
            }
            delivered = Some((
                state,
                issues,
                warning,
                folders,
                prefabs,
                materials.clone(),
                clips,
            ));
        }
        if let Some((result, failures)) = import {
            #[cfg(windows)]
            drop(import_destination);
            let mut failures = failures;
            #[cfg(windows)]
            failures.extend(move_failure);
            #[cfg(target_os = "linux")]
            if let Some((id, path, hash, authored)) = moved {
                // An authored file has to be visible under the selected ID,
                // even when a file already exists at the expected path.
                let confirmed = if store.asset_info(&id).is_some() {
                    store.asset_info(&id).is_some_and(|info| {
                        Path::new(&info.source) == path
                            && info.status == AssetStatus::Ready
                            && info.hash == hash
                    })
                } else if let Some(model) = store.model(&id) {
                    Path::new(&model.source) == path && Some(&model.hash) == hash.as_ref()
                } else {
                    authored
                };
                if !confirmed {
                    failures.push(format!(
                        "Files moved to {}, but the catalog could not confirm asset {id}. Check Assets.",
                        path.display()
                    ));
                }
            }
            #[cfg(target_os = "linux")]
            if let Some((id, path, hash)) = restored {
                if !store.asset_info(&id).is_some_and(|info| {
                    Path::new(&info.source) == path
                        && info.status == AssetStatus::Ready
                        && info.hash == hash
                }) {
                    failures.push(format!(
                        "Published {}, but Assets could not confirm the restored source. Check its import status.",
                        path.display()
                    ));
                }
            }
            #[cfg(target_os = "linux")]
            let created_script = created_script.and_then(|(path, template)| {
                let expected = template.imported_text();
                let ready = store.infos().find(|info| {
                    info.kind == AssetKind::Script
                        && Path::new(&info.source) == path
                        && info.status == AssetStatus::Ready
                        && store.script(&info.id) == Some(expected.as_ref())
                });
                if let Some(info) = ready {
                    Some((info.id.clone(), path))
                } else {
                    failures.push(format!("Created {}, but Assets could not confirm the new script. Check its import status.", path.display()));
                    None
                }
            });
            #[cfg(target_os = "linux")]
            let created_material = created_material.and_then(|path| {
                if let Some(file) = materials.iter().find(|file| Path::new(&file.source) == path) {
                    Some((file.id.clone(), path))
                } else {
                    failures.push(format!("Created {}, but Assets could not confirm the new material. Check its status.", path.display()));
                    None
                }
            });
            #[cfg(target_os = "linux")]
            let created_terrain = created_terrain.and_then(|path: PathBuf| {
                let ready = store.infos().find(|info| {
                    info.kind == AssetKind::Mesh
                        && Path::new(&info.source) == path
                        && info.status == AssetStatus::Ready
                });
                if let Some(info) = ready {
                    Some((info.id.clone(), path))
                } else {
                    failures.push(format!("Created {}, but Assets could not confirm the new terrain. Check its import status.", path.display()));
                    None
                }
            });
            let _ = result.try_send(ImportResult {
                errors: failures,
                cancelled: import_cancelled,
                #[cfg(target_os = "linux")]
                created_script,
                #[cfg(target_os = "linux")]
                created_material,
                #[cfg(target_os = "linux")]
                created_terrain,
                #[cfg(target_os = "linux")]
                terrain_stroke,
            });
            _context.request_repaint();
        }
        if let Some((result, job, outcome)) = visual_script_write {
            let outcome = outcome.and_then(|digest| {
                if store.ready_script(&job.id).is_some_and(|(info, _)| {
                    info.source == job.source && info.hash.as_deref() == Some(&digest)
                }) {
                    Ok((store.revision(), digest))
                } else {
                    Err((
                        "source_import_failed".into(),
                        "The Visual Script was written, but Assets could not confirm the new source. Inspect the source and import status.".into(),
                    ))
                }
            });
            let _ = result.try_send(outcome);
            _context.request_repaint();
        }
        if let Some((result, job, outcome)) = reviewed_source_write {
            let outcome = outcome.and_then(|digest| confirm_reviewed_source(&store, &job, digest));
            let _ = result.try_send(outcome);
            _context.request_repaint();
        }
        #[cfg(windows)]
        if let Some((result, outcome)) = script_starter {
            let _ = result.try_send(outcome.and_then(|published| published.confirm(&store)));
            _context.request_repaint();
        }
        #[cfg(windows)]
        if let Some((reply, result)) = material_result {
            let _ = reply.try_send(result);
            _context.request_repaint();
        }
        if let Some((result, outcome)) = import_edits {
            let _ = result.try_send(outcome);
            _context.request_repaint();
        }
        if let Some((reply, outcome)) = reflection_write {
            let outcome = outcome.and_then(|baked| {
                let asset = store
                    .infos()
                    .find(|info| {
                        info.kind == AssetKind::Texture
                            && info.status == AssetStatus::Ready
                            && info.source == baked.source
                            && info.hash.as_deref() == Some(baked.digest.as_str())
                            && store.texture(&info.id).is_some()
                    })
                    .ok_or_else(|| {
                        (
                            "asset_error",
                            "Assets could not confirm the baked HDR. Check the import status."
                                .into(),
                        )
                    })?;
                Ok(PublishedReflection {
                    id: asset.id.clone(),
                    source: baked.source,
                    digest: baked.digest,
                    catalog: store.state_identity(),
                })
            });
            let _ = reply.try_send(outcome);
            _context.request_repaint();
        }
        if let Some((result, outcome)) = asset_write {
            let _ = result.try_send(outcome.map(|outcome| PublishedAsset {
                outcome,
                warning: write_warning,
            }));
            _context.request_repaint();
        }
        let Some(changed) = wait(&mut watcher, wake, editor_changes, _context)? else {
            break;
        };
        paths = changed;
    }
    if attached() && !same_root() {
        return Err("The project folder moved or was replaced.".into());
    }
    Ok(())
}

fn publish_visual_script(
    store: &AssetStore,
    job: &VisualScriptWrite,
    active: impl Fn() -> bool,
) -> Result<String, (String, String)> {
    if !store.matches_identity(&job.catalog)
        || store.asset_info(&job.id).is_none_or(|info| {
            info.kind != rot_assets::AssetKind::Script || info.source != job.source
        })
    {
        return Err((
            "stale_asset_revision".into(),
            "Inspect the active Visual Script again.".into(),
        ));
    }
    #[cfg(windows)]
    crate::platform::guarded_script_source::publish(
        store,
        crate::platform::guarded_script_source::SourceKind::VisualScript,
        &job.source,
        &job.expected_digest,
        &job.text,
        active,
    )?;
    #[cfg(not(windows))]
    {
        use rot_assets::visual_script::{replace_catalog_visual_script, SOURCE_CHANGED};

        replace_catalog_visual_script(store, &job.source, &job.expected_digest, &job.text, active)
            .map_err(|error| {
                let code = match error.0.as_str() {
                    SOURCE_CHANGED => "source_changed",
                    "asset catalog changed on disk; reopen before retrying" => {
                        "stale_asset_revision"
                    }
                    _ => "source_write_failed",
                };
                (code.into(), error.0.chars().take(1024).collect())
            })?;
    }
    Ok(rot_assets::visual_script::source_digest(&job.text))
}

#[cfg(windows)]
fn publish_reviewed_source(
    store: &AssetStore,
    job: &ReviewedScriptWrite,
    active: impl Fn() -> bool,
) -> Result<String, (String, String)> {
    use crate::platform::guarded_script_source::{publish, SourceKind};

    let language = job.kind.kind_name();
    let (info, _) = store
        .ready_script(&job.id)
        .filter(|(info, _)| store.matches_identity(&job.catalog) && info.source == job.source)
        .ok_or_else(|| {
            (
                "stale_asset_revision".into(),
                format!("The accepted {language} asset changed. Review the latest source."),
            )
        })?;
    if info.hash.as_deref() != Some(job.expected_digest.as_str()) {
        return Err((
            "source_changed".into(),
            format!("The {language} source changed. Review the latest source."),
        ));
    }
    let kind = match job.kind {
        ReviewedScriptKind::Lua => SourceKind::Lua,
        ReviewedScriptKind::VisualScript => SourceKind::VisualScript,
    };
    publish(
        store,
        kind,
        &job.source,
        &job.expected_digest,
        &job.text,
        active,
    )?;
    Ok(rot_assets::visual_script::source_digest(&job.text))
}

fn confirm_reviewed_source(
    store: &AssetStore,
    job: &ReviewedScriptWrite,
    digest: String,
) -> ReviewedScriptWriteResult {
    if store.ready_script(&job.id).is_some_and(|(info, _)| {
        info.source == job.source && info.hash.as_deref() == Some(digest.as_str())
    }) {
        Ok((store.revision(), digest))
    } else {
        Err((
            "source_import_failed".into(),
            format!(
                "The {} file was replaced. Assets could not confirm the import. Check the file and its import status.",
                job.kind.kind_name()
            ),
        ))
    }
}

fn finish_asset_write(
    store: &mut AssetStore,
    context: &Context,
    active: impl Fn() -> bool,
    ready: &SyncSender<()>,
    publish: &Receiver<()>,
    request: rot_assets::AssetRequest,
    deadline: Instant,
) -> Result<rot_assets::AssetOutcome, String> {
    if !store.matches_identity(request.state_identity()) {
        return Err("Accepted catalog changed during preparation.".into());
    }
    let prepared = request.prepare();
    ready
        .try_send(())
        .map_err(|_| "The asset request was cancelled.")?;
    context.request_repaint();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if !active() || remaining.is_zero() {
            return Err("The asset request was cancelled.".into());
        }
        match publish.recv_timeout(remaining.min(Duration::from_millis(10))) {
            Ok(()) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("The asset request was cancelled.".into());
            }
        }
    }
    store
        .publish_project_request(prepared, active)
        .map_err(|err| err.to_string())
}

#[cfg(target_os = "linux")]
fn open_folder(root: &fs::File, folder: &Path) -> rustix::io::Result<OwnedFd> {
    at::openat2(
        root,
        folder,
        at::OFlags::RDONLY | at::OFlags::DIRECTORY | at::OFlags::CLOEXEC,
        at::Mode::empty(),
        at::ResolveFlags::BENEATH | at::ResolveFlags::NO_SYMLINKS,
    )
}

#[cfg(target_os = "linux")]
fn ensure_assets(root: &fs::File, folder: &Path) -> Result<(), String> {
    if folder == Path::new("Assets") {
        match at::mkdirat(root, folder, at::Mode::from_raw_mode(0o755)) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn file_action(
    store: &mut AssetStore,
    held_root: &fs::File,
    watcher: &mut AssetWatcher,
    terrain_stroke: &mut Option<TerrainStroke>,
    action: FileAction,
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let root = store.root();
    match action {
        FileAction::SculptTerrain { .. } | FileAction::LevelTerrain { .. } => {
            use crate::strings::Text;
            type Change =
                Box<dyn FnOnce(&mut rot_assets::Terrain) -> Result<bool, rot_assets::AssetError>>;
            let (source, label, change): (PathBuf, Text, Change) = match action {
                FileAction::LevelTerrain { source, path } => (
                    source,
                    Text::PathMeshFlatten,
                    Box::new(move |terrain| terrain.level_along(&path)),
                ),
                FileAction::SculptTerrain { source, brushes } => (
                    source,
                    // Every stamp painted a layer; none moved the ground.
                    if brushes.iter().all(|brush| brush.mode.paints()) {
                        Text::HistoryPaintTerrain
                    } else {
                        Text::TerrainSculpt
                    },
                    Box::new(move |terrain| terrain.sculpt_stroke(&brushes)),
                ),
                _ => unreachable!("matched above"),
            };
            let relative = source.to_str().ok_or("Asset path must be Unicode.")?;
            let (mut terrain, before) = rot_assets::read_project_terrain(root, relative)
                .map_err(|error| error.to_string())?;
            if !change(&mut terrain).map_err(|error| error.to_string())? {
                return Err(crate::strings::Text::TerrainSculptNothing.plain().into());
            }
            let after = terrain.to_bytes().map_err(|error| error.to_string())?;
            if !active() {
                return Err("Project closed before the terrain was changed.".into());
            }
            rot_assets::publish_project_terrain(root, relative, &before, &after)
                .map_err(|error| error.to_string())?;
            *terrain_stroke = Some(TerrainStroke {
                source: source.clone(),
                before: before.into(),
                after: after.into(),
                label,
            });
            Ok(source)
        }
        FileAction::WriteVisualScript {
            source,
            expected_digest,
            text,
        } => {
            let relative = source.to_str().ok_or("Asset path must be Unicode.")?;
            rot_assets::visual_script::replace_catalog_visual_script(
                store,
                relative,
                &expected_digest,
                &text,
                active,
            )
            .map_err(|error| error.to_string())?;
            Ok(source)
        }
        FileAction::Reimport(source) => {
            AssetStore::project_source_limit(source.to_str().unwrap_or_default())
                .map_err(|error| error.to_string())?;
            Ok(source)
        }
        FileAction::InterpretRoughness(source) => {
            store
                .interpret_project_texture(
                    source.to_str().unwrap_or_default(),
                    rot_assets::TextureRole::Roughness,
                    active,
                )
                .map_err(|error| error.to_string())?;
            Ok(source)
        }
        FileAction::InterpretData(source) => {
            store
                .interpret_project_texture(
                    source.to_str().unwrap_or_default(),
                    rot_assets::TextureRole::Data,
                    active,
                )
                .map_err(|error| error.to_string())?;
            Ok(source)
        }
        FileAction::ClearFailedBaseColor { source, id } => {
            store
                .clear_failed_base_color(source.to_str().unwrap_or_default(), &id, active)
                .map_err(|error| error.to_string())?;
            Ok(source)
        }
        FileAction::Duplicate(source) => {
            AssetStore::project_source_limit(source.to_str().unwrap_or_default())
                .map_err(|error| error.to_string())?;
            let parent = source
                .parent()
                .filter(|path| path.starts_with("Assets"))
                .unwrap_or(Path::new("Assets"));
            let path = copy_source(root, held_root, parent, &root.join(&source), true, &active)?;
            store
                .duplicate_import_settings(
                    source.to_str().unwrap_or_default(),
                    path.to_str().unwrap_or_default(),
                    active,
                )
                .map_err(|error| {
                    format!("File copied, but import settings couldn't be duplicated: {error}")
                })?;
            Ok(path)
        }
        FileAction::Rename { source, stem } => {
            validate_leaf(&stem)?;
            let (folder, leaf) = open_source_folder(held_root, &source)?;
            let (_, extension) =
                split_asset_filename(leaf).ok_or("Asset has no file extension.")?;
            let name = format!("{stem}.{extension}");
            let destination = source.with_file_name(&name);
            AssetStore::project_source_limit(destination.to_str().unwrap_or_default())
                .map_err(|error| error.to_string())?;
            if name != leaf {
                store
                    .with_current_catalog(|| {
                        store.validate_movable_sidecar(source.to_str().unwrap_or_default())?;
                        move_linux::move_asset_pair(&folder, leaf, &folder, &name, None, &active)
                            .map_err(rot_assets::AssetError)
                    })
                    .map_err(|error| error.to_string())?;
            }
            Ok(destination)
        }
        FileAction::Move { id, source, folder } => {
            move_linux::move_to_folder(store, held_root, &id, &source, &folder, active)
        }
        FileAction::Trash(source) => {
            let (folder, leaf) = open_source_folder(held_root, &source)?;
            let trash = Path::new(".rot-trash");
            match at::mkdirat(held_root, trash, at::Mode::from_raw_mode(0o700)) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(error) => return Err(error.to_string()),
            }
            let trash = open_folder(held_root, trash).map_err(|error| error.to_string())?;
            let staging = tempfile::Builder::new()
                .prefix("asset-")
                .tempdir_in(format!("/proc/self/fd/{}", trash.as_raw_fd()))
                .map_err(|error| error.to_string())?;
            let target = staging
                .path()
                .file_name()
                .ok_or("Couldn't create project trash.")?;
            let target = at::openat2(
                &trash,
                target,
                at::OFlags::RDONLY | at::OFlags::DIRECTORY | at::OFlags::CLOEXEC,
                at::Mode::empty(),
                at::ResolveFlags::BENEATH | at::ResolveFlags::NO_SYMLINKS,
            )
            .map_err(|error| error.to_string())?;
            // Retain even if a later rollback fails so neither file is discarded.
            let _ = staging.keep();
            store
                .with_current_catalog(|| {
                    store.validate_movable_sidecar(source.to_str().unwrap_or_default())?;
                    move_linux::move_asset_pair(&folder, leaf, &target, leaf, None, &active)
                        .map_err(rot_assets::AssetError)
                })
                .map_err(|error| error.to_string())?;
            Ok(source)
        }
        FileAction::CreateScript {
            parent,
            name,
            template,
        } => create_script(store, held_root, &parent, &name, template, active),
        FileAction::CreateMaterial { parent, name } => {
            create_material(store, held_root, &parent, &name, None, active)
        }
        FileAction::CreateAnimationClip { parent, name } => {
            let file_name = animation_clip_filename(&name)?;
            let bytes = rot_scene::animation_clip::AnimationClip::default().to_json();
            create_project_text_asset(
                store,
                held_root,
                &parent,
                &file_name,
                bytes.as_bytes(),
                active,
            )
        }
        FileAction::CreateMaterialFunction { parent, name } => {
            let file_name = text_asset_filename(&name, rot_assets::MATERIAL_FUNCTION_EXTENSION)?;
            let bytes = rot_scene::MaterialFunction::default().to_json();
            create_project_text_asset(
                store,
                held_root,
                &parent,
                &file_name,
                bytes.as_bytes(),
                active,
            )
        }
        FileAction::CreatePhysicsMaterial { parent, name } => {
            let file_name = text_asset_filename(&name, rot_assets::PHYSICS_MATERIAL_EXTENSION)?;
            let bytes = rot_scene::physics_material::PhysicsMaterial::default().to_json();
            create_project_text_asset(
                store,
                held_root,
                &parent,
                &file_name,
                bytes.as_bytes(),
                active,
            )
        }
        FileAction::CreateMaterialInstance {
            parent,
            name,
            instance_of,
        } => create_material(store, held_root, &parent, &name, Some(instance_of), active),
        FileAction::CreateTerrain {
            image: Some(image),
            settings,
        } => create_terrain(store, held_root, &image, settings, active),
        FileAction::CreateTerrain {
            image: None,
            settings,
        } => create_flat_terrain(store, held_root, settings, active),
        FileAction::RestoreMissingSource { id } => {
            restore_missing_source(store, held_root, &id, active)
        }
        FileAction::OpenScript {
            id,
            source,
            launch,
            diagnostic,
        } => {
            let mut child = store
                .with_current_catalog(|| {
                    let mut command = project_script_command(
                        store,
                        held_root,
                        &id,
                        &source,
                        &launch,
                        diagnostic.as_ref(),
                        active,
                    )
                    .map_err(rot_assets::AssetError)?;
                    command
                        .spawn()
                        .map_err(|error| rot_assets::AssetError(error.to_string()))
                })
                .map_err(|error| {
                    format!(
                        "Couldn't open {} in the code editor: {error}",
                        source.display()
                    )
                })?;
            // Wait away from the asset worker and catalog lock. Closing the
            // project does not stop an external editor that is still running.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(source)
        }
        FileAction::CreateFolder { parent, name } => {
            validate_leaf(&name)?;
            if !parent.starts_with("Assets") {
                return Err("Choose a folder inside Assets.".into());
            }
            let folder = parent.join(&name);
            if AssetStore::project_source_limit(&folder.join("a.obj").to_string_lossy()).is_err() {
                return Err("The folder path is too long to contain assets.".into());
            }
            ensure_assets(held_root, &parent)?;
            let location = open_folder(held_root, &parent).map_err(|error| error.to_string())?;
            if !active() {
                return Err("Project closed before the folder was created.".into());
            }
            at::mkdirat(&location, name.as_str(), at::Mode::from_raw_mode(0o755))
                .map_err(|error| error.to_string())?;
            watcher.rebuild().map_err(|error| error.to_string())?;
            Ok(folder)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ScriptTemplate {
    Lua,
    WalkController,
    Visual,
}

impl ScriptTemplate {
    pub(super) fn extension(self) -> &'static str {
        match self {
            Self::Lua | Self::WalkController => ".lua",
            Self::Visual => ".vscript",
        }
    }

    pub(super) fn source(self) -> &'static str {
        match self {
            Self::Lua => OBJECT_LUA_TEMPLATE,
            Self::WalkController => include_str!("../../assets/walk_controller.lua"),
            Self::Visual => VISUAL_SCRIPT_TEMPLATE,
        }
    }

    fn imported_text(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Lua | Self::WalkController => self.source().into(),
            Self::Visual => rot_assets::visual_script::compile(self.source())
                .expect("valid built-in Visual Script template")
                .into(),
        }
    }
}

const OBJECT_LUA_TEMPLATE: &str = r#"-- Attach this file to an object's Script component.
return {
    on_start = function(transform, properties, host)
        -- Initialize this instance when it starts.
    end,
    on_update = function(transform, properties, dt, host)
        -- Edit transform.translation, transform.rotation or transform.scale here.
    end,
}
"#;

pub(super) const VISUAL_SCRIPT_TEMPLATE: &str = r#"{
  "variables": [
    { "name": "speed", "value": 45 }
  ],
  "events": [
    { "on": "start", "actions": [{ "do": "log", "message": "Started" }] },
    { "on": "update", "actions": [{ "do": "rotate", "by": [0, { "var": "speed" }, 0] }] }
  ]
}
"#;

pub(super) fn split_asset_filename(leaf: &str) -> Option<(&str, &str)> {
    for extension in [
        MATERIAL_EXTENSION,
        rot_assets::ANIMATION_CLIP_EXTENSION,
        rot_assets::TIMELINE_FILE_EXTENSION,
        rot_assets::MATERIAL_FUNCTION_EXTENSION,
        rot_assets::PHYSICS_MATERIAL_EXTENSION,
    ] {
        if let Some(stem) = leaf.strip_suffix(extension) {
            return (!stem.is_empty()).then_some((stem, &extension[1..]));
        }
    }
    leaf.rsplit_once('.')
}

#[cfg(any(target_os = "linux", windows))]
pub(super) fn material_filename(input: &str) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    let input = input.trim();
    let stem = input.strip_suffix(MATERIAL_EXTENSION).unwrap_or(input);
    validate_leaf(stem)?;
    #[cfg(windows)]
    if stem.trim() != stem || !windows_files::valid_component(stem) {
        return Err("Enter a valid Windows material name.".into());
    }
    if stem.chars().any(char::is_control) || stem.len() > 120 {
        return Err("Use a name up to 120 UTF-8 bytes without control characters.".into());
    }
    Ok(format!("{stem}{MATERIAL_EXTENSION}"))
}

/// `<stem>.anim.json` for a typed clip name, with or without the extension.
#[cfg(target_os = "linux")]
pub(super) fn animation_clip_filename(input: &str) -> Result<String, String> {
    text_asset_filename(input, rot_assets::ANIMATION_CLIP_EXTENSION)
}

/// The file name for a new JSON asset named `input` with `extension`.
#[cfg(target_os = "linux")]
pub(super) fn text_asset_filename(input: &str, extension: &str) -> Result<String, String> {
    let input = input.trim();
    let stem = input.strip_suffix(extension).unwrap_or(input);
    validate_leaf(stem)?;
    if stem.chars().any(char::is_control) || stem.len() > 120 {
        return Err("Use a name up to 120 UTF-8 bytes without control characters.".into());
    }
    Ok(format!("{stem}{extension}"))
}

#[cfg(target_os = "linux")]
fn create_material(
    store: &AssetStore,
    root: &fs::File,
    folder: &Path,
    name: &str,
    instance_of: Option<String>,
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let file_name = material_filename(name)?;
    let stem = file_name
        .strip_suffix(MATERIAL_EXTENSION)
        .expect("material extension");
    let bytes = material_starter_bytes(stem, instance_of)?;
    create_project_text_asset(store, root, folder, &file_name, &bytes, active)
}

#[cfg(any(target_os = "linux", windows))]
pub(super) fn material_starter_bytes(
    stem: &str,
    instance_of: Option<String>,
) -> Result<Vec<u8>, String> {
    match instance_of {
        // A new instance overrides nothing yet.
        Some(parent) => rot_scene::MaterialInstance::new(
            Some(stem.to_owned()),
            parent,
            rot_scene::MaterialOverrides::default(),
        )
        .and_then(|instance| instance.write_json()),
        None => rot_scene::MaterialSource::new(rot_scene::OpaqueMaterial {
            name: Some(stem.to_owned()),
            response: rot_scene::MaterialResponse::dielectric(),
            ..Default::default()
        })
        .and_then(|source| source.write_json()),
    }
    .map_err(|error| error.to_string())
}

/// Footprint and height a new terrain starts with. Edit the file, or scale
/// the object, to change them.
pub(super) const NEW_TERRAIN_SIZE: [f32; 2] = [64.0, 64.0];
pub(super) const NEW_TERRAIN_HEIGHT: f32 = 8.0;
/// Samples along each side of a terrain made without an image: half a unit
/// apart over the default 64 units.
pub(super) const NEW_TERRAIN_SAMPLES: usize = 129;

/// The flat terrain Create Terrain makes when it is given no image.
pub(super) fn flat_terrain(settings: TerrainSettings) -> Result<rot_assets::Terrain, String> {
    rot_assets::Terrain::flat(
        settings.size.unwrap_or(NEW_TERRAIN_SIZE),
        settings.height.unwrap_or(NEW_TERRAIN_HEIGHT),
        settings.columns.unwrap_or(NEW_TERRAIN_SAMPLES),
        settings.rows.unwrap_or(NEW_TERRAIN_SAMPLES),
    )
    .map_err(|error| error.to_string())
}

/// Write a flat terrain to `Assets/Terrain.terrain`, or the first free
/// `Assets/Terrain N.terrain`.
#[cfg(target_os = "linux")]
fn create_flat_terrain(
    store: &AssetStore,
    root: &fs::File,
    settings: TerrainSettings,
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let bytes = flat_terrain(settings)?
        .to_bytes()
        .map_err(|error| error.to_string())?;
    let folder = Path::new("Assets");
    for attempt in 1..=10_000 {
        let name = if attempt == 1 {
            "Terrain.terrain".to_owned()
        } else {
            format!("Terrain {attempt}.terrain")
        };
        let taken =
            |leaf: &str| at::statat(root, folder.join(leaf), at::AtFlags::SYMLINK_NOFOLLOW).is_ok();
        if taken(&name) || taken(&format!("{name}.rotmeta")) {
            continue;
        }
        return create_project_text_asset(store, root, folder, &name, &bytes, active);
    }
    Err("Assets already holds too many terrains named Terrain.".into())
}

/// Heights for a new terrain from an image's bytes: one sample per pixel, up
/// to the largest grid.
pub(super) fn terrain_from_image(
    source: &Path,
    bytes: &[u8],
    settings: TerrainSettings,
) -> Result<rot_assets::Terrain, String> {
    let format = rot_assets::TextureSourceFormat::from_path(source)
        .ok_or("A terrain needs a PNG, JPEG or TGA image.")?;
    // The red channel is the height; gray images expand to equal channels.
    let texture =
        rot_assets::decode_texture_source(format, bytes, rot_assets::TextureRole::BaseColor)
            .map_err(|error| error.to_string())?;
    let fit = |pixels: u32| (pixels as usize).clamp(2, rot_assets::MAX_TERRAIN_SAMPLES);
    rot_assets::Terrain::from_texture(
        &texture,
        settings.size.unwrap_or(NEW_TERRAIN_SIZE),
        settings.height.unwrap_or(NEW_TERRAIN_HEIGHT),
        settings.columns.unwrap_or(fit(texture.width)),
        settings.rows.unwrap_or(fit(texture.height)),
    )
    .map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
fn create_terrain(
    store: &AssetStore,
    root: &fs::File,
    source: &Path,
    settings: TerrainSettings,
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let relative = source.to_str().ok_or("Asset path must be Unicode.")?;
    AssetStore::project_source_limit(relative).map_err(|error| error.to_string())?;
    if !source.starts_with("Assets") {
        return Err("Choose an image inside Assets.".into());
    }
    let (folder, leaf) = open_source_folder(root, source)?;
    let mut bytes = Vec::new();
    fs::File::from(
        at::openat2(
            &folder,
            leaf,
            at::OFlags::RDONLY | at::OFlags::CLOEXEC,
            at::Mode::empty(),
            at::ResolveFlags::BENEATH | at::ResolveFlags::NO_SYMLINKS,
        )
        .map_err(|error| format!("Couldn't open {relative}: {error}"))?,
    )
    .take(rot_assets::MAX_TEXTURE_SOURCE_BYTES as u64 + 1)
    .read_to_end(&mut bytes)
    .map_err(|error| format!("Couldn't read {relative}: {error}"))?;
    let terrain = terrain_from_image(source, &bytes, settings)?;
    let stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or("Asset path must be Unicode.")?;
    let parent = source.parent().unwrap_or(Path::new("Assets"));
    let bytes = terrain.to_bytes().map_err(|error| error.to_string())?;
    create_project_text_asset(
        store,
        root,
        parent,
        &format!("{stem}.terrain"),
        &bytes,
        active,
    )
}

#[cfg(target_os = "linux")]
fn create_project_text_asset(
    store: &AssetStore,
    root: &fs::File,
    folder: &Path,
    name: &str,
    bytes: &[u8],
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    if !folder.starts_with("Assets") {
        return Err("Choose a folder inside Assets.".into());
    }
    let source = folder.join(name);
    let relative = source.to_str().ok_or("Asset path must be Unicode.")?;
    AssetStore::project_source_limit(relative).map_err(|error| error.to_string())?;
    if !active() {
        return Err("Project closed before the asset was created.".into());
    }
    ensure_assets(root, folder)?;
    let destination = open_folder(root, folder).map_err(|error| error.to_string())?;
    let identity = at::fstat(&destination).map_err(|error| error.to_string())?;
    let directory = PathBuf::from(format!("/proc/self/fd/{}", destination.as_raw_fd()));
    let mut scratch =
        tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
    scratch
        .write_all(bytes)
        .map_err(|error| error.to_string())?;
    scratch
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    store
        .with_current_catalog(|| {
            let error = |message: String| {
                rot_assets::AssetError(format!("Couldn't create {relative}: {message}"))
            };
            if !active()
                || !open_folder(root, folder)
                    .and_then(at::fstat)
                    .is_ok_and(|now| now.st_ino == identity.st_ino && now.st_dev == identity.st_dev)
            {
                return Err(error("The project or folder changed. Try again.".into()));
            }
            match at::statat(&destination, name, at::AtFlags::SYMLINK_NOFOLLOW) {
                Ok(_) => return Err(error("A file with that name already exists.".into())),
                Err(Errno::NOENT) => {}
                Err(reason) => return Err(error(reason.to_string())),
            }
            match at::statat(
                &destination,
                format!("{name}.rotmeta"),
                at::AtFlags::SYMLINK_NOFOLLOW,
            ) {
                Ok(_) => return Err(error("That name already has an import sidecar.".into())),
                Err(Errno::NOENT) => {}
                Err(reason) => return Err(error(reason.to_string())),
            }
            scratch
                .persist_noclobber(directory.join(name))
                .map_err(|failure| {
                    error(if failure.error.kind() == io::ErrorKind::AlreadyExists {
                        "A file with that name already exists.".into()
                    } else {
                        failure.error.to_string()
                    })
                })?;
            Ok(())
        })
        .map_err(|error| error.to_string())?;
    Ok(source)
}

pub(super) fn script_filename(input: &str, template: ScriptTemplate) -> Result<String, String> {
    let input = input.trim();
    let extension = template.extension();
    let stem = input.strip_suffix(extension).unwrap_or(input);
    validate_leaf(stem)?;
    if stem.chars().any(char::is_control) || stem.len() > 120 {
        return Err("Use a name up to 120 UTF-8 bytes without control characters.".into());
    }
    #[cfg(windows)]
    if !windows_files::valid_component(stem) {
        return Err("Enter a file name Windows supports.".into());
    }
    Ok(format!("{stem}{extension}"))
}

#[cfg(target_os = "linux")]
fn create_script(
    store: &AssetStore,
    root: &fs::File,
    folder: &Path,
    name: &str,
    template: ScriptTemplate,
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let name = script_filename(name, template)?;
    create_project_text_asset(
        store,
        root,
        folder,
        &name,
        template.source().as_bytes(),
        active,
    )
}

// Read one bounded file under an already verified directory, retaining the
// opened file's identity and change timestamps for the publication check.
#[cfg(target_os = "linux")]
fn read_source_input(
    parent: &OwnedFd,
    leaf: &str,
    limit: usize,
) -> Result<(Vec<u8>, at::Stat), String> {
    let file = at::openat(
        parent,
        leaf,
        at::OFlags::RDONLY | at::OFlags::NOFOLLOW | at::OFlags::NONBLOCK | at::OFlags::CLOEXEC,
        at::Mode::empty(),
    )
    .map(fs::File::from)
    .map_err(|error| error.to_string())?;
    let before = at::fstat(&file).map_err(|error| error.to_string())?;
    if at::FileType::from_raw_mode(before.st_mode) != at::FileType::RegularFile {
        return Err("Expected a regular file.".into());
    }
    let mut bytes = Vec::new();
    (&file)
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > limit {
        return Err("The file exceeds its size limit.".into());
    }
    let after = at::fstat(&file).map_err(|error| error.to_string())?;
    if !same_source_input(&before, &after) {
        return Err("The file changed during verification. Try again.".into());
    }
    Ok((bytes, after))
}

#[cfg(target_os = "linux")]
fn same_source_input(before: &at::Stat, now: &at::Stat) -> bool {
    before.st_ino == now.st_ino
        && before.st_dev == now.st_dev
        && before.st_size == now.st_size
        && before.st_mtime == now.st_mtime
        && before.st_mtime_nsec == now.st_mtime_nsec
        && before.st_ctime == now.st_ctime
        && before.st_ctime_nsec == now.st_ctime_nsec
}

#[cfg(target_os = "linux")]
fn restore_missing_source(
    store: &AssetStore,
    root: &fs::File,
    id: &str,
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let (cache, limit) = store
        .missing_source_restore_cache(id)
        .map_err(|error| error.to_string())?;
    let info = store.asset_info(id).expect("accepted missing asset");
    let source = Path::new(&info.source);
    let (destination, leaf) = open_source_folder(root, source)?;
    let identity = at::fstat(&destination).map_err(|error| error.to_string())?;
    let sidecar = format!("{leaf}.rotmeta");
    let (sidecar_bytes, sidecar_stat) = read_source_input(
        &destination,
        &sidecar,
        rot_assets::MAX_PROJECT_SIDECAR_BYTES,
    )
    .map_err(|reason| {
        format!(
            "Check the original import sidecar for {}: {reason}",
            info.source
        )
    })?;
    let cached_folder = open_folder(root, cache.parent().expect("cache directory"))
        .map_err(|error| format!("Accepted source cache is unavailable: {error}"))?;
    let (bytes, _) = read_source_input(
        &cached_folder,
        cache
            .file_name()
            .and_then(|name| name.to_str())
            .expect("ASCII cache name"),
        limit,
    )
    .map_err(|reason| format!("Accepted source cache is unavailable: {reason}"))?;
    store
        .verify_missing_source_restore(id, &sidecar_bytes, &bytes)
        .map_err(|error| error.to_string())?;
    let directory = PathBuf::from(format!("/proc/self/fd/{}", destination.as_raw_fd()));
    let mut staged =
        tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
    staged
        .write_all(&bytes)
        .map_err(|error| error.to_string())?;
    staged
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    store
        .with_current_catalog(|| {
            let error = |reason: &str| {
                rot_assets::AssetError(format!("Couldn't restore {}: {reason}", info.source))
            };
            if !active()
                || !open_source_folder(root, source)
                    .and_then(|(folder, _)| at::fstat(folder).map_err(|error| error.to_string()))
                    .is_ok_and(|now| now.st_ino == identity.st_ino && now.st_dev == identity.st_dev)
            {
                return Err(error("The project or asset folder changed. Try again."));
            }
            if !at::statat(
                &destination,
                sidecar.as_str(),
                at::AtFlags::SYMLINK_NOFOLLOW,
            )
            .is_ok_and(|now| same_source_input(&sidecar_stat, &now))
            {
                return Err(error("The import sidecar changed. Check Assets and retry."));
            }
            staged
                .persist_noclobber(directory.join(leaf))
                .map_err(|failure| {
                    if failure.error.kind() == io::ErrorKind::AlreadyExists {
                        error("A source file already exists. Inspect it in Assets.")
                    } else {
                        error(&failure.error.to_string())
                    }
                })?;
            Ok(())
        })
        .map_err(|error| error.to_string())?;
    Ok(source.to_owned())
}

#[cfg(target_os = "linux")]
fn project_script_command(
    store: &AssetStore,
    root: &fs::File,
    id: &str,
    source: &Path,
    launch: &LaunchSpec,
    diagnostic: Option<&ScriptLocation>,
    active: impl Fn() -> bool,
) -> Result<std::process::Command, String> {
    if !store
        .asset_info(id)
        .is_some_and(|info| info.kind == AssetKind::Script && Path::new(&info.source) == source)
    {
        return Err(
            "The selected script moved or is no longer registered. Select it again.".into(),
        );
    }
    let (folder, leaf) = open_source_folder(root, source)?;
    let stat = at::statat(&folder, leaf, at::AtFlags::SYMLINK_NOFOLLOW)
        .map_err(|error| error.to_string())?;
    if at::FileType::from_raw_mode(stat.st_mode) != at::FileType::RegularFile {
        return Err("Expected a regular Lua file in Assets.".into());
    }
    let verified = if let Some(location) = diagnostic {
        let changed =
            "The Lua source changed since this error. Run Play again for a current location.";
        let info = store.asset_info(id).expect("registered Lua asset");
        if info.status != AssetStatus::Ready
            || info.hash.as_deref() != Some(&location.expected_hash)
        {
            return Err(changed.into());
        }
        let file = at::openat(
            &folder,
            leaf,
            at::OFlags::RDONLY | at::OFlags::NOFOLLOW | at::OFlags::NONBLOCK,
            at::Mode::empty(),
        )
        .map(fs::File::from)
        .map_err(|error| error.to_string())?;
        let opened = file.metadata().map_err(|error| error.to_string())?;
        if !opened.is_file() || opened.ino() != stat.st_ino || opened.dev() != stat.st_dev {
            return Err(changed.into());
        }
        let mut bytes = Vec::new();
        (&file)
            .take((rot_assets::MAX_LUA_SOURCE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > rot_assets::MAX_LUA_SOURCE_BYTES
            || format!("{:x}", Sha256::digest(&bytes)) != location.expected_hash
        {
            return Err(changed.into());
        }
        Some(opened)
    } else {
        None
    };
    let absolute = store.root().join(source);
    let command = launch
        .project_command(
            store.root(),
            &absolute,
            diagnostic.map_or(Some(1), |location| location.line),
        )
        .map_err(|error| error.to_string())?;
    if !active()
        || !fs::symlink_metadata(&absolute).is_ok_and(|current| {
            current.is_file()
                && current.ino() == stat.st_ino
                && current.dev() == stat.st_dev
                && verified.as_ref().is_none_or(|before| {
                    current.len() == before.len()
                        && current.modified().ok() == before.modified().ok()
                        && current.ctime() == before.ctime()
                        && current.ctime_nsec() == before.ctime_nsec()
                })
        })
    {
        return Err("The project or script path changed. Try again.".into());
    }
    Ok(command)
}

fn validate_leaf(name: &str) -> Result<(), String> {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) {
        return Err("Enter a valid name.".into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn open_source_folder<'a>(root: &fs::File, source: &'a Path) -> Result<(OwnedFd, &'a str), String> {
    if !source.starts_with("Assets") {
        return Err("Move the source and sidecar into Assets first.".into());
    }
    AssetStore::project_source_limit(source.to_str().unwrap_or_default())
        .map_err(|error| error.to_string())?;
    let parent = source
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let folder = open_folder(root, parent).map_err(|error| error.to_string())?;
    let leaf = source
        .file_name()
        .and_then(|leaf| leaf.to_str())
        .ok_or("Invalid source file.")?;
    Ok((folder, leaf))
}

#[cfg(target_os = "linux")]
mod move_linux;

/// A missing asset still owns its old path. A move must not reassign its
/// identity or merge an unrelated import into the destination.
#[cfg(any(target_os = "linux", windows))]
fn check_move_destination(store: &AssetStore, destination: &str) -> Result<(), String> {
    #[cfg(windows)]
    let same = |path: &str| rot_support::platform::windows_names_equal(path, destination);
    #[cfg(not(windows))]
    let same = |path: &str| path == destination;
    if store.infos().any(|info| same(&info.source))
        || store.models().any(|model| same(&model.source))
    {
        return Err(format!(
            "{destination} still belongs to another asset. Restore it or choose another folder."
        ));
    }
    Ok(())
}

/// Models use the digest of the generated GLB, not always the raw file.
#[cfg(any(target_os = "linux", windows))]
fn verify_move_contents(
    input: impl Read,
    source: &str,
    len: u64,
    expected: Option<&str>,
    model: bool,
) -> Result<(), String> {
    let mut input = input.take(len + 1);
    let (bytes, actual) = if model {
        let mut raw = Vec::new();
        input.read_to_end(&mut raw).map_err(|e| e.to_string())?;
        let hash = rot_assets::self_contained_model_hash(source, &raw)
            .map_err(|e| format!("Check {source}. {e}"))?;
        (raw.len() as u64, hash)
    } else {
        let mut hash = Sha256::new();
        let size = io::copy(&mut input, &mut hash).map_err(|e| e.to_string())?;
        (size, format!("{:x}", hash.finalize()))
    };
    if bytes != len || expected.is_some_and(|hash| actual != hash) {
        return Err("Source changed since it was imported. Reimport and try again.".into());
    }
    Ok(())
}

/// What a Move checks the source against: the catalog hash of a ready
/// imported asset or model, or `None` for a material or prefab, which the
/// project reads by its sidecar ID wherever it is. Scenes stay at the
/// project root and are not offered.
#[cfg(any(target_os = "linux", windows))]
fn movable_identity(store: &AssetStore, id: &str, source: &Path) -> Result<Option<String>, String> {
    let changed = "The asset changed or is not ready. Refresh it and try again.";
    let relative = source.to_str().ok_or("Asset path must be Unicode.")?;
    if let Some(info) = store.asset_info(id) {
        return (Path::new(&info.source) == source && info.status == AssetStatus::Ready)
            .then(|| info.hash.clone())
            .flatten()
            .map(Some)
            .ok_or_else(|| changed.into());
    }
    if let Some(model) = store.model(id) {
        return (Path::new(&model.source) == source)
            .then(|| Some(model.hash.clone()))
            .ok_or_else(|| changed.into());
    }
    if relative.ends_with(MATERIAL_EXTENSION)
        || relative.ends_with(".prefab")
        || relative.ends_with(rot_assets::ANIMATION_CLIP_EXTENSION)
        || relative.ends_with(rot_assets::TIMELINE_FILE_EXTENSION)
        || relative.ends_with(rot_assets::MATERIAL_FUNCTION_EXTENSION)
        || relative.ends_with(rot_assets::PHYSICS_MATERIAL_EXTENSION)
    {
        return Ok(None);
    }
    Err(changed.into())
}

fn numbered_import_names(leaf: &str) -> Option<impl Iterator<Item = String> + '_> {
    let (stem, extension) = split_asset_filename(leaf)?;
    Some(std::iter::once(leaf.into()).chain((2..).map(move |n| format!("{stem} {n}.{extension}"))))
}

fn import_files(
    files: &[PathBuf],
    paths: &mut BTreeSet<PathBuf>,
    active: impl Fn() -> bool,
    mut copy: impl FnMut(&Path) -> Result<PathBuf, String>,
) -> Vec<String> {
    let mut failures = Vec::new();
    for file in files {
        if !active() {
            break;
        }
        match copy(file) {
            Ok(path) => {
                paths.insert(path);
            }
            Err(error) if active() => failures.push(format!("{}: {error}", file.display())),
            Err(_) => break,
        }
    }
    failures
}

#[cfg(target_os = "linux")]
fn copy_source(
    root: &Path,
    held_root: &fs::File,
    folder: &Path,
    path: &Path,
    duplicate: bool,
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    if !folder.starts_with("Assets") {
        return Err("Choose a destination inside Assets.".into());
    }
    let bad_file =
        || "Choose a regular OBJ, PNG, JPEG, TGA, HDR, WAV, GLB, glTF or FBX file.".to_owned();
    let leaf = path
        .file_name()
        .and_then(|leaf| leaf.to_str())
        .filter(|leaf| !leaf.starts_with('.'))
        .ok_or_else(bad_file)?;
    let relative = folder.join(leaf);
    let limit = AssetStore::project_source_limit(relative.to_str().ok_or_else(bad_file)?)
        .map_err(|error| error.to_string())?;
    let source = fs::canonicalize(path).map_err(|error| error.to_string())?;
    let flags =
        at::OFlags::RDONLY | at::OFlags::NONBLOCK | at::OFlags::NOFOLLOW | at::OFlags::CLOEXEC;
    let input: fs::File = if duplicate {
        at::openat2(
            held_root,
            path.strip_prefix(root).map_err(|_| bad_file())?,
            flags,
            at::Mode::empty(),
            at::ResolveFlags::BENEATH | at::ResolveFlags::NO_SYMLINKS,
        )
    } else {
        at::open(&source, flags, at::Mode::empty())
    }
    .map_err(|error| error.to_string())?
    .into();
    let original = input.metadata().map_err(|error| error.to_string())?;
    if !original.is_file() {
        return Err(bad_file());
    }
    if original.len() > limit as u64 {
        return Err(format!("File exceeds the {limit}-byte import limit."));
    }
    if let Some(source) = (!duplicate)
        .then(|| source.strip_prefix(root).ok())
        .flatten()
    {
        if source.starts_with("Assets")
            && source.components().all(|part| {
                part.as_os_str()
                    .to_str()
                    .is_some_and(|name| !name.starts_with('.'))
            })
        {
            AssetStore::project_source_limit(source.to_str().ok_or_else(bad_file)?)
                .map_err(|error| error.to_string())?;
            return Ok(source.to_owned());
        }
    }
    if !active() {
        return Err("Project closed during import.".into());
    }
    ensure_assets(held_root, folder)?;
    let open_destination = || open_folder(held_root, folder);
    let destination = open_destination().map_err(|error| error.to_string())?;
    let identity = at::fstat(&destination).map_err(|error| error.to_string())?;
    // Resolve both the scratch and final names through the held directory.
    // A replaced Assets path cannot redirect writes into another directory.
    let directory = PathBuf::from(format!("/proc/self/fd/{}", destination.as_raw_fd()));
    let mut scratch =
        tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
    let mut input = input.take(limit as u64 + 1);
    let copied = io::copy(&mut input, scratch.as_file_mut()).map_err(|error| error.to_string())?;
    let current = input
        .get_ref()
        .metadata()
        .map_err(|error| error.to_string())?;
    if copied > limit as u64 {
        return Err(format!("File exceeds the {limit}-byte import limit."));
    }
    if copied != original.len()
        || current.len() != original.len()
        || current.modified().ok() != original.modified().ok()
    {
        return Err("File changed during import. Try again.".into());
    }
    scratch
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    for name in numbered_import_names(leaf).ok_or_else(bad_file)? {
        let source = folder.join(&name);
        AssetStore::project_source_limit(source.to_str().ok_or_else(bad_file)?)
            .map_err(|error| error.to_string())?;
        if !active()
            || !open_destination()
                .and_then(at::fstat)
                .is_ok_and(|now| now.st_ino == identity.st_ino && now.st_dev == identity.st_dev)
        {
            return Err("The project or destination folder changed during import.".into());
        }
        // A sidecar with a missing source still owns this name and identity.
        match fs::symlink_metadata(directory.join(format!("{name}.rotmeta"))) {
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        match scratch.persist_noclobber(directory.join(&name)) {
            Ok(_) => return Ok(source),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                scratch = error.file
            }
            Err(error) => return Err(error.error.to_string()),
        }
    }
    unreachable!()
}

#[cfg(test)]
#[path = "project_assets_watch_tests.rs"]
mod watch_tests;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "project_move_tests.rs"]
mod move_tests;

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::time::Duration;

    #[test]
    fn visual_script_worker_reimports_and_rejects_stale_source_or_asset_mapping() {
        use rot_assets::visual_script::{replace_project_visual_script, source_digest};

        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let source = "Assets/Door.vscript";
        fs::create_dir(root.join("Assets")).unwrap();
        fs::write(root.join(source), VISUAL_SCRIPT_TEMPLATE).unwrap();
        let context = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &context).unwrap();
        let next_store = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(update) = worker.take_update() {
                    break update.unwrap().store;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let store = next_store();
        let id = store
            .infos()
            .find(|info| info.source == source)
            .unwrap()
            .id
            .clone();
        let text = format!("{VISUAL_SCRIPT_TEMPLATE}\n");
        let write = |store: &AssetStore, id: &str, expected: &str, text: &str| VisualScriptWrite {
            id: id.into(),
            source: source.into(),
            expected_digest: source_digest(expected),
            text: text.into(),
            catalog: store.state_identity(),
        };
        let (revision, digest) = worker
            .write_visual_script(write(&store, &id, VISUAL_SCRIPT_TEMPLATE, &text))
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        let accepted = next_store();
        assert_eq!(revision, accepted.revision());
        assert_eq!(digest, source_digest(&text));
        assert_eq!(accepted.verify_script(&id).unwrap().0.hash, Some(digest));
        assert_eq!(fs::read_to_string(root.join(source)).unwrap(), text);

        drop(worker);
        assert_eq!(
            publish_visual_script(
                &accepted,
                &write(&store, &id, &text, VISUAL_SCRIPT_TEMPLATE),
                || true
            )
            .unwrap_err()
            .0,
            "stale_asset_revision",
        );
        assert_eq!(
            publish_visual_script(
                &accepted,
                &write(&accepted, "unknown", &text, VISUAL_SCRIPT_TEMPLATE),
                || true
            )
            .unwrap_err()
            .0,
            "stale_asset_revision",
        );

        // A disk change can arrive before the watcher publishes a new revision.
        let newer = format!("{text}\n");
        replace_project_visual_script(root, source, &source_digest(&text), &newer).unwrap();
        assert_eq!(
            publish_visual_script(
                &accepted,
                &write(&accepted, &id, &text, VISUAL_SCRIPT_TEMPLATE),
                || true
            )
            .unwrap_err()
            .0,
            "source_changed",
        );
        assert_eq!(fs::read_to_string(root.join(source)).unwrap(), newer);
    }

    #[test]
    fn dropping_worker_cancels_pending_asset_authorization() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let context = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &context).unwrap();
        let startup_deadline = Instant::now() + Duration::from_secs(5);
        let store = loop {
            if let Some(update) = worker.take_update() {
                break update.unwrap().store;
            }
            assert!(Instant::now() < startup_deadline);
            std::thread::sleep(Duration::from_millis(5));
        };
        fs::write(root.join("menu.lua"), "return {}").unwrap();
        let request = store
            .request_at(
                store.revision(),
                rot_assets::AssetMutation::Import {
                    id: "menu".into(),
                    source: "menu.lua".into(),
                },
            )
            .unwrap();
        let pending = worker
            .write_asset(request, Instant::now() + Duration::from_secs(5))
            .unwrap();
        pending
            .prepared
            .recv_timeout(Duration::from_secs(2))
            .unwrap();

        let before_stop = Instant::now();
        drop(worker);
        assert!(before_stop.elapsed() < Duration::from_secs(1));
        assert!(pending.result.try_recv().unwrap().is_err());
        assert!(AssetStore::open(root).unwrap().asset_info("menu").is_none());
    }

    #[test]
    fn reimport_recovers_spot_from_same_bytes_without_auto_upgrading_catalog() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let source = "Assets/Lantern.glb";
        let bytes = rot_assets::fixtures::punctual_glb(|_| {});
        fs::write(root.join(source), &bytes).unwrap();

        let mut store = AssetStore::open(root).unwrap();
        let admitted = store.import_glb_at(0, "lantern", source).unwrap();
        let catalog = root.join(".rot-assets.json");
        let mut prior: serde_json::Value =
            serde_json::from_slice(&fs::read(&catalog).unwrap()).unwrap();
        let model = &mut prior["models"]["lantern"];
        model["nodes"]["Rig/Spot"]
            .as_object_mut()
            .unwrap()
            .remove("light");
        model["warnings"][2] =
            serde_json::json!("Light \"Edge Lamp\": Skipped spot light. Its node is kept.");
        fs::write(catalog, serde_json::to_vec(&prior).unwrap()).unwrap();

        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let next = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(update) = worker.take_update() {
                    break update.unwrap();
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let old = next();
        assert!(old.store.model("lantern").unwrap().nodes["Rig/Spot"]
            .light
            .is_none());
        let errors = worker
            .file_action(
                FileAction::Reimport(source.into()),
                old.store.state_identity(),
            )
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .errors;
        assert!(errors.is_empty(), "{errors:?}");
        let current = next();
        assert!(current.issues.is_empty(), "{:?}", current.issues);
        assert!(current.store.revision() > old.store.revision());
        assert_eq!(current.store.model("lantern"), Some(&admitted));
        assert_eq!(fs::read(root.join(source)).unwrap(), bytes);
    }

    #[test]
    fn creates_a_ready_project_script_without_clobber_and_passes_one_exact_file_arg() {
        use std::os::unix::fs::symlink;
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let folder = PathBuf::from("Assets/Code");
        let directory = root.join(&folder);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("Saved.lua"), "return {}").unwrap();
        fs::write(
            directory.join("Reserved.lua.rotmeta"),
            br#"{"id":"reserved"}"#,
        )
        .unwrap();
        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let next = || loop {
            if let Some(update) = worker.take_update() {
                break update.unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        };
        let first = next();
        let create = |name: &str, snapshot: &Snapshot| {
            worker
                .file_action(
                    FileAction::CreateScript {
                        parent: folder.clone(),
                        name: name.to_owned(),
                        template: if name.ends_with(".vscript") {
                            ScriptTemplate::Visual
                        } else {
                            ScriptTemplate::Lua
                        },
                    },
                    snapshot.store.state_identity(),
                )
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
        };
        let saved = create("Saved", &first);
        assert!(saved.errors[0].contains("already exists"), "{saved:?}");
        assert_eq!(
            fs::read_to_string(directory.join("Saved.lua")).unwrap(),
            "return {}"
        );
        let reserved = create("Reserved.lua", &first);
        assert!(
            reserved.errors[0].contains("already has an import sidecar"),
            "{reserved:?}"
        );
        assert!(!directory.join("Reserved.lua").exists());

        let created = create("Track & Ráil.lua", &first);
        assert!(created.errors.is_empty(), "{created:?}");
        let (id, relative) = created.created_script.unwrap();
        assert_eq!(relative, folder.join("Track & Ráil.lua"));
        let snapshot = next();
        let info = snapshot.store.asset_info(&id).unwrap();
        assert_eq!(info.status, AssetStatus::Ready);
        assert_eq!(snapshot.store.script(&id), Some(OBJECT_LUA_TEMPLATE));
        assert_eq!(
            fs::read_to_string(root.join(&relative)).unwrap(),
            OBJECT_LUA_TEMPLATE
        );
        assert!(directory.join("Track & Ráil.lua.rotmeta").is_file());
        let visual = create("Door.vscript", &snapshot);
        assert!(visual.errors.is_empty(), "{visual:?}");
        let (id, relative) = visual.created_script.unwrap();
        assert_eq!(relative, folder.join("Door.vscript"));
        let snapshot = next();
        assert_eq!(
            snapshot.store.asset_info(&id).unwrap().status,
            AssetStatus::Ready
        );
        assert_eq!(
            snapshot.store.script(&id).unwrap(),
            ScriptTemplate::Visual.imported_text()
        );
        assert!(snapshot.store.script(&id).unwrap().contains("on_update"));

        let held = fs::File::open(root).unwrap();
        let launch = LaunchSpec {
            executable: "example-editor".into(),
            args: vec!["--new".into(), "{workspace}".into(), "{file}:{line}".into()],
        };
        let command = project_script_command(
            &snapshot.store,
            &held,
            &id,
            &relative,
            &launch,
            None,
            || true,
        )
        .unwrap();
        let expected = format!("{}:1", root.join(&relative).display());
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["--new", root.to_str().unwrap(), expected.as_str()]);
        fs::rename(root.join(&relative), directory.join("backup.lua")).unwrap();
        symlink(directory.join("Saved.lua"), root.join(&relative)).unwrap();
        assert!(project_script_command(
            &snapshot.store,
            &held,
            &id,
            &relative,
            &launch,
            None,
            || true
        )
        .is_err());
    }

    #[test]
    fn restores_missing_lua_and_wav_when_the_worker_confirms_the_same_identity() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\0\0";
        for (path, bytes) in [
            ("Assets/Signal.lua", b"return {}\r\n".as_slice()),
            ("Assets/Bell.wav", wav.as_slice()),
        ] {
            fs::write(root.join(path), bytes).unwrap();
        }
        let worker = ProjectAssets::start(root.to_owned(), &Context::default()).unwrap();
        let next = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(update) = worker.take_update() {
                    break update.unwrap();
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let initial = next();
        let records: Vec<_> = initial.store.infos().cloned().collect();
        assert_eq!(records.len(), 2);
        for record in records {
            let source = root.join(&record.source);
            let original = fs::read(&source).unwrap();
            let sidecar = root.join(format!("{}.rotmeta", record.source));
            let original_sidecar = fs::read(&sidecar).unwrap();
            let sidecar_ino = fs::metadata(&sidecar).unwrap().ino();

            fs::remove_file(&source).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut snapshot = next();
            while snapshot.store.missing_source_restore_available(&record.id) != Some(true) {
                assert!(Instant::now() < deadline);
                snapshot = next();
            }
            let result = worker
                .file_action(
                    FileAction::RestoreMissingSource {
                        id: record.id.clone(),
                    },
                    snapshot.store.state_identity(),
                )
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            assert!(result.errors.is_empty(), "{:?}", result.errors);
            let accepted = next();
            let ready = accepted.store.asset_info(&record.id).unwrap();
            assert_eq!(ready.source, record.source);
            assert_eq!(ready.hash, record.hash);
            assert_eq!(ready.status, AssetStatus::Ready);
            assert_eq!(fs::read(&source).unwrap(), original);
            assert_eq!(fs::read(&sidecar).unwrap(), original_sidecar);
            assert_eq!(fs::metadata(&sidecar).unwrap().ino(), sidecar_ino);
        }
    }

    #[test]
    fn restore_rejects_altered_bytes_and_sidecar_and_never_replaces_a_competing_source() {
        use std::os::unix::fs::symlink;
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir_all(root.join("Assets/Code")).unwrap();
        let source = root.join("Assets/Code/signal.lua");
        let sidecar = root.join("Assets/Code/signal.lua.rotmeta");
        let original_sidecar = b"{\n  \"id\": \"signal\"\n}\n";
        fs::write(&sidecar, original_sidecar).unwrap();
        fs::write(&source, "return {}\n").unwrap();
        let mut store = AssetStore::open(root).unwrap();
        store.import("signal", "Assets/Code/signal.lua").unwrap();
        fs::remove_file(&source).unwrap();
        let store = AssetStore::open(root).unwrap();
        let held = fs::File::open(root).unwrap();
        let (cache, _) = store.missing_source_restore_cache("signal").unwrap();
        let cache = root.join(cache);
        let original_cache = fs::read(&cache).unwrap();
        fs::write(&cache, b"return []\n").unwrap();
        assert!(restore_missing_source(&store, &held, "signal", || true)
            .unwrap_err()
            .contains("SHA-256"));
        assert!(!source.exists());
        let reopened = AssetStore::open(root).unwrap();
        assert_eq!(
            reopened.missing_source_restore_available("signal"),
            Some(false)
        );
        fs::write(&cache, original_cache).unwrap();

        fs::write(&sidecar, br#"{"id":"unrelated"}"#).unwrap();
        assert!(restore_missing_source(&store, &held, "signal", || true)
            .unwrap_err()
            .contains("sidecar"));
        assert!(!source.exists());
        fs::write(&sidecar, original_sidecar).unwrap();

        let dir = root.join("Assets/Code");
        let moved = root.join("Assets/Old Code");
        fs::rename(&dir, &moved).unwrap();
        symlink(&moved, &dir).unwrap();
        assert!(restore_missing_source(&store, &held, "signal", || true).is_err());
        assert!(!moved.join("signal.lua").exists());
        fs::remove_file(&dir).unwrap();
        fs::rename(&moved, &dir).unwrap();

        assert!(restore_missing_source(&store, &held, "signal", || {
            fs::write(&source, "competing source").unwrap();
            true
        })
        .unwrap_err()
        .contains("already exists"));
        assert_eq!(fs::read(&source).unwrap(), b"competing source");
        assert_eq!(fs::read(&sidecar).unwrap(), original_sidecar);

        fs::remove_file(&source).unwrap();
        assert!(restore_missing_source(&store, &held, "signal", || {
            fs::rename(&sidecar, dir.join("old-sidecar")).unwrap();
            fs::write(&sidecar, original_sidecar).unwrap();
            true
        })
        .unwrap_err()
        .contains("sidecar changed"));
        assert!(!source.exists());
    }

    #[test]
    fn error_location_opens_as_one_argument_only_when_run_bytes_match() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let path = Path::new("Assets/Code & Rail.lua");
        fs::create_dir(root.join("Assets")).unwrap();
        fs::write(root.join(path), "return {}\n").unwrap();
        let mut store = AssetStore::open(root).unwrap();
        store.import("rail", path.to_str().unwrap()).unwrap();
        let held = fs::File::open(root).unwrap();
        let launch = LaunchSpec {
            executable: "example-editor".into(),
            args: vec!["--new".into(), "{file}:{line}".into()],
        };
        let location = ScriptLocation {
            expected_hash: store.asset_info("rail").unwrap().hash.clone().unwrap(),
            line: Some(8),
        };
        let resolve = |location| {
            project_script_command(&store, &held, "rail", path, &launch, Some(location), || {
                true
            })
        };
        let absolute = root.join(path);
        let line = format!("{}:8", absolute.display());
        assert_eq!(
            resolve(&location).unwrap().get_args().collect::<Vec<_>>(),
            ["--new", &line]
        );
        let file_only = ScriptLocation {
            expected_hash: location.expected_hash.clone(),
            line: None,
        };
        assert_eq!(
            resolve(&file_only).unwrap().get_args().collect::<Vec<_>>(),
            ["--new", absolute.to_str().unwrap()]
        );

        // The watcher is deliberately held at the original Ready generation.
        fs::write(&absolute, "return []\n").unwrap();
        assert!(resolve(&location)
            .unwrap_err()
            .contains("changed since this error"));
        fs::remove_file(&absolute).unwrap();
        assert!(resolve(&location).is_err());
    }

    #[test]
    fn move_to_folder_waits_for_exact_catalog_and_preserves_the_pair() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let source = PathBuf::from("Assets/Meshes/Profile.obj");
        let destination = PathBuf::from("Assets/Archive/Profile.obj");
        fs::create_dir_all(root.join(source.parent().unwrap())).unwrap();
        fs::create_dir_all(root.join(destination.parent().unwrap())).unwrap();
        let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        fs::write(root.join(&source), bytes).unwrap();
        let sidecar = source.with_file_name("Profile.obj.rotmeta");
        let settings = r#"{"id":"profile","mesh_normal_policy":"authored_when_complete"}"#;
        fs::write(root.join(&sidecar), settings).unwrap();
        let dest_sidecar = destination.with_file_name("Profile.obj.rotmeta");
        fs::write(root.join(&dest_sidecar), "orphan sidecar").unwrap();
        std::os::unix::fs::symlink(root.join("Assets/Archive"), root.join("Assets/Link")).unwrap();

        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let snapshot = loop {
            if let Some(update) = worker.take_update() {
                break update.unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        };
        let pinned = snapshot.store.asset_info("profile").unwrap().clone();
        let run = |folder: &Path| {
            worker
                .file_action(
                    FileAction::Move {
                        id: "profile".into(),
                        source: source.clone(),
                        folder: folder.to_owned(),
                    },
                    snapshot.store.state_identity(),
                )
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .errors
        };
        assert!(run(Path::new("Assets/Link"))[0].contains("without symlinks"));
        assert!(
            run(destination.parent().unwrap())[0].contains("already contains Profile.obj.rotmeta")
        );
        assert_eq!(fs::read(root.join(&source)).unwrap(), bytes);
        assert_eq!(fs::read_to_string(root.join(&sidecar)).unwrap(), settings);
        assert_eq!(
            fs::read_to_string(root.join(&dest_sidecar)).unwrap(),
            "orphan sidecar"
        );
        fs::remove_file(root.join(&dest_sidecar)).unwrap();

        let gaps = run(destination.parent().unwrap());
        assert!(
            gaps.iter().any(|error| error.contains("Assets/Link")),
            "{gaps:?}"
        );
        assert!(root.join(&source).is_file());
        fs::remove_file(root.join("Assets/Link")).unwrap();
        let errors = run(destination.parent().unwrap());
        assert!(errors.is_empty(), "{errors:?}");
        let moved = worker.take_update().unwrap().unwrap();
        let info = moved.store.asset_info("profile").unwrap();
        assert_eq!(info.source, destination.to_str().unwrap());
        assert_eq!(info.status, AssetStatus::Ready);
        assert_eq!(info.hash, pinned.hash);
        assert_eq!(info.mesh_normal_policy, pinned.mesh_normal_policy);
        assert_eq!(fs::read(root.join(&destination)).unwrap(), bytes);
        assert_eq!(
            fs::read_to_string(root.join(&dest_sidecar)).unwrap(),
            settings
        );
        assert!(!root.join(&source).exists());
        assert!(!root.join(&sidecar).exists());
        let stale = run(Path::new("Assets"));
        assert!(stale[0].contains("catalog changed"));
    }

    /// Move to Folder… moves a texture, a model, an OBJ, a material, a
    /// material instance and a prefab. Each keeps its sidecar ID, so the
    /// saved scene, the instance's parent and the material's texture still
    /// resolve and no other file changes. A Lua module another script
    /// requires by path, and a file the project settings name, are refused
    /// by name and left in place.
    #[test]
    fn move_to_folder_keeps_every_kind_and_refuses_path_references() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let materials = examples.join("content/material-instances/Assets/Materials");
        fs::create_dir_all(root.join("Assets/Archive")).unwrap();
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 4, 4);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[200; 48])
                .unwrap();
        }
        let files: Vec<(&str, Vec<u8>)> = vec![
            ("Assets/wall.png", png),
            ("Assets/wall.png.rotmeta", br#"{"id":"wall"}"#.to_vec()),
            (
                "Assets/arm.glb",
                include_bytes!("../../../rot-assets/tests/fixtures/fbx/skinned_arm.glb").to_vec(),
            ),
            ("Assets/arm.glb.rotmeta", br#"{"id":"arm"}"#.to_vec()),
            ("Assets/tri.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec()),
            ("Assets/tri.obj.rotmeta", br#"{"id":"tri"}"#.to_vec()),
            (
                "Assets/Painted Metal.material.json",
                fs::read(materials.join("Painted Metal.material.json")).unwrap(),
            ),
            (
                "Assets/Painted Metal.material.json.rotmeta",
                fs::read(materials.join("Painted Metal.material.json.rotmeta")).unwrap(),
            ),
            (
                "Assets/Blue Paint.material.json",
                fs::read(materials.join("Blue Paint.material.json")).unwrap(),
            ),
            (
                "Assets/Blue Paint.material.json.rotmeta",
                fs::read(materials.join("Blue Paint.material.json.rotmeta")).unwrap(),
            ),
            (
                "Assets/Coin.prefab",
                fs::read(examples.join("rot-platformer/Assets/Coin.prefab")).unwrap(),
            ),
            ("Assets/Coin.prefab.rotmeta", br#"{"id":"coin-prefab"}"#.to_vec()),
            ("Assets/enemy.lua", b"return {}\n".to_vec()),
            ("Assets/enemy.lua.rotmeta", br#"{"id":"enemy"}"#.to_vec()),
            ("Assets/player.lua", b"local enemy = require(\"enemy\")\nreturn {}\n".to_vec()),
            ("Assets/player.lua.rotmeta", br#"{"id":"player"}"#.to_vec()),
            ("Assets/Title.ttf", b"not read".to_vec()),
            (
                ".rot-project.json",
                br#"{"player":{"localization":{"fonts":["Assets/Title.ttf"]}}}"#.to_vec(),
            ),
            (
                "level.scene.json",
                br#"{"objects":[{"mesh":"tri","material":"material-blue-paint","texture":"wall","prefab":"coin-prefab"}]}"#
                    .to_vec(),
            ),
        ];
        for (path, bytes) in &files {
            fs::write(root.join(path), bytes).unwrap();
        }
        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let next = || {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(update) = worker.take_update() {
                    break update.unwrap();
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let mut snapshot = next();
        let blue = snapshot
            .store
            .read_project_materials()
            .0
            .into_iter()
            .find(|material| material.source == "Assets/Blue Paint.material.json")
            .unwrap()
            .id;
        let scene = fs::read(root.join("level.scene.json")).unwrap();
        let settings = fs::read(root.join(".rot-project.json")).unwrap();
        for (id, leaf) in [
            ("wall", "wall.png"),
            ("arm", "arm.glb"),
            ("tri", "tri.obj"),
            ("material-painted-metal", "Painted Metal.material.json"),
            (blue.as_str(), "Blue Paint.material.json"),
            ("coin-prefab", "Coin.prefab"),
        ] {
            let source = PathBuf::from("Assets").join(leaf);
            let errors = worker
                .file_action(
                    FileAction::Move {
                        id: id.into(),
                        source: source.clone(),
                        folder: "Assets/Archive".into(),
                    },
                    snapshot.store.state_identity(),
                )
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .errors;
            assert!(errors.is_empty(), "{leaf}: {errors:?}");
            snapshot = next();
            let moved = format!("Assets/Archive/{leaf}");
            assert!(root.join(&moved).is_file() && root.join(format!("{moved}.rotmeta")).is_file());
            assert!(!root.join(&source).exists(), "{leaf}");
            let store = &snapshot.store;
            let found = store
                .asset_info(id)
                .map(|info| info.source.clone())
                .or_else(|| store.model(id).map(|model| model.source.clone()))
                .or_else(|| {
                    store
                        .read_project_materials()
                        .0
                        .into_iter()
                        .find(|material| material.id == id)
                        .map(|material| material.source)
                })
                .or_else(|| {
                    store
                        .read_project_prefabs()
                        .0
                        .into_iter()
                        .find(|prefab| prefab.id == id)
                        .map(|prefab| prefab.source)
                });
            assert_eq!(found.as_deref(), Some(moved.as_str()), "{leaf}");
        }
        // The instance still names its parent by ID and both still load.
        let (loaded, issues) = snapshot.store.read_project_materials();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(loaded.len(), 2);
        assert_eq!(fs::read(root.join("level.scene.json")).unwrap(), scene);
        assert_eq!(fs::read(root.join(".rot-project.json")).unwrap(), settings);
        assert!(snapshot.store.model("arm").is_some());

        // Path references are refused by name, and nothing moves.
        for (id, leaf, named) in [
            ("enemy", "enemy.lua", "Assets/player.lua"),
            ("", "Title.ttf", ".rot-project.json"),
        ] {
            let result = worker
                .file_action(
                    FileAction::Move {
                        id: id.into(),
                        source: PathBuf::from("Assets").join(leaf),
                        folder: "Assets/Archive".into(),
                    },
                    snapshot.store.state_identity(),
                )
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .errors;
            if leaf.ends_with(".lua") {
                assert!(result[0].contains(named), "{result:?}");
                assert!(result[0].contains("by its path"), "{result:?}");
            } else {
                // A font is not an imported asset and is not offered.
                assert!(!result.is_empty());
            }
            assert!(root.join("Assets").join(leaf).is_file());
            assert!(!root.join("Assets/Archive").join(leaf).exists());
        }
        assert_eq!(fs::read(root.join(".rot-project.json")).unwrap(), settings);
    }

    #[test]
    fn source_actions_preserve_identity_settings_and_recoverable_files() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let assets = root.join("Assets");
        fs::create_dir(&assets).unwrap();
        let source = assets.join("Prop.obj");
        let old = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        fs::write(&source, old).unwrap();
        let sidecar = assets.join("Prop.obj.rotmeta");
        let settings = r#"{"imports":[{"id":"flat","mesh_normal_policy":"flat"},{"id":"smooth","mesh_normal_policy":"authored_when_complete"}]}"#;
        fs::write(&sidecar, settings).unwrap();
        fs::write(assets.join("Taken.obj"), old).unwrap();
        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut snapshot = loop {
            if let Some(update) = worker.take_update() {
                break update.unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        };
        let run = |snapshot: &Snapshot, action| {
            worker
                .file_action(action, snapshot.store.state_identity())
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .errors
        };
        let command = |snapshot: &mut Snapshot, action| {
            let errors = run(snapshot, action);
            assert!(errors.is_empty(), "{errors:?}");
            *snapshot = worker.take_update().unwrap().unwrap();
        };
        command(
            &mut snapshot,
            FileAction::CreateFolder {
                parent: "Assets".into(),
                name: "Empty".into(),
            },
        );
        assert!(snapshot.folders.contains(&PathBuf::from("Assets/Empty")));

        let original = PathBuf::from("Assets/Prop.obj");
        command(&mut snapshot, FileAction::Duplicate(original.clone()));
        let copies: Vec<_> = snapshot
            .store
            .infos()
            .filter(|asset| asset.source == "Assets/Prop 2.obj")
            .collect();
        assert_eq!(copies.len(), 2);
        assert!(copies.iter().all(|copy| copy.id.starts_with("asset-")));
        assert_ne!(copies[0].mesh_normal_policy, copies[1].mesh_normal_policy);
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), settings);

        let failures = run(
            &snapshot,
            FileAction::Rename {
                source: original.clone(),
                stem: "Taken".into(),
            },
        );
        assert_eq!(failures.len(), 1);
        assert_eq!(fs::read(&source).unwrap(), old);
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), settings);

        command(
            &mut snapshot,
            FileAction::Rename {
                source: original,
                stem: "Renamed".into(),
            },
        );
        let renamed = PathBuf::from("Assets/Renamed.obj");
        assert!(!source.exists());
        assert!(!sidecar.exists());
        for id in ["flat", "smooth"] {
            assert_eq!(
                snapshot.store.asset_info(id).unwrap().source,
                "Assets/Renamed.obj"
            );
        }
        command(&mut snapshot, FileAction::Trash(renamed.clone()));
        assert!(!root.join(&renamed).exists());
        assert_eq!(
            snapshot.store.asset_info("flat").unwrap().status,
            rot_assets::AssetStatus::Missing
        );
        assert!(snapshot.store.mesh("flat").is_some());
        let trash = root
            .join(".rot-trash")
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let trashed_source = trash.join("Renamed.obj");
        let trashed_sidecar = trash.join("Renamed.obj.rotmeta");
        assert_eq!(fs::read(&trashed_source).unwrap(), old);
        assert_eq!(fs::read_to_string(&trashed_sidecar).unwrap(), settings);

        fs::rename(trashed_source, root.join(&renamed)).unwrap();
        fs::rename(trashed_sidecar, assets.join("Renamed.obj.rotmeta")).unwrap();
        command(&mut snapshot, FileAction::Reimport(renamed));
        assert_eq!(
            snapshot.store.asset_info("flat").unwrap().status,
            rot_assets::AssetStatus::Ready
        );
    }

    #[test]
    fn dropped_sources_share_reconciliation_and_preserve_existing_files() {
        let project = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        let root = project.path();
        let input = external.path().join("Crate.obj");
        let geometry = "v 0 0 0\nv 2 0 0\nv 0 2 0\nf 1 2 3\n";
        fs::write(&input, geometry).unwrap();
        let unsupported = external.path().join("notes.txt");
        fs::write(&unsupported, "Leave this outside the project.").unwrap();
        let oversized = external.path().join("Oversized.obj");
        fs::File::create(&oversized)
            .unwrap()
            .set_len(AssetStore::project_source_limit("Assets/Oversized.obj").unwrap() as u64 + 1)
            .unwrap();

        let folder = PathBuf::from("Assets/Props");
        let destination = root.join(&folder);
        fs::create_dir_all(&destination).unwrap();
        let original = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        fs::write(destination.join("Crate.obj"), original).unwrap();
        // A missing source still has an identity owned by this sidecar.
        fs::write(
            destination.join("Crate 2.obj.rotmeta"),
            r#"{"id":"reserved"}"#,
        )
        .unwrap();
        let escape = root.join("Assets/Link");
        symlink(external.path(), &escape).unwrap();
        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let result = worker
            .import_files(
                folder.clone(),
                vec![input.clone(), unsupported, oversized],
                Arc::default(),
            )
            .unwrap();
        let failures = result.recv_timeout(Duration::from_secs(5)).unwrap().errors;
        assert_eq!(failures.len(), 2, "{failures:?}");
        assert!(failures[0].contains("Rot imports OBJ"));
        assert!(failures[1].contains("import limit"));
        let snapshot = worker.take_update().unwrap().unwrap();
        let placed = snapshot
            .store
            .infos()
            .find(|info| info.source == "Assets/Props/Crate 3.obj")
            .unwrap();
        assert_eq!(
            snapshot.store.mesh(&placed.id).unwrap().vertices[1].position[0],
            2.0
        );
        assert_eq!(
            fs::read_to_string(destination.join("Crate.obj")).unwrap(),
            original
        );
        assert_eq!(
            fs::read_to_string(destination.join("Crate 3.obj")).unwrap(),
            geometry
        );
        assert_eq!(fs::read_to_string(input).unwrap(), geometry);
        assert!(!destination.join("Crate 2.obj").exists());
        assert!(!destination.join("notes.txt").exists());
        assert!(!destination.join("Oversized.obj").exists());
        let existing = destination.join("Crate 3.obj");
        let result = worker
            .import_files(folder, vec![existing], Arc::default())
            .unwrap();
        assert!(result
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .errors
            .is_empty());
        assert!(!destination.join("Crate 3 2.obj").exists());

        let cancelled = Arc::new(AtomicBool::new(true));
        let skipped = external.path().join("Skipped.obj");
        fs::write(&skipped, geometry).unwrap();
        let result = worker
            .import_files(PathBuf::from("Assets/Props"), vec![skipped], cancelled)
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(result.cancelled && result.errors.is_empty());
        assert!(!destination.join("Skipped.obj").exists());

        let another = external.path().join("Another.obj");
        fs::write(&another, geometry).unwrap();
        let result = worker
            .import_files(PathBuf::from("Assets/Link"), vec![another], Arc::default())
            .unwrap();
        assert_eq!(
            result
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .errors
                .len(),
            1
        );
        assert!(!external.path().join("Another 2.obj").exists());
    }

    #[test]
    fn sculpting_a_terrain_changes_its_file_and_mesh_and_reports_both_bytes() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let flat = rot_assets::Terrain {
            size: [16.0, 16.0],
            height: 10.0,
            columns: 9,
            rows: 9,
            heights: vec![0; 81],
            weights: None,
            holes: None,
        };
        let file = root.join("Assets/Field.terrain");
        let first = flat.to_bytes().unwrap();
        fs::write(&file, &first).unwrap();
        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let next = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(update) = worker.take_update() {
                    break update.unwrap();
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let mut snapshot = next();
        let run = |snapshot: &Snapshot, action: FileAction| {
            worker
                .file_action(action, snapshot.store.state_identity())
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
        };
        let brush = |center: [f32; 2]| rot_assets::TerrainBrush {
            mode: rot_assets::TerrainBrushMode::Raise,
            center,
            radius: 5.0,
            strength: 4.0,
            height: 0.0,
        };
        let top = |snapshot: &Snapshot| {
            let info = snapshot
                .store
                .infos()
                .find(|info| info.source == "Assets/Field.terrain")
                .expect("the terrain is an asset");
            // The middle sample of a 9 by 9 grid.
            snapshot.store.mesh_snapshots()[&info.id].vertices[40].position[1]
        };
        assert_eq!(top(&snapshot), 0.0);
        let stamp = |center| FileAction::SculptTerrain {
            source: "Assets/Field.terrain".into(),
            brushes: vec![brush(center)],
        };

        let sculpted = run(&snapshot, stamp([0.0, 0.0]));
        assert!(sculpted.errors.is_empty(), "{:?}", sculpted.errors);
        snapshot = next();
        let second = fs::read(&file).unwrap();
        assert_ne!(second, first);
        assert!((top(&snapshot) - 4.0).abs() < 1e-3, "{}", top(&snapshot));
        // The editor gets both versions of the file for its Undo history.
        let stroke = sculpted.terrain_stroke.expect("the stroke is reported");
        assert_eq!(stroke.source, Path::new("Assets/Field.terrain"));
        assert_eq!((&*stroke.before, &*stroke.after), (&*first, &*second));
        assert_eq!(stroke.label, crate::strings::Text::TerrainSculpt);

        // A stamp that reaches nothing says so and changes nothing.
        let missed = run(&snapshot, stamp([100.0, 0.0]));
        assert_eq!(
            missed.errors,
            [crate::strings::Text::TerrainSculptNothing.plain()],
            "{:?}",
            missed.errors
        );
        assert_eq!(fs::read(&file).unwrap(), second);
        assert!(missed.terrain_stroke.is_none());

        let again = run(&snapshot, stamp([0.0, 0.0]));
        assert!(again.errors.is_empty(), "{:?}", again.errors);
        snapshot = next();
        assert!((top(&snapshot) - 8.0).abs() < 1e-3, "{}", top(&snapshot));
        let stroke = again.terrain_stroke.expect("the stroke is reported");
        assert_eq!(&*stroke.before, &*second);
        assert_eq!(&*stroke.after, &*fs::read(&file).unwrap());

        // A stroke that only paints says so, for its history name.
        let painted = run(
            &snapshot,
            FileAction::SculptTerrain {
                source: "Assets/Field.terrain".into(),
                brushes: vec![rot_assets::TerrainBrush {
                    mode: rot_assets::TerrainBrushMode::Paint { layer: 1 },
                    strength: 1.0,
                    ..brush([0.0, 0.0])
                }],
            },
        );
        assert!(painted.errors.is_empty(), "{:?}", painted.errors);
        assert_eq!(
            painted.terrain_stroke.expect("reported").label,
            crate::strings::Text::HistoryPaintTerrain
        );
    }

    #[test]
    fn a_stroke_of_stamps_publishes_once_and_reports_one_stroke() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let flat = rot_assets::Terrain {
            size: [16.0, 16.0],
            height: 10.0,
            columns: 9,
            rows: 9,
            heights: vec![0; 81],
            weights: None,
            holes: None,
        };
        let file = root.join("Assets/Field.terrain");
        let first = flat.to_bytes().unwrap();
        fs::write(&file, &first).unwrap();
        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let next = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(update) = worker.take_update() {
                    break update.unwrap();
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let snapshot = next();
        let run = |snapshot: &Snapshot, action: FileAction| {
            worker
                .file_action(action, snapshot.store.state_identity())
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
        };
        let brush = |x: f32| rot_assets::TerrainBrush {
            mode: rot_assets::TerrainBrushMode::Raise,
            center: [x, 0.0],
            radius: 3.0,
            strength: 2.0,
            height: 0.0,
        };
        let stroke = |brushes: Vec<rot_assets::TerrainBrush>| FileAction::SculptTerrain {
            source: "Assets/Field.terrain".into(),
            brushes,
        };

        // An empty stroke and one over the cap are refused and write nothing.
        for brushes in [
            Vec::new(),
            vec![brush(0.0); rot_assets::MAX_TERRAIN_STROKE + 1],
        ] {
            let refused = run(&snapshot, stroke(brushes));
            assert_eq!(refused.errors.len(), 1, "{:?}", refused.errors);
            assert!(
                refused.errors[0].contains("1 to 256"),
                "{:?}",
                refused.errors
            );
            assert_eq!(fs::read(&file).unwrap(), first);
        }

        // Three stamps land in order in one write.
        let brushes = vec![brush(-4.0), brush(0.0), brush(4.0)];
        let sculpted = run(&snapshot, stroke(brushes.clone()));
        assert!(sculpted.errors.is_empty(), "{:?}", sculpted.errors);
        next();
        let mut expected = flat.clone();
        for brush in &brushes {
            expected.sculpt(brush).unwrap();
        }
        let written = rot_assets::Terrain::parse(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(written, expected);
        assert!(written.height_at(2, 4) > 0.0 && written.height_at(6, 4) > 0.0);

        // The whole stroke is one before and one after, for one Undo step.
        let stroke = sculpted.terrain_stroke.expect("the stroke is reported");
        assert_eq!(&*stroke.before, &*first);
        assert_eq!(&*stroke.after, &*fs::read(&file).unwrap());
    }

    #[test]
    fn create_terrain_writes_a_height_file_beside_the_image_and_imports_it() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        // A 3 by 2 gray image: black on the left, white on the right.
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 3, 2);
            encoder.set_color(png::ColorType::Grayscale);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&[0, 128, 255, 0, 128, 255])
                .unwrap();
        }
        fs::write(root.join("Assets/Hills.png"), &png).unwrap();
        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let next = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(update) = worker.take_update() {
                    break update.unwrap();
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let mut snapshot = next();
        let run = |snapshot: &Snapshot| {
            worker
                .file_action(
                    FileAction::CreateTerrain {
                        image: Some("Assets/Hills.png".into()),
                        settings: TerrainSettings::default(),
                    },
                    snapshot.store.state_identity(),
                )
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
        };
        let created = run(&snapshot);
        assert!(created.errors.is_empty(), "{:?}", created.errors);
        snapshot = next();
        let file = root.join("Assets/Hills.terrain");
        let terrain = rot_assets::Terrain::parse(&fs::read(&file).unwrap()).unwrap();
        assert_eq!((terrain.columns, terrain.rows), (3, 2));
        assert_eq!(
            (terrain.size, terrain.height),
            (NEW_TERRAIN_SIZE, NEW_TERRAIN_HEIGHT)
        );
        assert_eq!(terrain.heights[..3], [0, 32896, 65535]);
        let info = snapshot
            .store
            .infos()
            .find(|info| info.source == "Assets/Hills.terrain")
            .expect("the terrain is an asset");
        assert_eq!(info.kind, rot_assets::AssetKind::Mesh);
        let mesh = &snapshot.store.mesh_snapshots()[&info.id];
        assert_eq!((mesh.vertices.len(), mesh.indices.len()), (6, 12));
        assert_eq!(mesh.vertices[2].position, [32.0, 8.0, -32.0]);

        // A second run refuses to overwrite the file.
        let again = run(&snapshot);
        assert_eq!(again.errors.len(), 1, "{:?}", again.errors);
        assert!(
            again.errors[0].contains("already exists"),
            "{:?}",
            again.errors
        );
        assert_eq!(
            rot_assets::Terrain::parse(&fs::read(&file).unwrap()).unwrap(),
            terrain
        );
    }

    #[test]
    fn create_terrain_without_an_image_writes_a_flat_terrain_and_numbers_the_next() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let next = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(update) = worker.take_update() {
                    break update.unwrap();
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let mut snapshot = next();
        let run = |snapshot: &Snapshot, settings| {
            worker
                .file_action(
                    FileAction::CreateTerrain {
                        image: None,
                        settings,
                    },
                    snapshot.store.state_identity(),
                )
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
        };
        // No Assets folder yet: the first terrain makes it.
        let created = run(&snapshot, TerrainSettings::default());
        assert!(created.errors.is_empty(), "{:?}", created.errors);
        snapshot = next();
        let (id, source) = created.created_terrain.expect("the mesh imported");
        assert_eq!(source, Path::new("Assets/Terrain.terrain"));
        let terrain = rot_assets::Terrain::parse(&fs::read(root.join(&source)).unwrap()).unwrap();
        assert_eq!(
            terrain,
            rot_assets::Terrain::flat(
                NEW_TERRAIN_SIZE,
                NEW_TERRAIN_HEIGHT,
                NEW_TERRAIN_SAMPLES,
                NEW_TERRAIN_SAMPLES
            )
            .unwrap()
        );
        assert_eq!((terrain.columns, terrain.rows), (129, 129));
        let mesh = &snapshot.store.mesh_snapshots()[&id];
        assert_eq!(mesh.vertices.len(), 129 * 129);
        assert!(mesh
            .vertices
            .iter()
            .all(|vertex| (vertex.position[1] - 2.0).abs() < 1e-3));

        // The next one takes the next free name, and honours its settings.
        let small = TerrainSettings {
            size: Some([8.0, 4.0]),
            height: Some(2.0),
            columns: Some(3),
            rows: Some(5),
        };
        let second = run(&snapshot, small);
        assert!(second.errors.is_empty(), "{:?}", second.errors);
        let (_, source) = second.created_terrain.unwrap();
        assert_eq!(source, Path::new("Assets/Terrain 2.terrain"));
        let terrain = rot_assets::Terrain::parse(&fs::read(root.join(&source)).unwrap()).unwrap();
        assert_eq!(
            (terrain.size, terrain.height, terrain.columns, terrain.rows),
            ([8.0, 4.0], 2.0, 3, 5)
        );
        assert_eq!(
            fs::read(root.join("Assets/Terrain.terrain")).unwrap(),
            rot_assets::Terrain::flat(
                NEW_TERRAIN_SIZE,
                NEW_TERRAIN_HEIGHT,
                NEW_TERRAIN_SAMPLES,
                NEW_TERRAIN_SAMPLES
            )
            .unwrap()
            .to_bytes()
            .unwrap(),
            "the first file is untouched"
        );
    }

    #[test]
    fn create_rename_and_duplicate_material_preserve_double_extension() {
        assert_eq!(
            split_asset_filename("Steel.material.json"),
            Some(("Steel", "material.json"))
        );
        assert_eq!(
            material_filename("Brushed Steel").unwrap(),
            "Brushed Steel.material.json"
        );
        assert_eq!(
            material_filename("Brushed Steel.material.json").unwrap(),
            "Brushed Steel.material.json"
        );

        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let next = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(update) = worker.take_update() {
                    break update.unwrap();
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let mut snapshot = next();
        let created = worker
            .file_action(
                FileAction::CreateMaterial {
                    parent: "Assets".into(),
                    name: "Steel".into(),
                },
                snapshot.store.state_identity(),
            )
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(created.errors.is_empty(), "{:?}", created.errors);
        let (id, relative) = created.created_material.unwrap();
        assert_eq!(relative, Path::new("Assets/Steel.material.json"));
        snapshot = next();
        let steel = snapshot
            .materials
            .iter()
            .find(|file| file.id == id)
            .expect("created material in snapshot");
        assert_eq!(steel.source, "Assets/Steel.material.json");
        assert!(root.join("Assets/Steel.material.json.rotmeta").is_file());

        let dup = worker
            .file_action(
                FileAction::Duplicate(PathBuf::from("Assets/Steel.material.json")),
                snapshot.store.state_identity(),
            )
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(dup.errors.is_empty(), "{:?}", dup.errors);
        snapshot = next();
        assert!(root.join("Assets/Steel 2.material.json").is_file());
        assert!(snapshot
            .materials
            .iter()
            .any(|file| file.source == "Assets/Steel 2.material.json" && file.id != id));

        let ren = worker
            .file_action(
                FileAction::Rename {
                    source: PathBuf::from("Assets/Steel.material.json"),
                    stem: "Brass".into(),
                },
                snapshot.store.state_identity(),
            )
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(ren.errors.is_empty(), "{:?}", ren.errors);
        snapshot = next();
        assert!(!root.join("Assets/Steel.material.json").exists());
        assert!(!root.join("Assets/Steel.material.json.rotmeta").exists());
        assert!(root.join("Assets/Brass.material.json").is_file());
        assert!(root.join("Assets/Brass.material.json.rotmeta").is_file());
        assert!(snapshot
            .materials
            .iter()
            .any(|file| file.id == id && file.source == "Assets/Brass.material.json"));
    }

    #[test]
    fn create_rename_and_move_an_animation_clip_keep_its_id() {
        assert_eq!(
            split_asset_filename("Bob.anim.json"),
            Some(("Bob", "anim.json"))
        );
        assert_eq!(animation_clip_filename("Bob").unwrap(), "Bob.anim.json");
        assert_eq!(
            animation_clip_filename("Bob.anim.json").unwrap(),
            "Bob.anim.json"
        );
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir_all(root.join("Assets/Motion")).unwrap();
        let ctx = Context::default();
        let worker = ProjectAssets::start(root.to_owned(), &ctx).unwrap();
        let next = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(update) = worker.take_update() {
                    break update.unwrap();
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let mut snapshot = next();
        let act = |action, snapshot: &Snapshot| {
            let result = worker
                .file_action(action, snapshot.store.state_identity())
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            assert!(result.errors.is_empty(), "{:?}", result.errors);
        };
        act(
            FileAction::CreateAnimationClip {
                parent: "Assets".into(),
                name: "Bob".into(),
            },
            &snapshot,
        );
        snapshot = next();
        assert_eq!(snapshot.clips.len(), 1, "{:?}", snapshot.issues);
        let id = snapshot.clips[0].id.clone();
        assert_eq!(snapshot.clips[0].source, "Assets/Bob.anim.json");
        assert_eq!(
            rot_scene::animation_clip::AnimationClip::read_json(&snapshot.clips[0].bytes).unwrap(),
            Default::default(),
            "a new clip is empty"
        );
        act(
            FileAction::Rename {
                source: "Assets/Bob.anim.json".into(),
                stem: "Float".into(),
            },
            &snapshot,
        );
        snapshot = next();
        assert_eq!(
            (
                snapshot.clips[0].id.as_str(),
                snapshot.clips[0].source.as_str()
            ),
            (id.as_str(), "Assets/Float.anim.json")
        );
        act(
            FileAction::Move {
                id: id.clone(),
                source: "Assets/Float.anim.json".into(),
                folder: "Assets/Motion".into(),
            },
            &snapshot,
        );
        snapshot = next();
        assert_eq!(
            (
                snapshot.clips[0].id.as_str(),
                snapshot.clips[0].source.as_str()
            ),
            (id.as_str(), "Assets/Motion/Float.anim.json"),
            "a player names the clip by this ID, so it still finds it"
        );
        assert!(root.join("Assets/Motion/Float.anim.json.rotmeta").is_file());
    }
}
