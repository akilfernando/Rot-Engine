//! List and read the search inputs beneath the captured project directory.
use super::{FileKind, MAX_DEPTH, MAX_FILES, MAX_FILE_BYTES, MAX_ROWS};
use crate::platform::file_identity::{self, Identity};
use crate::scene_editor::project_startup::ProjectDirectory;
use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::io::{self, Read};

#[cfg(target_os = "linux")]
#[path = "project_uses_walk/linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "project_uses_walk/windows.rs"]
mod platform;
use platform::{Directory, Entry};

const MAX_ENTRIES: usize = MAX_FILES * 4;
const CHANGED: &str = "The file or a containing folder changed during the search.";
const CANCELLED: &str = "The search was cancelled.";

/// Both operations pin the same directory entries. A move also checks
/// the editor's Lua files and model resources, with their own byte limits.
pub(super) trait Document: Copy + Eq {
    const SETTINGS: Self;
    const SCENE: Self;
    const EDITOR: bool = false;
    fn byte_limit(self) -> u64 {
        MAX_FILE_BYTES
    }
}

impl Document for FileKind {
    const SETTINGS: Self = Self::ProjectSettings;
    const SCENE: Self = Self::Scene;
}

pub(super) struct Listing<K = FileKind> {
    pub(super) files: Vec<Candidate<K>>,
    pub(super) unreadable: Vec<(String, String)>,
    pub(super) truncated: bool,
}

impl<K> Default for Listing<K> {
    fn default() -> Self {
        Listing {
            files: Vec::new(),
            unreadable: Vec::new(),
            truncated: false,
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Candidate<K = FileKind> {
    pub(super) kind: K,
    pub(super) relative: String,
    // Project root first, then one identity per folder in the relative path.
    ancestors: Vec<Identity>,
    stamp: FileStamp,
}

#[derive(Clone, PartialEq, Eq)]
struct FileStamp {
    identity: Identity,
    size: u64,
    modified: std::time::SystemTime,
    #[cfg(target_os = "linux")]
    changed: (i64, i64),
    #[cfg(windows)]
    changed: i64,
}

struct OpenFile {
    file: File,
    #[cfg(windows)]
    change_time: i64,
}

impl OpenFile {
    fn stamp(&self) -> io::Result<FileStamp> {
        let file = &self.file;
        #[cfg(target_os = "linux")]
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata()?;
        if !metadata.is_file() || !file_identity::is_direct(&metadata) {
            return Err(io::Error::other(
                "Expected a regular file without redirection.",
            ));
        }
        if file_identity::has_other_links(&metadata) {
            return Err(io::Error::other("The file has multiple hard links."));
        }
        Ok(FileStamp {
            #[cfg(target_os = "linux")]
            identity: Identity::from_metadata(&metadata),
            #[cfg(windows)]
            identity: Identity::from_file(file)?,
            size: metadata.len(),
            modified: metadata.modified()?,
            #[cfg(target_os = "linux")]
            changed: (metadata.ctime(), metadata.ctime_nsec()),
            #[cfg(windows)]
            changed: self.change_time,
        })
    }
}

impl<K: Document> Candidate<K> {
    pub(super) fn size(&self) -> u64 {
        self.stamp.size
    }

    /// The catalog can also contain project-relative sources outside the
    /// normal Assets tree. Open only the registered components by name.
    #[cfg(any(target_os = "linux", test))]
    pub(super) fn registered(
        project: &ProjectDirectory,
        relative: &str,
        kind: K,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let mut directory = Directory::open(project)?;
        let mut ancestors = Vec::new();
        let mut parts = relative.split('/').peekable();
        loop {
            check_cancelled(cancelled)?;
            let name = parts.next().ok_or(CHANGED)?;
            if name.is_empty()
                || matches!(name, "." | "..")
                || !platform::valid_leaf(name)
                || ancestors.len() > MAX_DEPTH
            {
                return Err("Invalid or excessively deep registered source path.".into());
            }
            ancestors.push(directory.identity().map_err(message)?);
            if parts.peek().is_none() {
                let file = directory.open_file(name).map_err(message)?;
                let stamp = file.stamp().map_err(message)?;
                check_size(kind, stamp.size)?;
                return Ok(Self {
                    kind,
                    relative: relative.to_owned(),
                    ancestors,
                    stamp,
                });
            }
            directory = directory.open_child(name).map_err(message)?;
        }
    }

    pub(super) fn read(
        &self,
        project: &ProjectDirectory,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(File, Vec<u8>), String> {
        check_cancelled(cancelled)?;
        let (parent, name) = self.open_parent(project, cancelled)?;
        let mut file = parent.open_file(name).map_err(message)?;
        let stamp = file.stamp().map_err(message)?;
        if stamp != self.stamp {
            return Err(CHANGED.into());
        }
        check_size(self.kind, stamp.size)?;
        let mut bytes = Vec::new();
        let mut limited = (&mut file.file).take(stamp.size + 1);
        let mut block = [0u8; 64 * 1024];
        loop {
            check_cancelled(cancelled)?;
            let count = match limited.read(&mut block) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                result => result.map_err(message)?,
            };
            if count == 0 {
                break;
            }
            check_size(self.kind, bytes.len() as u64 + count as u64)?;
            bytes.extend_from_slice(&block[..count]);
        }
        if bytes.len() as u64 != stamp.size || file.stamp().map_err(message)? != stamp {
            return Err(CHANGED.into());
        }

        // Keep the original parent held through the read, and confirm the same
        // direct names still reach the searched file. Linux permits rename and
        // unlink even with the original handles open.
        let (current, _) = self.open_parent(project, cancelled)?;
        let named = current.open_file(name).map_err(message)?;
        if named.stamp().map_err(message)? != stamp {
            return Err(CHANGED.into());
        }
        parent.verify().map_err(message)?;
        current.verify().map_err(message)?;
        project.verify()?;
        check_cancelled(cancelled)?;
        Ok((file.file, bytes))
    }

    /// A parser can spend time working on bytes after read() returns. Do
    /// not publish a match for a newer write to the very same handle.
    pub(super) fn verify_current(
        &self,
        project: &ProjectDirectory,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let (parent, name) = self.open_parent(project, cancelled)?;
        let current = parent.open_file(name).map_err(message)?;
        if current.stamp().map_err(message)? != self.stamp {
            return Err(CHANGED.into());
        }
        parent.verify().map_err(message)?;
        project.verify()
    }

    /// Only this exact sibling may supply the prefab ID for nesting.
    pub(super) fn prefab_sidecar(
        &self,
        project: &ProjectDirectory,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let (parent, name) = self.open_parent(project, cancelled)?;
        let file = parent
            .open_file(&format!("{name}.rotmeta"))
            .map_err(message)?;
        let stamp = file.stamp().map_err(message)?;
        if stamp.size > rot_assets::MAX_PROJECT_SIDECAR_BYTES as u64 {
            return Err("The prefab sidecar is too large.".into());
        }
        Ok(Self {
            kind: self.kind,
            relative: format!("{}.rotmeta", self.relative),
            ancestors: self.ancestors.clone(),
            stamp,
        })
    }

    fn open_parent<'a>(
        &'a self,
        project: &ProjectDirectory,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(Directory, &'a str), String> {
        let mut parent = Directory::open(project)?;
        if parent.identity().map_err(message)? != self.ancestors[0] {
            return Err(CHANGED.into());
        }
        let mut parts = self.relative.split('/');
        for expected in &self.ancestors[1..] {
            check_cancelled(cancelled)?;
            let name = parts.next().expect("candidate folder");
            parent = parent.open_child(name).map_err(message)?;
            if parent.identity().map_err(message)? != *expected {
                return Err(CHANGED.into());
            }
        }
        Ok((parent, parts.next().expect("candidate name")))
    }
}

type ReadNames<'a, K> = dyn FnMut(&Candidate<K>) -> Vec<String> + 'a;

/// A settings file created after the root listing could add a scene
/// which the listing deliberately ignored.
pub(super) fn verify_no_settings(project: &ProjectDirectory) -> Result<(), String> {
    let directory = Directory::open(project)?;
    match directory.open_file(super::search::SETTINGS) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => project.verify(),
        Err(error) => Err(message(error)),
        Ok(_) => Err("Project settings appeared during the search. Search again.".into()),
    }
}

struct Scan<'a, K> {
    read_names: &'a mut ReadNames<'a, K>,
    listing: Listing<K>,
    entries: usize,
    halted: bool,
    kind_of: &'a dyn Fn(&str, bool) -> Option<K>,
    cancelled: &'a dyn Fn() -> bool,
}

#[cfg(test)]
fn list(
    project: &ProjectDirectory,
    kind_of: &dyn Fn(&str, bool) -> Option<FileKind>,
    cancelled: &dyn Fn() -> bool,
) -> Listing {
    list_project(project, kind_of, cancelled, &mut |_| Vec::new())
}

/// Read the settings candidate before selecting any other root files.
/// The caller spends the same byte budget and uses these same bytes for
/// both the custom scene names and the settings search result.
pub(super) fn list_project<K: Document>(
    project: &ProjectDirectory,
    kind_of: &dyn Fn(&str, bool) -> Option<K>,
    cancelled: &dyn Fn() -> bool,
    read_names: &mut ReadNames<'_, K>,
) -> Listing<K> {
    let mut scan = Scan {
        read_names,
        listing: Listing::default(),
        entries: 0,
        halted: false,
        kind_of,
        cancelled,
    };
    if scan.should_stop() {
        return scan.listing;
    }
    let root =
        Directory::open(project).and_then(|root| Ok((root.identity().map_err(message)?, root)));
    match root {
        Ok((identity, root)) => {
            scan.folder(&root, "", &mut vec![identity]);
            if let Err(error) = root
                .verify()
                .map_err(message)
                .and_then(|()| project.verify())
            {
                scan.listing.files.clear();
                scan.listing.unreadable.clear();
                scan.gap(".", error);
            }
        }
        Err(error) => scan.gap(".", error),
    }
    scan.listing
        .files
        .sort_unstable_by(|a, b| a.relative.cmp(&b.relative));
    scan.listing.unreadable.sort_unstable();
    scan.listing
}

impl<K: Document> Scan<'_, K> {
    fn folder(&mut self, directory: &Directory, prefix: &str, ancestors: &mut Vec<Identity>) {
        let label = if prefix.is_empty() { "." } else { prefix };
        let mut entries = Vec::new();
        let diagnostics_before = self.listing.unreadable.len();
        let listed = (|| -> io::Result<()> {
            directory.verify()?;
            for entry in directory.entries()? {
                if self.should_stop() {
                    break;
                }
                if self.entries == MAX_ENTRIES {
                    self.halt();
                    break;
                }
                self.entries += 1;
                match entry {
                    Ok(entry) => entries.push(entry),
                    Err(error) => self.gap(label, error),
                }
            }
            directory.verify()
        })();
        if let Err(error) = listed {
            self.listing.unreadable.truncate(diagnostics_before);
            self.gap(label, error);
            return;
        }

        let settings_first = |entry: &Entry| {
            !prefix.is_empty()
                || entry
                    .name
                    .to_str()
                    .is_none_or(|name| !super::search::same_name(name, super::search::SETTINGS))
        };
        entries.sort_unstable_by(|a, b| {
            settings_first(a)
                .cmp(&settings_first(b))
                .then_with(|| a.name.cmp(&b.name))
        });
        let mut declared = Vec::new();
        #[cfg(windows)]
        let ambiguous = platform::ambiguous_names(&entries);
        // If we hit the global entry limit in this folder, finish considering
        // the entries already counted but do not enumerate any more folders.
        let at_root = prefix.is_empty();
        for entry in entries {
            if (self.cancelled)() {
                self.halt();
                break;
            }
            let name = entry.name.to_string_lossy();
            let editor_script =
                K::EDITOR && super::search::same_name(prefix, "Editor") && name.ends_with(".lua");
            if name.starts_with('.')
                && !editor_script
                && !(at_root && super::search::same_name(&name, super::search::SETTINGS))
            {
                continue;
            }
            let kind = (self.kind_of)(&name, at_root).or_else(|| {
                (at_root
                    && declared
                        .iter()
                        .any(|file: &String| super::search::same_name(file, &name)))
                .then_some(K::SCENE)
            });
            let project_folder = at_root
                && (platform::is_assets(&name)
                    || K::EDITOR && super::search::same_name(&name, "Editor"));
            if at_root && !project_folder && kind.is_none() {
                continue;
            }
            let Some(name) = entry.name.to_str() else {
                self.gap(
                    label,
                    "An entry has a name that cannot be represented as a project path.",
                );
                continue;
            };
            #[cfg(windows)]
            if ambiguous.contains(&name.to_lowercase()) {
                self.gap(label, format!("Multiple entries match the name {name}."));
                continue;
            }
            let relative = if at_root {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            if !platform::valid_leaf(name) {
                self.gap(
                    label,
                    "An entry has a name that cannot be represented as a project path.",
                );
                continue;
            }
            let result = match entry.class(directory, name) {
                Ok(EntryKind::Directory) if !at_root || project_folder => {
                    if ancestors.len() > MAX_DEPTH {
                        self.listing.truncated = true;
                    } else if !self.halted {
                        self.descend(directory, &entry, name, &relative, ancestors);
                    }
                    continue;
                }
                Ok(EntryKind::Redirected) => Err("The entry redirects to another location.".into()),
                Ok(EntryKind::File) if !project_folder => {
                    let Some(kind) = kind else { continue };
                    if self.listing.files.len() == MAX_FILES {
                        self.halt();
                        break;
                    }
                    Self::candidate(directory, &entry, name, &relative, kind, ancestors)
                }
                Ok(_) if kind.is_some() || project_folder => {
                    Err("The entry is not an ordinary file or folder.".into())
                }
                Ok(_) => continue,
                Err(error) => Err(message(error)),
            };
            match result {
                Ok(candidate) => {
                    if candidate.kind == K::SETTINGS {
                        declared = (self.read_names)(&candidate);
                    }
                    self.listing.files.push(candidate);
                }
                Err(error) => self.gap(&relative, error),
            }
        }
    }

    fn descend(
        &mut self,
        parent: &Directory,
        entry: &Entry,
        name: &str,
        relative: &str,
        ancestors: &mut Vec<Identity>,
    ) {
        let child = parent.open_child(name).and_then(|child| {
            entry.verify(child.as_file())?;
            Ok((child.identity()?, child))
        });
        let (identity, child) = match child {
            Ok(child) => child,
            Err(error) => {
                self.gap(relative, error);
                return;
            }
        };
        let previous_files = self.listing.files.len();
        let previous_gaps = self.listing.unreadable.len();
        ancestors.push(identity.clone());
        self.folder(&child, relative, ancestors);
        ancestors.pop();
        if !parent
            .open_child(name)
            .and_then(|current| current.identity())
            .is_ok_and(|current| current == identity)
        {
            self.listing.files.truncate(previous_files);
            self.listing.unreadable.truncate(previous_gaps);
            self.gap(relative, CHANGED);
        }
    }

    fn candidate(
        directory: &Directory,
        entry: &Entry,
        name: &str,
        relative: &str,
        kind: K,
        ancestors: &[Identity],
    ) -> Result<Candidate<K>, String> {
        let file = directory.open_file(name).map_err(message)?;
        entry.verify(&file.file).map_err(message)?;
        let stamp = file.stamp().map_err(message)?;
        check_size(kind, stamp.size)?;
        Ok(Candidate {
            kind,
            relative: relative.into(),
            ancestors: ancestors.to_vec(),
            stamp,
        })
    }

    fn should_stop(&mut self) -> bool {
        if (self.cancelled)() {
            self.halt();
        }
        self.halted
    }

    fn gap(&mut self, file: &str, error: impl ToString) {
        if self.listing.unreadable.len() == MAX_ROWS {
            self.listing.truncated = true;
        } else {
            self.listing
                .unreadable
                .push((file.into(), error.to_string()));
        }
    }

    fn halt(&mut self) {
        self.listing.truncated = true;
        self.halted = true;
    }
}

#[derive(PartialEq, Eq)]
enum EntryKind {
    Directory,
    File,
    Redirected,
    Other,
}

fn classify(metadata: &Metadata) -> EntryKind {
    if !file_identity::is_direct(metadata) {
        EntryKind::Redirected
    } else if metadata.is_dir() {
        EntryKind::Directory
    } else if metadata.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    }
}

fn check_size(kind: impl Document, size: u64) -> Result<(), String> {
    if size > kind.byte_limit() {
        Err(format!("larger than {} MiB", kind.byte_limit() >> 20))
    } else {
        Ok(())
    }
}

fn check_cancelled(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

fn message(error: io::Error) -> String {
    error.to_string()
}

#[cfg(test)]
#[path = "project_uses_walk/tests.rs"]
mod tests;
