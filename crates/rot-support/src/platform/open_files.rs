//! Windows mutations of a file identified by an already open handle.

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
