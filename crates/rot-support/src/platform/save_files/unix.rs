use super::{read_bounded, unique_name, unsafe_entry};
use rustix::fs::{
    flock, fsync, linkat, mkdirat, open, openat, renameat, statat, unlinkat, AtFlags, Dir,
    FileType, FlockOperation, Mode, OFlags,
};
use rustix::io::Errno;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Component, Path};

const DIR_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW);
const CHECK_LINK: AtFlags = AtFlags::SYMLINK_NOFOLLOW;

pub struct SaveDirectory(File);

impl SaveDirectory {
    pub fn open(path: &Path, create: bool) -> io::Result<Option<Self>> {
        let mut directory = open("/", DIR_FLAGS, Mode::empty())?;
        for component in path.components() {
            let Component::Normal(name) = component else {
                continue;
            };
            directory = match openat(&directory, name, DIR_FLAGS, Mode::empty()) {
                Err(Errno::NOENT) if create => {
                    match mkdirat(&directory, name, Mode::RWXU) {
                        Ok(()) => fsync(&directory)?,
                        Err(Errno::EXIST) => {}
                        Err(error) => return Err(error.into()),
                    }
                    openat(&directory, name, DIR_FLAGS, Mode::empty())?
                }
                Err(Errno::NOENT) => return Ok(None),
                result => result?,
            };
        }
        Ok(Some(Self(directory.into())))
    }

    pub fn lock(&self) -> io::Result<File> {
        // Keep the lock on a separately opened description so the caller's
        // guard releases it even if the directory remains open.
        let lock = openat(&self.0, ".", DIR_FLAGS, Mode::empty())?;
        flock(&lock, FlockOperation::LockExclusive)?;
        Ok(lock.into())
    }

    pub fn read(&self, name: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        match statat(&self.0, name, CHECK_LINK) {
            Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile => {}
            Ok(_) => return Err(unsafe_entry()),
            Err(Errno::NOENT) => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        match openat(&self.0, name, flags, Mode::empty()) {
            Ok(file) => read_bounded(file.into(), limit).map(Some),
            Err(Errno::NOENT) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn names(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in Dir::read_from(&self.0)? {
            if let Ok(name) = entry?.file_name().to_str() {
                names.push(name.to_owned());
            }
        }
        Ok(names)
    }

    pub fn prepare(&self, bytes: &[u8]) -> io::Result<Pending<'_>> {
        loop {
            let name = unique_name("pending");
            let flags =
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            match openat(&self.0, name.as_str(), flags, Mode::RUSR | Mode::WUSR) {
                Ok(file) => {
                    let pending = Pending {
                        directory: self,
                        name,
                    };
                    let mut file = File::from(file);
                    file.write_all(bytes)?;
                    file.sync_all()?;
                    return Ok(pending);
                }
                Err(Errno::EXIST) => continue,
                Err(error) => return Err(error.into()),
            }
        }
    }

    pub fn quarantine(&self, name: &str) -> io::Result<()> {
        loop {
            let damaged = unique_name("damaged");
            // Do not follow the source even if a hostile process swaps it
            // with a symlink after validation.
            match linkat(&self.0, name, &self.0, damaged.as_str(), AtFlags::empty()) {
                Err(Errno::EXIST) => continue,
                result => return Ok(result?),
            }
        }
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        match unlinkat(&self.0, name, AtFlags::empty()) {
            Err(Errno::NOENT) => Ok(()),
            result => Ok(result?),
        }
    }

    pub fn sync(&self) -> io::Result<()> {
        Ok(fsync(&self.0)?)
    }
}

pub struct Pending<'a> {
    directory: &'a SaveDirectory,
    name: String,
}

impl Pending<'_> {
    pub fn publish(self, name: &str) -> io::Result<()> {
        Ok(renameat(
            &self.directory.0,
            self.name.as_str(),
            &self.directory.0,
            name,
        )?)
    }
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        let _ = self.directory.remove(&self.name);
    }
}
