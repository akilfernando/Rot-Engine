//! Project startup selection is independent of active document authority.
use crate::platform::file_identity::{self, Identity};
use rot_app::creation::PlayerWindow;
use rot_scene::audio_mixer::AudioMixerSettings;
use rot_scene::component_scene::{ComponentScene, ComponentSession, ProjectStringsEdit};
use rot_scene::game_variables::GameVariable;
use rot_scene::input::{ActionMap, InputSettings};
use rot_scene::localization::{StringTable, MAX_FILE_BYTES, STRINGS_FILE};
use rot_scene::physics_settings::{PhysicsSettings, LAYER_COUNT};
use rot_scene::shader_values::ShaderValue;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

mod check_scenes;
pub(crate) mod configurations;
mod game_identity;
pub(crate) mod language_assets;
mod output_folder;
pub(super) use game_identity::{new_project_settings, GameIdentity};
#[cfg(windows)]
mod windows_scene;
pub(super) use check_scenes::SceneStamp;
use configurations::{Configuration, Configurations};

#[cfg(any(target_os = "linux", windows))]
pub(super) struct SavedSceneReadPin {
    #[cfg(windows)]
    _project: rot_support::platform::PinnedDirectory,
    #[cfg(windows)]
    _scene: File,
}

const SETTINGS: &str = ".rot-project.json";
const LIMIT: u64 = rot_app::creation::MAX_DESCRIPTOR_BYTES as u64;
const MAX_BUILD_SCENES: usize = 4096;
/// Entries read from a project folder to list its scenes.
const MAX_ENTRIES: usize = 32_768;
pub(crate) const CHANGED: &str = "Project Startup changed. Close and reopen this panel.";
pub(super) const STRINGS_CHANGED: &str = "strings.csv changed. Refresh Localization and try again.";
pub(super) const PLAYER_HISTORY_CHANGED: &str =
    "Player settings changed since this edit. Review the current Player settings before making another change.";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Startup {
    file: String,
    scene_id: String,
}

#[derive(Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "game_identity::present"
    )]
    game_identity: Option<GameIdentity>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_startup"
    )]
    startup_scene: Option<Startup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scenes_in_build: Option<Vec<Startup>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    startup_transition: Option<StartupTransition>,
    #[serde(default, skip_serializing_if = "PlayerWindow::is_default")]
    player: PlayerWindow,
    #[serde(default, skip_serializing_if = "InputSettings::is_default")]
    input: InputSettings,
    #[serde(default, skip_serializing_if = "AudioMixerSettings::is_default")]
    audio: AudioMixerSettings,
    #[serde(default, skip_serializing_if = "PhysicsSettings::is_default")]
    physics: PhysicsSettings,
    #[serde(default, skip_serializing_if = "no_physics_generations")]
    physics_generation_high_water: [u32; LAYER_COUNT],
    #[serde(default, skip_serializing_if = "BuildPreferences::is_default")]
    build: BuildPreferences,
    /// Build configurations besides Default, absent when there are none.
    #[serde(default, skip_serializing_if = "Configurations::is_default")]
    configurations: Configurations,
    /// Game Variables, absent when there are none.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "rot_scene::game_variables::deserialize_checked"
    )]
    variables: Vec<GameVariable>,
    /// Shader Values, absent when there are none.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "rot_scene::shader_values::deserialize_checked"
    )]
    shader_values: Vec<ShaderValue>,
    /// The project's Input Actions, used by every scene. Absent when there
    /// are none.
    #[serde(
        default,
        skip_serializing_if = "ActionMap::is_empty",
        deserialize_with = "rot_scene::input::deserialize_checked_actions"
    )]
    actions: ActionMap,
}

/// What the Build dialog remembers for the project: the output format and
/// the Development Build tick. The destination is not remembered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BuildPreferences {
    #[serde(default, skip_serializing_if = "BuildFormat::is_folder")]
    pub(crate) format: BuildFormat,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) development: bool,
}

impl BuildPreferences {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// The remembered output format. A Linux archive remembered on a platform
/// without archives opens as a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BuildFormat {
    #[default]
    Folder,
    LinuxArchive,
}

impl BuildFormat {
    fn is_folder(&self) -> bool {
        *self == Self::Folder
    }
}

fn no_physics_generations(generations: &[u32; LAYER_COUNT]) -> bool {
    *generations == [0; LAYER_COUNT]
}

impl Settings {
    fn from_saved(file: Option<&ObservedFile>) -> Result<Self, String> {
        match file {
            Some(file) => serde_json::from_slice(&file.bytes).map_err(error),
            None => Ok(Self::default()),
        }
    }

    fn into_play_scenes(self) -> Result<Vec<Startup>, String> {
        let scenes = match self.scenes_in_build {
            Some(scenes) => scenes,
            None => self
                .startup_scene
                .into_iter()
                .chain(self.startup_transition.map(|route| route.target_scene))
                .collect(),
        };
        checked_scenes(scenes)
    }

    fn physics_generation_high_water(&self) -> [u32; LAYER_COUNT] {
        std::array::from_fn(|index| {
            self.physics_generation_high_water[index].max(self.physics.layer_generations()[index])
        })
    }

    fn set_physics(&mut self, physics: PhysicsSettings) {
        // History can restore an earlier profile while the project keeps every
        // reservation published for scenes and prefab sources outside history.
        self.physics_generation_high_water = self.physics_generation_high_water();
        self.physics = physics;
        self.physics_generation_high_water = self.physics_generation_high_water();
    }
}

fn checked_scenes(scenes: Vec<Startup>) -> Result<Vec<Startup>, String> {
    if scenes.len() > MAX_BUILD_SCENES {
        return Err("Scenes in Build can contain at most 4096 scenes.".into());
    }
    let mut files = std::collections::HashSet::new();
    let mut ids = std::collections::HashSet::new();
    for scene in &scenes {
        validate_filename(&scene.file)?;
        rot_scene::validate_id(&scene.scene_id).map_err(error)?;
        if !files.insert(&scene.file) || !ids.insert(&scene.scene_id) {
            return Err("Scenes in Build must have unique files and scene IDs.".into());
        }
    }
    Ok(scenes)
}

fn present_startup<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Startup>, D::Error> {
    Startup::deserialize(deserializer).map(Some)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BuildScenesProfile {
    scenes_in_build: Option<Vec<Startup>>,
    startup_scene: Option<Startup>,
    startup_transition: Option<StartupTransition>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartupTransition {
    action_id: String,
    target_scene: Startup,
}

pub(crate) struct TransitionInput {
    pub(crate) action_id: String,
    pub(crate) session: ComponentSession,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    identity: Identity,
    bytes: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    changed: (i64, i64),
}

#[derive(PartialEq, Eq)]
struct ObservedFile {
    bytes: Vec<u8>,
    stamp: Stamp,
}

/// The bytes of a project's `strings.csv` and the table they parse to.
pub(crate) type StringsFile = (std::sync::Arc<[u8]>, std::sync::Arc<StringTable>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectDirectory {
    root: PathBuf,
    identity: Identity,
}

pub(super) struct SceneRow {
    pub filename: String,
    pub open: bool,
    pub startup: bool,
    pub start_destination: bool,
    // No outer value means the catalog is unavailable. An empty inner value
    // marks a scene outside the catalog. Positions start at one.
    #[cfg(any(unix, windows))]
    pub build_position: Option<Option<usize>>,
    stamp: Stamp,
}

impl SceneRow {
    pub(super) fn markers(&self) -> &'static str {
        match (self.open, self.startup, self.start_destination) {
            (true, true, _) => "Open · Startup",
            (true, _, true) => "Open · Start destination",
            (true, _, _) => "Open",
            (_, true, _) => "Startup",
            (_, _, true) => "Start destination",
            _ => "",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ScenePin {
    project: ProjectDirectory,
    filename: String,
    stamp: Stamp,
    search: Option<SearchMatch>,
}

/// The selected hit belongs only to the inspected file. Dropping the picker
/// also drops the selection, even if another open uses the same path.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SearchMatch {
    #[cfg(windows)]
    changed: i64,
    #[cfg(any(target_os = "linux", windows))]
    origin: Option<std::sync::Arc<super::component_workspace::component_project_uses::Scope>>,
    digest: [u8; 32],
    object: Option<String>,
}

impl ScenePin {
    pub fn filename(&self) -> &str {
        &self.filename
    }

    pub fn verify(&self) -> Result<PathBuf, String> {
        let observed = Observation::rooted(&self.project.root, Some(&self.project.identity))?;
        self.verify_in(&observed)
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn with_search_selection(
        mut self,
        object: Option<String>,
        origin: std::sync::Arc<super::component_workspace::component_project_uses::Scope>,
    ) -> Self {
        if let Some(hit) = &mut self.search {
            hit.origin = Some(origin);
            hit.object = object;
        }
        self
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn search_selection(&self) -> Option<&str> {
        self.search.as_ref()?.object.as_deref()
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn origin(
        &self,
    ) -> Option<&std::sync::Arc<super::component_workspace::component_project_uses::Scope>> {
        self.search.as_ref()?.origin.as_ref()
    }

    pub(super) fn saved_source(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(origin) = self.search.as_mut().and_then(|hit| hit.origin.as_mut()) {
            std::sync::Arc::make_mut(origin).saved();
        }
    }

    pub(super) fn check_source(
        &self,
        editor: Option<&super::component_workspace::ComponentWorkspace>,
    ) -> Result<(), String> {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(origin) = self.origin() {
            if !editor.is_some_and(|editor| origin.current(editor)) {
                return Err(crate::strings::Text::ProjectUsesChanged.plain().into());
            }
        }
        Ok(())
    }

    fn matches_file(&self, file: &File) -> bool {
        if stamp(file).as_ref() != Ok(&self.stamp) {
            return false;
        }
        #[cfg(windows)]
        if let Some(hit) = &self.search {
            return rot_support::platform::file_change_time(file)
                .is_ok_and(|changed| changed == hit.changed);
        }
        true
    }

    fn verify_in(&self, observed: &Observation) -> Result<PathBuf, String> {
        if observed.root != self.project.root
            || observed.identity != self.project.identity
            || !observed
                .open_regular(&self.filename)
                .is_ok_and(|file| self.matches_file(&file))
        {
            return Err(self.changed());
        }
        observed.verify_root()?;
        Ok(observed.root.join(&self.filename))
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn matches_project(&self, project: &ProjectDirectory) -> bool {
        self.project.root == project.root && self.project.identity == project.identity
    }

    #[cfg(windows)]
    fn pin_project_directory(&self) -> Result<rot_support::platform::PinnedDirectory, String> {
        rot_support::platform::PinnedDirectory::open(&self.project.root).map_err(error)
    }

    #[cfg(windows)]
    pub(super) fn pin_for_adoption(
        &self,
    ) -> Result<(rot_support::platform::PinnedDirectory, File), String> {
        let project = self.pin_project_directory()?;
        let path = self.verify()?;
        let file = file_identity::pin_regular(&path).map_err(error)?;
        if !self.matches_file(&file) {
            return Err(self.changed());
        }
        Ok((project, file))
    }

    fn changed(&self) -> String {
        format!(
            "{} changed. Refresh Project Scenes and choose it again.",
            self.filename
        )
    }

    fn open_pinned(&self) -> Result<(Observation, PathBuf, File), String> {
        let observed = Observation::rooted(&self.project.root, Some(&self.project.identity))?;
        let path = self.verify_in(&observed)?;
        let file = observed.open_regular(&self.filename).map_err(error)?;
        if !self.matches_file(&file) {
            return Err(self.changed());
        }
        Ok((observed, path, file))
    }

    /// Read the exact pinned, current-format file without migrating it.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn load_current(&self) -> Result<super::OpenedScene, String> {
        // Windows resolves sibling paths afresh. Hold the ancestors only
        // while verifying and reading the requested file.
        #[cfg(windows)]
        let _root_pin = self.pin_project_directory()?;
        let (observed, path, file) = self.open_pinned()?;
        let session =
            ComponentSession::from_open_file(&path, file).map_err(|failure| match failure {
                rot_scene::SceneError::UnsupportedVersion(_) => format!(
                    "Couldn't open {}. Open requests require the current scene format.",
                    self.filename
                ),
                _ => format!("Couldn't open {}. {failure}", self.filename),
            })?;
        if let Some(hit) = &self.search {
            if session.saved_pin().map(|pin| pin.digest()) != Some(hit.digest) {
                return Err(self.changed());
            }
        }
        self.verify_in(&observed)?;
        Ok(super::OpenedScene::Components(path, Box::new(session)))
    }

    pub fn load(&mut self, destination: bool) -> Result<super::OpenedScene, String> {
        let (observed, path, file) = self.open_pinned()?;
        let session = match ComponentSession::from_open_file(&path, file) {
            Ok(session) => session,
            Err(rot_scene::SceneError::UnsupportedVersion(version))
                if !destination
                    && version < u64::from(rot_scene::component_scene::FORMAT_VERSION) =>
            {
                let session = ComponentSession::upgrade_legacy(&path).map_err(error)?;
                self.stamp = observed.child_stamp(&self.filename)?;
                session
            }
            Err(failure) => return Err(format!("Couldn't open {}. {failure}", self.filename)),
        };
        self.verify_in(&observed)?;
        Ok(super::OpenedScene::Components(path, Box::new(session)))
    }
}

impl ProjectDirectory {
    pub(super) fn capture(root: &Path) -> Result<Self, String> {
        let (root, identity) = directory(root)?;
        Ok(Self { root, identity })
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        if directory(&self.root)?.1 != self.identity {
            return Err("The project folder moved or was replaced. Reopen the project.".into());
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn conversation_identity(&self) -> Result<[u64; 2], String> {
        self.verify()?;
        Ok(self.identity.device_and_inode())
    }

    #[cfg(windows)]
    pub(super) fn conversation_identity(&self) -> Result<[u64; 3], String> {
        self.verify()?;
        Ok(self.identity.volume_and_file_id())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn verify_saved_scene_for_read(
        &self,
        saved: &rot_scene::component_scene::SavedComponentPin,
        changed: &str,
    ) -> Result<SavedSceneReadPin, String> {
        let name = saved.path().file_name().ok_or(changed)?;
        let observed = Observation::rooted(&self.root, Some(&self.identity))?;
        if !same_project_parent(saved.path(), &observed.root, &observed.identity) {
            return Err(changed.into());
        }
        let file = observed.open_regular(name).map_err(|_| changed)?;
        let before = stamp(&file).map_err(|_| changed)?;
        if !saved.matches_open_file(file).map_err(error)?
            || observed
                .open_regular(name)
                .ok()
                .and_then(|file| stamp(&file).ok())
                != Some(before)
        {
            return Err(changed.into());
        }
        observed.verify_root()?;
        Ok(SavedSceneReadPin {})
    }

    #[cfg(windows)]
    pub(super) fn verify_saved_scene_for_read(
        &self,
        saved: &rot_scene::component_scene::SavedComponentPin,
        changed: &str,
    ) -> Result<SavedSceneReadPin, String> {
        let project = rot_support::platform::PinnedDirectory::open(&self.root).map_err(error)?;
        self.verify()?;
        if !same_project_parent(saved.path(), &self.root, &self.identity) {
            return Err(changed.into());
        }
        let name = saved.path().file_name().ok_or(changed)?;
        let file = file_identity::pin_regular(&self.root.join(name)).map_err(|_| changed)?;
        if !saved
            .matches_open_file(file.try_clone().map_err(error)?)
            .map_err(error)?
        {
            return Err(changed.into());
        }
        Ok(SavedSceneReadPin {
            _project: project,
            _scene: file,
        })
    }

    /// Preserve the existing check for project-local Play saves. Assigning
    /// or forking the export identity must not flag these files as edited.
    pub(crate) fn play_save_rule_name(&self) -> String {
        let folder = self
            .root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        rot_support::save_data::game_directory_name(&folder)
    }

    pub(crate) fn play_save_store(&self) -> Result<rot_support::save_data::SaveStore, String> {
        self.verify()?;
        rot_support::save_data::SaveStore::for_editor(&self.root).map_err(error)
    }

    pub(super) fn direct_sibling(&self, path: &Path) -> bool {
        path.file_name().is_some()
            && same_project_parent(path, &self.root, &self.identity)
            && self.verify().is_ok()
    }

    pub(super) fn prepare_scene(
        &self,
        filename: &str,
        scene: &ComponentScene,
    ) -> Result<PreparedSibling, String> {
        use std::io::{BufWriter, Seek, Write};
        validate_filename(filename)?;
        #[cfg(not(windows))]
        self.verify()?;
        let path = self.root.join(filename);
        #[cfg(unix)]
        let staged = {
            use rustix::fs::{openat, Mode, OFlags};
            let directory = open_project_directory(&self.root)?;
            if Identity::from_file(&directory).map_err(error)? != self.identity {
                return Err("The project folder moved or was replaced. Reopen the project.".into());
            }
            check_free(rustix::fs::statat(
                &directory,
                filename,
                rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
            ))?;
            let name = format!(".{}.tmp", scene.id);
            let file = openat(
                &directory,
                &name,
                OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::RUSR | Mode::WUSR,
            )
            .map(File::from)
            .map_err(error)?;
            StagedScene {
                directory,
                name,
                file,
            }
        };
        #[cfg(windows)]
        let staged = windows_scene::StagedScene::create(self, filename)?;
        #[cfg(not(any(unix, windows)))]
        let staged = {
            check_free(path.symlink_metadata())?;
            tempfile::NamedTempFile::new_in(&self.root).map_err(error)?
        };
        #[cfg(unix)]
        let mut file = &staged.file;
        #[cfg(not(unix))]
        let mut file = staged.as_file();
        let parsed: Result<_, String> = (|| {
            {
                let mut writer = BufWriter::new(file);
                scene.write_json(&mut writer).map_err(error)?;
                writer.flush().map_err(error)?;
            }
            file.sync_all().map_err(error)?;
            file.rewind().map_err(error)?;
            let session = ComponentSession::from_open_file(&path, file.try_clone().map_err(error)?)
                .map_err(error)?;
            let stamp = stamp(file)?;
            self.verify()?;
            Ok((session, stamp))
        })();
        #[cfg(windows)]
        let (session, stamp) = match parsed {
            Ok(parsed) => parsed,
            Err(failure) => return Err(staged.fail(failure)),
        };
        #[cfg(not(windows))]
        let (session, stamp) = parsed?;
        Ok(PreparedSibling {
            project: self.clone(),
            path,
            session,
            stamp,
            staged,
        })
    }

    pub(super) fn scene_rows(
        &self,
        active: &str,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<Vec<SceneRow>, String> {
        #[cfg(any(unix, windows))]
        use std::collections::HashMap;
        const MAX_SCENES: usize = 4_096;
        use std::sync::atomic::Ordering::Relaxed;
        // Windows enumerates and opens children by pathname. Keep every
        // directory in that path pinned while checking the project identity,
        // reading settings, and collecting scene rows.
        #[cfg(windows)]
        let _root_pin = rot_support::platform::PinnedDirectory::open(&self.root).map_err(error)?;
        let observed = Observation::rooted(&self.root, Some(&self.identity))?;
        let settings = observed
            .read_settings()
            .and_then(|file| Settings::from_saved(file.as_ref()))
            .ok();
        let startup = settings
            .as_ref()
            .and_then(|settings| settings.startup_scene.as_ref())
            .map(|startup| startup.file.clone());
        let destination = settings
            .as_ref()
            .and_then(|settings| settings.startup_transition.as_ref())
            .map(|route| route.target_scene.file.clone());
        #[cfg(any(unix, windows))]
        let build_positions = settings
            .and_then(|settings| settings.into_play_scenes().ok())
            .map(|scenes| {
                scenes
                    .into_iter()
                    .enumerate()
                    .map(|(index, scene)| (scene.file, index + 1))
                    .collect::<HashMap<_, _>>()
            });
        let mut rows = Vec::new();
        for (index, entry) in std::fs::read_dir(&self.root).map_err(error)?.enumerate() {
            if cancelled.load(Relaxed) {
                return Ok(Vec::new());
            }
            if index == MAX_ENTRIES || rows.len() == MAX_SCENES {
                return Err(
                    "This project folder has too many entries to list. Use Browse to open a scene."
                        .into(),
                );
            }
            let entry = entry.map_err(error)?;
            let Ok(filename) = entry.file_name().into_string() else {
                continue;
            };
            if validate_filename(&filename).is_err() {
                continue;
            }
            let startup = startup.as_deref() == Some(filename.as_str());
            let destination = destination.as_deref() == Some(filename.as_str());
            let active = active == filename;
            if !startup && !active && !destination && !regular_scene_name(&filename) {
                continue;
            }
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let Ok(stamp) = observed.child_stamp(&filename) else {
                continue;
            };
            rows.push(SceneRow {
                #[cfg(any(unix, windows))]
                build_position: build_positions
                    .as_ref()
                    .map(|positions| positions.get(&filename).copied()),
                filename,
                open: active,
                startup,
                start_destination: destination,
                stamp,
            });
        }
        observed.verify_root()?;
        rows.sort_by_cached_key(|row| (row.filename.to_lowercase(), row.filename.clone()));
        Ok(rows)
    }

    /// Some startup and travel destinations deliberately use a custom filename.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn search_scene_names(bytes: &[u8]) -> Result<Vec<String>, String> {
        Self::declared_scenes(bytes, false)
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn move_scene_names(bytes: &[u8]) -> Result<Vec<String>, String> {
        Self::declared_scenes(bytes, true)
    }

    /// Serialize final path checks and a move with changes to the game's
    /// settings, including the player icon. Acquire before the catalog lock.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn with_move_lock<T>(
        &self,
        run: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        Observation::rooted(&self.root, Some(&self.identity))?.with_project_lock(run)
    }

    #[cfg(any(target_os = "linux", windows))]
    fn declared_scenes(bytes: &[u8], include_build: bool) -> Result<Vec<String>, String> {
        let settings: Settings = serde_json::from_slice(bytes).map_err(error)?;
        let build = settings
            .scenes_in_build
            .filter(|_| include_build)
            .unwrap_or_default();
        if build.len() > MAX_BUILD_SCENES {
            return Err("The project has too many scenes in the build.".into());
        }
        let mut names = Vec::new();
        for scene in settings
            .startup_scene
            .into_iter()
            .chain(settings.startup_transition.map(|route| route.target_scene))
            .chain(build)
        {
            validate_filename(&scene.file)?;
            names.push(scene.file);
        }
        if include_build {
            for file in settings.configurations.scene_files() {
                validate_filename(file)?;
                if !names.iter().any(|name| name == file) {
                    names.push(file.to_owned());
                }
            }
        }
        Ok(names)
    }

    /// Derive the pin from the handle whose bytes matched, never the next
    /// occupant of that filename. The picker verifies it again before adoption.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn pin_search_match(
        &self,
        filename: &str,
        file: &File,
        bytes: &[u8],
    ) -> Result<ScenePin, String> {
        validate_filename(filename)?;
        let pin = ScenePin {
            project: self.clone(),
            filename: filename.to_owned(),
            stamp: stamp(file)?,
            search: Some(SearchMatch {
                #[cfg(windows)]
                changed: rot_support::platform::file_change_time(file).map_err(error)?,
                origin: None,
                digest: <sha2::Sha256 as sha2::Digest>::digest(bytes).into(),
                object: None,
            }),
        };
        pin.verify()?;
        Ok(pin)
    }

    pub(super) fn pin_scene(&self, row: &SceneRow) -> ScenePin {
        ScenePin {
            project: self.clone(),
            filename: row.filename.clone(),
            stamp: row.stamp.clone(),
            search: None,
        }
    }

    /// Ordered project scenes as (direct filename, saved scene ID).
    #[cfg(test)]
    pub(crate) fn play_scene_list(&self) -> Result<Vec<(String, String)>, String> {
        self.observe()?.play_scene_list()
    }

    /// Load one listed saved scene on the caller's worker thread.
    pub(crate) fn load_play_scene(&self, filename: &str) -> Result<ComponentScene, String> {
        let observed = self.observe_chosen()?;
        let scenes = observed.play_scene_list()?;
        let (_, scene_id) = scenes
            .iter()
            .find(|(file, _)| file == filename)
            .ok_or_else(|| format!("{filename} is not in Scenes in Build."))?;
        let saved = Startup {
            file: filename.into(),
            scene_id: scene_id.clone(),
        };
        let expected = observed.child_stamp(filename)?;
        let session = observed.load_saved(&saved, &expected)?;
        observed.verify_settings()?;
        Ok(session.scene().clone())
    }

    #[cfg(test)]
    pub(super) fn edit_build_scenes(&self, scenes: Vec<(String, String)>) -> Result<(), String> {
        let observed = self.observe()?;
        let before = observed.build_scenes_profile()?;
        let after = observed.build_scenes_profile_with(scenes)?;
        observed.replace_build_scenes_profile(&before, &after)
    }

    pub(super) fn scene_for_build(&self, filename: &str) -> Result<(String, String), String> {
        validate_filename(filename)?;
        let observed = self.observe()?;
        let file = observed.open_regular(filename).map_err(error)?;
        let expected = stamp(&file)?;
        let session =
            ComponentSession::from_open_file(&observed.root.join(filename), file).map_err(error)?;
        if observed.child_stamp(filename)? != expected {
            return Err(CHANGED.into());
        }
        observed.verify_settings()?;
        Ok((filename.to_owned(), session.scene().id.clone()))
    }

    /// A saved project scene to bake into another as a part, with the hash
    /// of its content. The file is read once, without following links.
    pub(super) fn load_part_scene(
        &self,
        filename: &str,
    ) -> Result<(ComponentScene, String), String> {
        rot_scene::validate_scene_file(filename).map_err(|error| error.to_string())?;
        let observed = self.observe()?;
        let file = observed
            .open_regular(filename)
            .map_err(|failure| format!("Couldn't read scene {filename}. {failure}"))?;
        let expected = stamp(&file)?;
        let session = ComponentSession::from_open_file(&observed.root.join(filename), file)
            .map_err(|failure| format!("Couldn't open scene {filename}. {failure}"))?;
        if observed.child_stamp(filename)? != expected {
            return Err(CHANGED.into());
        }
        observed.verify_settings()?;
        let scene = session.scene().clone();
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).map_err(error)?;
        let hash = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&bytes));
        Ok((scene, hash))
    }

    pub(super) fn read_physics_settings(&self) -> Result<PhysicsSettings, String> {
        let mut observed = Observation::rooted(&self.root, Some(&self.identity))?;
        observed.settings = observed.read_settings()?;
        observed.verify_root()?;
        observed.physics_settings()
    }

    pub(crate) fn observe(&self) -> Result<Observation, String> {
        Observation::read_expected(&self.root, Some(&self.identity))
    }

    pub(super) fn validated(&self) -> Result<Observation, String> {
        self.observe().map(Observation::validate)
    }
}

pub(super) struct PreparedSibling {
    project: ProjectDirectory,
    path: PathBuf,
    session: ComponentSession,
    stamp: Stamp,
    #[cfg(unix)]
    staged: StagedScene,
    #[cfg(windows)]
    staged: windows_scene::StagedScene,
    #[cfg(not(any(unix, windows)))]
    staged: tempfile::NamedTempFile,
}

pub(super) struct PublishedSibling {
    pub(super) path: PathBuf,
    pub(super) session: Box<ComponentSession>,
    #[cfg(windows)]
    pub(super) guard: windows_scene::PublishedSceneGuard,
}

#[cfg(unix)]
struct StagedScene {
    directory: File,
    name: String,
    file: File,
}

#[cfg(unix)]
impl Drop for StagedScene {
    fn drop(&mut self) {
        let _ = rustix::fs::unlinkat(&self.directory, &self.name, rustix::fs::AtFlags::empty());
    }
}

pub(super) const SCENE_FILENAME_TAKEN: &str =
    "That scene filename already exists. Choose another name.";

#[cfg(not(windows))]
fn scene_create_error(failure: impl Into<io::Error>) -> String {
    let failure = failure.into();
    if failure.kind() == io::ErrorKind::AlreadyExists {
        SCENE_FILENAME_TAKEN.into()
    } else {
        failure.to_string()
    }
}

#[cfg(not(windows))]
fn check_free<T, E: Into<io::Error>>(entry: Result<T, E>) -> Result<(), String> {
    match entry {
        Ok(_) => Err(scene_create_error(io::Error::from(
            io::ErrorKind::AlreadyExists,
        ))),
        Err(failure) => {
            let failure = failure.into();
            if failure.kind() == io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(failure.to_string())
            }
        }
    }
}

impl PreparedSibling {
    pub(super) fn verify_project(&self) -> Result<(), String> {
        self.project.verify()
    }

    pub(super) fn discard_with_error(self, failure: String) -> String {
        #[cfg(windows)]
        return self.staged.fail(failure);
        #[cfg(not(windows))]
        failure
    }

    #[cfg(windows)]
    pub(super) fn publish(self) -> Result<PublishedSibling, String> {
        let guard = self
            .staged
            .publish(&self.project, &self.path, &self.stamp)?;
        Ok(PublishedSibling {
            path: self.path,
            session: Box::new(self.session),
            guard,
        })
    }

    #[cfg(not(windows))]
    pub(super) fn publish(self) -> Result<PublishedSibling, String> {
        self.project.verify()?;
        #[cfg(unix)]
        {
            use rustix::fs::{linkat, openat, AtFlags, Mode, OFlags};
            if stamp(&self.staged.file)? != self.stamp {
                return Err("The prepared scene changed before it could be created.".into());
            }
            let name = self.path.file_name().expect("a validated direct filename");
            #[cfg(target_os = "linux")]
            {
                use std::os::fd::AsRawFd;
                // Link the exact validated open file, even if its temporary
                // name was moved while the old scene was being saved.
                linkat(
                    rustix::fs::CWD,
                    format!("/proc/self/fd/{}", self.staged.file.as_raw_fd()),
                    &self.staged.directory,
                    name,
                    AtFlags::SYMLINK_FOLLOW,
                )
                .map_err(scene_create_error)?;
            }
            #[cfg(not(target_os = "linux"))]
            linkat(
                &self.staged.directory,
                &self.staged.name,
                &self.staged.directory,
                name,
                AtFlags::empty(),
            )
            .map_err(scene_create_error)?;
            let published = openat(
                &self.staged.directory,
                name,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map(File::from)
            .map_err(error)?;
            if stamp(&published)? != stamp(&self.staged.file)? {
                return Err("The new scene was replaced before it could be opened.".into());
            }
            self.staged.directory.sync_all().map_err(|failure| {
                format!(
                    "The scene was created, but the project folder could not be synced: {failure}"
                )
            })?;
        }
        #[cfg(not(unix))]
        {
            if stamp(self.staged.as_file())? != self.stamp {
                return Err("The prepared scene changed before it could be created.".into());
            }
            let published = self
                .staged
                .persist_noclobber(&self.path)
                .map_err(|failure| scene_create_error(failure.error))?;
            if stamp(&open_direct_regular(&self.path).map_err(error)?)? != stamp(&published)? {
                return Err("The new scene was replaced before it could be opened.".into());
            }
        }
        self.project
            .verify()
            .map_err(|error| format!("The scene was written to the original folder. {error}"))?;
        Ok(PublishedSibling {
            path: self.path,
            session: Box::new(self.session),
        })
    }
}

pub(crate) struct Observation {
    root: PathBuf,
    identity: Identity,
    #[cfg(unix)]
    directory: File,
    settings: Option<ObservedFile>,
    settings_decoded: bool,
    game_identity: Option<GameIdentity>,
    player: Result<PlayerWindow, String>,
    target: Result<Option<(Startup, Stamp)>, String>,
    startup_locator: Option<Startup>,
    validation_error: Option<String>,
    transition: Option<(StartupTransition, Result<Stamp, String>)>,
    transition_error: Option<String>,
    buttons: Vec<(String, String)>,
    /// The build configuration looked through; `None` is Default.
    configuration: Option<Configuration>,
}

fn error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

pub(super) fn regular_scene_name(file: &str) -> bool {
    let folded = file.to_ascii_lowercase();
    folded == "scene.json" || folded.ends_with(".scene.json")
}

fn validate_filename(file: &str) -> Result<(), String> {
    let mut parts = Path::new(file).components();
    if !(1..=255).contains(&file.len())
        || file.starts_with('.')
        || file
            .chars()
            .any(|ch| ch.is_control() || "/\\:".contains(ch))
        || !matches!(
            (parts.next(), parts.next()),
            (Some(Component::Normal(_)), None)
        )
    {
        return Err("Startup Scene must name one saved scene in the project folder.".into());
    }
    Ok(())
}

fn same_project_parent(path: &Path, root: &Path, identity: &Identity) -> bool {
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if parent == root {
        return true;
    }
    directory(parent).is_ok_and(|(canonical, current)| canonical == root && current == *identity)
}

fn directory(path: &Path) -> Result<(PathBuf, Identity), String> {
    let root = std::path::absolute(path).map_err(error)?;
    #[cfg(windows)]
    {
        let opened = file_identity::open_directory(&root).map_err(error)?;
        let identity = Identity::from_file(&opened).map_err(error)?;
        let canonical = root.canonicalize().map_err(error)?;
        if canonical != root {
            let canonical_handle = file_identity::open_directory(&canonical).map_err(error)?;
            if Identity::from_file(&canonical_handle).map_err(error)? != identity {
                return Err(CHANGED.into());
            }
        }
        Ok((canonical, identity))
    }
    #[cfg(not(windows))]
    {
        let meta = root.symlink_metadata().map_err(error)?;
        if !meta.is_dir() {
            return Err("Project Startup needs a direct, non-symlink project folder.".into());
        }
        let canonical = root.canonicalize().map_err(error)?;
        #[cfg(unix)]
        let identity = {
            if canonical != root {
                return Err("Project Startup needs a direct, non-symlink project folder.".into());
            }
            Identity::from_metadata(&meta)
        };
        #[cfg(not(unix))]
        let identity =
            Identity::from_file(&File::open(&canonical).map_err(error)?).map_err(error)?;
        Ok((canonical, identity))
    }
}

fn stamp(file: &File) -> Result<Stamp, String> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata().map_err(error)?;
    if !meta.is_file() || !file_identity::is_direct(&meta) {
        return Err("Startup needs a regular file without symlinks.".into());
    }
    Ok(Stamp {
        #[cfg(unix)]
        identity: Identity::from_metadata(&meta),
        #[cfg(not(unix))]
        identity: Identity::from_file(file).map_err(error)?,
        bytes: meta.len(),
        modified: meta.modified().ok(),
        #[cfg(unix)]
        changed: (meta.ctime(), meta.ctime_nsec()),
    })
}

#[cfg(not(unix))]
fn open_direct_regular(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    return file_identity::open_regular(path);

    #[cfg(not(windows))]
    {
        if !path.symlink_metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected a regular file.",
            ));
        }
        File::open(path)
    }
}

#[cfg(unix)]
fn open_project_directory(path: &Path) -> Result<File, String> {
    use rustix::fs::{open, Mode, OFlags};
    open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(error)
}

#[cfg(unix)]
struct PublicationLock(File);

#[cfg(unix)]
impl Drop for PublicationLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Observation {
    pub(super) fn project_root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn play_scene_list(&self) -> Result<Vec<(String, String)>, String> {
        let scenes = match self.configuration() {
            Some(one) => one.scenes()?,
            None => self.settings_value()?.into_play_scenes()?,
        };
        self.verify_settings()?;
        Ok(scenes
            .into_iter()
            .map(|scene| (scene.file, scene.scene_id))
            .collect())
    }

    /// Read one already selected project scene without creating a scene lock.
    pub(super) fn read_scene_pin(
        &self,
        filename: &str,
        scene_id: &str,
    ) -> Result<rot_scene::component_scene::SavedComponentPin, String> {
        validate_filename(filename)?;
        let saved = Startup {
            file: filename.into(),
            scene_id: scene_id.into(),
        };
        let expected = self.child_stamp(filename)?;
        let session = self.load_saved(&saved, &expected)?;
        self.verify_settings()?;
        session
            .saved_pin()
            .ok_or_else(|| format!("Couldn't read saved scene {filename}."))
    }

    pub(super) fn read_scene_bytes(&self, filename: &str) -> Result<Option<Vec<u8>>, String> {
        validate_filename(filename)?;
        let scene = self.read_sibling(
            filename,
            rot_scene::MAX_FILE_BYTES,
            CHANGED,
            "Saved scene exceeds the size limit.",
        )?;
        self.verify_settings()?;
        Ok(scene.map(|file| file.bytes))
    }

    pub(super) fn read(root: &Path) -> Result<Self, String> {
        Self::read_expected(root, None)
    }

    fn read_expected(root: &Path, expected: Option<&Identity>) -> Result<Self, String> {
        let mut observed = Self::rooted(root, expected)?;
        observed.settings = observed.read_settings()?;
        if let Some(file) = &observed.settings {
            match serde_json::from_slice::<Settings>(&file.bytes) {
                Ok(settings) => {
                    observed.game_identity = settings.game_identity;
                    observed.player = settings.player.validate_project().map(|()| settings.player);
                    let effective_startup = settings
                        .scenes_in_build
                        .as_ref()
                        .and_then(|scenes| scenes.first())
                        .cloned()
                        .or_else(|| {
                            if settings.scenes_in_build.is_none() {
                                settings.startup_scene.clone()
                            } else {
                                None
                            }
                        });
                    observed.startup_locator = effective_startup.clone();
                    observed.target = effective_startup
                        .map(|startup| {
                            validate_filename(&startup.file)?;
                            rot_scene::validate_id(&startup.scene_id).map_err(error)?;
                            let stamp = observed.child_stamp(&startup.file)?;
                            Ok((startup, stamp))
                        })
                        .transpose();
                    if observed.startup_locator.is_none() && settings.startup_transition.is_some() {
                        observed.target =
                            Err("A Start Transition requires a saved Startup Scene.".into());
                    }
                    observed.transition = settings.startup_transition.map(|transition| {
                        let target = &transition.target_scene;
                        let stamp = validate_filename(&target.file)
                            .and_then(|()| rot_scene::validate_id(&target.scene_id).map_err(error))
                            .and_then(|()| observed.child_stamp(&target.file));
                        (transition, stamp)
                    });
                }
                Err(failure) => {
                    observed.settings_decoded = false;
                    let reason = error(failure);
                    observed.player = Err(reason.clone());
                    observed.target = Err(reason);
                }
            }
        }
        observed.verify_root()?;
        Ok(observed)
    }

    fn rooted(root: &Path, expected: Option<&Identity>) -> Result<Self, String> {
        let (root, identity) = directory(root)?;
        if expected.is_some_and(|expected| expected != &identity) {
            return Err(CHANGED.into());
        }
        #[cfg(unix)]
        let parent = open_project_directory(&root)?;
        #[cfg(unix)]
        if Identity::from_file(&parent).map_err(error)? != identity {
            return Err(CHANGED.into());
        }
        Ok(Self {
            root,
            identity,
            #[cfg(unix)]
            directory: parent,
            settings: None,
            settings_decoded: true,
            game_identity: None,
            player: Ok(PlayerWindow::default()),
            target: Ok(None),
            startup_locator: None,
            validation_error: None,
            transition: None,
            transition_error: None,
            buttons: Vec::new(),
            configuration: None,
        })
    }

    fn open_regular(&self, name: impl AsRef<Path>) -> io::Result<File> {
        #[cfg(unix)]
        {
            use rustix::fs::{openat, Mode, OFlags};
            openat(
                &self.directory,
                name.as_ref(),
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map(File::from)
            .map_err(Into::into)
        }
        #[cfg(not(unix))]
        open_direct_regular(&self.root.join(name))
    }

    fn child_stamp(&self, name: &str) -> Result<Stamp, String> {
        stamp(&self.open_regular(name).map_err(error)?)
    }

    fn read_settings(&self) -> Result<Option<ObservedFile>, String> {
        self.read_sibling(
            SETTINGS,
            LIMIT,
            CHANGED,
            "Project settings exceed the 8 MiB size limit.",
        )
    }

    fn read_sibling(
        &self,
        name: &str,
        limit: u64,
        changed: &str,
        size_error: &str,
    ) -> Result<Option<ObservedFile>, String> {
        let file = match self.open_regular(name) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(failure) => return Err(error(failure)),
        };
        let stamp = stamp(&file)?;
        if stamp.bytes > limit {
            return Err(size_error.into());
        }
        let mut bytes = Vec::new();
        file.take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(error)?;
        if bytes.len() as u64 != stamp.bytes || self.child_stamp(name).as_ref() != Ok(&stamp) {
            return Err(changed.into());
        }
        Ok(Some(ObservedFile { bytes, stamp }))
    }

    fn validate(mut self) -> Self {
        self.validate_observed();
        self
    }

    fn validate_observed(&mut self) {
        self.validation_error = self.verify_settings().err();
        if self.validation_error.is_some() {
            return;
        }
        match self.target.as_ref() {
            Ok(Some((startup, stamp))) => match self.load_saved(startup, stamp) {
                Ok(_) => {
                    self.buttons = self
                        .settings_value()
                        .map(|settings| settings.actions)
                        .unwrap_or_default()
                        .iter()
                        .filter(|(_, action)| {
                            matches!(action.kind, rot_scene::input::ActionKind::Button { .. })
                        })
                        .map(|(id, action)| {
                            (id.clone(), action.label.as_deref().unwrap_or(id).to_owned())
                        })
                        .collect();
                    self.transition_error = self.load_transition().err();
                }
                Err(failure) => self.validation_error = Some(failure),
            },
            Err(failure) => self.validation_error = Some(failure.clone()),
            Ok(None) => {}
        }
    }

    fn verify_root(&self) -> Result<(), String> {
        if directory(&self.root)?.1 != self.identity {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    fn verify_settings(&self) -> Result<(), String> {
        self.verify_root()?;
        if self.read_settings()? != self.settings {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    fn with_lock<T>(&self, run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        self.with_project_lock(|| {
            self.verify_settings()?;
            run()
        })
    }

    fn with_project_lock<T>(&self, run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        self.verify_root()?;
        #[cfg(unix)]
        {
            use rustix::fs::{openat, Mode, OFlags};
            let file = openat(
                &self.directory,
                "..rot-project.json.rot-lock",
                OFlags::RDWR
                    | OFlags::CREATE
                    | OFlags::NOFOLLOW
                    | OFlags::NONBLOCK
                    | OFlags::CLOEXEC,
                Mode::RUSR | Mode::WUSR,
            )
            .map(File::from)
            .map_err(error)?;
            stamp(&file)?;
            file.try_lock().map_err(error)?;
            let _lock = PublicationLock(file);
            self.verify_root()?;
            run()
        }
        #[cfg(not(unix))]
        rot_scene::with_publication_lock(&self.root.join(SETTINGS), |_| {
            self.verify_root()?;
            run()
        })
        .map_err(error)?
    }

    pub(super) fn choice(&self) -> Result<Option<(&str, &str)>, &str> {
        if let Some(reason) = &self.validation_error {
            return Err(reason);
        }
        self.target
            .as_ref()
            .map(|target| {
                target
                    .as_ref()
                    .map(|(startup, _)| (startup.file.as_str(), startup.scene_id.as_str()))
            })
            .map_err(String::as_str)
    }

    pub(super) fn exists(&self) -> bool {
        self.startup_locator.is_some() || self.target.is_err()
    }

    fn verify_target(&self, startup: &Startup, stamp: &Stamp) -> Result<PathBuf, String> {
        let path = self.root.join(&startup.file);
        self.verify_root()?;
        let current = self
            .child_stamp(&startup.file)
            .map_err(|error| format!("Saved scene {} is unavailable. {error}", startup.file))?;
        if &current != stamp {
            return Err(CHANGED.into());
        }
        Ok(path)
    }

    fn load_saved(&self, saved: &Startup, expected: &Stamp) -> Result<ComponentSession, String> {
        let path = self.verify_target(saved, expected)?;
        let file = self.open_regular(&saved.file).map_err(error)?;
        if stamp(&file)? != *expected {
            return Err(CHANGED.into());
        }
        let session = ComponentSession::from_open_file(&path, file)
            .map_err(|failure| format!("{}: {failure}", saved.file))?;
        if session.scene().id != saved.scene_id {
            return Err(format!(
                "{} now has a different scene ID. Choose it again in Project Settings.",
                saved.file
            ));
        }
        self.verify_target(saved, expected)?;
        Ok(session)
    }

    pub(super) fn build_scenes_profile(&self) -> Result<BuildScenesProfile, String> {
        let settings = self.settings_value()?;
        Ok(BuildScenesProfile {
            scenes_in_build: settings.scenes_in_build,
            startup_scene: settings.startup_scene,
            startup_transition: settings.startup_transition,
        })
    }

    pub(super) fn build_scenes_profile_with(
        &self,
        scenes: Vec<(String, String)>,
    ) -> Result<BuildScenesProfile, String> {
        let previous = self.play_scene_list()?;
        let entries: Vec<Startup> = scenes
            .into_iter()
            .map(|(file, scene_id)| Startup { file, scene_id })
            .collect();
        if entries.len() > MAX_BUILD_SCENES {
            return Err("Scenes in Build can contain at most 4096 scenes.".into());
        }
        let mut files = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        for entry in &entries {
            validate_filename(&entry.file)?;
            rot_scene::validate_id(&entry.scene_id).map_err(error)?;
            if !files.insert(&entry.file) || !ids.insert(&entry.scene_id) {
                return Err("Scenes in Build must have unique files and scene IDs.".into());
            }
            let stamp = self.child_stamp(&entry.file)?;
            if !previous
                .iter()
                .any(|(file, id)| file == &entry.file && id == &entry.scene_id)
            {
                self.load_saved(entry, &stamp)?;
            }
        }
        let mut profile = self.build_scenes_profile()?;
        let previous_startup = profile.startup_scene.clone();
        profile.startup_scene = entries.first().cloned();
        if profile.startup_transition.as_ref().is_some_and(|route| {
            previous_startup != profile.startup_scene
                || entries
                    .first()
                    .is_none_or(|first| first.file == route.target_scene.file)
        }) {
            profile.startup_transition = None;
        }
        profile.scenes_in_build = Some(entries);
        Ok(profile)
    }

    pub(super) fn replace_build_scenes_profile(
        &self,
        expected: &BuildScenesProfile,
        after: &BuildScenesProfile,
    ) -> Result<(), String> {
        self.with_lock(|| {
            self.verify_settings()?;
            if self.build_scenes_profile()? != *expected {
                return Err(CHANGED.into());
            }
            if expected == after {
                return Ok(());
            }
            let mut settings = self.settings_value()?;
            settings.scenes_in_build = after.scenes_in_build.clone();
            settings.startup_scene = after.startup_scene.clone();
            settings.startup_transition = after.startup_transition.clone();
            self.publish_settings(&settings)
        })
    }

    pub(super) fn explicit_build_scenes(
        &self,
    ) -> Result<Option<Vec<(String, ComponentSession)>>, String> {
        let listed = match self.configuration() {
            Some(one) => Some(one.scenes()?),
            None => self.settings_value()?.scenes_in_build,
        };
        let Some(scenes) = listed else {
            return Ok(None);
        };
        if scenes.is_empty() {
            return Err("Add at least one scene to Scenes in Build.".into());
        }
        if scenes.len() > MAX_BUILD_SCENES {
            return Err("Scenes in Build can contain at most 4096 scenes.".into());
        }
        let mut result = Vec::new();
        for scene in scenes {
            validate_filename(&scene.file)?;
            let session = self
                .child_stamp(&scene.file)
                .and_then(|expected| self.load_saved(&scene, &expected))
                .map_err(|reason| self.scene_error(&scene.file, reason))?;
            result.push((scene.file, session));
        }
        self.verify_settings()?;
        Ok(Some(result))
    }

    /// The project's scene files a build leaves out, sorted by name. Scenes
    /// in Build, the Startup Scene, its Start Transition target and `built`
    /// are in the build, and a scene another configuration builds was left out
    /// on purpose. A folder that cannot be listed reports none.
    pub(super) fn scenes_left_out(&self, built: Option<&str>) -> Vec<String> {
        let mut included: std::collections::BTreeSet<String> =
            built.into_iter().map(str::to_owned).collect();
        if let Ok(settings) = self.settings_value() {
            included.extend(settings.configurations.scene_files().map(str::to_owned));
            included.extend(
                settings
                    .scenes_in_build
                    .into_iter()
                    .flatten()
                    .map(|s| s.file),
            );
            included.extend(settings.startup_scene.map(|startup| startup.file));
            included.extend(
                settings
                    .startup_transition
                    .map(|route| route.target_scene.file),
            );
        }
        let mut left_out = self.scene_files(usize::MAX).unwrap_or_default();
        left_out.retain(|name| !included.contains(name));
        left_out
    }

    /// The scene a build starts when the project names none: `scene.json`
    /// when there is one, or the project's only scene. Several are an error
    /// naming them, as the creator chooses which one ships.
    pub(super) fn only_scene(&self) -> Result<String, String> {
        const DEFAULT: &str = "scene.json";
        match self.root.join(DEFAULT).symlink_metadata() {
            Err(missing) if missing.kind() == io::ErrorKind::NotFound => {}
            _ => return Ok(DEFAULT.into()),
        }
        let mut scenes = self.scene_files(MAX_ENTRIES)?;
        self.verify_root()?;
        match scenes.len() {
            0 => Err(crate::strings::Text::BuildSceneNone.plain().into()),
            1 => Ok(scenes.remove(0)),
            _ => Err(super::component_build::several_scenes(&scenes)),
        }
    }

    /// The regular files in the project folder named like a scene, sorted by
    /// name, or an error when the folder holds more than `limit` entries.
    fn scene_files(&self, limit: usize) -> Result<Vec<String>, String> {
        let mut files = Vec::new();
        for (index, entry) in std::fs::read_dir(&self.root).map_err(error)?.enumerate() {
            if index == limit {
                return Err(crate::strings::Text::BuildSceneEntries.plain().into());
            }
            let entry = entry.map_err(error)?;
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if regular_scene_name(&name) && validate_filename(&name).is_ok() {
                files.push(name);
            }
        }
        files.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
        Ok(files)
    }

    pub(super) fn verify_transition_target(&self) -> Result<(), String> {
        if let Some((route, stamp)) = &self.transition {
            self.verify_target(&route.target_scene, stamp.as_ref().map_err(Clone::clone)?)?;
        }
        Ok(())
    }

    /// Refresh a route pin after an approved physics edit without accepting a
    /// different startup scene, target, or unrelated project setting.
    pub(crate) fn refresh_route_inputs(
        &self,
        physics: &PhysicsSettings,
    ) -> Result<Option<Self>, String> {
        if self.verify_settings().is_ok() {
            self.with_current(|_| self.verify_transition_target())?;
            return Ok(None);
        }
        let mut expected = self.settings_value()?;
        let observed_generations = expected.physics_generation_high_water();
        expected.physics = physics.clone();
        let current = Self::read_expected(&self.root, Some(&self.identity))?
            .with_configuration(self.configuration.clone());
        current.with_lock(|| {
            let current_settings = current.settings_value()?;
            // Coalesced Undo can restore an earlier visible profile after
            // the project has reserved generations the current run never saw.
            expected.physics_generation_high_water = current_settings.physics_generation_high_water;
            let regressed = current_settings
                .physics_generation_high_water()
                .into_iter()
                .zip(observed_generations)
                .any(|(current, previous)| current < previous);
            if regressed
                || current_settings != expected
                || current.target != self.target
                || current.transition != self.transition
            {
                return Err(CHANGED.into());
            }
            self.choice().map_err(str::to_owned)?;
            if let Some((startup, stamp)) = self.target.as_ref().map_err(Clone::clone)? {
                self.verify_target(startup, stamp)?;
            }
            self.verify_transition_target()?;
            current.verify_settings()
        })?;
        Ok(Some(current))
    }

    pub(crate) fn active_transition(
        &self,
        active: &Path,
        scene: &ComponentScene,
    ) -> Option<(String, String, Result<TransitionInput, String>)> {
        let startup = self.startup_locator.as_ref()?;
        let (transition, _) = self.transition.as_ref()?;
        if active.file_name().and_then(|name| name.to_str()) != Some(&startup.file)
            || scene.id != startup.scene_id
        {
            return None;
        }
        let destination = self
            .load_startup()
            .map_err(|error| format!("Startup Scene {} is unavailable. {error}", startup.file))
            .and_then(|_| {
                self.validate_start_button(&transition.action_id)?;
                self.load_transition()?
                    .ok_or_else(|| "The Start Transition is unavailable.".into())
            });
        Some((
            transition.action_id.clone(),
            transition.target_scene.file.clone(),
            destination,
        ))
    }

    pub(super) fn has_transition(&self) -> bool {
        self.transition.is_some()
    }

    pub(super) fn transition_value(&self) -> Option<(&str, &str, Option<&str>)> {
        let (transition, _) = self.transition.as_ref()?;
        Some((
            &transition.action_id,
            &transition.target_scene.file,
            self.validation_error
                .as_deref()
                .or(self.transition_error.as_deref()),
        ))
    }

    pub(super) fn pinned_destination(&self) -> Option<(ScenePin, String)> {
        let (route, stamp) = self.transition.as_ref()?;
        if self.validation_error.is_some() || self.transition_error.is_some() {
            return None;
        }
        Some((
            ScenePin {
                project: ProjectDirectory {
                    root: self.root.clone(),
                    identity: self.identity.clone(),
                },
                filename: route.target_scene.file.clone(),
                stamp: stamp.as_ref().ok()?.clone(),
                search: None,
            },
            route.target_scene.scene_id.clone(),
        ))
    }

    pub(super) fn buttons(&self) -> &[(String, String)] {
        &self.buttons
    }

    pub(super) fn load_transition(&self) -> Result<Option<TransitionInput>, String> {
        let Some((transition, target_stamp)) = self.transition.as_ref() else {
            return Ok(None);
        };
        let (startup, source_stamp) = self
            .target
            .as_ref()
            .map_err(Clone::clone)?
            .as_ref()
            .ok_or("Choose a saved Startup Scene first.")?;
        self.verify_settings()?;
        self.verify_target(startup, source_stamp)?;
        self.validate_start_button(&transition.action_id)?;
        let target = &transition.target_scene;
        if target.file == startup.file || target.scene_id == startup.scene_id {
            return Err("Choose a different scene for the Start Transition.".into());
        }
        let session = self.load_saved(target, target_stamp.as_ref().map_err(Clone::clone)?)?;
        self.verify_target(startup, source_stamp)?;
        self.verify_settings()?;
        Ok(Some(TransitionInput {
            action_id: transition.action_id.clone(),
            session,
        }))
    }

    #[cfg(test)]
    pub(super) fn set_transition(&self, action_id: &str, filename: &str) -> Result<(), String> {
        validate_filename(filename)?;
        let (startup, startup_stamp) = self
            .target
            .as_ref()
            .map_err(Clone::clone)?
            .as_ref()
            .ok_or("Choose a saved Startup Scene first.")?;
        if filename == startup.file {
            return Err("Choose a different scene for the Start Transition.".into());
        }
        self.load_saved(startup, startup_stamp)?;
        self.validate_start_button(action_id)?;
        let target_stamp = self.child_stamp(filename)?;
        let path = self.root.join(filename);
        let target = self.open_regular(filename).map_err(error)?;
        if stamp(&target)? != target_stamp {
            return Err(CHANGED.into());
        }
        let session = ComponentSession::from_open_file(&path, target).map_err(error)?;
        self.publish_transition(
            action_id,
            filename,
            session.scene().id.as_str(),
            &target_stamp,
        )
    }

    pub(super) fn set_picked_transition(
        &self,
        action_id: &str,
        pin: &ScenePin,
        scene_id: &str,
    ) -> Result<(), String> {
        pin.verify_in(self)?;
        if !self.buttons.iter().any(|(id, _)| id == action_id) {
            return Err("Choose a named Start Button from the saved Startup Scene.".into());
        }
        self.publish_transition(action_id, pin.filename(), scene_id, &pin.stamp)
    }

    fn publish_transition(
        &self,
        action_id: &str,
        filename: &str,
        scene_id: &str,
        target_stamp: &Stamp,
    ) -> Result<(), String> {
        let (startup, startup_stamp) = self
            .target
            .as_ref()
            .map_err(Clone::clone)?
            .as_ref()
            .ok_or("Choose a saved Startup Scene first.")?;
        if filename == startup.file || scene_id == startup.scene_id {
            return Err("Choose a different saved scene for the Start Transition.".into());
        }
        let target = Startup {
            file: filename.into(),
            scene_id: scene_id.into(),
        };
        let transition = StartupTransition {
            action_id: action_id.into(),
            target_scene: target.clone(),
        };
        let bytes = serde_json::to_vec(&Settings {
            startup_scene: Some(startup.clone()),
            startup_transition: Some(transition.clone()),
            player: self.player_window()?.clone(),
            input: self.input_settings()?,
            ..self.settings_value()?
        })
        .map_err(error)?;
        self.with_lock(|| {
            self.verify_target(startup, startup_stamp)?;
            self.verify_target(&target, target_stamp)?;
            if self
                .transition
                .as_ref()
                .is_some_and(|(current, _)| current == &transition)
            {
                return Ok(());
            }
            self.publish(&bytes, || {
                self.verify_settings()?;
                self.verify_target(startup, startup_stamp)?;
                self.verify_target(&target, target_stamp)?;
                Ok(())
            })
        })
    }

    pub(super) fn clear_transition(&self) -> Result<(), String> {
        let Some(file) = self.settings.as_ref() else {
            return Ok(());
        };
        let mut settings: Settings = serde_json::from_slice(&file.bytes).map_err(error)?;
        if settings.startup_transition.take().is_none() {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&settings).map_err(error)?;
        self.with_lock(|| self.publish(&bytes, || self.verify_settings()))
    }

    pub(super) fn use_saved(
        &self,
        active: &Path,
        session: &ComponentSession,
    ) -> Result<(), String> {
        let file = active
            .file_name()
            .and_then(|file| file.to_str())
            .ok_or("Startup Scene needs a UTF-8 filename.")?;
        validate_filename(file)?;
        let local = self.root.join(file);
        if !same_project_parent(active, &self.root, &self.identity)
            || session.path() != Some(local.as_path())
        {
            return Err("Save the current scene directly in this project folder.".into());
        }
        let stamp = self.child_stamp(file)?;
        let startup = Startup {
            file: file.into(),
            scene_id: session.scene().id.clone(),
        };
        self.with_lock(|| {
            self.verify_target(&startup, &stamp)?;
            session
                .with_verified_saved(|| {
                    self.verify_target(&startup, &stamp)?;
                    if self.target.as_ref().is_ok_and(|current| {
                        current
                            .as_ref()
                            .is_some_and(|(target, _)| target == &startup)
                    }) {
                        return Ok(());
                    }
                    let bytes = serde_json::to_vec(&Settings {
                        startup_scene: Some(startup.clone()),
                        scenes_in_build: self.settings_value()?.scenes_in_build.map(
                            |mut scenes| {
                                scenes.retain(|scene| {
                                    scene.file != startup.file && scene.scene_id != startup.scene_id
                                });
                                scenes.insert(0, startup.clone());
                                scenes
                            },
                        ),
                        startup_transition: None,
                        player: self.player_window()?.clone(),
                        input: self.input_settings()?,
                        ..self.settings_value()?
                    })
                    .map_err(error)?;
                    self.publish(&bytes, || {
                        self.verify_settings()?;
                        self.verify_target(&startup, &stamp)?;
                        Ok(())
                    })
                })
                .map_err(error)?
        })
    }

    fn publish(
        &self,
        bytes: &[u8],
        verify: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        if bytes.len() as u64 > LIMIT {
            return Err("Project settings exceed the 8 MiB size limit.".into());
        }
        self.publish_sibling(SETTINGS, self.settings.is_some(), bytes, verify)
    }

    fn publish_sibling(
        &self,
        name: &str,
        exists: bool,
        bytes: &[u8],
        verify: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        #[cfg(unix)]
        {
            use rustix::fs::{openat, renameat, unlinkat, AtFlags, Mode, OFlags};
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let temporary = format!(
                ".rot-project.{}.{}.tmp",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let mut staged = openat(
                &self.directory,
                &temporary,
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::RUSR | Mode::WUSR,
            )
            .map(File::from)
            .map_err(error)?;
            let result = (|| {
                staged.write_all(bytes).map_err(error)?;
                staged.sync_all().map_err(error)?;
                verify()?;
                if !exists {
                    #[cfg(target_os = "linux")]
                    return rustix::fs::renameat_with(
                        &self.directory,
                        &temporary,
                        &self.directory,
                        name,
                        rustix::fs::RenameFlags::NOREPLACE,
                    )
                    .map_err(error);
                    #[cfg(not(target_os = "linux"))]
                    return rustix::fs::linkat(
                        &self.directory,
                        &temporary,
                        &self.directory,
                        name,
                        AtFlags::empty(),
                    )
                    .map_err(error);
                }
                renameat(&self.directory, &temporary, &self.directory, name).map_err(error)
            })();
            if result.is_err() || (!exists && cfg!(not(target_os = "linux"))) {
                let _ = unlinkat(&self.directory, &temporary, AtFlags::empty());
            }
            result
        }
        #[cfg(not(unix))]
        {
            let mut staged = tempfile::NamedTempFile::new_in(&self.root).map_err(error)?;
            staged.write_all(bytes).map_err(error)?;
            staged.as_file().sync_all().map_err(error)?;
            verify()?;
            let destination = self.root.join(name);
            if !exists {
                staged.persist_noclobber(destination).map_err(error)?;
            } else {
                staged.persist(destination).map_err(error)?;
            }
            Ok(())
        }
    }

    fn remove_sibling(&self, name: &str) -> Result<(), String> {
        #[cfg(unix)]
        rustix::fs::unlinkat(&self.directory, name, rustix::fs::AtFlags::empty()).map_err(error)?;
        #[cfg(not(unix))]
        std::fs::remove_file(self.root.join(name)).map_err(error)?;
        Ok(())
    }

    pub(super) fn player_settings_editable(&self) -> bool {
        self.settings_decoded
    }

    pub(crate) fn player_window(&self) -> Result<&PlayerWindow, String> {
        self.player.as_ref().map_err(Clone::clone)
    }

    pub(super) fn raw_player_window(&self) -> Result<PlayerWindow, String> {
        Ok(self.settings_value()?.player)
    }

    pub(super) fn input_settings(&self) -> Result<InputSettings, String> {
        let settings = self.settings_value()?.input;
        settings.validate().map_err(error)?;
        Ok(settings)
    }

    pub(super) fn replace_input_settings(
        &self,
        expected: InputSettings,
        input: InputSettings,
    ) -> Result<(), String> {
        input.validate().map_err(error)?;
        self.with_lock(|| {
            self.verify_settings()?;
            let mut settings = self.settings_value()?;
            if settings.input != expected {
                return Err(CHANGED.into());
            }
            if settings.input == input {
                return Ok(());
            }
            settings.input = input;
            self.publish_settings(&settings)
        })
    }

    pub(crate) fn audio_settings(&self) -> Result<AudioMixerSettings, String> {
        let settings = self.settings_value()?.audio;
        settings.validate().map_err(error)?;
        Ok(settings)
    }

    pub(super) fn replace_audio_settings(
        &self,
        expected: &AudioMixerSettings,
        audio: AudioMixerSettings,
    ) -> Result<(), String> {
        audio.validate().map_err(error)?;
        self.with_lock(|| {
            self.verify_settings()?;
            let mut settings = self.settings_value()?;
            if settings.audio != *expected {
                return Err(CHANGED.into());
            }
            if settings.audio == audio {
                return Ok(());
            }
            settings.audio = audio;
            self.publish_settings(&settings)
        })
    }

    /// The project's Game Variables, checked.
    pub(crate) fn game_variables(&self) -> Result<Vec<GameVariable>, String> {
        let variables = self.settings_value()?.variables;
        rot_scene::game_variables::validate(&variables)?;
        Ok(variables)
    }

    /// Replace the whole Game Variables list if it is still `expected`.
    pub(super) fn replace_game_variables(
        &self,
        expected: &[GameVariable],
        variables: Vec<GameVariable>,
    ) -> Result<(), String> {
        rot_scene::game_variables::validate(&variables)?;
        self.with_lock(|| {
            self.verify_settings()?;
            let mut settings = self.settings_value()?;
            if settings.variables != expected {
                return Err(CHANGED.into());
            }
            if settings.variables == variables {
                return Ok(());
            }
            settings.variables = variables;
            self.publish_settings(&settings)
        })
    }

    /// The project's Shader Values, checked.
    pub(crate) fn shader_values(&self) -> Result<Vec<ShaderValue>, String> {
        let values = self.settings_value()?.shader_values;
        rot_scene::shader_values::validate(&values)?;
        Ok(values)
    }

    /// Replace the whole Shader Values list if it is still `expected`.
    pub(super) fn replace_shader_values(
        &self,
        expected: &[ShaderValue],
        values: Vec<ShaderValue>,
    ) -> Result<(), String> {
        rot_scene::shader_values::validate(&values)?;
        self.with_lock(|| {
            self.verify_settings()?;
            let mut settings = self.settings_value()?;
            if settings.shader_values != expected {
                return Err(CHANGED.into());
            }
            if settings.shader_values == values {
                return Ok(());
            }
            settings.shader_values = values;
            self.publish_settings(&settings)
        })
    }

    /// The project's Input Actions, checked.
    pub(crate) fn input_actions(&self) -> Result<ActionMap, String> {
        let actions = self.settings_value()?.actions;
        rot_scene::input::validate_action_map(&actions).map_err(error)?;
        Ok(actions)
    }

    /// Replace the whole Input Actions map if it is still `expected`.
    pub(super) fn replace_input_actions(
        &self,
        expected: &ActionMap,
        actions: ActionMap,
    ) -> Result<(), String> {
        rot_scene::input::validate_action_map(&actions).map_err(error)?;
        self.with_lock(|| {
            self.verify_settings()?;
            let mut settings = self.settings_value()?;
            if settings.actions != *expected {
                return Err(CHANGED.into());
            }
            if settings.actions == actions {
                return Ok(());
            }
            settings.actions = actions;
            self.publish_settings(&settings)
        })
    }

    pub(super) fn count_layer_uses(
        &self,
        project: &ProjectDirectory,
        active: &str,
        assignment: rot_scene::physics_settings::LayerAssignment,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<usize, String> {
        use rot_scene::component_scene::PrefabSource;
        use std::{collections::BTreeSet, sync::atomic::Ordering::Relaxed};

        const MAX_ASSET_ENTRIES: usize = 65_536;
        const MAX_SCENE_BYTES: usize = 64 * 1024 * 1024;
        let settings = self.settings_value()?;
        let mut scenes: BTreeSet<_> = project
            .scene_rows(active, cancelled)?
            .into_iter()
            .map(|row| row.filename)
            .collect();
        let build = settings.scenes_in_build.unwrap_or_default();
        if build.len() > MAX_BUILD_SCENES {
            return Err(crate::strings::Text::PhysicsScanLimit.plain().into());
        }
        scenes.extend(build.into_iter().map(|entry| entry.file));
        scenes.extend(settings.configurations.scene_files().map(str::to_owned));
        scenes.extend(settings.startup_scene.map(|entry| entry.file));
        scenes.extend(
            settings
                .startup_transition
                .map(|route| route.target_scene.file),
        );
        scenes.remove(active);

        let read = |file: File, limit| -> Result<Vec<u8>, String> {
            let size = stamp(&file)?.bytes;
            if size > limit as u64 {
                return Err(crate::strings::Text::PhysicsScanLimit.plain().into());
            }
            let mut bytes = Vec::new();
            file.take((limit + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(error)?;
            if bytes.len() > limit {
                return Err(crate::strings::Text::PhysicsScanLimit.plain().into());
            }
            Ok(bytes)
        };
        let count_in = |scene: &ComponentScene| {
            scene
                .objects
                .iter()
                .filter(|object| object.layer_assignment() == assignment)
                .count()
        };
        let mut count = 0;
        for filename in scenes {
            if cancelled.load(Relaxed) {
                return Ok(0);
            }
            validate_filename(&filename)?;
            let bytes = read(
                self.open_regular(&filename).map_err(error)?,
                MAX_SCENE_BYTES,
            )?;
            match ComponentScene::read_json(bytes.as_slice()) {
                Ok(scene) => count += count_in(&scene),
                // Old scene formats cannot store collision layers.
                Err(rot_scene::SceneError::UnsupportedVersion(version))
                    if version < u64::from(rot_scene::component_scene::FORMAT_VERSION) => {}
                Err(failure) => return Err(format!("{filename}: {failure}")),
            }
        }

        let mut folders = vec![PathBuf::from("Assets")];
        let mut entries = 0;
        while let Some(folder) = folders.pop() {
            if cancelled.load(Relaxed) {
                return Ok(0);
            }
            let path = self.root.join(&folder);
            match path.symlink_metadata() {
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => continue,
                Err(failure)
                    if failure.kind() == io::ErrorKind::NotFound
                        && folder == Path::new("Assets") =>
                {
                    continue
                }
                Err(failure) => return Err(error(failure)),
            }
            for entry in std::fs::read_dir(&path).map_err(error)? {
                if cancelled.load(Relaxed) {
                    return Ok(0);
                }
                entries += 1;
                if entries > MAX_ASSET_ENTRIES {
                    return Err(crate::strings::Text::PhysicsScanLimit.plain().into());
                }
                let entry = entry.map_err(error)?;
                let name = entry.file_name();
                let Some(name) = name.to_str().filter(|name| !name.starts_with('.')) else {
                    continue;
                };
                let kind = entry.file_type().map_err(error)?;
                let source = folder.join(name);
                if kind.is_dir() {
                    folders.push(source);
                } else if kind.is_file() && name.ends_with(".prefab") {
                    let file = self.open_layer_prefab(&source)?;
                    let limit =
                        rot_assets::AssetStore::project_source_limit(name).map_err(error)?;
                    let bytes = read(file, limit)?;
                    let prefab = PrefabSource::read_json(&bytes)
                        .map_err(|failure| format!("{}: {failure}", source.display()))?;
                    count += count_in(prefab.scene());
                }
            }
        }
        self.verify_settings()?;
        Ok(count)
    }

    fn open_layer_prefab(&self, source: &Path) -> Result<File, String> {
        #[cfg(unix)]
        {
            use rustix::fs::{openat, Mode, OFlags};

            let mut directory = self.directory.try_clone().map_err(error)?;
            let mut parts = source.components().peekable();
            while let Some(Component::Normal(name)) = parts.next() {
                let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
                if parts.peek().is_none() {
                    return openat(&directory, name, flags, Mode::empty())
                        .map(File::from)
                        .map_err(error);
                }
                directory = openat(&directory, name, flags | OFlags::DIRECTORY, Mode::empty())
                    .map(File::from)
                    .map_err(error)?;
            }
            Err(CHANGED.into())
        }
        #[cfg(not(unix))]
        {
            let path = self.root.join(source);
            if path.canonicalize().map_err(error)? != path {
                return Err(CHANGED.into());
            }
            rot_assets::open_regular_file(&path).map_err(error)
        }
    }

    pub(crate) fn physics_settings(&self) -> Result<PhysicsSettings, String> {
        Ok(self.settings_value()?.physics)
    }

    pub(super) fn replace_physics_settings(
        &self,
        expected: &PhysicsSettings,
        physics: PhysicsSettings,
    ) -> Result<(), String> {
        self.with_lock(|| {
            self.verify_settings()?;
            let mut settings = self.settings_value()?;
            if settings.physics != *expected {
                return Err(CHANGED.into());
            }
            if settings.physics == physics {
                return Ok(());
            }
            settings.set_physics(physics);
            self.publish_settings(&settings)
        })
    }

    pub(super) fn remove_physics_layer(
        &self,
        expected: &PhysicsSettings,
        layer: u8,
        record: impl FnOnce(&PhysicsSettings, &dyn Fn() -> Result<(), String>) -> Result<(), String>,
    ) -> Result<PhysicsSettings, String> {
        self.with_lock(|| {
            let mut settings = self.settings_value()?;
            if &settings.physics != expected || settings.physics.name(layer).is_none() {
                return Err(CHANGED.into());
            }
            let generation = settings.physics_generation_high_water()[usize::from(layer)];
            let mut physics = expected.clone();
            physics.remove_layer(layer, generation)?;
            settings.set_physics(physics);
            record(&settings.physics, &|| self.publish_settings(&settings))?;
            Ok(settings.physics)
        })
    }

    fn settings_value(&self) -> Result<Settings, String> {
        Settings::from_saved(self.settings.as_ref())
    }

    pub(super) fn build_preferences(&self) -> Result<BuildPreferences, String> {
        Ok(match self.configuration() {
            Some(one) => one.preferences(),
            None => self.settings_value()?.build,
        })
    }

    /// Remember the Build dialog's choices, keeping every other setting.
    pub(super) fn set_build_preferences(&self, build: BuildPreferences) -> Result<(), String> {
        self.with_lock(|| {
            let mut settings = self.settings_value()?;
            if settings.build == build {
                return Ok(());
            }
            settings.build = build;
            self.publish_settings(&settings)
        })
    }

    pub(super) fn set_player_window(&self, player: PlayerWindow) -> Result<(), String> {
        player.validate_project()?;
        let before = self.raw_player_window()?;
        self.replace_player_window(&before, player)
    }

    /// Replay a previously observed profile with the current unrelated
    /// project settings, checking the full file again before publishing.
    pub(super) fn replace_player_window(
        &self,
        expected: &PlayerWindow,
        player: PlayerWindow,
    ) -> Result<(), String> {
        self.with_lock(|| {
            self.verify_settings()?;
            let mut settings = self.settings_value()?;
            if settings.player != *expected {
                return Err(PLAYER_HISTORY_CHANGED.into());
            }
            if settings.player == player {
                return Ok(());
            }
            // A Move can finish between the preview and publication. Check
            // changed paths under the same project lock, including Undo.
            if settings.player.icon != player.icon && player.icon.is_some() {
                player.read_icon(&rot_app::ResourceRoot::new(&self.root)?)?;
            }
            settings.player = player;
            self.publish_settings(&settings)
        })
    }

    fn publish_settings(&self, settings: &Settings) -> Result<(), String> {
        if settings.game_identity.is_some()
            || settings.scenes_in_build.is_some()
            || settings.startup_scene.is_some()
            || settings.startup_transition.is_some()
            || !settings.player.is_default()
            || !settings.input.is_default()
            || !settings.audio.is_default()
            || !settings.physics.is_default()
            || !no_physics_generations(&settings.physics_generation_high_water)
            || !settings.build.is_default()
            || !settings.configurations.is_default()
            || !settings.variables.is_empty()
            || !settings.shader_values.is_empty()
            || !settings.actions.is_empty()
        {
            let bytes = serde_json::to_vec(settings).map_err(error)?;
            self.publish(&bytes, || self.verify_settings())
        } else if self.settings.is_some() {
            self.remove_sibling(SETTINGS)
        } else {
            Ok(())
        }
    }

    pub(super) fn reset(&self) -> Result<(), String> {
        self.with_lock(|| {
            // Reset only the opening route. A damaged settings file can still
            // hold the only copy of this game's save identity.
            let mut settings = self.settings_value().map_err(|reason| {
                format!("Repair .rot-project.json before resetting the Startup Scene. {reason}")
            })?;
            settings.startup_scene = None;
            settings.scenes_in_build = None;
            settings.startup_transition = None;
            self.publish_settings(&settings)
        })
    }

    /// Hold the settings observation through selection/capture and check it
    /// again before the caller uses the result.
    pub(super) fn with_current<T>(
        &self,
        run: impl FnOnce(Option<&Path>) -> Result<T, String>,
    ) -> Result<T, String> {
        self.with_lock(|| {
            self.choice().map_err(str::to_owned)?;
            let selected = self.target.as_ref().map_err(Clone::clone)?;
            let path = selected
                .as_ref()
                .map(|(startup, stamp)| self.verify_target(startup, stamp))
                .transpose()?;
            let result = run(path.as_deref())?;
            if let Some((startup, stamp)) = selected {
                self.verify_target(startup, stamp)?;
            }
            self.verify_settings()?;
            Ok(result)
        })
    }

    /// Prepare the exact opened regular file for Build without keeping a
    /// publication lock held while its scene is parsed on the worker.
    pub(super) fn load_startup(&self) -> Result<ComponentSession, String> {
        self.verify_settings()?;
        let (source, expected) = self
            .target
            .as_ref()
            .map_err(Clone::clone)?
            .as_ref()
            .ok_or("Choose a startup scene first.")?;
        let session = self.load_saved(source, expected)?;
        self.verify_settings()?;
        Ok(session)
    }

    pub(super) fn with_source<T>(
        &self,
        run: impl FnOnce(Option<(&Path, ComponentSession)>) -> Result<T, String>,
    ) -> Result<T, String> {
        let choice = self.choice().map_err(str::to_owned)?;
        self.with_current(|path| {
            let Some((path, (_, scene_id))) = path.zip(choice) else { return run(None) };
            let session = ComponentSession::open(path).map_err(error)?;
            if session.scene().id != scene_id {
                return Err("Startup Scene now has a different scene ID. Choose it again in Project Settings.".into());
            }
            run(Some((path, session)))
        })
    }
}

impl Observation {
    /// The Start Transition's button must be a Button in the project's
    /// Input Actions.
    fn validate_start_button(&self, action: &str) -> Result<(), String> {
        rot_scene::validate_id(action).map_err(error)?;
        if !self.input_actions()?.get(action).is_some_and(|definition| {
            matches!(definition.kind, rot_scene::input::ActionKind::Button { .. })
        }) {
            return Err(format!(
                "Start Button {action:?} is missing or is not a Button in the project's Input Actions."
            ));
        }
        Ok(())
    }
}

#[cfg(any(unix, windows))]
pub(super) fn player_context(player: &PlayerWindow, scene_id: &str) -> serde_json::Value {
    let mut context = serde_json::json!({
        "status": "ready",
        "title": player.effective_title(scene_id),
        "title_source": if player.title.is_some() { "project_settings" } else { "default" },
        "initial_size": player.effective_size(),
        "size_source": if player.initial_size.is_some() { "project_settings" } else { "default" },
        "mode": player.effective_mode(),
        "mode_source": if player.mode.is_some() { "project_settings" } else { "default" },
        "product_version": player.product_version,
        "icon": player.icon,
        "quality": player.effective_quality(),
        "render_scale": player.resolved_quality().render_scale,
    });
    if let Some(size) = player.pixel_size {
        context["pixel_size"] = serde_json::json!(size);
    }
    if !player.saves.is_default() {
        context["saves"] = serde_json::json!(player.saves);
    }
    context
}

#[cfg(any(unix, windows))]
pub(super) fn context(
    project: Result<&ProjectDirectory, &str>,
    path: &Path,
    session: &ComponentSession,
    cached: &mut Option<Observation>,
) -> serde_json::Value {
    use serde_json::json;
    let active = json!({
        "file": path.file_name().and_then(|file| file.to_str()),
        "scene_id": session.scene().id,
        "dirty": session.is_dirty(),
    });
    let observed = project
        .map_err(str::to_owned)
        .and_then(ProjectDirectory::observe)
        .map(|mut observed| {
            if let Some(previous) = cached.take().filter(|previous| {
                previous.root == observed.root
                    && previous.identity == observed.identity
                    && previous.settings == observed.settings
                    && previous.target == observed.target
                    && previous.transition == observed.transition
            }) {
                observed.validation_error = previous.validation_error;
                observed.transition_error = previous.transition_error;
            } else {
                observed.validate_observed();
            }
            observed
        });
    let selection = observed
        .as_ref()
        .map_err(String::as_str)
        .and_then(Observation::choice);
    let mut result = json!({"active_scene": active, "play_source": "active_scene"});
    match selection {
        Ok(Some((file, id))) => {
            result["status"] = json!("configured");
            result["startup_scene"] = json!({"file":file, "scene_id":id});
            result["build_source"] = json!("startup_scene");
            result["hub_source"] = json!(file);
        }
        Ok(None) => {
            result["status"] = json!("default");
            result["build_source"] = json!("active_scene");
            result["hub_source"] = json!("scene.json");
        }
        Err(reason) => {
            result["status"] = json!("invalid");
            result["reason"] = json!(reason.chars().take(240).collect::<String>());
            result["build_source"] = serde_json::Value::Null;
            result["hub_source"] = serde_json::Value::Null;
        }
    }
    let player = observed
        .as_ref()
        .map_err(Clone::clone)
        .and_then(Observation::player_window);
    result["player_window"] = match (player, &selection) {
        (Ok(player), Ok(Some((_, scene_id)))) => player_context(player, scene_id),
        (Ok(player), Ok(None)) => player_context(player, &session.scene().id),
        (Err(reason), _) => {
            json!({"status":"invalid","reason":reason.chars().take(240).collect::<String>()})
        }
        (Ok(_), Err(_)) => json!({"status":"startup_unavailable"}),
    };
    result["transition"] = json!({"status":"none"});
    if let Ok(observed) = &observed {
        if let Some((transition, _)) = &observed.transition {
            let reason = observed
                .validation_error
                .as_ref()
                .or(observed.transition_error.as_ref());
            result["transition"] = json!({
                "status":if reason.is_some() {"invalid"} else {"configured"},
                "action_id":transition.action_id,
                "source":observed.startup_locator,
                "target":transition.target_scene,
                "reason":reason.map(|message|message.chars().take(240).collect::<String>()),
            });
        }
    }
    *cached = observed.ok();
    result
}

#[cfg(test)]
#[test]
fn portable_project_scene_paths_reject_replaced_identities() {
    use std::fs;

    let parent = tempfile::tempdir().unwrap();
    let workspace = parent.path().join("workspace");
    let root = workspace.join("Canopy Étage");
    fs::create_dir_all(&root).unwrap();
    let project = ProjectDirectory::capture(&root).unwrap();
    let filename = "Fougère Ledge.scene.json";
    let original_path = root.join(filename);
    let scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("canopy")).unwrap(),
    )
    .unwrap();
    let PublishedSibling {
        path: published,
        session,
        #[cfg(windows)]
        guard,
    } = project
        .prepare_scene(filename, &scene)
        .unwrap()
        .publish()
        .unwrap();
    #[cfg(windows)]
    drop(guard);
    assert!(project.direct_sibling(&original_path));
    assert!(project.direct_sibling(&published));
    assert!(!project.direct_sibling(&root.join("nested").join(filename)));
    assert_eq!(
        ComponentSession::open(&original_path).unwrap().scene(),
        session.scene()
    );

    project
        .validated()
        .unwrap()
        .use_saved(&original_path, &session)
        .unwrap();
    assert_eq!(
        project.validated().unwrap().choice(),
        Ok(Some((filename, "canopy")))
    );

    #[cfg(windows)]
    {
        let _root_pin = rot_support::platform::PinnedDirectory::open(project.root()).unwrap();
        assert!(fs::rename(&root, parent.path().join("moved project")).is_err());
        assert!(fs::rename(&workspace, parent.path().join("moved workspace")).is_err());
        assert_eq!(
            project.scene_rows(filename, &Default::default()).unwrap()[0].filename,
            filename
        );
    }
    let rows = project.scene_rows(filename, &Default::default()).unwrap();
    let mut pin = project.pin_scene(&rows[0]);
    assert!(pin.load(false).is_ok());
    let archived = root.join("archived.scene.json");
    #[cfg(windows)]
    {
        let _adoption = pin.pin_for_adoption().unwrap();
        assert!(fs::rename(&original_path, &archived).is_err());
        assert!(fs::OpenOptions::new()
            .write(true)
            .open(&original_path)
            .is_err());
        assert!(fs::rename(&workspace, parent.path().join("moved workspace")).is_err());
        assert!(ComponentSession::open(&original_path).is_ok());
    }
    let original = fs::metadata(&original_path).unwrap();
    let replacement = root.join("replacement.scene.json");
    fs::copy(&original_path, &replacement).unwrap();
    let replacement_file = fs::OpenOptions::new()
        .write(true)
        .open(&replacement)
        .unwrap();
    let times = std::fs::FileTimes::new().set_modified(original.modified().unwrap());
    #[cfg(windows)]
    let times = {
        use std::os::windows::fs::FileTimesExt;
        times.set_created(original.created().unwrap())
    };
    replacement_file.set_times(times).unwrap();
    drop(replacement_file);
    fs::rename(&original_path, archived).unwrap();
    fs::rename(&replacement, &original_path).unwrap();
    #[cfg(windows)]
    assert!(pin.pin_for_adoption().is_err());
    assert!(pin.verify().is_err());
    assert!(pin.load(false).is_err());

    fs::rename(&root, parent.path().join("archived project")).unwrap();
    fs::create_dir(&root).unwrap();
    assert!(!project.direct_sibling(&original_path));
    assert!(!project.direct_sibling(&published));
    assert!(project.verify().is_err());
    assert!(project.scene_rows(filename, &Default::default()).is_err());
}

#[cfg(all(test, any(target_os = "linux", windows)))]
#[test]
fn conversation_save_refuses_replaced_scene_bytes_without_creating_a_lock() {
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.scene.json");
    ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("alpha")).unwrap(),
    )
    .unwrap()
    .save_new(&path)
    .unwrap();
    let session = ComponentSession::open(&path).unwrap();
    let saved = session.saved_pin().unwrap();
    let project = ProjectDirectory::capture(dir.path()).unwrap();
    let changed = crate::strings::Text::AgentConversationSceneChanged.plain();
    let lock = dir.path().join(".a.scene.json.rot-lock");
    fs::remove_file(&lock).unwrap();
    {
        let _pin = project
            .verify_saved_scene_for_read(&saved, changed)
            .unwrap();
        #[cfg(windows)]
        {
            assert!(fs::OpenOptions::new().write(true).open(&path).is_err());
            assert!(fs::rename(&path, dir.path().join("moved.scene.json")).is_err());
        }
    }
    assert!(!lock.exists());

    let mut bytes = fs::read(&path).unwrap();
    let id = bytes
        .windows(5)
        .position(|bytes| bytes == b"alpha")
        .unwrap();
    bytes[id..id + 5].copy_from_slice(b"bravo");
    let replacement = dir.path().join("replacement.scene.json");
    fs::write(&replacement, bytes).unwrap();
    fs::rename(replacement, path).unwrap();
    assert_eq!(
        project
            .verify_saved_scene_for_read(&saved, changed)
            .err()
            .as_deref(),
        Some(changed)
    );
    assert!(!lock.exists());
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn scene(path: &Path, id: &str) -> ComponentSession {
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::empty(id)).unwrap())
            .unwrap()
            .save_new(path)
            .unwrap();
        ComponentSession::open(path).unwrap()
    }

    #[test]
    fn build_scene_order_persists_and_legacy_startup_still_resolves() {
        let dir = tempfile::tempdir().unwrap();
        let a = scene(&dir.path().join("a.scene.json"), "a");
        scene(&dir.path().join("b.scene.json"), "b");
        let project = ProjectDirectory::capture(dir.path()).unwrap();
        project
            .observe()
            .unwrap()
            .use_saved(&dir.path().join("a.scene.json"), &a)
            .unwrap();
        assert_eq!(
            project.play_scene_list().unwrap(),
            vec![("a.scene.json".into(), "a".into())]
        );
        let order = vec![
            ("b.scene.json".into(), "b".into()),
            ("a.scene.json".into(), "a".into()),
        ];
        project.edit_build_scenes(order.clone()).unwrap();
        assert_eq!(project.play_scene_list().unwrap(), order);
        assert_eq!(
            project.observe().unwrap().choice().unwrap(),
            Some(("b.scene.json", "b"))
        );
        assert_eq!(project.load_play_scene("a.scene.json").unwrap().id, "a");
        assert!(project.load_play_scene("other.scene.json").is_err());
        let mut changed = ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::empty("different")).unwrap(),
        )
        .unwrap();
        changed.id = "different".into();
        std::fs::remove_file(dir.path().join("a.scene.json")).unwrap();
        changed.save_new(dir.path().join("a.scene.json")).unwrap();
        assert!(project.load_play_scene("a.scene.json").is_err());
    }

    #[test]
    fn large_scene_list_survives_live_write_and_hub_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let project = ProjectDirectory::capture(dir.path()).unwrap();
        let mut entries = Vec::new();
        for index in 0..80 {
            let file = format!("long-scene-name-{index:03}.scene.json");
            let id = format!("long-scene-id-{index:03}");
            scene(&dir.path().join(&file), &id);
            entries.push((file, id));
        }
        project.edit_build_scenes(entries.clone()).unwrap();
        assert!(fs::metadata(dir.path().join(SETTINGS)).unwrap().len() > 4096);
        assert_eq!(project.play_scene_list().unwrap(), entries);
        let hub = Observation::read(dir.path()).unwrap();
        assert_eq!(
            hub.choice().unwrap(),
            Some(("long-scene-name-000.scene.json", "long-scene-id-000"))
        );
        assert_eq!(hub.explicit_build_scenes().unwrap().unwrap().len(), 80);
    }

    #[test]
    fn guarded_audio_updates_reopen_and_survive_unrelated_project_writes() {
        let project = tempfile::tempdir().unwrap();
        std::fs::write(
            project.path().join(SETTINGS),
            br#"{"player":{"title":"Older Project"},"input":{"gamepad_dead_zone":0.3}}"#,
        )
        .unwrap();
        let directory = ProjectDirectory::capture(project.path()).unwrap();
        let first = directory.observe().unwrap();
        let default = AudioMixerSettings::default();
        assert_eq!(first.audio_settings().unwrap(), default);
        let mut audio = default.clone();
        audio.buses[0].volume = 0.4;
        first
            .replace_audio_settings(&default, audio.clone())
            .unwrap();
        assert!(first
            .replace_audio_settings(&default, audio.clone())
            .is_err());
        let current = directory.observe().unwrap();
        let input = current.input_settings().unwrap();
        assert_eq!(input.gamepad_dead_zone, 0.3);
        current
            .replace_input_settings(input, InputSettings::default())
            .unwrap();
        let current = directory.observe().unwrap();
        assert_eq!(current.audio_settings().unwrap(), audio);
        assert_eq!(
            current.player_window().unwrap().title.as_deref(),
            Some("Older Project")
        );
        assert!(current
            .replace_audio_settings(&default, audio.clone())
            .is_err());
        current.reset().unwrap();
        let current = directory.observe().unwrap();
        assert_eq!(current.audio_settings().unwrap(), audio);
        let mut invalid = audio.clone();
        invalid.buses.clear();
        assert!(current.replace_audio_settings(&audio, invalid).is_err());
        assert_eq!(
            directory.observe().unwrap().audio_settings().unwrap(),
            audio
        );
    }

    #[test]
    fn a_project_with_audio_snapshots_of_volumes_saves_the_same_bytes() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join(SETTINGS);
        // As written before snapshots could hold effects.
        let saved = r#"{"audio":{"buses":[{"id":"master","name":"Master","volume":1.0},{"id":"music","name":"Music","volume":0.8,"low_pass_hz":3000.0,"reverb":0.25},{"id":"sfx","name":"SFX","volume":1.0}],"snapshots":[{"name":"Calm","volumes":{"master":1.0,"music":0.6,"sfx":0.5}},{"name":"Lively","volumes":{"master":1.0,"music":1.0,"sfx":1.0}}]}}"#;
        std::fs::write(&path, saved).unwrap();
        let directory = ProjectDirectory::capture(project.path()).unwrap();
        let observed = directory.observe().unwrap();
        let audio = observed.audio_settings().unwrap();
        assert!(audio.snapshots.iter().all(|one| one.effects.is_empty()));
        // An edit and its opposite each write the whole file.
        let mut louder = audio.clone();
        louder.buses[1].volume = 0.9;
        observed
            .replace_audio_settings(&audio, louder.clone())
            .unwrap();
        assert_ne!(std::fs::read_to_string(&path).unwrap(), saved);
        directory
            .observe()
            .unwrap()
            .replace_audio_settings(&louder, audio)
            .unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
    }

    #[test]
    fn guarded_physics_settings_preserve_deleted_slots_after_reset() {
        let folder = tempfile::tempdir().unwrap();
        let project = ProjectDirectory::capture(folder.path()).unwrap();
        let first = project.observe().unwrap();
        let defaults = PhysicsSettings::default();
        assert_eq!(first.physics_settings().unwrap(), defaults);

        let mut settings = defaults.clone();
        settings.set_layer_name(31, Some("Ground".into())).unwrap();
        let original = settings.assignment(31).unwrap();
        first
            .replace_physics_settings(&defaults, settings.clone())
            .unwrap();
        assert!(first
            .replace_physics_settings(&defaults, settings.clone())
            .is_err());

        let before_delete = project.observe().unwrap();
        let mut deleted = settings.clone();
        deleted.set_layer_name(31, None).unwrap();
        before_delete
            .replace_physics_settings(&settings, deleted.clone())
            .unwrap();
        project.observe().unwrap().reset().unwrap();
        assert!(folder.path().join(SETTINGS).is_file());

        let after_reset = project.observe().unwrap();
        assert_eq!(after_reset.physics_settings().unwrap(), deleted);
        let mut reused = deleted.clone();
        reused.set_layer_name(31, Some("Pickup".into())).unwrap();
        after_reset
            .replace_physics_settings(&deleted, reused)
            .unwrap();
        let reopened = project.observe().unwrap().physics_settings().unwrap();
        assert_eq!(reopened.effective_layer(original), 0);
        assert_eq!(
            reopened.effective_layer(reopened.assignment(31).unwrap()),
            31
        );
    }

    #[test]
    fn guarded_input_settings_preserve_older_project_data_and_reopen() {
        let project = tempfile::tempdir().unwrap();
        std::fs::write(
            project.path().join(SETTINGS),
            br#"{"player":{"title":"Older Project"}}"#,
        )
        .unwrap();
        let directory = ProjectDirectory::capture(project.path()).unwrap();
        let first = directory.observe().unwrap();
        let default = InputSettings::default();
        assert_eq!(first.input_settings().unwrap(), default);
        let setting = InputSettings {
            gamepad_dead_zone: 0.41,
            ..InputSettings::default()
        };
        first.replace_input_settings(default, setting).unwrap();
        assert!(
            first.replace_input_settings(default, setting).is_err(),
            "stale observation cannot rewrite a replacement"
        );
        let updated = directory.observe().unwrap();
        assert_eq!(updated.input_settings().unwrap(), setting);
        assert_eq!(
            updated.player_window().unwrap().title.as_deref(),
            Some("Older Project")
        );
        updated.reset().unwrap();
        assert_eq!(
            directory.observe().unwrap().input_settings().unwrap(),
            setting
        );
        directory
            .observe()
            .unwrap()
            .replace_input_settings(setting, default)
            .unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(project.path().join(SETTINGS)).unwrap()).unwrap();
        assert_eq!(
            saved,
            serde_json::json!({"player":{"title":"Older Project"}})
        );
    }

    #[test]
    fn build_preferences_round_trip_and_an_older_file_resaves_to_its_bytes() {
        let project = tempfile::tempdir().unwrap();
        let older = br#"{"player":{"title":"Older Project"},"input":{"gamepad_dead_zone":0.3}}"#;
        std::fs::write(project.path().join(SETTINGS), older).unwrap();
        let directory = ProjectDirectory::capture(project.path()).unwrap();
        let first = directory.observe().unwrap();
        assert_eq!(
            first.build_preferences().unwrap(),
            BuildPreferences::default()
        );
        first
            .set_build_preferences(BuildPreferences::default())
            .unwrap();
        assert_eq!(std::fs::read(project.path().join(SETTINGS)).unwrap(), older);

        let remembered = BuildPreferences {
            format: BuildFormat::LinuxArchive,
            development: true,
        };
        first.set_build_preferences(remembered).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(project.path().join(SETTINGS)).unwrap()).unwrap();
        assert_eq!(
            saved["build"],
            serde_json::json!({"format":"linux_archive","development":true})
        );
        let reopened = directory.observe().unwrap();
        assert_eq!(reopened.build_preferences().unwrap(), remembered);
        assert_eq!(
            reopened.player_window().unwrap().title.as_deref(),
            Some("Older Project")
        );
        reopened.reset().unwrap();
        let after_reset = directory.observe().unwrap();
        assert_eq!(after_reset.build_preferences().unwrap(), remembered);
        let only_development = BuildPreferences {
            development: true,
            ..Default::default()
        };
        after_reset.set_build_preferences(only_development).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(project.path().join(SETTINGS)).unwrap()).unwrap();
        assert_eq!(saved["build"], serde_json::json!({"development":true}));
        directory
            .observe()
            .unwrap()
            .set_build_preferences(BuildPreferences::default())
            .unwrap();
        assert_eq!(std::fs::read(project.path().join(SETTINGS)).unwrap(), older);

        let fresh = tempfile::tempdir().unwrap();
        let directory = ProjectDirectory::capture(fresh.path()).unwrap();
        directory
            .observe()
            .unwrap()
            .set_build_preferences(only_development)
            .unwrap();
        assert!(fresh.path().join(SETTINGS).is_file());
        directory
            .observe()
            .unwrap()
            .set_build_preferences(BuildPreferences::default())
            .unwrap();
        assert!(!fresh.path().join(SETTINGS).exists());
    }

    #[test]
    fn player_settings_preserve_startup_and_reject_stale_and_invalid_changes() {
        use rot_app::creation::PlayerWindowSize;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let project = ProjectDirectory::capture(root).unwrap();
        let file = root.join("Rail.scene.json");
        let session = scene(&file, "rail");
        let before = project.observe().unwrap();
        assert!(before.choice().unwrap().is_none());
        assert!(before.player_window().unwrap().is_default());
        let profile = PlayerWindow {
            title: Some("Rail — 夕方".into()),
            mode: Some(rot_app::creation::PlayerWindowMode::BorderlessFullscreen),
            initial_size: Some(PlayerWindowSize {
                width: 1280,
                height: 800,
            }),
            ..Default::default()
        };
        before.set_player_window(profile.clone()).unwrap();
        assert!(before.reset().is_err());
        let player_only = project.observe().unwrap();
        assert!(player_only.choice().unwrap().is_none());
        assert!(!player_only.exists());
        assert_eq!(player_only.player_window().unwrap(), &profile);
        assert!(!std::fs::read_to_string(root.join(SETTINGS))
            .unwrap()
            .contains("startup_scene"));

        player_only.use_saved(&file, &session).unwrap();
        let both = project.validated().unwrap();
        assert_eq!(both.choice().unwrap(), Some(("Rail.scene.json", "rail")));
        assert_eq!(both.player_window().unwrap(), &profile);
        let invalid = PlayerWindow {
            initial_size: Some(PlayerWindowSize {
                width: 799,
                height: 800,
            }),
            ..profile.clone()
        };
        let original = std::fs::read(root.join(SETTINGS)).unwrap();
        assert!(both.set_player_window(invalid).is_err());
        assert_eq!(std::fs::read(root.join(SETTINGS)).unwrap(), original);
        assert!(player_only
            .set_player_window(PlayerWindow::default())
            .is_err());

        both.set_player_window(PlayerWindow::default()).unwrap();
        let startup_only = project.validated().unwrap();
        assert_eq!(
            startup_only.choice().unwrap(),
            Some(("Rail.scene.json", "rail"))
        );
        assert!(startup_only.player_window().unwrap().is_default());
        startup_only.set_player_window(profile.clone()).unwrap();
        project.observe().unwrap().reset().unwrap();
        let player_only = project.observe().unwrap();
        assert!(player_only.choice().unwrap().is_none());
        assert_eq!(player_only.player_window().unwrap(), &profile);
        player_only
            .set_player_window(PlayerWindow::default())
            .unwrap();
        assert!(!root.join(SETTINGS).exists());
    }

    #[test]
    fn project_scene_picker_lists_names_without_decoding_and_pins_handoff() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let good = root.join("Étage.SCENE.JSON");
        let active = root.join("current.json");
        let malformed = root.join("Broken.scene.json");
        scene(&good, "stage");
        scene(&active, "current");
        rot_scene::Session::new(rot_scene::Scene::empty("legacy"))
            .unwrap()
            .save(root.join("Legacy.scene.json"))
            .unwrap();
        fs::write(&malformed, "broken scene").unwrap();
        fs::create_dir(root.join("nested.scene.json")).unwrap();
        fs::write(root.join("notes.json"), "{}").unwrap();
        symlink(&good, root.join("alias.scene.json")).unwrap();
        let project = ProjectDirectory::capture(root).unwrap();
        let rows = project
            .scene_rows("current.json", &Default::default())
            .unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| (row.filename.as_str(), row.markers()))
                .collect::<Vec<_>>(),
            [
                ("Broken.scene.json", ""),
                ("current.json", "Open"),
                ("Legacy.scene.json", ""),
                ("Étage.SCENE.JSON", "")
            ]
        );
        assert!(project.pin_scene(&rows[0]).load(false).is_err());
        let mut legacy = project.pin_scene(&rows[2]);
        assert!(legacy.load(true).is_err());
        assert!(matches!(
            legacy.load(false),
            Ok(super::super::OpenedScene::Components(_, session)) if session.scene().id == "legacy"
        ));
        assert!(legacy.verify().is_ok());
        assert!(ComponentSession::open(root.join("Legacy.scene.json")).is_ok());
        let mut pin = project.pin_scene(&rows[3]);
        assert!(matches!(
            pin.load(false),
            Ok(super::super::OpenedScene::Components(..))
        ));
        let replacement = root.join("replacement");
        fs::copy(&good, &replacement).unwrap();
        fs::rename(replacement, &good).unwrap();
        assert!(pin.verify().unwrap_err().contains("changed"));
        assert!(pin.load(true).is_err());
    }

    #[test]
    fn transition_pins_saved_button_and_distinct_sibling() {
        let dir = tempfile::tempdir().unwrap();
        let source_path = dir.path().join("Title.scene.json");
        let target_path = dir.path().join("Rail.scene.json");
        let source = scene(&source_path, "title");
        scene(&target_path, "rail");
        // The Start Button is one of the project's Input Actions.
        rot_scene::input::write_project_actions(
            dir.path(),
            &[(
                "start".to_owned(),
                rot_scene::input::ActionDefinition {
                    set: None,
                    interaction: None,
                    processors: Default::default(),
                    label: Some("Start".into()),
                    kind: rot_scene::input::ActionKind::Button {
                        keys: vec![rot_scene::input::InputKey::Enter],
                        mouse_buttons: vec![],
                        gamepad_buttons: vec![],
                    },
                },
            )]
            .into(),
        )
        .unwrap();

        let project = ProjectDirectory::capture(dir.path()).unwrap();
        project
            .validated()
            .unwrap()
            .use_saved(&source_path, &source)
            .unwrap();
        let before = project.validated().unwrap();
        assert!(before.set_transition("missing", "Rail.scene.json").is_err());
        assert!(before.set_transition("start", "Title.scene.json").is_err());
        let rows = project
            .scene_rows("Title.scene.json", &Default::default())
            .unwrap();
        let rail = rows
            .iter()
            .find(|row| row.filename == "Rail.scene.json")
            .unwrap();
        let pin = project.pin_scene(rail);
        before.set_picked_transition("start", &pin, "rail").unwrap();
        assert!(before.set_picked_transition("start", &pin, "rail").is_err());
        let configured = project.validated().unwrap();
        let route = configured.load_transition().unwrap().unwrap();
        assert_eq!(route.action_id, "start");
        assert_eq!(route.session.scene().id, "rail");

        let defaults = PhysicsSettings::default();
        let mut physics = defaults.clone();
        physics.set_layer_name(31, Some("Ground".into())).unwrap();
        configured
            .replace_physics_settings(&defaults, physics.clone())
            .unwrap();
        assert!(configured.refresh_route_inputs(&defaults).is_err());
        let refreshed = configured.refresh_route_inputs(&physics).unwrap().unwrap();
        assert!(refreshed.load_transition().unwrap().is_some());
        let removed = refreshed
            .remove_physics_layer(&physics, 31, |_, publish| publish())
            .unwrap();
        let refreshed_after_removal = refreshed.refresh_route_inputs(&removed).unwrap().unwrap();
        assert!(refreshed_after_removal.load_transition().unwrap().is_some());
        refreshed_after_removal
            .replace_physics_settings(&removed, physics.clone())
            .unwrap();
        let refreshed_after_undo = refreshed.refresh_route_inputs(&physics).unwrap().unwrap();
        assert!(refreshed_after_undo.load_transition().unwrap().is_some());

        fs::remove_file(&target_path).unwrap();
        assert!(configured.refresh_route_inputs(&physics).is_err());
        symlink(&source_path, &target_path).unwrap();
        assert!(refreshed_after_undo.load_transition().is_err());
        fs::remove_file(&source_path).unwrap();
        let (_, file, result) = project
            .observe()
            .unwrap()
            .active_transition(&source_path, source.scene())
            .unwrap();
        assert_eq!(file, "Rail.scene.json");
        assert!(result.is_err());
        source.scene().save_new(&source_path).unwrap();
        project.validated().unwrap().clear_transition().unwrap();
        let cleared = project.validated().unwrap();
        assert_eq!(cleared.choice(), Ok(Some(("Title.scene.json", "title"))));
        assert!(cleared.load_transition().unwrap().is_none());
    }

    #[test]
    fn exact_startup_observation_guards_other_editor_replacement_and_project_identity() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        let path = root.join("welcome.scene.json");
        let original = scene(&path, "welcome");
        let project = ProjectDirectory::capture(&root).unwrap();
        let first = project.validated().unwrap();
        let stale = project.validated().unwrap();
        first.use_saved(&path, &original).unwrap();
        assert!(stale.reset().is_err());
        assert!(stale.use_saved(&path, &original).is_err());
        let live = project.validated().unwrap();
        assert_eq!(live.choice(), Ok(Some(("welcome.scene.json", "welcome"))));

        let outside = dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let foreign_path = outside.join("welcome.scene.json");
        let foreign = scene(&foreign_path, "foreign");
        assert!(live.use_saved(&foreign_path, &foreign).is_err());
        let bytes = fs::read(root.join(SETTINGS)).unwrap();
        fs::remove_file(&path).unwrap();
        symlink(&foreign_path, &path).unwrap();
        assert!(project.validated().unwrap().choice().is_err());
        assert!(live.with_source(|_| Ok(())).is_err());
        assert_eq!(fs::read(root.join(SETTINGS)).unwrap(), bytes);

        let archived = dir.path().join("archived");
        fs::rename(&root, &archived).unwrap();
        fs::create_dir(&root).unwrap();
        assert!(project.validated().is_err());
        assert!(live.reset().is_err());
        assert!(!root.join(SETTINGS).exists());
        assert_eq!(fs::read(archived.join(SETTINGS)).unwrap(), bytes);
    }
}

#[cfg(test)]
#[test]
fn a_folder_with_more_entries_than_the_limit_is_an_error_not_a_short_list() {
    let folder = tempfile::tempdir().unwrap();
    for name in [
        "b.scene.json",
        "A.scene.json",
        "notes.txt",
        "._b.scene.json",
    ] {
        std::fs::write(folder.path().join(name), b"{}").unwrap();
    }
    let observed = Observation::read(folder.path()).unwrap();
    assert_eq!(
        observed.scene_files(4).unwrap(),
        ["A.scene.json", "b.scene.json"]
    );
    let failure = observed.scene_files(3).unwrap_err();
    assert_eq!(failure, crate::strings::Text::BuildSceneEntries.plain());
}
