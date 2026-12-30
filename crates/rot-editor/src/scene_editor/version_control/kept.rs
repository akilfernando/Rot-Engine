//! Replaces files of a project without ever losing one: each is copied to a
//! folder outside the project and the copy is read back before anything is
//! touched, and a step that fails puts everything back as it was (P5B-304).
use super::content::inside;
use super::Failure;
use crate::strings::Text;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const MANIFEST: &str = "discarded.json";
const FILES: &str = "files";
/// Scenes as they were in the editor, not saved.
pub(crate) const UNSAVED: &str = "unsaved";
/// What was staged and is in no file any more.
pub(crate) const STAGED: &str = "staged";
/// Names beside a project's files start with a dot, which the editor's own
/// folder watchers pass over.
const ASIDE: &str = ".rot-discard-";
const MAX_MANIFEST: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KeptFile {
    /// Relative to the project root, with `/` separators.
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

/// One discard, or one restore that replaced newer files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Kept {
    format_version: u32,
    /// In seconds from 1970, UTC.
    pub time: i64,
    pub branch: String,
    pub files: Vec<KeptFile>,
    /// Scenes whose unsaved work is kept beside the files.
    #[serde(default)]
    pub unsaved: Vec<String>,
    /// Files whose staged content was another one than the folder's.
    #[serde(default)]
    pub staged: Vec<String>,
    /// Files that were not there and came back. Putting the copy back takes
    /// them away again.
    #[serde(default)]
    pub returned: Vec<KeptFile>,
    #[serde(skip)]
    pub folder: PathBuf,
}

impl Kept {
    #[cfg(test)]
    pub fn file(&self, path: &str) -> PathBuf {
        self.folder.join(FILES).join(path)
    }

    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }
}

/// Where a project's copies are kept below `root`, the editor's folder for
/// recovery copies. The name says which project to a person; the rest of it
/// tells apart two projects of the same name.
pub(crate) fn project_folder(root: &Path, project: &Path) -> std::io::Result<PathBuf> {
    let project = project.canonicalize()?;
    let id = format!(
        "{:x}",
        Sha256::digest(project.as_os_str().as_encoded_bytes())
    );
    let name: String = project
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    Ok(root.join("discarded").join(format!("{name}-{}", &id[..12])))
}

/// Every kept copy of a project, the newest first. A folder without a
/// readable list is passed over and stays where it is.
pub(crate) fn list(folder: &Path) -> Vec<Kept> {
    let mut all: Vec<Kept> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| read(&entry.ok()?.path()))
        .collect();
    all.sort_by(|a, b| (b.time, &b.folder).cmp(&(a.time, &a.folder)));
    all
}

fn read(folder: &Path) -> Option<Kept> {
    let bytes =
        rot_assets::read_regular_file(&folder.join(MANIFEST), MAX_MANIFEST as usize).ok()?;
    let mut kept: Kept = serde_json::from_slice(&bytes).ok()?;
    kept.folder = folder.to_path_buf();
    (kept.format_version == 1).then_some(kept)
}

fn failed(path: &str, error: std::io::Error) -> Failure {
    Failure::Failed(format!("{path}: {error}"))
}

/// Copies `from` to `to` and returns the SHA-256 of what was copied.
pub(super) fn copy(
    from: &mut File,
    to: &mut File,
    cancelled: &AtomicBool,
) -> std::io::Result<String> {
    let mut hash = Sha256::new();
    let mut chunk = vec![0; 256 * 1024];
    loop {
        if cancelled.load(Relaxed) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let read = from.read(&mut chunk)?;
        if read == 0 {
            return Ok(format!("{:x}", hash.finalize()));
        }
        hash.update(&chunk[..read]);
        to.write_all(&chunk[..read])?;
    }
}

fn hash(mut file: impl Read) -> std::io::Result<(String, u64)> {
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut chunk = vec![0; 256 * 1024];
    loop {
        let read = match file.read(&mut chunk) {
            Ok(0) => return Ok((format!("{:x}", hash.finalize()), size)),
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hash.update(&chunk[..read]);
        size += read as u64;
    }
}

fn hash_file(path: &Path) -> std::io::Result<(String, u64)> {
    hash(File::open(path)?)
}

/// Makes a folder's entries last through a power cut, where that is a thing.
fn sync_folder(folder: &Path) {
    #[cfg(unix)]
    if let Ok(folder) = File::open(folder) {
        let _ = folder.sync_all();
    }
    #[cfg(not(unix))]
    let _ = folder;
}

/// Creates the folders above `path`, noting those that were not there.
fn create_folders(path: &Path, created: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    let mut missing = Vec::new();
    let mut folder = parent;
    while !folder.exists() {
        missing.push(folder.to_path_buf());
        match folder.parent() {
            Some(above) => folder = above,
            None => break,
        }
    }
    for folder in missing.into_iter().rev() {
        match fs::create_dir(&folder) {
            Ok(()) => created.push(folder),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Gives `file` the name `target`, never in place of another file.
pub(super) fn place(file: &Path, target: &Path) -> std::io::Result<()> {
    match fs::hard_link(file, target) {
        Ok(()) => {
            let _ = fs::remove_file(file);
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Err(error),
        // A drive without second names.
        Err(_) if target.symlink_metadata().is_ok() => {
            Err(std::io::ErrorKind::AlreadyExists.into())
        }
        Err(_) => fs::rename(file, target),
    }
}

/// What a file of the project becomes.
pub(super) enum Becomes {
    /// It goes away.
    Nothing,
    /// `write` puts the new content into the file it is given.
    Content {
        write: Box<dyn FnOnce(File) -> Result<(), Failure>>,
        /// The file may be run as a program; `None` leaves that as it is.
        program: Option<bool>,
    },
}

pub(super) struct Item {
    pub path: String,
    pub becomes: Becomes,
}

struct Step {
    path: String,
    target: PathBuf,
    /// The hash of the present file; `None` when there is none.
    present: Option<String>,
    /// The new content, beside the target, and its hash and size.
    new: Option<PathBuf>,
    coming: Option<(String, u64)>,
    /// The present file's other name while the steps go on.
    aside: Option<PathBuf>,
    /// The hash of the new content once it is in place.
    placed: Option<String>,
}

/// The files a replacement works on. Dropping it before `finish` puts the
/// project back.
struct Replacement {
    steps: Vec<Step>,
    created: Vec<PathBuf>,
    kept: PathBuf,
    /// The project is not as it was, so the copy must stay.
    keep: bool,
}

impl Replacement {
    fn put_back(&mut self) {
        for step in self.steps.iter_mut().rev() {
            // What stands under the name now, unless this work put it there.
            let other = step.target.symlink_metadata().is_ok()
                && match (&step.placed, &step.present) {
                    (Some(placed), _) => {
                        hash_file(&step.target).map_or(true, |(now, _)| now != *placed)
                    }
                    // Set aside, or not touched yet.
                    (None, Some(present)) => {
                        hash_file(&step.target).map_or(true, |(now, _)| now != *present)
                    }
                    (None, None) => true,
                };
            let back = match &step.aside {
                // Another program wrote the file since: its file stays, and
                // the earlier one is in the copies.
                Some(aside) if other => {
                    let hash = |path: &Path| hash_file(path).ok().map(|(hash, _)| hash);
                    let before = hash(aside);
                    let same = before.is_some() && before == hash(&step.target);
                    if same || before == step.present {
                        let _ = fs::remove_file(aside);
                    }
                    self.keep |= !same;
                    Ok(())
                }
                None if other => Ok(()),
                Some(aside) => {
                    // What this work put there; gone already is as good.
                    let _ = fs::remove_file(&step.target);
                    place(aside, &step.target)
                }
                None if step.placed.is_some() => fs::remove_file(&step.target),
                None => Ok(()),
            };
            self.keep |= back.is_err();
            if let Some(new) = &step.new {
                let _ = fs::remove_file(new);
            }
        }
        for folder in self.created.iter().rev() {
            // Only an empty folder goes.
            let _ = fs::remove_dir(folder);
        }
        if !self.keep {
            let _ = fs::remove_dir_all(&self.kept);
        }
    }

    fn finish(mut self) {
        for step in &mut self.steps {
            if let Some(aside) = step.aside.take() {
                // A program that still had it open may have written to it.
                let same = hash_file(&aside).ok().map(|(hash, _)| hash) == step.present;
                if same {
                    let _ = fs::remove_file(aside);
                }
            }
        }
        self.steps.clear();
        self.created.clear();
        self.keep = true;
    }
}

impl Drop for Replacement {
    fn drop(&mut self) {
        self.put_back();
    }
}

/// What is written down beside the copies.
pub(super) struct Note<'a> {
    pub time: i64,
    pub branch: &'a str,
    /// Unsaved scenes, by file name, with their text.
    pub unsaved: &'a [(String, Vec<u8>)],
    /// Files with a staged content of their own; `write_staged` writes it.
    pub staged: &'a [String],
    pub write_staged: &'a dyn Fn(&str, File) -> Result<(), Failure>,
    /// Ends the work as long as no file was exchanged.
    pub cancelled: &'a AtomicBool,
}

/// Replaces the files of `items` in `project`. What they hold now is first
/// copied below `store` and each copy read back. `last` runs when the files
/// are in place; if it fails, or anything before it, the files are put back
/// and the copy removed. Returns the copy, or `None` when no file was there.
pub(super) fn replace(
    project: &Path,
    store: &Path,
    items: Vec<Item>,
    note: &Note<'_>,
    last: impl FnOnce() -> Result<(), Failure>,
) -> Result<Option<Kept>, Failure> {
    // Every name is looked at before the first file is copied.
    let mut targets = Vec::new();
    for item in &items {
        let target =
            inside(project, &item.path).ok_or_else(|| Failure::Unsafe(item.path.clone()))?;
        match target.symlink_metadata() {
            Ok(found) if !found.is_file() => return Err(Failure::Unsafe(item.path.clone())),
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(failed(&item.path, error))
            }
            _ => targets.push(target),
        }
    }
    fs::create_dir_all(store).map_err(|error| Failure::Failed(error.to_string()))?;
    let prefix = format!("{}-", note.time);
    let mut builder = tempfile::Builder::new();
    builder.prefix(&prefix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let folder = builder
        .tempdir_in(store)
        .map_err(|error| Failure::Failed(error.to_string()))?
        .keep();
    let mark = folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut work = Replacement {
        steps: Vec::new(),
        created: Vec::new(),
        kept: folder.clone(),
        keep: false,
    };

    let go_on = || {
        if note.cancelled.load(Relaxed) {
            Err(Failure::Failed(Text::VersionControlStopped.plain().into()))
        } else {
            Ok(())
        }
    };

    // 1. The copies.
    let mut files = Vec::new();
    for (item, target) in items.iter().zip(&targets) {
        go_on()?;
        let error = |error| failed(&item.path, error);
        let mut present = None;
        if target.symlink_metadata().is_ok() {
            let copy = folder.join(FILES).join(&item.path);
            fs::create_dir_all(copy.parent().expect("a folder")).map_err(error)?;
            fs::copy(target, &copy).map_err(error)?;
            let file = OpenOptions::new().read(true).open(&copy).map_err(error)?;
            #[cfg(unix)]
            file.sync_all().map_err(error)?;
            let (sha256, size) = hash(file).map_err(error)?;
            if hash_file(target).map_err(error)? != (sha256.clone(), size) {
                return Err(Failure::Moved(item.path.clone()));
            }
            sync_folder(copy.parent().expect("a folder"));
            present = Some(sha256.clone());
            files.push(KeptFile {
                path: item.path.clone(),
                sha256,
                size,
            });
        }
        work.steps.push(Step {
            path: item.path.clone(),
            target: target.clone(),
            present,
            new: None,
            coming: None,
            aside: None,
            placed: None,
        });
    }
    let mut unsaved = Vec::new();
    for (name, text) in note.unsaved {
        let copy =
            inside(&folder.join(UNSAVED), name).ok_or_else(|| Failure::Unsafe(name.clone()))?;
        let error = |error| failed(name, error);
        fs::create_dir_all(copy.parent().expect("a folder")).map_err(error)?;
        let mut file = File::create(&copy).map_err(error)?;
        file.write_all(text).map_err(error)?;
        file.sync_all().map_err(error)?;
        if fs::read(&copy).map_err(error)? != *text {
            return Err(Failure::Failed(name.clone()));
        }
        unsaved.push(name.clone());
    }
    for name in note.staged {
        let copy =
            inside(&folder.join(STAGED), name).ok_or_else(|| Failure::Unsafe(name.clone()))?;
        let error = |error| failed(name, error);
        fs::create_dir_all(copy.parent().expect("a folder")).map_err(error)?;
        let file = File::create(&copy).map_err(error)?;
        // Git checks what it reads against the name it is stored under.
        (note.write_staged)(name, file.try_clone().map_err(error)?)?;
        file.sync_all().map_err(error)?;
    }
    let mut kept = Kept {
        format_version: 1,
        time: note.time,
        branch: note.branch.to_owned(),
        files,
        unsaved,
        staged: note.staged.to_vec(),
        returned: Vec::new(),
        folder: folder.clone(),
    };
    // 2. The new contents, beside the files they replace.
    for (index, item) in items.into_iter().enumerate() {
        let Becomes::Content { write, program } = item.becomes else {
            continue;
        };
        go_on()?;
        let target = targets[index].clone();
        let error = |error| failed(&item.path, error);
        create_folders(&target, &mut work.created).map_err(error)?;
        let new = target.with_file_name(format!("{ASIDE}{mark}-{index}"));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&new)
            .map_err(error)?;
        work.steps[index].new = Some(new.clone());
        write(file.try_clone().map_err(error)?)?;
        file.sync_all().map_err(error)?;
        drop(file);
        permissions(&target, &new, program).map_err(error)?;
        let (sha256, size) = hash_file(&new).map_err(error)?;
        work.steps[index].coming = Some((sha256.clone(), size));
        if work.steps[index].present.is_none() {
            kept.returned.push(KeptFile {
                path: item.path,
                sha256,
                size,
            });
        }
    }
    go_on()?;
    let write_list = || -> std::io::Result<()> {
        let mut file = File::create(folder.join(MANIFEST))?;
        file.write_all(&serde_json::to_vec_pretty(&kept)?)?;
        file.sync_all()?;
        sync_folder(&folder);
        sync_folder(store);
        Ok(())
    };
    write_list().map_err(|error| Failure::Failed(error.to_string()))?;

    // 3. The exchange. The present file gets another name until the end and
    // is compared with its copy under that name. Nothing takes the place of
    // a file: one that another program writes meanwhile ends the exchange.
    for index in 0..work.steps.len() {
        let step = &mut work.steps[index];
        let error = |error| failed(&step.path, error);
        if let Some(present) = &step.present {
            let aside = step
                .target
                .with_file_name(format!("{ASIDE}{mark}-{index}-before"));
            fs::rename(&step.target, &aside).map_err(error)?;
            step.aside = Some(aside.clone());
            if hash_file(&aside).map_err(error)?.0 != *present {
                return Err(Failure::Moved(step.path.clone()));
            }
        } else if step.target.symlink_metadata().is_ok() {
            return Err(Failure::Moved(step.path.clone()));
        }
        if let Some(new) = &step.new {
            match place(new, &step.target) {
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(Failure::Moved(step.path.clone()));
                }
                placed => placed.map_err(error)?,
            }
            step.new = None;
            step.placed = step.coming.take().map(|(sha256, _)| sha256);
        }
    }
    if let Err(failure) = last() {
        // Git may have let go of the staged text before it failed.
        work.keep |= !kept.staged.is_empty();
        return Err(failure);
    }
    let empty = kept.files.is_empty() && kept.unsaved.is_empty() && kept.staged.is_empty();
    work.finish();
    if empty {
        let _ = fs::remove_dir_all(&folder);
        return Ok(None);
    }
    Ok(Some(kept))
}

/// The new file is as open to others as the one it replaces, and a program
/// when the commit says so.
fn permissions(target: &Path, new: &Path, program: Option<bool>) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let present = target.symlink_metadata().or_else(|_| new.metadata())?;
        let mut mode = present.permissions().mode() & 0o777;
        match program {
            Some(true) => mode |= (mode & 0o444) >> 2,
            Some(false) => mode &= !0o111,
            None => {}
        }
        fs::set_permissions(new, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (target, new, program);
        Ok(())
    }
}

/// Puts kept files back into the project. What is there now and differs is
/// itself kept first. A file that had come back goes again, unless it was
/// changed since.
pub(crate) fn restore(
    project: &Path,
    store: &Path,
    kept: &Kept,
    time: i64,
    cancelled: &AtomicBool,
) -> Result<Option<Kept>, Failure> {
    let mut items = Vec::new();
    for file in &kept.files {
        let copy = inside(&kept.folder.join(FILES), &file.path)
            .ok_or_else(|| Failure::Unsafe(file.path.clone()))?;
        let error = |error| failed(&file.path, error);
        if hash_file(&copy).map_err(error)?.0 != file.sha256 {
            return Err(Failure::Failed(
                Text::VersionControlCopyChanged
                    .plain()
                    .replace("{file}", &file.path),
            ));
        }
        let target =
            inside(project, &file.path).ok_or_else(|| Failure::Unsafe(file.path.clone()))?;
        if hash_file(&target).is_ok_and(|(sha256, _)| sha256 == file.sha256) {
            continue;
        }
        let (path, sha256) = (file.path.clone(), file.sha256.clone());
        #[cfg(unix)]
        let program = {
            use std::os::unix::fs::PermissionsExt;
            let mode = copy.metadata().map_err(error)?.permissions().mode();
            Some(mode & 0o100 != 0)
        };
        #[cfg(not(unix))]
        let program = None;
        items.push(Item {
            path: file.path.clone(),
            becomes: Becomes::Content {
                program,
                write: Box::new(move |mut new| {
                    let error = |error| failed(&path, error);
                    let mut old = File::open(&copy).map_err(error)?;
                    std::io::copy(&mut old, &mut new).map_err(error)?;
                    drop(new);
                    if hash_file(&copy).map_err(error)?.0 == sha256 {
                        Ok(())
                    } else {
                        Err(Failure::Moved(path.clone()))
                    }
                }),
            },
        });
    }
    for file in &kept.returned {
        let target =
            inside(project, &file.path).ok_or_else(|| Failure::Unsafe(file.path.clone()))?;
        if hash_file(&target).is_ok_and(|(sha256, _)| sha256 == file.sha256) {
            items.push(Item {
                path: file.path.clone(),
                becomes: Becomes::Nothing,
            });
        }
    }
    if items.is_empty() {
        return Ok(None);
    }
    let note = Note {
        time,
        branch: &kept.branch,
        unsaved: &[],
        staged: &[],
        write_staged: &|_, _| Ok(()),
        cancelled,
    };
    replace(project, store, items, &note, || Ok(()))
}
