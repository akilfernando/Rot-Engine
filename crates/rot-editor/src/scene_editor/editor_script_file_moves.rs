//! Copy, move and delete of one asset file with its `.rotmeta` sidecar,
//! and new materials, for editor scripts.
//!
//! Each call checks its paths as `write` does, on the real folders, and
//! stages its work: a copy waits in hidden temporary files beside its
//! destination, a move or a delete is only recorded. Nothing takes a name
//! until the run succeeds; then each step renames without replacing
//! anything, and a failure undoes the steps already made.
//!
//! A move carries the sidecar, which holds the asset's id, so scenes that
//! use the asset find it at its new path. A copy writes its sidecar with
//! new ids, as the Assets pane's Duplicate does. A delete moves the pair
//! into a new folder under the project's `.rot-trash`.
use super::*;

/// A copy, move or delete the run makes when it succeeds.
pub(super) enum Operation {
    Copy {
        relative: (String, String),
        to: PathBuf,
        file: tempfile::TempPath,
        sidecar: Option<tempfile::TempPath>,
    },
    Move {
        relative: (String, String),
        from: PathBuf,
        to: PathBuf,
        sidecar: bool,
    },
    Delete {
        relative: String,
        path: PathBuf,
        sidecar: bool,
        trash: PathBuf,
    },
}

impl Operation {
    /// Whether the operation reads, moves, deletes or creates `path`.
    pub(super) fn touches(&self, path: &Path) -> bool {
        match self {
            Self::Copy { to, .. } => to == path,
            Self::Move { from, to, .. } => from == path || to == path,
            Self::Delete { path: deleted, .. } => deleted == path,
        }
    }
}

/// A step made at commit, for rollback and for the Console.
pub(super) enum Done {
    /// A copy: the files it created.
    Created {
        relative: (String, String),
        files: Vec<PathBuf>,
    },
    /// A move or a delete: each pair renamed `from` to `to`, and the trash
    /// folder a delete made.
    Renamed {
        relative: (String, Option<String>),
        pairs: Vec<(PathBuf, PathBuf)>,
        folder: Option<PathBuf>,
    },
}

/// Rename `from` to `to` without replacing anything at `to`.
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        Ok(()) => fs::remove_file(from).inspect_err(|_| {
            let _ = fs::remove_file(to);
        }),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(error),
        // A file system without hard links: check, then rename.
        Err(_) => match to.symlink_metadata() {
            Ok(_) => Err(io::Error::from(io::ErrorKind::AlreadyExists)),
            Err(error) if is_missing(&error) => fs::rename(from, to),
            Err(error) => Err(error),
        },
    }
}

/// The last extension of a file name, in lower case.
fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, kind)| kind.to_ascii_lowercase())
        .unwrap_or_default()
}

/// A sidecar's text with every import's id replaced by one `fresh` gives.
fn renamed_sidecar(bytes: &[u8], mut fresh: impl FnMut() -> String) -> Option<Vec<u8>> {
    let mut value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let object = value.as_object_mut()?;
    if object.contains_key("id") {
        object.insert("id".into(), fresh().into());
    } else {
        for entry in object.get_mut("imports")?.as_array_mut()? {
            entry.as_object_mut()?.insert("id".into(), fresh().into());
        }
    }
    let mut text = serde_json::to_vec_pretty(&value).ok()?;
    text.push(b'\n');
    Some(text)
}

impl RunFiles {
    /// An existing asset file the run may copy, move or delete: a regular
    /// file below Assets that this run does not already use.
    fn existing(&mut self, project: &Path, path: &str) -> Result<PathBuf, String> {
        let checked = check_path(path, &[])?;
        let folder = self.folder(project, path, &checked, false)?;
        let file = folder.join(checked.name);
        match file.symlink_metadata() {
            Ok(metadata) if !file_identity::is_direct(&metadata) => {
                return Err(message(Text::ScriptFileSymlink, path))
            }
            Ok(metadata) if !metadata.is_file() => {
                return Err(message(Text::ScriptFileNotFile, path))
            }
            Ok(_) => {}
            Err(error) if is_missing(&error) => return Err(message(Text::ScriptFileMissing, path)),
            Err(error) => return Err(io_error(path, error)),
        }
        let sidecar_path = sidecar(&file);
        if let Ok(metadata) = sidecar_path.symlink_metadata() {
            if !file_identity::is_direct(&metadata) || !metadata.is_file() {
                return Err(message(Text::ScriptFileSymlink, path));
            }
        }
        if self.claimed(&file) || self.staged.iter().any(|staged| staged.path == file) {
            return Err(message(Text::ScriptFileClaimed, path));
        }
        Ok(file)
    }

    /// A free destination for `from`'s file with the same type: neither it
    /// nor its sidecar exists, and this run does not use it. Makes the
    /// missing folders.
    fn free(&mut self, project: &Path, from: &str, to: &str) -> Result<PathBuf, String> {
        let checked = check_path(to, &[])?;
        if extension(checked.name) != extension(from) {
            return Err(message(Text::ScriptFileSameType, to));
        }
        let folder = self.folder(project, to, &checked, true)?;
        let file = folder.join(checked.name);
        for path in [file.clone(), sidecar(&file)] {
            match path.symlink_metadata() {
                Ok(_) => return Err(message(Text::ScriptFileTaken, to)),
                Err(error) if is_missing(&error) => {}
                Err(error) => return Err(io_error(to, error)),
            }
        }
        if self.claimed(&file) || self.staged.iter().any(|staged| staged.path == file) {
            return Err(message(Text::ScriptFileClaimed, to));
        }
        Ok(file)
    }

    /// `editor.copy_asset(from, to)`: stage a copy of the file and of its
    /// sidecar with ids `taken` does not know.
    pub(in crate::scene_editor) fn copy(
        &mut self,
        project: &Path,
        from: &str,
        to: &str,
        taken: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        let source = self.existing(project, from)?;
        let destination = self.free(project, from, to)?;
        self.count_write()?;
        let length = source
            .symlink_metadata()
            .map_err(|error| io_error(from, error))?
            .len() as usize;
        if self.bytes + length > MAX_RUN_BYTES {
            self.writes -= 1;
            return Err(Text::ScriptFileRunBytes
                .plain()
                .replace("{max}", &megabytes(MAX_RUN_BYTES)));
        }
        let folder = destination.parent().unwrap_or(&destination).to_path_buf();
        let staged = |bytes: Option<&[u8]>| -> io::Result<tempfile::TempPath> {
            let mut temporary = tempfile::Builder::new()
                .prefix(TEMPORARY)
                .suffix(".tmp")
                .tempfile_in(&folder)?;
            match bytes {
                Some(bytes) => temporary.write_all(bytes)?,
                None => {
                    #[cfg(any(unix, windows))]
                    let input = file_identity::open_regular(&source)?;
                    #[cfg(not(any(unix, windows)))]
                    let input = fs::File::open(&source)?;
                    io::copy(&mut input.take(MAX_RUN_BYTES as u64), &mut temporary)?;
                }
            }
            temporary.as_file().sync_all()?;
            Ok(temporary.into_temp_path())
        };
        let file = staged(None).map_err(|error| io_error(from, error))?;
        let sidecar_path = sidecar(&source);
        let sidecar_file = match fs::read(&sidecar_path) {
            Ok(bytes) => {
                let mut counter = 0;
                let stem = {
                    use sha2::Digest;
                    let digest = sha2::Sha256::digest(format!("{ASSETS}/{to}").as_bytes());
                    format!("{digest:x}")[..24].to_owned()
                };
                let mut used = Vec::new();
                let text = renamed_sidecar(&bytes, || loop {
                    counter += 1;
                    let id = format!("asset-{stem}-{counter}");
                    if !taken(&id) && !used.contains(&id) {
                        used.push(id.clone());
                        break id;
                    }
                })
                .ok_or_else(|| message(Text::ScriptFileSidecar, from))?;
                Some(staged(Some(&text)).map_err(|error| io_error(to, error))?)
            }
            Err(error) if is_missing(&error) => None,
            Err(error) => return Err(io_error(from, error)),
        };
        self.bytes += length;
        self.operations.push(Operation::Copy {
            relative: (format!("{ASSETS}/{from}"), format!("{ASSETS}/{to}")),
            to: destination,
            file,
            sidecar: sidecar_file,
        });
        Ok(())
    }

    /// `editor.move_asset(from, to)`: record a move of the file and its
    /// sidecar, which keeps the asset's ids.
    pub(in crate::scene_editor) fn move_file(
        &mut self,
        project: &Path,
        from: &str,
        to: &str,
    ) -> Result<(), String> {
        let source = self.existing(project, from)?;
        let destination = self.free(project, from, to)?;
        self.count_write()?;
        self.operations.push(Operation::Move {
            relative: (format!("{ASSETS}/{from}"), format!("{ASSETS}/{to}")),
            sidecar: sidecar(&source).symlink_metadata().is_ok(),
            from: source,
            to: destination,
        });
        Ok(())
    }

    /// `editor.delete_asset(path)`: record a move of the file and its
    /// sidecar into the project's trash.
    pub(in crate::scene_editor) fn delete(
        &mut self,
        project: &Path,
        path: &str,
    ) -> Result<(), String> {
        let source = self.existing(project, path)?;
        let root = self
            .assets
            .as_deref()
            .and_then(Path::parent)
            .ok_or_else(|| message(Text::ScriptFileOutside, path))?
            .to_path_buf();
        self.count_write()?;
        self.operations.push(Operation::Delete {
            relative: format!("{ASSETS}/{path}"),
            sidecar: sidecar(&source).symlink_metadata().is_ok(),
            path: source,
            trash: root.join(TRASH),
        });
        Ok(())
    }

    /// `editor.create_material(path)`: stage a new material's text.
    pub(in crate::scene_editor) fn create_material(
        &mut self,
        project: &Path,
        path: &str,
    ) -> Result<(), String> {
        let checked = check_path(path, &[])?;
        let stem = checked
            .name
            .len()
            .checked_sub(MATERIAL.len())
            .filter(|_| checked.name.to_ascii_lowercase().ends_with(MATERIAL))
            .map(|end| &checked.name[..end])
            .filter(|stem| !stem.is_empty())
            .ok_or_else(|| message(Text::ScriptFileMaterialName, path))?;
        let text = material_text(stem).map_err(|error| io_error(path, error))?;
        if self.writes >= MAX_WRITES {
            return Err(Text::ScriptFileTooMany
                .plain()
                .replace("{max}", &MAX_WRITES.to_string()));
        }
        self.stage(project, path, &checked, &text, false)?;
        self.materials.push(format!("{ASSETS}/{path}"));
        Ok(())
    }

    /// Make one recorded operation at commit.
    pub(super) fn commit_operation(&mut self, operation: Operation) -> Result<(), String> {
        match operation {
            Operation::Copy {
                relative,
                to,
                file,
                sidecar: staged_sidecar,
            } => {
                let shown = relative.1.trim_start_matches("Assets/").to_owned();
                let mut files = Vec::new();
                let result = file
                    .persist_noclobber(&to)
                    .map_err(|failure| io_error(&shown, failure.error))
                    .and_then(|_| {
                        files.push(to.clone());
                        match staged_sidecar {
                            Some(staged) => staged
                                .persist_noclobber(sidecar(&to))
                                .map(|_| files.push(sidecar(&to)))
                                .map_err(|failure| io_error(&shown, failure.error)),
                            None => Ok(()),
                        }
                    });
                self.done.push(Done::Created { relative, files });
                result
            }
            Operation::Move {
                relative,
                from,
                to,
                sidecar: with_sidecar,
            } => {
                let shown = relative.0.trim_start_matches("Assets/").to_owned();
                let mut pairs = vec![(from.clone(), to.clone())];
                if with_sidecar {
                    pairs.push((sidecar(&from), sidecar(&to)));
                }
                self.rename_pairs((relative.0, Some(relative.1)), pairs, None, &shown)
            }
            Operation::Delete {
                relative,
                path,
                sidecar: with_sidecar,
                trash,
            } => {
                let shown = relative.trim_start_matches("Assets/").to_owned();
                match fs::create_dir(&trash) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(io_error(&shown, error)),
                }
                let folder = tempfile::Builder::new()
                    .prefix("asset-")
                    .tempdir_in(&trash)
                    .map_err(|error| io_error(&shown, error))?
                    .keep();
                let name = path.file_name().unwrap_or_default();
                let mut pairs = vec![(path.clone(), folder.join(name))];
                if with_sidecar {
                    pairs.push((sidecar(&path), sidecar(&folder.join(name))));
                }
                self.rename_pairs((relative, None), pairs, Some(folder), &shown)
            }
        }
    }

    /// Rename each pair in order, recording what was renamed even when one
    /// fails, so a rollback can put it back.
    fn rename_pairs(
        &mut self,
        relative: (String, Option<String>),
        pairs: Vec<(PathBuf, PathBuf)>,
        folder: Option<PathBuf>,
        shown: &str,
    ) -> Result<(), String> {
        let mut renamed = Vec::new();
        let mut result = Ok(());
        for (from, to) in pairs {
            if let Err(error) = rename_new(&from, &to) {
                result = Err(io_error(shown, error));
                break;
            }
            renamed.push((from, to));
        }
        self.done.push(Done::Renamed {
            relative,
            pairs: renamed,
            folder,
        });
        result
    }

    /// Undo the operations made at commit, newest first. Returns what could
    /// not be put back, with why.
    pub(super) fn undo_operations(&mut self) -> Vec<String> {
        let mut left = Vec::new();
        for done in std::mem::take(&mut self.done).into_iter().rev() {
            match done {
                Done::Created { relative, files } => {
                    for file in files.iter().rev() {
                        if let Err(error) = remove_created(file) {
                            left.push(format!("{} ({error})", relative.1));
                        }
                    }
                }
                Done::Renamed {
                    relative,
                    pairs,
                    folder,
                } => {
                    for (from, to) in pairs.iter().rev() {
                        if let Err(error) = rename_new(to, from) {
                            left.push(format!("{} ({error})", relative.0));
                        }
                    }
                    if let Some(folder) = folder {
                        let _ = fs::remove_dir(folder);
                    }
                }
            }
        }
        left
    }

    /// The Console's lists after a run: copies and moves as "from to to",
    /// deletes and new materials as paths.
    pub(in crate::scene_editor) fn changes(&self) -> Changes {
        let mut changes = Changes::default();
        for done in &self.done {
            match done {
                Done::Created { relative, .. } => changes
                    .copied
                    .push(format!("{} to {}", relative.0, relative.1)),
                Done::Renamed {
                    relative: (from, Some(to)),
                    ..
                } => changes.moved.push(format!("{from} to {to}")),
                Done::Renamed {
                    relative: (path, None),
                    ..
                } => changes.deleted.push(path.clone()),
            }
        }
        changes.created = self
            .committed
            .iter()
            .filter(|committed| self.materials.contains(&committed.relative))
            .map(|committed| committed.relative.clone())
            .collect();
        changes
    }
}

/// What a successful run did to Assets besides writing text files.
#[derive(Default)]
pub(in crate::scene_editor) struct Changes {
    pub(in crate::scene_editor) copied: Vec<String>,
    pub(in crate::scene_editor) moved: Vec<String>,
    pub(in crate::scene_editor) deleted: Vec<String>,
    pub(in crate::scene_editor) created: Vec<String>,
}

/// The project's trash folder, which the Assets pane's Delete also uses.
const TRASH: &str = ".rot-trash";
const MATERIAL: &str = ".material.json";

/// A new material's text, as the Assets pane's Create Material writes it.
#[cfg(any(target_os = "linux", windows))]
fn material_text(stem: &str) -> Result<Vec<u8>, String> {
    crate::scene_editor::project_assets::material_starter_bytes(stem, None)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn material_text(_stem: &str) -> Result<Vec<u8>, String> {
    Err("materials are made on Linux and Windows".into())
}
