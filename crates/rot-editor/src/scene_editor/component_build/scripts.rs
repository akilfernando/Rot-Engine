//! The project's `build` functions, for one build. `before` runs before
//! anything is staged; `after` adds files to the staged build before it is
//! published. An error, a limit, `build.stop` or Cancel publishes nothing.
//! Whoever starts the build has checked that a person allowed the scripts;
//! Play's players are cooked without passing here.
use super::*;
use crate::scene_editor::component_workspace::editor_scripts::{plain_names, shown_path};
use rot_behavior::{
    run_build_script, BuildFileError, BuildScriptError, BuildScriptFiles, BuildScriptInfo,
    BuildScriptStep,
};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// What build scripts add to one build, at most.
const MAX_FILES: usize = 256;
const MAX_TOTAL_BYTES: usize = 256 * MIB;
const MAX_TEXT_BYTES: usize = MIB;
const MAX_COPY_BYTES: usize = 64 * MIB;
const MAX_PATH_BYTES: usize = 200;
/// An archive takes no deeper folders.
const MAX_FOLDERS: usize = 6;
const MIB: usize = 1024 * 1024;

/// What the scripts printed, until the editor takes it for the Console.
pub(super) type ScriptLog = Arc<Mutex<Vec<String>>>;

pub(super) fn take_lines(log: &ScriptLog) -> Vec<String> {
    std::mem::take(&mut log.lock().unwrap_or_else(PoisonError::into_inner))
}

/// The scripts of one build and what they are told about it.
pub(super) struct BuildScripts {
    /// Files in `Editor/` and their text, in name order.
    scripts: Vec<(String, String)>,
    info: BuildScriptInfo,
    cancel: Arc<AtomicBool>,
    log: ScriptLog,
}

impl BuildScripts {
    pub(super) fn new(
        scripts: Vec<(String, String)>,
        configuration: &str,
        format: OutputFormat,
        request: &BuildRequest,
        cancel: Arc<AtomicBool>,
        log: ScriptLog,
    ) -> Self {
        let (date, time) = utc(SystemTime::now());
        let info = BuildScriptInfo {
            configuration: configuration.to_owned(),
            development: request.development,
            format: if format.is_archive() {
                "archive"
            } else {
                "folder"
            }
            .to_owned(),
            scenes: request.scene_files(),
            version: request.player.product_version.clone(),
            date,
            time,
        };
        Self {
            scripts,
            info,
            cancel,
            log,
        }
    }

    pub(super) fn before(&self) -> Result<(), PublishError> {
        self.run(None)
    }

    pub(super) fn after(
        &self,
        stage: &mut host_build::Staging,
        project: &Path,
    ) -> Result<(), PublishError> {
        let mut files = BuildFiles::new(stage, project, &self.cancel)
            .map_err(|error| BuildFailureKind::BuildFailed.detail(error))?;
        self.run(Some(&mut files))
    }

    fn run(&self, mut files: Option<&mut BuildFiles>) -> Result<(), PublishError> {
        for (file, text) in &self.scripts {
            let chunk = format!("Editor/{file}");
            let step = match &mut files {
                Some(files) => BuildScriptStep::After(&mut **files),
                None => BuildScriptStep::Before,
            };
            let mut print = |line: String| {
                self.log
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(format!("{chunk}: {line}"));
            };
            let result = run_build_script(
                &chunk,
                text,
                step,
                &self.info,
                self.cancel.clone(),
                &mut print,
            );
            if self.cancel.load(Ordering::Relaxed) {
                return Err(PublishError::Cancelled);
            }
            match result {
                Ok(()) => {}
                Err(BuildScriptError::Cancelled) => return Err(PublishError::Cancelled),
                Err(BuildScriptError::Stopped(message)) => {
                    return Err(BuildFailureKind::ScriptStopped.detail(message).into())
                }
            }
        }
        Ok(())
    }
}

impl BuildRequest {
    /// The project's scene files in this build, the first one first.
    fn scene_files(&self) -> Vec<String> {
        if let Some((catalog, _)) = &self.catalog {
            return catalog
                .scenes
                .iter()
                .map(|scene| scene.file.clone())
                .collect();
        }
        let target = self.transition.as_ref().map(|(_, target)| &**target);
        std::iter::once(self)
            .chain(target)
            .map(|request| {
                let path = request.source.path();
                path.strip_prefix(&self.project_root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect()
    }
}

/// `2026-12-31` and `23:59:59` of a moment, in UTC.
fn utc(now: SystemTime) -> (String, String) {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    // Days to a date in the Gregorian calendar, in years that start in
    // March so the leap day comes last (Howard Hinnant's civil_from_days).
    let days = seconds / 86_400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + u64::from(month <= 2);
    let (hour, minute) = (seconds / 3_600 % 24, seconds / 60 % 60);
    (
        format!("{year:04}-{month:02}-{day:02}"),
        format!("{hour:02}:{minute:02}:{:02}", seconds % 60),
    )
}

fn refused(text: Text, path: &str) -> BuildFileError {
    BuildFileError::Refused(text.plain().replace("{path}", &shown_path(path)))
}

/// `text` with one more part of the message filled in.
fn refused_with(text: Text, path: &str, part: &str, value: &str) -> BuildFileError {
    let message = text.plain().replace("{path}", &shown_path(path));
    BuildFileError::Refused(message.replace(part, value))
}

fn over(text: Text, path: &str, max: &str) -> BuildFileError {
    refused_with(text, path, "{max}", max)
}

/// The files of a staged build, and those the scripts add.
struct BuildFiles<'a> {
    stage: &'a mut host_build::Staging,
    project: &'a Path,
    cancel: &'a AtomicBool,
    /// Every path in the build in lower case, as it is written and whether
    /// it is a folder. Windows and macOS hold one file for both cases.
    taken: BTreeMap<String, (String, bool)>,
    count: usize,
    bytes: usize,
}

impl<'a> BuildFiles<'a> {
    fn new(
        stage: &'a mut host_build::Staging,
        project: &'a Path,
        cancel: &'a AtomicBool,
    ) -> io::Result<Self> {
        let mut taken = BTreeMap::new();
        let mut folders = vec![(stage.path().to_owned(), String::new())];
        while let Some((folder, relative)) = folders.pop() {
            for entry in std::fs::read_dir(&folder)? {
                let entry = entry?;
                let path = format!("{relative}{}", entry.file_name().to_string_lossy());
                let is_folder = entry.file_type()?.is_dir();
                if is_folder {
                    folders.push((entry.path(), format!("{path}/")));
                }
                taken.insert(path.to_lowercase(), (path, is_folder));
            }
        }
        Ok(Self {
            stage,
            project,
            cancel,
            taken,
            count: 0,
            bytes: 0,
        })
    }

    fn names(path: &str) -> Result<Vec<&str>, BuildFileError> {
        if path.is_empty() {
            return Err(refused(Text::BuildFilePathEmpty, path));
        }
        if path.len() > MAX_PATH_BYTES {
            return Err(over(
                Text::ScriptFilePathLong,
                path,
                &MAX_PATH_BYTES.to_string(),
            ));
        }
        plain_names(path, Text::BuildFilePathAbsolute).map_err(BuildFileError::Refused)
    }

    /// Whether `path` is a new file that stays apart from the build's own.
    fn check_new(&self, path: &str) -> Result<(), BuildFileError> {
        let names = Self::names(path)?;
        if names.len() - 1 > MAX_FOLDERS {
            return Err(over(
                Text::ScriptFilePathDeep,
                path,
                &MAX_FOLDERS.to_string(),
            ));
        }
        for end in 1..=names.len() {
            let part = names[..end].join("/");
            let Some((actual, is_folder)) = self.taken.get(&part.to_lowercase()) else {
                break;
            };
            let problem = if *actual != part {
                Text::BuildFileCase
            } else if end == names.len() {
                Text::BuildFileTaken
            } else if !is_folder {
                Text::ScriptFileNotFolder
            } else {
                continue;
            };
            return Err(refused_with(problem, path, "{folder}", actual));
        }
        if self.count >= MAX_FILES {
            return Err(over(Text::BuildFilesTooMany, path, &MAX_FILES.to_string()));
        }
        Ok(())
    }

    /// The file at `source` in the project, reached through real folders
    /// only.
    fn source(&self, source: &str) -> Result<PathBuf, BuildFileError> {
        let names = Self::names(source)?;
        let mut path = self.project.to_owned();
        for (index, name) in names.iter().enumerate() {
            path.push(name);
            let metadata = match path.symlink_metadata() {
                Ok(metadata) => metadata,
                Err(_) => return Err(refused(Text::ScriptFileMissing, source)),
            };
            if !crate::platform::file_identity::is_direct(&metadata) {
                return Err(refused(Text::ScriptFileSymlink, source));
            }
            if index + 1 == names.len() && !metadata.is_file() {
                return Err(refused(Text::ScriptFileNotFile, source));
            }
        }
        Ok(path)
    }

    /// Put a checked file into the build.
    fn add(&mut self, path: &str, bytes: &[u8]) -> Result<(), BuildFileError> {
        if self.bytes + bytes.len() > MAX_TOTAL_BYTES {
            return Err(over(
                Text::BuildFilesBytes,
                path,
                &megabytes(MAX_TOTAL_BYTES),
            ));
        }
        let failed = |error: io::Error| BuildFileError::Failed(format!("{path}: {error}"));
        if self.cancel.load(Ordering::Relaxed) {
            return Err(failed(io::Error::other("cancelled")));
        }
        let folder = path.rsplit_once('/').map(|(folder, _)| folder);
        if let Some(folder) = folder {
            let folder = self.stage.path().join(folder);
            self.stage.mkdir_all(&folder).map_err(failed)?;
        }
        let target = self.stage.path().join(path);
        self.stage.write(&target, bytes).map_err(failed)?;
        for (end, _) in path.match_indices('/') {
            let part = &path[..end];
            self.taken
                .insert(part.to_lowercase(), (part.to_owned(), true));
        }
        self.taken
            .insert(path.to_lowercase(), (path.to_owned(), false));
        self.count += 1;
        self.bytes += bytes.len();
        Ok(())
    }
}

fn megabytes(bytes: usize) -> String {
    format!("{} MiB", bytes / MIB)
}

impl BuildScriptFiles for BuildFiles<'_> {
    fn write_file(&mut self, path: &str, text: &[u8]) -> Result<(), BuildFileError> {
        self.check_new(path)?;
        if text.len() > MAX_TEXT_BYTES {
            return Err(over(
                Text::ScriptFileTooLarge,
                path,
                &megabytes(MAX_TEXT_BYTES),
            ));
        }
        self.add(path, text)
    }

    fn copy_file(&mut self, source: &str, path: &str) -> Result<(), BuildFileError> {
        self.check_new(path)?;
        let file = self.source(source)?;
        let length = file.metadata().map_or(0, |metadata| metadata.len());
        if length > MAX_COPY_BYTES as u64 {
            return Err(over(
                Text::ScriptFileTooLarge,
                source,
                &megabytes(MAX_COPY_BYTES),
            ));
        }
        let bytes = rot_assets::read_regular_file(&file, MAX_COPY_BYTES).map_err(|error| {
            refused_with(Text::ScriptFileError, source, "{error}", &error.to_string())
        })?;
        self.add(path, &bytes)
    }
}

/// The Build dialog's question about scripts nobody has allowed.
#[derive(Default)]
pub(super) enum Asking {
    #[default]
    No,
    /// Asked for a build that runs the game when `run`.
    Question { run: bool, files: Vec<String> },
    /// Answered: the build starts in the next frame.
    Answered { run: bool },
}

impl BuildUi {
    /// The files the open question is about.
    pub(in crate::scene_editor) fn scripts_question(&self) -> Option<&[String]> {
        match &self.asking {
            Asking::Question { files, .. } if self.is_open() => Some(files),
            _ => None,
        }
    }

    /// The person answered: build, or None to go back to the dialog.
    pub(in crate::scene_editor) fn answer_scripts_question(&mut self, build: Option<bool>) {
        if let Asking::Question { run, .. } = self.asking {
            // Without a build the destination field takes the focus back.
            self.focus = build.is_none();
            self.scripts_allowed |= build == Some(true);
            self.asking = match build {
                Some(_) => Asking::Answered { run },
                None => Asking::No,
            };
        }
    }

    /// The person's answer for the open project, given before each frame.
    pub(in crate::scene_editor) fn allow_scripts(&mut self, allowed: bool) {
        self.scripts_allowed = allowed;
    }

    /// What build scripts have printed since the last call.
    pub(in crate::scene_editor) fn take_script_lines(&self) -> Vec<String> {
        take_lines(&self.script_log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right_at_year_ends_and_leap_days() {
        for (seconds, date, time) in [
            (0, "1970-01-01", "00:00:00"),
            (951_782_400, "2000-02-29", "00:00:00"),
            (1_709_251_199, "2024-02-29", "23:59:59"),
            (1_709_251_200, "2024-03-01", "00:00:00"),
            (1_798_761_599, "2026-12-31", "23:59:59"),
            (1_798_761_600, "2027-01-01", "00:00:00"),
            (4_107_542_400, "2100-03-01", "00:00:00"),
        ] {
            let moment = UNIX_EPOCH + Duration::from_secs(seconds);
            assert_eq!(utc(moment), (date.to_owned(), time.to_owned()));
        }
    }
}
