//! Windows file operations that need creation-time ACLs or a held handle.

use std::fs::File;
use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
use std::path::Path;
use std::ptr::{from_ref, null_mut};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::{
    FileDispositionInfo, FileRenameInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO,
    FILE_RENAME_INFO,
};

const PATH_UNITS: usize = 32_768;

#[repr(C)]
struct RenameBuffer {
    replace: u32,
    directory: HANDLE,
    name_bytes: u32,
    name: [u16; PATH_UNITS],
}

const _: () = {
    assert!(offset_of!(RenameBuffer, replace) == offset_of!(FILE_RENAME_INFO, Anonymous));
    assert!(offset_of!(RenameBuffer, directory) == offset_of!(FILE_RENAME_INFO, RootDirectory));
    assert!(offset_of!(RenameBuffer, name_bytes) == offset_of!(FILE_RENAME_INFO, FileNameLength));
    assert!(offset_of!(RenameBuffer, name) == offset_of!(FILE_RENAME_INFO, FileName));
};

/// Rename this opened file to an absolute path. An existing target is refused.
/// Open the file with DELETE access and hold the destination directory stable.
pub fn rename_open_file_noclobber(file: &File, destination: &Path) -> io::Result<()> {
    if !destination.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected an absolute destination path.",
        ));
    }
    let mut buffer = Box::new(RenameBuffer {
        replace: 0,
        directory: null_mut(),
        name_bytes: 0,
        name: [0; PATH_UNITS],
    });
    let mut count = 0;
    for (index, unit) in destination.as_os_str().encode_wide().enumerate() {
        if unit == 0 || index == PATH_UNITS - 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "The destination path is too long or contains a NUL.",
            ));
        }
        buffer.name[index] = unit;
        count = index + 1;
    }
    buffer.name_bytes = (count * size_of::<u16>()) as u32;
    let length = (offset_of!(RenameBuffer, name) + (count + 1) * size_of::<u16>())
        .max(size_of::<FILE_RENAME_INFO>()) as u32;
    // The C-layout leading fields match FILE_RENAME_INFO. The aligned buffer
    // includes the complete UTF-16 path and a terminator for this synchronous call.
    let result = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileRenameInfo,
            from_ref(buffer.as_ref()).cast(),
            length,
        )
    };
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
    use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_SHARE_READ};

    #[test]
    fn held_file_publication_refuses_existing_targets_and_deletes_the_same_file() {
        let directory = tempfile::tempdir().unwrap();
        let stage = directory.path().join("staged.lua");
        let occupied = directory.path().join("occupied.lua");
        let published = directory.path().join("published.lua");
        fs::write(&occupied, b"existing").unwrap();
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
            .share_mode(FILE_SHARE_READ)
            .open(&stage)
            .unwrap();
        file.write_all(b"new Lua").unwrap();
        file.sync_all().unwrap();
        assert!(rename_open_file_noclobber(&file, &occupied).is_err());
        assert_eq!(fs::read(&occupied).unwrap(), b"existing");
        rename_open_file_noclobber(&file, &published).unwrap();
        assert!(!stage.exists());
        assert_eq!(fs::read(&published).unwrap(), b"new Lua");
        delete_open_file(&file).unwrap();
        drop(file);
        assert!(!published.exists());
        assert_eq!(fs::read(occupied).unwrap(), b"existing");
    }
}
