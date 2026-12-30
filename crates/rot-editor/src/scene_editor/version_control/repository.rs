//! What is asked about a repository before anything else is done with it:
//! where it is, and whether its own configuration could start a program.
use super::{
    run::{Call, Git},
    Failure,
};
use crate::strings::Text;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// The first repository-level config key (from `git config --list -z`,
/// each entry a name, a newline and the value) that could make reading
/// start a program. Filters in the user's global or system configuration
/// are the user's own.
pub(crate) fn executing_key(entries: &[u8]) -> Option<String> {
    find_key(entries, |section, variable, value| match section {
        // An include can pull in any of the keys below.
        "include" | "includeif" => true,
        "filter" => matches!(variable, "clean" | "process"),
        // The user's Git LFS runs these when it reads a changed file.
        "lfs" => matches!(variable, "clean" | "smudge"),
        // `true` is Git's built-in monitor and `false` none: neither runs
        // a program of the repository's choosing, and the read turns the
        // monitor off anyway. Any other value is a path.
        "core" if variable == "fsmonitor" => !value.is_some_and(|value| {
            value.eq_ignore_ascii_case(b"true") || value.eq_ignore_ascii_case(b"false")
        }),
        // `virtualfilesystem` is a hook in the VFS for Git fork.
        "core" => variable == "virtualfilesystem",
        _ => false,
    })
}

/// The first entry `test` accepts, by its name as written. `test` gets the
/// section, the last part of the name, both in lower case, and the value.
pub(super) fn find_key(
    entries: &[u8],
    test: impl Fn(&str, &str, Option<&[u8]>) -> bool,
) -> Option<String> {
    entries.split(|byte| *byte == 0).find_map(|entry| {
        let (name, value) = match entry.iter().position(|byte| *byte == b'\n') {
            Some(end) => (&entry[..end], Some(&entry[end + 1..])),
            None => (entry, None),
        };
        let name = String::from_utf8_lossy(name).trim().to_owned();
        let lower = name.to_ascii_lowercase();
        let section = lower.split('.').next().unwrap_or_default();
        let variable = lower.rsplit('.').next().unwrap_or_default();
        test(section, variable, value).then_some(name)
    })
}

/// A step of the repository's own that is not finished. Committing or
/// discarding some files in the middle of one would mix two pieces of work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Busy {
    Merge,
    CherryPick,
    Revert,
    Rebase,
}

impl Busy {
    pub fn text(self) -> &'static str {
        match self {
            Self::Merge => Text::VersionControlMerging,
            Self::CherryPick => Text::VersionControlPicking,
            Self::Revert => Text::VersionControlReverting,
            Self::Rebase => Text::VersionControlRebasing,
        }
        .plain()
    }
}

/// A repository that may be used: its configuration names no program that
/// reading it would start.
#[derive(Clone)]
pub(super) struct Repository {
    /// The project's path inside the repository, ending in `/` unless empty.
    pub prefix: String,
    /// The repository's top folder.
    pub top: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    /// Its own configuration, as `git config --list -z` prints it.
    pub config: Vec<u8>,
}

impl Repository {
    /// What its files say is unfinished.
    fn busy(&self) -> Option<Busy> {
        let named = [
            ("rebase-merge", Busy::Rebase),
            ("rebase-apply", Busy::Rebase),
            ("MERGE_HEAD", Busy::Merge),
            ("CHERRY_PICK_HEAD", Busy::CherryPick),
            ("REVERT_HEAD", Busy::Revert),
        ]
        .into_iter()
        .find(|(name, _)| self.git_dir.join(name).symlink_metadata().is_ok());
        if let Some((_, busy)) = named {
            return Some(busy);
        }
        // Between two commits of a series only its list is left.
        let list = std::fs::File::open(self.git_dir.join("sequencer/todo")).ok()?;
        let mut start = Vec::new();
        let _ = list.take(6).read_to_end(&mut start);
        Some(if start == b"revert" {
            Busy::Revert
        } else {
            Busy::CherryPick
        })
    }

    /// The lock another Git program holds on the staged files, or left.
    pub fn lock(&self) -> Option<String> {
        let lock = self.git_dir.join("index.lock");
        lock.symlink_metadata()
            .is_ok()
            .then(|| lock.display().to_string())
    }
}

/// The two leading numbers of `git version`.
fn version(version: &str) -> (u32, u32) {
    let mut numbers = version
        .trim()
        .trim_start_matches("git version ")
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0));
    (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0))
}

/// `GIT_NO_LAZY_FETCH` is as old as this.
const STAYS_OFFLINE: (u32, u32) = (2, 45);
/// `git hook run` is as old as this.
const RUNS_HOOKS: (u32, u32) = (2, 36);

impl Git {
    fn version(&self, project: &Path, cancelled: &AtomicBool) -> Result<(u32, u32), Failure> {
        let output = self.read(project, &["version"], cancelled)?;
        Ok(version(&String::from_utf8_lossy(&output)))
    }

    /// The step of the repository's own that is not finished.
    pub(super) fn busy(
        &self,
        project: &Path,
        repository: &Repository,
        cancelled: &AtomicBool,
    ) -> Result<Option<Busy>, Failure> {
        if let Some(busy) = repository.busy() {
            return Ok(Some(busy));
        }
        // Where branches are not files, these two are none either.
        let elsewhere = find_key(&repository.config, |section, variable, _| {
            section == "extensions" && variable == "refstorage"
        });
        if elsewhere.is_none() {
            return Ok(None);
        }
        for (name, busy) in [
            ("CHERRY_PICK_HEAD", Busy::CherryPick),
            ("REVERT_HEAD", Busy::Revert),
        ] {
            let call = Call {
                args: &["rev-parse", "--verify", "--quiet", name],
                ..Call::default()
            };
            if self.call(project, call, cancelled)?.ok {
                return Ok(Some(busy));
            }
        }
        Ok(None)
    }

    /// Whether this Git has a command that runs a hook as a commit does.
    pub(super) fn runs_hooks(
        &self,
        project: &Path,
        cancelled: &AtomicBool,
    ) -> Result<bool, Failure> {
        Ok(self.version(project, cancelled)? >= RUNS_HOOKS)
    }

    /// Looks at the repository holding `project`. Every other call comes
    /// after this one.
    pub(super) fn repository(
        &self,
        project: &Path,
        cancelled: &AtomicBool,
    ) -> Result<Repository, Failure> {
        let paths = self.read(
            project,
            &[
                "rev-parse",
                "--show-prefix",
                "--absolute-git-dir",
                "--git-common-dir",
                "--git-path",
                "config.worktree",
                "--show-toplevel",
            ],
            cancelled,
        )?;
        let paths = String::from_utf8(paths)
            .map_err(|_| Failure::Failed("The repository path is not UTF-8.".into()))?;
        let lines: Vec<&str> = paths.lines().collect();
        let [prefix, git_dir, common_dir, worktree_file, top] = lines[..] else {
            return Err(Failure::Failed(
                "The repository path has a line break in it.".into(),
            ));
        };
        let worktree_file = project.join(worktree_file);
        // Repository-level config only: `--local` and `--file` do not follow
        // includes, so an include shows up as a key instead of being read.
        // Values are read too, to tell Git's built-in monitor from a program.
        let mut config = self.read(project, &["config", "--local", "--list", "-z"], cancelled)?;
        let worktree_config = find_key(&config, |section, variable, _| {
            section == "extensions" && variable == "worktreeconfig"
        });
        // `config --worktree` fails when the file does not exist yet.
        if let Some(file) = worktree_file
            .to_str()
            .filter(|_| worktree_config.is_some() && worktree_file.is_file())
        {
            config.extend(self.read(
                project,
                &["config", "--file", file, "--list", "-z"],
                cancelled,
            )?);
        }
        if let Some(key) = executing_key(&config) {
            return Err(Failure::Refused(key));
        }
        let partial = find_key(&config, |section, variable, _| {
            section == "extensions" && variable == "partialclone"
                || section == "remote" && variable == "promisor"
        });
        if let Some(key) = partial {
            if self.version(project, cancelled)? < STAYS_OFFLINE {
                return Err(Failure::Refused(key));
            }
        }
        let repository = Repository {
            prefix: prefix.to_owned(),
            top: PathBuf::from(top),
            git_dir: project.join(git_dir),
            // Git may answer with `../.git`.
            common_dir: project
                .join(common_dir)
                .canonicalize()
                .unwrap_or_else(|_| project.join(common_dir)),
            config,
        };
        // `core.worktree` can name any folder of the computer. File names
        // from Git would then stand for files that are not the project's.
        let here = repository.top.join(&repository.prefix).canonicalize();
        if !here.is_ok_and(|here| project.canonicalize().is_ok_and(|project| here == project)) {
            return Err(Failure::Elsewhere);
        }
        Ok(repository)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{isolated_git, repository, setup};
    use super::*;

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn keys_that_change_files_through_a_program_are_refused() {
        let key = |text: &str| executing_key(text.replace('|', "\0").as_bytes());
        assert_eq!(
            key("lfs.extension.pack.clean\n/x|"),
            Some("lfs.extension.pack.clean".into())
        );
        assert_eq!(key("lfs.url\nhttps://example.invalid|"), None);
    }

    #[test]
    fn older_versions_of_git_are_known() {
        assert!(version("git version 2.45.0\n") >= STAYS_OFFLINE);
        assert!(version("git version 2.56.1.windows.1") >= STAYS_OFFLINE);
        assert!(version("git version 3.0") >= STAYS_OFFLINE);
        assert!(version("git version 2.44.4 (Apple Git-150)") < STAYS_OFFLINE);
        assert!(version("git version 2.35.9") < RUNS_HOOKS);
        assert!(version("") < RUNS_HOOKS);
    }

    #[test]
    fn a_repository_of_another_user_says_so() {
        let root = tempfile::tempdir().unwrap();
        let Some(mut git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        assert!(git.status(&project, &never()).is_ok());
        // Git's own tests stand for another owner this way.
        git.env
            .push(("GIT_TEST_ASSUME_DIFFERENT_OWNER".into(), "1".into()));
        assert_eq!(git.status(&project, &never()), Err(Failure::OtherOwner));
    }

    #[test]
    fn a_repository_set_up_for_another_folder_is_not_used() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let repo = root.path().join("repo");
        let elsewhere = root.path().join("private");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("letter.txt"), "x").unwrap();
        assert!(setup(
            &git,
            &repo,
            &["config", "core.worktree", elsewhere.to_str().unwrap()]
        ));
        assert_eq!(git.status(&project, &never()), Err(Failure::Elsewhere));
    }

    #[test]
    fn an_unfinished_step_is_named() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let folder = root.path().join("repo/.git");
        assert_eq!(git.status(&project, &never()).unwrap().busy, None);
        for (name, busy) in [
            ("MERGE_HEAD", Busy::Merge),
            ("CHERRY_PICK_HEAD", Busy::CherryPick),
            ("REVERT_HEAD", Busy::Revert),
            ("rebase-merge", Busy::Rebase),
        ] {
            std::fs::write(folder.join(name), "").unwrap();
            assert_eq!(git.status(&project, &never()).unwrap().busy, Some(busy));
            std::fs::remove_file(folder.join(name)).unwrap();
        }
        std::fs::create_dir(folder.join("sequencer")).unwrap();
        for (list, busy) in [
            ("pick 0123456 x\n", Busy::CherryPick),
            ("revert 0123456 x\n", Busy::Revert),
        ] {
            std::fs::write(folder.join("sequencer/todo"), list).unwrap();
            assert_eq!(git.status(&project, &never()).unwrap().busy, Some(busy));
        }
    }

    /// Every file below `folder` with its text and time.
    #[cfg(unix)]
    fn picture(folder: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
        let mut files = Vec::new();
        let mut folders = vec![folder.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let time = path.metadata().unwrap().modified().unwrap();
                    files.push((path.clone(), std::fs::read(&path).unwrap(), time));
                }
            }
        }
        files.sort();
        files
    }

    /// Every way a repository's own configuration can name a program for
    /// the commands the pane reads with. None runs, and nothing is written.
    #[cfg(unix)]
    #[test]
    fn reading_runs_no_program_of_the_repository_and_writes_nothing() {
        use super::super::tests::marker_program;
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = repository(root.path(), &git);
        let repo = root.path().join("repo");
        std::fs::write(repo.join(".gitattributes"), "*.lua diff=marked\n").unwrap();
        std::fs::write(project.join("Assets/kept.lua"), "return { 1 }\n").unwrap();
        assert!(setup(&git, &repo, &["add", "-A"]));
        assert!(setup(&git, &repo, &["commit", "-q", "-m", "second"]));
        let (marker, program) = marker_program(root.path(), "program");
        let alias = format!("!{program}");
        let hooks = root.path().join("hooks");
        std::fs::create_dir(&hooks).unwrap();
        for hook in [
            "pre-commit",
            "post-commit",
            "post-checkout",
            "post-index-change",
            "reference-transaction",
            "pre-auto-gc",
        ] {
            std::fs::copy(&program, hooks.join(hook)).unwrap();
        }
        for (key, value) in [
            ("core.hooksPath", hooks.to_str().unwrap()),
            ("hook.marked.command", &program),
            ("hook.marked.event", "post-index-change"),
            ("core.pager", &program),
            ("core.editor", &program),
            ("core.askPass", &program),
            ("core.sshCommand", &program),
            ("core.gitProxy", &program),
            ("credential.helper", &alias),
            ("pager.log", &program),
            ("pager.status", &program),
            ("diff.external", &program),
            ("diff.marked.command", &program),
            ("diff.marked.textconv", &program),
            ("gpg.program", &program),
            ("log.showSignature", "true"),
            ("commit.gpgSign", "true"),
            ("alias.status", &alias),
            ("alias.log", &alias),
            ("alias.cat-file", &alias),
            ("alias.diff-tree", &alias),
            ("alias.rev-parse", &alias),
        ] {
            assert!(setup(&git, &repo, &["config", key, value]), "{key}");
        }
        // The programs are live: Git's own `log` runs one.
        assert!(setup(&git, &repo, &["log", "-p", "-1"]));
        assert!(marker.exists(), "the fixture's program did not run");
        std::fs::remove_file(&marker).unwrap();

        std::fs::write(project.join("Assets/kept.lua"), "return { 2 }\n").unwrap();
        std::fs::write(project.join("Assets/new.lua"), "return {}\n").unwrap();
        let before = picture(&repo);
        let status = git.status(&project, &never()).unwrap();
        assert_eq!(status.changes.len(), 2);
        for row in &status.rows {
            for subject in super::super::subjects(&status, row) {
                let difference = git.difference(&project, &subject, &never()).unwrap();
                let super::super::Difference::Lines(lines) = difference else {
                    panic!("{subject:?}: {difference:?}")
                };
                assert_eq!(lines.added, 1);
            }
        }
        for file in [None, Some("Assets/kept.lua")] {
            let history = git.history(&project, file, 10, &never()).unwrap();
            assert_eq!(history.commits.len(), 2);
            let details = git.details(&project, &history.commits[0], &never());
            for file in details.unwrap().files {
                let subject = super::super::Subject {
                    old: file.old,
                    path: file.path,
                    new: super::super::Now::Commit(file.new),
                    staged: false,
                };
                git.difference(&project, &subject, &never()).unwrap();
            }
        }
        assert!(!marker.exists(), "a program of the repository ran");
        assert!(before == picture(&repo), "reading changed the repository");
    }
}
