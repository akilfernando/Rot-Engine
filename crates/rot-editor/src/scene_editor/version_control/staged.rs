//! The list of staged files (Git's index), worked on as copies (P5B-304).
//!
//! Git reads and writes a copy like the list itself when `GIT_INDEX_FILE`
//! names it. So a commit and a discard can build what they need entry by
//! entry, look at it, and only then put one in the list's place, while
//! nothing else can change the list.
use super::changes::Object;
use super::{run::Call, Failure, Git, Repository};
use crate::platform::file_identity::{open_regular, Identity};
use crate::strings::Text;
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// What names hold on two sides, by path from the repository's top folder.
/// Names that hold the same on both are left out.
pub(super) type Differing = BTreeMap<Vec<u8>, (Option<Object>, Option<Object>)>;

/// The lock Git's own commands take before they write the staged files.
pub(super) struct Lock {
    index: PathBuf,
    path: PathBuf,
    /// Which file was made. Someone can delete it, and another program then
    /// makes one of the same name: that is not ours to use or remove.
    made: Identity,
    /// Open to the end: elsewhere than on Windows a file that comes later
    /// could get the number of one that is gone.
    file: Option<File>,
    /// False once the lock became the list.
    held: bool,
}

/// How often the list is put in place: on Windows it cannot take the place
/// of one that another program is just reading.
const TRIES: u32 = 20;

impl Lock {
    pub fn take(repository: &Repository) -> Result<Self, Failure> {
        let path = repository.git_dir.join("index.lock");
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                let made = Identity::from_file(&file)
                    .map_err(|error| Failure::Failed(format!("{}: {error}", path.display())))?;
                Ok(Self {
                    index: repository.git_dir.join("index"),
                    path,
                    made,
                    file: Some(file),
                    held: true,
                })
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                Err(Failure::Locked(path.display().to_string()))
            }
            Err(error) => Err(Failure::Failed(format!("{}: {error}", path.display()))),
        }
    }

    /// Writes the list in `from` beside the staged files. Everything that
    /// takes room or time is done then: `install` only gives it their name.
    pub fn write(&mut self, from: &Path) -> std::io::Result<()> {
        let file = self.file.as_ref().expect("a lock");
        copy_list(from, file)?;
        if let Ok(before) = self.index.metadata() {
            file.set_permissions(before.permissions())?;
        }
        Ok(())
    }

    /// Whether the lock's name still stands for the file that was made. The
    /// name can change hands right after this looked; neither Git nor the
    /// system offers a step that does both.
    pub fn ours(&self) -> bool {
        open_regular(&self.path)
            .and_then(|file| Identity::from_file(&file))
            .is_ok_and(|found| found == self.made)
    }

    /// Puts what `write` wrote in the place of the staged files.
    pub fn install(mut self) -> std::io::Result<()> {
        let mut tries = 1;
        if cfg!(windows) {
            // No open file changes its name there, and no other file ever
            // gets its number.
            drop(self.file.take());
        }
        loop {
            if !self.ours() {
                let taken = Text::VersionControlLockTaken.plain();
                return Err(std::io::Error::other(taken));
            }
            match fs::rename(&self.path, &self.index) {
                Ok(()) => {
                    self.held = false;
                    return Ok(());
                }
                Err(error) if !cfg!(windows) || tries == TRIES => return Err(error),
                Err(_) => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
    }
}

/// Git takes a file written no earlier than the list itself for one that may
/// have changed unnoticed, and reads it again. A copy with a newer time would
/// hide such a change, so that each copy has the time of what it copies.
fn copy_list(from: &Path, mut to: &File) -> std::io::Result<()> {
    let mut from = File::open(from)?;
    let time = from.metadata()?.modified()?;
    std::io::copy(&mut from, &mut to)?;
    to.set_modified(time)?;
    to.sync_all()
}

impl Drop for Lock {
    fn drop(&mut self) {
        let ours = self.held && self.ours();
        // Windows removes no file that is open.
        drop(self.file.take());
        if ours {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Copies of the list of staged files, in a folder that goes with them.
pub(super) struct Copies(tempfile::TempDir);

impl Copies {
    pub fn new(repository: &Repository) -> Result<Self, Failure> {
        tempfile::Builder::new()
            .prefix("rot-index-")
            .tempdir_in(&repository.git_dir)
            .map(Self)
            .map_err(|error| Failure::Failed(error.to_string()))
    }

    /// The staged files as they are now, under a name of its own.
    pub fn copy(&self, repository: &Repository, name: &str) -> Result<PathBuf, Failure> {
        let copy = self.0.path().join(name);
        let index = repository.git_dir.join("index");
        // Before the first file is staged there is no list.
        if index.symlink_metadata().is_ok() {
            File::create(&copy)
                .and_then(|to| copy_list(&index, &to))
                .map_err(|error| Failure::Failed(error.to_string()))?;
        }
        Ok(copy)
    }
}

/// The ticked names, from the repository's top folder.
pub(super) struct Ticked {
    names: HashSet<Vec<u8>>,
    /// Those that the last commit, or the next one, does not hold.
    gone: Vec<Vec<u8>>,
}

impl Ticked {
    /// Each path of the project with whether the commit holds it.
    pub fn new<'a>(
        repository: &Repository,
        paths: impl IntoIterator<Item = (&'a str, bool)>,
    ) -> Self {
        let mut ticked = Self {
            names: HashSet::new(),
            gone: Vec::new(),
        };
        for (path, held) in paths {
            let path = from_top(repository, path);
            if !held {
                ticked.gone.push(path.clone());
            }
            ticked.names.insert(path);
        }
        ticked
    }
}

/// `path` of the project, from the repository's top folder.
pub(super) fn from_top(repository: &Repository, path: &str) -> Vec<u8> {
    [repository.prefix.as_bytes(), path.as_bytes()].concat()
}

/// Reads `--raw -z --no-renames` output.
fn differing(output: &[u8]) -> Result<Differing, Failure> {
    let unread = || Failure::Failed(Text::VersionControlNotExact.plain().into());
    let mut found = Differing::new();
    let mut parts = output.split(|byte| *byte == 0);
    while let Some(entry) = parts.next() {
        // `diff-tree` names the commit first when it is given only one.
        let Some(entry) = entry.strip_prefix(b":") else {
            if entry.is_empty() {
                continue;
            }
            return Err(unread());
        };
        let entry = std::str::from_utf8(entry).map_err(|_| unread())?;
        let fields: Vec<&str> = entry.split(' ').collect();
        let ([old_mode, new_mode, old, new, _], Some(path)) = (&fields[..], parts.next()) else {
            return Err(unread());
        };
        let sides = (Object::read(old_mode, old), Object::read(new_mode, new));
        found.insert(path.to_vec(), sides);
    }
    Ok(found)
}

impl Git {
    /// Runs a command at the top folder with `index` for the staged files.
    pub(super) fn with_index(
        &self,
        repository: &Repository,
        index: &Path,
        call: Call<'_>,
        cancelled: &AtomicBool,
    ) -> Result<Vec<u8>, Failure> {
        // One file, also when the person's settings split the list in two.
        let mut args = vec!["-c", "core.splitIndex=false"];
        args.extend(call.args);
        let mut env = vec![("GIT_INDEX_FILE", OsString::from(index))];
        env.extend(call.env.iter().cloned());
        let output = self.call(
            &repository.top,
            Call {
                args: &args,
                env: &env,
                timeout: call.timeout.or(Some(self.commit_timeout)),
                ..call
            },
            cancelled,
        )?;
        if output.longer {
            return Err(Failure::Failed(Text::VersionControlTooMuch.plain().into()));
        }
        if output.ok {
            Ok(output.stdout)
        } else {
            Err(output.failure())
        }
    }

    /// The tree of the last commit, or the one without files.
    pub(super) fn base(
        &self,
        project: &Path,
        head: Option<&str>,
        cancelled: &AtomicBool,
    ) -> Result<String, Failure> {
        if let Some(head) = head {
            return Ok(head.to_owned());
        }
        let args = &["hash-object", "-t", "tree", "--stdin"];
        let output = self.read(project, args, cancelled)?;
        Ok(String::from_utf8_lossy(&output).trim().to_owned())
    }

    /// Where `index` differs from the commit or tree `base`, which is the
    /// first side.
    pub(super) fn staged_against(
        &self,
        repository: &Repository,
        index: &Path,
        base: &str,
        cancelled: &AtomicBool,
    ) -> Result<Differing, Failure> {
        let args = &[
            "diff-index",
            "--cached",
            "-z",
            "--raw",
            "--no-renames",
            "--no-abbrev",
            "--ignore-submodules=none",
            base,
            "--",
        ];
        let call = Call {
            args,
            ..Call::default()
        };
        differing(&self.with_index(repository, index, call, cancelled)?)
    }

    /// Where two commits or trees differ.
    pub(super) fn between(
        &self,
        project: &Path,
        old: &str,
        new: &str,
        cancelled: &AtomicBool,
    ) -> Result<Differing, Failure> {
        let args = &[
            "diff-tree",
            "-r",
            "-z",
            "--raw",
            "--no-renames",
            "--no-abbrev",
            "--ignore-submodules=none",
            old,
            new,
            "--",
        ];
        differing(&self.read(project, args, cancelled)?)
    }

    /// Sets names in `index` to what is given, or takes them out. `like` is
    /// any object's id: they are all of one length in a repository.
    pub(super) fn set_staged<'a>(
        &self,
        repository: &Repository,
        index: &Path,
        entries: impl IntoIterator<Item = (&'a [u8], Option<&'a Object>)>,
        like: &str,
        settings: &[(String, String)],
        cancelled: &AtomicBool,
    ) -> Result<(), Failure> {
        // What goes makes room for what comes.
        let (mut input, mut coming) = (Vec::new(), Vec::new());
        for (path, object) in entries {
            let (list, line) = match object {
                None => (&mut input, format!("0 {}\t", "0".repeat(like.len()))),
                Some(object) => (&mut coming, format!("{:06o} {}\t", object.mode, object.id)),
            };
            list.extend_from_slice(line.as_bytes());
            list.extend_from_slice(path);
            list.push(0);
        }
        input.append(&mut coming);
        if input.is_empty() {
            return Ok(());
        }
        let call = Call {
            args: &["update-index", "-z", "--index-info"],
            input: Some(input),
            settings,
            ..Call::default()
        };
        self.with_index(repository, index, call, cancelled)?;
        Ok(())
    }

    /// Takes `ticked` names of `index` to what `tree` holds there. Every
    /// other staged name stays; if one would not, nothing may be used.
    pub(super) fn follow(
        &self,
        repository: &Repository,
        index: &Path,
        tree: &str,
        ticked: &Ticked,
        settings: &[(String, String)],
        cancelled: &AtomicBool,
    ) -> Result<(), Failure> {
        let mut before = self.staged_against(repository, index, tree, cancelled)?;
        let entries = before
            .iter()
            .filter(|(path, _)| ticked.names.contains(&path[..]))
            .map(|(path, (committed, _))| (&path[..], committed.as_ref()))
            // Git says nothing about one that it was only told the name of.
            .chain(ticked.gone.iter().map(|path| (&path[..], None)));
        self.set_staged(repository, index, entries, tree, settings, cancelled)?;
        before.retain(|path, _| !ticked.names.contains(path));
        if self.staged_against(repository, index, tree, cancelled)? != before {
            return Err(Failure::Failed(Text::VersionControlNotExact.plain().into()));
        }
        Ok(())
    }

    /// Notes the times of the files in `index`, so that Git does not read
    /// each of them again to see that it is the same.
    pub(super) fn refresh(
        &self,
        repository: &Repository,
        index: &Path,
        settings: &[(String, String)],
        cancelled: &AtomicBool,
    ) -> Result<(), Failure> {
        let output = self.call(
            &repository.top,
            Call {
                // It fails to say that a file differs, which is no failure.
                args: &[
                    "-c",
                    "core.splitIndex=false",
                    "update-index",
                    "-q",
                    "--refresh",
                ],
                env: &[("GIT_INDEX_FILE", index.into())],
                settings,
                timeout: Some(self.commit_timeout),
                ..Call::default()
            },
            cancelled,
        );
        output.map(|_| ())
    }
}
