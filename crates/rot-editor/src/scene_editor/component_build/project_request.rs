//! Capture a build from the project's saved files. Build and
//! `rot-editor --build` both call these, so a command-line build is the same
//! request, staging and publication as the dialog's.
use super::super::project_startup::{
    configurations::DEFAULT_CONFIGURATION, BuildFormat, Observation, ProjectDirectory,
};
use super::*;
use crate::scene_editor::component_workspace::editor_scripts::ProjectScripts;
use crate::scene_editor::import_scripts::{ImportLog, ImportScripts};
use rot_scene::component_scene::{Component, ComponentScene};

/// Read the Startup Scene, its Start Transition target and Scenes in Build
/// from disk, as Build does while its dialog prepares.
pub(super) fn load_startup(observed: Observation) -> Result<Box<BuildStartup>, String> {
    match observed.choice() {
        Ok(Some(_)) => {
            let saved = observed.load_startup()?;
            let transition = observed.load_transition()?;
            let scenes = observed.explicit_build_scenes()?;
            Ok(Box::new(BuildStartup {
                observed,
                saved: Some(Box::new(saved)),
                transition,
                scenes,
            }))
        }
        Ok(None) => {
            observed.explicit_build_scenes()?;
            Ok(Box::new(BuildStartup {
                observed,
                saved: None,
                transition: None,
                scenes: None,
            }))
        }
        Err(reason) => Err(reason.to_owned()),
    }
}

/// The `rot-player` installed beside the running editor.
pub(super) fn player_beside_editor() -> Result<PathBuf, BuildFailure> {
    let executable = std::env::current_exe()
        .map_err(|error| BuildFailureKind::PlayerUnavailable.detail(error))?;
    Ok(executable
        .parent()
        .ok_or_else(|| {
            BuildFailureKind::PlayerUnavailable.detail("The editor has no parent directory.")
        })?
        .join(PLAYER))
}

/// The player a command-line build packages: the dialog's.
pub(crate) fn installed_player() -> Result<PathBuf, ProjectBuildError> {
    Ok(player_beside_editor()?)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CapturePurpose {
    Export,
    EditorPlay,
}

impl BuildStartup {
    /// The request for this project. `session` is the scene open in the
    /// editor, built when the project names no Startup Scene.
    pub(super) fn capture_request(
        &self,
        session: &ComponentSession,
        assets: Option<&AssetStore>,
        purpose: CapturePurpose,
    ) -> Result<BuildRequest, BuildFailure> {
        let observation = self;
        // Keep typed build asset failures distinct from settings conflicts.
        observation
            .observed
            .with_current(|_| {
                observation.observed.verify_transition_target()?;
                let source = observation.saved.as_deref().unwrap_or(session);
                let player = observation.observed.player_window()?.clone();
                let game_key = match purpose {
                    CapturePurpose::Export => Some(observation.observed.build_game_key()?),
                    CapturePurpose::EditorPlay => {
                        observation.observed.game_identity().map(|id| id.raw_key())
                    }
                };
                let input = observation.observed.input_settings()?;
                let audio = observation.observed.audio_settings()?;
                let physics = observation.observed.physics_settings()?;
                let game_variables = observation.observed.game_variables()?;
                let shader_values = observation.observed.shader_values()?;
                let languages = observation.observed.language_assets();
                let capture = |scene: &ComponentSession| {
                    let languages = languages
                        .as_ref()
                        .map_err(|error| BuildFailureKind::SceneUnavailable.detail(error))?;
                    BuildRequest::capture_with(scene, assets, languages.as_ref())
                };
                let request = capture(source).and_then(|mut request| {
                    request.addressed = assets
                        .map(|assets| addressed::AddressedBuild::capture(assets, purpose))
                        .transpose()?
                        .flatten();
                    request.project_root = observation.observed.project_root().to_owned();
                    request.game_name = game_key;
                    request.player = player;
                    request.input = input;
                    request.audio = audio.clone();
                    request.physics = physics.clone();
                    request.game_variables.clone_from(&game_variables);
                    request.shader_values.clone_from(&shader_values);
                    request.strings = observation
                        .observed
                        .string_table()
                        .map_err(|error| BuildFailureKind::SceneUnavailable.detail(error))?;
                    if let Some(transition) = &observation.transition {
                        let mut target = capture(&transition.session).map_err(|failure| {
                            failure.at_transition_target(&transition.session.scene().id)
                        })?;
                        target.project_root = request.project_root.clone();
                        target.input = input;
                        target.audio = audio.clone();
                        target.physics = physics.clone();
                        target.game_variables.clone_from(&game_variables);
                        target.shader_values.clone_from(&shader_values);
                        target.strings.clone_from(&request.strings);
                        let route = StartupTransition::new(
                            source.scene().id.clone(),
                            transition.action_id.clone(),
                            transition.session.scene().id.clone(),
                        );
                        request.transition = Some((route, Box::new(target)));
                    }
                    if let Some(scenes) = &observation.scenes {
                        request.run_lifecycle = false;
                        if let Some((_, target)) = request.transition.as_mut() {
                            target.run_lifecycle = false;
                        }
                        let mut catalog_entries = Vec::new();
                        let mut requests = Vec::new();
                        for (index, (file, scene)) in scenes.iter().enumerate() {
                            let reused_transition = index > 0
                                && observation.transition.as_ref().is_some_and(|route| {
                                    route.session.scene().id == scene.scene().id
                                });
                            let manifest = if index == 0 {
                                DESCRIPTOR_NAME.to_owned()
                            } else if reused_transition {
                                format!("{STARTUP_TARGET_DIRECTORY}/{DESCRIPTOR_NAME}")
                            } else {
                                format!("scenes/{index}/{DESCRIPTOR_NAME}")
                            };
                            catalog_entries.push(BuildScene {
                                scene_id: scene.scene().id.clone(),
                                file: file.clone(),
                                manifest,
                            });
                            if index > 0 && !reused_transition {
                                let mut extra = capture(scene)?;
                                extra.project_root = request.project_root.clone();
                                extra.input = input;
                                extra.audio = audio.clone();
                                extra.physics = physics.clone();
                                extra.game_variables.clone_from(&game_variables);
                                extra.shader_values.clone_from(&shader_values);
                                extra.run_lifecycle = false;
                                requests.push((format!("scenes/{index}"), extra));
                            }
                        }
                        let catalog = SceneCatalog::new(catalog_entries)
                            .map_err(|error| BuildFailureKind::SceneUnavailable.detail(error))?;
                        request.catalog = Some((catalog, requests));
                    }
                    Ok(request)
                });
                observation.observed.verify_transition_target()?;
                Ok(request)
            })
            .map_err(|error| BuildFailureKind::SceneUnavailable.detail(error))?
    }
}

/// How a command line runs its build.
#[derive(Default)]
pub(crate) struct BuildRun {
    pub(crate) cancel: Arc<AtomicBool>,
    /// `--scripts run` or `skip`: whether the project's import and build
    /// scripts run, for this build only. The editor's answer is not read.
    pub(crate) scripts: Option<bool>,
}

/// A finished command-line build.
#[derive(Debug)]
pub(crate) struct ProjectBuild {
    pub(crate) path: PathBuf,
    pub(crate) archive: bool,
    pub(crate) development: bool,
    /// The build configuration, when the command line named one.
    pub(crate) configuration: Option<String>,
    pub(crate) scenes: usize,
    /// The project's scene files this build does not include.
    pub(crate) left_out: Vec<String>,
    /// Missing inner prefabs, one line each, naming the scene.
    pub(crate) missing_prefabs: Vec<String>,
    pub(crate) check_warning: Option<String>,
    /// Project scripts that did not run or could not be read.
    pub(crate) script_warnings: Vec<String>,
}

impl ProjectBuild {
    /// What the build reports beside its result, one line each.
    pub(crate) fn warnings(&self) -> Vec<String> {
        let mut warnings = build_warnings(&self.left_out, &self.missing_prefabs);
        warnings.extend(self.check_warning.iter().cloned());
        warnings.extend(self.script_warnings.iter().cloned());
        warnings
    }
}

/// A finished build's warnings: the scenes it left out, then each missing
/// inner prefab. The result card, stderr and `--json` show the same lines.
pub(crate) fn build_warnings(left_out: &[String], missing_prefabs: &[String]) -> Vec<String> {
    left_out_warning(left_out)
        .into_iter()
        .chain(missing_prefabs.iter().cloned())
        .collect()
}

/// Scene files a message names before "and N more".
const SCENES_NAMED: usize = 5;

fn scene_names(scenes: &[String]) -> String {
    let mut names = scenes[..scenes.len().min(SCENES_NAMED)].join(", ");
    if scenes.len() > SCENES_NAMED {
        let more = Text::BuildScenesLeftOutMore
            .plain()
            .replace("{count}", &(scenes.len() - SCENES_NAMED).to_string());
        names.push_str(&more);
    }
    names
}

/// `text` with the scenes it names, and where to choose what a build holds.
fn about_scenes(text: Text, scenes: &[String]) -> String {
    format!(
        "{} {}",
        text.plain().replace("{scenes}", &scene_names(scenes)),
        Text::BuildScenesLeftOutHint.plain()
    )
}

/// The warning for scene files a build leaves out, if any.
pub(crate) fn left_out_warning(scenes: &[String]) -> Option<String> {
    (!scenes.is_empty()).then(|| about_scenes(Text::BuildScenesLeftOut, scenes))
}

/// Why a project with several scenes and no Startup Scene is not built.
pub(crate) fn several_scenes(scenes: &[String]) -> String {
    about_scenes(Text::BuildSceneSeveral, scenes)
}

impl BuildStartup {
    /// The project's scene files `request` leaves out. `open` is the scene
    /// built when the project names no Startup Scene. A scene a built scene
    /// loads as an additive part ships inside it, so it is not left out.
    pub(super) fn scenes_left_out(
        &self,
        open: Option<&str>,
        request: &BuildRequest,
    ) -> Vec<String> {
        let built = if self.saved.is_none() { open } else { None };
        let mut parts = BTreeSet::new();
        request.scene_parts(&mut parts);
        let mut left_out = self.observed.scenes_left_out(built);
        left_out.retain(|file| !parts.contains(file.as_str()));
        left_out
    }
}

/// Net Sync beside World Parts: a host brings no part for another player.
fn net_parts_warning(scene: &ComponentScene) -> Option<String> {
    let has = |kind: fn(&Component) -> bool| {
        let mut parts = scene.objects.iter().flat_map(|object| &object.components);
        parts.any(|part| part.enabled && kind(&part.kind))
    };
    let both = has(|kind| matches!(kind, Component::WorldPart(_)))
        && has(|kind| matches!(kind, Component::NetSync(_)));
    both.then(|| Text::WorldPartNetWarning.plain().to_owned())
}

impl BuildRequest {
    /// The scene files this request and the scenes it carries bake in as
    /// additive parts: the same parts the build cooks.
    fn scene_parts<'a>(&'a self, parts: &mut BTreeSet<&'a str>) {
        parts.extend(self.script_prefabs.scene_parts());
        if let Some(addressed) = &self.addressed {
            parts.extend(addressed.scene_parts());
        }
        if let Some((_, target)) = &self.transition {
            target.scene_parts(parts);
        }
        for (_, scene) in self.catalog.iter().flat_map(|(_, scenes)| scenes) {
            scene.scene_parts(parts);
        }
    }

    /// One line per missing inner prefab, per picture or sound a language
    /// cannot use, and per Particle System whose Simulate on GPU leaves a
    /// setting out, naming the scene that holds it.
    pub(super) fn prefab_warnings(&self) -> Vec<String> {
        let mut lines = Vec::new();
        self.collect_prefab_warnings(&mut lines);
        if let Some(addressed) = &self.addressed {
            lines.extend(addressed.warnings().cloned());
        }
        lines
    }

    fn collect_prefab_warnings(&self, lines: &mut Vec<String>) {
        let scene = self.source.path().file_name().map_or_else(
            || self.scene.scene().id.clone(),
            |name| name.to_string_lossy().into_owned(),
        );
        let net = net_parts_warning(self.scene.scene());
        // Settings a game's Simulate on GPU systems do without.
        let gpu_particles: Vec<String> =
            rot_scene::particles::gpu::gpu_warnings(self.scene.scene())
                .into_iter()
                .map(|(_, line)| line)
                .collect();
        let warnings = self
            .placed_prefabs
            .warnings()
            .iter()
            .chain(&net)
            .chain(self.script_prefabs.warnings())
            .chain(&self.language_assets.warnings)
            .chain(&gpu_particles);
        for warning in warnings {
            let line = Text::BuildSceneWarning
                .plain()
                .replace("{scene}", &scene)
                .replace("{warning}", warning);
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        if let Some((_, target)) = &self.transition {
            target.collect_prefab_warnings(lines);
        }
        for (_, scene) in self.catalog.iter().flat_map(|(_, scenes)| scenes) {
            scene.collect_prefab_warnings(lines);
        }
    }
}

/// Why a command-line build stopped, with the process exit code for it.
#[derive(Debug)]
pub(crate) struct ProjectBuildError {
    pub(crate) code: &'static str,
    pub(crate) exit: u8,
    pub(crate) message: String,
}

const EXIT_FAILED: u8 = 1;
const EXIT_ARGUMENTS: u8 = 2;
const EXIT_PROJECT: u8 = 3;
const EXIT_DESTINATION: u8 = 4;
const EXIT_PLAYER: u8 = 5;
const EXIT_INTERRUPTED: u8 = 130;

impl ProjectBuildError {
    fn project(message: impl Into<String>) -> Self {
        Self {
            code: "project_unavailable",
            exit: EXIT_PROJECT,
            message: message.into(),
        }
    }

    fn cancelled() -> Self {
        Self {
            code: "cancelled",
            exit: EXIT_INTERRUPTED,
            message: Text::BuildCancelled.plain().into(),
        }
    }

    fn arguments(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            exit: EXIT_ARGUMENTS,
            message: message.into(),
        }
    }
}

impl From<BuildFailure> for ProjectBuildError {
    fn from(failure: BuildFailure) -> Self {
        let (code, message, _) = failure.kind.feedback();
        let exit = match failure.kind {
            BuildFailureKind::SceneUnavailable | BuildFailureKind::AssetUnavailable => EXIT_PROJECT,
            BuildFailureKind::InvalidDestination
            | BuildFailureKind::DestinationOccupied
            | BuildFailureKind::DestinationInAssets
            | BuildFailureKind::ParentUnavailable => EXIT_DESTINATION,
            BuildFailureKind::PlayerUnavailable => EXIT_PLAYER,
            BuildFailureKind::ScriptStopped
            | BuildFailureKind::BuildFailed
            | BuildFailureKind::LaunchFailed => EXIT_FAILED,
        };
        Self {
            code,
            exit,
            message: format!("{} {}", message.plain(), failure.diagnostic),
        }
    }
}

/// A normal (not development) command-line build.
#[cfg(test)]
pub(crate) fn build_project(
    project: &Path,
    destination: &Path,
    archive: bool,
    player: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(&str),
) -> Result<ProjectBuild, ProjectBuildError> {
    let run = BuildRun {
        cancel: Arc::new(AtomicBool::new(cancel.load(Ordering::Relaxed))),
        scripts: None,
    };
    build_project_with(project, destination, archive, false, player, &run, progress)
}

/// Build the project folder's saved game to `destination` without a window,
/// through the same capture, staging and publication as the Build dialog.
/// When the project names no Startup Scene, the scene built is
/// `scene.json`, the scene Open Project opens, or else the project's only
/// scene. `development` comes from the
/// command line only: what the Build dialog remembers does not apply here.
pub(crate) fn build_project_with(
    project: &Path,
    destination: &Path,
    archive: bool,
    development: bool,
    player: &Path,
    run: &BuildRun,
    progress: impl FnMut(&str),
) -> Result<ProjectBuild, ProjectBuildError> {
    let observed = observe_project(project)?;
    build_observed(
        observed,
        destination,
        archive,
        development,
        player,
        run,
        progress,
    )
}

fn observe_project(project: &Path) -> Result<Observation, ProjectBuildError> {
    ProjectDirectory::capture(project)
        .and_then(|directory| directory.observe())
        .map_err(|error| ProjectBuildError::project(format!("{}: {error}", project.display())))
}

/// A project seen through the build configuration a command line named.
pub(crate) struct ConfiguredProject {
    observed: Observation,
    pub(crate) name: String,
    pub(crate) archive: bool,
    pub(crate) development: bool,
}

impl ConfiguredProject {
    /// Unlike a build without `--config`, Default here means the options the
    /// Build dialog and Project Settings keep for it.
    pub(crate) fn open(project: &Path, name: &str) -> Result<Self, ProjectBuildError> {
        let observed = observe_project(project)?;
        let found = observed
            .configurations()
            .map_err(ProjectBuildError::project)?
            .find(name)
            .map_err(|message| ProjectBuildError::arguments("unknown_configuration", message))?
            .cloned();
        let observed = observed.with_configuration(found);
        let options = observed
            .build_preferences()
            .map_err(ProjectBuildError::project)?;
        Ok(Self {
            name: observed
                .configuration()
                .map_or(DEFAULT_CONFIGURATION, |one| one.name())
                .to_owned(),
            archive: options.format == BuildFormat::LinuxArchive,
            development: options.development,
            observed,
        })
    }

    /// The configuration's own output folder.
    pub(crate) fn output(&self) -> Result<PathBuf, ProjectBuildError> {
        match self.observed.output_folder() {
            Ok(Some(folder)) => Ok(folder),
            Ok(None) => Err(ProjectBuildError::arguments(
                "output_folder_missing",
                format!(
                    "Configuration {} has no output folder. Add --out DESTINATION.",
                    self.name
                ),
            )),
            Err(message) => Err(ProjectBuildError {
                code: "invalid_destination",
                exit: EXIT_DESTINATION,
                message: format!("Configuration {}: {message}", self.name),
            }),
        }
    }

    pub(crate) fn build(
        self,
        destination: &Path,
        archive: bool,
        development: bool,
        player: &Path,
        run: &BuildRun,
        progress: impl FnMut(&str),
    ) -> Result<ProjectBuild, ProjectBuildError> {
        if archive && !cfg!(target_os = "linux") {
            return Err(ProjectBuildError::arguments(
                "unsupported_format",
                format!(
                    "Configuration {} makes a Linux archive. Add --format folder.",
                    self.name
                ),
            ));
        }
        let mut built = build_observed(
            self.observed,
            destination,
            archive,
            development,
            player,
            run,
            progress,
        )?;
        built.configuration = Some(self.name);
        Ok(built)
    }
}

fn build_observed(
    observed: Observation,
    destination: &Path,
    archive: bool,
    development: bool,
    player: &Path,
    run: &BuildRun,
    mut progress: impl FnMut(&str),
) -> Result<ProjectBuild, ProjectBuildError> {
    let root = observed.project_root().to_owned();
    // Before the import below, which may write files.
    let scripts = ProjectScripts::read(&root);
    let mut script_warnings = scripts.unread.clone();
    let files = scripts.files();
    let run_scripts = !files.is_empty()
        && run.scripts.ok_or_else(|| {
            ProjectBuildError::arguments(
                "scripts_flag_missing",
                Text::BuildScriptsFlag
                    .plain()
                    .replace("{files}", &files.join(", ")),
            )
        })?;
    if !files.is_empty() && !run_scripts {
        script_warnings.push(Text::BuildScriptsSkipped.plain().to_owned());
    }
    refuse_destination_in_assets(&root, destination).map_err(ProjectBuildError::from)?;
    observed
        .player_window()
        .map_err(|error| ProjectBuildError::project(format!("Player settings: {error}")))?;
    // Importing an unseen asset may write a sidecar and a project catalog.
    // Reject unassigned games first. Capture rechecks this same observation
    // under the project lock before using its key in the manifests.
    if observed.game_identity().is_none() {
        return Err(ProjectBuildError::project(Text::GameIdRequired.plain()));
    }
    let configuration = observed
        .configuration()
        .map_or(DEFAULT_CONFIGURATION, |one| one.name())
        .to_owned();
    let startup = load_startup(observed).map_err(ProjectBuildError::project)?;
    let opened;
    let (session, inferred) = match startup.saved.as_deref() {
        Some(saved) => (saved, None),
        None => {
            let file = startup.observed.only_scene().map_err(|error| {
                ProjectBuildError::project(format!("{}: {error}", root.display()))
            })?;
            let path = root.join(&file);
            opened = ComponentSession::open(&path).map_err(|error| {
                ProjectBuildError::project(format!("{}: {error}", path.display()))
            })?;
            (&opened, Some(file))
        }
    };
    let import = if run_scripts {
        [scripts.import, scripts.unknown].concat()
    } else {
        Vec::new()
    };
    let assets = open_assets(&root, import, run, &mut progress)?;
    let mut request = startup.capture_request(session, Some(&assets), CapturePurpose::Export)?;
    let left_out = startup.scenes_left_out(inferred.as_deref(), &request);
    let missing_prefabs = request.prefab_warnings();
    request.prepare_development(development, Some(&assets));
    #[cfg(target_os = "linux")]
    let format = if archive {
        OutputFormat::LinuxArchive
    } else {
        OutputFormat::Folder
    };
    #[cfg(not(target_os = "linux"))]
    let format = {
        debug_assert!(!archive, "archive builds are Linux only");
        OutputFormat::Folder
    };
    let log = scripts::ScriptLog::default();
    if run_scripts && !scripts.build.is_empty() {
        request.scripts = Some(scripts::BuildScripts::new(
            scripts.build,
            &configuration,
            format,
            &request,
            run.cancel.clone(),
            log.clone(),
        ));
    }
    let scenes = match &request.catalog {
        Some((catalog, _)) => catalog.scenes.len(),
        None => 1 + usize::from(request.transition.is_some()),
    };
    let published = request.publish_output(destination, player, &run.cancel, format, |stage| {
        for line in scripts::take_lines(&log) {
            progress(&line);
        }
        progress(stage.text().plain());
    });
    // Also what a script printed before it stopped the build.
    for line in scripts::take_lines(&log) {
        progress(&line);
    }
    let mut artifact = published.map_err(|error| match error {
        PublishError::Cancelled => ProjectBuildError::cancelled(),
        PublishError::Failed(failure) => failure.into(),
    })?;
    let check_warning = artifact.take_check_warning();
    let path = match artifact {
        BuildArtifact::Folder(folder) => folder.path,
        #[cfg(target_os = "linux")]
        BuildArtifact::Archive(archive) => archive.path,
    };
    Ok(ProjectBuild {
        path,
        archive: format.is_archive(),
        development,
        configuration: None,
        scenes,
        left_out,
        missing_prefabs,
        check_warning,
        script_warnings,
    })
}

/// The project's assets, new files imported with `import` scripts when there
/// are any to run.
fn open_assets(
    root: &Path,
    import: Vec<(String, String)>,
    run: &BuildRun,
    progress: &mut impl FnMut(&str),
) -> Result<AssetStore, ProjectBuildError> {
    let unreadable = |error| ProjectBuildError::project(format!("Assets: {error}"));
    if import.is_empty() {
        let (assets, issues) = AssetStore::open_project(root).map_err(unreadable)?;
        for issue in issues {
            progress(&format!("warning: {issue}"));
        }
        return Ok(assets);
    }
    let log = Arc::new(ImportLog::default());
    let rules = ImportScripts::new(import, run.cancel.clone(), log.clone());
    let mut first = rot_assets::FirstImports::new(Some(Arc::new(rules)));
    let mut assets = AssetStore::open(root).map_err(unreadable)?;
    let issues =
        assets.reconcile_project_files_with_rules(&BTreeSet::new(), None, &mut first, || {
            !run.cancel.load(Ordering::Relaxed)
        });
    for line in log.take() {
        progress(&line);
    }
    if run.cancel.load(Ordering::Relaxed) {
        return Err(ProjectBuildError::cancelled());
    }
    for issue in issues {
        progress(&format!("warning: {issue}"));
    }
    Ok(assets)
}

/// A build inside `Assets` would be imported back into the project as
/// assets. Refused before anything is written; `..` and links are resolved.
pub(super) fn refuse_destination_in_assets(
    root: &Path,
    destination: &Path,
) -> Result<(), BuildFailure> {
    let assets = root.join("Assets");
    let assets = assets.canonicalize().unwrap_or(assets);
    let resolved = destination
        .parent()
        .and_then(|parent| parent.canonicalize().ok())
        .zip(destination.file_name())
        .map_or_else(
            || destination.to_owned(),
            |(parent, name)| parent.join(name),
        );
    if resolved.starts_with(&assets) {
        return Err(BuildFailureKind::DestinationInAssets
            .detail(format!("Assets folder: {}", assets.display())));
    }
    Ok(())
}
