use super::{
    classify, message, EntryKind, File, Identity, OpenFile, OsString, ProjectDirectory, CHANGED,
};
use rot_support::platform::{valid_windows_leaf, PublicationDirectory};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::io;
use std::os::windows::fs::MetadataExt;

pub(super) struct Directory {
    held: PublicationDirectory,
}

impl Directory {
    pub(super) fn open(project: &ProjectDirectory) -> Result<Self, String> {
        let held = PublicationDirectory::open_for_read(project.root()).map_err(message)?;
        let directory = Self { held };
        if directory.identity().map_err(message)?.volume_and_file_id()
            != project.conversation_identity()?
        {
            return Err(CHANGED.into());
        }
        directory.verify().map_err(message)?;
        Ok(directory)
    }

    pub(super) fn as_file(&self) -> &File {
        self.held.as_file()
    }

    pub(super) fn identity(&self) -> io::Result<Identity> {
        Identity::from_file(self.as_file())
    }

    pub(super) fn verify(&self) -> io::Result<()> {
        self.held.verify_direct()
    }

    pub(super) fn open_child(&self, name: &str) -> io::Result<Self> {
        let mut held = self.held.clone();
        held.enter(name, false)?;
        if held.path()?.file_name() != Some(OsStr::new(name)) {
            return Err(io::Error::other(CHANGED));
        }
        Ok(Self { held })
    }

    pub(super) fn open_file(&self, name: &str) -> io::Result<OpenFile> {
        let (file, change_time) = self.held.open_read(name)?;
        Ok(OpenFile { file, change_time })
    }

    pub(super) fn entries(&self) -> io::Result<impl Iterator<Item = io::Result<Entry>>> {
        Ok(self.held.read_entries().map(|entry| {
            let entry = entry?;
            Ok(Entry {
                name: entry.name,
                file_id: entry.file_id,
                directory: entry.directory,
                redirected: entry.redirected,
                created: entry.created,
                modified: entry.modified,
                bytes: entry.bytes,
            })
        }))
    }
}

pub(super) struct Entry {
    pub(super) name: OsString,
    file_id: u128,
    directory: bool,
    redirected: bool,
    created: u64,
    modified: u64,
    bytes: u64,
}

impl Entry {
    pub(super) fn class(&self, _parent: &Directory, _name: &str) -> io::Result<EntryKind> {
        Ok(self.kind())
    }

    fn kind(&self) -> EntryKind {
        if self.redirected {
            EntryKind::Redirected
        } else if self.directory {
            EntryKind::Directory
        } else {
            EntryKind::File
        }
    }

    pub(super) fn verify(&self, file: &File) -> io::Result<()> {
        let opened = file.metadata()?;
        let [_, low, high] = Identity::from_file(file)?.volume_and_file_id();
        let file_id = u128::from(low) | (u128::from(high) << 64);
        if file_id == 0
            || file_id != self.file_id
            || classify(&opened) != self.kind()
            || opened.creation_time() != self.created
            || (opened.is_file()
                && (opened.len() != self.bytes || opened.last_write_time() != self.modified))
        {
            return Err(io::Error::other(CHANGED));
        }
        Ok(())
    }
}

pub(super) fn is_assets(name: &str) -> bool {
    name.eq_ignore_ascii_case("Assets")
}

pub(super) fn valid_leaf(name: &str) -> bool {
    valid_windows_leaf(name)
}

pub(super) fn ambiguous_names(entries: &[Entry]) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut ambiguous = HashSet::new();
    for name in entries.iter().filter_map(|entry| entry.name.to_str()) {
        let key = name.to_lowercase();
        if !seen.insert(key.clone()) {
            ambiguous.insert(key);
        }
    }
    ambiguous
}
