//! Read-only Git status for the open project (P5B-112).
//!
//! The editor runs the creator's own `git` with optional locks and
//! `core.fsmonitor` turned off, so reading status never writes to the
//! repository and a repository's configuration cannot start an fsmonitor
//! program. Nothing here commits, stages, fetches or writes.
use crate::strings::Text;
use crate::ui_kit::palette::Palette;
use eframe::egui;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    mpsc::{self, Receiver, TryRecvError},
    Arc,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FileStatus {
    Renamed,
    Modified,
    New,
    Deleted,
    Conflict,
}

impl FileStatus {
    pub fn letter(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::New => "N",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Conflict => "C",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Modified => Text::VersionControlModified,
            Self::New => Text::VersionControlNew,
            Self::Deleted => Text::VersionControlDeleted,
            Self::Renamed => Text::VersionControlRenamed,
            Self::Conflict => Text::VersionControlConflict,
        }
        .plain()
    }

    /// The value MCP `asset_inspect` reports in `vcs`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Modified => "modified",
            Self::New => "new",
            Self::Deleted => "deleted",
            Self::Renamed => "renamed",
            Self::Conflict => "conflict",
        }
    }

    pub fn color(self, colors: &Palette) -> egui::Color32 {
        match self {
            Self::Modified => colors.warning,
            Self::New => colors.success,
            Self::Renamed => colors.accent,
            Self::Deleted | Self::Conflict => colors.error,
        }
    }

    /// The tooltip line under an asset's or scene's details.
    pub fn tooltip(self) -> String {
        Text::VersionControlTooltip
            .plain()
            .replace("{status}", self.label())
    }
}

/// The branch and changed files of the repository holding the project.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Status {
    pub branch: String,
    /// Paths relative to the project root, with `/` separators.
    files: HashMap<String, FileStatus>,
}

impl Status {
    pub fn file(&self, path: &str) -> Option<FileStatus> {
        self.files.get(path).copied()
    }

    /// An asset counts as changed when its file or its `.rotmeta` is.
    pub fn asset(&self, source: &str) -> Option<FileStatus> {
        let meta = self.files.get(&format!("{source}.rotmeta")).copied();
        match (self.file(source), meta) {
            (Some(file), Some(meta)) => Some(file.max(meta)),
            (file, meta) => file.or(meta.map(|meta| match meta {
                // A changed sidecar beside an unchanged file changes the asset.
                FileStatus::Conflict => FileStatus::Conflict,
                _ => FileStatus::Modified,
            })),
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.files.len()
    }
}

/// Parses `git status --porcelain=v2 -z --branch` output. `prefix` is the
/// project's path inside the repository (`git rev-parse --show-prefix`).
pub(crate) fn parse(output: &[u8], prefix: &str) -> Status {
    let mut status = Status::default();
    let mut oid = "";
    let mut head = "";
    let owned: Vec<_> = output
        .split(|byte| *byte == 0)
        .map(String::from_utf8_lossy)
        .collect();
    let mut index = 0;
    let project_path = |path: &str| path.strip_prefix(prefix).map(str::to_owned);
    while index < owned.len() {
        let entry = owned[index].as_ref();
        index += 1;
        let (kind, path) = if let Some(header) = entry.strip_prefix("# ") {
            if let Some(value) = header.strip_prefix("branch.oid ") {
                oid = value;
            } else if let Some(value) = header.strip_prefix("branch.head ") {
                head = value;
            }
            continue;
        } else if let Some(path) = entry.strip_prefix("? ") {
            (FileStatus::New, path)
        } else if let Some(rest) = entry.strip_prefix("1 ") {
            let mut fields = rest.splitn(8, ' ');
            let xy = fields.next().unwrap_or_default();
            let Some(path) = fields.nth(6) else { continue };
            (ordinary(xy), path)
        } else if let Some(rest) = entry.strip_prefix("2 ") {
            // The original path follows as its own entry.
            index += 1;
            let mut fields = rest.splitn(9, ' ');
            let xy = fields.next().unwrap_or_default();
            let Some(path) = fields.nth(7) else { continue };
            let kind = if xy.starts_with('C') {
                FileStatus::New
            } else {
                FileStatus::Renamed
            };
            (kind, path)
        } else if let Some(rest) = entry.strip_prefix("u ") {
            let Some(path) = rest.splitn(10, ' ').nth(9) else {
                continue;
            };
            (FileStatus::Conflict, path)
        } else {
            continue;
        };
        if let Some(path) = project_path(path) {
            status.files.insert(path, kind);
        }
    }
    status.branch = if head == "(detached)" {
        let short = oid.get(..7).unwrap_or(oid);
        Text::VersionControlDetached.plain().replace("{id}", short)
    } else {
        head.to_owned()
    };
    status
}

fn ordinary(xy: &str) -> FileStatus {
    let mut codes = xy.chars();
    let (x, y) = (codes.next(), codes.next());
    if x == Some('A') {
        FileStatus::New
    } else if x == Some('D') || y == Some('D') {
        FileStatus::Deleted
    } else {
        FileStatus::Modified
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// `git` is not installed or not on `PATH`.
    Missing,
    NotRepository,
    /// The repository's own configuration names this key, which could make
    /// `git status` start a program, so status is not read.
    Refused(String),
    Failed(String),
}

/// The first repository-level config key (from `git config --list -z`,
/// each entry a name, a newline and the value) that could make `git
/// status` start a program. Filters in the user's global or system
/// configuration are the user's own.
pub(crate) fn executing_key(entries: &[u8]) -> Option<String> {
    entries.split(|byte| *byte == 0).find_map(|entry| {
        let (name, value) = match entry.iter().position(|byte| *byte == b'\n') {
            Some(end) => (&entry[..end], Some(&entry[end + 1..])),
            None => (entry, None),
        };
        let name = String::from_utf8_lossy(name).trim().to_owned();
        let lower = name.to_ascii_lowercase();
        let section = lower.split('.').next().unwrap_or_default();
        let variable = lower.rsplit('.').next().unwrap_or_default();
        let executes = match section {
            // An include can pull in any of the keys below.
            "include" | "includeif" => true,
            "filter" => matches!(variable, "clean" | "process"),
            // `true` is Git's built-in monitor and `false` none: neither runs
            // a program of the repository's choosing, and the read turns the
            // monitor off anyway. Any other value is a path.
            "core" if variable == "fsmonitor" => !value.is_some_and(|value| {
                value.eq_ignore_ascii_case(b"true") || value.eq_ignore_ascii_case(b"false")
            }),
            // `virtualfilesystem` is a hook in the VFS for Git fork.
            "core" => variable == "virtualfilesystem",
            _ => false,
        };
        executes.then_some(name)
    })
}

/// How the editor starts `git`. Tests point it at an isolated configuration.
#[derive(Clone)]
pub(crate) struct Git {
    program: OsString,
    env: Vec<(OsString, OsString)>,
    timeout: Duration,
}

impl Default for Git {
    fn default() -> Self {
        Self {
            program: "git".into(),
            env: Vec::new(),
            timeout: Duration::from_secs(5),
        }
    }
}

impl Git {
    /// Reads the branch and changed files for `project`. Read-only.
    pub fn status(&self, project: &Path, cancelled: &AtomicBool) -> Result<Status, Failure> {
        let paths = self.output(
            project,
            &[
                "rev-parse",
                "--show-prefix",
                "--git-path",
                "config.worktree",
            ],
            cancelled,
        )?;
        let paths = String::from_utf8(paths)
            .map_err(|_| Failure::Failed("The repository path is not UTF-8.".into()))?;
        let mut lines = paths.lines();
        let prefix = lines.next().unwrap_or_default().to_owned();
        let worktree_file = project.join(lines.next().unwrap_or("config.worktree"));
        // Repository-level config only: `--local` and `--file` do not follow
        // includes, so an include shows up as a key instead of being read.
        // Values are read too, to tell Git's built-in monitor from a program.
        let local = self.output(project, &["config", "--local", "--list", "-z"], cancelled)?;
        let worktree_config = local.split(|byte| *byte == 0).any(|entry| {
            let name = entry
                .split(|byte| *byte == b'\n')
                .next()
                .unwrap_or_default();
            name.eq_ignore_ascii_case(b"extensions.worktreeconfig")
        });
        // `config --worktree` fails when the file does not exist yet.
        let worktree = match worktree_file.to_str() {
            Some(file) if worktree_config && worktree_file.is_file() => self.output(
                project,
                &["config", "--file", file, "--list", "-z"],
                cancelled,
            )?,
            _ => Vec::new(),
        };
        if let Some(key) = executing_key(&local).or_else(|| executing_key(&worktree)) {
            return Err(Failure::Refused(key));
        }
        let output = self.output(
            project,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
                // A submodule's own config could run a filter.
                "--ignore-submodules=all",
                "--",
                ".",
            ],
            cancelled,
        )?;
        Ok(parse(&output, &prefix))
    }

    fn output(
        &self,
        project: &Path,
        args: &[&str],
        cancelled: &AtomicBool,
    ) -> Result<Vec<u8>, Failure> {
        let mut command = Command::new(&self.program);
        command
            .args([
                "--no-optional-locks",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.quotePath=false",
            ])
            .args(args)
            .current_dir(project)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("LC_ALL", "C")
            .envs(self.env.iter().map(|(key, value)| (key, value)));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Failure::Missing
            } else {
                Failure::Failed(error.to_string())
            }
        })?;
        let read = |pipe: Option<Box<dyn Read + Send>>| {
            std::thread::Builder::new()
                .name("rot-version-control-pipe".into())
                .spawn(move || {
                    let mut bytes = Vec::new();
                    if let Some(mut pipe) = pipe {
                        let _ = pipe.read_to_end(&mut bytes);
                    }
                    bytes
                })
        };
        let stdout = read(child.stdout.take().map(|pipe| Box::new(pipe) as _));
        let stderr = read(child.stderr.take().map(|pipe| Box::new(pipe) as _));
        let started = Instant::now();
        let exit = loop {
            match child.try_wait() {
                Ok(Some(exit)) => break Ok(exit),
                Ok(None) if cancelled.load(Relaxed) || started.elapsed() >= self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(Failure::Failed(Text::VersionControlTimedOut.plain().into()));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(Failure::Failed(error.to_string()));
                }
            }
        };
        let join = |thread: std::io::Result<std::thread::JoinHandle<Vec<u8>>>| {
            thread
                .ok()
                .and_then(|thread| thread.join().ok())
                .unwrap_or_default()
        };
        let (stdout, stderr) = (join(stdout), join(stderr));
        let exit = exit?;
        if exit.success() {
            return Ok(stdout);
        }
        let stderr = String::from_utf8_lossy(&stderr);
        if stderr.contains("not a git repository") {
            Err(Failure::NotRepository)
        } else {
            Err(Failure::Failed(
                stderr.lines().next().unwrap_or_default().trim().to_owned(),
            ))
        }
    }
}

struct Job {
    result: Receiver<Result<Status, Failure>>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Relaxed);
    }
}

impl Job {
    fn start(ctx: &egui::Context, git: Git, project: PathBuf) -> Option<Self> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = cancelled.clone();
        let (sender, result) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("rot-version-control".into())
            .spawn(move || {
                let output = git.status(&project, &cancel);
                if !cancel.load(Relaxed) {
                    let _ = sender.send(output);
                    ctx.request_repaint();
                }
            })
            .ok()?;
        Some(Self { result, cancelled })
    }

    fn poll(&self) -> Option<Result<Status, Failure>> {
        match self.result.try_recv() {
            Ok(value) => Some(value),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(Failure::Failed(String::new()))),
        }
    }
}

/// What a finished read changed.
pub(crate) enum Update {
    Status,
    /// The status changed and the read failed for the first time this session.
    Note(String),
}

/// One read in flight at a time; a request made meanwhile runs next.
pub(crate) struct Tracker {
    /// `None` keeps `git` out of unit tests that open repository files.
    pub git: Option<Git>,
    job: Option<Job>,
    wanted: bool,
    noted: bool,
    refusal_noted: bool,
    project: Option<PathBuf>,
    dirty: bool,
    settings_open: bool,
    status: Option<Arc<Status>>,
}

impl Default for Tracker {
    fn default() -> Self {
        Self {
            git: (!cfg!(test)).then(Git::default),
            job: None,
            wanted: false,
            noted: false,
            refusal_noted: false,
            project: None,
            dirty: false,
            settings_open: false,
            status: None,
        }
    }
}

impl Tracker {
    pub fn status(&self) -> Option<&Arc<Status>> {
        self.status.as_ref()
    }

    pub fn request(&mut self) {
        self.wanted = true;
    }

    /// Requests a read when the project opens, after a scene save (dirty to
    /// clean) and when Project Settings close. True when the project changed
    /// and an earlier status was dropped.
    pub fn observe(&mut self, project: &Path, dirty: bool, settings_open: bool) -> bool {
        let mut dropped = false;
        if self.project.as_deref() != Some(project) {
            self.project = Some(project.to_owned());
            self.job = None;
            dropped = self.status.take().is_some();
            self.wanted = true;
        }
        if (self.dirty && !dirty) || (self.settings_open && !settings_open) {
            self.wanted = true;
        }
        self.dirty = dirty;
        self.settings_open = settings_open;
        dropped
    }

    /// Turns the feature off: no reads and nothing shown.
    pub fn clear(&mut self) -> bool {
        if self.project.is_none() && self.job.is_none() {
            return false;
        }
        let had = self.status.is_some();
        *self = Self {
            git: self.git.take(),
            noted: self.noted,
            refusal_noted: self.refusal_noted,
            ..Self::default()
        };
        had
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Update> {
        let mut update = None;
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            let had = self.status.is_some();
            match result {
                Ok(status) => {
                    let changed = self.status.as_deref() != Some(&status);
                    if changed {
                        self.status = Some(Arc::new(status));
                        update = Some(Update::Status);
                    }
                }
                Err(failure) => {
                    self.status = None;
                    if had {
                        update = Some(Update::Status);
                    }
                    match failure {
                        Failure::Failed(error) if !std::mem::replace(&mut self.noted, true) => {
                            update = Some(Update::Note(
                                Text::VersionControlFailed
                                    .plain()
                                    .replace("{error}", &error),
                            ));
                        }
                        Failure::Refused(key)
                            if !std::mem::replace(&mut self.refusal_noted, true) =>
                        {
                            update = Some(Update::Note(
                                Text::VersionControlRefused.plain().replace("{key}", &key),
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
        if self.wanted && self.job.is_none() {
            if let (Some(git), Some(project)) = (&self.git, &self.project) {
                self.wanted = false;
                self.job = Job::start(ctx, git.clone(), project.clone());
            }
        }
        update
    }

    #[cfg(test)]
    pub fn in_flight(&self) -> bool {
        self.job.is_some()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn parser_reads_every_status_kind() {
        let output = format!(
            "# branch.oid {ID}\0# branch.head main\0# branch.upstream origin/main\0\
             # branch.ab +1 -0\0\
             1 .M N... 100644 100644 100644 {ID} {ID} Assets/menus.lua\0\
             1 A. N... 000000 100644 100644 {ID} {ID} Assets/added.png\0\
             1 .D N... 100644 100644 000000 {ID} {ID} Assets/gone.lua\0\
             1 M. N... 100644 100644 100644 {ID} {ID} Assets/crate.glb.rotmeta\0\
             2 R. N... 100644 100644 100644 {ID} {ID} R100 Assets/new name.png\0Assets/old.png\0\
             2 C. N... 100644 100644 100644 {ID} {ID} C100 Assets/copy.lua\0Assets/menus.lua\0\
             u UU N... 100644 100644 100644 100644 {ID} {ID} {ID} level.scene.json\0\
             ? Assets/Grüße/naïve file.lua\0"
        );
        let status = parse(output.as_bytes(), "");
        assert_eq!(status.branch, "main");
        assert_eq!(status.len(), 8);
        for (path, kind) in [
            ("Assets/menus.lua", FileStatus::Modified),
            ("Assets/added.png", FileStatus::New),
            ("Assets/gone.lua", FileStatus::Deleted),
            ("Assets/new name.png", FileStatus::Renamed),
            ("Assets/copy.lua", FileStatus::New),
            ("level.scene.json", FileStatus::Conflict),
            ("Assets/Grüße/naïve file.lua", FileStatus::New),
        ] {
            assert_eq!(status.file(path), Some(kind), "{path}");
        }
        assert_eq!(status.file("Assets/old.png"), None);
        assert_eq!(status.asset("Assets/crate.glb"), Some(FileStatus::Modified));
        assert_eq!(status.asset("Assets/menus.lua"), Some(FileStatus::Modified));
        assert_eq!(status.asset("Assets/still.lua"), None);
    }

    #[test]
    fn parser_strips_the_project_prefix_and_drops_other_folders() {
        let output = format!(
            "# branch.oid {ID}\0# branch.head work/levels\0\
             1 .M N... 100644 100644 100644 {ID} {ID} games/yard/Assets/a.lua\0\
             ? games/yard/main.scene.json\0\
             ? games/other/b.lua\0"
        );
        let status = parse(output.as_bytes(), "games/yard/");
        assert_eq!(status.branch, "work/levels");
        assert_eq!(status.len(), 2);
        assert_eq!(status.file("Assets/a.lua"), Some(FileStatus::Modified));
        assert_eq!(status.file("main.scene.json"), Some(FileStatus::New));
    }

    #[test]
    fn parser_names_a_detached_head_and_accepts_empty_output() {
        let output = format!("# branch.oid {ID}\0# branch.head (detached)\0");
        assert_eq!(parse(output.as_bytes(), "").branch, "detached at 0123456");
        assert_eq!(parse(b"", ""), Status::default());
        let fresh = parse(b"# branch.oid (initial)\0# branch.head main\0", "");
        assert_eq!(fresh.branch, "main");
        assert_eq!(fresh.len(), 0);
    }

    #[test]
    fn conflicts_outrank_other_states_for_an_asset() {
        let output = format!(
            "1 .M N... 100644 100644 100644 {ID} {ID} a.png\0\
             u UU N... 100644 100644 100644 100644 {ID} {ID} {ID} a.png.rotmeta\0\
             ? b.png.rotmeta\0"
        );
        let status = parse(output.as_bytes(), "");
        assert_eq!(status.asset("a.png"), Some(FileStatus::Conflict));
        assert_eq!(status.asset("b.png"), Some(FileStatus::Modified));
    }

    /// An isolated `git` for temporary repositories, or `None` with a message
    /// when `git` is not installed.
    pub(crate) fn isolated_git(root: &Path) -> Option<Git> {
        let installed = Command::new("git")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !installed {
            eprintln!("skipping: git is not installed");
            return None;
        }
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        Some(Git {
            env: [
                ("GIT_CONFIG_NOSYSTEM", OsString::from("1")),
                ("GIT_CONFIG_GLOBAL", OsString::from("/dev/null")),
                ("HOME", home.clone().into()),
                ("XDG_CONFIG_HOME", home.into()),
                ("GIT_CEILING_DIRECTORIES", root.into()),
                ("GIT_AUTHOR_NAME", "Rot Test".into()),
                ("GIT_AUTHOR_EMAIL", "test@example.invalid".into()),
                ("GIT_COMMITTER_NAME", "Rot Test".into()),
                ("GIT_COMMITTER_EMAIL", "test@example.invalid".into()),
            ]
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect(),
            ..Git::default()
        })
    }

    /// Runs a setup command in a temporary repository with the same isolation.
    pub(crate) fn setup(git: &Git, folder: &Path, args: &[&str]) -> bool {
        Command::new(&git.program)
            .args(args)
            .current_dir(folder)
            .envs(git.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    /// A repository with a committed project in `game/`.
    pub(crate) fn repository(root: &Path, git: &Git) -> PathBuf {
        let repo = root.join("repo");
        let project = repo.join("game");
        std::fs::create_dir_all(project.join("Assets")).unwrap();
        std::fs::write(project.join("Assets/kept.lua"), "return {}\n").unwrap();
        std::fs::write(project.join("main.scene.json"), "{}\n").unwrap();
        assert!(setup(git, &repo, &["init", "-q", "-b", "main"]));
        assert!(setup(git, &repo, &["add", "."]));
        assert!(setup(git, &repo, &["commit", "-q", "-m", "start"]));
        project
    }

    #[test]
    fn reads_new_and_modified_files_from_a_temporary_repository() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        std::fs::write(project.join("Assets/kept.lua"), "return { 1 }\n").unwrap();
        std::fs::write(project.join("Assets/fresh file.png"), "png").unwrap();
        std::fs::write(root.path().join("repo/outside.txt"), "x").unwrap();
        let status = git.status(&project, &AtomicBool::new(false)).unwrap();
        assert_eq!(status.branch, "main");
        assert_eq!(status.file("Assets/kept.lua"), Some(FileStatus::Modified));
        assert_eq!(status.file("Assets/fresh file.png"), Some(FileStatus::New));
        assert_eq!(status.file("main.scene.json"), None);
        assert_eq!(status.len(), 2, "{status:?}");
    }

    #[test]
    fn reads_a_merge_conflict() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let repo = root.path().join("repo");
        let scene = project.join("main.scene.json");
        assert!(setup(&git, &repo, &["checkout", "-q", "-b", "other"]));
        std::fs::write(&scene, "{\"other\":1}\n").unwrap();
        assert!(setup(&git, &repo, &["commit", "-q", "-am", "other"]));
        assert!(setup(&git, &repo, &["checkout", "-q", "main"]));
        std::fs::write(&scene, "{\"main\":1}\n").unwrap();
        assert!(setup(&git, &repo, &["commit", "-q", "-am", "main"]));
        assert!(!setup(&git, &repo, &["merge", "-q", "other"]));
        let status = git.status(&project, &AtomicBool::new(false)).unwrap();
        assert_eq!(status.file("main.scene.json"), Some(FileStatus::Conflict));
    }

    #[test]
    fn a_folder_outside_any_repository_reports_not_a_repository() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = root.path().join("plain");
        std::fs::create_dir_all(&project).unwrap();
        assert_eq!(
            git.status(&project, &AtomicBool::new(false)),
            Err(Failure::NotRepository)
        );
    }

    #[test]
    fn missing_git_is_reported_as_missing() {
        let root = tempfile::tempdir().unwrap();
        let git = Git {
            program: root.path().join("no-such-git").into(),
            ..Git::default()
        };
        assert_eq!(
            git.status(root.path(), &AtomicBool::new(false)),
            Err(Failure::Missing)
        );
    }

    /// A harmless program that records that it ran, then copies stdin to
    /// stdout (so it also works as a clean filter).
    #[cfg(unix)]
    fn marker_program(root: &Path, name: &str) -> (PathBuf, String) {
        use std::os::unix::fs::PermissionsExt;
        let marker = root.join(format!("{name}-ran"));
        let program = root.join(format!("{name}.sh"));
        std::fs::write(
            &program,
            format!("#!/bin/sh\necho ran > '{}'\ncat\n", marker.display()),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        (marker, program.to_str().unwrap().to_owned())
    }

    /// Shows the fixture is live: plain `git status` runs the marker. Then
    /// removes the marker for the editor's read.
    #[cfg(unix)]
    fn assert_plain_status_runs(git: &Git, repo: &Path, marker: &Path) {
        assert!(setup(git, repo, &["status", "--porcelain"]));
        assert!(marker.exists(), "the fixture's program did not run");
        std::fs::remove_file(marker).unwrap();
    }

    #[test]
    fn executing_keys_are_found_in_repository_config_names() {
        let names = |text: &str| executing_key(text.replace('|', "\0").as_bytes());
        assert_eq!(
            names("core.bare|user.name|remote.origin.url|branch.main.remote|"),
            None
        );
        assert_eq!(names("filter.lfs.smudge|filter.lfs.required|"), None);
        assert_eq!(
            names("user.name|filter.Mark.Clean|"),
            Some("filter.Mark.Clean".into())
        );
        assert_eq!(
            names("filter.lfs.process|"),
            Some("filter.lfs.process".into())
        );
        assert_eq!(names("core.fsmonitor|"), Some("core.fsmonitor".into()));
        assert_eq!(
            names("core.virtualfilesystem|"),
            Some("core.virtualfilesystem".into())
        );
        assert_eq!(names("include.path|"), Some("include.path".into()));
        assert_eq!(
            names("includeif.gitdir:~/work/.path|"),
            Some("includeif.gitdir:~/work/.path".into())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_repository_fsmonitor_program_never_runs() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let repo = root.path().join("repo");
        let (marker, program) = marker_program(root.path(), "fsmonitor");
        assert!(setup(&git, &repo, &["config", "core.fsmonitor", &program]));
        std::fs::write(project.join("Assets/kept.lua"), "return { 2 }\n").unwrap();
        assert_plain_status_runs(&git, &repo, &marker);

        assert_eq!(
            git.status(&project, &AtomicBool::new(false)),
            Err(Failure::Refused("core.fsmonitor".into()))
        );
        assert!(!marker.exists(), "the repository's fsmonitor ran");
    }

    #[cfg(unix)]
    #[test]
    fn a_user_fsmonitor_is_switched_off_for_the_read() {
        let root = tempfile::tempdir().unwrap();
        let Some(mut git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let repo = root.path().join("repo");
        let (marker, program) = marker_program(root.path(), "fsmonitor");
        let global = root.path().join("global.gitconfig");
        std::fs::write(&global, format!("[core]\n\tfsmonitor = {program}\n")).unwrap();
        for (key, value) in &mut git.env {
            if key == "GIT_CONFIG_GLOBAL" {
                *value = global.clone().into();
            }
        }
        std::fs::write(project.join("Assets/kept.lua"), "return { 2 }\n").unwrap();
        assert_plain_status_runs(&git, &repo, &marker);

        let status = git.status(&project, &AtomicBool::new(false)).unwrap();
        assert_eq!(status.file("Assets/kept.lua"), Some(FileStatus::Modified));
        assert!(!marker.exists(), "-c core.fsmonitor=false did not hold");
    }

    /// Rewrites a committed file at the same size, so status must hash it
    /// through the clean filter instead of trusting a size change.
    #[cfg(unix)]
    fn touch_kept_script(project: &Path) {
        let path = project.join("Assets/kept.lua");
        let before = std::fs::read(&path).unwrap().len() as u64;
        std::fs::write(&path, "return ()\n").unwrap();
        assert_eq!(before, std::fs::metadata(&path).unwrap().len());
    }

    #[cfg(unix)]
    #[test]
    fn a_repository_clean_filter_turns_status_off() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let repo = root.path().join("repo");
        let (marker, program) = marker_program(root.path(), "clean");
        std::fs::write(repo.join(".gitattributes"), "*.lua filter=mark\n").unwrap();
        assert!(setup(
            &git,
            &repo,
            &["config", "filter.mark.clean", &program]
        ));
        touch_kept_script(&project);
        assert_plain_status_runs(&git, &repo, &marker);

        let refused = Err(Failure::Refused("filter.mark.clean".into()));
        assert_eq!(git.status(&project, &AtomicBool::new(false)), refused);
        assert!(!marker.exists(), "the repository's clean filter ran");

        // The editor shows nothing and says why, once.
        let ctx = egui::Context::default();
        let mut tracker = Tracker {
            git: Some(git),
            ..Tracker::default()
        };
        tracker.observe(&project, false, false);
        let deadline = Instant::now() + Duration::from_secs(20);
        let note = loop {
            assert!(Instant::now() < deadline, "no note");
            if let Some(Update::Note(note)) = tracker.poll(&ctx) {
                break note;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(note.contains("filter.mark.clean"), "{note}");
        assert!(tracker.status().is_none());
        tracker.request();
        tracker.poll(&ctx);
        while tracker.in_flight() {
            assert!(Instant::now() < deadline, "second read");
            std::thread::sleep(Duration::from_millis(10));
            assert!(tracker.poll(&ctx).is_none(), "the note repeated");
        }
        assert!(tracker.status().is_none());
        assert!(!marker.exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_included_filter_turns_status_off() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let repo = root.path().join("repo");
        let (marker, program) = marker_program(root.path(), "clean");
        std::fs::write(repo.join(".gitattributes"), "*.lua filter=mark\n").unwrap();
        std::fs::write(
            repo.join(".git/extra.cfg"),
            format!("[filter \"mark\"]\n\tclean = {program}\n"),
        )
        .unwrap();
        assert!(setup(&git, &repo, &["config", "include.path", "extra.cfg"]));
        touch_kept_script(&project);
        assert_plain_status_runs(&git, &repo, &marker);

        assert_eq!(
            git.status(&project, &AtomicBool::new(false)),
            Err(Failure::Refused("include.path".into()))
        );
        assert!(!marker.exists(), "the included clean filter ran");
    }

    #[cfg(unix)]
    #[test]
    fn a_worktree_config_fsmonitor_turns_status_off() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let repo = root.path().join("repo");
        let (marker, program) = marker_program(root.path(), "fsmonitor");
        assert!(setup(
            &git,
            &repo,
            &["config", "extensions.worktreeConfig", "true"]
        ));
        assert!(git.status(&project, &AtomicBool::new(false)).is_ok());
        assert!(setup(
            &git,
            &repo,
            &["config", "--worktree", "core.fsmonitor", &program]
        ));
        assert_eq!(
            git.status(&project, &AtomicBool::new(false)),
            Err(Failure::Refused("core.fsmonitor".into()))
        );
        assert!(!marker.exists(), "the worktree fsmonitor ran");
    }

    #[test]
    fn a_boolean_fsmonitor_is_allowed_and_any_other_value_refused() {
        let entries = |text: &str| executing_key(text.replace('|', "\0").as_bytes());
        for value in ["true", "false", "TRUE", "False"] {
            assert_eq!(entries(&format!("core.fsmonitor\n{value}|")), None);
        }
        for value in ["/tmp/monitor.sh", "yes", "true ", ""] {
            assert_eq!(
                entries(&format!("core.fsmonitor\n{value}|")),
                Some("core.fsmonitor".into()),
                "{value:?}"
            );
        }
        // A key with no value at all is not read as a boolean here.
        assert_eq!(entries("core.fsmonitor|"), Some("core.fsmonitor".into()));
    }

    #[cfg(unix)]
    #[test]
    fn a_repository_builtin_fsmonitor_still_gets_status() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let repo = root.path().join("repo");
        std::fs::write(project.join("Assets/kept.lua"), "return { 4 }\n").unwrap();
        for value in ["true", "FALSE"] {
            // Plain `git status` is not run here: `true` would start Git's
            // own monitor daemon for the temporary repository.
            assert!(setup(&git, &repo, &["config", "core.fsmonitor", value]));
            let status = git.status(&project, &AtomicBool::new(false)).unwrap();
            assert_eq!(status.file("Assets/kept.lua"), Some(FileStatus::Modified));
        }
        // A path is still refused, and its program does not run.
        let (marker, program) = marker_program(root.path(), "fsmonitor");
        assert!(setup(&git, &repo, &["config", "core.fsmonitor", &program]));
        assert_plain_status_runs(&git, &repo, &marker);
        assert_eq!(
            git.status(&project, &AtomicBool::new(false)),
            Err(Failure::Refused("core.fsmonitor".into()))
        );
        assert!(!marker.exists(), "the repository's fsmonitor ran");
    }

    #[test]
    fn ordinary_repository_config_still_gets_status() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let repo = root.path().join("repo");
        for (key, value) in [
            ("user.name", "Rot Creator"),
            ("remote.origin.url", "https://example.invalid/game.git"),
            ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
            ("branch.main.remote", "origin"),
            ("branch.main.merge", "refs/heads/main"),
            ("core.autocrlf", "input"),
        ] {
            assert!(setup(&git, &repo, &["config", key, value]));
        }
        std::fs::write(project.join("Assets/kept.lua"), "return { 3 }\n").unwrap();
        let status = git.status(&project, &AtomicBool::new(false)).unwrap();
        assert_eq!(status.branch, "main");
        assert_eq!(status.file("Assets/kept.lua"), Some(FileStatus::Modified));
    }

    #[test]
    fn tracker_reads_once_per_request_and_reports_the_branch() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let ctx = egui::Context::default();
        let mut tracker = Tracker {
            git: Some(git),
            ..Tracker::default()
        };
        tracker.observe(&project, false, false);
        assert!(tracker.poll(&ctx).is_none());
        assert!(tracker.in_flight());
        tracker.request();
        let deadline = Instant::now() + Duration::from_secs(20);
        while tracker.status().is_none() {
            assert!(Instant::now() < deadline, "no status");
            std::thread::sleep(Duration::from_millis(10));
            tracker.poll(&ctx);
        }
        assert_eq!(tracker.status().unwrap().branch, "main");
        // The request made while the first read ran starts the next one.
        assert!(tracker.in_flight());
        assert!(tracker.clear());
        assert!(tracker.status().is_none() && !tracker.in_flight());
    }
}
