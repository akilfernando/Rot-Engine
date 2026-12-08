//! Claim one AI-requested New Project form in this editor's discovery directory.

use rustix::fd::OwnedFd;
use rustix::fs::{
    flock, fstat, open, openat, statat, AtFlags, FileType, FlockOperation, Mode, OFlags, Stat,
};
use rustix::io::Errno;
use std::{io, path::Path};

const NAME: &str = "new-project-request.lock";

pub(super) fn acquire(directory: &Path) -> io::Result<Option<OwnedFd>> {
    rot_support::discovery::prepare(directory)?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let directory = open(directory, flags, Mode::empty())?;
    let owner = rot_support::platform::ipc::current_uid();
    let directory_stat = fstat(&directory)?;
    if directory_stat.st_uid != owner || directory_stat.st_mode & 0o777 != 0o700 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "New Project requests need a private discovery folder owned by this user.",
        ));
    }

    // Avoid opening special files. Recheck the actual descriptor after opening.
    match statat(&directory, NAME, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => check_lock_file(&stat, owner)?,
        Err(Errno::NOENT) => {}
        Err(error) => return Err(error.into()),
    };
    let flags =
        OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let lock = openat(&directory, NAME, flags, Mode::RUSR | Mode::WUSR)?;
    check_lock_file(&fstat(&lock)?, owner)?;
    // Closing the descriptor releases the claim. Leave the inode in place.
    match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Some(lock)),
        Err(Errno::WOULDBLOCK) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn check_lock_file(stat: &Stat, owner: u32) -> io::Result<()> {
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile
        || stat.st_uid != owner
        || stat.st_mode & 0o077 != 0
        || stat.st_nlink != 1
        || stat.st_size != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "The New Project request lock must be an empty private file owned by this user.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};

    #[test]
    fn claims_each_discovery_directory_until_close_and_reuses_the_inode() {
        let parent = tempfile::tempdir().unwrap();
        let discovery = parent.path().join("first");
        let independent = parent.path().join("second");
        let first = acquire(&discovery).unwrap().unwrap();
        let path = discovery.join(NAME);
        let original = fs::metadata(&path).unwrap();
        assert_eq!(original.len(), 0);
        assert_eq!(original.permissions().mode() & 0o777, 0o600);
        assert!(acquire(&discovery).unwrap().is_none());
        assert!(acquire(&independent).unwrap().is_some());
        drop(first);
        assert!(acquire(&discovery).unwrap().is_some());
        assert_eq!(fs::metadata(path).unwrap().ino(), original.ino());
    }

    #[test]
    fn unsafe_storage_is_a_setup_error_instead_of_contention() {
        let parent = tempfile::tempdir().unwrap();
        let discovery = parent.path().join("rot");
        rot_support::discovery::prepare(&discovery).unwrap();
        let target = parent.path().join("outside");
        fs::write(&target, "keep this").unwrap();
        let path = discovery.join(NAME);
        symlink(&target, &path).unwrap();
        assert!(acquire(&discovery).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep this");
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(acquire(&discovery).is_err());
        fs::remove_dir(&path).unwrap();
        fs::write(&path, []).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(acquire(&discovery).is_err());

        let alias = parent.path().join("alias");
        symlink(&discovery, &alias).unwrap();
        assert!(acquire(&alias).is_err());
    }
}
