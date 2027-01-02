//! Stage a runnable cooked creation and publish a folder or archive atomically.
#[cfg(target_os = "linux")]
use super::build_archive;
use super::component_workspace::editor_scripts::ProjectScripts;
use super::project_picker::{self, BrowseKind, BrowseResult};
use crate::{
    editor_theme,
    platform::build as host_build,
    strings::Text,
    ui_kit::{
        self,
        tokens::{CONTROL_HEIGHT, MIN_HIT, SPACE_L, SPACE_S},
    },
};
use eframe::egui;
use rot_app::creation::{
    BuildScene, CreationManifest, DrawDependencies, PlayerWindow, RuntimeScene, SceneCatalog,
    StartupTransition, DESCRIPTOR_NAME, FORMAT, LANGUAGE_ASSETS_DIRECTORY, NO_ANIMATION_VERSION,
    NO_AUDIO_VERSION, SCENE_CATALOG_NAME, STARTUP_TARGET_DIRECTORY, STARTUP_TRANSITION_NAME,
    VERSION,
};
use rot_assets::{cook_cache::CookCache, AssetStore};
use rot_scene::component_scene::{ComponentSession, SavedComponentPin};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(test)]
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU8, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, Instant};

mod addressed;
mod atlases;
mod cook;
mod language_assets;
mod notice;
mod play_check;
pub(super) mod play_players;
mod project_request;
mod publish;
mod requested;
mod scripts;
use cook::{SceneDependencies, COOKED_SCENE_NAME};
use host_build::APPLICATION;
pub(super) use host_build::PLAYER;
use notice::{BuildStage, ResultReport};
#[cfg(test)]
pub(crate) use project_request::build_project;
#[cfg(test)]
pub(crate) use project_request::left_out_warning;
pub(super) use project_request::several_scenes;
pub(crate) use project_request::{
    build_project_with, installed_player, BuildRun, ConfiguredProject, ProjectBuild,
    ProjectBuildError,
};
pub(super) use requested::RequestedBuild;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum OutputFormat {
    #[default]
    Folder,
    #[cfg(target_os = "linux")]
    LinuxArchive,
}

impl OutputFormat {
    const AVAILABLE: &'static [Self] = &[
        Self::Folder,
        #[cfg(target_os = "linux")]
        Self::LinuxArchive,
    ];

    fn is_archive(self) -> bool {
        self != Self::Folder
    }

    fn label(self) -> Text {
        match self {
            Self::Folder => Text::BuildFolderFormat,
            #[cfg(target_os = "linux")]
            Self::LinuxArchive => Text::BuildArchiveFormat,
        }
    }
    fn wire(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            #[cfg(target_os = "linux")]
            Self::LinuxArchive => "linux_archive",
        }
    }
    fn remembered(saved: super::project_startup::BuildFormat) -> Self {
        #[cfg(target_os = "linux")]
        use super::project_startup::BuildFormat;
        match saved {
            #[cfg(target_os = "linux")]
            BuildFormat::LinuxArchive => Self::LinuxArchive,
            _ => Self::Folder,
        }
    }

    fn to_remember(self) -> super::project_startup::BuildFormat {
        use super::project_startup::BuildFormat;
        match self {
            Self::Folder => BuildFormat::Folder,
            #[cfg(target_os = "linux")]
            Self::LinuxArchive => BuildFormat::LinuxArchive,
        }
    }

    fn update_path(self, path: &mut String) {
        match self {
            Self::Folder => {
                if let Some(base) = path.strip_suffix(".tar.gz") {
                    path.truncate(base.len());
                }
            }
            #[cfg(target_os = "linux")]
            Self::LinuxArchive if !path.ends_with(".tar.gz") => path.push_str(".tar.gz"),
            #[cfg(target_os = "linux")]
            Self::LinuxArchive => {}
        }
    }
}

enum BuildArtifact {
    Folder(FolderArtifact),
    #[cfg(target_os = "linux")]
    Archive(ArchiveArtifact),
}

impl BuildArtifact {
    fn take_check_warning(&mut self) -> Option<String> {
        match self {
            Self::Folder(artifact) => artifact.check_warning.take(),
            #[cfg(target_os = "linux")]
            Self::Archive(artifact) => artifact.check_warning.take(),
        }
    }
}

struct FolderArtifact {
    path: PathBuf,
    directory: host_build::PublishedFolder,
    check_warning: Option<String>,
}

impl FolderArtifact {
    fn path_to_open(&self) -> Result<&Path, Text> {
        if self.directory.matches(&self.path) {
            Ok(&self.path)
        } else {
            Err(Text::BuildFolderUnavailable)
        }
    }
}

#[cfg(target_os = "linux")]
struct ArchiveArtifact {
    path: PathBuf,
    bytes: u64,
    /// The archive's entries, read on the build thread after publishing.
    report: Option<crate::build_size::SizeReport>,
    check_warning: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BuildFailureKind {
    InvalidDestination,
    DestinationOccupied,
    DestinationInAssets,
    ParentUnavailable,
    PlayerUnavailable,
    SceneUnavailable,
    AssetUnavailable,
    /// A build script stopped the build or failed.
    ScriptStopped,
    BuildFailed,
    LaunchFailed,
}

impl BuildFailureKind {
    fn feedback(self) -> (&'static str, Text, Text) {
        match self {
            Self::InvalidDestination => (
                "invalid_destination",
                Text::BuildInvalidDestination,
                Text::BuildChooseAbsolutePath,
            ),
            Self::DestinationOccupied => (
                "destination_occupied",
                Text::BuildDestinationOccupied,
                Text::BuildChooseNewFolder,
            ),
            Self::DestinationInAssets => (
                "destination_in_assets",
                Text::BuildDestinationInAssets,
                Text::BuildChooseOutsideAssets,
            ),
            Self::ParentUnavailable => (
                "parent_unavailable",
                Text::BuildParentUnavailable,
                Text::BuildChooseWritableParent,
            ),
            Self::PlayerUnavailable => (
                "player_unavailable",
                Text::BuildPlayerUnavailable,
                Text::BuildInstallPlayer,
            ),
            Self::SceneUnavailable => (
                "scene_unavailable",
                Text::BuildSceneUnavailable,
                Text::ComponentSaveBeforeBuild,
            ),
            Self::AssetUnavailable => (
                "asset_unavailable",
                Text::BuildAssetUnavailable,
                Text::BuildFixAsset,
            ),
            Self::ScriptStopped => (
                "build_script",
                Text::BuildScriptStopped,
                Text::BuildScriptRecovery,
            ),
            Self::BuildFailed => ("build_failed", Text::BuildFailed, Text::BuildCheckDetails),
            Self::LaunchFailed => (
                "launch_failed",
                Text::BuildLaunchFailed,
                Text::BuildRunManually,
            ),
        }
    }

    fn detail(self, diagnostic: impl ToString) -> BuildFailure {
        BuildFailure {
            kind: self,
            diagnostic: diagnostic.to_string(),
        }
    }
}

#[derive(Debug)]
struct BuildFailure {
    kind: BuildFailureKind,
    diagnostic: String,
}

impl BuildFailure {
    fn at_transition_target(self, scene: &str) -> Self {
        self.kind.detail(format!(
            "Start Transition destination {scene}: {}",
            self.diagnostic
        ))
    }
}

#[derive(Debug)]
enum PublishError {
    Cancelled,
    Failed(BuildFailure),
}

impl From<BuildFailure> for PublishError {
    fn from(failure: BuildFailure) -> Self {
        Self::Failed(failure)
    }
}

impl From<String> for PublishError {
    fn from(diagnostic: String) -> Self {
        BuildFailure::from(diagnostic).into()
    }
}

impl From<String> for BuildFailure {
    fn from(diagnostic: String) -> Self {
        Self {
            kind: BuildFailureKind::BuildFailed,
            diagnostic,
        }
    }
}

use super::script_prefab_assets::ScriptPrefabs;
mod fonts;
mod payloads;
mod placed_prefabs;
use fonts::{pack_fonts, PACKED_FONTS};
use placed_prefabs::PlacedPrefabs;
#[cfg(test)]
#[path = "component_build/placed_prefab_tests.rs"]
mod placed_prefab_tests;

struct BuildRequest {
    game_name: Option<String>,
    player: PlayerWindow,
    input: rot_scene::input::InputSettings,
    audio: rot_scene::audio_mixer::AudioMixerSettings,
    physics: rot_scene::physics_settings::PhysicsSettings,
    game_variables: Vec<rot_scene::game_variables::GameVariable>,
    shader_values: Vec<rot_scene::shader_values::ShaderValue>,
    /// The project's Input Actions, given to the cooked scene.
    actions: rot_scene::input::ActionMap,
    project_root: PathBuf,
    project_owner: super::project_startup::ProjectDirectory,
    source: SavedComponentPin,
    bake_scripts: bool,
    scene: RuntimeScene,
    dependencies: DrawDependencies,
    assets: Option<rot_assets::ExportSnapshot>,
    script_prefabs: ScriptPrefabs,
    placed_prefabs: PlacedPrefabs,
    transition: Option<(StartupTransition, Box<BuildRequest>)>,
    catalog: Option<(SceneCatalog, Vec<(String, BuildRequest)>)>,
    run_lifecycle: bool,
    /// A Development Build. Only the root descriptor carries it; the cook
    /// identity does not, so both kinds share cooked scenes.
    development: bool,
    play_check: Option<play_check::BuildPlayCheck>,
    /// The project's `strings.csv`: the bytes to copy and their parse.
    strings: Option<(Arc<[u8]>, Arc<rot_scene::localization::StringTable>)>,
    /// The project's `localized-assets.csv`: the bytes to copy and their parse.
    language_file: Option<super::project_startup::language_assets::LanguageAssetsFile>,
    /// What other languages use instead of this scene's pictures and sounds.
    language_assets: language_assets::Packed,
    /// The Sprite Atlas files with a picture that this scene draws.
    atlases: atlases::Atlases,
    /// What the project's addresses bring. Only the request for the whole
    /// game has it.
    addressed: Option<addressed::AddressedBuild>,
    /// The same for the scripts of a scene as the build tries it out.
    loads: Option<Arc<rot_behavior::addressed::Addressed>>,
    /// The project's `build` functions, when a person allowed them.
    scripts: Option<scripts::BuildScripts>,
}

impl BuildRequest {
    #[cfg(test)]
    fn capture(
        session: &ComponentSession,
        store: Option<&AssetStore>,
    ) -> Result<Self, BuildFailure> {
        Self::capture_with(session, store, None)
    }

    /// `languages` is the project's `localized-assets.csv`.
    fn capture_with(
        session: &ComponentSession,
        store: Option<&AssetStore>,
        languages: Option<&super::project_startup::language_assets::LanguageAssetsFile>,
    ) -> Result<Self, BuildFailure> {
        let source = session.saved_pin().ok_or_else(|| {
            BuildFailureKind::SceneUnavailable.detail("Save the scene before building.")
        })?;
        let project_root = store
            .map_or_else(
                || source.path().parent().expect("saved scene has a parent"),
                AssetStore::root,
            )
            .to_owned();
        let project_owner = super::project_startup::ProjectDirectory::capture(&project_root)
            .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?;
        let actions = project_owner
            .observe()
            .and_then(|observed| observed.input_actions())
            .map_err(|error| BuildFailureKind::SceneUnavailable.detail(error))?;
        let placed_prefabs = PlacedPrefabs::capture(&source, store)?;
        let mut authored = placed_prefabs.materialize(&source)?;
        authored.actions.clone_from(&actions);
        let kinematic_file = authored
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .any(|component| {
                component.enabled
                    && matches!(
                        component.kind,
                        rot_scene::component_scene::Component::Script {
                            source_kind: Some(_),
                            movement: rot_scene::component_scene::ScriptMovement::KinematicSphere,
                            ..
                        }
                    )
            });
        let script_ids = authored
            .script_asset_ids()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let script_prefabs = ScriptPrefabs::capture(&authored, store)
            .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?;
        let resolved = super::script_assets::resolved(&authored, store, false, &script_prefabs)
            .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?;
        let bake_scripts = resolved.is_some();
        let runtime = resolved.unwrap_or(authored);
        let scene = RuntimeScene::from_components_checked(Box::new(runtime))
            .map_err(|error| BuildFailure::from(error.to_string()))?;
        if kinematic_file {
            rot_behavior::validate_kinematic_component_scene(scene.scene())
                .map_err(|error| BuildFailure::from(format!("Kinematic Sphere: {error}")))?;
        }
        let mut dependencies = scene
            .draw_dependencies()
            .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?;
        dependencies.include_available_lods(store);
        let animations = scene
            .active_animation_clip_ids()
            .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error.to_string()))?;
        let sounds = scene.sound_asset_references();
        let language_assets =
            languages.map_or_else(language_assets::Packed::default, |(_, table)| {
                language_assets::Packed::collect(
                    table,
                    &dependencies.texture_roles,
                    &sounds.assets,
                    store,
                )
            });
        let atlases = atlases::Atlases::collect(store, scene.scene(), &dependencies);
        let ids = dependencies
            .meshes
            .iter()
            .chain(atlases.ids())
            .chain(dependencies.texture_roles.keys())
            .chain(&sounds.assets)
            .chain(language_assets.ids())
            .chain(&script_ids)
            .cloned()
            .chain(
                store
                    .into_iter()
                    .flat_map(super::script_assets::module_ids)
                    .map(str::to_owned),
            )
            .chain(animations)
            .chain(script_prefabs.scripts().map(str::to_owned))
            .collect::<std::collections::BTreeSet<_>>();
        let assets = if ids.is_empty() {
            None
        } else {
            Some(
                store
                    .ok_or_else(|| BuildFailureKind::AssetUnavailable.detail("No asset store."))?
                    .export_snapshot(&ids)
                    .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?,
            )
        };
        Ok(Self {
            game_name: None,
            player: PlayerWindow::default(),
            input: Default::default(),
            audio: Default::default(),
            physics: Default::default(),
            game_variables: Vec::new(),
            shader_values: Vec::new(),
            actions,
            strings: None,
            language_file: languages.cloned(),
            language_assets,
            atlases,
            addressed: None,
            loads: None,
            scripts: None,
            project_root,
            project_owner,
            source,
            bake_scripts,
            scene,
            dependencies,
            assets,
            script_prefabs,
            placed_prefabs,
            transition: None,
            catalog: None,
            run_lifecycle: true,
            development: false,
            play_check: None,
        })
    }

    #[cfg(test)]
    fn publish(
        self,
        destination: &Path,
        player: &Path,
        cancel: &AtomicBool,
    ) -> Result<PathBuf, PublishError> {
        match self.publish_output(destination, player, cancel, OutputFormat::Folder, |_| {})? {
            BuildArtifact::Folder(folder) => Ok(folder.path.join(APPLICATION)),
            #[cfg(target_os = "linux")]
            BuildArtifact::Archive(_) => unreachable!("folder request"),
        }
    }
}

/// How long the last build ran, and when it ended.
struct BuildEnd {
    elapsed: Duration,
    at: Instant,
}

enum BuildOutcome {
    Cancelled,
    Failed(BuildFailure),
    Built,
    Launched,
    LaunchFailed(BuildFailure),
}

#[derive(Default)]
pub(super) struct BuildUi {
    path: Option<String>,
    default_path: PathBuf,
    browse_result: Option<mpsc::Receiver<BrowseResult>>,
    browse_error: Option<Text>,
    format: OutputFormat,
    /// The Development Build tick.
    development: bool,
    /// Whether the build running or last finished is a Development Build.
    built_development: bool,
    /// Files, total size and largest files of the last published build.
    size_report: Option<crate::build_size::SizeReport>,
    #[cfg(target_os = "linux")]
    archive: Option<ArchiveArtifact>,
    folder: Option<FolderArtifact>,
    folder_open_error: Option<Text>,
    player_window: Option<(PlayerWindow, String)>,
    /// The build configuration, in a project that has more than one.
    configuration: Option<String>,
    startup: Option<StartupSelection>,
    focus: bool,
    worker: Option<BuildWorker>,
    requested: requested::RequestedBuilds,
    prefer_run: bool,
    outcome: Option<BuildOutcome>,
    ended: Option<BuildEnd>,
    finished_line: String,
    /// The last finished build's warnings: scenes left out, missing prefabs.
    warnings: Vec<String>,
    result_dismissed: bool,
    result_report: ResultReport,
    /// Where the last finished build writes its log on this computer.
    log_path: Option<PathBuf>,
    show_failure: bool,
    failure_hidden: bool,
    retained_failure: Option<FailedBuildDialog>,
    details_open: bool,
    /// Whether a person allowed the open project's scripts.
    scripts_allowed: bool,
    asking: scripts::Asking,
    script_log: scripts::ScriptLog,
    /// A test build has no player beside it.
    #[cfg(test)]
    test_player: Option<PathBuf>,
}

/// What a submitted dialog starts.
struct Submitted {
    run: bool,
    /// The project's files with `build` functions, and their text.
    scripts: Vec<(String, String)>,
    /// Why files in `Editor/` were left out unread.
    unread: Vec<String>,
}

/// Retry settings kept while a new Build dialog edits a separate destination.
struct FailedBuildDialog {
    path: String,
    default_path: PathBuf,
    format: OutputFormat,
    development: bool,
    startup: Option<StartupSelection>,
    player_window: Option<(PlayerWindow, String)>,
    prefer_run: bool,
    requested: bool,
}

// Reveal Tab targets from inside the form scroll area. Footer controls
// share the modal layer but remain outside the scrolling form.
fn reveal_focused_build_control(ui: &egui::Ui, control: &egui::Response) {
    if control.gained_focus() && !ui.clip_rect().contains_rect(control.rect) {
        control.scroll_to_me(None);
    }
}

fn build_dialog_id() -> egui::Id {
    egui::Id::unique("component_build")
}

struct BuildStartup {
    observed: super::project_startup::Observation,
    saved: Option<Box<ComponentSession>>,
    transition: Option<super::project_startup::TransitionInput>,
    scenes: Option<Vec<(String, ComponentSession)>>,
}

enum StartupSelection {
    Preparing {
        file: String,
        result: mpsc::Receiver<Result<Box<BuildStartup>, String>>,
    },
    Ready(Result<Box<BuildStartup>, String>),
}

impl StartupSelection {
    fn prepare(observed: Result<super::project_startup::Observation, String>) -> Self {
        let observed = match observed {
            Ok(observed) => observed,
            Err(error) => return Self::Ready(Err(error)),
        };
        let file = match observed.choice() {
            Ok(Some((file, _))) => file.to_owned(),
            Ok(None) | Err(_) => return Self::Ready(project_request::load_startup(observed)),
        };
        let (sender, result) = mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("rot-startup".into())
            .spawn(move || {
                let _ = sender.send(project_request::load_startup(observed));
            });
        match worker {
            Ok(_) => Self::Preparing { file, result },
            Err(error) => Self::Ready(Err(error.to_string())),
        }
    }
}

struct BuildWorker {
    result: mpsc::Receiver<Result<BuildArtifact, PublishError>>,
    cancel: Arc<AtomicBool>,
    stage: Arc<AtomicU8>,
    started: Instant,
    run: bool,
    request_id: Option<u64>,
    /// What this build will report beside its result.
    warnings: Vec<String>,
    log_path: Option<PathBuf>,
}

impl Drop for BuildWorker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// The Build dialog's first destination: a folder beside the project named
/// after it, so a build never lands in the project. Without a project, the
/// open scene's folder stands in for it.
/// A named build configuration adds its name.
pub(super) fn default_destination(
    project: Option<&Path>,
    scene: &Path,
    id: &str,
    configuration: Option<&str>,
) -> PathBuf {
    let suffix = configuration.map_or_else(String::new, |name| {
        format!("-{}", name.replace(|c| "<>:\"/\\|?*.".contains(c), "-"))
    });
    let root = project.map_or_else(
        || scene.parent().unwrap_or_else(|| Path::new(".")).to_owned(),
        Path::to_owned,
    );
    let root = root.canonicalize().unwrap_or(root);
    match (root.parent(), root.file_name()) {
        (Some(parent), Some(name)) => {
            parent.join(format!("{}{suffix}-build", name.to_string_lossy()))
        }
        _ => root.join(format!("{id}{suffix}-build")),
    }
}

impl BuildUi {
    pub(super) fn open(
        &mut self,
        path: &Path,
        id: &str,
        startup: Result<super::project_startup::Observation, String>,
    ) {
        if self.worker.is_some() {
            return;
        }
        self.cancel_unstarted_requested_build(None);
        if self.show_failure && self.ended.is_some() {
            if let Some(path) = self.path.take() {
                self.retained_failure = Some(FailedBuildDialog {
                    path,
                    default_path: std::mem::take(&mut self.default_path),
                    format: self.format,
                    development: self.development,
                    startup: self.startup.take(),
                    player_window: self.player_window.take(),
                    prefer_run: self.prefer_run,
                    requested: self.requested.failed_card,
                });
            }
        }
        self.requested.failed_card = false;
        self.asking = scripts::Asking::No;
        self.prefer_run = false;
        self.result_report = ResultReport::Closed;
        let id = startup
            .as_ref()
            .ok()
            .and_then(|startup| startup.choice().ok().flatten())
            .map_or(id, |(_, id)| id)
            .to_owned();
        self.player_window = None;
        let project = startup
            .as_ref()
            .ok()
            .map(|observed| observed.project_root().to_owned());
        let remembered = startup
            .as_ref()
            .ok()
            .and_then(|observed| observed.build_preferences().ok())
            .unwrap_or_default();
        let chosen = startup
            .as_ref()
            .ok()
            .and_then(|observed| observed.configuration())
            .map(|one| one.name().to_owned());
        self.configuration = startup
            .as_ref()
            .ok()
            .and_then(|observed| observed.configurations().ok())
            .filter(|all| all.names().len() > 1)
            .map(|_| {
                let default = super::project_startup::configurations::DEFAULT_CONFIGURATION;
                chosen.clone().unwrap_or_else(|| default.into())
            });
        // Project Settings says why a folder can't be used.
        let output = startup
            .as_ref()
            .ok()
            .and_then(|observed| observed.output_folder().ok().flatten());
        let startup = startup.and_then(|observed| {
            self.player_window = observed.choice().ok().and_then(|_| {
                observed
                    .player_window()
                    .ok()
                    .map(|player| (player.clone(), id.clone()))
            });
            observed.player_window()?;
            Ok(observed)
        });
        self.startup = Some(StartupSelection::prepare(startup));
        self.default_path = output.unwrap_or_else(|| {
            default_destination(project.as_deref(), path, &id, chosen.as_deref())
        });
        self.format = OutputFormat::remembered(remembered.format);
        self.development = remembered.development;
        let mut path = self.default_path.to_string_lossy().into_owned();
        self.format.update_path(&mut path);
        self.path = Some(path);
        self.reset_browse();
        self.focus = true;
        self.show_failure = false;
        self.failure_hidden = false;
        self.details_open = false;
    }

    pub(super) fn prefer_run(&mut self, run: bool) {
        self.prefer_run = run;
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn prefers_run(&self) -> bool {
        self.prefer_run
    }

    pub(super) fn progress(&self) -> Option<(Text, bool)> {
        let worker = self.worker.as_ref()?;
        let cancel = worker.cancel.load(Ordering::Relaxed);
        let status = if cancel {
            Text::BuildCancelling
        } else {
            BuildStage::load(&worker.stage).text()
        };
        Some((status, !cancel))
    }

    pub(super) fn cancel_progress(&self) {
        if let Some(worker) = &self.worker {
            worker.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn reset_browse(&mut self) {
        self.browse_result = None;
        self.browse_error = None;
    }

    fn change_destination_format(&mut self, path: &mut String) {
        self.reset_browse();
        self.format.update_path(path);
    }

    fn browse_kind(&self, path: &str) -> BrowseKind {
        let typed = Path::new(path.trim());
        let directory = typed
            .parent()
            .filter(|parent| parent.is_absolute())
            .or_else(|| typed.is_absolute().then_some(typed))
            .or_else(|| self.default_path.parent())
            .unwrap_or_else(|| Path::new("."))
            .to_owned();
        match self.format {
            OutputFormat::Folder => BrowseKind::BuildParent { directory },
            #[cfg(target_os = "linux")]
            OutputFormat::LinuxArchive => {
                let mut filename = typed
                    .file_name()
                    .filter(|name| *name != ".tar.gz")
                    .or_else(|| self.default_path.file_name())
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.format.update_path(&mut filename);
                BrowseKind::BuildArchive {
                    directory,
                    filename,
                }
            }
        }
    }

    fn poll_destination(&mut self, path: &mut String) -> bool {
        let Some(receiver) = &self.browse_result else {
            return false;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result.ok(),
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        self.browse_result = None;
        self.browse_error = None;
        match result {
            Some(None) => {}
            Some(Some(picked)) if picked.is_absolute() => {
                let picked = match self.format {
                    OutputFormat::Folder => picked.join(
                        Path::new(path.trim())
                            .file_name()
                            .or_else(|| self.default_path.file_name())
                            .unwrap_or_default(),
                    ),
                    #[cfg(target_os = "linux")]
                    OutputFormat::LinuxArchive => picked,
                };
                if let Some(text) = picked.to_str().filter(|_| picked.file_name().is_some()) {
                    text.clone_into(path);
                    if self.format.is_archive() {
                        self.format.update_path(path);
                    }
                } else {
                    self.browse_error = Some(Text::BuildBrowseUnavailable);
                }
            }
            _ => self.browse_error = Some(Text::BuildBrowseUnavailable),
        }
        true
    }

    pub(super) fn is_open(&self) -> bool {
        self.path.is_some() && self.worker.is_none() && !self.failure_hidden
    }

    /// The Console line for the last build.
    pub(super) fn status(&self) -> Option<(crate::console::Level, &str)> {
        use crate::console::Level;
        if self.worker.is_some() {
            return None;
        }
        Some(match self.outcome.as_ref()? {
            BuildOutcome::Cancelled => (Level::Info, Text::BuildCancelled.plain()),
            BuildOutcome::Failed(failure) if failure.kind == BuildFailureKind::ScriptStopped => {
                (Level::Error, failure.diagnostic.as_str())
            }
            BuildOutcome::Failed(failure) => (Level::Error, failure.kind.feedback().1.plain()),
            BuildOutcome::Built => (Level::Info, self.finished_line.as_str()),
            BuildOutcome::Launched => (Level::Info, Text::BuildLaunched.plain()),
            BuildOutcome::LaunchFailed(_) => (Level::Error, Text::BuildLaunchFailed.plain()),
        })
    }

    /// Where the last build was published, while it is still known.
    fn destination(&self) -> Option<&Path> {
        #[cfg(target_os = "linux")]
        if let Some(archive) = &self.archive {
            return Some(&archive.path);
        }
        self.folder.as_ref().map(|folder| folder.path.as_path())
    }

    /// Whole seconds a finished build took, rounded up so a fast build
    /// never reads "0 s".
    fn finished_seconds(elapsed: Duration) -> u64 {
        elapsed.as_millis().div_ceil(1000).max(1) as u64
    }

    pub(super) fn inspect(&self) -> serde_json::Value {
        use serde_json::json;

        let (state, published, failure) = match &self.outcome {
            _ if self.worker.as_ref().is_some_and(|worker| {
                BuildStage::load(&worker.stage) == BuildStage::CompressingArchive
            }) =>
            {
                ("compressing", false, None)
            }
            _ if self.worker.is_some() => ("building", false, None),
            _ if matches!(&self.startup, Some(StartupSelection::Preparing { .. })) => {
                ("preparing", false, None)
            }
            None => ("idle", false, None),
            Some(BuildOutcome::Cancelled) => ("cancelled", false, None),
            Some(BuildOutcome::Failed(failure)) => ("failed", false, Some(failure)),
            Some(BuildOutcome::Built) => ("built", true, None),
            Some(BuildOutcome::Launched) => ("launched", true, None),
            Some(BuildOutcome::LaunchFailed(failure)) => ("launch_failed", true, Some(failure)),
        };
        let failure = failure.map(|failure| {
            let (code, message, recovery) = failure.kind.feedback();
            let mut described =
                json!({"code":code, "message":message.plain(), "recovery":recovery.plain()});
            // The project's own message, without which nothing can be fixed.
            if failure.kind == BuildFailureKind::ScriptStopped {
                described["detail"] = failure.diagnostic.as_str().into();
            }
            described
        });
        #[cfg(target_os = "linux")]
        let archive_bytes = self
            .archive
            .as_ref()
            .map(|archive| archive.bytes.to_string());
        #[cfg(windows)]
        let archive_bytes = None::<String>;
        let mut result = json!({
            "state":state, "published":published, "failure":failure,
            "output_format":self.format.wire(), "archive_bytes":archive_bytes,
        });
        if let Some((player, scene_id)) = &self.player_window {
            result["player_window"] = super::project_startup::player_context(player, scene_id);
        }
        if published {
            if let (Some(destination), Some(ended)) = (self.destination(), &self.ended) {
                result["destination"] = destination.display().to_string().into();
                result["elapsed_ms"] = (ended.elapsed.as_millis() as u64).into();
            }
            result["development"] = self.built_development.into();
            if let Some(log_path) = &self.log_path {
                result["log_file"] = log_path.display().to_string().into();
            }
            if !self.warnings.is_empty() {
                result["warnings"] = json!(self.warnings);
            }
            if let Some(report) = &self.size_report {
                // Byte counts are decimal strings, as archive_bytes is.
                result["files"] = report.files.into();
                result["bytes"] = report.bytes.to_string().into();
                if let (files @ 1.., bytes) = report.languages {
                    result["language_files"] = files.into();
                    result["language_bytes"] = bytes.to_string().into();
                }
                if let Some(addressed) = &report.addressed {
                    let (named, more) = addressed.named();
                    result["addressed_files"] = addressed.files.into();
                    result["addressed_bytes"] = addressed.bytes.to_string().into();
                    result["addressed"] = named
                        .iter()
                        .map(|(name, bytes)| json!({"address": name, "bytes": bytes.to_string()}))
                        .collect();
                    if more > 0 {
                        result["addressed_more"] = more.into();
                    }
                }
                result["largest"] = report
                    .largest
                    .iter()
                    .map(|(path, bytes)| json!({"path": path, "bytes": bytes.to_string()}))
                    .collect();
            }
        }
        result
    }

    pub(super) fn poll(&mut self) {
        self.poll_requested_review();
        if let Some(StartupSelection::Preparing { result, .. }) = &self.startup {
            let completed = match result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(
                    "Startup preparation stopped. Close and reopen Build.".into(),
                )),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(completed) = completed {
                self.startup = Some(StartupSelection::Ready(completed));
            }
        }
        let Some(worker) = &self.worker else { return };
        let mut result = match worker.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(BuildFailureKind::BuildFailed
                .detail("The build worker stopped before reporting a result.")
                .into()),
        };
        let run = worker.run && !worker.cancel.load(Ordering::Relaxed);
        let request_id = worker.request_id;
        let mut warnings = worker.warnings.clone();
        if let Ok(artifact) = &mut result {
            warnings.extend(artifact.take_check_warning());
        }
        let log_path = worker.log_path.clone();
        self.ended = Some(BuildEnd {
            elapsed: worker.started.elapsed(),
            at: Instant::now(),
        });
        self.worker = None;
        self.folder = None;
        self.size_report = None;
        let outcome = match result {
            Ok(BuildArtifact::Folder(folder)) => {
                // A folder is listed here: stat calls only, once per build.
                self.size_report = crate::build_size::SizeReport::read(&folder.path, false).ok();
                let outcome = if run {
                    match folder.path_to_open() {
                        Ok(path) => Self::launch(&folder.directory, &path.join(APPLICATION)),
                        Err(error) => BuildOutcome::LaunchFailed(
                            BuildFailureKind::LaunchFailed.detail(error.plain()),
                        ),
                    }
                } else {
                    BuildOutcome::Built
                };
                #[cfg(windows)]
                let folder = {
                    let mut finished = folder;
                    finished.directory.finish_run();
                    finished
                };
                self.folder = Some(folder);
                outcome
            }
            #[cfg(target_os = "linux")]
            Ok(BuildArtifact::Archive(mut artifact)) => {
                self.size_report = artifact.report.take();
                self.archive = Some(artifact);
                BuildOutcome::Built
            }
            Err(PublishError::Cancelled) => BuildOutcome::Cancelled,
            Err(PublishError::Failed(failure)) => BuildOutcome::Failed(failure),
        };
        self.show_failure = matches!(&outcome, BuildOutcome::Failed(_));
        self.failure_hidden = self.show_failure;
        if matches!(&outcome, BuildOutcome::Failed(failure)
            if failure.kind == BuildFailureKind::ScriptStopped)
        {
            // The script's message says what to do.
            self.details_open = true;
        }
        self.focus = false;
        if !self.show_failure {
            self.path = None;
            self.startup = None;
        }
        self.finished_line.clear();
        let delivered = matches!(
            outcome,
            BuildOutcome::Built | BuildOutcome::Launched | BuildOutcome::LaunchFailed(_)
        );
        self.log_path = log_path.filter(|_| delivered);
        self.warnings = if matches!(outcome, BuildOutcome::Cancelled | BuildOutcome::Failed(_)) {
            Vec::new()
        } else {
            warnings
        };
        if let (BuildOutcome::Built, Some(destination), Some(ended)) =
            (&outcome, self.destination(), &self.ended)
        {
            self.finished_line = Text::BuildFinishedConsole
                .plain()
                .replace(
                    "{seconds}",
                    &Self::finished_seconds(ended.elapsed).to_string(),
                )
                .replace("{path}", &destination.display().to_string());
        }
        self.outcome = Some(outcome);
        if let Some(id) = request_id {
            self.record_requested_build(id);
        }
    }

    fn show_warnings(&self, ui: &mut egui::Ui) {
        for warning in &self.warnings {
            ui.label(
                egui::RichText::new(warning)
                    .size(ui_kit::tokens::TEXT_SMALL)
                    .color(editor_theme::colors(ui).warning),
            );
        }
    }

    /// Opens the published build folder, or the folder holding the archive.
    fn open_destination(&self) -> Result<(), Text> {
        #[cfg(target_os = "linux")]
        if let Some(archive) = self.archive.as_ref().filter(|_| self.folder.is_none()) {
            let parent = archive.path.parent().expect("published archive parent");
            if !archive
                .path
                .symlink_metadata()
                .is_ok_and(|metadata| metadata.is_file())
                || !parent
                    .canonicalize()
                    .is_ok_and(|resolved| resolved == parent)
            {
                return Err(Text::BuildArchiveUnavailable);
            }
            return Self::open_in_file_manager(parent);
        }
        let folder = self.folder.as_ref().ok_or(Text::BuildFolderUnavailable)?;
        folder.path_to_open().and_then(Self::open_in_file_manager)
    }

    fn open_in_file_manager(path: &Path) -> Result<(), Text> {
        host_build::open_folder(path).map_err(|_| Text::AssetOpenFileManagerError)
    }

    fn launch(folder: &host_build::PublishedFolder, application: &Path) -> BuildOutcome {
        match folder.launch(application) {
            Ok(()) => BuildOutcome::Launched,
            Err(error) => BuildOutcome::LaunchFailed(
                BuildFailureKind::LaunchFailed
                    .detail(format!("{}: {error}", application.display())),
            ),
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        session: &ComponentSession,
        assets: Option<&AssetStore>,
        draft_dirty: bool,
        assets_loading: bool,
    ) {
        if !self.is_open() {
            self.asking = scripts::Asking::No;
            return;
        }
        // The question stands in for the dialog, which keeps what it holds.
        if self.scripts_question().is_some() {
            return;
        }
        let Some(mut path) = self.path.take() else {
            return;
        };
        let requested_card = self.requested.review.is_some() || self.requested.failed_card;
        // A status button can open Build with the same Enter that the folder
        // field would see after taking focus.
        let allow_submit = !self.requested.failed_card && !self.focus;
        let chooser_owned = self.browse_result.is_some();
        if chooser_owned {
            ctx.input_mut(|input| {
                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            });
        }
        let mut close = false;
        let mut submit = None;
        egui::Modal::new(build_dialog_id())
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(ctx.content_rect().width().min(480.0) - 2.0 * SPACE_L);
                ui_kit::dialog_heading(ui, Text::ComponentBuildApplication.plain());
                let escape = !egui::Popup::is_any_open(ctx)
                    && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    });
                // Leave room for the dialog frame, footer and screen margins.
                let body_height = (ctx.content_rect().height()
                    - ui.min_rect().height()
                    - 2.0 * SPACE_L
                    - 2.0 * CONTROL_HEIGHT
                    - 2.0 * SPACE_S)
                    .max(CONTROL_HEIGHT);
                let (archive, saved, enter) =
                    ui_kit::dialog_body(ui, "build_setup_form", body_height, |ui| {
                        if let Some(request) = &self.requested.review {
                            ctx.request_repaint_after(requested::REVIEW_ORIGIN_INTERVAL);
                            let app = request
                                .app
                                .as_deref()
                                .map(crate::trust::display_name)
                                .unwrap_or_else(|| "an AI app".into());
                            let description = Text::BuildRequestedBy.plain().replace("{app}", &app);
                            ui.add(egui::Label::new(&description).truncate())
                                .on_hover_text(&description);
                        }
                        if let Some(name) = &self.configuration {
                            ui_kit::property_row(ui, Text::BuildConfiguration.plain(), |ui| {
                                ui.add(egui::Label::new(name).truncate())
                                    .on_hover_text(Text::BuildConfigurationDialogTip.plain());
                            });
                        }
                        let old_format = self.format;
                        ui_kit::property_row_with_label(
                            ui,
                            Text::BuildOutputFormat.plain(),
                            |ui, label| {
                                let focus = super::combo_focus::ComboFocus::capture(
                                    ui,
                                    "build_output_format",
                                );
                                let mut selected = false;
                                let response = egui::ComboBox::from_id_salt("build_output_format")
                                    .selected_text(self.format.label().plain())
                                    .show_ui(ui, |ui| {
                                        for &format in OutputFormat::AVAILABLE {
                                            if ui
                                                .selectable_value(
                                                    &mut self.format,
                                                    format,
                                                    format.label().plain(),
                                                )
                                                .clicked()
                                            {
                                                selected = true;
                                                ui.close();
                                            }
                                        }
                                    });
                                focus.restore(ui, &response.response, selected);
                                reveal_focused_build_control(ui, &response.response);
                                response.response.labelled_by(label);
                            },
                        );
                        if self.format != old_format {
                            self.change_destination_format(&mut path);
                        } else if self.poll_destination(&mut path) {
                            // A chooser result can arrive during the modal's sizing pass.
                            self.focus = true;
                        }
                        let archive = self.format.is_archive();
                        let label = ui.label(if archive {
                            Text::BuildArchiveFile.plain()
                        } else {
                            Text::ComponentBuildFolder.plain()
                        });
                        let browsing = self.browse_result.is_some();
                        let (edit, browse_clicked) = ui
                            .horizontal(|ui| {
                                let font = egui::TextStyle::Button.resolve(ui.style());
                                let browse_width = (ui
                                    .painter()
                                    .layout_no_wrap(
                                        Text::Browse.plain().into(),
                                        font,
                                        egui::Color32::PLACEHOLDER,
                                    )
                                    .size()
                                    .x
                                    + 2.0 * ui.spacing().button_padding.x)
                                    .max(MIN_HIT);
                                let width = (ui.available_width()
                                    - browse_width
                                    - ui.spacing().item_spacing.x)
                                    .max(40.0);
                                let edit = ui
                                    .add_enabled(
                                        !browsing,
                                        egui::TextEdit::singleline(&mut path).desired_width(width),
                                    )
                                    .labelled_by(label.id);
                                let browse = ui.add_enabled(
                                    !browsing && !chooser_owned,
                                    egui::Button::new(Text::Browse.plain()),
                                );
                                let browse = if archive {
                                    browse
                                } else {
                                    browse.on_hover_text(Text::BuildBrowseParentHint.plain())
                                };
                                reveal_focused_build_control(ui, &browse);
                                (edit, browse.clicked())
                            })
                            .inner;
                        let edit = edit.on_hover_text(path.as_str());
                        if !ui.is_sizing_pass() && edit.enabled() && std::mem::take(&mut self.focus)
                        {
                            edit.request_focus();
                        }
                        reveal_focused_build_control(ui, &edit);
                        if edit.changed() {
                            self.browse_error = None;
                        }
                        if browse_clicked {
                            self.browse_error = None;
                            self.browse_result =
                                Some(project_picker::browse(ctx.clone(), self.browse_kind(&path)));
                        }
                        if let Some(error) = self.browse_error {
                            ui.colored_label(editor_theme::colors(ui).error, error.plain());
                        }
                        let development = ui
                            .checkbox(&mut self.development, Text::BuildDevelopment.plain())
                            .on_hover_text(Text::BuildDevelopmentHint.plain());
                        reveal_focused_build_control(ui, &development);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(Text::BuildDevelopmentHint.plain())
                                    .size(ui_kit::tokens::TEXT_SMALL)
                                    .color(editor_theme::colors(ui).secondary),
                            )
                            .wrap(),
                        );
                        if assets_loading {
                            ui.weak(Text::ImportingAssets.plain());
                        }
                        let selection = match self.startup.as_ref().expect("opened Build") {
                            StartupSelection::Preparing { file, .. } => {
                                ui.label(format!("{}  {file}", Text::StartupScene.plain()));
                                ui.weak(Text::StartupPreparing.plain());
                                ctx.request_repaint_after(std::time::Duration::from_millis(16));
                                None
                            }
                            StartupSelection::Ready(result) => {
                                Some(result.as_ref().map_err(String::as_str).and_then(|startup| {
                                    startup
                                        .observed
                                        .choice()
                                        .map(|choice| (choice, startup.observed.project_root()))
                                }))
                            }
                        };
                        let saved = match selection {
                            Some(Ok((Some((file, _)), _))) => {
                                ui.label(format!("{}  {file}", Text::StartupScene.plain()));
                                true
                            }
                            Some(Ok((None, project_root))) => {
                                let saved = !draft_dirty && !session.is_dirty();
                                if !saved {
                                    ui.label(Text::ComponentSaveBeforeBuild.plain());
                                }
                                if let Some(file) = session.path() {
                                    let file = file.strip_prefix(project_root).unwrap_or(file);
                                    ui.label(format!(
                                        "{}  {}",
                                        Text::StartupScene.plain(),
                                        file.display()
                                    ));
                                }
                                saved
                            }
                            Some(Err(reason)) => {
                                let reason: String = reason.chars().take(240).collect();
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(reason)
                                            .color(editor_theme::colors(ui).error),
                                    )
                                    .wrap(),
                                );
                                false
                            }
                            None => false,
                        };
                        let missing_id = matches!(
                            &self.startup,
                            Some(StartupSelection::Ready(Ok(startup)))
                                if startup.observed.game_identity().is_none()
                        );
                        if missing_id {
                            ui.colored_label(
                                editor_theme::colors(ui).error,
                                Text::GameIdRequired.plain(),
                            );
                        }
                        if let Some((player, scene_id)) = &self.player_window {
                            let size = player.effective_size();
                            let source = |configured| {
                                if configured {
                                    Text::PlayerFromProject.plain()
                                } else {
                                    Text::PlayerDefault.plain()
                                }
                            };
                            let title = format!(
                                "{} · {} ({})",
                                Text::PlayerWindowTitle.plain(),
                                player.effective_title(scene_id),
                                source(player.title.is_some())
                            );
                            ui.add(egui::Label::new(&title).truncate())
                                .on_hover_text(&title);
                            ui.label(format!(
                                "{} · {} ({})",
                                Text::PlayerWindowMode.plain(),
                                player.effective_mode().label(),
                                source(player.mode.is_some())
                            ));
                            ui.label(format!(
                                "{} · {} × {} ({})",
                                Text::PlayerInitialSize.plain(),
                                size.width,
                                size.height,
                                source(player.initial_size.is_some())
                            ));
                        }
                        let enter = allow_submit
                            && !chooser_owned
                            && self.browse_result.is_none()
                            && (edit.has_focus() || edit.lost_focus())
                            && ui.input_mut(|input| {
                                // A held opener key must not submit on a later frame.
                                if !input.events.iter().any(|event| {
                                    matches!(
                                        event,
                                        egui::Event::Key {
                                            key: egui::Key::Enter,
                                            pressed: true,
                                            repeat: false,
                                            ..
                                        }
                                    )
                                }) {
                                    return false;
                                }
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            });
                        if let Some(BuildOutcome::Failed(failure)) =
                            self.outcome.as_ref().filter(|_| self.show_failure)
                        {
                            Self::show_failure(ui, failure, &mut self.details_open);
                        }
                        if !chooser_owned
                            && !egui::Popup::is_any_open(ctx)
                            && ui.memory(|memory| memory.top_modal_layer() == Some(ui.layer_id()))
                        {
                            let delta = ui.input_mut(|input| {
                                if input.consume_key(egui::Modifiers::NONE, egui::Key::PageDown) {
                                    -body_height
                                } else if input
                                    .consume_key(egui::Modifiers::NONE, egui::Key::PageUp)
                                {
                                    body_height
                                } else {
                                    0.0
                                }
                            });
                            if delta != 0.0 {
                                ui.scroll_with_delta_animation(
                                    egui::vec2(0.0, delta),
                                    egui::style::ScrollAnimation::none(),
                                );
                            }
                        }
                        (archive, saved && !missing_id, enter)
                    });
                let can_run = !archive && !requested_card;
                let labels: &[&str] = if !can_run {
                    &[Text::ComponentCancel.plain(), Text::ComponentBuild.plain()]
                } else {
                    &[
                        Text::ComponentCancel.plain(),
                        Text::ComponentBuildRun.plain(),
                        Text::ComponentBuild.plain(),
                    ]
                };
                ui_kit::dialog_footer(ui, labels, |ui| {
                    close = ui_kit::button(ui, Text::ComponentCancel.plain())
                        .on_hover_text(Text::BuildCancelShortcut.plain())
                        .clicked()
                        || escape;
                    let enabled = allow_submit
                        && saved
                        && !assets_loading
                        && !path.trim().is_empty()
                        && self.browse_result.is_none()
                        && !chooser_owned;
                    ui.add_enabled_ui(enabled, |ui| {
                        let prefer_run = self.prefer_run && can_run;
                        let run = can_run
                            && if prefer_run {
                                editor_theme::primary_button(ui, Text::ComponentBuildRun.plain())
                            } else {
                                ui_kit::button(ui, Text::ComponentBuildRun.plain())
                            }
                            .on_hover_text(Text::ComponentBuildRun.plain())
                            .clicked();
                        let build = if prefer_run {
                            ui_kit::button(ui, Text::ComponentBuild.plain())
                        } else {
                            editor_theme::primary_button(ui, Text::ComponentBuild.plain())
                        }
                        .on_hover_text(Text::BuildSubmitShortcut.plain())
                        .clicked();
                        if enabled && (build || run || enter) {
                            submit = Some(run || !build && enter && prefer_run);
                        }
                    });
                });
            });
        if close {
            if self.show_failure && self.ended.is_some() {
                self.path = Some(path);
                self.failure_hidden = true;
                self.result_report = ResultReport::RestoreFocus;
                ctx.request_repaint();
            } else if self.requested.review.is_some() {
                self.cancel_unstarted_requested_build(None);
            } else {
                self.close_card();
            }
            return;
        }
        self.path = Some(path);
        let answered = match self.asking {
            scripts::Asking::Answered { run } if !assets_loading => {
                self.asking = scripts::Asking::No;
                Some(run)
            }
            _ => None,
        };
        if let Some(run) = answered.or(submit) {
            let found = self.project_scripts();
            let submitted = Submitted {
                run,
                scripts: found.build,
                unread: found.unread,
            };
            if !submitted.scripts.is_empty() && !self.scripts_allowed && answered.is_none() {
                let files = submitted
                    .scripts
                    .into_iter()
                    .map(|(file, _)| file)
                    .collect();
                self.asking = scripts::Asking::Question { run, files };
                ctx.request_repaint();
                return;
            }
            let path = PathBuf::from(self.path.as_deref().expect("open build dialog").trim());
            let worker = match self.start(ctx, session, assets, path, submitted, draft_dirty) {
                Err(PublishError::Cancelled) => {
                    self.cancel_unstarted_requested_build(None);
                    return;
                }
                Err(PublishError::Failed(failure)) => Err(failure),
                Ok(worker) => Ok(worker),
            };
            self.details_open = false;
            self.show_failure = false;
            self.retained_failure = None;
            self.outcome = None;
            #[cfg(target_os = "linux")]
            {
                self.archive = None;
            }
            self.folder = None;
            self.folder_open_error = None;
            self.ended = None;
            self.result_dismissed = false;
            self.result_report = ResultReport::Closed;
            match worker {
                Ok(worker) => {
                    self.requested.review = None;
                    self.worker = Some(worker);
                    self.focus = true;
                    self.built_development = self.development;
                    self.size_report = None;
                    self.remember();
                }
                Err(failure) => {
                    self.outcome = Some(BuildOutcome::Failed(failure));
                    self.show_failure = true;
                    self.focus = true;
                    if let Some(request) = self.requested.review.take() {
                        self.details_open = true;
                        self.record_requested_build(request.id);
                    }
                }
            }
        }
    }

    fn close_card(&mut self) {
        self.asking = scripts::Asking::No;
        self.path = None;
        self.reset_browse();
        self.startup = None;
        self.show_failure = false;
        self.failure_hidden = false;
        self.details_open = false;
        self.requested.failed_card = false;
        if let Some(failure) = self.retained_failure.take() {
            self.path = Some(failure.path);
            self.default_path = failure.default_path;
            self.format = failure.format;
            self.development = failure.development;
            self.startup = failure.startup;
            self.player_window = failure.player_window;
            self.prefer_run = failure.prefer_run;
            self.requested.failed_card = failure.requested;
            self.show_failure = true;
            self.failure_hidden = true;
        }
    }

    /// Point the open dialog at `destination`, with `player` to package.
    #[cfg(test)]
    pub(in crate::scene_editor) fn build_to_for_test(&mut self, destination: &Path, player: &Path) {
        assert!(self.is_open());
        self.path = Some(destination.to_str().unwrap().to_owned());
        self.test_player = Some(player.to_owned());
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn set_test_build_diagnostic(
        &mut self,
        diagnostic: &str,
        in_place: bool,
    ) {
        let Some(BuildOutcome::Failed(failure)) = &mut self.outcome else {
            panic!("expected a failed build");
        };
        failure.diagnostic = diagnostic.to_owned();
        self.player_window = Some((PlayerWindow::default(), "Private game".into()));
        if in_place {
            self.ended = None;
            self.failure_hidden = false;
            self.focus = true;
            self.details_open = true;
        }
    }

    fn show_failure(ui: &mut egui::Ui, failure: &BuildFailure, details_open: &mut bool) {
        let (_, message, recovery) = failure.kind.feedback();
        ui.horizontal(|ui| {
            let error = editor_theme::colors(ui).error;
            ui.colored_label(error, "⚠");
            ui.colored_label(error, message.plain());
        });
        ui.label(recovery.plain());
        let details = ui_kit::button(ui, Text::ErrorDetails.plain())
            .on_hover_text(Text::BuildDetailsTooltip.plain());
        reveal_focused_build_control(ui, &details);
        if details.clicked() {
            *details_open = !*details_open;
        }
        if *details_open {
            ui.add(
                egui::Label::new(egui::RichText::new(&failure.diagnostic).monospace())
                    .wrap()
                    .selectable(true),
            );
        }
    }

    /// Remember the format and the Development Build tick for the project,
    /// as Unity's Build Settings do. The destination is not remembered. A
    /// project that changed meanwhile keeps its file; the build goes on.
    fn remember(&self) {
        let Some(StartupSelection::Ready(Ok(startup))) = &self.startup else {
            return;
        };
        // A named configuration changes in Project Settings only.
        if startup.observed.configuration().is_some() {
            return;
        }
        let preferences = super::project_startup::BuildPreferences {
            format: self.format.to_remember(),
            development: self.development,
        };
        let remembered =
            super::project_startup::ProjectDirectory::capture(startup.observed.project_root())
                .and_then(|project| project.observe())
                .and_then(|observed| observed.set_build_preferences(preferences));
        if let Err(error) = remembered {
            log::warn!("Build settings were not remembered: {error}");
        }
    }

    fn capture_project_request(
        &self,
        session: &ComponentSession,
        assets: Option<&AssetStore>,
    ) -> Result<BuildRequest, BuildFailure> {
        let Some(StartupSelection::Ready(observation)) = &self.startup else {
            return Err(BuildFailureKind::SceneUnavailable.detail(Text::StartupPreparing.plain()));
        };
        observation
            .as_ref()
            .map_err(|error| BuildFailureKind::SceneUnavailable.detail(error))?
            .capture_request(session, assets, project_request::CapturePurpose::Export)
    }

    /// The open project's import and build scripts, read now.
    fn project_scripts(&self) -> ProjectScripts {
        match &self.startup {
            Some(StartupSelection::Ready(Ok(startup))) => {
                ProjectScripts::read(startup.observed.project_root())
            }
            _ => ProjectScripts::default(),
        }
    }

    /// The configuration's name, as build scripts read it.
    fn configuration_name(&self) -> &str {
        match &self.startup {
            Some(StartupSelection::Ready(Ok(startup))) => startup.observed.configuration(),
            _ => None,
        }
        .map_or(
            super::project_startup::configurations::DEFAULT_CONFIGURATION,
            |one| one.name(),
        )
    }

    /// What a build of `request` from `session` will report beside its
    /// result: the project scenes it leaves out, then missing prefabs.
    fn warnings(&self, session: &ComponentSession, request: &BuildRequest) -> Vec<String> {
        let left_out = match &self.startup {
            Some(StartupSelection::Ready(Ok(startup))) => {
                let open = session
                    .path()
                    .and_then(Path::file_name)
                    .and_then(|name| name.to_str());
                startup.scenes_left_out(open, request)
            }
            _ => Vec::new(),
        };
        project_request::build_warnings(&left_out, &request.prefab_warnings())
    }

    fn start(
        &self,
        ctx: &egui::Context,
        session: &ComponentSession,
        assets: Option<&AssetStore>,
        destination: PathBuf,
        submitted: Submitted,
        draft_dirty: bool,
    ) -> Result<BuildWorker, PublishError> {
        let mut request = self.capture_project_request(session, assets)?;
        request.prepare_development(self.development, assets);
        let mut warnings = self.warnings(session, &request);
        let Submitted {
            run,
            scripts,
            unread,
        } = submitted;
        warnings.extend(unread);
        let log_path = request.log_path();
        let player = project_request::player_beside_editor()?;
        #[cfg(test)]
        let player = self.test_player.clone().unwrap_or(player);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        if !scripts.is_empty() {
            if self.scripts_allowed {
                request.scripts = Some(scripts::BuildScripts::new(
                    scripts,
                    self.configuration_name(),
                    self.format,
                    &request,
                    cancel.clone(),
                    self.script_log.clone(),
                ));
            } else {
                warnings.push(Text::BuildScriptsOff.plain().to_owned());
            }
        }
        let stage = Arc::new(AtomicU8::new(BuildStage::Preparing as u8));
        let worker_stage = stage.clone();
        let format = self.format;
        let ctx = ctx.clone();
        let (sender, result) = mpsc::sync_channel(1);
        let request_id = self.admit_requested_build(session, assets, draft_dirty)?;
        let run = run && request_id.is_none();
        std::thread::Builder::new()
            .name("rot-build".into())
            .spawn(move || {
                let outcome =
                    request.publish_output(&destination, &player, &worker_cancel, format, |at| {
                        worker_stage.store(at as u8, Ordering::Relaxed);
                        ctx.request_repaint();
                    });
                #[cfg(target_os = "linux")]
                let outcome = outcome.map(|artifact| match artifact {
                    BuildArtifact::Archive(mut archive) => {
                        archive.report =
                            crate::build_size::SizeReport::read(&archive.path, true).ok();
                        BuildArtifact::Archive(archive)
                    }
                    folder => folder,
                });
                #[cfg(windows)]
                let outcome = outcome.map(|BuildArtifact::Folder(mut folder)| {
                    if run && !worker_cancel.load(Ordering::Relaxed) {
                        folder
                            .directory
                            .prepare_run(&folder.path.join(APPLICATION), &worker_cancel);
                    }
                    BuildArtifact::Folder(folder)
                });
                let _ = sender.send(outcome);
                ctx.request_repaint();
            })
            .map_err(|error| BuildFailureKind::BuildFailed.detail(error))?;
        Ok(BuildWorker {
            result,
            cancel,
            stage,
            started: Instant::now(),
            run,
            request_id,
            warnings,
            log_path,
        })
    }
}

impl BuildRequest {
    /// Where the built game writes its log on this computer: the save
    /// folder's data folder and game name, then `logs/player.log`.
    fn log_path(&self) -> Option<PathBuf> {
        let name = rot_support::save_data::game_directory_name(
            self.game_name
                .as_deref()
                .unwrap_or(self.scene.scene().id.as_str()),
        );
        game_log_path(rot_support::platform::dirs::data_dir()?, &name)
    }
}

fn game_log_path(data: PathBuf, game_name: &str) -> Option<PathBuf> {
    rot_support::save_data::SaveStore::for_game(&data, game_name).ok()?;
    Some(data.join(game_name).join("logs").join("player.log"))
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    mod windows_tests;
    use super::*;
    use rot_scene::{
        component_scene::{ComponentScene, ObjectNode},
        Scene, Session, Transform,
    };
    use serde_json::json;

    /// Fixture for updating a game exported with the previous name-based player.
    pub(super) fn keep_previous_saves(root: &Path, name: &str) {
        use crate::scene_editor::project_startup::{GameIdentity, Observation};
        Observation::read(root)
            .unwrap()
            .set_game_identity(GameIdentity::LegacyName(name.to_owned()))
            .unwrap();
    }

    pub(super) const EXPECTED_GAME_NOTICES: [(&str, &[u8]); 3] = [
        ("LICENSE-MIT", include_bytes!("../../../../LICENSE-MIT")),
        (
            "LICENSE-APACHE",
            include_bytes!("../../../../LICENSE-APACHE"),
        ),
        (
            "THIRD_PARTY_NOTICES.txt",
            include_bytes!("../../../../packaging/GAME-NOTICES.txt"),
        ),
    ];

    pub(super) fn built_scene(path: &Path) -> Box<ComponentScene> {
        let resources = rot_app::ResourceRoot::new(path).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        assert_eq!(manifest.scene, COOKED_SCENE_NAME);
        manifest
            .load_runtime_scene(&resources)
            .unwrap()
            .into_scene()
    }

    pub(super) fn executable_fixture(path: &Path, mode: u32) {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
        #[cfg(windows)]
        let _ = (path, mode);
    }

    pub(super) fn assert_startup_scene_label(
        build: &mut BuildUi,
        session: &ComponentSession,
        assets: Option<&AssetStore>,
        file: &str,
    ) {
        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        ctx.enable_accesskit();
        let mut frame = || {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                build.show(ui.ctx(), session, assets, false, false);
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap()
        };
        frame();
        let tree = frame();
        let expected = format!("{}  {file}", Text::StartupScene.plain());
        let labels: Vec<_> = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == egui::Role::Label)
            .filter_map(|(_, node)| node.value())
            .collect();
        assert!(
            labels.contains(&expected.as_str()),
            "Build dialog should show {expected}, found {labels:?}"
        );
    }

    #[test]
    fn manual_build_names_and_captures_the_open_scene_as_fallback() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        keep_previous_saves(&root, "Two Rooms");
        let active_file = root.join("second.scene.json");
        for (path, id) in [
            (root.join("scene.json"), "first"),
            (active_file.clone(), "second"),
        ] {
            ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap())
                .unwrap()
                .save_new(path)
                .unwrap();
        }
        let active = ComponentSession::open(&active_file).unwrap();
        let observed = super::super::project_startup::Observation::read(&root);
        let mut build = BuildUi::default();
        build.open(&active_file, &active.scene().id, observed);

        assert_startup_scene_label(&mut build, &active, None, "second.scene.json");
        let request = build.capture_project_request(&active, None).unwrap();
        assert_eq!(request.scene.scene().id, "second");
    }

    #[test]
    fn portable_folder_build_preserves_existing_destinations() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let source = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&source).unwrap();
        let session = ComponentSession::open(&source).unwrap();
        let player = root.join(PLAYER);
        fs::write(&player, b"fixture player").unwrap();
        executable_fixture(&player, 0o755);

        let export = |destination: &Path, cancelled: bool| {
            BuildRequest::capture(&session, None)
                .unwrap()
                .publish_output(
                    destination,
                    &player,
                    &AtomicBool::new(cancelled),
                    OutputFormat::Folder,
                    |_| {},
                )
        };
        let empty = root.join("Existing Empty");
        let file = root.join("Existing File");
        let folder = root.join("Game Release");
        fs::create_dir(&empty).unwrap();
        fs::write(&file, b"existing file").unwrap();
        assert!(matches!(
            export(&folder, true),
            Err(PublishError::Cancelled)
        ));
        assert!(!folder.exists());

        let artifact = export(&folder, false).expect("publish a complete folder");
        let artifact = match artifact {
            BuildArtifact::Folder(folder) => folder,
            #[cfg(target_os = "linux")]
            BuildArtifact::Archive(_) => unreachable!("folder request"),
        };
        let published = artifact.path_to_open().unwrap();
        assert_eq!(
            fs::read(published.join(APPLICATION)).unwrap(),
            b"fixture player"
        );
        #[cfg(windows)]
        assert_eq!(APPLICATION, "application.exe");
        let resources = rot_app::ResourceRoot::new(published).unwrap();
        let loaded = CreationManifest::load(&resources)
            .unwrap()
            .load_runtime_scene(&resources)
            .unwrap();
        assert_eq!(loaded.scene(), &scene);
        fs::write(folder.join("sentinel"), b"previous release").unwrap();

        for occupied in [&empty, &file, &folder] {
            assert!(matches!(
                export(occupied, false),
                Err(PublishError::Failed(BuildFailure {
                    kind: BuildFailureKind::DestinationOccupied,
                    ..
                })),
            ));
        }
        assert_eq!(fs::read_dir(empty).unwrap().count(), 0);
        assert_eq!(fs::read(file).unwrap(), b"existing file");
        assert_eq!(
            fs::read(folder.join("sentinel")).unwrap(),
            b"previous release"
        );
        let moved = root.join("Relocated Game");
        fs::rename(&folder, &moved).unwrap();
        fs::create_dir(folder).unwrap();
        assert_eq!(artifact.path_to_open(), Err(Text::BuildFolderUnavailable));
        for (name, bytes) in EXPECTED_GAME_NOTICES {
            assert!(fs::read(moved.join(name)).unwrap() == bytes, "{name}");
        }
        assert_eq!(
            fs::read(moved.join("sentinel")).unwrap(),
            b"previous release"
        );
        assert!(fs::read_dir(root).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".rot-build-")
        }));
    }

    #[test]
    fn build_loads_streamed_music_from_relocated_package() {
        for encoding in ["preserve_source", "flac_high"] {
            check_relocated_streamed_music(encoding);
        }
    }

    fn check_relocated_streamed_music(encoding: &str) {
        use rot_scene::{
            component_audio::AudioSource,
            component_scene::{Component, ComponentInstance},
        };
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("project");
        fs::create_dir_all(root.join("Assets")).unwrap();
        let music = include_bytes!("../../../rot-assets/tests/fixtures/audio/tone.ogg");
        fs::write(root.join("Assets/music.ogg"), music).unwrap();
        fs::write(
            root.join("Assets/music.ogg.rotmeta"),
            format!(
                r#"{{"id":"music","sound_load_type":"streaming","sound_encoding":"{encoding}"}}"#
            ),
        )
        .unwrap();
        let (assets, errors) = AssetStore::open_project(&root).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].components.push(ComponentInstance {
            id: "music-source".into(),
            enabled: true,
            kind: Component::AudioSource(AudioSource {
                clip: Some("music".into()),
                looping: true,
                ..Default::default()
            }),
        });
        let scene_path = root.join("scene.json");
        scene.save_new(&scene_path).unwrap();
        let session = ComponentSession::open(scene_path).unwrap();
        let build = directory.path().join("build");
        let player = directory.path().join(PLAYER);
        fs::write(&player, b"test player").unwrap();
        executable_fixture(&player, 0o755);
        BuildRequest::capture(&session, Some(&assets))
            .unwrap()
            .publish(&build, &player, &AtomicBool::new(false))
            .unwrap();
        let relocated = directory.path().join("relocated");
        fs::rename(build, &relocated).unwrap();
        fs::rename(root, directory.path().join("offline-source")).unwrap();
        let packaged = rot_app::ResourceRoot::new(&relocated).unwrap();
        let manifest = CreationManifest::load(&packaged).unwrap();
        assert!(manifest.streamed_sounds.contains("music"));
        let sound = &manifest.sounds.as_ref().unwrap()["music"];
        assert_eq!(
            manifest.cooked_sounds.contains_key("music"),
            encoding != "preserve_source"
        );
        assert_eq!(
            manifest
                .sound_pin(&packaged, "music", sound)
                .unwrap()
                .source_sha256(),
            rot_assets::ResourcePin::sound(music).source_sha256()
        );
        let extension = if encoding == "preserve_source" {
            ".ogg"
        } else {
            ".flac"
        };
        assert!(sound.ends_with(extension));
        assert_eq!(
            manifest.load_runtime_scene(&packaged).unwrap().scene(),
            &scene
        );
        let sounds = manifest.load_sounds(&packaged).unwrap();
        let rot_assets::ResolvedSound::Streaming(stream) = sounds["music"].as_ref() else {
            panic!("music did not stream")
        };
        let mut decoder = stream.decoder().unwrap();
        let mut frames = Vec::new();
        while frames.len() < decoder.metadata().frame_count {
            frames.extend(decoder.decode().unwrap());
        }
        assert!(frames.iter().any(|[left, _]| left.abs() > 0.05));
        assert_eq!(frames.len(), decoder.metadata().frame_count);
        assert_eq!(decoder.seek(0).unwrap(), 0);
        assert_eq!(decoder.decode().unwrap().next().unwrap(), frames[0]);
        assert_eq!(
            stream.decoder().unwrap().decode().unwrap().next().unwrap(),
            frames[0]
        );
        if encoding == "flac_high" {
            use std::io::Write;
            let mut bad = fs::OpenOptions::new()
                .append(true)
                .open(relocated.join(sound))
                .unwrap();
            bad.write_all(b"wrong encoded hash").unwrap();
            assert!(manifest.load_sounds(&packaged).is_err());
            assert!(manifest.sound_pin(&packaged, "music", sound).is_err());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn destination_browse_seeds_and_updates_draft_without_accepting_late_results() {
        let root = tempfile::tempdir().unwrap();
        let scene_path = root.path().join("scene.json");
        let base = root.path().join("alternate parent");
        let typed_parent = root.path().join("typed parent");
        let mut build = BuildUi::default();
        // The default sits beside the scene's folder, named after it.
        let folder = root.path().canonicalize().unwrap();
        let default_name = format!("{}-build", folder.file_name().unwrap().to_string_lossy());
        build.open(&scene_path, "demo", Err("fixture".into()));
        let mut path = typed_parent
            .join("Custom Game")
            .to_str()
            .unwrap()
            .to_owned();
        match build.browse_kind(&path) {
            BrowseKind::BuildParent { directory } => assert_eq!(directory, typed_parent),
            _ => panic!("expected a parent folder chooser"),
        }
        let deliver = |build: &mut BuildUi, result| {
            let (sender, receiver) = mpsc::sync_channel(1);
            build.browse_result = Some(receiver);
            sender.send(Ok(result)).unwrap();
        };
        deliver(&mut build, Some(base.clone()));
        assert!(build.poll_destination(&mut path));
        assert_eq!(Path::new(&path), base.join("Custom Game"));
        assert!(build.worker.is_none());
        deliver(&mut build, None);
        build.poll_destination(&mut path);
        assert_eq!(Path::new(&path), base.join("Custom Game"));

        path.clear();
        deliver(&mut build, Some(base.clone()));
        build.poll_destination(&mut path);
        assert_eq!(Path::new(&path), base.join(&default_name));

        let (sender, receiver) = mpsc::sync_channel(1);
        build.browse_result = Some(receiver);
        build.format = OutputFormat::LinuxArchive;
        build.change_destination_format(&mut path);
        assert!(sender.send(Ok(Some(typed_parent.clone()))).is_err());
        assert_eq!(
            Path::new(&path),
            base.join(format!("{default_name}.tar.gz"))
        );
        match build.browse_kind(&path) {
            BrowseKind::BuildArchive {
                directory,
                filename,
            } => {
                assert_eq!(directory, base);
                assert_eq!(filename, format!("{default_name}.tar.gz"));
            }
            _ => panic!("expected an archive Save dialog"),
        }
        deliver(&mut build, Some(typed_parent.join("chosen")));
        build.poll_destination(&mut path);
        assert_eq!(Path::new(&path), typed_parent.join("chosen.tar.gz"));
        deliver(&mut build, Some(typed_parent.join("exact.tar.gz")));
        build.poll_destination(&mut path);
        assert_eq!(Path::new(&path), typed_parent.join("exact.tar.gz"));

        let (sender, receiver) = mpsc::sync_channel(1);
        build.browse_result = Some(receiver);
        build.open(&scene_path, "second", Err("fixture".into()));
        assert!(sender.send(Ok(Some(base))).is_err());
        assert_eq!(
            Path::new(build.path.as_deref().unwrap()),
            folder.parent().unwrap().join(&default_name)
        );
        assert!(!build.poll_destination(&mut path));
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("second")).unwrap()).unwrap();
        let session = ComponentSession::new(scene).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        build.focus = false;
        deliver(&mut build, Some(typed_parent.clone()));
        ctx.run_ui(
            egui::RawInput {
                focused: false,
                events: [egui::Key::Enter, egui::Key::Escape]
                    .into_iter()
                    .map(|key| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect(),
                ..Default::default()
            },
            |ui| {
                build.show(ui.ctx(), &session, None, false, false);
                assert!(!ui.input(|input| input.key_pressed(egui::Key::Enter)
                    || input.key_pressed(egui::Key::Escape)));
            },
        )
        .textures_delta
        .clear();
        assert_eq!(
            Path::new(build.path.as_deref().unwrap()),
            typed_parent.join(&default_name)
        );
        assert!(build.browse_result.is_none());
        let mut returned = ctx.run_ui(
            egui::RawInput {
                focused: true,
                ..Default::default()
            },
            |ui| build.show(ui.ctx(), &session, None, false, false),
        );
        returned.textures_delta.clear();
        let tree = returned.platform_output.accesskit_update.unwrap();
        assert!(
            tree.nodes.iter().any(|(id, node)| {
                *id == tree.focus
                    && node.role() == egui::Role::TextInput
                    && node.value() == build.path.as_deref()
            }),
            "the newly chosen destination regains keyboard focus on the first interactive pass"
        );
        assert!(build.worker.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_archive_matches_the_folder_and_never_overwrites_a_competing_output() {
        use std::io::Read;
        use std::os::unix::fs::PermissionsExt;
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let source = root.join("source.scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&source).unwrap();
        let session = ComponentSession::open(&source).unwrap();
        let player = root.join("player");
        fs::write(&player, b"#!/bin/sh\nexit 0\n").unwrap();
        executable_fixture(&player, 0o751);
        let capture = || BuildRequest::capture(&session, None).unwrap();
        let cancel = AtomicBool::new(false);
        let folder = root.join("folder");
        capture().publish(&folder, &player, &cancel).unwrap();

        let top = "Long Game ".repeat(12).trim_end().to_owned();
        let destination = root.join(format!("{top}.tar.gz"));
        let BuildArtifact::Archive(artifact) = capture()
            .publish_output(
                &destination,
                &player,
                &cancel,
                OutputFormat::LinuxArchive,
                |_| {},
            )
            .unwrap()
        else {
            panic!("expected a Linux archive");
        };
        assert_eq!(artifact.path, destination);
        assert_eq!(artifact.bytes, fs::metadata(&destination).unwrap().len());
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(
            fs::File::open(&destination).unwrap(),
        ));
        let mut paths = Vec::new();
        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            let path = entry.path().unwrap().into_owned();
            let leaf = path.strip_prefix(&top).unwrap();
            if leaf.as_os_str().is_empty() {
                assert!(entry.header().entry_type().is_dir());
                continue;
            }
            assert!(entry.header().entry_type().is_file());
            assert!(leaf
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_))));
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            let staged = folder.join(leaf);
            assert_eq!(bytes, fs::read(&staged).unwrap(), "{}", leaf.display());
            assert_eq!(
                entry.header().mode().unwrap(),
                staged.metadata().unwrap().permissions().mode() & 0o777
            );
            paths.push(leaf.to_path_buf());
        }
        let mut expected = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| PathBuf::from(entry.unwrap().file_name()))
            .collect::<Vec<_>>();
        expected.sort_unstable();
        assert_eq!(paths, expected);
        let folder_size = crate::build_size::SizeReport::read(&folder, false).unwrap();
        let archive_size = crate::build_size::SizeReport::read(&destination, true).unwrap();
        assert_eq!(folder_size.files, paths.len());
        assert_eq!(archive_size.files, folder_size.files);
        assert_eq!(archive_size.bytes, folder_size.bytes);

        let raced = root.join("race.tar.gz");
        assert!(matches!(capture().publish_output(
            &raced, &player, &cancel, OutputFormat::LinuxArchive,
            |at| if at == BuildStage::CompressingArchive { fs::write(&raced, b"competitor").unwrap() },
        ), Err(PublishError::Failed(failure)) if failure.kind == BuildFailureKind::DestinationOccupied));
        assert_eq!(fs::read(&raced).unwrap(), b"competitor");
        let cancelled = root.join("cancelled.tar.gz");
        assert!(matches!(
            capture().publish_output(
                &cancelled,
                &player,
                &cancel,
                OutputFormat::LinuxArchive,
                |at| if at == BuildStage::CompressingArchive {
                    cancel.store(true, Ordering::Relaxed)
                },
            ),
            Err(PublishError::Cancelled)
        ));
        assert!(!cancelled.exists());
        assert!(fs::read_dir(root).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".rot-build-")
        }));
        assert!(fs::read_dir(root).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".rot-archive-")
        }));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn archive_progress_and_receipt_report_the_selected_format() {
        let mut ui = BuildUi::default();
        assert_eq!(ui.inspect()["output_format"], "folder");
        ui.format = OutputFormat::LinuxArchive;
        let (send, result) = mpsc::sync_channel(1);
        ui.worker = Some(BuildWorker {
            result,
            cancel: Arc::new(AtomicBool::new(false)),
            stage: Arc::new(AtomicU8::new(BuildStage::CompressingArchive as u8)),
            started: Instant::now(),
            run: false,
            request_id: None,
            warnings: Vec::new(),
            log_path: None,
        });
        let running = ui.inspect();
        assert_eq!(running["state"], "compressing");
        assert_eq!(running["output_format"], "linux_archive");
        assert_eq!(running["published"], false);
        assert!(running["archive_bytes"].is_null());
        assert!(send
            .send(Ok(BuildArtifact::Archive(ArchiveArtifact {
                path: "/tmp/Build.tar.gz".into(),
                bytes: 241,
                report: None,
                check_warning: None,
            })))
            .is_ok());
        ui.poll();
        let published = ui.inspect();
        assert_eq!(published["state"], "built");
        assert_eq!(published["output_format"], "linux_archive");
        assert_eq!(published["published"], true);
        assert_eq!(published["archive_bytes"], "241");
    }

    #[test]
    fn build_publishes_ordered_project_scene_catalog_and_each_scene() {
        use super::super::project_startup::ProjectDirectory;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        let make = |id: &str, name: &str| {
            let scene =
                ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap()).unwrap();
            let path = root.join(name);
            scene.save_new(&path).unwrap();
            ComponentSession::open(&path).unwrap()
        };
        let first = make("first", "first.scene.json");
        use rot_scene::component_scene::{
            Component, ComponentInstance, ScriptMovement, ScriptSourceKind,
        };
        use rot_scene::{BehaviorBinding, BindingTarget};
        fs::create_dir(root.join("Assets")).unwrap();
        fs::write(root.join("Assets/destination.lua"), r#"return {on_start=function(_,_,host) assert(host.globals.note == 'from first', 'Expected the note from first') end}"#).unwrap();
        let mut assets = AssetStore::open(&root).unwrap();
        assets
            .import("destination-lua", "Assets/destination.lua")
            .unwrap();
        let mut second = Scene::demo();
        second.id = "second".into();
        let mut second = ComponentScene::from_legacy(&Session::new(second).unwrap()).unwrap();
        let object_id = second.objects[0].id.clone();
        second.objects[0].layer = 31;
        second.objects[0].components.push(ComponentInstance {
            id: "destination-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object(object_id),
                    source_id: "destination-lua".into(),
                    enabled: true,
                    properties: Default::default(),
                    commands: Default::default(),
                    state_defaults: Default::default(),
                },
                source_kind: Some(ScriptSourceKind::Asset),
                movement: ScriptMovement::Ordinary,
            },
        });
        second.save_new(root.join("second.scene.json")).unwrap();
        keep_previous_saves(&root, "project");
        let project = ProjectDirectory::capture(&root).unwrap();
        project
            .edit_build_scenes(vec![
                ("first.scene.json".into(), "first".into()),
                ("second.scene.json".into(), "second".into()),
            ])
            .unwrap();
        let defaults = rot_scene::audio_mixer::AudioMixerSettings::default();
        let mut audio = defaults.clone();
        audio.buses[1].volume = 0.3;
        project
            .observe()
            .unwrap()
            .replace_audio_settings(&defaults, audio.clone())
            .unwrap();
        let default_physics = rot_scene::physics_settings::PhysicsSettings::default();
        let mut physics = default_physics.clone();
        physics.set_layer_name(31, Some("Ground".into())).unwrap();
        physics.set_collision(31, 0, false).unwrap();
        project
            .observe()
            .unwrap()
            .replace_physics_settings(&default_physics, physics.clone())
            .unwrap();
        let observed = project.observe().unwrap();
        let scenes = observed.explicit_build_scenes().unwrap();
        let saved = observed.load_startup().unwrap();
        let ui = BuildUi {
            startup: Some(StartupSelection::Ready(Ok(Box::new(BuildStartup {
                observed,
                saved: Some(Box::new(saved)),
                transition: None,
                scenes,
            })))),
            ..Default::default()
        };
        let request = ui.capture_project_request(&first, Some(&assets)).unwrap();
        let player = dir.path().join(PLAYER);
        fs::write(&player, b"test player").unwrap();
        executable_fixture(&player, 0o755);
        let output = dir.path().join("built");
        request
            .publish(&output, &player, &AtomicBool::new(false))
            .unwrap();
        let catalog: serde_json::Value =
            serde_json::from_slice(&fs::read(output.join(SCENE_CATALOG_NAME)).unwrap()).unwrap();
        assert_eq!(catalog["scenes"][0]["scene_id"], "first");
        assert_eq!(catalog["scenes"][1]["scene_id"], "second");
        for relative in ["", "scenes/1"] {
            let root = rot_app::ResourceRoot::new(output.join(relative)).unwrap();
            let manifest = CreationManifest::load(&root).unwrap();
            assert_eq!(manifest.audio, audio);
            assert_eq!(manifest.physics, physics);
            if relative == "scenes/1" {
                let built = manifest.load_runtime_scene(&root).unwrap();
                let assignment = built.scene().objects[0].layer_assignment();
                assert_eq!(manifest.physics.effective_layer(assignment), 31);
            }
            assert_eq!(manifest.game_name.as_deref(), Some("project"));
            assert_eq!(manifest.save_game_name(), "project");
        }
    }

    #[test]
    fn build_copies_strings_csv_to_the_build_root_and_rejects_a_malformed_one() {
        use super::super::project_startup::ProjectDirectory;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("only")).unwrap()).unwrap();
        scene.save_new(root.join("only.scene.json")).unwrap();
        let only = ComponentSession::open(root.join("only.scene.json")).unwrap();
        keep_previous_saves(&root, "project");
        let project = ProjectDirectory::capture(&root).unwrap();
        project
            .edit_build_scenes(vec![("only.scene.json".into(), "only".into())])
            .unwrap();
        let ui = || {
            let observed = project.observe().unwrap();
            let scenes = observed.explicit_build_scenes().unwrap();
            let saved = observed.load_startup().unwrap();
            BuildUi {
                startup: Some(StartupSelection::Ready(Ok(Box::new(BuildStartup {
                    observed,
                    saved: Some(Box::new(saved)),
                    transition: None,
                    scenes,
                })))),
                ..Default::default()
            }
        };
        let csv = "key,English,Français\nmenu.play,Play,Jouer\n";
        fs::write(root.join("strings.csv"), csv).unwrap();
        let player = dir.path().join(PLAYER);
        fs::write(&player, b"test player").unwrap();
        executable_fixture(&player, 0o755);
        let output = dir.path().join("built");
        ui().capture_project_request(&only, None)
            .unwrap()
            .publish(&output, &player, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(fs::read_to_string(output.join("strings.csv")).unwrap(), csv);
        fs::write(root.join("strings.csv"), "key,en\na,A\na,B\n").unwrap();
        let Err(failure) = ui().capture_project_request(&only, None) else {
            panic!("a malformed strings.csv built");
        };
        assert!(failure.diagnostic.contains("line 3"), "{failure:?}");
    }

    #[test]
    fn configured_transition_packages_two_exact_closures_and_rejects_changed_target() {
        use super::super::project_startup::ProjectDirectory;
        use rot_scene::input::{ActionDefinition, ActionKind, InputKey};

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("project");
        fs::create_dir(&root).unwrap();
        let title_path = root.join("Title.scene.json");
        let rail_path = root.join("Rail.scene.json");
        let mut assets = AssetStore::open(&root).unwrap();
        let triangle = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        for id in ["title-mesh", "rail-mesh"] {
            let file = format!("{id}.obj");
            fs::write(root.join(&file), triangle).unwrap();
            assets.import(id, &file).unwrap();
        }
        let scene = |id: &str, mesh: &str, path: &Path| {
            let mut scene = Scene::demo();
            scene.id = id.into();
            scene.objects[0].mesh = Some(mesh.into());
            ComponentScene::from_legacy(&Session::new(scene).unwrap())
                .unwrap()
                .save_new(path)
                .unwrap();
            ComponentSession::open(path).unwrap()
        };
        let title = scene("title", "title-mesh", &title_path);
        let rail = scene("rail", "rail-mesh", &rail_path);
        rot_scene::input::write_project_actions(
            &root,
            &[(
                "start".to_owned(),
                ActionDefinition {
                    set: None,
                    interaction: None,
                    processors: Default::default(),
                    label: Some("Start".into()),
                    kind: ActionKind::Button {
                        keys: vec![InputKey::Enter],
                        mouse_buttons: vec![],
                        gamepad_buttons: vec![],
                    },
                },
            )]
            .into(),
        )
        .unwrap();
        keep_previous_saves(&root, "project");
        let project = ProjectDirectory::capture(&root).unwrap();
        project
            .validated()
            .unwrap()
            .use_saved(&title_path, &title)
            .unwrap();

        let player = directory.path().join(PLAYER);
        fs::write(&player, b"test player").unwrap();
        executable_fixture(&player, 0o755);
        let cancel = AtomicBool::new(false);
        let legacy = directory.path().join("single");
        BuildRequest::capture(&title, Some(&assets))
            .unwrap()
            .publish(&legacy, &player, &cancel)
            .unwrap();
        let single = rot_app::ResourceRoot::new(&legacy).unwrap();
        let manifest = CreationManifest::load(&single).unwrap();
        assert_eq!(manifest.version, NO_AUDIO_VERSION);
        assert_eq!(manifest.title, "title");
        assert_eq!(
            manifest.player.effective_title(&manifest.title),
            "Rot Engine | title"
        );
        assert!(serde_json::to_value(&manifest)
            .unwrap()
            .get("player")
            .is_none());
        let runtime = manifest.load_runtime_scene(&single).unwrap();
        assert!(StartupTransition::load(&single, &runtime)
            .unwrap()
            .is_none());
        assert!(!legacy.join(STARTUP_TARGET_DIRECTORY).exists());

        project
            .validated()
            .unwrap()
            .set_transition("start", "Rail.scene.json")
            .unwrap();
        fs::create_dir(root.join("Assets")).unwrap();
        let icon = include_bytes!("../../../rot-render/assets/rot-mushroom-128.png");
        let icon_source = root.join("Assets/launcher.png");
        fs::write(&icon_source, icon).unwrap();
        let window = PlayerWindow {
            title: Some("Night Rail — 夕方".into()),
            mode: Some(rot_app::creation::PlayerWindowMode::BorderlessFullscreen),
            initial_size: Some(rot_app::creation::PlayerWindowSize {
                width: 1280,
                height: 800,
            }),
            product_version: Some("1.2.0".into()),
            icon: Some("Assets/launcher.png".into()),
            quality: Some(rot_app::creation::PlayerQuality::Medium),
            ..Default::default()
        };
        project
            .observe()
            .unwrap()
            .set_player_window(window.clone())
            .unwrap();
        let mut build = BuildUi::default();
        build.open(&rail_path, "rail", project.observe());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while matches!(&build.startup, Some(StartupSelection::Preparing { .. })) {
            assert!(std::time::Instant::now() < deadline);
            build.poll();
            std::thread::yield_now();
        }
        assert_eq!(
            build.inspect()["player_window"]["title"],
            "Night Rail — 夕方"
        );
        assert_eq!(
            build.inspect()["player_window"]["size_source"],
            "project_settings"
        );
        let capture = || build.capture_project_request(&rail, Some(&assets)).unwrap();
        let stale_assets = capture();
        let broken = directory.path().join("broken");
        let rail_asset = root.join("rail-mesh.obj");
        fs::write(&rail_asset, b"invalid replacement").unwrap();
        assert!(matches!(
            stale_assets.publish(&broken, &player, &cancel),
            Err(PublishError::Failed(BuildFailure { kind: BuildFailureKind::AssetUnavailable, diagnostic }))
                if diagnostic.contains("Start Transition destination rail")
        ));
        assert!(!broken.exists());
        fs::write(&rail_asset, triangle).unwrap();

        let output = directory.path().join("build");
        capture().publish(&output, &player, &cancel).unwrap();
        let packaged = PlayerWindow {
            icon: Some(rot_app::creation::PACKAGED_PLAYER_ICON.into()),
            ..window.clone()
        };
        let mut configured = serde_json::to_value(
            CreationManifest::load(&rot_app::ResourceRoot::new(&output).unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(
            configured.as_object_mut().unwrap().remove("player"),
            Some(json!(packaged))
        );
        let mut expected = serde_json::to_value(&manifest).unwrap();
        assert!(expected.get("game_name").is_none());
        expected["title"] = json!("Night Rail — 夕方");
        expected["game_name"] = json!("project");
        assert_eq!(configured, expected);
        fs::write(&icon_source, b"invalid replacement").unwrap();
        let bad_icon = directory.path().join("bad-icon");
        assert!(capture().publish(&bad_icon, &player, &cancel).is_err());
        assert!(!bad_icon.exists());
        assert_eq!(
            fs::read(output.join(rot_app::creation::PACKAGED_PLAYER_ICON)).unwrap(),
            icon
        );
        assert!(!output
            .join(STARTUP_TARGET_DIRECTORY)
            .join(APPLICATION)
            .exists());
        let replacement = tempfile::NamedTempFile::new_in(&root).unwrap();
        fs::copy(&rail_path, replacement.path()).unwrap();
        replacement.persist(&rail_path).unwrap();
        assert!(matches!(
            build.capture_project_request(&rail, Some(&assets)),
            Err(BuildFailure {
                kind: BuildFailureKind::SceneUnavailable,
                ..
            })
        ));

        let relocated = directory.path().join("relocated");
        fs::rename(output, &relocated).unwrap();
        fs::rename(root, directory.path().join("offline-source")).unwrap();
        let package = rot_app::ResourceRoot::new(&relocated).unwrap();
        let startup = CreationManifest::load(&package).unwrap();
        assert_eq!(startup.player, packaged);
        let (bundled, pixels) = startup.player.read_icon(&package).unwrap().unwrap();
        assert_eq!(bundled, icon);
        assert_eq!((pixels.width, pixels.height), (128, 128));
        let runtime = startup.load_runtime_scene(&package).unwrap();
        let route = StartupTransition::load(&package, &runtime)
            .unwrap()
            .unwrap();
        assert_eq!(route.action_id, "start");
        assert_eq!(
            startup
                .load_meshes(&package)
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["title-mesh"]
        );
        let (resources, target, scene) = route.load_destination(&package).unwrap();
        assert_eq!(startup.save_game_name(), "project");
        assert_eq!(target.save_game_name(), startup.save_game_name());
        assert_eq!(scene.scene().id, "rail");
        assert_eq!(target.title, startup.title);
        assert_eq!(target.player, packaged);
        assert_eq!(
            target.player.read_icon(&resources).unwrap().unwrap().0,
            icon
        );
        assert_eq!(
            target
                .load_meshes(&resources)
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["rail-mesh"]
        );

        let descriptor = relocated.join(STARTUP_TRANSITION_NAME);
        let mut invalid: serde_json::Value =
            serde_json::from_slice(&fs::read(&descriptor).unwrap()).unwrap();
        invalid["target_scene_id"] = json!("wrong-target");
        fs::write(&descriptor, serde_json::to_vec(&invalid).unwrap()).unwrap();
        let wrong_target = StartupTransition::load(&package, &runtime)
            .unwrap()
            .unwrap();
        assert!(wrong_target.load_destination(&package).is_err());
        invalid["target_manifest"] = json!("../app.json");
        fs::write(descriptor, serde_json::to_vec(&invalid).unwrap()).unwrap();
        assert!(StartupTransition::load(&package, &runtime).is_err());
    }

    #[test]
    fn configured_build_pins_sibling_dependencies_without_saving_live_scene() {
        use super::super::project_startup::ProjectDirectory;
        use rot_scene::component_scene::Geometry;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let active_file = root.join("scene.json");
        let target_file = root.join("title.scene.json");
        let authored = |id| {
            ComponentScene::from_legacy(
                &rot_scene::Session::new(rot_scene::Scene::empty(id)).unwrap(),
            )
            .unwrap()
        };
        authored("active").save_new(&active_file).unwrap();
        let mut startup = authored("title");
        startup.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "title-object".into(),
            name: "Title Object".into(),
            enabled: true,
            parent: None,
            transform: Default::default(),
            components: vec![rot_scene::component_scene::ComponentInstance {
                id: "title-renderer".into(),
                enabled: true,
                kind: rot_scene::component_scene::Component::MeshRenderer {
                    geometry: Geometry::Imported {
                        asset: "startup-mesh".into(),
                    },
                    tint: [1.; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            }],
        });
        startup.save_new(&target_file).unwrap();
        keep_previous_saves(root, "project");
        let project = ProjectDirectory::capture(root).unwrap();
        let target = ComponentSession::open(&target_file).unwrap();
        project
            .validated()
            .unwrap()
            .use_saved(&target_file, &target)
            .unwrap();
        fs::create_dir(root.join("Assets")).unwrap();
        fs::write(
            root.join("Assets/title.obj"),
            b"v 0 0 0
v 1 0 0
v 0 1 0
f 1 2 3
",
        )
        .unwrap();
        let mut assets = AssetStore::open(root).unwrap();
        assets.import("startup-mesh", "Assets/title.obj").unwrap();
        let mut active = ComponentSession::open(&active_file).unwrap();
        active
            .put_object(
                0,
                ObjectNode {
                    tags: Vec::new(),
                    layer: 0,
                    layer_generation: 0,
                    id: "draft".into(),
                    name: "Draft".into(),
                    enabled: true,
                    parent: None,
                    transform: Default::default(),
                    components: Vec::new(),
                },
            )
            .unwrap();
        let active_bytes = fs::read(&active_file).unwrap();
        let title_bytes = fs::read(&target_file).unwrap();
        let mut build = BuildUi::default();
        build.open(&active_file, "active", project.observe());
        // A request cannot capture while preparing. Escape retires its receiver
        // even if the detached worker has already loaded a scene.
        assert!(build
            .capture_project_request(&active, Some(&assets))
            .is_err());
        assert_eq!(
            build.inspect(),
            json!({"state":"preparing", "published":false, "failure":null, "output_format":"folder", "archive_bytes":null,
                "player_window": super::super::project_startup::player_context(&PlayerWindow::default(), "title")})
        );
        let ctx = egui::Context::default();
        ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| build.show(ui.ctx(), &active, Some(&assets), false, false),
        )
        .textures_delta
        .clear();
        assert!(!build.is_open() && build.startup.is_none());
        build.open(&active_file, "active", project.observe());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while matches!(&build.startup, Some(StartupSelection::Preparing { .. })) {
            assert!(std::time::Instant::now() < deadline);
            build.poll();
            std::thread::yield_now();
        }
        assert_startup_scene_label(&mut build, &active, Some(&assets), "title.scene.json");
        let request = build
            .capture_project_request(&active, Some(&assets))
            .unwrap();
        assert_eq!(request.scene.scene().id, "title");
        use sha2::{Digest, Sha256};
        assert_eq!(
            request.source.digest(),
            <[u8; 32]>::from(Sha256::digest(&title_bytes))
        );
        assert_eq!(
            request.dependencies.meshes,
            ["startup-mesh".to_string()].into()
        );
        assert!(request.assets.is_some());
        assert!(active.is_dirty());
        assert_eq!(fs::read(&active_file).unwrap(), active_bytes);

        let mut replacement = tempfile::NamedTempFile::new_in(root).unwrap();
        use std::io::Write as _;
        replacement.write_all(&title_bytes).unwrap();
        replacement.persist(&target_file).unwrap();
        assert!(build
            .capture_project_request(&active, Some(&assets))
            .is_err());
        assert!(active.is_dirty());
    }

    #[test]
    fn file_backed_script_build_pins_once_and_keeps_movement_bindings_separate() {
        use rot_scene::component_scene::{
            Component, ComponentInstance, PrefabSource, ScriptMovement, ScriptSourceKind,
        };
        use rot_scene::{BehaviorBinding, BindingTarget, ColliderRole, ColliderShape};

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let path = root.join("source.scene.json");
        let player = root.join(PLAYER);
        let source = root.join("Assets/spin.lua");
        fs::create_dir(source.parent().unwrap()).unwrap();
        fs::write(&player, b"dummy player").unwrap();
        executable_fixture(&player, 0o755);
        let original = r#"return {update=function(o,p,dt,h)
            if h.move_and_slide then
                if dt > 0 then
                    o.translation=h.move_and_slide({0.125,0,0}).suggested_translation
                    if h.button("bad").pressed then o.translation[1]=o.translation[1]+0.5 end
                end
                return {transform=o}
            end
            o.rotation[3] = 1
            return o
        end, on_update=function() math.abs(nil) end}"#;
        let changed = original.replace("= 1", "= 2");
        assert_eq!(original.len(), changed.len());
        fs::write(&source, original).unwrap();
        let mut assets = AssetStore::open(root).unwrap();
        assets.import("spin", "Assets/spin.lua").unwrap();
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.actions = serde_json::from_value(serde_json::json!({
            "bad":{"kind":{"type":"button","keys":["space"]}}
        }))
        .unwrap();
        for (index, object) in scene.objects.iter_mut().take(2).enumerate() {
            let movement = if index == 0 {
                ScriptMovement::Ordinary
            } else {
                object.components.push(ComponentInstance {
                    id: "mover-sphere".into(),
                    enabled: true,
                    kind: Component::Collider {
                        role: ColliderRole::Blocker,
                        offset: [0.; 3],
                        shape: ColliderShape::Sphere { radius: 0.25 },
                        friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                        bounciness: 0.0,
                        one_way: None,
                        material: None,
                    },
                });
                ScriptMovement::KinematicSphere
            };
            object.components.push(ComponentInstance {
                id: format!("{}-script", object.id),
                enabled: true,
                kind: Component::Script {
                    binding: BehaviorBinding {
                        target: BindingTarget::Object(object.id.clone()),
                        source_id: "spin".into(),
                        enabled: true,
                        properties: BTreeMap::new(),
                        commands: BTreeMap::new(),
                        state_defaults: BTreeMap::new(),
                    },
                    source_kind: Some(ScriptSourceKind::Asset),
                    movement,
                },
            });
        }
        let prefab = PrefabSource::from_selection(&scene, &scene.objects[0].id).unwrap();
        let mut placed = ComponentSession::new(scene.clone()).unwrap();
        placed
            .place_prefab(
                0,
                "spinner-prefab".into(),
                prefab.content_hash().unwrap(),
                &prefab,
                "placed-spinner",
                Transform::default(),
                None,
            )
            .unwrap();
        let copied = placed
            .scene()
            .objects
            .iter()
            .find(|object| object.id == "placed-spinner")
            .unwrap();
        assert!(copied.components.iter().any(|component| matches!(
            &component.kind,
            Component::Script { binding, source_kind: Some(ScriptSourceKind::Asset), .. }
                if binding.source_id == "spin" && binding.object_id() == Some("placed-spinner"))));
        crate::scene_editor::save_scene_in_project(&scene, &path);
        let authored = fs::read_to_string(&path).unwrap();
        assert_eq!(authored.matches("\"movement\"").count(), 1);
        assert!(authored.contains("kinematic_sphere"));
        let session = ComponentSession::open(&path).unwrap();
        let capture = |assets: &AssetStore| BuildRequest::capture(&session, Some(assets)).unwrap();
        let stale = capture(&assets);
        fs::write(&source, &changed).unwrap();
        let refused = root.join("refused");
        let not_cancelled = AtomicBool::new(false);
        assert!(matches!(stale.publish(&refused, &player, &not_cancelled),
            Err(PublishError::Failed(error)) if error.diagnostic.contains("Assets/spin.lua")));
        assert!(!refused.exists());
        assets.refresh("spin").unwrap();
        let destination = root.join("built");
        capture(&assets)
            .publish(&destination, &player, &not_cancelled)
            .unwrap();
        let baked = built_scene(&destination);
        assert!(baked.sources.is_empty());
        assert!(baked.script_asset_ids().is_empty());
        assert_eq!(baked.script_files.len(), 2);
        assert!(baked.script_files.values().all(|file| {
            file.text == changed && file.asset_id == "spin" && file.path == "Assets/spin.lua"
        }));
        let mut engine = rot_behavior::Engine::new(Default::default()).unwrap();
        let mut runtime = engine.reset_component(&baked, 0).unwrap();
        let authoring = runtime.authoring_snapshot().clone();
        let ordinary_id = &authoring.bindings[&format!("{}-script", scene.objects[0].id)].source_id;
        let kinematic_id =
            &authoring.bindings[&format!("{}-script", scene.objects[1].id)].source_id;
        assert_ne!(ordinary_id, kinematic_id);
        engine.step(&mut runtime).unwrap();
        let moved = runtime.component_transforms().unwrap()[1].clone();
        assert_ne!(moved.translation, scene.objects[1].transform.translation);
        let trigger = serde_json::from_value(serde_json::json!({
            "bad":{"type":"button","held":true,"pressed":true,"released":false}
        }))
        .unwrap();
        let error = engine.step_with_input(&mut runtime, &trigger).unwrap_err();
        assert!(error
            .to_string()
            .contains("exact move_and_slide translation"));
        assert_eq!(runtime.tick(), 1);
        assert_eq!(runtime.component_transforms().unwrap()[1], moved);
        assert_eq!(ComponentScene::read_project_scene(&path).unwrap(), scene);

        let mut persistent_kinematic = baked;
        persistent_kinematic
            .script_files
            .get_mut(kinematic_id)
            .unwrap()
            .text = r#"return {on_update=function(o,p,dt,h)
                if dt > 0 then o.translation[1] = 1 end
            end}"#
            .into();
        let mut bad_runtime = engine.reset_component(&persistent_kinematic, 0).unwrap();
        let error = engine.step(&mut bad_runtime).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("exact move_and_slide translation"),
            "{error}"
        );
        assert_eq!(bad_runtime.tick(), 0);
        assert_eq!(
            bad_runtime.component_transforms().unwrap()[1],
            scene.objects[1].transform
        );

        persistent_kinematic
            .script_files
            .get_mut(kinematic_id)
            .unwrap()
            .text = r#"return {on_update=function(o,p,dt,h)
                if dt > 0 then
                    o.translation = h.move_and_slide({0.125, 0, 0}).suggested_translation
                end
            end}"#
            .into();
        let mut persistent_runtime = engine.reset_component(&persistent_kinematic, 0).unwrap();
        engine.step(&mut persistent_runtime).unwrap();
        assert_eq!(persistent_runtime.tick(), 1);
        assert_eq!(persistent_runtime.component_transforms().unwrap()[1], moved);
    }

    #[test]
    fn builds_large_component_scene_from_verified_saved_bytes() {
        use rot_scene::component_scene::PrefabSource;

        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let input = root.join("large.scene.json");
        let player = root.join("player");
        fs::write(&player, b"test player").unwrap();
        executable_fixture(&player, 0o755);
        let scene = rot_render::benchmark::scene(5_000).unwrap();
        scene.save_new(&input).unwrap();
        let original = fs::read(&input).unwrap();
        assert!(original.len() as u64 > rot_scene::MAX_FILE_BYTES);
        let mut session = ComponentSession::open(&input).unwrap();
        let build = |name: &str, session: &ComponentSession, assets: Option<&AssetStore>| {
            let destination = root.join(name);
            BuildRequest::capture(session, assets)
                .unwrap()
                .publish(&destination, &player, &AtomicBool::new(false))
                .unwrap();
            destination
        };
        let plain = build("plain", &session, None);
        assert_eq!(fs::read(&input).unwrap(), original);
        let resources = rot_app::ResourceRoot::new(&plain).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        let runtime = manifest.load_runtime_scene(&resources).unwrap();
        assert_eq!(runtime.scene().objects.len(), 5_000);

        // A same-length external change still fails the saved SHA guard.
        let changed = String::from_utf8(original.clone())
            .unwrap()
            .replacen("Object 0", "Object X", 1);
        assert_eq!(changed.len(), original.len());
        fs::write(&input, changed).unwrap();
        let refused = root.join("stale-scene");
        assert!(matches!(
            BuildRequest::capture(&session, None).unwrap().publish(
                &refused,
                &player,
                &AtomicBool::new(false)
            ),
            Err(PublishError::Failed(BuildFailure {
                kind: BuildFailureKind::SceneUnavailable,
                ..
            }))
        ));
        assert!(!refused.exists());
        fs::write(&input, original).unwrap();

        let prefab = PrefabSource::from_selection(session.scene(), "object-0").unwrap();
        session
            .link_prefab(
                0,
                "roof".into(),
                "Assets/Roof.prefab".into(),
                &prefab,
                |edit| {
                    rot_assets::publish_project_prefab(
                        root,
                        &edit.path_hint,
                        &edit.asset,
                        edit.before.as_deref(),
                        edit.after.as_deref(),
                    )
                    .map_err(|error| rot_scene::SceneError::Invalid(error.to_string()))
                },
            )
            .unwrap();
        assert!(BuildRequest::capture(&session, None).is_err());
        session.save(&input).unwrap();
        let assets = AssetStore::open(root).unwrap();
        let built = build("baked", &session, Some(&assets));
        let baked = built_scene(&built);
        assert_eq!(baked.objects, session.scene().objects);
        assert!(baked.prefabs.is_empty());
        assert_eq!(ComponentScene::open(&input).unwrap().prefabs.len(), 1);
    }

    #[test]
    fn builds_disabled_component_assets_and_keeps_game_visibility() {
        use rot_assets::TextureRole;
        use rot_scene::component_scene::{Component, ComponentInstance, Geometry};
        use rot_scene::{LightKind, OpaqueMaterial};

        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("source");
        fs::create_dir(&root).unwrap();
        let player = root.join("player");
        fs::write(&player, b"test player").unwrap();
        executable_fixture(&player, 0o755);
        fs::write(
            root.join("hidden.obj"),
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        )
        .unwrap();
        let mut png = png::Encoder::new(fs::File::create(root.join("hidden.png")).unwrap(), 1, 1);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.write_header()
            .unwrap()
            .write_image_data(&[100, 20, 40, 255])
            .unwrap();
        let mut assets = AssetStore::open(&root).unwrap();
        assets.import("hidden-model", "hidden.obj").unwrap();
        assets.import("hidden-color", "hidden.png").unwrap();
        assets
            .import_texture("hidden-roughness", "hidden.png", TextureRole::Roughness)
            .unwrap();

        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.materials.insert(
            "hidden-material".into(),
            OpaqueMaterial {
                base_color_texture: Some("hidden-color".into()),
                roughness_texture: Some("hidden-roughness".into()),
                ..OpaqueMaterial::default()
            },
        );
        let mesh = |id: &str, enabled| ComponentInstance {
            id: id.into(),
            enabled,
            kind: Component::MeshRenderer {
                geometry: Geometry::Imported {
                    asset: "hidden-model".into(),
                },
                tint: [1.0; 4],
                material: Some("hidden-material".into()),
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        };
        let light = |id: &str| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::Light {
                color: [1.0; 3],
                intensity: 2.0,
                kind: LightKind::Point {
                    range: 6.0,
                    shadow: Default::default(),
                },
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        };
        scene.objects[0].enabled = false;
        scene.objects[1].parent = Some(scene.objects[0].id.clone());
        scene.objects[1].components =
            vec![mesh("hidden-child-mesh", true), light("hidden-child-light")];
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "lamp".into(),
            name: "Lamp".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![
                mesh("lamp-disabled-mesh", false),
                light("lamp-enabled-light"),
            ],
        });
        let path = root.join("scene.json");
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        assert!(matches!(
            BuildRequest::capture(&session, None),
            Err(BuildFailure {
                kind: BuildFailureKind::AssetUnavailable,
                ..
            })
        ));
        let destination = folder.path().join("build");
        BuildRequest::capture(&session, Some(&assets))
            .unwrap()
            .publish(&destination, &player, &AtomicBool::new(false))
            .unwrap();

        let relocated = folder.path().join("relocated");
        fs::rename(destination, &relocated).unwrap();
        fs::rename(root, folder.path().join("offline-source")).unwrap();
        let resources = rot_app::ResourceRoot::new(&relocated).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        let packaged = manifest.load_runtime_scene(&resources).unwrap();
        assert_eq!(packaged.scene(), &scene);
        let meshes = manifest.load_meshes(&resources).unwrap();
        let textures = manifest.load_textures(&resources).unwrap();
        assert!(meshes.contains_key("hidden-model"));
        let original = fs::read(folder.path().join("offline-source/hidden.png")).unwrap();
        for (id, role, format) in [
            (
                "hidden-color",
                TextureRole::BaseColor,
                rot_assets::TextureFormat::Bc1Srgb,
            ),
            (
                "hidden-roughness",
                TextureRole::Roughness,
                rot_assets::TextureFormat::Bc4Unorm,
            ),
        ] {
            let path = &manifest.textures[id];
            assert!(path.ends_with(".rottex"));
            assert_eq!(textures[id].role, role);
            assert_eq!(textures[id].format, format);
            assert_eq!(
                resources.texture_pin(path, role).unwrap().source_sha256(),
                rot_assets::ResourcePin::texture(&original, role).source_sha256()
            );
        }
        let mut engine = rot_behavior::Engine::new(Default::default()).unwrap();
        let runtime = engine.reset_component(packaged.scene(), 0).unwrap();
        assert_eq!(runtime.scene().objects.len(), 1);
        assert_eq!(runtime.scene().objects[0].id, scene.objects[2].id);
        let expected = scene.world_matrices().unwrap()[2].as_mat4();
        assert_eq!(
            runtime.draw_frame().hierarchy().unwrap().matrices(),
            [expected]
        );
        assert!(runtime
            .scene()
            .lighting
            .light("lamp-enabled-light")
            .is_some());
        assert!(runtime
            .scene()
            .lighting
            .light("hidden-child-light")
            .is_none());
        let preview = rot_render::component_preview::project(packaged.scene()).unwrap();
        assert!(preview
            .framed_camera(&["lamp"].into(), &meshes, 1.0, None, None)
            .is_none());
        rot_app::Content::from_component_frame(runtime.draw_frame().clone(), meshes, textures)
            .unwrap();

        let mut malformed = manifest.clone();
        malformed.meshes.remove("hidden-model");
        malformed.mesh_normal_policies.remove("hidden-model");
        assert!(
            matches!(malformed.load_runtime_scene(&resources), Err(message) if message.contains("required mesh hidden-model"))
        );
        let mut malformed = manifest;
        malformed
            .texture_roles
            .as_mut()
            .unwrap()
            .insert("hidden-color".into(), TextureRole::Roughness);
        assert!(
            matches!(malformed.load_runtime_scene(&resources), Err(message) if message.contains("hidden-color") && message.contains("wrong role"))
        );
    }

    #[test]
    fn builds_ship_the_baked_lighting_texture() {
        use rot_scene::{BakedLighting, BakedRenderer};

        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("source");
        fs::create_dir(&root).unwrap();
        let player = root.join("player");
        fs::write(&player, b"test player").unwrap();
        executable_fixture(&player, 0o755);
        let mut assets = AssetStore::open(&root).unwrap();
        // 24 vertex values, then a 4 by 4 lightmap.
        let values: Vec<[f32; 3]> = (0..40).map(|i| [0.5, 0.25, i as f32 / 40.0]).collect();
        let hdr = rot_render::bake_inputs::encode_hdr(&values);
        let published = assets.publish_baked_lighting(&hdr, || true).unwrap();
        let changed = std::collections::BTreeSet::from([PathBuf::from(&published.source)]);
        assert!(assets.reconcile_project_files(&changed, || true).is_empty());
        let texture = assets
            .infos()
            .find(|info| info.source == published.source)
            .unwrap()
            .id
            .clone();

        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let renderer = scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find(|component| {
                matches!(
                    component.kind,
                    rot_scene::component_scene::Component::MeshRenderer { .. }
                )
            })
            .unwrap()
            .id
            .clone();
        scene.baked_lighting = Some(BakedLighting {
            texture: texture.clone(),
            inputs: "a".repeat(64),
            renderers: vec![BakedRenderer {
                component: renderer,
                mesh: "0123456789abcdef".into(),
                vertices: 24,
                offset: 0,
                lightmap: Some(rot_scene::BakedLightmap {
                    offset: 24,
                    width: 4,
                    height: 4,
                    density: [16.0; 3],
                }),
            }],
            layout: rot_render::lightmap_layout::LAYOUT_VERSION,
        });
        scene.lightmap_texels_per_metre = Some(16);
        let path = root.join("scene.json");
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let destination = folder.path().join("build");
        BuildRequest::capture(&session, Some(&assets))
            .unwrap()
            .publish(&destination, &player, &AtomicBool::new(false))
            .unwrap();

        fs::rename(root, folder.path().join("offline-source")).unwrap();
        let resources = rot_app::ResourceRoot::new(&destination).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        let packaged = manifest.load_runtime_scene(&resources).unwrap();
        assert_eq!(packaged.scene().baked_lighting, scene.baked_lighting);
        assert_eq!(packaged.scene().lightmap_texels_per_metre, Some(16));
        let textures = manifest.load_textures(&resources).unwrap();
        let shipped = &textures[&texture];
        assert_eq!(shipped.format, rot_assets::TextureFormat::Rgba16Float);
        assert_eq!((shipped.mips[0].width, shipped.mips[0].height), (40, 1));
        let first = &shipped.mips[0].bytes[..2];
        assert_eq!(half_float(first), 0.5);
    }

    fn half_float(bytes: &[u8]) -> f32 {
        // Little-endian IEEE half: sign, five exponent bits, ten mantissa.
        let bits = u16::from_le_bytes([bytes[0], bytes[1]]);
        let exponent = i32::from((bits >> 10) & 0x1f);
        let mantissa = f32::from(bits & 0x3ff);
        assert!(exponent > 0 && exponent < 31 && bits & 0x8000 == 0);
        (1.0 + mantissa / 1024.0) * 2.0_f32.powi(exponent - 15)
    }

    #[test]
    fn builds_static_point_lights_with_the_editor_projection() {
        use rot_scene::component_scene::{Component, ComponentInstance};
        use rot_scene::LightKind;

        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let input = root.join("scene.json");
        let player = root.join("player");
        fs::write(&player, b"test player").unwrap();
        executable_fixture(&player, 0o755);
        let mut authored =
            ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let lamp = |id: &str| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::Light {
                color: [0.4, 0.8, 0.3],
                intensity: 2.5,
                kind: LightKind::Point {
                    range: 8.0,
                    shadow: Default::default(),
                },
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        };
        authored.objects[0].components.push(lamp("accent"));
        // Build accepts the mixed mesh/light object even with no hierarchy.
        let build = |scene: &ComponentScene, name: &str| {
            let input = input.with_file_name(format!("{name}.json"));
            scene.save_new(&input).unwrap();
            let session = ComponentSession::open(&input).unwrap();
            let destination = root.join(name);
            BuildRequest::capture(&session, None)
                .unwrap()
                .publish(&destination, &player, &AtomicBool::new(false))
                .unwrap();
            let resources = rot_app::ResourceRoot::new(&destination).unwrap();
            let manifest = CreationManifest::load(&resources).unwrap();
            manifest.load_runtime_scene(&resources).unwrap()
        };
        let mut engine = rot_behavior::Engine::new(Default::default()).unwrap();
        let flat = build(&authored, "flat");
        let flat_runtime = engine.reset_component(flat.scene(), 0).unwrap();
        assert_eq!(flat_runtime.scene().lighting.light_count(), 1);
        assert_eq!(flat_runtime.scene().objects.len(), authored.objects.len());

        let parent_translation = authored.objects[0].transform.translation;
        let parent = authored.objects[0].id.clone();
        authored.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "lamp".into(),
            name: "Lamp".into(),
            enabled: true,
            parent: Some(parent),
            transform: Transform {
                translation: [0.0, 2.0, 0.0],
                ..Transform::default()
            },
            components: (0..rot_scene::MAX_CLUSTERED_LOCAL_LIGHTS)
                .map(|index| lamp(&format!("lamp-{index}")))
                .collect(),
        });
        let runtime_scene = build(&authored, "parented");
        assert_eq!(runtime_scene.scene(), &authored);
        let runtime = engine.reset_component(runtime_scene.scene(), 0).unwrap();
        assert!(runtime.light_budget_exceeded());
        let materialized = runtime.materialized_scene();
        let editor_preview = rot_render::component_preview::project(&authored).unwrap();
        assert_eq!(&materialized, editor_preview.scene());
        assert_eq!(
            materialized.lighting.light_count(),
            rot_scene::MAX_CLUSTERED_LOCAL_LIGHTS
        );
        let translation = materialized
            .lighting
            .light("lamp-0")
            .unwrap()
            .transform
            .translation;
        assert_eq!(
            translation,
            [
                parent_translation[0],
                parent_translation[1] + 2.0,
                parent_translation[2]
            ]
        );
        assert!(materialized
            .lighting
            .light(&format!(
                "lamp-{}",
                rot_scene::MAX_CLUSTERED_LOCAL_LIGHTS - 1
            ))
            .is_none());
    }

    #[test]
    fn build_loads_model_geometry_and_pins_it_like_the_project() {
        use rot_assets::MeshNormalPolicy;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let path = root.join("project.json");
        let player = root.join(PLAYER);
        fs::write(&player, b"test player bytes").unwrap();
        executable_fixture(&player, 0o755);
        fs::write(
            root.join("rig.glb"),
            rot_assets::fixtures::animated_glb(Default::default()),
        )
        .unwrap();
        let mut assets = AssetStore::open(root).unwrap();
        let model = assets.import_glb_at(0, "rig", "rig.glb").unwrap();
        let mut scene = Scene::demo();
        for (object, mesh) in scene
            .objects
            .iter_mut()
            .zip(model.nodes.values().filter_map(|node| node.mesh_id.clone()))
        {
            object.mesh = Some(mesh);
        }
        ComponentScene::from_legacy(&Session::new(scene).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        drop(assets);

        let session = ComponentSession::open(&path).unwrap();
        let assets = AssetStore::open(root).unwrap();
        let destination = root.join("package");
        BuildRequest::capture(&session, Some(&assets))
            .unwrap()
            .publish(&destination, &player, &AtomicBool::new(false))
            .unwrap();
        let resources = rot_app::ResourceRoot::new(&destination).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        let meshes = manifest.load_meshes(&resources).unwrap();
        assert_eq!(meshes.len(), 2);
        let mut pins = BTreeMap::new();
        for (id, path) in &manifest.meshes {
            assert!(path.ends_with(".rotmesh"));
            assert_eq!(meshes[id].as_ref(), assets.mesh(id).unwrap());
            pins.insert(
                id.clone(),
                resources
                    .mesh_pin(path, manifest.mesh_normal_policies[id])
                    .unwrap(),
            );
        }
        let export = assets
            .export_snapshot(&manifest.meshes.keys().cloned().collect())
            .unwrap();
        assert_eq!(
            rot_assets::resource_identity(&pins),
            export.resource_identity().unwrap()
        );

        let warm = root.join("warm");
        BuildRequest::capture(&session, Some(&assets))
            .unwrap()
            .publish(&warm, &player, &AtomicBool::new(false))
            .unwrap();
        for file in manifest.meshes.values() {
            assert_eq!(
                fs::read(warm.join(file)).unwrap(),
                fs::read(destination.join(file)).unwrap()
            );
        }
        let generation = root.join(".rot-models").join(format!("{}.glb", model.hash));
        fs::write(generation, b"tampered accepted model generation").unwrap();
        let refused = root.join("refused");
        assert!(matches!(
            BuildRequest::capture(&session, Some(&assets)).unwrap()
                .publish(&refused, &player, &AtomicBool::new(false)),
            Err(PublishError::Failed(failure)) if failure.diagnostic.contains("hash mismatch")
        ));
        assert!(!refused.exists());

        let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        fs::write(destination.join("legacy.obj"), obj).unwrap();
        assert_eq!(resources.mesh("legacy.obj").unwrap().indices.len(), 3);
        fs::write(destination.join("corrupt.rotmesh"), obj).unwrap();
        let policy = MeshNormalPolicy::AuthoredWhenComplete;
        assert!(resources
            .mesh_with_normal_policy("corrupt.rotmesh", policy)
            .is_err());
        assert!(resources.mesh_pin("corrupt.rotmesh", policy).is_err());
    }

    #[test]
    fn build_captures_unattached_lua_modules_and_rejects_stale_module_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let source = root.join("scene.json");
        let assets_dir = root.join("Assets/Scripts");
        let lua_path = assets_dir.join("helper.lua");
        fs::create_dir_all(&assets_dir).unwrap();
        fs::write(&lua_path, "return {value = 1}").unwrap();
        let mut assets = AssetStore::open(root).unwrap();
        assets
            .import("helper", "Assets/Scripts/helper.lua")
            .unwrap();
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("modules")).unwrap()).unwrap();
        scene.save_new(&source).unwrap();
        let saved = ComponentSession::open(&source).unwrap();
        let stale = BuildRequest::capture(&saved, Some(&assets)).unwrap();
        fs::write(&lua_path, "return {value = 2}").unwrap();
        let player = root.join(PLAYER);
        fs::write(&player, b"dummy player").unwrap();
        executable_fixture(&player, 0o755);
        let cancel = AtomicBool::new(false);
        let destination = root.join("built");
        assert!(matches!(stale.publish(&destination, &player, &cancel),
            Err(PublishError::Failed(error)) if error.diagnostic.contains("Assets/Scripts/helper.lua")));
        assert!(!destination.exists());

        assets.refresh("helper").unwrap();
        BuildRequest::capture(&saved, Some(&assets))
            .unwrap()
            .publish(&destination, &player, &cancel)
            .unwrap();
        let baked = built_scene(&destination);
        assert!(baked.script_files.is_empty());
        assert_eq!(
            baked.script_modules["Assets/Scripts/helper.lua"].text,
            "return {value = 2}"
        );
        assert_eq!(ComponentScene::open(source).unwrap(), scene);
    }

    #[test]
    fn build_preserves_v23_and_publishes_only_a_complete_new_folder() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let input = root.join("source.json");
        let destination = root.join("built");
        let player = root.join(PLAYER);
        fs::write(&player, b"test player bytes").unwrap();
        executable_fixture(&player, 0o755);

        fs::write(
            root.join("triangle.obj"),
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        let mut assets = AssetStore::open(root).unwrap();
        assets.import("triangle", "triangle.obj").unwrap();
        let mut scene = Scene::demo();
        scene.objects[0].mesh = Some("triangle".into());
        let legacy = Session::new(scene).unwrap();
        let mut authored = ComponentScene::from_legacy(&legacy).unwrap();
        authored.objects[1].parent = Some("nested".into());
        authored.objects[1].transform.translation = [1.5, 0.5, 0.0];
        authored.objects[1].transform.rotation = [0.0, 0.0, 0.6];
        authored.objects[0].parent = Some("root".into());
        authored.objects.extend([
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "nested".into(),
                name: "Nested".into(),
                enabled: true,
                parent: Some("left".into()),
                transform: Transform {
                    translation: [1.0, 2.0, 0.0],
                    ..Transform::default()
                },
                components: Vec::new(),
            },
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "root".into(),
                name: "Root".into(),
                enabled: true,
                parent: None,
                transform: Transform {
                    translation: [8.0, 5.0, 2.0],
                    rotation: [0.0, 0.4, 0.0],
                    scale: [2.0, 0.5, 3.0],
                },
                components: Vec::new(),
            },
        ]);
        let world = authored.world_matrices().unwrap()[1];
        assert!(Transform::try_from_affine(world).is_err());
        authored.save_new(&input).unwrap();
        let session = ComponentSession::open(&input).unwrap();
        let original = fs::read(&input).unwrap();

        assert!(matches!(
            BuildRequest::capture(&session, None),
            Err(BuildFailure {
                kind: BuildFailureKind::AssetUnavailable,
                ..
            }),
        ));
        let capture = || BuildRequest::capture(&session, Some(&assets)).unwrap();
        assert!(matches!(
            capture().publish(&destination, &player, &AtomicBool::new(true)),
            Err(PublishError::Cancelled),
        ));
        assert!(!destination.exists());
        let assert_issue = |result, expected| {
            assert!(matches!(
                result,
                Err(PublishError::Failed(BuildFailure {kind, ..})) if kind == expected,
            ));
        };
        let not_cancelled = AtomicBool::new(false);
        assert_issue(
            capture().publish(&root.join("missing/new"), &player, &not_cancelled),
            BuildFailureKind::ParentUnavailable,
        );
        assert_issue(
            capture().publish(&destination, &root.join("missing-player"), &not_cancelled),
            BuildFailureKind::PlayerUnavailable,
        );
        #[cfg(target_os = "linux")]
        {
            executable_fixture(&player, 0o644);
            assert_issue(
                capture().publish(&destination, &player, &not_cancelled),
                BuildFailureKind::PlayerUnavailable,
            );
            executable_fixture(&player, 0o755);
        }
        let executable = capture()
            .publish(&destination, &player, &not_cancelled)
            .unwrap();
        assert_eq!(fs::read(executable).unwrap(), b"test player bytes");
        assert_eq!(fs::read(&input).unwrap(), original);
        let resources = rot_app::ResourceRoot::new(&destination).unwrap();
        let manifest = CreationManifest::load(&resources).unwrap();
        let runtime = manifest.load_runtime_scene(&resources).unwrap();
        assert_eq!(runtime.scene(), &authored);
        let preview = rot_render::component_preview::project(runtime.scene()).unwrap();
        assert_eq!(preview.scene().objects[0].mesh.as_deref(), Some("triangle"));
        let meshes = manifest.load_meshes(&resources).unwrap();
        assert_eq!(meshes.len(), 1);
        let fitted = preview
            .framed_camera(&["center"].into(), &meshes, 1.0, None, None)
            .unwrap();
        for (actual, expected) in fitted.target.into_iter().zip(world.w_axis.to_array()) {
            assert!((f64::from(actual) - expected).abs() < 1e-5);
        }
        fs::write(destination.join("sentinel"), b"keep this").unwrap();
        assert_issue(
            capture().publish(&destination, &player, &not_cancelled),
            BuildFailureKind::DestinationOccupied,
        );
        assert_eq!(
            fs::read(destination.join("sentinel")).unwrap(),
            b"keep this"
        );
        assert_eq!(fs::read(&input).unwrap(), original);
        let mut changed = original;
        changed.push(b' ');
        fs::write(&input, &changed).unwrap();
        let conflict = root.join("scene-conflict");
        assert_issue(
            capture().publish(&conflict, &player, &not_cancelled),
            BuildFailureKind::SceneUnavailable,
        );
        assert!(!conflict.exists());
    }

    #[test]
    fn cancellation_and_launch_failure_have_distinct_outcomes() {
        let root = tempfile::tempdir().unwrap();
        let scene = root.path().join("scene.json");
        let mut ui = BuildUi::default();
        let deliver = |ui: &mut BuildUi, result, cancelled| {
            let (sender, receiver) = mpsc::sync_channel(1);
            ui.worker = Some(BuildWorker {
                result: receiver,
                cancel: Arc::new(AtomicBool::new(cancelled)),
                stage: Arc::new(AtomicU8::new(BuildStage::Preparing as u8)),
                started: Instant::now(),
                run: true,
                request_id: None,
                warnings: Vec::new(),
                log_path: None,
            });
            assert_eq!(ui.inspect()["state"], "building");
            assert!(sender.send(result).is_ok());
            ui.poll();
        };

        ui.open(
            &scene,
            "scene",
            super::super::project_startup::Observation::read(root.path()),
        );
        deliver(&mut ui, Err(PublishError::Cancelled), true);
        assert!(!ui.is_open());
        assert_eq!(
            ui.inspect(),
            json!({"state":"cancelled", "published":false, "failure":null, "output_format":"folder", "archive_bytes":null,
                "player_window": super::super::project_startup::player_context(&PlayerWindow::default(), "scene")})
        );

        ui.open(
            &scene,
            "scene",
            super::super::project_startup::Observation::read(root.path()),
        );
        assert_eq!(ui.inspect()["state"], "cancelled");
        let output_parent = root.path().canonicalize().unwrap().join("Build Exports");
        let output = output_parent.join("Published Folder");
        fs::create_dir_all(&output).unwrap();
        let application = output.join(APPLICATION);
        fs::write(&application, b"#!/no-such-rot-build-interpreter\n").unwrap();
        executable_fixture(&application, 0o755);
        deliver(
            &mut ui,
            Ok(BuildArtifact::Folder(FolderArtifact {
                path: output.clone(),
                directory: host_build::PublishedFolder::fixture(&output).unwrap(),
                check_warning: Some("Play Check was left out.".into()),
            })),
            false,
        );
        assert!(!ui.is_open(), "launch failure waits in the status bar");
        assert!(application.exists());
        assert!(matches!(
            ui.outcome.as_ref(),
            Some(BuildOutcome::LaunchFailed(failure))
                if failure.diagnostic.contains(application.to_str().unwrap())
        ));
        let mut inspected = ui.inspect();
        assert_eq!(inspected["destination"], output.display().to_string());
        assert!(inspected["elapsed_ms"].is_u64());
        let receipt = inspected.as_object_mut().unwrap();
        receipt.remove("destination");
        receipt.remove("elapsed_ms");
        assert_eq!(
            inspected,
            json!({"state":"launch_failed", "published":true, "output_format":"folder", "archive_bytes":null,
                "development":false, "files":1, "bytes":"33",
                "largest":[{"path":APPLICATION, "bytes":"33"}],
                "warnings":["Play Check was left out."],
                "player_window": super::super::project_startup::player_context(&PlayerWindow::default(), "scene"),
                "failure":{
                "code":"launch_failed",
                "message":Text::BuildLaunchFailed.plain(),
                "recovery":Text::BuildRunManually.plain(),
            }})
        );
        let folder = ui
            .folder
            .as_ref()
            .expect("published output survives launch failure");
        assert_eq!(folder.path_to_open(), Ok(output.as_path()));
        let moved_folder = output_parent.join("Moved Folder");
        fs::rename(&output, &moved_folder).unwrap();
        assert_eq!(folder.path_to_open(), Err(Text::BuildFolderUnavailable));
        #[cfg(target_os = "linux")]
        {
            std::os::unix::fs::symlink(&moved_folder, &output).unwrap();
            assert_eq!(folder.path_to_open(), Err(Text::BuildFolderUnavailable));
            fs::remove_file(&output).unwrap();
        }
        fs::create_dir(&output).unwrap();
        assert_eq!(folder.path_to_open(), Err(Text::BuildFolderUnavailable));

        fs::remove_dir(&output).unwrap();
        fs::rename(&moved_folder, &output).unwrap();
        #[cfg(target_os = "linux")]
        {
            let moved_parent = root.path().join("Redirected Parent");
            fs::rename(&output_parent, &moved_parent).unwrap();
            std::os::unix::fs::symlink(&moved_parent, &output_parent).unwrap();
            assert_eq!(folder.path_to_open(), Err(Text::BuildFolderUnavailable));
        }
        deliver(&mut ui, Err(PublishError::Cancelled), true);
        assert!(ui.folder.is_none());
    }

    #[cfg(target_os = "linux")]
    #[ignore]
    #[test]
    fn measure_release_small_project_build() {
        let player = PathBuf::from(
            std::env::var("ROT_MEASURE_PLAYER")
                .expect("set ROT_MEASURE_PLAYER to target/release/rot-player"),
        );
        assert!(player.is_file(), "missing player at {}", player.display());
        let player_bytes = fs::metadata(&player).unwrap().len();

        let target_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target");
        fs::create_dir_all(&target_dir).unwrap();
        let root = tempfile::tempdir_in(&target_dir).unwrap();
        let project = root.path().join("project");
        let assets_dir = project.join("Assets");
        fs::create_dir_all(&assets_dir).unwrap();
        fs::write(
            assets_dir.join("cube.obj"),
            b"v -0.5 -0.5 0\nv 0.5 -0.5 0\nv 0.5 0.5 0\nv -0.5 0.5 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
        )
        .unwrap();
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, 16, 16);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&vec![200u8; 16 * 16 * 4]).unwrap();
        }
        fs::write(assets_dir.join("albedo.png"), &png_bytes).unwrap();
        fs::write(
            assets_dir.join("spin.lua"),
            b"return {update=function(o,p,dt) o.rotation[2]=o.rotation[2]+dt; return o end}",
        )
        .unwrap();

        let mut assets = AssetStore::open(&project).unwrap();
        assets.import("cube", "Assets/cube.obj").unwrap();
        assets.import("albedo", "Assets/albedo.png").unwrap();
        assets.import("spin", "Assets/spin.lua").unwrap();

        let mut session = Session::new(Scene::demo()).unwrap();
        let revision = session.scene().revision;
        let revision = session
            .set_mesh(revision, "left", Some("cube".into()))
            .unwrap();
        session
            .set_material(
                revision,
                "left",
                rot_scene::OpaqueMaterial {
                    base_color_texture: Some("albedo".into()),
                    ..rot_scene::OpaqueMaterial::default()
                },
            )
            .unwrap();
        let mut scene = ComponentScene::from_legacy(&session).unwrap();
        scene.objects[0]
            .components
            .push(rot_scene::component_scene::ComponentInstance {
                id: "spin-script".into(),
                enabled: true,
                kind: rot_scene::component_scene::Component::Script {
                    source_kind: Some(rot_scene::component_scene::ScriptSourceKind::Asset),
                    binding: rot_scene::BehaviorBinding {
                        target: rot_scene::BindingTarget::Object("left".into()),
                        source_id: "spin".into(),
                        enabled: true,
                        properties: Default::default(),
                        state_defaults: Default::default(),
                        commands: Default::default(),
                    },
                    movement: rot_scene::component_scene::ScriptMovement::Ordinary,
                },
            });
        let scene_path = project.join("small.scene.json");
        scene.save_new(&scene_path).unwrap();
        let component_session = ComponentSession::open(&scene_path).unwrap();

        let mut folder_ms = Vec::with_capacity(5);
        let mut archive_ms = Vec::with_capacity(5);
        let mut archive_bytes = 0u64;
        let cancel = AtomicBool::new(false);

        for iteration in 0..5 {
            let folder_dest = root.path().join(format!("folder-{iteration}"));
            let started = std::time::Instant::now();
            let request = BuildRequest::capture(&component_session, Some(&assets)).unwrap();
            let artifact = request
                .publish_output(&folder_dest, &player, &cancel, OutputFormat::Folder, |_| {})
                .unwrap();
            folder_ms.push(started.elapsed().as_secs_f64() * 1000.0);
            if iteration == 0 {
                let BuildArtifact::Folder(folder) = artifact else {
                    panic!("expected folder artifact");
                };
                let check = std::process::Command::new(folder.path.join(APPLICATION))
                    .args(["--headless", "--ticks", "2"])
                    .output()
                    .unwrap();
                assert!(
                    check.status.success(),
                    "{}",
                    String::from_utf8_lossy(&check.stderr)
                );
            }

            let archive_dest = root.path().join(format!("archive-{iteration}.tar.gz"));
            let started = std::time::Instant::now();
            let request = BuildRequest::capture(&component_session, Some(&assets)).unwrap();
            let artifact = request
                .publish_output(
                    &archive_dest,
                    &player,
                    &cancel,
                    OutputFormat::LinuxArchive,
                    |_| {},
                )
                .unwrap();
            archive_ms.push(started.elapsed().as_secs_f64() * 1000.0);
            let BuildArtifact::Archive(archive) = artifact else {
                panic!("expected archive artifact");
            };
            archive_bytes = archive.bytes;
        }
        println!(
            "{}",
            serde_json::json!({
                "folder_ms": folder_ms,
                "archive_ms": archive_ms,
                "player_bytes": player_bytes,
                "archive_bytes": archive_bytes,
            })
        );
    }
}

#[cfg(test)]
#[path = "component_build/canopy_test.rs"]
mod canopy_test;

#[cfg(test)]
#[path = "component_build/fbx_build_test.rs"]
mod fbx_build_test;

#[cfg(test)]
#[path = "component_build/shapes_build_test.rs"]
mod shapes_build_test;

#[cfg(test)]
#[path = "component_build/timeline_clip_build_test.rs"]
mod timeline_clip_build_test;

#[cfg(test)]
#[path = "component_build/cook_test.rs"]
mod cook_test;

#[cfg(test)]
#[path = "component_build/play_players_test.rs"]
pub(super) mod play_players_test;
#[cfg(test)]
#[path = "component_build/scripts_test.rs"]
mod scripts_test;

#[cfg(test)]
#[path = "component_build/addressed_play_test.rs"]
mod addressed_play_test;
#[cfg(test)]
#[path = "component_build/addressed_same_test.rs"]
mod addressed_same_test;
#[cfg(test)]
#[path = "component_build/addressed_test.rs"]
mod addressed_test;
#[cfg(test)]
#[path = "component_build/open_scenes_play_test.rs"]
mod open_scenes_play_test;
#[cfg(test)]
#[path = "component_build/scene_part_test.rs"]
mod scene_part_test;

#[cfg(test)]
#[path = "component_build/material_function_build_test.rs"]
mod material_function_build_test;

#[cfg(all(test, target_os = "linux"))]
#[path = "component_build/atlas_build_test.rs"]
mod atlas_build_test;
#[cfg(test)]
#[path = "component_build/physics_material_build_test.rs"]
mod physics_material_build_test;

#[cfg(test)]
#[path = "component_build/road_build_test.rs"]
mod road_build_test;

#[cfg(test)]
#[path = "component_build/terrain_build_test.rs"]
mod terrain_build_test;

#[cfg(test)]
#[path = "component_build/editor_scripts_test.rs"]
mod editor_scripts_test;

#[cfg(all(test, target_os = "linux"))]
#[path = "component_build/lua_completion_test.rs"]
mod lua_completion_test;

#[cfg(test)]
#[path = "component_build/script_replay_test.rs"]
mod script_replay_test;

#[cfg(test)]
#[path = "component_build/visual_script_test.rs"]
mod visual_script_test;

#[cfg(test)]
#[path = "component_build/cli_build_test.rs"]
mod cli_build_test;

#[cfg(test)]
#[path = "component_build/startup_build_test.rs"]
mod startup_build_test;

#[cfg(test)]
#[path = "component_build/configurations_test.rs"]
mod configurations_test;

#[cfg(test)]
#[path = "component_build/development_test.rs"]
mod development_test;

#[cfg(test)]
#[path = "component_build/destination_test.rs"]
mod destination_test;

#[cfg(test)]
#[path = "component_build/language_assets_test.rs"]
mod language_assets_test;

#[cfg(test)]
#[path = "component_build/gpu_particles_test.rs"]
mod gpu_particles_test;

#[cfg(test)]
#[path = "component_build/texture_compression_test.rs"]
mod texture_compression_test;
