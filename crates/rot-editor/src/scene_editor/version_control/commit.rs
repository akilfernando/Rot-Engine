//! Commits the ticked files and nothing else (P5B-304).
//!
//! Git is not asked to take files from the folder by their names: what a
//! name stands for then depends on what else is there. The commit is built
//! from the last one and the exact entries of the ticked files, in a copy of
//! the staged files, with the hooks run where `git commit` runs them. The
//! branch moves only when the finished commit holds exactly those entries.
use super::changes::{Change, Object};
use super::content::inside;
use super::hooks::Hooks;
use super::kept::Gate;
use super::repository::{find_key, Repository};
use super::staged::{from_top, Copies, Lock, Ticked};
use super::{run::Call, Failure, FileStatus, Git, Status};
use crate::strings::Text;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The longest message, in bytes: Windows allows a command 32 KiB in all.
pub(crate) const MAX_MESSAGE: usize = 8000;
/// The most lines of a hook's output shown, and characters of each.
const MAX_LINES: usize = 20;
const MAX_LINE: usize = 300;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Committed {
    /// The commit is made. `note` says what went wrong after it.
    Made { id: String, note: Option<String> },
    /// It would run these hooks, which nobody has agreed to yet. Nothing was
    /// done.
    Ask(Hooks),
}

/// The first key of the repository's own configuration that would make a
/// commit or a discard start a program, beyond those that refuse it for
/// reading. The same keys in the user's configuration are the user's own.
fn writing_key(config: &[u8]) -> Option<String> {
    find_key(config, |section, variable, _| match section {
        "filter" => variable == "smudge",
        // `gpg.program`, `gpg.ssh.program` and the like, and the command
        // that finds the key to sign with.
        "gpg" => matches!(variable, "program" | "defaultkeycommand"),
        _ => false,
    })
}

/// The last lines a hook or Git wrote.
fn said(messages: &str) -> String {
    let lines: Vec<String> = messages
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .map(|line| line.chars().take(MAX_LINE).collect())
        .collect();
    lines[lines.len().saturating_sub(MAX_LINES)..].join("\n")
}

/// Said when the branch moved and the staged files did not follow.
fn still_staged(error: std::io::Error) -> String {
    format!("{} {error}", Text::VersionControlStillStaged.plain())
}

/// What the person agreed to before a commit runs hooks, by fingerprint.
#[derive(Clone, Copy, Default)]
pub(crate) struct Agreed<'a> {
    /// An answer kept from an earlier commit.
    pub before: Option<&'a str>,
    /// The answer to a question that was open just now.
    pub now: Option<&'a str>,
}

impl Agreed<'_> {
    fn to(self, hooks: &Hooks) -> bool {
        let same = |answer: Option<&str>| answer == Some(hooks.fingerprint.as_str());
        same(self.now) || hooks.lasting && same(self.before)
    }
}

/// The changes for `files`, or why one of them cannot be written now.
/// `files` are relative to the project. `listed` is what the person looked
/// at: a file that is new, gone or another one since then is refused.
pub(super) fn chosen<'a>(
    changes: &'a [Change],
    files: &[String],
    listed: Option<&[Change]>,
) -> Result<Vec<&'a Change>, Failure> {
    fn by_name(changes: &[Change]) -> BTreeMap<&str, &Change> {
        changes.iter().map(|c| (c.path.as_str(), c)).collect()
    }
    let known = by_name(changes);
    let listed = listed.map(by_name);
    let ticked: HashSet<&str> = files.iter().map(String::as_str).collect();
    let mut names = HashSet::new();
    let mut chosen = Vec::new();
    for path in files {
        let change = *known
            .get(path.as_str())
            .ok_or_else(|| Failure::NotChanged(path.clone()))?;
        if change.kind == FileStatus::Conflict {
            return Err(Failure::Conflict(path.clone()));
        }
        if change.folder {
            return Err(Failure::Unsafe(path.clone()));
        }
        let other = listed.as_ref().is_some_and(|listed| {
            listed.get(path.as_str()).is_none_or(|seen| {
                (seen.kind, &seen.old, seen.stays) != (change.kind, &change.old, change.stays)
            })
        });
        if other {
            return Err(Failure::NotChanged(path.clone()));
        }
        if names.insert(change.path.as_str()) {
            chosen.push(change);
        }
        if change.kind == FileStatus::Deleted && change.old.is_none() {
            // Only staged: neither the folder nor the commit has it, so that
            // it is in nobody's way when it goes.
            continue;
        }
        // A file and a folder cannot have one name: where one took the
        // other's place, neither can go in, or back, without the other.
        let below = format!("{path}/");
        let below = known
            .range(below.as_str()..)
            .map(|(other, _)| *other)
            .take_while(|other| other.starts_with(&below));
        let above = path
            .match_indices('/')
            .map(|(end, _)| &path[..end])
            .filter(|folder| known.contains_key(folder));
        if let Some(other) = below.chain(above).find(|other| !ticked.contains(other)) {
            return Err(Failure::Below(other.to_owned()));
        }
    }
    Ok(chosen)
}

impl Git {
    /// The checks a commit and a discard share. Nothing is changed.
    pub(super) fn ready_to_write(
        &self,
        project: &Path,
        cancelled: &AtomicBool,
    ) -> Result<Repository, Failure> {
        let repository = self.repository(project, cancelled)?;
        if let Some(key) = writing_key(&repository.config) {
            return Err(Failure::Refused(key));
        }
        if let Some(busy) = self.busy(project, &repository, cancelled)? {
            return Err(Failure::Busy(busy));
        }
        if let Some(lock) = repository.lock() {
            return Err(Failure::Locked(lock));
        }
        Ok(repository)
    }

    pub(super) fn head(
        &self,
        project: &Path,
        cancelled: &AtomicBool,
    ) -> Result<Option<String>, Failure> {
        let output = self.call(
            project,
            Call {
                args: &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
                ..Call::default()
            },
            cancelled,
        )?;
        let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Ok((output.ok && !id.is_empty()).then_some(id))
    }

    /// The chosen branch as `git status` names it; `None` without one.
    fn branch(&self, project: &Path, cancelled: &AtomicBool) -> Result<Option<String>, Failure> {
        let call = Call {
            args: &["symbolic-ref", "--quiet", "HEAD"],
            ..Call::default()
        };
        let output = self.call(project, call, cancelled)?;
        let name = String::from_utf8_lossy(&output.stdout);
        let name = name.trim_end_matches('\n');
        let short = name.strip_prefix("refs/heads/").unwrap_or(name);
        Ok((output.ok && !short.is_empty()).then(|| short.to_owned()))
    }

    /// The author a commit made now has, for the hooks, which `git commit`
    /// tells it too. `None` when the user's Git settings hold no name or no
    /// e-mail address. It is neither kept nor shown.
    fn author(
        &self,
        project: &Path,
        cancelled: &AtomicBool,
    ) -> Result<Option<Vec<(&'static str, OsString)>>, Failure> {
        let mut author = None;
        for who in ["GIT_COMMITTER_IDENT", "GIT_AUTHOR_IDENT"] {
            let output = self.call(
                project,
                Call {
                    args: &["-c", "user.useConfigOnly=true", "var", who],
                    ..Call::default()
                },
                cancelled,
            )?;
            if !output.ok {
                return Ok(None);
            }
            // `Name <address> seconds zone`
            let line = String::from_utf8_lossy(&output.stdout)
                .trim_end()
                .to_owned();
            author = line.rsplit_once("> ").and_then(|(who, date)| {
                let (name, address) = who.rsplit_once('<')?;
                Some(vec![
                    ("GIT_AUTHOR_NAME", name.trim_end().into()),
                    ("GIT_AUTHOR_EMAIL", address.into()),
                    ("GIT_AUTHOR_DATE", format!("@{date}").into()),
                ])
            });
        }
        Ok(author)
    }

    /// The message as Git keeps it: no space at line ends, no empty lines
    /// around it. `None` when nothing is left.
    fn tidied(
        &self,
        project: &Path,
        message: Vec<u8>,
        cancelled: &AtomicBool,
    ) -> Result<Option<Vec<u8>>, Failure> {
        let output = self.call(
            project,
            Call {
                args: &["stripspace"],
                input: Some(message),
                ..Call::default()
            },
            cancelled,
        )?;
        if !output.ok {
            return Err(output.failure());
        }
        Ok(Some(output.stdout).filter(|message| !message.is_empty()))
    }

    /// Runs the hooks of one kind, as `git commit` does, and says what they
    /// wrote when one failed.
    fn run_hook(
        &self,
        repository: &Repository,
        (event, args): (&str, &[&str]),
        env: &[(&str, OsString)],
        cancelled: &AtomicBool,
    ) -> Result<Result<(), String>, Failure> {
        let mut all = vec!["hook", "run", "--ignore-missing", event];
        if !args.is_empty() {
            all.push("--");
            all.extend(args);
        }
        let output = self.call(
            &repository.top,
            Call {
                args: &all,
                env,
                hooks: true,
                timeout: Some(self.commit_timeout),
                ..Call::default()
            },
            cancelled,
        )?;
        Ok(if output.ok {
            Ok(())
        } else {
            Err(said(&output.messages))
        })
    }

    /// Commits `files`, relative to the project, with `message`. `listed` is
    /// what the person saw, and `agreed` what they said about the hooks.
    /// `gate` closes when the person stops waiting.
    #[allow(clippy::too_many_arguments)]
    pub fn commit(
        &self,
        project: &Path,
        files: &[String],
        listed: Option<&Status>,
        message: &str,
        agreed: Agreed<'_>,
        cancelled: &AtomicBool,
        gate: &Gate,
    ) -> Result<Committed, Failure> {
        let message = message.replace('\0', "");
        if files.is_empty() || message.trim().is_empty() || message.len() > MAX_MESSAGE {
            return Err(Failure::Failed(String::new()));
        }
        let repository = self.ready_to_write(project, cancelled)?;
        // From here to the end no other Git program changes what is staged.
        let mut lock = Lock::take(&repository)?;
        let status = self.status_of(project, &repository, cancelled)?;
        // A merge lets go of the staged files before it says that it goes on.
        if let Some(busy) = status.busy {
            return Err(Failure::Busy(busy));
        }
        // The person chose the branch as well, by the name the pane showed.
        let other = |seen: &&Status| {
            (seen.detached, &seen.branch) != (status.detached, &status.branch)
                || seen.detached && seen.head != status.head
        };
        if listed.as_ref().is_some_and(other) {
            return Err(Failure::OtherBranch(status.branch));
        }
        let changes = chosen(
            &status.changes,
            files,
            listed.map(|status| &status.changes[..]),
        )?;
        // No commit would hold its text, and nothing else does.
        let only_staged =
            |change: &&&Change| change.kind == FileStatus::Deleted && change.old.is_none();
        if let Some(change) = changes.iter().find(only_staged) {
            return Err(Failure::OnlyStaged(change.path.clone()));
        }
        let Some(author) = self.author(project, cancelled)? else {
            return Err(Failure::NoIdentity);
        };
        let quiet = self.no_named_hooks(project, cancelled)?;
        let hooks = self.hooks(project, &repository, cancelled)?;
        if let Some(hooks) = &hooks {
            if !self.runs_hooks(project, cancelled)? {
                return Err(Failure::Failed(Text::VersionControlOldGit.plain().into()));
            }
            if !agreed.to(hooks) {
                return Ok(Committed::Ask(hooks.clone()));
            }
        }

        // One nobody was asked about does not run.
        let hooks_changed = || Failure::Failed(Text::VersionControlHooksChanged.plain().into());
        let still_agreed = |agreed: Option<&Hooks>| match agreed {
            Some(_) if self.hooks(project, &repository, cancelled)?.as_ref() != agreed => {
                Err(hooks_changed())
            }
            _ => Ok(()),
        };

        // 1. The last commit with the ticked files as they are, and nothing
        // else, in a copy of the staged files.
        let head = status.head.as_deref();
        let base = self.base(project, head, cancelled)?;
        let copies = Copies::new(&repository)?;
        let entries = copies.copy(&repository, "commit")?;
        self.with_ticked(
            project,
            &repository,
            &entries,
            &base,
            &changes,
            &quiet,
            cancelled,
        )?;
        let expected = self.staged_against(&repository, &entries, &base, cancelled)?;
        let ticked: HashMap<Vec<u8>, FileStatus> = changes
            .iter()
            .map(|change| (from_top(&repository, &change.path), change.kind))
            .collect();
        let exact = expected.iter().all(|(path, (_, new))| {
            ticked.get(path).is_some_and(|kind| match new {
                None => *kind == FileStatus::Deleted,
                Some(new) => {
                    *kind != FileStatus::Deleted && (new.is_file() || new.mode == 0o120_000)
                }
            })
        });
        let not_exact = || Failure::Failed(Text::VersionControlNotExact.plain().into());
        if !exact {
            return Err(not_exact());
        }
        // And the reverse: each ticked file goes in, or none does.
        let left_out = changes
            .iter()
            .find(|change| !expected.contains_key(&from_top(&repository, &change.path)));
        if let Some(change) = left_out {
            return Err(if change.staged {
                Failure::StagedText(change.path.clone())
            } else {
                Failure::NotChanged(change.path.clone())
            });
        }
        let call = Call {
            args: &["write-tree"],
            settings: &quiet,
            ..Call::default()
        };
        let tree = self.with_index(&repository, &entries, call, cancelled)?;
        let tree = String::from_utf8_lossy(&tree).trim().to_owned();

        // 2. The staged files as they are after it: the ticked ones like the
        // commit, every other as it was.
        let after = copies.copy(&repository, "after")?;
        let held = changes
            .iter()
            .map(|change| (&change.path[..], change.kind != FileStatus::Deleted));
        let names = Ticked::new(&repository, held);
        self.follow(&repository, &after, &tree, &names, &quiet, cancelled)?;
        self.refresh(&repository, &after, &quiet, cancelled)?;

        // 3. The hooks see that copy, as those of `git commit` with names do.
        let subject = message.trim().lines().next().unwrap_or_default().to_owned();
        let Some(mut message) = self.tidied(project, message.into_bytes(), cancelled)? else {
            return Err(Failure::Failed(String::new()));
        };
        if let Some(hooks) = &hooks {
            self.refresh(&repository, &entries, &quiet, cancelled)?;
            let mut env = author.clone();
            env.push(("GIT_INDEX_FILE", entries.clone().into()));
            let failed = |error: std::io::Error| Failure::Failed(error.to_string());
            let file = repository.git_dir.join("COMMIT_EDITMSG");
            std::fs::write(&file, &message).map_err(failed)?;
            let name = file.display().to_string();
            for hook in [
                ("pre-commit", &[][..]),
                ("prepare-commit-msg", &[&name, "message"]),
                ("commit-msg", &[&name]),
            ] {
                // A hook can take long, and even write another one.
                still_agreed(Some(hooks))?;
                self.run_hook(&repository, hook, &env, cancelled)?
                    .map_err(Failure::NotCommitted)?;
            }
            let read = std::fs::read(&file).map_err(failed)?;
            message = self.tidied(project, read, cancelled)?.ok_or_else(|| {
                Failure::NotCommitted(Text::VersionControlNoMessage.plain().into())
            })?;
            let call = Call {
                args: &["write-tree"],
                settings: &quiet,
                ..Call::default()
            };
            // Git would take in what a hook adds. Nobody ticked that.
            let now = self.with_index(&repository, &entries, call, cancelled)?;
            if String::from_utf8_lossy(&now).trim() != tree {
                return Err(Failure::Failed(
                    Text::VersionControlHookAdded.plain().into(),
                ));
            }
        }

        // 4. The commit, which no branch holds yet, and what is in it.
        let id = self.write_commit(project, &tree, head, message, &author, cancelled)?;
        if self.between(project, &base, &id, cancelled)? != expected {
            return Err(not_exact());
        }

        // 5. The branch moves, if it still is where it was. The staged files
        // follow with a new name only: were they to stay behind, the next
        // commit made elsewhere would undo this one.
        lock.write(&after)
            .map_err(|error| Failure::Failed(error.to_string()))?;
        still_agreed(hooks.as_ref())?;
        // Neither a merge that begins nor a new branch asks for the lock.
        if let Some(busy) = self.busy(project, &repository, cancelled)? {
            return Err(Failure::Busy(busy));
        }
        let branch = self.branch(project, cancelled)?;
        if branch.as_ref() != (!status.detached).then_some(&status.branch) {
            let detached = || Text::VersionControlNoBranch.plain().into();
            return Err(Failure::OtherBranch(branch.unwrap_or_else(detached)));
        }
        if !lock.ours() {
            return Err(Failure::Failed(Text::VersionControlLockLost.plain().into()));
        }
        if cancelled.load(Relaxed) || !gate.enter() {
            return Err(Failure::Failed(Text::VersionControlStopped.plain().into()));
        }
        let kind = if head.is_some() { "" } else { " (initial)" };
        let reason = format!("commit{kind}: {subject}");
        let none = "0".repeat(id.len());
        let moved = self.call(
            project,
            Call {
                args: &[
                    "update-ref",
                    "-m",
                    &reason,
                    "HEAD",
                    &id,
                    head.unwrap_or(&none),
                ],
                timeout: Some(self.commit_timeout),
                // Without hooks to run, they stay off: one that appeared
                // since the look was not asked about.
                hooks: hooks.is_some(),
                settings: if hooks.is_some() { &[] } else { &quiet },
                ..Call::default()
            },
            cancelled,
        );
        let killed = match &moved {
            Err(failure @ Failure::HooksKilled(_)) => Some(failure.text()),
            _ => None,
        };
        // Git said that the branch moved, or the branch says so.
        let now = if matches!(&moved, Ok(output) if output.ok) {
            Some(id.clone())
        } else {
            match self.head(project, &AtomicBool::new(false)) {
                Ok(now) if now.is_some() || head.is_none() => now,
                // It may have moved. Staged files that are ahead of it do no
                // harm; ones that are behind would undo the commit.
                _ => {
                    let left = lock.install().err().map(still_staged);
                    let notes: Vec<_> = killed.into_iter().chain(left).collect();
                    return Err(Failure::Unsure(id, notes.join("\n")));
                }
            }
        };
        if now.as_deref() != Some(&id) {
            return Err(match moved {
                Err(failure) => failure,
                Ok(_) if now.as_deref() != head => Failure::HeadMoved,
                Ok(output) => Failure::NotCommitted(said(&output.messages)),
            });
        }

        // 6. The commit is made. Nothing after it can make it look failed.
        let mut notes: Vec<_> = killed.into_iter().collect();
        // What `git merge --squash` left for this commit's message. `git
        // commit` takes it away too, or the next one would start with it.
        // Unless a merge began just now and the message is its own.
        if matches!(
            self.busy(project, &repository, &AtomicBool::new(false)),
            Ok(None)
        ) {
            for name in ["SQUASH_MSG", "MERGE_MSG"] {
                let _ = std::fs::remove_file(repository.git_dir.join(name));
            }
        }
        if let Err(error) = lock.install() {
            notes.push(still_staged(error));
        }
        if hooks.is_some() {
            let mut env = author;
            env.push(("GIT_INDEX_FILE", repository.git_dir.join("index").into()));
            for hook in [("post-index-change", &["0", "0"][..]), ("post-commit", &[])] {
                if let Err(failure) = still_agreed(hooks.as_ref()) {
                    // The commit is made, so the usual words do not fit.
                    notes.push(if failure == hooks_changed() {
                        Text::VersionControlHooksLeftOut.plain().into()
                    } else {
                        failure.text()
                    });
                    break;
                }
                match self.run_hook(&repository, hook, &env, cancelled) {
                    Ok(Ok(())) => {}
                    Ok(Err(said)) => notes.push(said),
                    Err(failure) => notes.push(failure.text()),
                }
            }
        }
        notes.retain(|note| !note.is_empty());
        Ok(Committed::Made {
            id,
            note: (!notes.is_empty()).then(|| notes.join("\n")),
        })
    }

    /// Makes `index`, a copy of the staged files, the last commit with the
    /// changes of the ticked files and nothing else.
    #[allow(clippy::too_many_arguments)]
    fn with_ticked(
        &self,
        project: &Path,
        repository: &Repository,
        index: &Path,
        base: &str,
        changes: &[&Change],
        quiet: &[(String, String)],
        cancelled: &AtomicBool,
    ) -> Result<(), Failure> {
        let call = |args| Call {
            args,
            settings: quiet,
            ..Call::default()
        };
        // A conflict anywhere, also outside the project, stops a commit.
        let args = call(&["ls-files", "-u", "-z"]);
        let unmerged = self.with_index(repository, index, args, cancelled)?;
        if let Some(name) = unmerged.split(|byte| *byte == b'\t').nth(1) {
            let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
            let name = String::from_utf8_lossy(name).into_owned();
            return Err(Failure::Conflict(name));
        }
        let staged = self.staged_against(repository, index, base, cancelled)?;
        let args = ["read-tree", "-i", "-m", base];
        self.with_index(repository, index, call(&args), cancelled)?;
        // What was staged says whether a file is a program, or a link, where
        // the folder cannot. Its content is read from the folder below.
        let mut set: Vec<(Vec<u8>, Option<&Object>)> = Vec::new();
        let mut add = Vec::new();
        for change in changes {
            let path = from_top(repository, &change.path);
            if change.kind == FileStatus::Deleted {
                set.push((path, None));
                continue;
            }
            let file = inside(project, &change.path)
                .ok_or_else(|| Failure::Unsafe(change.path.clone()))?;
            if !file
                .symlink_metadata()
                .is_ok_and(|found| found.is_file() || found.is_symlink())
            {
                return Err(Failure::NotChanged(change.path.clone()));
            }
            add.extend_from_slice(&path);
            add.push(0);
            if let Some((_, Some(now))) = staged.get(&path) {
                set.push((path, Some(now)));
            }
        }
        let entries = set.iter().map(|(path, object)| (&path[..], *object));
        self.set_staged(repository, index, entries, base, quiet, cancelled)?;
        if add.is_empty() {
            return Ok(());
        }
        // Without `--replace` a name in the way ends it instead of going.
        let mut call = call(&["update-index", "--add", "-z", "--stdin"]);
        call.input = Some(add);
        self.with_index(repository, index, call, cancelled)?;
        Ok(())
    }

    /// Writes a commit that no branch holds.
    fn write_commit(
        &self,
        project: &Path,
        tree: &str,
        parent: Option<&str>,
        message: Vec<u8>,
        author: &[(&'static str, OsString)],
        cancelled: &AtomicBool,
    ) -> Result<String, Failure> {
        let sign = self.call(
            project,
            Call {
                args: &["config", "--type=bool", "--get", "commit.gpgSign"],
                ..Call::default()
            },
            cancelled,
        )?;
        let mut args = vec![
            // Never a name made up from the computer's.
            "-c",
            "user.useConfigOnly=true",
            "-c",
            "i18n.commitEncoding=UTF-8",
            "commit-tree",
        ];
        if sign.stdout.starts_with(b"true") {
            args.push("-S");
        }
        if let Some(parent) = parent {
            args.extend(["-p", parent]);
        }
        args.extend(["-F", "-", tree]);
        let output = self.call(
            project,
            Call {
                args: &args,
                env: author,
                input: Some(message),
                timeout: Some(self.commit_timeout),
                ..Call::default()
            },
            cancelled,
        )?;
        if !output.ok {
            return Err(Failure::NotCommitted(said(&output.messages)));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }
}

#[cfg(test)]
#[path = "commit_tests.rs"]
pub(super) mod tests;
