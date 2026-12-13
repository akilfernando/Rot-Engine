use super::{
    classify, message, EntryKind, File, Identity, OpenFile, OsString, ProjectDirectory, CHANGED,
};
use rustix::fs::{open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags};
use std::io;
use std::os::unix::{ffi::OsStringExt, fs::MetadataExt};
use std::path::Component;

const DIRECT: OFlags = OFlags::NOFOLLOW.union(OFlags::CLOEXEC);
const DIRECTORY: OFlags = DIRECT.union(OFlags::DIRECTORY);
const PIN_DIRECTORY: OFlags = DIRECTORY.union(OFlags::PATH);

pub(super) struct Directory(File);

impl Directory {
    pub(super) fn open(project: &ProjectDirectory) -> Result<Self, String> {
        let expected = project.conversation_identity()?;
        // Pin every component without following symlinks. In particular the
        // captured absolute path must not acquire a symlink in a parent.
        let mut directory = open("/", PIN_DIRECTORY, Mode::empty())
            .map(File::from)
            .map_err(io::Error::from)
            .map_err(message)?;
        for component in project.root().components().skip(1) {
            let Component::Normal(name) = component else {
                return Err(CHANGED.into());
            };
            directory = openat(&directory, name, PIN_DIRECTORY, Mode::empty())
                .map(File::from)
                .map_err(io::Error::from)
                .map_err(message)?;
        }
        let directory = Self(directory);
        if directory.identity().map_err(message)?.device_and_inode() != expected {
            return Err(CHANGED.into());
        }
        Ok(directory)
    }

    pub(super) fn as_file(&self) -> &File {
        &self.0
    }

    pub(super) fn identity(&self) -> io::Result<Identity> {
        Identity::from_file(self.as_file())
    }

    pub(super) fn verify(&self) -> io::Result<()> {
        // A held Linux directory cannot change its type. The walk checks its
        // parent binding separately, as its directory entry is still mutable.
        Ok(())
    }

    pub(super) fn open_child(&self, name: &str) -> io::Result<Self> {
        let child = Self(openat(&self.0, name, PIN_DIRECTORY, Mode::empty())?.into());
        self.check_device(child.as_file())?;
        Ok(child)
    }

    pub(super) fn open_file(&self, name: &str) -> io::Result<OpenFile> {
        // Probe a possibly changed entry without opening its data. A FIFO or
        // device swapped into place must never supply bytes to the scanner.
        let probe = File::from(openat(&self.0, name, DIRECT | OFlags::PATH, Mode::empty())?);
        let probed = probe.metadata()?;
        if !probed.is_file() || probed.dev() != self.0.metadata()?.dev() {
            return Err(io::Error::other("Expected a direct regular file."));
        }
        let file = File::from(openat(
            &self.0,
            name,
            DIRECT | OFlags::RDONLY | OFlags::NONBLOCK,
            Mode::empty(),
        )?);
        if Identity::from_file(&file)? != Identity::from_metadata(&probed) {
            return Err(io::Error::other(CHANGED));
        }
        Ok(OpenFile { file })
    }

    pub(super) fn entries(&self) -> io::Result<impl Iterator<Item = io::Result<Entry>>> {
        let reader = openat(&self.0, ".", DIRECTORY | OFlags::RDONLY, Mode::empty())?;
        Ok(Dir::new(reader)?.filter_map(|entry| {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => return Some(Err(error.into())),
            };
            let name = entry.file_name().to_bytes();
            if name == b"." || name == b".." {
                return None;
            }
            Some(Ok(Entry {
                name: OsString::from_vec(name.to_vec()),
                kind: entry.file_type(),
                inode: entry.ino(),
            }))
        }))
    }

    fn check_device(&self, file: &File) -> io::Result<()> {
        if self.0.metadata()?.dev() != file.metadata()?.dev() {
            return Err(io::Error::other("The entry is on a different filesystem."));
        }
        Ok(())
    }
}

pub(super) struct Entry {
    pub(super) name: OsString,
    kind: FileType,
    inode: u64,
}

impl Entry {
    pub(super) fn class(&self, parent: &Directory, name: &str) -> io::Result<EntryKind> {
        let kind = if self.kind == FileType::Unknown {
            let stat = statat(&parent.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
            if stat.st_ino != self.inode {
                return Err(io::Error::other(CHANGED));
            }
            FileType::from_raw_mode(stat.st_mode)
        } else {
            self.kind
        };
        Ok(match kind {
            FileType::Directory => EntryKind::Directory,
            FileType::RegularFile => EntryKind::File,
            FileType::Symlink => EntryKind::Redirected,
            _ => EntryKind::Other,
        })
    }

    pub(super) fn verify(&self, file: &File) -> io::Result<()> {
        let metadata = file.metadata()?;
        let kind = match self.kind {
            FileType::Directory => EntryKind::Directory,
            FileType::RegularFile => EntryKind::File,
            FileType::Unknown => classify(&metadata),
            _ => EntryKind::Other,
        };
        if metadata.ino() != self.inode || classify(&metadata) != kind {
            return Err(io::Error::other(CHANGED));
        }
        Ok(())
    }
}

pub(super) fn is_assets(name: &str) -> bool {
    name == "Assets"
}

pub(super) fn valid_leaf(name: &str) -> bool {
    !name.contains(['/', '\\']) && !name.chars().any(char::is_control)
}
