//! Replaces files of a project without ever losing one: each is copied to a
//! folder outside the project and the copy is read back before anything is
//! touched, and a step that fails puts everything back as it was (P5B-304).
use super::content::{inside, inside_past, LargeFile, Names};
use super::Failure;
use crate::strings::Text;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed, Ordering::SeqCst};

const MANIFEST: &str = "discarded.json";
const FILES: &str = "files";
/// A file that is being written.
const NEXT: &str = "next";
/// Scenes as they were in the editor, not saved.
pub(crate) const UNSAVED: &str = "unsaved";
/// What was staged and is in no file any more.
pub(crate) const STAGED: &str = "staged";
/// The folder in a project that holds files on their way in or out. Its name
/// starts with a dot, which the editor's own folder watchers pass over.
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
    /// Folders made for them, and empty ones that made room for a file.
    #[serde(default)]
    created: Vec<String>,
    #[serde(default)]
    removed: Vec<String>,
    #[serde(skip)]
    pub folder: PathBuf,
    /// A folder in the project with a file that another program wrote to
    /// while it was replaced: neither the copy nor the project has that text.
    #[serde(skip)]
    pub left: Option<PathBuf>,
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

/// Every kept copy of a project, the newest first, and how many have no
/// readable list. Those stay where they are.
pub(crate) fn list(folder: &Path) -> (Vec<Kept>, usize) {
    let mut all = Vec::new();
    let mut unread = 0;
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        match read(&entry.path()) {
            Some(kept) => all.push(kept),
            None => unread += usize::from(entry.path().is_dir()),
        }
    }
    all.sort_by(|a, b| (b.time, &b.folder).cmp(&(a.time, &a.folder)));
    (all, unread)
}

/// What Open Folder shows: the project's copies, or those of all projects
/// when it has none, as they are under its old name after a move. `None`
/// when nothing was ever discarded; no empty folder is made to look at.
pub(crate) fn to_open(folder: &Path) -> Option<&Path> {
    [Some(folder), folder.parent()]
        .into_iter()
        .flatten()
        .find(|folder| folder.is_dir())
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

/// Decides between the step that changes the project or its branch and a
/// person who waits no longer for the work before it, which can hang on a
/// drive that is gone. Only one of them happens.
#[derive(Default)]
pub(crate) struct Gate(AtomicU8);

impl Gate {
    fn choose(&self, one: u8) -> bool {
        self.0.compare_exchange(0, one, SeqCst, SeqCst).is_ok()
    }

    /// From now on the project or its branch changes. False when the person
    /// gave up before.
    pub fn enter(&self) -> bool {
        self.choose(1)
    }

    /// Nothing of the project is touched any more, whenever the work wakes
    /// up. False when files are being exchanged already.
    pub fn give_up(&self) -> bool {
        self.choose(2)
    }
}

struct Step {
    path: String,
    target: PathBuf,
    /// The hash of the present file; `None` when there is none.
    present: Option<String>,
    /// The new content, in the work folder, and its hash and size.
    new: Option<PathBuf>,
    coming: Option<(String, u64)>,
    /// The present file in the work folder while the steps go on.
    aside: Option<PathBuf>,
    /// The hash of the new content once it is in place.
    placed: Option<String>,
}

/// The files a replacement works on. Dropping it before `finish` puts the
/// project back.
struct Replacement {
    steps: Vec<Step>,
    /// Folders made, each after the one it is in.
    created: Vec<PathBuf>,
    /// Empty folders taken away, each before the one it is in.
    removed: Vec<PathBuf>,
    /// Holds files between the project and their place.
    work: PathBuf,
    kept: PathBuf,
    /// The project is not as it was, so the copy must stay.
    keep: bool,
}

impl Replacement {
    fn put_back(&mut self) {
        let hash = |path: &Path| hash_file(path).ok().map(|(hash, _)| hash);
        // All that came goes before anything returns: a file can have taken
        // the place of a folder, or have a name that differs only in case.
        for step in self.steps.iter_mut().rev() {
            // Another program's file under the name stays.
            if step.placed.is_some() && hash(&step.target) == step.placed {
                self.keep |= fs::remove_file(&step.target).is_err();
            }
            if let Some(new) = &step.new {
                let _ = fs::remove_file(new);
            }
        }
        for folder in self.created.iter().rev() {
            // Only an empty folder goes.
            let _ = fs::remove_dir(folder);
        }
        for folder in self.removed.iter().rev() {
            let _ = fs::create_dir(folder);
        }
        for step in self.steps.iter_mut().rev() {
            let Some(aside) = &step.aside else { continue };
            if place(aside, &step.target).is_ok() {
                continue;
            }
            // Another program wrote the file since. Its file stays, and the
            // earlier one is in the copies.
            if step.target.symlink_metadata().is_ok() {
                let before = hash(aside);
                let same = before.is_some() && before == hash(&step.target);
                if same || before == step.present {
                    let _ = fs::remove_file(aside);
                }
                self.keep |= !same;
            } else {
                self.keep = true;
            }
        }
        let _ = fs::remove_dir(&self.work);
        if !self.keep {
            let _ = fs::remove_dir_all(&self.kept);
        }
    }

    /// The new files stay. Returns the work folder when it still holds one
    /// that is not like its copy.
    fn finish(mut self) -> Option<PathBuf> {
        let mut left = None;
        for step in &mut self.steps {
            if let Some(aside) = step.aside.take() {
                // A program that still had it open may have written to it.
                let same = hash_file(&aside).ok().map(|(hash, _)| hash) == step.present;
                if same {
                    let _ = fs::remove_file(aside);
                } else {
                    left = Some(self.work.clone());
                }
            }
        }
        let _ = fs::remove_dir(&self.work);
        self.steps.clear();
        self.created.clear();
        self.removed.clear();
        self.keep = true;
        left
    }
}

impl Drop for Replacement {
    fn drop(&mut self) {
        self.put_back();
    }
}

/// Takes `folder` away when there is nothing but folders in it, noting each.
fn remove_empty(folder: &Path, removed: &mut Vec<PathBuf>) -> std::io::Result<bool> {
    let mut folders = vec![folder.to_path_buf()];
    let mut at = 0;
    while at < folders.len() {
        for entry in fs::read_dir(&folders[at])? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                return Ok(false);
            }
            folders.push(entry.path());
        }
        at += 1;
    }
    for folder in folders.into_iter().rev() {
        fs::remove_dir(&folder)?;
        removed.push(folder);
    }
    Ok(true)
}

/// What is written down beside the copies.
pub(super) struct Note<'a> {
    pub time: i64,
    pub branch: &'a str,
    /// Unsaved scenes, by file name, with their text.
    pub unsaved: &'a [(String, Vec<u8>)],
    /// Files whose staged content the last commit does not have;
    /// `write_staged` writes it. The folder's own text is not kept twice.
    pub staged: &'a [String],
    pub write_staged: &'a dyn Fn(&str, File) -> Result<(), Failure>,
    /// Ends the work as long as no file was exchanged.
    pub cancelled: &'a AtomicBool,
    pub gate: &'a Gate,
    /// The copy that is put back, whose folders are put back too.
    pub undoes: Option<&'a Kept>,
}

/// Replaces the files of `items` in `project`. What they hold now is first
/// copied below `store` and each copy read back. `first` runs before the
/// first file is exchanged, and `last` with its result when all of them are
/// in place; if one fails, or anything between, the files are put back and
/// the copy removed. Returns the copy, or `None` when there was nothing to
/// keep.
pub(super) fn replace<T>(
    project: &Path,
    store: &Path,
    items: Vec<Item>,
    note: &Note<'_>,
    first: impl FnOnce() -> Result<T, Failure>,
    last: impl FnOnce(T) -> Result<(), Failure>,
) -> Result<Option<Kept>, Failure> {
    // Every name is looked at before the first file is copied.
    let going: HashSet<&str> = items
        .iter()
        .filter(|item| matches!(item.becomes, Becomes::Nothing))
        .map(|item| item.path.as_str())
        .collect();
    let mut alike: HashMap<String, usize> = HashMap::new();
    for item in &items {
        *alike.entry(item.path.to_lowercase()).or_default() += 1;
    }
    let mut names = Names::of(project);
    // Each file's place, and whether a file is there now.
    let mut targets = Vec::new();
    for item in &items {
        // One that goes and is below a file by now is not there any more.
        let goes = going.contains(item.path.as_str());
        let target = inside_past(project, &item.path, |name| goes || going.contains(name))
            .ok_or_else(|| Failure::Unsafe(item.path.clone()))?;
        let present = match target.symlink_metadata() {
            // Empty by the time a file comes, or the exchange ends there. One
            // that goes leaves the folder alone.
            Ok(found) if found.is_dir() => false,
            Ok(found) if !found.is_file() => return Err(Failure::Unsafe(item.path.clone())),
            // Where case does not matter this can be another item's file.
            Ok(_) => alike[&item.path.to_lowercase()] < 2 || names.hold(&item.path),
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                false
            }
            Err(error) => return Err(failed(&item.path, error)),
        };
        targets.push((target, present));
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
        removed: Vec::new(),
        work: project.join(format!("{ASIDE}{mark}")),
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
    for (item, (target, there)) in items.iter().zip(&targets) {
        go_on()?;
        let error = |error| failed(&item.path, error);
        let mut present = None;
        if *there {
            let copy = folder.join(FILES).join(&item.path);
            fs::create_dir_all(copy.parent().expect("a folder")).map_err(error)?;
            if copy.symlink_metadata().is_ok() {
                // Two names of the project are one where the copies are.
                return Err(Failure::Unsafe(item.path.clone()));
            }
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
    let mut staged = Vec::new();
    let copied: HashMap<&str, &str> = files
        .iter()
        .map(|file| (&file.path[..], &file.sha256[..]))
        .collect();
    for name in note.staged {
        go_on()?;
        let copy =
            inside(&folder.join(STAGED), name).ok_or_else(|| Failure::Unsafe(name.clone()))?;
        let error = |error| failed(name, error);
        let next = folder.join(NEXT);
        let file = File::create(&next).map_err(error)?;
        // Git checks what it reads against the name it is stored under.
        (note.write_staged)(name, file.try_clone().map_err(error)?)?;
        // Not what Git says of the two, but the bytes that were copied.
        if let Some(copied) = copied.get(&name[..]) {
            if is_text_of(&next, copied).map_err(error)? {
                continue;
            }
        }
        file.sync_all().map_err(error)?;
        drop(file);
        fs::create_dir_all(copy.parent().expect("a folder")).map_err(error)?;
        fs::rename(&next, &copy).map_err(error)?;
        sync_folder(copy.parent().expect("a folder"));
        staged.push(name.clone());
    }
    let mut kept = Kept {
        format_version: 1,
        time: note.time,
        branch: note.branch.to_owned(),
        files,
        unsaved,
        staged,
        returned: Vec::new(),
        created: Vec::new(),
        removed: Vec::new(),
        folder: folder.clone(),
        left: None,
    };
    // 2. The new contents, on the drive of the project.
    fs::create_dir(&work.work).map_err(|error| Failure::Failed(error.to_string()))?;
    for (index, item) in items.into_iter().enumerate() {
        let Becomes::Content { write, program } = item.becomes else {
            continue;
        };
        go_on()?;
        let error = |error| failed(&item.path, error);
        let new = work.work.join(format!("{index}-new"));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&new)
            .map_err(error)?;
        work.steps[index].new = Some(new.clone());
        write(file.try_clone().map_err(error)?)?;
        file.sync_all().map_err(error)?;
        drop(file);
        permissions(&targets[index].0, &new, program).map_err(error)?;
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
    let write_list = |kept: &Kept| -> std::io::Result<()> {
        let next = folder.join(NEXT);
        let mut file = File::create(&next)?;
        file.write_all(&serde_json::to_vec_pretty(kept)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(next, folder.join(MANIFEST))?;
        sync_folder(&folder);
        sync_folder(store);
        Ok(())
    };
    write_list(&kept).map_err(|error| Failure::Failed(error.to_string()))?;
    let ready = first()?;
    go_on()?;
    if !note.gate.enter() {
        return Err(Failure::Failed(Text::VersionControlStopped.plain().into()));
    }

    // 3. The exchange. Every present file is set aside before one comes, and
    // compared with its copy there. Nothing takes the place of a file: one
    // that another program writes meanwhile ends the exchange.
    for (index, step) in work.steps.iter_mut().enumerate() {
        if let Some(present) = &step.present {
            let error = |error| failed(&step.path, error);
            let aside = work.work.join(format!("{index}-before"));
            fs::rename(&step.target, &aside).map_err(error)?;
            step.aside = Some(aside.clone());
            if hash_file(&aside).map_err(error)?.0 != *present {
                return Err(Failure::Moved(step.path.clone()));
            }
        }
    }
    let written = work.steps.iter().find(|step| {
        let now = step.target.symlink_metadata();
        now.is_ok_and(|found| !found.is_dir())
    });
    if let Some(step) = written {
        return Err(Failure::Moved(step.path.clone()));
    }
    for step in &mut work.steps {
        let Some(new) = &step.new else { continue };
        let error = |error| failed(&step.path, error);
        if step.target.symlink_metadata().is_ok()
            && !remove_empty(&step.target, &mut work.removed).map_err(error)?
        {
            return Err(Failure::Unsafe(step.path.clone()));
        }
        create_folders(&step.target, &mut work.created).map_err(error)?;
        match place(new, &step.target) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                return Err(Failure::Moved(step.path.clone()));
            }
            placed => placed.map_err(error)?,
        }
        step.new = None;
        step.placed = step.coming.take().map(|(sha256, _)| sha256);
    }
    if let Some(undone) = note.undoes {
        for path in undone.created.iter().rev() {
            // Something else may be in it by now, and then it stays.
            if let Some(path) = inside(project, path).filter(|path| fs::remove_dir(path).is_ok()) {
                work.removed.push(path);
            }
        }
        for path in undone.removed.iter().rev() {
            if let Some(path) = inside(project, path).filter(|path| fs::create_dir(path).is_ok()) {
                work.created.push(path);
            }
        }
    }
    last(ready).inspect_err(|_| {
        // Git may have let go of the staged text before it failed.
        work.keep |= !kept.staged.is_empty();
    })?;
    let relative = |folders: &[PathBuf]| -> Vec<String> {
        let names = folders
            .iter()
            .filter_map(|path| path.strip_prefix(project).ok());
        names
            .map(|path| {
                let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
                parts.join("/")
            })
            .collect()
    };
    kept.created = relative(&work.created);
    kept.removed = relative(&work.removed);
    let empty = kept.files.is_empty()
        && kept.unsaved.is_empty()
        && kept.staged.is_empty()
        && kept.returned.is_empty();
    kept.left = work.finish();
    if empty {
        let _ = fs::remove_dir_all(&folder);
        return Ok(None);
    }
    if !(kept.created.is_empty() && kept.removed.is_empty()) {
        // Without it, putting the copy back leaves empty folders behind.
        let _ = write_list(&kept);
    }
    Ok(Some(kept))
}

/// Whether the staged text in `staged` is the file with this hash, itself or
/// as the note Git LFS stages for it.
fn is_text_of(staged: &Path, sha256: &str) -> std::io::Result<bool> {
    let (own, size) = hash_file(staged)?;
    if own == sha256 {
        return Ok(true);
    }
    let note = if size > 1024 {
        None
    } else {
        LargeFile::read(&fs::read(staged)?)
    };
    Ok(note.is_some_and(|note| note.sha256 == sha256))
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

/// Whether a file may be run as a program, where that is a thing.
pub(super) fn program(file: &Path) -> Option<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = file.symlink_metadata().ok()?.permissions().mode();
        Some(mode & 0o100 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        None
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
    gate: &Gate,
) -> Result<Option<Kept>, Failure> {
    let mut names = Names::of(project);
    let mut holds = |file: &KeptFile| {
        // Under exactly this name: where case does not matter, the file of
        // another name would do.
        names.hold_file(&file.path)
            && inside(project, &file.path)
                .and_then(|target| hash_file(&target).ok())
                .is_some_and(|(sha256, _)| sha256 == file.sha256)
    };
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
        if holds(file) && program(&copy) == program(&project.join(&file.path)) {
            continue;
        }
        let (path, sha256) = (file.path.clone(), file.sha256.clone());
        let program = program(&copy);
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
        if holds(file) {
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
        gate,
        undoes: Some(kept),
    };
    replace(project, store, items, &note, || Ok(()), |()| Ok(()))
}
