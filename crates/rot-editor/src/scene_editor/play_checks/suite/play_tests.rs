//! The Lua files in a project's `Tests/` folder, run after the Play Checks of
//! the same Run All or `rot-editor --test`. A test starts and changes scenes
//! as Play does, from the run's scratch copy; the test files themselves are
//! read from the project and never copied, built or packed.
use super::{copy_file, Cancelled, Outcome, ScriptAt};
use crate::behavior_ui::prepare_start_target;
use crate::console::Location;
use crate::scene_editor::project_startup::{Observation, ProjectDirectory};
use crate::scene_editor::script_assets::ProjectSources;
use crate::scene_editor::PlayAddressed;
use crate::strings::Text;
use rot_behavior::play_test::{
    inspect_play_tests, run_play_test, PlayTestAssets, PlayTestReport, PlayTestStart,
    PlayTestStatus, StartButton,
};
use rot_behavior::SceneSession;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

const FOLDER: &str = "Tests";
const MAX_FILES: usize = 256;
const MAX_FILE_BYTES: u64 = 256 * 1024;

/// How one test ended, or why a file has no test to run.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct TestResult {
    /// The test file, such as `Tests/doors.lua`.
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test: Option<String>,
    /// The scene the test starts in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    pub status: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    /// The line of the test file it ended at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual: Option<String>,
    /// The game script and line of a script error in the game.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<ScriptAt>,
    /// What the test printed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<String>,
}

impl TestResult {
    fn new(file: &str, test: Option<&str>, scene: Option<&str>, status: Outcome) -> Self {
        Self {
            file: file.to_owned(),
            test: test.map(str::to_owned),
            scene: scene.map(str::to_owned),
            status,
            tick: None,
            line: None,
            message: None,
            expected: None,
            actual: None,
            script: None,
            output: Vec::new(),
        }
    }

    /// A row that says why something in `file` did not run.
    fn not_run(
        file: &str,
        test: Option<&str>,
        scene: Option<&str>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            message: Some(message.into()),
            ..Self::new(file, test, scene, Outcome::Failed)
        }
    }

    /// Where the test ended in its file; the first line of a file that was
    /// not run.
    pub(super) fn file_location(&self) -> Option<Location> {
        self.file.ends_with(".lua").then(|| Location {
            path: self.file.clone(),
            line: self.line.unwrap_or(1),
            asset: None,
        })
    }

    /// Where a failure opens: the game script that went wrong, or the test.
    pub(super) fn location(&self) -> Option<Location> {
        let script = self.script.as_ref().and_then(ScriptAt::location);
        script.or_else(|| self.file_location())
    }

    /// The file and test, without the line.
    pub(super) fn name(&self) -> String {
        match &self.test {
            Some(test) => format!("{} · {test}", self.file),
            None => self.file.clone(),
        }
    }

    /// Where and why it did not pass, on one line.
    pub(super) fn detail(&self) -> String {
        let mut parts = Vec::new();
        if let Some(tick) = self.tick {
            let label = Text::ComponentPlayTick.plain().to_lowercase();
            parts.push(format!("{label} {tick}"));
        }
        let message = self.message.as_deref().and_then(|text| text.lines().next());
        match (&self.script, message) {
            (Some(script), Some(text)) if !text.contains(&script.text()) => {
                parts.push(format!("{}: {text}", script.text()));
            }
            (_, Some(text)) => parts.push(text.to_owned()),
            _ => {}
        }
        parts.join(" · ")
    }

    /// The file with the line it ended at, the test and what went wrong.
    pub(super) fn description(&self) -> String {
        let mut text = self.file.clone();
        if let Some(line) = self.line {
            text.push_str(&format!(":{line}"));
        }
        if let Some(test) = &self.test {
            text.push_str(&format!(" · {test}"));
        }
        let detail = self.detail();
        if self.status != Outcome::Passed && !detail.is_empty() {
            text.push_str(&format!(" · {detail}"));
        }
        text
    }

    /// The test's lines in the command-line report: its result, then what it
    /// printed.
    pub(super) fn lines(&self) -> String {
        let mut text = format!("{:<13} {}\n", self.status.label(), self.description());
        for line in self.output.iter().flat_map(|output| output.lines()) {
            text.push_str(&format!("{:<13} {line}\n", ""));
        }
        text
    }
}

/// One row of the run: a test to play, or a finding that needs no game.
enum Planned {
    Test { file: usize, name: String },
    Finding(Box<TestResult>),
}

struct File {
    path: String,
    source: String,
    scene: String,
}

/// The tests of a run, read before anything is copied.
#[derive(Default)]
pub(super) struct Plan {
    files: Vec<File>,
    rows: Vec<Planned>,
    /// Files a run of one scene could not place.
    pub(super) warnings: Vec<String>,
}

impl Plan {
    /// Read `Tests/*.lua` of the project at `root`. `scenes` are the project's
    /// scene files; with `only`, tests of other scenes are left out. A cancel
    /// stops the file being read and leaves out the rest.
    pub(super) fn read(
        root: &Path,
        scenes: &[String],
        only: Option<&str>,
        cancel: &Arc<AtomicBool>,
    ) -> Self {
        let mut plan = Self::default();
        let folder = root.join(FOLDER);
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return plan,
            Err(error) => {
                plan.unread(FOLDER, None, error.to_string(), only);
                return plan;
            }
        };
        let mut files: Vec<_> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                let metadata = entry.path().symlink_metadata().ok()?;
                (file.ends_with(".lua") && metadata.is_file()).then_some((file, metadata.len()))
            })
            .collect();
        files.sort();
        let more = files.len() > MAX_FILES;
        files.truncate(MAX_FILES);
        for (file, length) in files {
            if cancel.load(Ordering::Acquire) {
                return Self::default();
            }
            let path = format!("{FOLDER}/{file}");
            if length > MAX_FILE_BYTES {
                plan.unread(&path, None, Text::PlayTestsTooLarge.plain(), only);
                continue;
            }
            let source = match std::fs::read_to_string(folder.join(&file)) {
                Ok(source) => source,
                Err(error) => {
                    plan.unread(&path, None, error.to_string(), only);
                    continue;
                }
            };
            match inspect_play_tests(&path, &source, cancel) {
                Ok(declared) => plan.add(path, source, declared, scenes, only),
                Err(error) => plan.unread(&path, error.line, error.message, only),
            }
        }
        if more {
            plan.unread(FOLDER, None, Text::PlayTestsTooMany.plain(), only);
        }
        plan
    }

    /// A file that cannot be read fails a whole run. A run of one scene cannot
    /// tell whether the file belongs to it, so there it is a warning.
    fn unread(
        &mut self,
        file: &str,
        line: Option<u32>,
        message: impl Into<String>,
        only: Option<&str>,
    ) {
        let mut row = TestResult::not_run(file, None, None, message);
        row.line = line;
        if only.is_some() {
            self.warnings.push(row.description());
        } else {
            row.status = Outcome::ScriptError;
            self.rows.push(Planned::Finding(Box::new(row)));
        }
    }

    fn add(
        &mut self,
        path: String,
        source: String,
        declared: rot_behavior::play_test::PlayTestFile,
        scenes: &[String],
        only: Option<&str>,
    ) {
        let scene = declared.scene;
        if only.is_some_and(|only| only != scene) {
            return;
        }
        let finding = |test: Option<&str>, message: String| {
            let row = TestResult::not_run(&path, test, Some(&scene), message);
            Planned::Finding(Box::new(row))
        };
        let mut rows: Vec<_> = declared
            .problems
            .into_iter()
            .map(|problem| finding(None, problem))
            .collect();
        if rows.is_empty() && declared.tests.is_empty() {
            let message = Text::PlayTestsNone.plain().to_owned();
            rows.push(finding(None, message));
        }
        let known = scenes.contains(&scene);
        rows.extend(declared.tests.into_iter().map(|name| {
            if known {
                let file = self.files.len();
                return Planned::Test { file, name };
            }
            let message = Text::PlayTestsNoScene.plain().replace("{scene}", &scene);
            finding(Some(&name), message)
        }));
        self.rows.extend(rows);
        self.files.push(File {
            path,
            source,
            scene,
        });
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether a test needs the scratch copy.
    pub(super) fn plays(&self) -> bool {
        self.rows
            .iter()
            .any(|row| matches!(row, Planned::Test { .. }))
    }

    /// Copy what Play reads besides the checks' files: every scene the tests
    /// start or the game can load, and the language tables. A file that
    /// cannot be copied is reported by the test that needs it. A cancelled
    /// run copies no more of them.
    pub(super) fn copy_files(
        &self,
        project: &ProjectDirectory,
        target: &Path,
        cancelled: Cancelled<'_>,
    ) {
        let mut files: BTreeSet<String> =
            self.files.iter().map(|file| file.scene.clone()).collect();
        let listed = project
            .observe()
            .and_then(|observed| observed.play_scene_list());
        files.extend(listed.into_iter().flatten().map(|(file, _)| file));
        // The Start Button's scenes need not be in Scenes in Build.
        if let Ok(observed) = project.observe() {
            let first = observed.choice().ok().flatten().map(|(file, _)| file);
            let start = observed.transition_value().map(|(_, file, _)| file);
            files.extend(first.into_iter().chain(start).map(str::to_owned));
        }
        files.extend(["strings.csv".to_owned(), "localized-assets.csv".to_owned()]);
        for file in files {
            if cancelled() {
                return;
            }
            let (from, to) = (project.root().join(&file), target.join(&file));
            if !to.exists() && std::fs::symlink_metadata(&from).is_ok_and(|meta| meta.is_file()) {
                let _ = copy_file(&from, &to, cancelled);
            }
        }
    }

    /// The name of row `index` for the progress line.
    pub(super) fn label(&self, index: usize) -> String {
        match &self.rows[index] {
            Planned::Test { file, name } => format!("{} · {name}", self.files[*file].path),
            Planned::Finding(row) => row.name(),
        }
    }

    /// Play row `index`.
    pub(super) fn run(
        &self,
        index: usize,
        stage: Option<&mut Stage<'_>>,
        cancel: &Arc<AtomicBool>,
    ) -> TestResult {
        let (file, name) = match &self.rows[index] {
            Planned::Test { file, name } => (&self.files[*file], name),
            Planned::Finding(row) => return (**row).clone(),
        };
        let stage = stage.expect("a run with a test has a scratch copy");
        let session = match stage.session(&file.scene) {
            Ok(session) => session,
            Err(error) => {
                return TestResult::not_run(&file.path, Some(name), Some(&file.scene), error)
            }
        };
        let (scene, assets) = match stage.prepare(&file.scene, true) {
            Ok(ready) => ready,
            Err(error) => {
                let message = format!("Couldn't open {}. {error}", file.scene);
                return TestResult::not_run(&file.path, Some(name), Some(&file.scene), message);
            }
        };
        let start_button = stage.start_button();
        let addressed = stage.addressed.as_ref();
        let addressed = addressed.map(|all| Arc::clone(&all.assets));
        let start = PlayTestStart {
            scene,
            assets,
            session,
            addressed,
            start_button: start_button.clone(),
            tick_nanos: rot_behavior::DEFAULT_FIXED_TICK.as_nanos() as u64,
        };
        let destination = start_button.and_then(|button| button.destination.ok());
        let mut load = |file: &str| {
            let route = destination.as_deref() == Some(file);
            stage.prepare(file, route)
        };
        let report = run_play_test(&file.path, &file.source, name, &start, &mut load, cancel);
        stage.result(file, report)
    }
}

/// The scratch copy as Play sees it. Scenes stay prepared for later tests.
pub(super) struct Stage<'a> {
    folder: &'a Path,
    project: &'a ProjectDirectory,
    assets: &'a rot_assets::AssetStore,
    settings: Option<Result<Settings, String>>,
    /// What scripts can load by address, read with the first scene.
    addressed: Option<PlayAddressed>,
    ready: BTreeMap<String, Ready>,
}

struct Settings {
    actions: rot_scene::input::ActionMap,
    scenes: Vec<(String, String)>,
    start_button: Option<StartButton>,
    /// What the tests go on without.
    warnings: Vec<String>,
    /// A session whose current scene is still to be set.
    session: Box<dyn Fn(String) -> SceneSession>,
}

struct Ready {
    scene: Arc<ComponentScene>,
    assets: PlayTestAssets,
    sources: ProjectSources,
}

impl<'a> Stage<'a> {
    pub(super) fn new(
        folder: &'a Path,
        project: &'a ProjectDirectory,
        assets: &'a rot_assets::AssetStore,
    ) -> Self {
        Self {
            folder,
            project,
            assets,
            settings: None,
            addressed: None,
            ready: BTreeMap::new(),
        }
    }

    fn settings(&mut self) -> Result<&Settings, String> {
        self.settings
            .get_or_insert_with(|| settings(&self.project.observe()?, self.folder))
            .as_ref()
            .map_err(Clone::clone)
    }

    fn session(&mut self, file: &str) -> Result<SceneSession, String> {
        Ok((self.settings()?.session)(file.to_owned()))
    }

    fn start_button(&mut self) -> Option<StartButton> {
        self.settings().ok()?.start_button.clone()
    }

    /// Settings the tests of this run went on without.
    pub(super) fn warnings(&self) -> &[String] {
        match &self.settings {
            Some(Ok(settings)) => &settings.warnings,
            _ => &[],
        }
    }

    /// A scene as Play prepares it. A test or the Start Button may `start` a
    /// scene that is not in Scenes in Build, as in Play; a game cannot load
    /// one.
    fn prepare(
        &mut self,
        file: &str,
        start: bool,
    ) -> Result<(Arc<ComponentScene>, PlayTestAssets), String> {
        let settings = self.settings()?;
        let actions = settings.actions.clone();
        let mut listed = settings.scenes.iter();
        let id = listed
            .find(|(name, _)| name == file)
            .map(|(_, id)| id.clone());
        if !start && id.is_none() {
            return Err(format!("{file} is not in Scenes in Build."));
        }
        if !self.ready.contains_key(file) {
            let session = ComponentSession::open(self.folder.join(file))
                .map_err(|error| error.to_string())?;
            let scene = session.scene();
            if id.is_some_and(|id| id != scene.id) {
                return Err(Text::PlayTestsSceneReplaced.plain().into());
            }
            let (target, mut sources) =
                prepare_start_target(scene, &[], &actions, Some(self.assets))?;
            if self.ready.is_empty() {
                self.addressed = PlayAddressed::capture(self.assets)?;
            }
            let mut sounds = target.sounds;
            if let Some(all) = &self.addressed {
                for (id, sound) in &all.sounds {
                    sounds.entry(id.clone()).or_insert_with(|| sound.clone());
                }
                for (key, source) in &all.sources {
                    let source = || source.clone();
                    sources.entry(key.clone()).or_insert_with(source);
                }
            }
            let assets = PlayTestAssets {
                clips: target.clips,
                meshes: target.meshes,
                sound_durations: rot_app::audio::sound_durations(&sounds),
                sound_beats: rot_app::audio::sound_beats(&sounds),
            };
            let ready = Ready {
                scene: Arc::new(*target.runtime.into_scene()),
                assets,
                sources,
            };
            self.ready.insert(file.to_owned(), ready);
        }
        let ready = &self.ready[file];
        Ok((Arc::clone(&ready.scene), ready.assets.clone()))
    }

    fn result(&self, file: &File, report: PlayTestReport) -> TestResult {
        let status = match report.status {
            PlayTestStatus::Passed => Outcome::Passed,
            PlayTestStatus::Failed => Outcome::Failed,
            PlayTestStatus::ScriptError => Outcome::ScriptError,
            PlayTestStatus::TimedOut => Outcome::TimedOut,
            PlayTestStatus::Cancelled => Outcome::Cancelled,
        };
        let mut result = TestResult::new(&file.path, Some(&report.name), Some(&file.scene), status);
        result.tick = Some(report.tick);
        result.line = report.line;
        result.message = report.message;
        result.expected = report.expected;
        result.actual = report.actual;
        result.output = report.output;
        result.script = report.script.map(|script| {
            let id = &script.source_id;
            let scene = script.scene_file.as_deref().unwrap_or(&file.scene);
            let ready = self.ready.get(scene);
            let Some(source) = ready.and_then(|ready| ready.sources.get(id)) else {
                return ScriptAt {
                    file: script.source_id,
                    line: script.line,
                    asset: None,
                };
            };
            // The error names the prepared source, such as `file-lua-1`.
            if let Some(message) = &mut result.message {
                for from in [format!("rot/{id}:"), format!("{id}:")] {
                    *message = message.replace(&from, &format!("{}:", source.source));
                }
            }
            ScriptAt {
                file: source.source.clone(),
                line: script.line,
                asset: Some((source.asset_id.clone(), source.accepted_hash.clone())),
            }
        });
        result
    }
}

/// What Play takes from the project's settings, with the scenes of the Default
/// configuration, as every run of `--test` does. Languages and time do not
/// follow this computer's, so a test ends the same everywhere, and nothing is
/// saved.
fn settings(observed: &Observation, folder: &Path) -> Result<Settings, String> {
    let scenes = observed.play_scene_list()?;
    let audio = observed.audio_settings()?;
    let physics = Arc::new(observed.physics_settings()?);
    let gamepad_labels = observed.input_settings()?.gamepad_labels;
    let variables = observed.game_variables()?;
    let shader_values = observed.shader_values()?;
    let player = observed.player_window()?.clone();
    // As Play, go on without a table that cannot be read.
    let mut warnings = Vec::new();
    let mut without = |error: String| {
        let text = Text::PlayTestsWithoutTable.plain();
        warnings.push(text.replace("{error}", &error));
        None
    };
    let strings = observed.string_table().unwrap_or_else(&mut without);
    let strings = strings.map(|(_, table)| table);
    let language_assets = observed.language_assets().unwrap_or_else(|error| {
        without(error);
        None
    });
    let language_assets = language_assets.map(|(_, table)| table);
    let entries = scenes.clone();
    let session = move |file| {
        let mut session = SceneSession::new(entries.clone(), file)
            .with_game_variables(&variables)
            .with_shader_values(&shader_values)
            .with_quality(player.quality_settings())
            .with_audio_settings(audio.clone())
            .with_shared_physics_settings(Arc::clone(&physics))
            .with_gamepad_labels(gamepad_labels);
        if let Some(assets) = &language_assets {
            session = session.with_language_assets(Arc::clone(assets));
        }
        if let Some(table) = &strings {
            session = session
                .with_string_table(Arc::clone(table))
                .with_localization(&player.localization, &table.languages, Arc::default());
        }
        session
    };
    Ok(Settings {
        actions: observed.input_actions()?,
        scenes,
        start_button: start_button(observed, folder),
        warnings,
        session: Box::new(session),
    })
}

/// The Start Button of Project Settings, when the project has one.
fn start_button(observed: &Observation, folder: &Path) -> Option<StartButton> {
    observed.transition_value()?;
    let (scene, _) = observed.choice().ok()??;
    let saved = {
        let session = ComponentSession::open(folder.join(scene)).ok()?;
        session.scene().clone()
    };
    let (action, file, target) = observed.active_transition(Path::new(scene), &saved)?;
    Some(StartButton {
        scene: scene.to_owned(),
        action,
        destination: target.map(|_| file),
    })
}

#[cfg(test)]
#[path = "play_tests_tests.rs"]
mod tests;
