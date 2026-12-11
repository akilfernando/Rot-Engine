//! The Linux descriptor-relative conversation store.

use super::{changed_record, inside_project, Store, MAX_RECORD};
use rustix::fd::OwnedFd;
use rustix::fs::{
    fchmod, flock, fstat, fsync, mkdirat, open, openat, renameat, statat, unlinkat, AtFlags,
    FileType, FlockOperation, Mode, OFlags, Stat,
};
use rustix::io::Errno;
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, PathBuf};

pub(super) type FolderIdentity = [u64; 2];

pub(super) fn default_directory() -> Option<PathBuf> {
    Some(
        rot_support::platform::dirs::state_dir_raw()?
            .join("rot")
            .join("agent-conversations"),
    )
}

pub(super) fn os_bytes(value: &OsStr) -> Vec<u8> {
    value.as_bytes().to_vec()
}

const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
const PRIVATE_FILE: Mode = Mode::RUSR.union(Mode::WUSR);

impl Store {
    pub(super) fn remove_record(&self, expected: Option<[u8; 32]>) -> io::Result<bool> {
        let Some(dir) = self.open_directory(false)? else {
            return Ok(false);
        };
        let _lock = lock_directory(&dir)?;
        let Some(current) = self.record_stamp(&dir)? else {
            return Ok(false);
        };
        if Some(current) != expected {
            return Err(changed_record());
        }
        unlinkat(&dir, self.record_name.as_str(), AtFlags::empty())?;
        fsync(&dir)?;
        Ok(true)
    }

    pub(super) fn open_directory(&self, create: bool) -> io::Result<Option<OwnedFd>> {
        let mut dir = open("/", DIRECTORY, Mode::empty())?;
        let mut stat = fstat(&dir)?;
        for component in self.directory.components() {
            let name = match component {
                Component::RootDir => continue,
                Component::Normal(name) => name,
                _ => return Err(io::Error::new(io::ErrorKind::InvalidInput,
                    "The local conversation folder must use an absolute path without parent traversal.")),
            };
            dir = match openat(&dir, name, DIRECTORY, Mode::empty()) {
                Err(Errno::NOENT) if create => {
                    match mkdirat(&dir, name, Mode::RWXU) {
                        Ok(()) => fsync(&dir)?,
                        Err(Errno::EXIST) => {}
                        Err(error) => return Err(error.into()),
                    }
                    openat(&dir, name, DIRECTORY, Mode::empty())?
                }
                Err(Errno::NOENT) => return Ok(None),
                result => result?,
            };
            stat = fstat(&dir)?;
            if [stat.st_dev, stat.st_ino] == self.identity.folder_identity {
                return Err(inside_project());
            }
        }
        verify_private(&stat, FileType::Directory)?;
        Ok(Some(dir))
    }

    fn record_metadata(&self, dir: &OwnedFd) -> io::Result<Option<Stat>> {
        match statat(dir, self.record_name.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => {
                verify_private(&stat, FileType::RegularFile)?;
                Ok(Some(stat))
            }
            Err(Errno::NOENT) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn read_record(&self, dir: &OwnedFd) -> io::Result<Option<Vec<u8>>> {
        if self.record_metadata(dir)?.is_none() {
            return Ok(None);
        }
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = match openat(dir, self.record_name.as_str(), flags, Mode::empty()) {
            Err(Errno::NOENT) => return Ok(None),
            result => result?,
        };
        let stat = fstat(&fd)?;
        verify_private(&stat, FileType::RegularFile)?;
        let size = usize::try_from(stat.st_size).map_err(|_| oversized_record())?;
        if size > MAX_RECORD {
            return Err(oversized_record());
        }
        let mut bytes = Vec::with_capacity(size);
        File::from(fd)
            .take(MAX_RECORD as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_RECORD {
            return Err(oversized_record());
        }
        Ok(Some(bytes))
    }

    fn record_stamp(&self, dir: &OwnedFd) -> io::Result<Option<[u8; 32]>> {
        Ok(self
            .read_record(dir)?
            .map(|bytes| Sha256::digest(bytes).into()))
    }

    pub(super) fn publish(
        &self,
        dir: &OwnedFd,
        publication: &str,
        bytes: &[u8],
        expected: Option<[u8; 32]>,
    ) -> io::Result<()> {
        let _lock = lock_directory(dir)?;
        if self.record_stamp(dir)? != expected {
            return Err(changed_record());
        }
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let temporary_name = format!(".{publication}.tmp");
        let temporary_name = temporary_name.as_str();
        let mut file = File::from(openat(dir, temporary_name, flags, PRIVATE_FILE)?);
        let result = (|| -> io::Result<()> {
            fchmod(&file, PRIVATE_FILE)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            renameat(dir, temporary_name, dir, self.record_name.as_str())?;
            fsync(dir)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = unlinkat(dir, temporary_name, AtFlags::empty());
        }
        result
    }
}

pub(super) struct DirectoryLock<'a> {
    dir: &'a OwnedFd,
}

impl Drop for DirectoryLock<'_> {
    fn drop(&mut self) {
        // A forked child may still hold this open file description until exec.
        let _ = flock(self.dir, FlockOperation::Unlock);
    }
}

pub(super) fn lock_directory(dir: &OwnedFd) -> io::Result<DirectoryLock<'_>> {
    match flock(dir, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(DirectoryLock { dir }),
        Err(Errno::WOULDBLOCK) => Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "Another editor is saving a conversation. Try again.",
        )),
        Err(error) => Err(error.into()),
    }
}

fn verify_private(stat: &Stat, kind: FileType) -> io::Result<()> {
    if FileType::from_raw_mode(stat.st_mode) != kind
        || stat.st_uid != rustix::process::geteuid().as_raw()
        || stat.st_mode & 0o077 != 0
        || (kind == FileType::RegularFile && stat.st_nlink != 1)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Local conversation storage must be owned by this user and private, with no links.",
        ));
    }
    Ok(())
}

fn oversized_record() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "The saved conversation is too large.",
    )
}
