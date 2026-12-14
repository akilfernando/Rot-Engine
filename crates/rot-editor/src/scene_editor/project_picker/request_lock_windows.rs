//! Keep one creator-confirmed request in the Windows discovery directory.

use rot_support::platform::ipc::PrivateDir;
use std::{fs::File, io};

pub(super) struct Claim {
    lock: File,
    _directory: PrivateDir,
}

impl Drop for Claim {
    fn drop(&mut self) {
        // Form completion reports immediately after this drop. File close and
        // process exit also release the lock, but Windows may defer that work.
        if let Err(error) = self.lock.unlock() {
            log::warn!("Could not release the New Project request lock. {error}");
        }
    }
}

pub(super) fn acquire() -> io::Result<Option<Claim>> {
    let directory = rot_support::discovery::directory();
    let name = directory
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::other("Invalid Windows discovery directory name"))?;
    acquire_in(name)
}

pub(super) fn acquire_in(name: &str) -> io::Result<Option<Claim>> {
    let directory = PrivateDir::open_or_create(name)?;
    let Some(lock) = directory.try_empty_lock("new-project-request.lock")? else {
        return Ok(None);
    };
    Ok(Some(Claim {
        lock,
        _directory: directory,
    }))
}
