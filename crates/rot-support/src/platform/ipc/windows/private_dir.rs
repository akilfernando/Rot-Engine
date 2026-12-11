use super::{current_user_sid, permission_denied};
use crate::platform::delete_open_file;
use crate::platform::open_files::{create_directory, create_lock_file, volume_root};
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf, Prefix},
};
use windows_permissions::{
    constants::{AceFlags, AceType, SeObjectType::SE_FILE_OBJECT, SecurityInformation},
    wrappers::{
        ConvertSecurityDescriptorToStringSecurityDescriptor, ConvertSidToStringSid,
        GetSecurityInfo, SetSecurityInfo,
    },
    LocalBox, SecurityDescriptor,
};
use winsafe::{co, GetDriveType};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;
const FILE_SHARE_DELETE: u32 = 4;
const FILE_LIST_DIRECTORY: u32 = 0x01;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const DELETE: u32 = 0x0001_0000;
const GENERIC_READ: u32 = 0x8000_0000;
const READ_CONTROL: u32 = 0x0002_0000;
const WRITE_DAC: u32 = 0x0004_0000;
const WRITE_OWNER: u32 = 0x0008_0000;
const FILE_ALL_ACCESS: u32 = 0x001f_01ff;

const SYSTEM: &str = "S-1-5-18";
const ADMINISTRATORS: &str = "S-1-5-32-544";
const CREATOR_OWNER: &str = "S-1-3-0";
const OWNER_RIGHTS: &str = "S-1-3-4";

pub struct PrivateDir {
    path: PathBuf,
    user_sid: String,
    // Keep ancestry and the managed directory open without FILE_SHARE_DELETE.
    _pins: Vec<File>,
}

impl PrivateDir {
    pub fn open_or_create(name: &str) -> io::Result<Self> {
        Self::open_local(name, true)
    }

    pub fn open(name: &str) -> io::Result<Self> {
        Self::open_local(name, false)
    }

    fn open_local(name: &str, create: bool) -> io::Result<Self> {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or_else(|| permission_denied("LOCALAPPDATA is unavailable"))?;
        Self::open_under(&base, name, create)
    }

    fn open_under(base: &Path, name: &str, create: bool) -> io::Result<Self> {
        Self::open_checked(base, name, create, None)
    }

    /// Open private local storage outside the given directory identity.
    /// The identity is the volume serial and the low and high file ID words.
    /// Accepts an absolute path on a fixed local drive with a drive letter.
    /// Existing ancestry is checked by held handles before any creation.
    pub fn open_outside(path: &Path, excluded: [u64; 3], create: bool) -> io::Result<Option<Self>> {
        let base = path
            .parent()
            .ok_or_else(|| permission_denied("Missing storage base"))?;
        let name = path
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(|| permission_denied("Invalid storage folder name"))?;
        match Self::open_checked(base, name, create, Some(excluded)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound && !create => Ok(None),
            result => result.map(Some),
        }
    }

    fn open_checked(
        base: &Path,
        name: &str,
        create: bool,
        excluded: Option<[u64; 3]>,
    ) -> io::Result<Self> {
        check_name(name)?;
        let user_sid = current_user_sid()?;
        let create_parents = (create && excluded.is_some()).then_some(user_sid.as_str());
        let (mut path, mut pins) = pin_local_path(base, excluded, create_parents)?;
        check_acl(
            pins.last().expect("at least the root is pinned"),
            &user_sid,
            false,
        )
        .map_err(|error| acl_context(&path, error))?;
        path.push(name);

        let dir = open_directory(&path, READ_CONTROL, create.then_some(user_sid.as_str()))?;
        check_excluded(&dir, excluded)?;
        check_acl(&dir, &user_sid, true).map_err(|error| acl_context(&path, error))?;
        pins.push(dir);
        Ok(Self {
            path,
            user_sid,
            _pins: pins,
        })
    }

    /// Claim an empty private file without waiting. The file persists after the
    /// returned handle closes so concurrent callers always lock the same leaf.
    pub fn try_empty_lock(&self, name: &str) -> io::Result<Option<File>> {
        check_name(name)?;
        let path = self.path.join(name);
        let open = || no_delete_options().read(true).write(true).open(&path);
        let file = match open() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let acl = private_descriptor(&self.user_sid, false)?;
                match create_lock_file(&path, &acl) {
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => open()?,
                    result => result?,
                }
            }
            result => result?,
        };
        check_type(&file, false)?;
        check_acl(&file, &self.user_sid, true).map_err(|error| acl_context(&path, error))?;
        if file.metadata()?.len() != 0 {
            return Err(permission_denied("Windows IPC lock file must be empty"));
        }
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn file(&self, name: &str) -> io::Result<File> {
        self.open_file(
            name,
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        )
    }

    fn open_file(&self, name: &str, access: u32, share: u32) -> io::Result<File> {
        check_name(name)?;
        let file = no_delete_options()
            .share_mode(share)
            .access_mode(access)
            .open(self.path.join(name))?;
        check_type(&file, false)?;
        check_acl(&file, &self.user_sid, true)
            .map_err(|error| acl_context(&self.path.join(name), error))?;
        Ok(file)
    }

    pub fn create_file(&self, name: &str) -> io::Result<File> {
        check_name(name)?;
        let mut file = no_delete_options()
            .read(true)
            .write(true)
            .access_mode(FILE_ALL_ACCESS)
            .create_new(true)
            .open(self.path.join(name))?;
        check_type(&file, false)?;
        let acl = private_descriptor(&self.user_sid, false)?;
        set_acl(&mut file, &acl)?;
        check_acl(&file, &self.user_sid, true)
            .map_err(|error| acl_context(&self.path.join(name), error))?;
        Ok(file)
    }

    /// Open a cooperative update lock only after checking the same file handle.
    pub fn lock_file(&self, name: &str) -> io::Result<File> {
        check_name(name)?;
        match self.create_file(name) {
            Ok(file) => drop(file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error),
        }
        let file = no_delete_options()
            .read(true)
            .write(true)
            .open(self.path.join(name))?;
        check_type(&file, false)?;
        check_acl(&file, &self.user_sid, true)
            .map_err(|error| acl_context(&self.path.join(name), error))?;
        file.lock()?;
        Ok(file)
    }

    /// Publish completed bytes. Updating an existing file requires the caller
    /// to hold its update lock and supply the validated old file identity.
    pub fn publish(
        &self,
        name: &str,
        bytes: &[u8],
        previous: Option<FileStamp>,
    ) -> io::Result<FileStamp> {
        check_name(name)?;
        let mut entropy = [0u8; 16];
        super::unpredictable_bytes(&mut entropy)?;
        let temporary = format!("pending-{:032x}", u128::from_le_bytes(entropy));
        let mut file = self.create_file(&temporary)?;
        let result = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            let identity = FileStamp::from_handle(&file)?;
            drop(file);
            let from = self.path.join(&temporary);
            let to = self.path.join(name);
            if let Some(previous) = previous {
                if !previous.matches(&self.file(name)?)? {
                    return Err(permission_denied(
                        "Windows IPC file changed before replacement",
                    ));
                }
                fs::rename(from, to)?;
            } else {
                // Linking the completed file fails if the destination exists.
                fs::hard_link(from, to)?;
            }
            Ok(identity)
        })();
        let _ = self.remove_file(&temporary);
        result
    }

    /// A removal may only target the verified record owned by this endpoint.
    pub fn remove_if_same(&self, name: &str, identity: FileStamp) -> io::Result<()> {
        let file = self.open_file(name, GENERIC_READ | DELETE, FILE_SHARE_READ)?;
        if !identity.matches(&file)? {
            return Err(permission_denied("Windows IPC record was replaced"));
        }
        delete_open_file(&file)
    }

    /// Removes a uniquely named record in the held directory.
    pub fn remove_file(&self, name: &str) -> io::Result<()> {
        check_name(name)?;
        fs::remove_file(self.path.join(name))
    }

    /// Reads at most `limit` bytes after opening and validating the same handle.
    pub fn read_file(&self, name: &str, limit: usize) -> io::Result<(Vec<u8>, FileStamp)> {
        let file = self.file(name)?;
        let mut bytes = Vec::new();
        (&file)
            .take((limit as u64).saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Windows IPC file exceeds its size limit",
            ));
        }
        Ok((bytes, FileStamp::from_handle(&file)?))
    }
}

/// File identity captured from a validated handle while the file is pinned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp(fs_id::FileID);

impl FileStamp {
    pub fn from_handle(file: &File) -> io::Result<Self> {
        fs_id::FileID::new(file).map(Self)
    }

    pub fn matches(&self, file: &File) -> io::Result<bool> {
        Ok(self.0 == fs_id::FileID::new(file)?)
    }
}

fn pin_local_path(
    path: &Path,
    excluded: Option<[u64; 3]>,
    create_parents: Option<&str>,
) -> io::Result<(PathBuf, Vec<File>)> {
    let mut components = path.components();
    let disk = match (components.next(), components.next()) {
        (Some(Component::Prefix(prefix)), Some(Component::RootDir)) => match prefix.kind() {
            Prefix::Disk(disk) | Prefix::VerbatimDisk(disk) => disk,
            _ => return Err(permission_denied("Windows IPC requires a local drive")),
        },
        _ => return Err(permission_denied("Windows IPC requires an absolute path")),
    };
    if create_parents.is_some() {
        for component in components.clone() {
            check_component(component)?;
        }
    }
    let drive = format!("{}:\\", char::from(disk));
    if GetDriveType(Some(&drive)) != co::DRIVE::FIXED {
        return Err(permission_denied(
            "Windows IPC requires a fixed local drive",
        ));
    }
    let mut path = PathBuf::from(format!(r"\\?\{drive}"));
    let root = directory_handle(&path, 0)?;
    if excluded.is_some() {
        path = volume_root(&root)?;
        check_excluded(&root, excluded)?;
    }
    let mut pins = vec![root];
    let mut components = components.peekable();
    while let Some(component) = components.next() {
        path.push(check_component(component)?);
        let access = if components.peek().is_none() || create_parents.is_some() {
            READ_CONTROL
        } else {
            0
        };
        let directory = match directory_handle(&path, access) {
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && create_parents.is_some()
                    && pins.len() > 1 =>
            {
                let user = create_parents.expect("parent creation is enabled");
                let parent = pins.last().expect("the parent directory is pinned");
                check_acl(parent, user, false)
                    .map_err(|error| acl_context(path.parent().unwrap(), error))?;
                let directory = open_directory(&path, access, Some(user))?;
                check_acl(&directory, user, true).map_err(|error| acl_context(&path, error))?;
                directory
            }
            opened => opened?,
        };
        check_excluded(&directory, excluded)?;
        pins.push(directory);
    }
    // The drive root is never a private per-user base.
    if pins.len() == 1 {
        return Err(permission_denied(
            "Windows IPC requires a per-user base directory",
        ));
    }
    Ok((path, pins))
}

fn check_component(component: Component<'_>) -> io::Result<&OsStr> {
    let invalid = || permission_denied("Invalid component in Windows IPC path");
    let Component::Normal(part) = component else {
        return Err(invalid());
    };
    let display = part.to_string_lossy();
    // A verbatim component can contain '/', which PathBuf::push would parse
    // as a separator and skip a directory in the pinned ancestry walk.
    if display.ends_with(['.', ' ']) || display.contains([':', '/']) {
        return Err(invalid());
    }
    Ok(part)
}

fn check_excluded(file: &File, excluded: Option<[u64; 3]>) -> io::Result<()> {
    if let Some(excluded) = excluded {
        let id = fs_id::FileID::new(file)?;
        let file_id = id.internal_file_id();
        if [id.storage_id(), file_id as u64, (file_id >> 64) as u64] == excluded {
            return Err(permission_denied(
                "Choose local storage outside the project folder",
            ));
        }
    }
    Ok(())
}

fn open_directory(path: &Path, access: u32, user: Option<&str>) -> io::Result<File> {
    match directory_handle(path, access) {
        Err(error) if error.kind() == io::ErrorKind::NotFound && user.is_some() => {
            // Concurrent openers never see inherited permissions at the new leaf.
            let acl = private_descriptor(user.expect("directory creation is enabled"), true)?;
            match create_directory(path, &acl) {
                Ok(()) => (),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error),
            }
            directory_handle(path, access)
        }
        opened => opened,
    }
}

fn directory_handle(path: &Path, access: u32) -> io::Result<File> {
    let file = no_delete_options()
        .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | access)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    check_type(&file, true)?;
    Ok(file)
}

fn no_delete_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    options
}

fn check_type(file: &File, directory: bool) -> io::Result<()> {
    let metadata = file.metadata()?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || if directory {
            !metadata.is_dir()
        } else {
            !metadata.is_file()
        }
    {
        return Err(permission_denied(
            "Unexpected Windows IPC file type or reparse point",
        ));
    }
    Ok(())
}

fn check_name(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name.len() > 128
        || !name.as_bytes()[0].is_ascii_alphanumeric()
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid Windows IPC file name",
        ));
    }
    Ok(())
}

fn private_descriptor(user: &str, directory: bool) -> io::Result<LocalBox<SecurityDescriptor>> {
    let flags = if directory { "OICI" } else { "" };
    format!("O:{user}D:P(A;{flags};FA;;;{user})").parse()
}

fn set_acl(file: &mut File, descriptor: &SecurityDescriptor) -> io::Result<()> {
    let dacl = descriptor
        .dacl()
        .ok_or_else(|| permission_denied("Missing private Windows DACL"))?;
    let owner = descriptor
        .owner()
        .ok_or_else(|| permission_denied("Missing Windows IPC owner"))?;
    SetSecurityInfo(
        file,
        SE_FILE_OBJECT,
        SecurityInformation::Owner | SecurityInformation::Dacl | SecurityInformation::ProtectedDacl,
        Some(owner),
        None,
        Some(dacl),
        None,
    )
}

fn acl_context(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn check_acl(file: &File, user: &str, private: bool) -> io::Result<()> {
    let invalid = || permission_denied("Windows IPC path is not private to the current user");
    let descriptor = GetSecurityInfo(
        file,
        SE_FILE_OBJECT,
        SecurityInformation::Owner | SecurityInformation::Dacl,
    )?;
    let owner = ConvertSidToStringSid(descriptor.owner().ok_or_else(invalid)?)?;
    let trusted =
        |sid: &OsStr| sid == user || (!private && (sid == SYSTEM || sid == ADMINISTRATORS));
    if !trusted(&owner) {
        return Err(permission_denied("unexpected Windows IPC path owner"));
    }
    let acl = descriptor.dacl().ok_or_else(invalid)?;
    if private {
        let sddl = ConvertSecurityDescriptorToStringSecurityDescriptor(
            &descriptor,
            SecurityInformation::Dacl,
        )?;
        if !sddl.to_string_lossy().starts_with("D:P") {
            return Err(permission_denied(
                "Windows IPC path has an unprotected DACL",
            ));
        }
    }
    for index in 0..acl.len() {
        let ace = acl.get_ace(index).ok_or_else(invalid)?;
        match ace.ace_type() {
            AceType::ACCESS_DENIED_ACE_TYPE => (),
            AceType::ACCESS_ALLOWED_ACE_TYPE => {
                let sid = ConvertSidToStringSid(ace.sid().ok_or_else(invalid)?)?;
                let creator_only =
                    !private && sid == CREATOR_OWNER && ace.flags().contains(AceFlags::InheritOnly);
                // The Owner Rights SID only represents the owner already
                // checked above. Managed child objects keep a user-only ACL.
                let owner_only = !private && sid == OWNER_RIGHTS;
                if !trusted(&sid) && !creator_only && !owner_only {
                    return Err(permission_denied("unexpected Windows IPC access grant"));
                }
            }
            _ => return Err(invalid()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const REQUEST_LOCK: &str = "new-project-request.lock";

    #[test]
    fn windows_empty_lock_handles_concurrent_first_use_until_release() {
        use std::{sync::Barrier, thread};

        let location = tempfile::Builder::new()
            .prefix("rot-request-lock-")
            .tempdir_in(std::env::var_os("LOCALAPPDATA").unwrap())
            .unwrap();
        let arrive = Barrier::new(2);
        let checked = Barrier::new(2);
        let results = thread::scope(|scope| {
            let contender = || {
                arrive.wait();
                let result = PrivateDir::open_under(location.path(), "managed", true)
                    .and_then(|directory| directory.try_empty_lock(REQUEST_LOCK));
                // Keep whichever handle won open until both attempts finish.
                checked.wait();
                result
            };
            let first = scope.spawn(contender);
            let second = scope.spawn(contender);
            [
                first.join().unwrap().unwrap(),
                second.join().unwrap().unwrap(),
            ]
        });
        let [first, second] = results;
        assert_ne!(first.is_some(), second.is_some());
        let holder = first.or(second).unwrap();
        let identity = FileStamp::from_handle(&holder).unwrap();
        let directory = PrivateDir::open_under(location.path(), "managed", false).unwrap();
        assert!(directory.try_empty_lock(REQUEST_LOCK).unwrap().is_none());
        assert!(fs::remove_file(directory.path().join(REQUEST_LOCK)).is_err());

        holder.unlock().unwrap();
        drop(holder);
        let next = directory.try_empty_lock(REQUEST_LOCK).unwrap().unwrap();
        assert!(identity.matches(&next).unwrap());
        assert_eq!(next.metadata().unwrap().len(), 0);
    }

    #[test]
    fn windows_empty_lock_rejects_unsafe_storage_without_changes() {
        let location = tempfile::Builder::new()
            .prefix("rot-request-lock-")
            .tempdir_in(std::env::var_os("LOCALAPPDATA").unwrap())
            .unwrap();
        let directory = PrivateDir::open_under(location.path(), "managed", true).unwrap();
        let leaf = location.path().join("managed").join(REQUEST_LOCK);
        let outside = location.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep.txt"), b"existing outside").unwrap();
        let junction = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&leaf)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(junction.status.success(), "{junction:?}");
        assert!(directory.try_empty_lock(REQUEST_LOCK).is_err());
        assert_eq!(
            fs::read(leaf.join("keep.txt")).unwrap(),
            b"existing outside"
        );
        fs::remove_dir(&leaf).unwrap();

        File::create(&leaf).unwrap();
        assert!(directory.try_empty_lock(REQUEST_LOCK).is_err());
        assert_eq!(fs::metadata(&leaf).unwrap().len(), 0);
        fs::remove_file(&leaf).unwrap();

        let mut existing = directory.create_file(REQUEST_LOCK).unwrap();
        existing.write_all(b"existing lock contents").unwrap();
        drop(existing);
        assert!(directory.try_empty_lock(REQUEST_LOCK).is_err());
        assert_eq!(fs::read(&leaf).unwrap(), b"existing lock contents");
    }

    #[test]
    fn windows_publication_preserves_existing_and_rejects_stale_files() {
        let base = std::env::var_os("LOCALAPPDATA").unwrap();
        let location = tempfile::Builder::new()
            .prefix("rot-ipc-test-")
            .tempdir_in(base)
            .unwrap();
        let directory = PrivateDir::open_under(location.path(), "managed", true).unwrap();
        let lock = directory.lock_file("record.lock").unwrap();
        let first = directory.publish("record.json", b"first", None).unwrap();
        assert!(directory.publish("record.json", b"ignored", None).is_err());
        assert_eq!(
            directory.read_file("record.json", 20).unwrap(),
            (b"first".to_vec(), first)
        );
        let mut old_reader = directory.file("record.json").unwrap();
        let second = directory
            .publish("record.json", b"second", Some(first))
            .unwrap();
        let mut old_bytes = Vec::new();
        old_reader.read_to_end(&mut old_bytes).unwrap();
        assert_eq!(old_bytes, b"first");
        drop(old_reader);
        assert_ne!(first, second);
        assert!(directory
            .publish("record.json", b"ignored", Some(first))
            .is_err());
        assert!(directory.remove_if_same("record.json", first).is_err());
        assert_eq!(
            directory.read_file("record.json", 20).unwrap(),
            (b"second".to_vec(), second)
        );
        directory.remove_if_same("record.json", second).unwrap();
        drop(lock);
    }

    #[test]
    fn windows_discovery_base_accepts_owner_rights_for_its_verified_owner() {
        let base = std::env::var_os("LOCALAPPDATA").unwrap();
        let location = tempfile::Builder::new()
            .prefix("rot-owner-rights-")
            .tempdir_in(base)
            .unwrap();
        let user = current_user_sid().unwrap();
        let mut handle =
            directory_handle(location.path(), READ_CONTROL | WRITE_DAC | WRITE_OWNER).unwrap();
        let descriptor: LocalBox<SecurityDescriptor> =
            format!("O:{user}D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;OW)")
                .parse()
                .unwrap();
        set_acl(&mut handle, &descriptor).unwrap();
        drop(handle);

        let managed = PrivateDir::open_under(location.path(), "managed", true).unwrap();
        assert!(managed.publish("record.json", b"private", None).is_ok());
    }

    #[test]
    fn windows_private_directory_checks_records_by_handle() {
        let base = std::env::var_os("LOCALAPPDATA").unwrap();
        let location = tempfile::Builder::new()
            .prefix("rot-ipc-test-")
            .tempdir_in(base)
            .unwrap();
        let root = location.path();
        let private = PrivateDir::open_under(root, "managed", true).unwrap();
        let mut record = private.create_file("record.json").unwrap();
        let stamp = FileStamp::from_handle(&record).unwrap();
        record.write_all(b"valid").unwrap();
        drop(record);

        let reopened = PrivateDir::open_under(root, "managed", false).unwrap();
        let (bytes, read_stamp) = reopened.read_file("record.json", 5).unwrap();
        assert_eq!(bytes, b"valid");
        assert!(stamp
            .matches(&reopened.file("record.json").unwrap())
            .unwrap());
        let other = reopened.create_file("other.json").unwrap();
        assert!(!read_stamp.matches(&other).unwrap());
        drop(other);
        reopened.remove_file("other.json").unwrap();
        assert!(reopened.read_file("record.json", 4).is_err());
        assert!(reopened.create_file("record.json").is_err());
        assert!(reopened.file(r"..\other.json").is_err());

        let loose = reopened.path().join("loose.json");
        // A normally inherited DACL is not explicitly protected.
        File::create(loose).unwrap();
        assert_eq!(
            reopened.file("loose.json").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
