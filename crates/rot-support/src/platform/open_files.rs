//! Windows file operations that need creation-time ACLs or a held handle.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::{
    ffi::{OsStrExt, OsStringExt},
    fs::MetadataExt,
    io::{AsRawHandle, FromRawHandle},
};
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::{from_ref, null, null_mut, without_provenance_mut};
use std::sync::Arc;
use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FileRenameInformation, NtCreateFile, NtSetInformationFile, FILE_CREATE, FILE_DIRECTORY_FILE,
    FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION,
    FILE_SYNCHRONOUS_IO_NONALERT,
};
use windows_sys::Win32::Foundation::{
    DuplicateHandle, RtlNtStatusToDosError, GENERIC_READ, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE, NTSTATUS, OBJ_CASE_INSENSITIVE, STATUS_SUCCESS, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    FileBasicInfo, FileDispositionInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
    GetFinalPathNameByHandleW, SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE,
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_DISPOSITION_INFO,
    FILE_GENERIC_READ, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

mod read_directory;

const PATH_UNITS: usize = 32_768;
const LEAF_UNITS: usize = 255;
const DIRECTORY_ACCESS: u32 = FILE_TRAVERSE | FILE_READ_ATTRIBUTES;
const DIRECTORY_SHARE: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE;

#[repr(C)]
struct RenameBuffer {
    replace: u32,
    directory: HANDLE,
    name_bytes: u32,
    name: [u16; LEAF_UNITS + 2],
}

const _: () = {
    assert!(offset_of!(RenameBuffer, replace) == offset_of!(FILE_RENAME_INFORMATION, Anonymous));
    assert!(
        offset_of!(RenameBuffer, directory) == offset_of!(FILE_RENAME_INFORMATION, RootDirectory)
    );
    assert!(
        offset_of!(RenameBuffer, name_bytes) == offset_of!(FILE_RENAME_INFORMATION, FileNameLength)
    );
    assert!(offset_of!(RenameBuffer, name) == offset_of!(FILE_RENAME_INFORMATION, FileName));
    assert!(
        offset_of!(RenameBuffer, name) + size_of::<[u16; LEAF_UNITS + 2]>()
            >= size_of::<FILE_RENAME_INFORMATION>() + size_of::<[u16; LEAF_UNITS]>()
    );
};

/// Compare two paths with the same separators, including paths for which
/// no file exists yet. Locale-dependent case mappings can disagree with
/// Windows on names containing, for example, a Greek final sigma.
pub fn windows_names_equal(left: &str, right: &str) -> bool {
    use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
    if left.is_ascii() && right.is_ascii() {
        return left.eq_ignore_ascii_case(right);
    }
    let left: Vec<_> = left.encode_utf16().collect();
    let right: Vec<_> = right.encode_utf16().collect();
    let (Ok(a), Ok(b)) = (i32::try_from(left.len()), i32::try_from(right.len())) else {
        return true; // An uncheckable name must block a move.
    };
    // The two UTF-16 slices stay alive for the call. Lengths are in code
    // units, and the last argument requests an ordinal case-insensitive test.
    let result = unsafe { CompareStringOrdinal(left.as_ptr(), a, right.as_ptr(), b, 1) };
    result == CSTR_EQUAL || result == 0
}

/// Windows names accepted as one ordinary directory entry. Internal staging
/// names may start with a dot.
pub fn valid_windows_leaf(name: &str) -> bool {
    if name.is_empty()
        || name.encode_utf16().count() > LEAF_UNITS
        || name.ends_with(['.', ' '])
        || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !matches!(
        (stem.get(..3), stem.get(3..)),
        (
            Some("COM" | "LPT"),
            Some("0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        )
    )
}

fn leaf_units(name: &str) -> io::Result<Vec<u16>> {
    if !valid_windows_leaf(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a single Windows file or directory name.",
        ));
    }
    Ok(name.encode_utf16().collect())
}

/// Holds a plain Windows directory and every ancestor from the volume or
/// share root. Each child is opened by one name relative to the preceding handle.
#[derive(Clone)]
pub struct PublicationDirectory {
    directory: Arc<File>,
    ancestors: Vec<Arc<File>>,
    share: u32,
}

impl PublicationDirectory {
    /// Open an existing canonical drive or UNC share path.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_with_share(path, DIRECTORY_SHARE)
    }

    /// Hold folders against renames and writes to their directory handles
    /// while a caller enumerates the path. Existing readers can keep it open.
    pub fn open_for_read(path: &Path) -> io::Result<Self> {
        Self::open_with_share(path, FILE_SHARE_READ)
    }

    fn open_with_share(path: &Path, share: u32) -> io::Result<Self> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected a canonical Windows drive or share path.",
            )
        };
        let mut components = path.components().peekable();
        let Some(Component::Prefix(prefix)) = components.next() else {
            return Err(invalid());
        };
        if !matches!(
            prefix.kind(),
            Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(_, _)
        ) || components.next() != Some(Component::RootDir)
        {
            return Err(invalid());
        }
        // Translate the canonical Win32 prefix to the NT DOS devices namespace.
        // Supply the separator even when the path consists only of the root.
        let volume = r"\??\"
            .encode_utf16()
            .chain(prefix.as_os_str().encode_wide().skip(4))
            .chain(std::iter::once(u16::from(b'\\')))
            .collect();
        let read_access = |leaf| {
            if share == FILE_SHARE_READ && leaf {
                DIRECTORY_ACCESS | FILE_LIST_DIRECTORY
            } else {
                DIRECTORY_ACCESS
            }
        };
        let file = nt_open(
            None,
            volume,
            read_access(components.peek().is_none()),
            share,
            FILE_OPEN,
            FILE_OPEN_REPARSE_POINT,
        )?;
        let mut directory = Self {
            directory: Arc::new(plain_directory(file)?),
            ancestors: Vec::new(),
            share,
        };
        while let Some(component) = components.next() {
            let Component::Normal(name) = component else {
                return Err(invalid());
            };
            directory.enter_with_access(
                name.to_str().ok_or_else(invalid)?,
                false,
                read_access(components.peek().is_none()),
            )?;
        }
        Ok(directory)
    }

    /// The directory handle is available for confirming the caller's project identity.
    pub fn as_file(&self) -> &File {
        &self.directory
    }

    /// Move into an existing direct child directory, optionally creating it.
    pub fn enter(&mut self, name: &str, create: bool) -> io::Result<()> {
        let access = if self.share == FILE_SHARE_READ {
            DIRECTORY_ACCESS | FILE_LIST_DIRECTORY
        } else {
            DIRECTORY_ACCESS
        };
        self.enter_with_access(name, create, access)
    }

    fn enter_with_access(&mut self, name: &str, create: bool, access: u32) -> io::Result<()> {
        let units = leaf_units(name)?;
        let open = || {
            nt_open(
                Some(&self.directory),
                units.clone(),
                access,
                self.share,
                FILE_OPEN,
                FILE_OPEN_REPARSE_POINT,
            )
        };
        let child = match open() {
            Err(error) if create && error.kind() == io::ErrorKind::NotFound => {
                match nt_open(
                    Some(&self.directory),
                    units.clone(),
                    access,
                    DIRECTORY_SHARE,
                    FILE_CREATE,
                    FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT,
                ) {
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => open()?,
                    result => result?,
                }
            }
            result => result?,
        };
        let child = Arc::new(plain_directory(child)?);
        self.ancestors
            .push(std::mem::replace(&mut self.directory, child));
        Ok(())
    }

    /// Recheck the opened directories without resolving their names again.
    pub fn verify_direct(&self) -> io::Result<()> {
        for directory in self
            .ancestors
            .iter()
            .chain(std::iter::once(&self.directory))
        {
            check_directory(directory)?;
        }
        Ok(())
    }

    /// Enumerate names and file IDs on a read directory's held handle.
    /// Start one enumeration per directory handle at a time.
    pub fn read_entries(&self) -> impl Iterator<Item = io::Result<read_directory::Entry>> {
        read_directory::entries(Arc::clone(&self.directory))
    }

    /// Open one direct ordinary file for reading while excluding writers.
    /// Return its change time as well as the handle so callers can compare
    /// observations even if a file has kept its size and last-write time.
    pub fn open_read(&self, name: &str) -> io::Result<(File, i64)> {
        let (file, _) = self.open_direct_file(name, GENERIC_READ)?;
        let changed = file_change_time(&file)?;
        Ok((file, changed))
    }

    /// Open an existing direct file for a same-name move. Readers must share
    /// delete access. Writers and other deleters cannot hold the file open.
    pub fn open_move(&self, name: &str) -> io::Result<MoveFile> {
        let (file, information) = self.open_direct_file(name, GENERIC_READ | DELETE)?;
        // An empty relative name reopens the held parent with independent
        // enumeration state and without resolving any ancestor name.
        let parent = nt_open(
            Some(self.as_file()),
            Vec::new(),
            FILE_LIST_DIRECTORY,
            DIRECTORY_SHARE,
            FILE_OPEN,
            FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT,
        )?;
        let legacy_id =
            (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow);
        read_directory::verify_entry(parent, name, &file, legacy_id)?;
        let read_file = read_only_duplicate(&file)?;
        Ok(MoveFile {
            file,
            read_file,
            origin: self.clone(),
            name: name.to_owned(),
        })
    }

    fn open_direct_file(
        &self,
        name: &str,
        access: u32,
    ) -> io::Result<(File, BY_HANDLE_FILE_INFORMATION)> {
        let file = nt_open(
            Some(&self.directory),
            leaf_units(name)?,
            access,
            FILE_SHARE_READ,
            FILE_OPEN,
            FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT,
        )?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other("Expected a direct regular file."));
        }
        if held_path(&file)?.file_name() != Some(OsStr::new(name)) {
            return Err(io::Error::other("The opened file has a different name."));
        }
        let mut information = BY_HANDLE_FILE_INFORMATION::default();
        // The File owns the handle for the duration of the synchronous call,
        // which writes one fixed-size structure into the supplied buffer.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if information.nNumberOfLinks > 1 {
            return Err(io::Error::other("The file has multiple hard links."));
        }
        Ok((file, information))
    }

    /// Read the held directory's spelling for a catalog source path.
    pub fn path(&self) -> io::Result<PathBuf> {
        held_path(&self.directory)
    }

    /// Probe the direct entry, including links, without following it.
    pub fn occupied(&self, name: &str) -> io::Result<bool> {
        match nt_open(
            Some(&self.directory),
            leaf_units(name)?,
            FILE_READ_ATTRIBUTES,
            DIRECTORY_SHARE | FILE_SHARE_DELETE,
            FILE_OPEN,
            FILE_OPEN_REPARSE_POINT,
        ) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Create a new direct child, pinned for rename or removal. Unlike
    /// enter, this never adopts an entry created by someone else.
    pub fn create_folder(&self, name: &str) -> io::Result<PublicationFolder> {
        let file = nt_open(
            Some(&self.directory),
            leaf_units(name)?,
            DIRECTORY_ACCESS | DELETE,
            DIRECTORY_SHARE,
            FILE_CREATE,
            FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT,
        )?;
        if let Err(error) = check_directory(&file) {
            if let Err(cleanup) = delete_open_file(&file) {
                return Err(io::Error::other(format!(
                    "{error}. Could not remove the new folder {name}: {cleanup}"
                )));
            }
            return Err(error);
        }
        let mut ancestors = self.ancestors.clone();
        ancestors.push(self.directory.clone());
        Ok(PublicationFolder {
            directory: PublicationDirectory {
                directory: Arc::new(file),
                ancestors,
                share: self.share,
            },
        })
    }

    /// Create a vacant leaf with read, write and delete access. Other handles
    /// may read it until the owner releases or deletes it.
    pub fn create_file(&self, name: &str) -> io::Result<PublicationFile> {
        let file = nt_open(
            Some(&self.directory),
            leaf_units(name)?,
            GENERIC_READ | GENERIC_WRITE | DELETE,
            FILE_SHARE_READ,
            FILE_CREATE,
            FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT,
        )?;
        Ok(PublicationFile {
            file,
            directory: self.directory.clone(),
        })
    }
}

/// Holds an existing file and its original parent for a move and rollback.
pub struct MoveFile {
    file: File,
    read_file: File,
    origin: PublicationDirectory,
    name: String,
}

impl MoveFile {
    /// Read bytes and metadata from the same opened object used for the move.
    pub fn as_file(&self) -> &File {
        &self.read_file
    }

    /// Keep settings away from any ordinary source while its move is pending.
    /// A failed rollback leaves the original bytes under this recovery name.
    pub fn stage_for_move(&self, target: &PublicationDirectory, name: &str) -> io::Result<()> {
        if !name.starts_with('.') {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        rename_child(&self.file, target.as_file(), name)
    }

    /// Move into a held directory if the original name is vacant there.
    pub fn move_to(&self, target: &PublicationDirectory) -> io::Result<()> {
        rename_child(&self.file, target.as_file(), &self.name)
    }

    /// Restore the original name in its held parent if the name is vacant.
    pub fn restore(&self) -> io::Result<()> {
        rename_child(&self.file, self.origin.as_file(), &self.name)
    }
}

fn read_only_duplicate(file: &File) -> io::Result<File> {
    // The current-process pseudo handle is (HANDLE)-1 and is never closed.
    let process: HANDLE = without_provenance_mut(usize::MAX);
    let mut duplicate = INVALID_HANDLE_VALUE;
    // Both file handles refer to the same opened object. Restrict the
    // duplicate so callers cannot pass it to delete_open_file.
    let success = unsafe {
        DuplicateHandle(
            process,
            file.as_raw_handle(),
            process,
            &mut duplicate,
            FILE_GENERIC_READ,
            0,
            0,
        )
    };
    if success == 0 {
        return Err(io::Error::last_os_error());
    }
    // DuplicateHandle succeeded and this is the sole owner of the duplicate.
    Ok(unsafe { File::from_raw_handle(duplicate) })
}

/// A staged file that can only be published within its original directory.
pub struct PublicationFile {
    file: File,
    directory: Arc<File>,
}

impl PublicationFile {
    pub fn as_file(&self) -> &File {
        &self.file
    }

    /// Publish under a new, vacant name relative to the same held directory.
    pub fn rename_noclobber(&self, name: &str) -> io::Result<()> {
        rename_child(&self.file, &self.directory, name)
    }

    pub fn delete(&self) -> io::Result<()> {
        delete_open_file(&self.file)
    }
}

/// An exclusively created directory. Its parent and all ancestors stay
/// pinned, including after the directory is renamed within its parent.
pub struct PublicationFolder {
    directory: PublicationDirectory,
}

impl PublicationFolder {
    pub fn directory(&self) -> &PublicationDirectory {
        &self.directory
    }

    /// Change only the final name, and only if the new entry is vacant.
    pub fn rename_noclobber(&self, name: &str) -> io::Result<()> {
        let parent = self.directory.ancestors.last().expect("created child");
        rename_child(self.directory.as_file(), parent, name)
    }

    /// Remove this directory if it is empty. Never walks its contents.
    pub fn delete(&self) -> io::Result<()> {
        delete_open_file(self.directory.as_file())
    }
}

fn rename_child(file: &File, parent: &File, name: &str) -> io::Result<()> {
    let units = leaf_units(name)?;
    let mut buffer = RenameBuffer {
        replace: 0,
        directory: parent.as_raw_handle(),
        name_bytes: (units.len() * size_of::<u16>()) as u32,
        name: [0; LEAF_UNITS + 2],
    };
    buffer.name[..units.len()].copy_from_slice(&units);
    let length = size_of::<FILE_RENAME_INFORMATION>() as u32 + buffer.name_bytes;
    let mut status_block = IO_STATUS_BLOCK::default();
    // The file and target directory handles are borrowed, and the aligned
    // buffer supplies the complete UTF-16 leaf for this synchronous call.
    let status = unsafe {
        NtSetInformationFile(
            file.as_raw_handle(),
            &mut status_block,
            from_ref(&buffer).cast(),
            length,
            FileRenameInformation,
        )
    };
    nt_result(status)
}

fn held_path(file: &File) -> io::Result<PathBuf> {
    let mut name = vec![0u16; PATH_UNITS];
    // The file and the buffer remain live through this synchronous call.
    let written = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            name.as_mut_ptr(),
            name.len() as u32,
            0, // FILE_NAME_NORMALIZED | VOLUME_NAME_DOS
        )
    } as usize;
    if written == 0 {
        return Err(io::Error::last_os_error());
    }
    if written >= name.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Directory path is too long.",
        ));
    }
    Ok(PathBuf::from(OsString::from_wide(&name[..written])))
}

fn plain_directory(file: File) -> io::Result<File> {
    check_directory(&file)?;
    Ok(file)
}

fn check_directory(file: &File) -> io::Result<()> {
    let metadata = file.metadata()?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a direct directory.",
        ));
    }
    Ok(())
}

fn nt_open(
    directory: Option<&File>,
    mut units: Vec<u16>,
    access: u32,
    share: u32,
    disposition: u32,
    options: u32,
) -> io::Result<File> {
    let bytes = units.len() * size_of::<u16>();
    let maximum = u16::try_from(bytes + size_of::<u16>()).ok();
    let maximum = maximum.filter(|_| !units.contains(&0)).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "The name is too long or contains a NUL.",
        )
    })?;
    units.push(0);
    let name = UNICODE_STRING {
        Length: bytes as u16,
        MaximumLength: maximum,
        Buffer: units.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: directory.map_or(null_mut(), AsRawHandle::as_raw_handle),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    let mut handle = INVALID_HANDLE_VALUE;
    let mut status_block = IO_STATUS_BLOCK::default();
    // The name, attributes, outputs and optional parent handle remain live for
    // synchronous I/O. On success Windows transfers ownership of the new handle.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            access | SYNCHRONIZE,
            &attributes,
            &mut status_block,
            null(),
            FILE_ATTRIBUTE_NORMAL,
            share,
            disposition,
            options | FILE_SYNCHRONOUS_IO_NONALERT,
            null(),
            0,
        )
    };
    nt_result(status)?;
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::other("Windows returned no open file handle."));
    }
    // NtCreateFile succeeded and this is the sole owner of the handle.
    Ok(unsafe { File::from_raw_handle(handle) })
}

fn nt_result(status: NTSTATUS) -> io::Result<()> {
    if status == STATUS_SUCCESS {
        return Ok(());
    }
    // Conversion takes a status value and does not access caller memory.
    let error = unsafe { RtlNtStatusToDosError(status) };
    Err(io::Error::from_raw_os_error(error as i32))
}

/// Mark this opened file for deletion when its handles close.
/// The file must have been opened with DELETE access.
pub fn delete_open_file(file: &File) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // The borrowed file keeps its handle open, and the typed input remains
    // live for the synchronous call.
    let result = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            from_ref(&info).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(feature = "ipc")]
mod private_ipc {
    use super::*;
    use std::os::windows::io::FromRawHandle;
    use windows_permissions::{LocalBox, SecurityDescriptor};
    use windows_sys::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE},
        Security::SECURITY_ATTRIBUTES,
        Storage::FileSystem::{
            CreateDirectoryW, CreateFileW, GetFinalPathNameByHandleW, CREATE_NEW,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE, VOLUME_NAME_GUID,
        },
    };

    /// Return a physical volume root for a held drive root. A drive mapped to
    /// a subdirectory cannot safely be used to walk an entire ancestry.
    pub(in crate::platform) fn volume_root(file: &File) -> io::Result<std::path::PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        use std::path::{Component, PathBuf, Prefix};

        // A volume GUID root fits in 50 UTF-16 code units including the NUL.
        let mut units = [0u16; 50];
        // The handle is borrowed and the writable buffer holds its stated
        // capacity for the duration of this synchronous call.
        let length = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                units.as_mut_ptr(),
                units.len() as u32,
                VOLUME_NAME_GUID,
            )
        } as usize;
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        if length < units.len() {
            let mut name = std::ffi::OsString::from_wide(&units[..length]);
            if units[length - 1] != u16::from(b'\\') {
                name.push("\\");
            }
            let root = PathBuf::from(name);
            let mut components = root.components();
            if matches!(components.next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Verbatim(_)))
                && components.next() == Some(Component::RootDir)
                && components.next().is_none()
            {
                return Ok(root);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Private storage requires a direct local volume root",
        ))
    }

    pub(in crate::platform) fn create_directory(
        path: &Path,
        descriptor: &LocalBox<SecurityDescriptor>,
    ) -> io::Result<()> {
        let path = creation_path(path)?;
        let attributes = security_attributes(descriptor);
        // Both pointers remain live for this synchronous call. The supplied
        // descriptor is read by Windows without taking ownership.
        if unsafe { CreateDirectoryW(path.as_ptr(), &attributes) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(in crate::platform) fn create_lock_file(
        path: &Path,
        descriptor: &LocalBox<SecurityDescriptor>,
    ) -> io::Result<File> {
        let path = creation_path(path)?;
        let attributes = security_attributes(descriptor);
        // Both pointers remain live. CREATE_NEW refuses every existing leaf,
        // and the returned handle uses the same sharing mode as lock readers.
        let file = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                &attributes,
                CREATE_NEW,
                FILE_FLAG_OPEN_REPARSE_POINT,
                null_mut(),
            )
        };
        if file == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // CreateFileW returned a new, exclusively owned handle.
        Ok(unsafe { File::from_raw_handle(file) })
    }

    fn creation_path(path: &Path) -> io::Result<Vec<u16>> {
        let mut units: Vec<u16> = path.as_os_str().encode_wide().collect();
        if !path.is_absolute() || units.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected an absolute Windows path without NUL.",
            ));
        }
        units.push(0);
        Ok(units)
    }

    fn security_attributes(descriptor: &LocalBox<SecurityDescriptor>) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.as_ptr().cast(),
            bInheritHandle: 0,
        }
    }
}

#[cfg(feature = "ipc")]
pub(super) use private_ipc::{create_directory, create_lock_file, volume_root};

/// Query the filesystem's change stamp on the opened object. Last-write
/// time alone can be preserved by a save or restore.
pub fn file_change_time(file: &File) -> io::Result<i64> {
    let mut basic = FILE_BASIC_INFO::default();
    // The handle and fixed-size output are valid for this synchronous call.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            std::ptr::from_mut(&mut basic).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(basic.ChangeTime)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::{Read, Write};
    use std::os::windows::fs::OpenOptionsExt;

    const MOVE_NAME: &str = "Lantern.lua";

    fn move_directories() -> (
        tempfile::TempDir,
        PublicationDirectory,
        PublicationDirectory,
    ) {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        fs::create_dir(root.join("Source")).unwrap();
        fs::create_dir(root.join("Lights")).unwrap();
        fs::write(root.join("Source").join(MOVE_NAME), b"lantern").unwrap();
        let source = PublicationDirectory::open(&root.join("Source")).unwrap();
        let target = PublicationDirectory::open(&root.join("Lights")).unwrap();
        (project, source, target)
    }

    #[test]
    fn held_file_move_restores_the_same_file_to_its_origin() {
        let (project, source, target) = move_directories();
        let original = project.path().join("Source").join(MOVE_NAME);
        let moved = project.path().join("Lights").join(MOVE_NAME);
        let (read, change_time) = source.open_read(MOVE_NAME).unwrap();
        drop(read);
        let file = source.open_move(MOVE_NAME).unwrap();
        assert_eq!(file_change_time(file.as_file()).unwrap(), change_time);
        assert!(delete_open_file(file.as_file()).is_err());

        file.move_to(&target).unwrap();
        assert!(!source.occupied(MOVE_NAME).unwrap());
        assert!(target.occupied(MOVE_NAME).unwrap());
        assert_eq!(
            held_path(file.as_file()).unwrap(),
            moved.canonicalize().unwrap()
        );
        let mut bytes = Vec::new();
        file.as_file().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"lantern");

        file.restore().unwrap();
        drop(file);
        assert!(!moved.exists());
        assert_eq!(fs::read(original).unwrap(), b"lantern");
    }

    #[test]
    fn held_file_move_preserves_a_late_target_and_an_occupied_origin() {
        let (project, source, target) = move_directories();
        let original = project.path().join("Source").join(MOVE_NAME);
        let moved = project.path().join("Lights").join(MOVE_NAME);
        let file = source.open_move(MOVE_NAME).unwrap();
        assert!(!target.occupied(MOVE_NAME).unwrap());
        fs::write(&moved, b"late target").unwrap();
        assert!(file.move_to(&target).is_err());
        assert!(source.occupied(MOVE_NAME).unwrap());
        assert_eq!(fs::read(&moved).unwrap(), b"late target");

        fs::remove_file(&moved).unwrap();
        file.move_to(&target).unwrap();
        fs::write(&original, b"competitor").unwrap();
        assert!(file.restore().is_err());
        assert_eq!(fs::read(original).unwrap(), b"competitor");
        drop(file);
        assert_eq!(fs::read(moved).unwrap(), b"lantern");
    }

    #[test]
    fn held_file_move_refuses_case_aliases_and_hard_links() {
        let (project, source, _) = move_directories();
        let original = project.path().join("Source").join(MOVE_NAME);
        assert!(source.open_move("lantern.lua").is_err());
        let linked = project.path().join("Source/Linked.lua");
        fs::hard_link(&original, &linked).unwrap();
        assert!(source.open_move(MOVE_NAME).is_err());
        assert!(source.open_move("Linked.lua").is_err());
        assert_eq!(fs::read(&original).unwrap(), b"lantern");
        assert_eq!(fs::read(&linked).unwrap(), b"lantern");
        fs::remove_file(linked).unwrap();
        assert!(source.open_move(MOVE_NAME).is_ok());
    }

    #[test]
    fn held_file_move_requires_readers_to_share_delete_and_excludes_writers() {
        let (project, source, target) = move_directories();
        let original = project.path().join("Source").join(MOVE_NAME);
        let (incompatible, _) = source.open_read(MOVE_NAME).unwrap();
        assert!(source.open_move(MOVE_NAME).is_err());
        drop(incompatible);

        let mut compatible = OpenOptions::new()
            .read(true)
            .share_mode(DIRECTORY_SHARE | FILE_SHARE_DELETE)
            .open(&original)
            .unwrap();
        let file = source.open_move(MOVE_NAME).unwrap();
        assert!(source.open_read(MOVE_NAME).is_err());
        assert!(OpenOptions::new()
            .write(true)
            .share_mode(DIRECTORY_SHARE | FILE_SHARE_DELETE)
            .open(&original)
            .is_err());
        assert!(fs::remove_file(&original).is_err());
        file.move_to(&target).unwrap();
        assert!(!source.occupied(MOVE_NAME).unwrap());
        let mut bytes = Vec::new();
        compatible.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"lantern");
    }

    #[test]
    fn held_folder_publication_moves_a_nonempty_tree_and_refuses_competitors() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let parent = PublicationDirectory::open(&root).unwrap();
        let stage = parent.create_folder(".rot-build-test").unwrap();
        assert!(parent.create_folder(".rot-build-test").is_err());
        assert!(parent.create_folder("..").is_err());
        assert!(stage.rename_noclobber(r"other\game").is_err());
        #[cfg(feature = "ipc")]
        let expected = fs_id::FileID::new(stage.directory().as_file()).unwrap();
        let path = root.join(".rot-build-test");
        assert!(fs::rename(&path, root.join("elsewhere")).is_err());

        let nested = stage.directory().create_folder("Scenes").unwrap();
        let file = nested.directory().create_file("start.scene").unwrap();
        file.as_file().write_all(b"scene").unwrap();
        assert!(fs::write(path.join("Scenes/start.scene"), b"other").is_err());
        assert!(fs::rename(path.join("Scenes"), root.join("moved")).is_err());

        let occupied = root.join("occupied");
        fs::write(&occupied, b"keep").unwrap();
        fs::create_dir(root.join("other")).unwrap();
        assert!(stage.rename_noclobber("occupied").is_err());
        assert!(stage.rename_noclobber("other").is_err());
        assert_eq!(fs::read(&occupied).unwrap(), b"keep");
        assert!(root.join("other").is_dir());

        // Windows filesystems can refuse to rename nonempty directories
        // with open children. A refusal must keep every entry in place.
        let attempt = stage.rename_noclobber("Game");
        drop((file, nested));
        if let Err(error) = attempt {
            eprintln!("Folder rename needed closed descendants: {error}");
            assert_eq!(fs::read(path.join("Scenes/start.scene")).unwrap(), b"scene");
            assert!(!root.join("Game").exists());
            stage.rename_noclobber("Game").unwrap();
        } else {
            eprintln!("Folder rename accepted held descendants");
        }
        assert!(!path.exists());
        let game = root.join("Game");
        let fresh = nt_open(
            Some(parent.as_file()),
            leaf_units("Game").unwrap(),
            DIRECTORY_ACCESS,
            DIRECTORY_SHARE | FILE_SHARE_DELETE,
            FILE_OPEN,
            FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT,
        )
        .unwrap();
        #[cfg(feature = "ipc")]
        assert_eq!(fs_id::FileID::new(&fresh).unwrap(), expected);
        assert_eq!(fs::read(game.join("Scenes/start.scene")).unwrap(), b"scene");
        assert!(fs::rename(&game, root.join("Elsewhere")).is_err());
        assert!(stage.delete().is_err());
        drop(stage);
        fs::rename(game, root.join("Moved")).unwrap();
        assert_eq!(
            fs::read(root.join("Moved/Scenes/start.scene")).unwrap(),
            b"scene"
        );
        drop(fresh);
        let empty = parent.create_folder("cancelled").unwrap();
        // Exercise the collision check even on filesystems which refuse
        // every rename with open descendants.
        assert!(empty.rename_noclobber("other").is_err());
        assert!(empty.rename_noclobber("occupied").is_err());
        assert!(root.join("other").is_dir());
        assert_eq!(fs::read(&occupied).unwrap(), b"keep");
        empty.delete().unwrap();
        drop(empty);
        assert!(!root.join("cancelled").exists());
    }

    #[test]
    fn held_file_publication_refuses_existing_targets_and_deletes_the_same_file() {
        let project = tempfile::tempdir().unwrap();
        let project_path = project.path().canonicalize().unwrap();
        let mut directory = PublicationDirectory::open(&project_path).unwrap();
        directory.enter("Assets", true).unwrap();
        directory.enter("Étage", true).unwrap();
        let assets = project.path().join("Assets/Étage");
        let held_path = directory.path().unwrap();
        assert_eq!(held_path, assets.canonicalize().unwrap());
        assert_ne!(
            std::env::current_dir().unwrap().canonicalize().unwrap(),
            held_path
        );

        let occupied = assets.join("occupied.lua");
        fs::write(&occupied, b"existing").unwrap();
        assert!(directory.occupied("occupied.lua").unwrap());
        assert!(!directory.occupied("staged.lua").unwrap());
        let file = directory.create_file("staged.lua").unwrap();
        file.as_file().write_all(b"new Lua").unwrap();
        file.as_file().sync_all().unwrap();
        let sidecar = directory.create_file("staged.rotmeta").unwrap();
        sidecar.as_file().write_all(b"{\"id\":\"new\"}").unwrap();
        sidecar.as_file().sync_all().unwrap();
        assert!(directory.create_file("staged.lua").is_err());
        assert!(directory.create_file("occupied.lua").is_err());
        assert!(file.rename_noclobber("occupied.lua").is_err());
        assert_eq!(fs::read(&occupied).unwrap(), b"existing");

        sidecar.rename_noclobber("published.lua.rotmeta").unwrap();
        file.rename_noclobber("published.lua").unwrap();
        assert!(!assets.join("staged.lua").exists());
        assert!(!assets.join("staged.rotmeta").exists());
        assert_eq!(fs::read(assets.join("published.lua")).unwrap(), b"new Lua");
        assert_eq!(
            fs::read(assets.join("published.lua.rotmeta")).unwrap(),
            b"{\"id\":\"new\"}"
        );
        file.delete().unwrap();
        sidecar.delete().unwrap();
        drop((file, sidecar));
        assert!(!assets.join("published.lua").exists());
        assert!(!assets.join("published.lua.rotmeta").exists());
        assert_eq!(fs::read(occupied).unwrap(), b"existing");
    }

    #[test]
    fn publication_rejects_non_leaf_names_and_a_non_directory_child() {
        let project = tempfile::tempdir().unwrap();
        let mut directory =
            PublicationDirectory::open(&project.path().canonicalize().unwrap()).unwrap();
        let stage = directory.create_file("stage").unwrap();
        for name in [
            "",
            ".",
            "..",
            "../outside",
            r"Assets\file",
            r"C:\root",
            "test.lua:stream",
            "NUL.lua",
            "trail.",
            "trail ",
            "a\0b",
        ] {
            assert_eq!(
                directory.create_file(name).err().unwrap().kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                directory.enter(name, true).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                stage.rename_noclobber(name).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
        let regular = project.path().join("regular");
        fs::write(&regular, b"original").unwrap();
        assert_eq!(
            directory.enter("regular", true).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(fs::read(regular).unwrap(), b"original");
        assert_eq!(fs::read_dir(project.path()).unwrap().count(), 2);
    }

    #[test]
    fn publication_can_open_a_volume_root_without_descendants() {
        let temp = tempfile::tempdir().unwrap();
        let canonical = temp.path().canonicalize().unwrap();
        let volume: PathBuf = canonical.components().take(2).collect();
        let root = PublicationDirectory::open(&volume).unwrap();
        assert!(root.as_file().metadata().unwrap().is_dir());
        assert!(root.ancestors.is_empty());
    }
}
