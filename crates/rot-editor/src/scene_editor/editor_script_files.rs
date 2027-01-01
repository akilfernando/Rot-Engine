//! Text files an editor script writes and reads under the project's Assets
//! folder: `editor.write_asset(path, text, { overwrite = true })` and
//! `editor.read_asset(path)`.
//!
//! A path is checked as text first (relative, no `..`, no hidden or
//! reserved names, one of a few text types, nothing the editor writes
//! itself), then on disk: every folder is a real folder inside Assets, never
//! a symlink, and the file is not a symlink. A write goes to a hidden
//! temporary file in the destination folder, which the asset database
//! ignores. The run's files take their names only when the run succeeds,
//! each by one rename, so a crash never leaves a half-written file under a
//! real name. A run that fails after that removes the files it created and
//! puts back the exact bytes of the ones it replaced, then removes the
//! folders it created.
//!
//! `editor.copy_asset`, `move_asset`, `delete_asset` and `create_material`
//! (`editor_script_file_moves.rs`) work on any asset file and its
//! `.rotmeta` sidecar under the same path checks, and wait until the run
//! succeeds in the same way.
use crate::platform::file_identity;
use crate::strings::Text;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Text types a script writes and reads, by extension.
pub(super) const TYPES: [&str; 6] = ["lua", "json", "csv", "txt", "md", "wgsl"];
/// Most bytes in one file a script writes or reads.
pub(super) const MAX_FILE_BYTES: usize = 1024 * 1024;
/// Most files one run writes, counting each call.
pub(super) const MAX_WRITES: usize = 256;
/// Most bytes one run writes in all.
pub(super) const MAX_RUN_BYTES: usize = 32 * 1024 * 1024;
/// Most files one run reads, counting each call.
pub(super) const MAX_READS: usize = 1024;
/// Longest path, in bytes, relative to Assets.
pub(super) const MAX_PATH_BYTES: usize = 200;
/// Most folders between Assets and the file.
pub(super) const MAX_FOLDERS: usize = 16;

const ASSETS: &str = "Assets";
const TEMPORARY: &str = ".rot-script-";
const SIDECAR: &str = ".rotmeta";
/// Characters Windows refuses in file names, beside `/`, `\` and controls.
const WINDOWS_CHARACTERS: &str = "<>:\"|?*";

/// A path relative to Assets that passed the text checks.
#[derive(Debug, PartialEq)]
pub(super) struct AssetPath<'a> {
    pub(super) folders: Vec<&'a str>,
    pub(super) name: &'a str,
}

/// The path as an error message shows it: control characters escaped and
/// at most 120 characters, in quotes.
pub(in crate::scene_editor) fn shown(path: &str) -> String {
    let mut text: String = path
        .chars()
        .flat_map(|c| {
            let escaped: Vec<char> = if c.is_control() {
                c.escape_default().collect()
            } else {
                vec![c]
            };
            escaped
        })
        .take(121)
        .collect();
    if text.chars().count() > 120 {
        text = text.chars().take(119).collect();
        text.push('…');
    }
    format!("\"{text}\"")
}

fn message(text: Text, path: &str) -> String {
    text.plain().replace("{path}", &shown(path))
}

fn megabytes(bytes: usize) -> String {
    format!("{} MiB", bytes / (1024 * 1024))
}

/// A name Windows reserves for a device, with or without an extension.
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    match (upper.get(..3), upper.get(3..)) {
        (Some("COM" | "LPT"), Some(number)) => {
            matches!(
                number,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"
            ) || matches!(number, "¹" | "²" | "³")
        }
        _ => false,
    }
}

/// The names in a path made of plain names every system can hold: relative,
/// `/` between folders, no `..`, nothing hidden or reserved. `absolute` is
/// the message for a path that is not relative.
pub(in crate::scene_editor) fn plain_names(
    path: &str,
    absolute: Text,
) -> Result<Vec<&str>, String> {
    if path.chars().any(char::is_control) {
        return Err(message(Text::ScriptFilePathCharacter, path));
    }
    if path.contains('\\') {
        return Err(message(Text::ScriptFilePathBackslash, path));
    }
    let bytes = path.as_bytes();
    if path.starts_with('/')
        || (bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    {
        return Err(message(absolute, path));
    }
    if path.chars().any(|c| WINDOWS_CHARACTERS.contains(c)) {
        return Err(message(Text::ScriptFilePathCharacter, path));
    }
    let names: Vec<&str> = path.split('/').collect();
    for name in &names {
        if name.is_empty() || *name == "." || *name == ".." {
            return Err(message(Text::ScriptFilePathDots, path));
        }
        if name.starts_with('.') {
            return Err(message(Text::ScriptFilePathHidden, path));
        }
        if name.ends_with('.') || name.ends_with(' ') {
            return Err(message(Text::ScriptFilePathTrailing, path));
        }
        if reserved(name) {
            return Err(message(Text::ScriptFilePathReserved, path));
        }
    }
    Ok(names)
}

/// Check `path` as text: relative to Assets, made of plain names, ending in
/// one of `types`, and not a file the editor writes itself. With no
/// `types`, any asset file but an import sidecar or a scene.
pub(super) fn check_path<'a>(path: &'a str, types: &[&str]) -> Result<AssetPath<'a>, String> {
    if path.is_empty() {
        return Err(Text::ScriptFilePathEmpty.plain().into());
    }
    if path.len() > MAX_PATH_BYTES {
        return Err(
            message(Text::ScriptFilePathLong, path).replace("{max}", &MAX_PATH_BYTES.to_string())
        );
    }
    let names = plain_names(path, Text::ScriptFilePathAbsolute)?;
    if names.len() > 1 && names[0].eq_ignore_ascii_case(ASSETS) {
        return Err(message(Text::ScriptFilePathAssets, path));
    }
    if names.len() - 1 > MAX_FOLDERS {
        return Err(
            message(Text::ScriptFilePathDeep, path).replace("{max}", &MAX_FOLDERS.to_string())
        );
    }
    let (folders, name) = names.split_at(names.len() - 1);
    let name = name[0];
    let lower = name.to_ascii_lowercase();
    let listed = || {
        types
            .iter()
            .map(|kind| format!(".{kind}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let any = types.is_empty();
    let refused = || {
        if any {
            message(Text::ScriptFileAssetType, path)
        } else {
            message(Text::ScriptFilePathType, path).replace("{types}", &listed())
        }
    };
    let Some((stem, kind)) = lower.rsplit_once('.') else {
        return Err(refused());
    };
    if stem.is_empty() || !any && !types.contains(&kind) {
        return Err(refused());
    }
    if any {
        // A sidecar travels with its file; a scene is opened by its path.
        if kind == "rotmeta" || lower.ends_with(".scene.json") {
            return Err(refused());
        }
    } else if kind == "json" && stem.contains('.') {
        // Scenes, materials and the editor's other data files are JSON
        // with a second extension (`.scene.json`, `.material.json`).
        return Err(message(Text::ScriptFilePathEditor, path));
    }
    Ok(AssetPath {
        folders: folders.to_vec(),
        name,
    })
}

fn io_error(path: &str, error: impl std::fmt::Display) -> String {
    message(Text::ScriptFileError, path).replace("{error}", &error.to_string())
}

fn is_missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

/// A file staged by `write`: its text waits in a hidden file beside the
/// destination until the run succeeds.
struct Staged {
    relative: String,
    path: PathBuf,
    /// Removed when dropped, unless it took its name.
    temporary: tempfile::TempPath,
    text: Vec<u8>,
    /// The run may replace a file that is there when it commits.
    overwrite: bool,
}

/// A file the run gave its name, with what was there before.
struct Committed {
    relative: String,
    path: PathBuf,
    previous: Option<Vec<u8>>,
    /// Its `.rotmeta` existed before: a rollback leaves it.
    sidecar: bool,
}

/// What one run wrote and read, for the bounds and for rollback.
#[derive(Default)]
pub(super) struct RunFiles {
    /// The real path of Assets, once a call has checked it.
    assets: Option<PathBuf>,
    staged: Vec<Staged>,
    committed: Vec<Committed>,
    /// Copies, moves and deletes, in the order the run asked for them.
    operations: Vec<moves::Operation>,
    /// The operations done so far at commit, for rollback.
    done: Vec<moves::Done>,
    /// New materials among the staged files, as `Assets/...` paths.
    materials: Vec<String>,
    /// Folders this run created, outermost first, with their shown paths.
    folders: Vec<(String, PathBuf)>,
    writes: usize,
    bytes: usize,
    reads: usize,
}

impl RunFiles {
    /// The Assets folder and its real path. `create` makes it if missing.
    fn assets(
        &mut self,
        project: &Path,
        shown_path: &str,
        create: bool,
    ) -> Result<PathBuf, String> {
        let root = fs::canonicalize(project).map_err(|error| io_error(shown_path, error))?;
        let assets = root.join(ASSETS);
        match assets.symlink_metadata() {
            Ok(metadata) if !file_identity::is_direct(&metadata) => {
                return Err(message(Text::ScriptFileSymlink, shown_path))
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(
                    message(Text::ScriptFileNotFolder, shown_path).replace("{folder}", ASSETS)
                )
            }
            Ok(_) => {}
            Err(error) if is_missing(&error) && create => {
                fs::create_dir(&assets).map_err(|error| io_error(shown_path, error))?;
                self.folders.push((ASSETS.into(), assets.clone()));
            }
            Err(error) if is_missing(&error) => {
                return Err(message(Text::ScriptFileMissing, shown_path))
            }
            Err(error) => return Err(io_error(shown_path, error)),
        }
        let real = fs::canonicalize(&assets).map_err(|error| io_error(shown_path, error))?;
        if !real.starts_with(&root) {
            return Err(message(Text::ScriptFileOutside, shown_path));
        }
        self.assets = Some(real.clone());
        Ok(real)
    }

    /// The folder that holds `checked`: each name a real folder below
    /// Assets, created when `create` is set. Checked again by its real
    /// path, so nothing in it leads outside Assets.
    fn folder(
        &mut self,
        project: &Path,
        path: &str,
        checked: &AssetPath,
        create: bool,
    ) -> Result<PathBuf, String> {
        let assets = self.assets(project, path, create)?;
        let mut folder = assets.clone();
        let mut relative = String::from(ASSETS);
        for name in &checked.folders {
            folder.push(name);
            relative.push('/');
            relative.push_str(name);
            match folder.symlink_metadata() {
                Ok(metadata) if !file_identity::is_direct(&metadata) => {
                    return Err(message(Text::ScriptFileSymlink, path))
                }
                Ok(metadata) if !metadata.is_dir() => {
                    return Err(
                        message(Text::ScriptFileNotFolder, path).replace("{folder}", &relative)
                    )
                }
                Ok(_) => {}
                Err(error) if is_missing(&error) && create => {
                    fs::create_dir(&folder).map_err(|error| io_error(path, error))?;
                    self.folders.push((relative.clone(), folder.clone()));
                }
                Err(error) if is_missing(&error) => {
                    return Err(message(Text::ScriptFileMissing, path))
                }
                Err(error) => return Err(io_error(path, error)),
            }
        }
        let real = fs::canonicalize(&folder).map_err(|error| io_error(path, error))?;
        if !real.starts_with(&assets) {
            return Err(message(Text::ScriptFileOutside, path));
        }
        Ok(folder)
    }

    /// Stage `text` for `path`. Nothing takes the name until `commit`.
    pub(super) fn write(
        &mut self,
        project: &Path,
        path: &str,
        text: &[u8],
        overwrite: bool,
    ) -> Result<(), String> {
        let checked = check_path(path, &TYPES)?;
        if text.len() > MAX_FILE_BYTES {
            return Err(message(Text::ScriptFileTooLarge, path)
                .replace("{max}", &megabytes(MAX_FILE_BYTES)));
        }
        if std::str::from_utf8(text).is_err() {
            return Err(message(Text::ScriptFileNotUtf8, path));
        }
        if self.writes >= MAX_WRITES {
            return Err(Text::ScriptFileTooMany
                .plain()
                .replace("{max}", &MAX_WRITES.to_string()));
        }
        if self.bytes + text.len() > MAX_RUN_BYTES {
            return Err(Text::ScriptFileRunBytes
                .plain()
                .replace("{max}", &megabytes(MAX_RUN_BYTES)));
        }
        self.stage(project, path, &checked, text, overwrite)
    }

    /// Stage `text` for a checked `path` under the run's bounds.
    fn stage(
        &mut self,
        project: &Path,
        path: &str,
        checked: &AssetPath,
        text: &[u8],
        overwrite: bool,
    ) -> Result<(), String> {
        let folder = self.folder(project, path, checked, true)?;
        let destination = folder.join(checked.name);
        if self.claimed(&destination) {
            return Err(message(Text::ScriptFileClaimed, path));
        }
        let earlier = self
            .staged
            .iter()
            .position(|staged| staged.path == destination);
        match destination.symlink_metadata() {
            Ok(metadata) if !file_identity::is_direct(&metadata) => {
                return Err(message(Text::ScriptFileSymlink, path))
            }
            Ok(metadata) if !metadata.is_file() => {
                return Err(message(Text::ScriptFileNotFile, path))
            }
            Ok(metadata) if metadata.len() > MAX_FILE_BYTES as u64 => {
                return Err(message(Text::ScriptFileTooLarge, path)
                    .replace("{max}", &megabytes(MAX_FILE_BYTES)))
            }
            Ok(_) if !overwrite && earlier.is_none() => {
                return Err(message(Text::ScriptFileExists, path))
            }
            Ok(_) => {}
            Err(error) if is_missing(&error) => {}
            Err(error) => return Err(io_error(path, error)),
        }
        let mut temporary = tempfile::Builder::new()
            .prefix(TEMPORARY)
            .suffix(".tmp")
            .tempfile_in(&folder)
            .map_err(|error| io_error(path, error))?;
        temporary
            .write_all(text)
            .and_then(|()| temporary.as_file().sync_all())
            .map_err(|error| io_error(path, error))?;
        // Close it: a run may stage many files.
        let temporary = temporary.into_temp_path();
        self.writes += 1;
        self.bytes += text.len();
        let mut staged = Staged {
            relative: format!("{ASSETS}/{path}"),
            path: destination,
            temporary,
            text: text.to_vec(),
            overwrite,
        };
        match earlier {
            Some(index) => {
                staged.overwrite |= self.staged[index].overwrite;
                // The earlier hidden file is removed as it drops.
                self.staged[index] = staged;
            }
            None => self.staged.push(staged),
        }
        Ok(())
    }

    /// The text of `path`: what this run wrote to it, or the file.
    pub(super) fn read(&mut self, project: &Path, path: &str) -> Result<String, String> {
        let checked = check_path(path, &TYPES)?;
        if self.reads >= MAX_READS {
            return Err(Text::ScriptFileReadsTooMany
                .plain()
                .replace("{max}", &MAX_READS.to_string()));
        }
        self.reads += 1;
        let folder = self.folder(project, path, &checked, false)?;
        let source = folder.join(checked.name);
        if let Some(staged) = self.staged.iter().find(|staged| staged.path == source) {
            return String::from_utf8(staged.text.clone())
                .map_err(|_| message(Text::ScriptFileNotUtf8, path));
        }
        let metadata = match source.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(error) if is_missing(&error) => return Err(message(Text::ScriptFileMissing, path)),
            Err(error) => return Err(io_error(path, error)),
        };
        if !file_identity::is_direct(&metadata) {
            return Err(message(Text::ScriptFileSymlink, path));
        }
        if !metadata.is_file() {
            return Err(message(Text::ScriptFileNotFile, path));
        }
        if file_identity::has_other_links(&metadata) {
            return Err(message(Text::ScriptFileLinked, path));
        }
        let bytes = read_regular(&source)
            .map_err(|error| io_error(path, error))?
            .ok_or_else(|| {
                message(Text::ScriptFileTooLarge, path).replace("{max}", &megabytes(MAX_FILE_BYTES))
            })?;
        String::from_utf8(bytes).map_err(|_| message(Text::ScriptFileNotUtf8, path))
    }

    // Other windows can run a script while this project is being scanned
    // for Move. Serialize only the final publication or recovery, never Lua.
    fn with_publication_lock<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> Result<T, String> {
        #[cfg(any(target_os = "linux", windows))]
        if !self.staged.is_empty()
            || !self.committed.is_empty()
            || !self.operations.is_empty()
            || !self.done.is_empty()
        {
            use crate::scene_editor::project_startup::ProjectDirectory;
            let root = self
                .assets
                .as_deref()
                .and_then(Path::parent)
                .ok_or("The script's Assets folder is no longer available.")?;
            let project = ProjectDirectory::capture(root)?;
            return project.with_move_lock(|| Ok(run(self)));
        }
        Ok(run(self))
    }

    /// Give each staged file its name, in the order the run wrote them.
    /// If one cannot take its name, every file this run named is put back
    /// and the folders it made are removed; the error says what was left.
    pub(super) fn commit(&mut self) -> Result<(), String> {
        self.with_publication_lock(Self::commit_locked)?
    }

    fn commit_locked(&mut self) -> Result<(), String> {
        let staged = std::mem::take(&mut self.staged);
        let operations = std::mem::take(&mut self.operations);
        // Text files first, then copies, moves and deletes in the order the
        // run asked for them. The first failure puts back everything.
        let mut result = Ok(());
        for staged in staged {
            result = self.commit_one(staged);
            if result.is_err() {
                break;
            }
        }
        if result.is_ok() {
            for operation in operations {
                result = self.commit_operation(operation);
                if result.is_err() {
                    break;
                }
            }
        }
        result.map_err(|error| {
            let left = self.roll_back_locked();
            if left.is_empty() {
                error
            } else {
                format!("{error} {}", left_message(&left))
            }
        })
    }

    fn commit_one(&mut self, staged: Staged) -> Result<(), String> {
        let shown_path = staged.relative.as_str();
        let path = shown_path.strip_prefix("Assets/").unwrap_or(shown_path);
        let previous = match staged.path.symlink_metadata() {
            Ok(metadata) if !file_identity::is_direct(&metadata) => {
                return Err(message(Text::ScriptFileSymlink, path))
            }
            Ok(metadata) if !metadata.is_file() => {
                return Err(message(Text::ScriptFileNotFile, path))
            }
            Ok(_) if !staged.overwrite => return Err(message(Text::ScriptFileExists, path)),
            Ok(metadata) => {
                let bytes = read_regular(&staged.path)
                    .map_err(|error| io_error(path, error))?
                    .ok_or_else(|| {
                        message(Text::ScriptFileTooLarge, path)
                            .replace("{max}", &megabytes(MAX_FILE_BYTES))
                    })?;
                // Keep the replaced file's permissions.
                let _ = fs::set_permissions(&staged.temporary, metadata.permissions());
                Some(bytes)
            }
            Err(error) if is_missing(&error) => None,
            Err(error) => return Err(io_error(path, error)),
        };
        let parent = staged.path.parent().unwrap_or(&staged.path);
        let inside = match (&self.assets, fs::canonicalize(parent)) {
            (Some(assets), Ok(real)) => real.starts_with(assets),
            _ => false,
        };
        if !inside {
            return Err(message(Text::ScriptFileOutside, path));
        }
        let sidecar = sidecar(&staged.path).symlink_metadata().is_ok();
        // A rename replaces the entry itself: it never follows a symlink
        // put there since. A new file never replaces one that appeared.
        let result = match previous {
            Some(_) => staged.temporary.persist(&staged.path).map(|_| ()),
            None => staged.temporary.persist_noclobber(&staged.path).map(|_| ()),
        };
        result.map_err(|failure| io_error(path, failure.error))?;
        self.committed.push(Committed {
            relative: staged.relative,
            path: staged.path,
            previous,
            sidecar,
        });
        Ok(())
    }

    /// The text files and the other changes `commit` would make now.
    pub(super) fn planned(&self) -> (Vec<String>, moves::Changes) {
        let mut changes = moves::Changes::default();
        let (created, written) = self
            .staged
            .iter()
            .map(|staged| staged.relative.clone())
            .partition(|relative| self.materials.contains(relative));
        changes.created = created;
        for operation in &self.operations {
            match operation {
                moves::Operation::Copy { relative, .. } => changes
                    .copied
                    .push(format!("{} to {}", relative.0, relative.1)),
                moves::Operation::Move { relative, .. } => changes
                    .moved
                    .push(format!("{} to {}", relative.0, relative.1)),
                moves::Operation::Delete { relative, .. } => changes.deleted.push(relative.clone()),
            }
        }
        (written, changes)
    }

    /// Undo what this run did to Assets: drop staged files, remove the
    /// files it created, put back the bytes of the files it replaced and
    /// remove the folders it created. Returns what could not be put back,
    /// with why.
    pub(super) fn roll_back(&mut self) -> Vec<String> {
        // A failed lock attempt has no committed names to restore.
        self.staged.clear();
        self.with_publication_lock(Self::roll_back_locked)
            .unwrap_or_else(|error| {
                self.committed
                    .iter()
                    .map(|item| format!("{} ({error})", item.relative))
                    .collect()
            })
    }

    fn roll_back_locked(&mut self) -> Vec<String> {
        self.staged.clear();
        self.operations.clear();
        let mut left = self.undo_operations();
        for committed in std::mem::take(&mut self.committed).into_iter().rev() {
            let result = match &committed.previous {
                Some(bytes) => restore(&committed.path, bytes),
                None => remove_created(&committed.path),
            };
            if let Err(error) = result {
                left.push(format!("{} ({error})", committed.relative));
            }
            // The asset database may have written a sidecar for a new file.
            if committed.previous.is_none() && !committed.sidecar {
                let sidecar = sidecar(&committed.path);
                if sidecar
                    .symlink_metadata()
                    .is_ok_and(|metadata| metadata.is_file() && file_identity::is_direct(&metadata))
                {
                    if let Err(error) = fs::remove_file(&sidecar) {
                        left.push(format!("{}{SIDECAR} ({error})", committed.relative));
                    }
                }
            }
        }
        for (relative, folder) in std::mem::take(&mut self.folders).into_iter().rev() {
            match fs::remove_dir(&folder) {
                Ok(()) => {}
                Err(error) if is_missing(&error) => {}
                Err(error) => left.push(format!("{relative} ({error})")),
            }
        }
        left
    }

    /// Whether this run already copies, moves or deletes `path`, or moves
    /// or copies a file to it.
    fn claimed(&self, path: &Path) -> bool {
        self.operations
            .iter()
            .any(|operation| operation.touches(path))
    }

    /// Count one file the run writes outside `write`, such as a prefab.
    pub(super) fn count_write(&mut self) -> Result<(), String> {
        if self.writes >= MAX_WRITES {
            return Err(Text::ScriptFileTooMany
                .plain()
                .replace("{max}", &MAX_WRITES.to_string()));
        }
        self.writes += 1;
        Ok(())
    }

    /// Check a prefab's project path (`Assets/...`) as `write` checks a
    /// path, and make its missing folders, which a failed run removes.
    pub(super) fn prefab_folder(&mut self, project: &Path, source: &str) -> Result<(), String> {
        let Some(path) = source.strip_prefix("Assets/") else {
            return Err(message(Text::ScriptPrefabPath, source));
        };
        let checked = check_path(path, &["prefab"])?;
        self.folder(project, path, &checked, true).map(|_| ())
    }

    /// The text files this run wrote, as `Assets/...` paths. New
    /// materials are listed by `changes`.
    pub(super) fn written(&self) -> Vec<&str> {
        self.committed
            .iter()
            .filter(|committed| !self.materials.contains(&committed.relative))
            .map(|committed| committed.relative.as_str())
            .collect()
    }
}

/// The Console's list of files a rollback left, with why.
pub(super) fn left_message(left: &[String]) -> String {
    Text::ScriptFileLeft
        .plain()
        .replace("{files}", &left.join(", "))
}

/// A list of written files for one Console line: up to five, then a count.
pub(super) fn file_list(files: &[&str]) -> String {
    let mut list = files.iter().take(5).copied().collect::<Vec<_>>().join(", ");
    if files.len() > 5 {
        list.push_str(&format!(" and {} more", files.len() - 5));
    }
    list
}

fn sidecar(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(SIDECAR);
    PathBuf::from(name)
}

/// Read a regular file that is not a symlink, or None if it is over the
/// size a script may read.
fn read_regular(path: &Path) -> io::Result<Option<Vec<u8>>> {
    #[cfg(any(unix, windows))]
    let file = file_identity::open_regular(path)?;
    #[cfg(not(any(unix, windows)))]
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok((bytes.len() <= MAX_FILE_BYTES).then_some(bytes))
}

/// Put `bytes` back at `path` through a hidden file in the same folder.
fn restore(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Ok(metadata) = path.symlink_metadata() {
        if !file_identity::is_direct(&metadata) || !metadata.is_file() {
            return Err(io::Error::other("it is no longer a regular file"));
        }
    }
    let folder = path.parent().unwrap_or(path);
    let mut temporary = tempfile::Builder::new()
        .prefix(TEMPORARY)
        .suffix(".tmp")
        .tempfile_in(folder)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    if let Ok(metadata) = path.metadata() {
        let _ = fs::set_permissions(temporary.path(), metadata.permissions());
    }
    temporary
        .persist(path)
        .map(|_| ())
        .map_err(|failure| failure.error)
}

/// Remove a file the run created, if it is still a regular file.
fn remove_created(path: &Path) -> io::Result<()> {
    match path.symlink_metadata() {
        Ok(metadata) if file_identity::is_direct(&metadata) && metadata.is_file() => {
            fs::remove_file(path)
        }
        Ok(_) => Err(io::Error::other("it is no longer a regular file")),
        Err(error) if is_missing(&error) => Ok(()),
        Err(error) => Err(error),
    }
}

#[path = "editor_script_file_moves.rs"]
mod moves;

#[cfg(test)]
#[path = "editor_script_files_tests.rs"]
mod tests;
