//! Takes chosen files back to the last commit. What they hold now is kept
//! on this computer first; `kept.rs` does the exchange.
use super::changes::{Change, Object};
use super::commit::chosen;
use super::content::LargeFile;
use super::kept::{self, Becomes, Gate, Item, Kept, Note};
use super::staged::{Copies, Lock, Ticked};
use super::{run::Call, Failure, Git, Repository, Status};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};
use std::time::Duration;

/// How long writing one file of the last commit may take.
const FILE_TIMEOUT: Duration = Duration::from_secs(120);

pub(crate) struct Discard {
    /// Relative to the project root.
    pub files: Vec<String>,
    /// The changes the person looked at.
    pub listed: Option<Arc<Status>>,
    /// Scenes with unsaved work, by file name, with their text.
    pub unsaved: Vec<(String, Vec<u8>)>,
    /// In seconds from 1970, UTC.
    pub time: i64,
}

const ATTRIBUTES: &str = ".gitattributes";

/// Where Git reads the attributes that say how a file is written: its line
/// endings and its filters. That is the folder, and for a missing file the
/// staged one. When some of these files go back too, neither is right until
/// everything is done. A folder with nothing but the attribute files as they
/// will be, and a copy of the staged files as they will be, stand in.
struct Attributes {
    folder: tempfile::TempDir,
    _copies: Copies,
    env: Vec<(&'static str, OsString)>,
}

/// What writing one file of the last commit takes.
struct Source {
    git: Git,
    repository: Repository,
    attributes: Option<Attributes>,
    cancelled: Arc<AtomicBool>,
}

impl Source {
    fn call<'a>(&'a self, call: Call<'a>) -> Result<super::run::Output, Failure> {
        let (folder, env) = match &self.attributes {
            Some(attributes) => (attributes.folder.path(), &attributes.env[..]),
            None => (self.repository.top.as_path(), &[][..]),
        };
        self.git.call(folder, Call { env, ..call }, &self.cancelled)
    }

    /// Whether Git LFS looks after `path`.
    fn large(&self, path: &str) -> Result<bool, Failure> {
        let name = format!("{}{path}", self.repository.prefix);
        let output = self.call(Call {
            args: &["check-attr", "-z", "filter", "--", &name],
            ..Call::default()
        })?;
        if !output.ok {
            return Err(output.failure());
        }
        Ok(output.stdout.split(|byte| *byte == 0).nth(2) == Some(b"lfs"))
    }

    /// Writes a file of the last commit as Git would check it out: line
    /// endings and the user's own filters included. A file of Git LFS comes
    /// from this computer's store, so that nothing is downloaded.
    fn write(&self, path: &str, object: &Object, mut file: File) -> Result<(), Failure> {
        let small = self.call(Call {
            args: &["cat-file", "blob", &object.id],
            limit: Some(2048),
            ..Call::default()
        })?;
        if !small.ok {
            return Err(Failure::NotHere(path.to_owned()));
        }
        // A note in place of a file: Git LFS itself would download what it
        // stands for, with a program the repository can name. It reads a
        // note with space around it too.
        let note = small.stdout.trim_ascii_start();
        if note.starts_with(b"version ") && self.large(path)? {
            let missing = || Failure::NotHere(path.to_owned());
            let large = LargeFile::read(note.trim_ascii_end())
                .filter(|_| !small.longer)
                .ok_or_else(missing)?;
            let mut stored = large.open(&self.repository).ok_or_else(missing)?;
            let sha256 = kept::copy(&mut stored, &mut file, &self.cancelled)
                .map_err(|error| Failure::Failed(format!("{path}: {error}")))?;
            return if sha256 == large.sha256 {
                Ok(())
            } else {
                Err(missing())
            };
        }
        let name = format!("--path={}{path}", self.repository.prefix);
        let output = self.call(Call {
            args: &["cat-file", "--filters", &name, &object.id],
            output: Some(file),
            timeout: Some(FILE_TIMEOUT),
            // Whatever the file holds, Git LFS is not started.
            settings: &[
                ("filter.lfs.smudge".into(), String::new()),
                ("filter.lfs.process".into(), String::new()),
                ("filter.lfs.required".into(), "false".into()),
            ],
            ..Call::default()
        })?;
        if output.ok {
            Ok(())
        } else {
            Err(output.failure())
        }
    }
}

impl Git {
    /// The attribute files as they are once `files` went back, for each
    /// folder above one of them.
    #[allow(clippy::too_many_arguments)]
    fn attributes(
        &self,
        project: &Path,
        repository: &Repository,
        files: &[(String, Option<Object>)],
        base: &str,
        ticked: &Ticked,
        quiet: &[(String, String)],
        cancelled: &AtomicBool,
    ) -> Result<Attributes, Failure> {
        let error = |error: std::io::Error| Failure::Failed(error.to_string());
        let folder = tempfile::tempdir().map_err(error)?;
        let mut wanted = HashSet::new();
        for (path, old) in files {
            if old.is_some() {
                let path = format!("{}{path}", repository.prefix);
                wanted.insert(ATTRIBUTES.to_owned());
                let folders = path.match_indices('/').map(|(end, _)| &path[..=end]);
                wanted.extend(folders.map(|folder| format!("{folder}{ATTRIBUTES}")));
            }
        }
        for name in wanted {
            let goes = name
                .strip_prefix(repository.prefix.as_str())
                .and_then(|path| files.iter().find(|(file, _)| file == path));
            let present = repository.top.join(&name);
            let text = match goes {
                Some((_, None)) => continue,
                Some((path, Some(object))) => {
                    let output = self.call(
                        project,
                        Call {
                            args: &["cat-file", "blob", &object.id],
                            ..Call::default()
                        },
                        cancelled,
                    )?;
                    if !output.ok {
                        return Err(Failure::NotHere(path.clone()));
                    }
                    output.stdout
                }
                // Git does not follow a link here either.
                None if present.symlink_metadata().is_ok_and(|file| file.is_file()) => {
                    std::fs::read(&present).map_err(error)?
                }
                None => continue,
            };
            let file = folder.path().join(&name);
            std::fs::create_dir_all(file.parent().expect("a folder")).map_err(error)?;
            std::fs::write(file, text).map_err(error)?;
        }
        let copies = Copies::new(repository)?;
        let index = copies.copy(repository, "attributes")?;
        self.follow(repository, &index, base, ticked, quiet, cancelled)?;
        let env = vec![
            ("GIT_DIR", repository.git_dir.clone().into()),
            ("GIT_WORK_TREE", folder.path().into()),
            ("GIT_INDEX_FILE", index.into()),
        ];
        Ok(Attributes {
            folder,
            _copies: copies,
            env,
        })
    }

    /// Takes `files` back to the last commit, after a copy of each is below
    /// `store`. Either all of them are, or the project is as it was. `gate`
    /// closes when the person stops waiting for the copies.
    pub fn discard(
        &self,
        project: &Path,
        store: &Path,
        request: &Discard,
        cancelled: &Arc<AtomicBool>,
        gate: &Gate,
    ) -> Result<Option<Kept>, Failure> {
        if request.files.is_empty() {
            return Err(Failure::Failed(String::new()));
        }
        let repository = self.ready_to_write(project, cancelled)?;
        let status = self.status_of(project, &repository, cancelled)?;
        let changes = chosen(
            &status.changes,
            &request.files,
            request.listed.as_deref().map(|status| &status.changes[..]),
        )?;
        let quiet = self.no_named_hooks(project, cancelled)?;

        let files: Vec<(String, Option<Object>)> = changes
            .iter()
            .map(|change| (change.path.clone(), change.old.clone()))
            .collect();
        let held = files.iter().map(|(path, old)| (&path[..], old.is_some()));
        let ticked = Ticked::new(&repository, held);
        let base = self.base(project, status.head.as_deref(), cancelled)?;
        // The commit does not hold these, and the folder may not either.
        let waiting: Vec<(String, Object)> = changes
            .iter()
            .filter_map(|change| Some((change.path.clone(), change.waiting.clone()?)))
            .collect();
        let waiting_names: Vec<String> = waiting.iter().map(|(path, _)| path.clone()).collect();
        let write_staged = |path: &str, file: File| {
            let object = waiting.iter().find(|(waiting, _)| waiting == path);
            let object = object.ok_or_else(|| Failure::NotHere(path.to_owned()))?;
            let output = self.call(
                project,
                Call {
                    args: &["cat-file", "blob", &object.1.id],
                    output: Some(file),
                    timeout: Some(FILE_TIMEOUT),
                    ..Call::default()
                },
                cancelled,
            )?;
            if output.ok {
                Ok(())
            } else {
                Err(Failure::NotHere(path.to_owned()))
            }
        };
        let is_attributes = |path: &str| path.rsplit('/').next() == Some(ATTRIBUTES);
        let attributes = if files.iter().any(|(path, _)| is_attributes(path)) {
            let made = self.attributes(
                project,
                &repository,
                &files,
                &base,
                &ticked,
                &quiet,
                cancelled,
            );
            Some(made?)
        } else {
            None
        };
        let source = Arc::new(Source {
            git: self.clone(),
            repository: repository.clone(),
            attributes,
            cancelled: cancelled.clone(),
        });
        let mut items = Vec::new();
        for (path, old) in files {
            let becomes = match old {
                None => Becomes::Nothing,
                Some(object) if !object.is_file() => return Err(Failure::Unsafe(path)),
                Some(object) => {
                    let (source, name) = (source.clone(), path.clone());
                    Becomes::Content {
                        program: Some(object.mode == 0o100_755),
                        write: Box::new(move |file| source.write(&name, &object, file)),
                    }
                }
            };
            items.push(Item { path, becomes });
        }
        let note = Note {
            time: request.time,
            branch: &status.branch,
            unsaved: &request.unsaved,
            staged: &waiting_names,
            write_staged: &write_staged,
            cancelled,
            gate,
            undoes: None,
        };
        let first = || {
            // No other Git program changes the staged files or the branch
            // while the files are exchanged.
            let lock = Lock::take(&repository)?;
            let now = self.status_of(project, &repository, cancelled)?;
            if let Some(busy) = now.busy {
                return Err(Failure::Busy(busy));
            }
            if now.head != status.head {
                return Err(Failure::HeadMoved);
            }
            let changes = chosen(&now.changes, &request.files, Some(&status.changes))?;
            // Staged content without a copy.
            let kept = |change: &Change| match &change.waiting {
                None => true,
                Some(object) => waiting.contains(&(change.path.clone(), object.clone())),
            };
            if let Some(other) = changes.iter().find(|change| !kept(change)) {
                return Err(Failure::Moved(other.path.clone()));
            }
            if !changes.iter().any(|change| change.staged) {
                return Ok((lock, None));
            }
            // The staged files go back to the commit too.
            let copies = Copies::new(&repository)?;
            let after = copies.copy(&repository, "after")?;
            self.follow(&repository, &after, &base, &ticked, &quiet, cancelled)?;
            Ok((lock, Some((copies, after))))
        };
        let last = |(mut lock, after): (Lock, Option<(Copies, PathBuf)>)| {
            let Some((_copies, after)) = after else {
                return Ok(());
            };
            // It only saves Git a second look at the files.
            let _ = self.refresh(&repository, &after, &quiet, cancelled);
            lock.write(&after)
                .and_then(|()| lock.install())
                .map_err(|error| Failure::Failed(error.to_string()))
        };
        kept::replace(project, store, items, &note, first, last)
    }
}

#[cfg(test)]
#[path = "discard_tests.rs"]
mod tests;
