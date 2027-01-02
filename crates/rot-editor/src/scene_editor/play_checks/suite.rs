//! Run the saved Play Check of every scene in a project, then its play tests
//! (`suite/play_tests.rs`), one after another on one worker thread, for the Play Checks dialog's Run All and for
//! `rot-editor --test`. Each check runs through the same `execute` as the
//! open scene's Run Saved Check, on a fresh Engine.
//!
//! The project is read from disk, never written: the scenes, settings and
//! `Assets` folder are copied to a private scratch folder first, because
//! opening a scene or the asset catalog takes lock files and refreshes the
//! catalog and import cache in the folder it opens.
use super::{execute, read_case, state_label, Completion, Snapshot, Work};
use crate::console::Location;
use crate::scene_editor::project_startup::ProjectDirectory;
use crate::strings::Text;
use crate::ui_kit::{self as kit, tokens::*};
use eframe::egui;
use rot_behavior::play_check::{self as check, Comparison, Expectation, Report, Selection};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
    Arc,
};

mod play_tests;
use play_tests::{Plan, Stage, TestResult};

/// The exit code for a project, its scenes or its assets that cannot be read.
pub(crate) const EXIT_UNREADABLE: u8 = 3;
/// The part of a file copied between two looks at a cancel.
const COPY_PART: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    Passed,
    Failed,
    ScriptError,
    Stale,
    Invalid,
    TimedOut,
    Cancelled,
    NoCheck,
}

impl Outcome {
    /// Stale counts as a failure; a scene without a check does not.
    pub(crate) fn is_failure(self) -> bool {
        !matches!(self, Self::Passed | Self::NoCheck | Self::Cancelled)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Passed => Text::PlayChecksOutcomePassed,
            Self::Failed => Text::PlayChecksOutcomeFailed,
            Self::ScriptError => Text::PlayChecksOutcomeScriptError,
            Self::Stale => Text::PlayChecksOutcomeStale,
            Self::Invalid => Text::PlayChecksOutcomeInvalid,
            Self::TimedOut => Text::PlayChecksOutcomeTimedOut,
            Self::Cancelled => Text::PlayChecksOutcomeCancelled,
            Self::NoCheck => Text::PlayChecksOutcomeNoCheck,
        }
        .plain()
    }

    fn from_refusal(status: &str) -> Self {
        match status {
            "stale" => Self::Stale,
            "cancelled" => Self::Cancelled,
            _ => Self::Invalid,
        }
    }
}

/// One failed expectation, as the dialog's result rows show it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Failure {
    pub assertion: usize,
    pub selection: String,
    pub expected: String,
    pub actual: String,
    /// The tick the assertion was evaluated at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    /// The named object's world position, for an assertion on an object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world_position: Option<[f64; 3]>,
}

impl Failure {
    pub(crate) fn text(&self) -> String {
        let mut text = format!(
            "{} {} · {}: {} {}, {} {}",
            Text::PlayChecksAssertion.plain(),
            self.assertion,
            self.selection,
            Text::Expected.plain().to_lowercase(),
            self.expected,
            Text::PlayCheckActual.plain().to_lowercase(),
            self.actual
        );
        for (label, value) in self.where_seen() {
            text.push_str(&format!(", {} {value}", label.plain().to_lowercase()));
        }
        text
    }

    /// The tick and world position rows a failure adds, as label and value.
    pub(crate) fn where_seen(&self) -> Vec<(Text, String)> {
        let tick = self
            .tick
            .map(|tick| (Text::ComponentPlayTick, tick.to_string()));
        let position = self.world_position.map(|position| {
            let value = state_label(&rot_scene::StateValue::Vec3(position));
            (Text::PlayCheckWorldPosition, value)
        });
        tick.into_iter().chain(position).collect()
    }
}

/// The script file and line of a script error.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ScriptAt {
    pub file: String,
    pub line: Option<u32>,
    /// The asset ID and accepted hash, so the Console can open the file.
    #[serde(skip)]
    pub asset: Option<(String, String)>,
}

impl ScriptAt {
    /// Where the Console opens it; none without a line.
    fn location(&self) -> Option<Location> {
        Some(Location {
            path: self.file.clone(),
            line: self.line?,
            asset: self.asset.clone(),
        })
    }

    fn text(&self) -> String {
        match self.line {
            Some(line) => format!("{}:{line}", self.file),
            None => self.file.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SceneResult {
    pub scene: String,
    pub status: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_tick: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failures: Vec<Failure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<ScriptAt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
    /// The check's full report, when it ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<Report>,
}

impl SceneResult {
    fn new(scene: &str, status: Outcome) -> Self {
        Self {
            scene: scene.to_owned(),
            status,
            check: None,
            completed_tick: None,
            failures: Vec::new(),
            script: None,
            diagnostic: None,
            report: None,
        }
    }

    /// What went wrong, on one line: the failed expectations, the script
    /// location and message, or the diagnostic.
    pub(crate) fn detail(&self) -> String {
        if !self.failures.is_empty() {
            return self
                .failures
                .iter()
                .map(Failure::text)
                .collect::<Vec<_>>()
                .join("; ");
        }
        let diagnostic = self
            .diagnostic
            .as_deref()
            .and_then(|text| text.lines().next())
            .unwrap_or_default();
        match &self.script {
            Some(script) if !diagnostic.starts_with(&script.text()) => {
                format!("{}: {diagnostic}", script.text())
            }
            _ => diagnostic.to_owned(),
        }
    }

    /// The scene's line in the command-line report and the Console.
    pub(crate) fn line(&self) -> String {
        format!("{:<13} {}", self.status.label(), self.description())
    }

    /// The scene, its check and what went wrong, without the status.
    fn description(&self) -> String {
        let mut line = self.scene.clone();
        if let Some(check) = &self.check {
            line.push_str(&format!(" · {check}"));
        }
        let detail = self.detail();
        if self.status != Outcome::Passed && !detail.is_empty() {
            line.push_str(&format!(" · {detail}"));
        }
        line
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Suite {
    pub project: String,
    /// Scenes selected for the run; fewer are listed when it was cancelled.
    pub total: usize,
    pub scenes: Vec<SceneResult>,
    pub cancelled: bool,
    /// The tests of `Tests/`, one row each.
    pub tests: Vec<TestResult>,
    /// Tests selected for the run.
    #[serde(skip)]
    total_tests: usize,
    /// The part of `warnings` that is about the tests, for the Console.
    #[serde(skip)]
    test_warnings: Vec<String>,
    /// Asset import problems found while loading the project, and what the
    /// tests went on without.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl Suite {
    pub(crate) fn count(&self, matches: impl Fn(Outcome) -> bool) -> usize {
        self.scenes
            .iter()
            .filter(|scene| matches(scene.status))
            .count()
    }

    /// [`Self::count`], for the tests.
    fn count_tests(&self, matches: impl Fn(Outcome) -> bool) -> usize {
        self.tests
            .iter()
            .filter(|test| matches(test.status))
            .count()
    }

    fn count_all(&self, matches: impl Fn(Outcome) -> bool + Copy) -> usize {
        self.count(matches) + self.count_tests(matches)
    }

    pub(crate) fn failed(&self) -> bool {
        self.count_all(Outcome::is_failure) > 0
    }

    pub(crate) fn summary(&self) -> String {
        let mut summary = Text::PlayChecksSuiteSummary
            .plain()
            .replace(
                "{passed}",
                &self.count_all(|o| o == Outcome::Passed).to_string(),
            )
            .replace("{failed}", &self.count_all(Outcome::is_failure).to_string())
            .replace("{none}", &self.count(|o| o == Outcome::NoCheck).to_string());
        if self.cancelled {
            summary.push_str(" · ");
            summary.push_str(
                &if self.total_tests == 0 {
                    Text::PlayChecksSuiteCancelled
                } else {
                    Text::PlayChecksSuiteCancelledTests
                }
                .plain()
                .replace(
                    "{done}",
                    &self.count_all(|o| o != Outcome::Cancelled).to_string(),
                )
                .replace("{total}", &(self.total + self.total_tests).to_string()),
            );
        }
        summary
    }

    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        for scene in &self.scenes {
            text.push_str(&scene.line());
            text.push('\n');
        }
        for test in &self.tests {
            text.push_str(&test.lines());
        }
        text.push_str(&self.summary());
        text.push('\n');
        text
    }

    pub(crate) fn json(&self) -> Value {
        let mut value = json!(self);
        value["summary"] = json!({
            "scenes": self.scenes.len(),
            "passed": self.count(|o| o == Outcome::Passed),
            "failed": self.count(Outcome::is_failure),
            "no_check": self.count(|o| o == Outcome::NoCheck),
        });
        if !self.tests.is_empty() {
            value["summary"]["tests"] = json!({
                "passed": self.count_tests(|o| o == Outcome::Passed),
                "failed": self.count_tests(Outcome::is_failure),
            });
        }
        value
    }

    /// Console rows: an Error for each failure, with its script location
    /// when there is one, what tests printed, then one summary line.
    pub(crate) fn console_entries(&self) -> Vec<crate::console::Entry> {
        use crate::console::{Entry, Level};
        let source = Text::PlayChecks.plain();
        let row = |level, text, location| Entry {
            level,
            source,
            text,
            location,
            fault: None,
            show_in_status: level == Level::Error,
            repeats: 1,
        };
        let failure = |status: Outcome, description: String, location| {
            let text = format!("{}: {description}", status.label());
            row(Level::Error, text, location)
        };
        let mut entries: Vec<_> = self
            .scenes
            .iter()
            .filter(|scene| scene.status.is_failure())
            .map(|scene| {
                let location = scene.script.as_ref().and_then(ScriptAt::location);
                failure(scene.status, scene.description(), location)
            })
            .collect();
        let warnings = self.test_warnings.iter().cloned();
        entries.extend(warnings.map(|text| row(Level::Warning, text, None)));
        for test in &self.tests {
            let name = test.name();
            let printed = test.output.iter();
            entries.extend(printed.map(|line| row(Level::Info, format!("{name}: {line}"), None)));
            if test.status.is_failure() {
                entries.push(failure(test.status, test.description(), test.location()));
            }
        }
        entries.push(Entry {
            level: if self.failed() {
                Level::Error
            } else {
                Level::Info
            },
            source,
            text: format!("{}: {}", Text::PlayChecks.plain(), self.summary()),
            location: None,
            fault: None,
            show_in_status: true,
            repeats: 1,
        });
        entries
    }
}

/// Progress for the dialog and the command line's stderr.
pub(crate) enum Progress<'a> {
    Started {
        index: usize,
        total: usize,
        /// The scene file, or the test file with the test's name.
        name: &'a str,
    },
    Finished(Outcome),
}

/// Why a run could not start or load the project.
#[derive(Debug)]
pub(crate) struct SuiteError {
    pub exit: u8,
    pub message: String,
}

fn unreadable(message: impl ToString) -> SuiteError {
    SuiteError {
        exit: EXIT_UNREADABLE,
        message: message.to_string(),
    }
}

/// Run the saved Play Check of every scene in `project`, then the tests in its
/// `Tests` folder, or only those of the scene `only`. The
/// scratch copy is made in `scratch` (the system temporary folder when
/// `None`) and removed afterwards.
pub(crate) fn run_project(
    project: &Path,
    only: Option<&str>,
    scratch: Option<&Path>,
    cancel: &Arc<AtomicBool>,
    mut progress: impl FnMut(Progress<'_>),
) -> Result<Suite, SuiteError> {
    let directory = ProjectDirectory::capture(project)
        .map_err(|error| unreadable(format!("{}: {error}", project.display())))?;
    let root = directory.root().to_owned();
    let mut scenes: Vec<String> = directory
        .scene_rows("", cancel)
        .map_err(|error| unreadable(format!("{}: {error}", root.display())))?
        .into_iter()
        .map(|row| row.filename)
        .collect();
    let plan = Plan::read(&root, &scenes, only, cancel);
    if let Some(only) = only {
        scenes.retain(|scene| scene == only);
        if scenes.is_empty() {
            return Err(unreadable(format!(
                "{} has no scene named {only}",
                root.display()
            )));
        }
    }
    let mut suite = Suite {
        project: root.display().to_string(),
        total: scenes.len(),
        scenes: Vec::new(),
        cancelled: cancel.load(Ordering::Acquire),
        tests: Vec::new(),
        total_tests: plan.len(),
        test_warnings: Vec::new(),
        warnings: Vec::new(),
    };
    if suite.cancelled {
        return Ok(suite);
    }
    let has_check = |scene: &str| {
        std::fs::symlink_metadata(check::sidecar_path(&root.join(scene)))
            .is_ok_and(|meta| meta.is_file())
    };
    let checked: BTreeSet<&String> = scenes.iter().filter(|scene| has_check(scene)).collect();
    let mut loaded = None;
    if !checked.is_empty() || plan.plays() {
        let folder = match scratch {
            Some(parent) => tempfile::Builder::new()
                .prefix("rot-play-checks-")
                .tempdir_in(parent),
            None => tempfile::Builder::new()
                .prefix("rot-play-checks-")
                .tempdir(),
        }
        .map_err(|error| unreadable(format!("Couldn't make a scratch folder: {error}")))?;
        let cancelled = || cancel.load(Ordering::Acquire);
        if !fill_scratch(&directory, folder.path(), &checked, &plan, &cancelled)? {
            suite.cancelled = true;
            return Ok(suite);
        }
        let mut store = rot_assets::AssetStore::open(folder.path())
            .map_err(|error| unreadable(format!("Assets: {error}")))?;
        suite.warnings =
            store.update_project_files(&Default::default(), || !cancel.load(Ordering::Acquire));
        let copy = ProjectDirectory::capture(folder.path()).map_err(unreadable)?;
        let accepted = Arc::new(store.play_snapshot());
        loaded = Some((folder, store, copy, accepted));
    }
    suite.warnings.extend(plan.warnings.iter().cloned());
    let total = scenes.len() + plan.len();
    for (index, scene) in scenes.iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            suite.cancelled = true;
            break;
        }
        progress(Progress::Started {
            index,
            total,
            name: scene,
        });
        let result = match &loaded {
            Some((folder, store, copy, accepted)) if checked.contains(scene) => {
                run_scene(folder.path(), scene, store, copy, accepted, cancel)
            }
            _ => SceneResult::new(scene, Outcome::NoCheck),
        };
        progress(Progress::Finished(result.status));
        if result.status == Outcome::Cancelled {
            suite.cancelled = true;
        }
        suite.scenes.push(result);
        if suite.cancelled {
            break;
        }
    }
    let mut stage = loaded
        .as_ref()
        .map(|(folder, _, copy, accepted)| Stage::new(folder.path(), copy, (**accepted).as_ref()));
    for index in 0..plan.len() {
        if suite.cancelled || cancel.load(Ordering::Acquire) {
            suite.cancelled = true;
            break;
        }
        progress(Progress::Started {
            index: scenes.len() + index,
            total,
            name: &plan.label(index),
        });
        let result = plan.run(index, stage.as_mut(), cancel);
        progress(Progress::Finished(result.status));
        suite.cancelled = result.status == Outcome::Cancelled;
        suite.tests.push(result);
    }
    if let Some(stage) = &stage {
        suite.test_warnings = stage.warnings().to_vec();
        suite.warnings.extend_from_slice(stage.warnings());
    }
    Ok(suite)
}

/// Whether the run was cancelled, asked again and again while files are copied.
type Cancelled<'a> = &'a dyn Fn() -> bool;

/// Copy what the run reads. `false` when it was cancelled on the way.
fn fill_scratch(
    project: &ProjectDirectory,
    target: &Path,
    checked: &BTreeSet<&String>,
    plan: &Plan,
    cancelled: Cancelled<'_>,
) -> Result<bool, SuiteError> {
    let root = project.root();
    if let Err(error) = copy_project(root, target, checked, cancelled) {
        if cancelled() {
            return Ok(false);
        }
        let message = format!("Couldn't copy {}: {error}", root.display());
        return Err(unreadable(message));
    }
    copy_declared_destinations(project, target, checked, cancelled)
        .map_err(|error| unreadable(format!("Couldn't copy a check destination: {error}")))?;
    if plan.plays() {
        plan.copy_files(project, target, cancelled);
    }
    Ok(!cancelled())
}

/// Copy what a check reads: settings, the asset catalog with its import cache
/// and accepted model generations, the checked scenes with their checks, and
/// the `Assets` folder.
fn copy_project(
    root: &Path,
    target: &Path,
    scenes: &BTreeSet<&String>,
    cancelled: Cancelled<'_>,
) -> std::io::Result<()> {
    let mut files = vec![
        ".rot-project.json".to_owned(),
        ".rot-assets.json".to_owned(),
    ];
    for scene in scenes {
        files.push((*scene).clone());
        if let Some(name) = check::sidecar_path(Path::new(scene.as_str())).file_name() {
            files.push(name.to_string_lossy().into_owned());
        }
    }
    for file in files {
        let source = root.join(&file);
        if std::fs::symlink_metadata(&source).is_ok_and(|meta| meta.is_file()) {
            copy_file(&source, &target.join(&file), cancelled)?;
        }
    }
    // The catalog names accepted model generations in `.rot-models`.
    for folder in ["Assets", ".rot-cache", ".rot-models", ".rot-behaviors"] {
        let source = root.join(folder);
        if std::fs::symlink_metadata(&source).is_ok_and(|meta| meta.is_dir()) {
            copy_tree(&source, &target.join(folder), cancelled)?;
        }
    }
    Ok(())
}

fn copy_tree(source: &Path, target: &Path, cancelled: Cancelled<'_>) -> std::io::Result<()> {
    std::fs::create_dir(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let destination = target.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &destination, cancelled)?;
        } else if kind.is_file() {
            copy_file(&entry.path(), &destination, cancelled)?;
        }
    }
    Ok(())
}

/// Copy one file, asking `cancelled` before each part of it. A cancel is an
/// error here; `fill_scratch` tells it apart.
fn copy_file(source: &Path, target: &Path, cancelled: Cancelled<'_>) -> std::io::Result<()> {
    use std::io::Read;
    let mut from = std::fs::File::open(source)?;
    let mut to = std::fs::File::create(target)?;
    loop {
        if cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        // `io::copy` lets the system copy between two files.
        if std::io::copy(&mut from.by_ref().take(COPY_PART), &mut to)? < COPY_PART {
            return Ok(());
        }
    }
}

/// Stops without an error when the run was cancelled.
fn copy_declared_destinations(
    project: &ProjectDirectory,
    target: &Path,
    checked: &BTreeSet<&String>,
    cancelled: Cancelled<'_>,
) -> std::io::Result<()> {
    let targets: Vec<_> = checked
        .iter()
        .filter_map(|scene| {
            let path = check::sidecar_path(&target.join(scene));
            let case = check::PlayCheck::decode(&read_case(&path).ok()?).ok()?;
            case.scene_load
        })
        .collect();
    if targets.is_empty() {
        return Ok(());
    }
    let Ok(observed) = project.observe() else {
        return Ok(());
    };
    let Ok(scenes) = observed.play_scene_list() else {
        return Ok(());
    };
    for load in targets {
        if cancelled() {
            break;
        }
        let destination = target.join(&load.file);
        if destination.exists()
            || !scenes
                .iter()
                .any(|(file, id)| file == &load.file && id == &load.scene_id)
        {
            continue;
        }
        // Let the individual case report a missing or unreadable destination.
        if let Ok(Some(bytes)) = observed.read_scene_bytes(&load.file) {
            std::fs::write(destination, bytes)?;
        }
    }
    Ok(())
}

fn run_scene(
    folder: &Path,
    scene: &str,
    store: &rot_assets::AssetStore,
    project: &ProjectDirectory,
    accepted: &Arc<rot_assets::PlayAssetSnapshot>,
    cancel: &Arc<AtomicBool>,
) -> SceneResult {
    let path = folder.join(scene);
    let session = match rot_scene::component_scene::ComponentSession::open(&path) {
        Ok(session) => session,
        Err(error) => {
            let mut result = SceneResult::new(scene, Outcome::Invalid);
            result.diagnostic = Some(format!("Couldn't open {scene}. {error}"));
            return result;
        }
    };
    let Some(saved) = session.saved_pin() else {
        let mut result = SceneResult::new(scene, Outcome::Invalid);
        result.diagnostic = Some(format!("Couldn't open {scene}."));
        return result;
    };
    let snapshot = Snapshot {
        saved,
        path,
        assets: Some(Arc::clone(accepted)),
        project: Ok(project.clone()),
    };
    match execute(snapshot, Work::Run, cancel.clone()) {
        Ok(Completion::Ran(report)) => from_report(scene, report, store, &session),
        Ok(Completion::SceneChanged(diagnostic)) => {
            let mut result = SceneResult::new(scene, Outcome::Stale);
            result.diagnostic = Some(diagnostic);
            result
        }
        Ok(Completion::Refused { status, diagnostic }) => {
            let mut result = SceneResult::new(scene, Outcome::from_refusal(status));
            result.diagnostic = Some(diagnostic);
            result
        }
        Ok(_) => unreachable!("a run completes with a report or a refusal"),
        Err(diagnostic) => {
            let mut result = SceneResult::new(scene, Outcome::Invalid);
            result.diagnostic = Some(diagnostic);
            result
        }
    }
}

fn from_report(
    scene: &str,
    report: Report,
    store: &rot_assets::AssetStore,
    session: &rot_scene::component_scene::ComponentSession,
) -> SceneResult {
    let status = match report.status {
        check::Status::Passed => Outcome::Passed,
        check::Status::AssertionFailed => Outcome::Failed,
        check::Status::InvalidCase => Outcome::Invalid,
        check::Status::Stale => Outcome::Stale,
        check::Status::ScriptError => Outcome::ScriptError,
        check::Status::Cancelled => Outcome::Cancelled,
        check::Status::TimedOut => Outcome::TimedOut,
    };
    let mut result = SceneResult::new(scene, status);
    result.check = Some(report.name.clone());
    result.completed_tick = Some(report.completed_tick);
    result.failures = report
        .results
        .iter()
        .filter(|row| !row.passed)
        .map(|row| {
            let (selection, expected) = describe(&row.expectation);
            let mut actual = row
                .actual
                .as_ref()
                .map(state_label)
                .unwrap_or_else(|| Text::PlayChecksMissingValue.plain().into());
            if row.actual_truncated {
                actual.push('…');
            }
            Failure {
                assertion: row.index + 1,
                selection,
                expected,
                actual,
                tick: row.tick,
                world_position: row.world_position,
            }
        })
        .collect();
    if let Some(load) = report
        .scene_load
        .as_ref()
        .filter(|load| !load.passed && report.status == check::Status::AssertionFailed)
    {
        result.failures.push(Failure {
            assertion: report.results.len() + 1,
            selection: Text::PlayChecksSceneLoad.plain().into(),
            expected: load.expected.file.clone(),
            actual: load.actual.file.clone(),
            tick: Some(report.completed_tick),
            world_position: None,
        });
    }
    result.script = report.script.as_ref().map(|script| {
        let info = store.asset_info(&script.source_id);
        let file = info
            .map(|info| info.source.clone())
            .or_else(|| {
                let files = &session.scene().script_files;
                files.get(&script.source_id).map(|file| file.path.clone())
            })
            .unwrap_or_else(|| script.source_id.clone());
        ScriptAt {
            file,
            line: script.line,
            asset: info.and_then(|info| Some((info.id.clone(), info.hash.clone()?))),
        }
    });
    result.diagnostic.clone_from(&report.diagnostic);
    result.report = Some(report);
    result
}

/// The selection (with its object or field) and the expected value.
fn describe(expectation: &Expectation) -> (String, String) {
    let selection = match &expectation.select {
        Selection::Tick => Text::CompletedTick.plain().to_owned(),
        Selection::Translation { object_id } => {
            format!("{} {object_id}", Text::ObjectLocalTranslation.plain())
        }
        Selection::ObjectEnabled { object_id } => {
            format!("{} {object_id}", Text::ObjectEnabled.plain())
        }
        Selection::State { binding_id, field } => {
            format!("{} {binding_id}.{field}", Text::CreatorState.plain())
        }
    };
    let expected = match &expectation.comparison {
        Comparison::Equals {
            expected,
            tolerance,
        } => format!(
            "{}{}",
            state_label(expected),
            tolerance
                .map(|v| format!(" ({} {v})", Text::Tolerance.plain()))
                .unwrap_or_default()
        ),
        Comparison::Range { min, max } => format!("{min}–{max}"),
    };
    (selection, expected)
}

enum Message {
    Progress(usize, usize),
    Done(Result<Suite, String>),
}

struct SuiteJob {
    cancel: Arc<AtomicBool>,
    receiver: Receiver<Message>,
}

/// The dialog's Run All: one worker thread, its progress and the last result.
#[derive(Default)]
pub(in crate::scene_editor) struct SuiteRun {
    job: Option<SuiteJob>,
    progress: (usize, usize),
    result: Option<Result<Suite, String>>,
    /// A finished run whose Console rows are not written yet.
    unlogged: bool,
}

impl Drop for SuiteRun {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl SuiteRun {
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub(super) fn cancel(&self) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Release);
        }
    }

    pub(super) fn cancelling(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| job.cancel.load(Ordering::Acquire))
    }

    pub(super) fn start(&mut self, project: PathBuf, ctx: Option<egui::Context>) {
        if self.job.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let cancellation = cancel.clone();
        let (sender, receiver) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("rot-play-check-suite".into())
            .spawn(move || {
                let repaint = || {
                    if let Some(ctx) = &ctx {
                        ctx.request_repaint();
                    }
                };
                let result = run_project(&project, None, None, &cancellation, |step| {
                    if let Progress::Started { index, total, .. } = step {
                        let _ = sender.send(Message::Progress(index, total));
                        repaint();
                    }
                })
                .map_err(|error| error.message);
                let _ = sender.send(Message::Done(result));
                repaint();
            });
        match spawned {
            Ok(_) => {
                self.progress = (0, 0);
                self.result = None;
                self.job = Some(SuiteJob { cancel, receiver });
            }
            Err(error) => self.finish(Err(error.to_string())),
        }
    }

    pub(super) fn fail(&mut self, error: String) {
        self.finish(Err(error));
    }

    fn finish(&mut self, result: Result<Suite, String>) {
        self.job = None;
        self.unlogged = result.is_ok();
        self.result = Some(result);
    }

    pub(super) fn poll(&mut self) {
        let Some(job) = &self.job else { return };
        loop {
            match job.receiver.try_recv() {
                Ok(Message::Progress(index, total)) => self.progress = (index, total),
                Ok(Message::Done(result)) => return self.finish(result),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    return self
                        .finish(Err("The Play Check worker stopped without a result.".into()))
                }
            }
        }
    }

    /// The Console rows of a run that just finished, once.
    pub(in crate::scene_editor) fn take_console_entries(&mut self) -> Vec<crate::console::Entry> {
        if !std::mem::take(&mut self.unlogged) {
            return Vec::new();
        }
        match &self.result {
            Some(Ok(suite)) => suite.console_entries(),
            _ => Vec::new(),
        }
    }

    /// The Results page after Run All: progress, then one row per scene and
    /// one per test.
    /// Returns the place in a result that was clicked.
    pub(super) fn show(&self, ui: &mut egui::Ui) -> Option<Location> {
        if self.job.is_some() {
            let (index, total) = self.progress;
            ui.horizontal(|ui| {
                kit::motif::spinner(ui, ICON);
                let title = if self.cancelling() {
                    Text::PlayChecksCancelling.plain().to_owned()
                } else if total == 0 {
                    Text::PlayChecksPreparingAll.plain().to_owned()
                } else {
                    Text::PlayChecksRunningAll
                        .plain()
                        .replace("{done}", &(index + 1).min(total).to_string())
                        .replace("{total}", &total.to_string())
                };
                kit::section_title(ui, &title);
            });
            return None;
        }
        let suite = match &self.result {
            None => return None,
            Some(Err(error)) => {
                kit::status_error(ui, Text::PlayChecksRunFailed.plain());
                ui.label(error);
                return None;
            }
            Some(Ok(suite)) => suite,
        };
        let mut clicked = None;
        kit::section_card(ui)
            .fill(kit::colors(ui).background)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let palette = kit::colors(ui);
                let color = if suite.failed() {
                    palette.error
                } else if suite.cancelled {
                    palette.warning
                } else {
                    palette.success
                };
                ui.label(
                    egui::RichText::new(suite.summary())
                        .font(kit::semibold(TEXT_DIALOG_TITLE))
                        .color(color),
                );
                if suite.scenes.is_empty() {
                    ui.label(Text::PlayChecksNoScenes.plain());
                }
                for (index, scene) in suite.scenes.iter().enumerate() {
                    ui.add_space(SPACE_XS);
                    ui.separator();
                    ui.push_id(("suite_scene", index), |ui| show_scene(ui, scene));
                }
                for test in &suite.tests {
                    ui.add_space(SPACE_XS);
                    ui.separator();
                    clicked = show_test(ui, test).or(clicked.take());
                }
            });
        clicked
    }
}

fn show_status(ui: &mut egui::Ui, status: Outcome) {
    let palette = kit::colors(ui);
    let color = match status {
        Outcome::Passed => palette.success,
        Outcome::NoCheck => palette.secondary,
        status if status.is_failure() => palette.error,
        _ => palette.warning,
    };
    ui.label(
        egui::RichText::new(status.label())
            .font(kit::semibold(TEXT_BODY))
            .color(color),
    );
}

/// One test's rows. Returns the place that was clicked.
fn show_test(ui: &mut egui::Ui, test: &TestResult) -> Option<Location> {
    let mut clicked = None;
    let mut place = |ui: &mut egui::Ui, location: Location| {
        let text = format!("{}:{}", location.path, location.line);
        let response = ui
            .link(egui::RichText::new(text).small())
            .on_hover_text(Text::ConsoleOpenSourceHint.plain());
        crate::editor_theme::paint_focus_ring(ui, &response);
        if response.clicked() {
            clicked = Some(location);
        }
    };
    ui.horizontal_wrapped(|ui| {
        show_status(ui, test.status);
        ui.label(test.test.as_deref().unwrap_or(&test.file));
        match test.file_location() {
            Some(location) if test.status != Outcome::Passed => place(ui, location),
            _ => {
                ui.label(egui::RichText::new(&test.file).small().weak());
            }
        }
        if let Some(location) = test.script.as_ref().and_then(ScriptAt::location) {
            place(ui, location);
        }
    });
    if test.status != Outcome::Passed {
        ui.label(test.detail());
    }
    for line in &test.output {
        ui.label(egui::RichText::new(line).small().weak());
    }
    clicked
}

fn show_scene(ui: &mut egui::Ui, scene: &SceneResult) {
    ui.horizontal_wrapped(|ui| {
        show_status(ui, scene.status);
        ui.label(&scene.scene);
        if let Some(check) = &scene.check {
            ui.label(egui::RichText::new(check).small().weak());
        }
    });
    if let Some(load) = scene
        .report
        .as_ref()
        .and_then(|report| report.scene_load.as_ref())
        .filter(|load| load.passed)
    {
        ui.label(format!(
            "{} · {}",
            Text::PlayChecksSceneLoad.plain(),
            load.actual.file
        ));
        if let Some(frame) = load.transition_frame {
            ui.label(
                Text::PlayChecksSceneLoadFrame
                    .plain()
                    .replace("{frame}", &frame.to_string()),
            );
        }
    }
    for failure in &scene.failures {
        ui.label(format!(
            "{} {} · {} · {}",
            Text::PlayChecksAssertion.plain(),
            failure.assertion,
            failure.selection,
            Text::PlayChecksFail.plain()
        ));
        let values = [
            (Text::Expected, failure.expected.clone()),
            (Text::PlayCheckActual, failure.actual.clone()),
        ];
        for (label, value) in values.into_iter().chain(failure.where_seen()) {
            ui.label(format!("{}  {value}", label.plain()));
        }
    }
    if scene.status == Outcome::Stale {
        if let Some(text) = scene.diagnostic.as_deref() {
            ui.label(text);
        }
        ui.label(Text::PlayChecksRefreshSaved.plain());
    } else if scene.failures.is_empty() && scene.status != Outcome::Passed {
        let detail = scene.detail();
        if !detail.is_empty() {
            ui.label(egui::RichText::new(detail).small().weak());
        }
    } else if scene
        .report
        .as_ref()
        .is_some_and(|report| report.scene_load.is_some())
    {
        if let Some(diagnostic) = &scene.diagnostic {
            ui.label(diagnostic);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
