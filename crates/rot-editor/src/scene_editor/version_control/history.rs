//! The commits of the project or of one file, and what each changed.
//! Reading only.
use super::changes::Object;
use super::{run::Call, Failure, FileStatus, Git};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// How long Git may look through the commits.
const TIMEOUT: Duration = Duration::from_secs(30);
/// The most files of one commit listed.
pub(crate) const MAX_FILES: usize = 5000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    /// When it was written, in seconds from 1970, UTC.
    pub time: i64,
    pub author: String,
    /// The first line of the message.
    pub subject: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct History {
    /// The newest first.
    pub commits: Vec<Commit>,
    /// There are older ones.
    pub more: bool,
}

/// A file one commit changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommitFile {
    pub path: String,
    pub from: Option<String>,
    pub kind: FileStatus,
    pub old: Option<Object>,
    pub new: Option<Object>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Details {
    pub message: String,
    pub files: Vec<CommitFile>,
    /// More files than are listed.
    pub more: bool,
}

fn parse_log(output: &[u8]) -> Vec<Commit> {
    output
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let entry = String::from_utf8_lossy(entry);
            let mut fields = entry.trim_start_matches('\n').splitn(5, '\u{1f}');
            Some(Commit {
                id: fields.next().filter(|id| !id.is_empty())?.to_owned(),
                parents: fields
                    .next()?
                    .split_ascii_whitespace()
                    .map(str::to_owned)
                    .collect(),
                time: fields.next()?.parse().ok()?,
                author: fields.next()?.to_owned(),
                subject: fields.next()?.to_owned(),
            })
        })
        .collect()
}

/// Parses `git diff-tree -r -z --raw` output.
fn parse_files(output: &[u8], prefix: &str) -> Vec<CommitFile> {
    let mut parts = output.split(|byte| *byte == 0).map(String::from_utf8_lossy);
    let mut files = Vec::new();
    while let Some(header) = parts.next() {
        let Some(header) = header.strip_prefix(':') else {
            continue;
        };
        let fields: Vec<_> = header.split(' ').collect();
        let [old_mode, new_mode, old, new, status] = fields[..] else {
            break;
        };
        let Some(first) = parts.next() else { break };
        let kind = match status.as_bytes().first() {
            Some(b'A') => FileStatus::New,
            Some(b'D') => FileStatus::Deleted,
            Some(b'R') => FileStatus::Renamed,
            Some(b'C') => FileStatus::New,
            _ => FileStatus::Modified,
        };
        let two = matches!(status.as_bytes().first(), Some(b'R' | b'C'));
        let path = if two {
            let Some(second) = parts.next() else { break };
            second
        } else {
            first.clone()
        };
        let inside = |path: &str| path.strip_prefix(prefix).map(str::to_owned);
        let Some(path) = inside(&path) else { continue };
        files.push(CommitFile {
            path,
            from: (kind == FileStatus::Renamed)
                .then(|| inside(&first))
                .flatten(),
            kind,
            old: Object::read(old_mode, old).filter(|_| kind != FileStatus::New),
            new: Object::read(new_mode, new),
        });
    }
    files
}

impl Git {
    /// The newest commits that changed the project, or `file` alone under
    /// the names it had; at most `most`.
    pub fn history(
        &self,
        project: &Path,
        file: Option<&str>,
        most: usize,
        cancelled: &AtomicBool,
    ) -> Result<History, Failure> {
        let repository = self.repository(project, cancelled)?;
        let head = self.call(
            project,
            Call {
                args: &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
                ..Call::default()
            },
            cancelled,
        )?;
        if !head.ok {
            // No commit yet.
            return Ok(History::default());
        }
        let count = format!("--max-count={}", most.saturating_add(1));
        let mut args = vec![
            "log",
            "-z",
            "--no-show-signature",
            "--no-ext-diff",
            "--no-textconv",
            "--encoding=UTF-8",
            "--format=%H%x1f%P%x1f%at%x1f%an%x1f%s",
            &count,
        ];
        if let Some(file) = file {
            args.extend(["--follow", "HEAD", "--", file]);
        } else if repository.prefix.is_empty() {
            args.extend(["HEAD", "--"]);
        } else {
            args.extend(["HEAD", "--", "."]);
        }
        let output = self.call(
            project,
            Call {
                args: &args,
                timeout: Some(TIMEOUT),
                ..Call::default()
            },
            cancelled,
        )?;
        if !output.ok {
            return Err(output.failure());
        }
        let mut commits = parse_log(&output.stdout);
        let more = commits.len() > most;
        commits.truncate(most);
        Ok(History { commits, more })
    }

    /// The message of a commit and the project's files it changed. A merge
    /// is compared with the first commit it joined.
    pub fn details(
        &self,
        project: &Path,
        commit: &Commit,
        cancelled: &AtomicBool,
    ) -> Result<Details, Failure> {
        let repository = self.repository(project, cancelled)?;
        let message = self.read(
            project,
            &[
                "log",
                "--max-count=1",
                "--no-show-signature",
                "--no-ext-diff",
                "--no-textconv",
                "--encoding=UTF-8",
                "--format=%B",
                &commit.id,
                "--",
            ],
            cancelled,
        )?;
        let mut args = vec![
            "diff-tree",
            "-r",
            "-z",
            "-M",
            "--raw",
            "--no-abbrev",
            "--no-ext-diff",
            "--no-textconv",
            "--no-commit-id",
            "--root",
        ];
        args.extend(commit.parents.first().map(String::as_str));
        args.extend([commit.id.as_str(), "--", "."]);
        let output = self.call(
            project,
            Call {
                args: &args,
                timeout: Some(TIMEOUT),
                ..Call::default()
            },
            cancelled,
        )?;
        if !output.ok {
            return Err(output.failure());
        }
        let mut files = parse_files(&output.stdout, &repository.prefix);
        let more = files.len() > MAX_FILES;
        files.truncate(MAX_FILES);
        Ok(Details {
            message: String::from_utf8_lossy(&message).trim_end().to_owned(),
            files,
            more,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{isolated_git, setup};
    use super::super::{Difference, Now, Subject};
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn commit(git: &Git, folder: &Path, message: &str) {
        assert!(setup(git, folder, &["add", "-A"]));
        assert!(setup(git, folder, &["commit", "-q", "-m", message]));
    }

    fn project(root: &Path, git: &Git) -> PathBuf {
        let project = root.join("game");
        fs::create_dir_all(project.join("Assets")).unwrap();
        assert!(setup(git, &project, &["init", "-q", "-b", "main"]));
        project
    }

    fn difference(git: &Git, project: &Path, file: &CommitFile) -> Difference {
        let subject = Subject {
            old: file.old.clone(),
            path: file.path.clone(),
            new: Now::Commit(file.new.clone()),
            staged: false,
        };
        git.difference(project, &subject, &never()).unwrap()
    }

    #[test]
    fn history_lists_the_newest_first_and_says_when_there_are_more() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = project(root.path(), &git);
        let read = |file: Option<&str>, most| git.history(&project, file, most, &never()).unwrap();
        // Nothing is committed yet.
        fs::write(project.join("Assets/a.lua"), "return 1\n").unwrap();
        assert_eq!(read(None, 10), History::default());

        commit(&git, &project, "Start");
        fs::write(project.join("Assets/b.lua"), "return 2\n").unwrap();
        commit(&git, &project, "Add b\n\nIt opens the gate.");
        fs::rename(project.join("Assets/a.lua"), project.join("Assets/c.lua")).unwrap();
        commit(&git, &project, "Move a");

        let all = read(None, 10);
        let subjects = |history: &History| -> Vec<String> {
            let subjects = history.commits.iter().map(|commit| commit.subject.clone());
            subjects.collect()
        };
        assert_eq!(subjects(&all), ["Move a", "Add b", "Start"]);
        assert!(!all.more);
        assert_eq!(all.commits[0].author, "Rot Test");
        assert_eq!(all.commits[0].parents, [all.commits[1].id.clone()]);
        assert!(all.commits[0].time > 1_700_000_000);
        let two = read(None, 2);
        assert_eq!(subjects(&two), ["Move a", "Add b"]);
        assert!(two.more);
        // A file's history goes on under its earlier name.
        assert_eq!(
            subjects(&read(Some("Assets/c.lua"), 10)),
            ["Move a", "Start"]
        );

        let details = git.details(&project, &all.commits[1], &never()).unwrap();
        assert_eq!(details.message, "Add b\n\nIt opens the gate.");
        assert_eq!(details.files.len(), 1);
        assert_eq!(details.files[0].path, "Assets/b.lua");
        assert_eq!(details.files[0].kind, FileStatus::New);
        let Difference::Lines(lines) = difference(&git, &project, &details.files[0]) else {
            panic!("not lines")
        };
        assert_eq!((lines.added, lines.removed), (1, 0));
        let moved = git.details(&project, &all.commits[0], &never()).unwrap();
        assert_eq!(moved.files.len(), 1, "{moved:?}");
        assert_eq!(moved.files[0].kind, FileStatus::Renamed);
        assert_eq!(moved.files[0].from.as_deref(), Some("Assets/a.lua"));
        // The first commit has nothing before it.
        let start = git.details(&project, &all.commits[2], &never()).unwrap();
        assert_eq!(start.files[0].kind, FileStatus::New);
    }

    #[test]
    fn a_project_inside_a_larger_repository_sees_only_its_own_commits() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let repo = root.path().join("repo");
        let project = repo.join("games/yard");
        fs::create_dir_all(&project).unwrap();
        assert!(setup(&git, &repo, &["init", "-q", "-b", "main"]));
        fs::write(repo.join("other.txt"), "1").unwrap();
        commit(&git, &repo, "Elsewhere");
        fs::write(repo.join("other.txt"), "2").unwrap();
        fs::write(project.join("*.lua"), "return 1\n").unwrap();
        fs::write(project.join("a.lua"), "return 1\n").unwrap();
        commit(&git, &repo, "Both");
        fs::write(project.join("a.lua"), "return 2\n").unwrap();
        commit(&git, &repo, "Only a");
        let history = git.history(&project, None, 10, &never()).unwrap();
        let subjects: Vec<_> = history.commits.iter().map(|c| c.subject.as_str()).collect();
        assert_eq!(subjects, ["Only a", "Both"]);
        let details = git
            .details(&project, &history.commits[1], &never())
            .unwrap();
        let mut paths: Vec<_> = details.files.iter().map(|file| &*file.path).collect();
        paths.sort_unstable();
        assert_eq!(paths, ["*.lua", "a.lua"]);
        // A star in a file's name is only a star.
        let star = git.history(&project, Some("*.lua"), 10, &never()).unwrap();
        assert_eq!(star.commits.len(), 1, "{star:?}");
    }

    #[test]
    fn a_merge_shows_what_it_brought_in() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = project(root.path(), &git);
        fs::write(project.join("a.lua"), "return 1\n").unwrap();
        commit(&git, &project, "Start");
        assert!(setup(&git, &project, &["checkout", "-q", "-b", "side"]));
        fs::write(project.join("side.lua"), "return 1\n").unwrap();
        commit(&git, &project, "Side");
        assert!(setup(&git, &project, &["checkout", "-q", "main"]));
        fs::write(project.join("main.lua"), "return 1\n").unwrap();
        commit(&git, &project, "Main");
        assert!(setup(
            &git,
            &project,
            &["merge", "-q", "--no-ff", "-m", "Join", "side"]
        ));
        let history = git.history(&project, None, 10, &never()).unwrap();
        assert_eq!(history.commits.len(), 4);
        assert_eq!(history.commits[0].parents.len(), 2);
        let details = git
            .details(&project, &history.commits[0], &never())
            .unwrap();
        assert_eq!(details.files.len(), 1);
        assert_eq!(details.files[0].path, "side.lua");
    }
}
