//! Takes chosen files back to the last commit. What they hold now is kept
//! on this computer first; `kept.rs` does the exchange.
use super::commit::{chosen, pathspecs};
use super::content::LargeFile;
use super::kept::{self, Becomes, Item, Kept, Note};
use super::{changes::Object, run::Call, Failure, Git, Repository};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};
use std::time::Duration;

/// How long writing one file of the last commit may take.
const FILE_TIMEOUT: Duration = Duration::from_secs(120);

pub(crate) struct Discard {
    /// Relative to the project root.
    pub files: Vec<String>,
    /// Scenes with unsaved work, by file name, with their text.
    pub unsaved: Vec<(String, Vec<u8>)>,
    /// In seconds from 1970, UTC.
    pub time: i64,
}

impl Git {
    /// Whether Git LFS looks after `path`.
    fn large(&self, project: &Path, path: &str, cancelled: &AtomicBool) -> Result<bool, Failure> {
        let output = self.read(
            project,
            &["check-attr", "-z", "filter", "--", path],
            cancelled,
        )?;
        Ok(output.split(|byte| *byte == 0).nth(2) == Some(b"lfs"))
    }

    /// Writes a file of the last commit as Git would check it out: line
    /// endings and the user's own filters included. A file of Git LFS comes
    /// from this computer's store, so that nothing is downloaded.
    fn write_committed(
        &self,
        project: &Path,
        repository: &Repository,
        path: &str,
        object: &Object,
        mut file: File,
        cancelled: &AtomicBool,
    ) -> Result<(), Failure> {
        let small = self.call(
            project,
            Call {
                args: &["cat-file", "blob", &object.id],
                limit: Some(2048),
                ..Call::default()
            },
            cancelled,
        )?;
        if !small.ok {
            return Err(Failure::NotHere(path.to_owned()));
        }
        // A note of any form in place of a file: Git LFS itself would download
        // what it stands for.
        if !small.longer
            && small.stdout.starts_with(b"version http")
            && self.large(project, path, cancelled)?
        {
            let bytes = LargeFile::read(&small.stdout)
                .and_then(|large| Some((std::fs::read(large.store(repository)).ok()?, large)))
                .filter(|(bytes, large)| format!("{:x}", Sha256::digest(bytes)) == large.sha256)
                .map(|(bytes, _)| bytes)
                .ok_or_else(|| Failure::NotHere(path.to_owned()))?;
            return file
                .write_all(&bytes)
                .map_err(|error| Failure::Failed(format!("{path}: {error}")));
        }
        let name = format!("--path={}{path}", repository.prefix);
        let output = self.call(
            &repository.top,
            Call {
                args: &["cat-file", "--filters", &name, &object.id],
                output: Some(file),
                timeout: Some(FILE_TIMEOUT),
                ..Call::default()
            },
            cancelled,
        )?;
        if output.ok {
            Ok(())
        } else {
            Err(output.failure())
        }
    }

    /// Takes `files` back to the last commit, after a copy of each is below
    /// `store`. Either all of them are, or the project is as it was.
    pub fn discard(
        &self,
        project: &Path,
        store: &Path,
        request: &Discard,
        cancelled: &Arc<AtomicBool>,
    ) -> Result<Option<Kept>, Failure> {
        if request.files.is_empty() {
            return Err(Failure::Failed(String::new()));
        }
        let repository = Arc::new(self.ready_to_write(project, cancelled)?);
        let status = self.status_of(project, &repository, cancelled)?;
        let changes = chosen(&status.changes, &request.files)?;
        let quiet = self.no_named_hooks(project, cancelled)?;

        // Every file a change stands for, with what the commit holds there.
        let mut files: Vec<(String, Option<Object>)> = Vec::new();
        let mut staged = Vec::new();
        for change in &changes {
            let mut add = |path: &String, old: Option<&Object>| {
                match files.iter_mut().find(|(known, _)| known == path) {
                    Some((_, known)) => *known = known.take().or_else(|| old.cloned()),
                    None => files.push((path.clone(), old.cloned())),
                }
                if change.staged && !staged.contains(path) {
                    staged.push(path.clone());
                }
            };
            if let Some(from) = &change.from {
                add(from, change.old.as_ref());
                add(&change.path, None);
            } else {
                add(&change.path, change.old.as_ref());
            }
        }
        // Neither the folder nor the commit holds these.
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
        let mut items = Vec::new();
        for (path, old) in files {
            let becomes = match old {
                None => Becomes::Nothing,
                Some(object) if !object.is_file() => return Err(Failure::Unsafe(path)),
                Some(object) => {
                    let (git, project) = (self.clone(), project.to_path_buf());
                    let (repository, cancelled) = (repository.clone(), cancelled.clone());
                    let name = path.clone();
                    Becomes::Content {
                        program: Some(object.mode == 0o100_755),
                        write: Box::new(move |file| {
                            git.write_committed(
                                &project,
                                &repository,
                                &name,
                                &object,
                                file,
                                &cancelled,
                            )
                        }),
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
        };
        let store: PathBuf = store.to_path_buf();
        kept::replace(project, &store, items, &note, || {
            if self.head(project, cancelled)? != status.head {
                return Err(Failure::HeadMoved);
            }
            if staged.is_empty() {
                return Ok(());
            }
            // The staged files go back to the commit too. This writes the
            // list of staged files, never a file of the project.
            let output = self.call(
                project,
                Call {
                    args: &[
                        "reset",
                        "--quiet",
                        "--pathspec-from-file=-",
                        "--pathspec-file-nul",
                    ],
                    input: Some(pathspecs(&repository, &staged)),
                    settings: &quiet,
                    pathspec_marks: true,
                    timeout: Some(FILE_TIMEOUT),
                    ..Call::default()
                },
                // Stopped half way it would leave its lock behind.
                &AtomicBool::new(false),
            )?;
            if output.ok {
                Ok(())
            } else {
                Err(output.failure())
            }
        })
    }
}

#[cfg(test)]
#[path = "discard_tests.rs"]
mod tests;
