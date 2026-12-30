//! Commits the ticked files and nothing else (P5B-304).
//!
//! `git commit --only` takes the files from the folder as they are and
//! leaves what else is staged as it was. A file Git does not know is made
//! known by name first, and forgotten again when the commit is not made.
use super::changes::Change;
use super::hooks::Hooks;
use super::repository::{find_key, Repository};
use super::{run::Call, Failure, FileStatus, Git};
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// The longest message, in bytes: Windows allows a command 32 KiB in all.
pub(crate) const MAX_MESSAGE: usize = 8000;
/// The most lines of a hook's output shown.
const MAX_LINES: usize = 20;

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
    let lines: Vec<&str> = messages
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect();
    lines[lines.len().saturating_sub(MAX_LINES)..].join("\n")
}

/// Paths for `--pathspec-from-file=- --pathspec-file-nul`: each a literal
/// name from the repository's top folder. The marks stand in the names and
/// not in the environment, which the hooks inherit.
pub(super) fn pathspecs<'a>(
    repository: &Repository,
    paths: impl IntoIterator<Item = &'a String>,
) -> Vec<u8> {
    let mut specs = Vec::new();
    for path in paths {
        specs.extend_from_slice(b":(top,literal)");
        specs.extend_from_slice(repository.prefix.as_bytes());
        specs.extend_from_slice(path.as_bytes());
        specs.push(0);
    }
    specs
}

/// The changes for `files`, or why one of them cannot be written now.
/// `files` are relative to the project.
pub(super) fn chosen<'a>(
    changes: &'a [Change],
    files: &[String],
) -> Result<Vec<&'a Change>, Failure> {
    let ticked: HashSet<&str> = files.iter().map(String::as_str).collect();
    let mut chosen = Vec::new();
    for path in files {
        // The earlier name of a staged move is part of its change.
        let change = changes
            .iter()
            .find(|change| change.path == *path || change.from.as_ref() == Some(path))
            .ok_or_else(|| Failure::NotChanged(path.clone()))?;
        if change.kind == FileStatus::Conflict {
            return Err(Failure::Conflict(path.clone()));
        }
        if change.folder {
            return Err(Failure::Unsafe(path.clone()));
        }
        if change
            .from
            .as_ref()
            .is_some_and(|from| !ticked.contains(from.as_str()))
        {
            return Err(Failure::NotChanged(path.clone()));
        }
        // Git takes a name for everything below it. A file that took the
        // place of a folder, or the other way round, would bring in files
        // that are not ticked.
        let below = format!("{path}/");
        if let Some(other) = changes
            .iter()
            .find(|other| other.path.starts_with(&below) && !ticked.contains(other.path.as_str()))
        {
            return Err(Failure::Below(other.path.clone()));
        }
        if chosen
            .iter()
            .all(|known: &&Change| known.path != change.path)
        {
            chosen.push(change);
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
        if let Some(busy) = repository.busy() {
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

    /// Whether the user's Git settings hold a name and an e-mail address.
    /// They are neither kept nor shown.
    fn knows_the_user(&self, project: &Path, cancelled: &AtomicBool) -> Result<bool, Failure> {
        for who in ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"] {
            let output = self.call(
                project,
                Call {
                    args: &["-c", "user.useConfigOnly=true", "var", who],
                    ..Call::default()
                },
                cancelled,
            )?;
            if !output.ok {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Commits `files`, relative to the project, with `message`. `approved`
    /// is the fingerprint of the hooks the person agreed to run.
    pub fn commit(
        &self,
        project: &Path,
        files: &[String],
        message: &str,
        approved: Option<&str>,
        cancelled: &AtomicBool,
    ) -> Result<Committed, Failure> {
        let message = message.replace('\0', "");
        if files.is_empty() || message.trim().is_empty() || message.len() > MAX_MESSAGE {
            return Err(Failure::Failed(String::new()));
        }
        let repository = self.ready_to_write(project, cancelled)?;
        let status = self.status_of(project, &repository, cancelled)?;
        let changes = chosen(&status.changes, files)?;
        if !self.knows_the_user(project, cancelled)? {
            return Err(Failure::NoIdentity);
        }
        let quiet = self.no_named_hooks(project, cancelled)?;
        let hooks = self.hooks(project, &repository, cancelled)?;
        if let Some(hooks) = &hooks {
            if approved != Some(hooks.fingerprint.as_str()) {
                return Ok(Committed::Ask(hooks.clone()));
            }
        }
        let before = self.head(project, cancelled)?;

        let new: Vec<String> = changes
            .iter()
            .filter(|change| change.untracked && change.old.is_none())
            .map(|change| change.path.clone())
            .collect();
        if !new.is_empty() {
            let output = self.call(
                project,
                Call {
                    args: &[
                        "add",
                        "--intent-to-add",
                        "--pathspec-from-file=-",
                        "--pathspec-file-nul",
                    ],
                    input: Some(pathspecs(&repository, &new)),
                    settings: &quiet,
                    pathspec_marks: true,
                    ..Call::default()
                },
                cancelled,
            )?;
            if !output.ok {
                return Err(output.failure());
            }
        }

        let message = format!("--message={message}");
        let mut args = vec![
            // Never a name made up from the computer's.
            "-c",
            "user.useConfigOnly=true",
            // Tidying the repository can take long and is not asked for.
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
            "-c",
            "i18n.commitEncoding=UTF-8",
        ];
        args.extend([
            "commit",
            "--quiet",
            "--only",
            "--cleanup=whitespace",
            &message,
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ]);
        let result = self.call(
            project,
            Call {
                args: &args,
                input: Some(pathspecs(&repository, files)),
                timeout: Some(self.commit_timeout),
                // Without hooks to run, they stay off: one that appeared
                // since the look was not asked about.
                hooks: hooks.is_some(),
                settings: if hooks.is_some() { &[] } else { &quiet },
                pathspec_marks: true,
                ..Call::default()
            },
            cancelled,
        );
        // What the branch says counts: a hook that runs after the commit
        // can fail or never end.
        let after = self.head(project, &AtomicBool::new(false))?;
        if let Some(id) = after.filter(|after| before.as_ref() != Some(after)) {
            let note = match result {
                Ok(output) if output.ok => None,
                Ok(output) => Some(said(&output.messages)),
                Err(failure) => Some(failure.text()),
            };
            return Ok(Committed::Made { id, note });
        }
        if !new.is_empty() {
            let mut names = Vec::new();
            for path in &new {
                names.extend_from_slice(repository.prefix.as_bytes());
                names.extend_from_slice(path.as_bytes());
                names.push(0);
            }
            // When this fails the file stays known by name, which changes
            // neither the file nor a later commit.
            let _ = self.call(
                &repository.top,
                Call {
                    args: &["update-index", "--force-remove", "-z", "--stdin"],
                    input: Some(names),
                    settings: &quiet,
                    ..Call::default()
                },
                &AtomicBool::new(false),
            );
        }
        match result {
            Err(failure) => Err(failure),
            Ok(output) if output.messages.contains("index.lock") => Err(repository
                .lock()
                .map_or_else(|| output.failure(), Failure::Locked)),
            Ok(output) => Err(Failure::NotCommitted(said(&output.messages))),
        }
    }
}

#[cfg(test)]
#[path = "commit_tests.rs"]
pub(super) mod tests;
