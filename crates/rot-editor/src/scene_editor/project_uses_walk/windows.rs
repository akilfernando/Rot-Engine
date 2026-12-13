use super::{
    classify, message, EntryKind, File, Identity, Metadata, OpenFile, OsString, ProjectDirectory,
    CHANGED,
};
use rot_support::platform::{valid_windows_leaf, PublicationDirectory};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;

pub(super) struct Directory {
    held: PublicationDirectory,
    path: PathBuf,
}

impl Directory {
    pub(super) fn open(project: &ProjectDirectory) -> Result<Self, String> {
        let path = project.root().to_owned();
        let held = PublicationDirectory::open_for_read(&path).map_err(message)?;
        let directory = Self { held, path };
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
        let path = self.path.join(name);
        Ok(Self { held, path })
    }

    pub(super) fn open_file(&self, name: &str) -> io::Result<OpenFile> {
        let (file, change_time) = self.held.open_read(name)?;
        Ok(OpenFile { file, change_time })
    }

    pub(super) fn entries(&self) -> io::Result<impl Iterator<Item = io::Result<Entry>>> {
        // PublicationDirectory holds every directory in the path against
        // deletion and writes while std enumerates the name.
        Ok(self.path.read_dir()?.map(|entry| {
            let entry = entry?;
            Ok(Entry {
                name: entry.file_name(),
                metadata: entry.metadata()?,
            })
        }))
    }
}

pub(super) struct Entry {
    pub(super) name: OsString,
    metadata: Metadata,
}

impl Entry {
    pub(super) fn class(&self, _parent: &Directory, _name: &str) -> io::Result<EntryKind> {
        Ok(classify(&self.metadata))
    }

    pub(super) fn verify(&self, file: &File) -> io::Result<()> {
        let opened = file.metadata()?;
        if classify(&opened) != classify(&self.metadata)
            || opened.creation_time() != self.metadata.creation_time()
            || (opened.is_file()
                && (opened.len() != self.metadata.len()
                    || opened.last_write_time() != self.metadata.last_write_time()))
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
