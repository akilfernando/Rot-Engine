//! Stream names and IDs from an already-held Windows directory.

use super::nt_result;
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::mem::offset_of;
use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use windows_sys::Wdk::Storage::FileSystem::{
    FileIdBothDirectoryInformation, FileIdExtdDirectoryInformation, NtQueryDirectoryFile,
    FILE_ID_BOTH_DIR_INFORMATION, FILE_ID_EXTD_DIR_INFORMATION, FILE_INFORMATION_CLASS,
};
use windows_sys::Win32::Foundation::{
    STATUS_INVALID_DEVICE_REQUEST, STATUS_INVALID_INFO_CLASS, STATUS_INVALID_PARAMETER,
    STATUS_NOT_IMPLEMENTED, STATUS_NOT_SUPPORTED, STATUS_NO_MORE_FILES,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

pub struct Entry {
    pub name: OsString,
    pub file_id: u128,
    pub directory: bool,
    pub redirected: bool,
    pub created: u64,
    pub modified: u64,
    pub bytes: u64,
}

const BUFFER_SIZE: usize = 16 * 1024;

#[repr(align(8))]
struct QueryBuffer([u8; BUFFER_SIZE]);

pub(super) fn entries(directory: Arc<File>) -> impl Iterator<Item = io::Result<Entry>> {
    Entries {
        directory,
        buffer: QueryBuffer([0; BUFFER_SIZE]),
        cursor: 0,
        end: 0,
        class: FileIdExtdDirectoryInformation,
        restart: true,
        done: false,
    }
}

struct Entries {
    directory: Arc<File>,
    buffer: QueryBuffer,
    cursor: usize,
    end: usize,
    class: FILE_INFORMATION_CLASS,
    restart: bool,
    done: bool,
}

impl Entries {
    fn fill(&mut self) -> io::Result<bool> {
        let mut status_block = IO_STATUS_BLOCK::default();
        loop {
            // The held directory is synchronous. Both output buffers
            // remain live for the query, and the data buffer is 8-byte aligned.
            let status = unsafe {
                NtQueryDirectoryFile(
                    self.directory.as_raw_handle(),
                    null_mut(),
                    None,
                    null(),
                    &mut status_block,
                    self.buffer.0.as_mut_ptr().cast(),
                    self.buffer.0.len() as u32,
                    self.class,
                    false,
                    null(),
                    self.restart,
                )
            };
            if status == STATUS_NO_MORE_FILES {
                return Ok(false);
            }
            if self.restart
                && self.class == FileIdExtdDirectoryInformation
                && matches!(
                    status,
                    STATUS_INVALID_DEVICE_REQUEST
                        | STATUS_INVALID_INFO_CLASS
                        | STATUS_INVALID_PARAMETER
                        | STATUS_NOT_IMPLEMENTED
                        | STATUS_NOT_SUPPORTED
                )
            {
                // Older filesystem drivers only expose 64-bit IDs when
                // enumerating. Compare them to the full handle ID later.
                self.class = FileIdBothDirectoryInformation;
                continue;
            }
            nt_result(status)?;
            self.restart = false;
            self.cursor = 0;
            self.end = status_block.Information;
            if self.end == 0 || self.end > self.buffer.0.len() {
                return Err(invalid_record());
            }
            return Ok(true);
        }
    }

    fn next_entry(&mut self) -> io::Result<Option<Entry>> {
        loop {
            if self.cursor == self.end && !self.fill()? {
                return Ok(None);
            }
            let (entry, next_offset) = decode(&self.buffer.0[self.cursor..self.end], self.class)
                .ok_or_else(invalid_record)?;
            self.cursor = if next_offset == 0 {
                self.end
            } else {
                self.cursor + next_offset
            };
            if entry.name != "." && entry.name != ".." {
                return Ok(Some(entry));
            }
        }
    }
}

impl Iterator for Entries {
    type Item = io::Result<Entry>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match self.next_entry() {
            Ok(Some(entry)) => Some(Ok(entry)),
            Ok(None) => {
                self.done = true;
                None
            }
            Err(error) => {
                self.done = true;
                Some(Err(error))
            }
        }
    }
}

fn decode(data: &[u8], class: FILE_INFORMATION_CLASS) -> Option<(Entry, usize)> {
    // The common prefix in both NT records provides the metadata and the
    // variable-sized filename follows the class-specific ID fields.
    let next = u32::from_ne_bytes(field(data, 0)?) as usize;
    let record = if next == 0 {
        data
    } else {
        // A nonfinal record must leave room for another record.
        if next >= data.len() {
            return None;
        }
        &data[..next]
    };
    let extended = class == FileIdExtdDirectoryInformation;
    let (file_id, name_start) = if extended {
        (
            u128::from_ne_bytes(field(
                record,
                offset_of!(FILE_ID_EXTD_DIR_INFORMATION, FileId),
            )?),
            offset_of!(FILE_ID_EXTD_DIR_INFORMATION, FileName),
        )
    } else {
        (
            u64::from_ne_bytes(field(
                record,
                offset_of!(FILE_ID_BOTH_DIR_INFORMATION, FileId),
            )?)
            .into(),
            offset_of!(FILE_ID_BOTH_DIR_INFORMATION, FileName),
        )
    };
    let name_bytes = u32::from_ne_bytes(field(
        record,
        offset_of!(FILE_ID_BOTH_DIR_INFORMATION, FileNameLength),
    )?) as usize;
    if name_bytes == 0 || !name_bytes.is_multiple_of(2) {
        return None;
    }
    let name = record
        .get(name_start..name_start.checked_add(name_bytes)?)?
        .chunks_exact(2)
        .map(|pair| u16::from_ne_bytes([pair[0], pair[1]]))
        .collect::<Vec<_>>();
    let attributes = u32::from_ne_bytes(field(
        record,
        offset_of!(FILE_ID_BOTH_DIR_INFORMATION, FileAttributes),
    )?);
    Some((
        Entry {
            name: OsString::from_wide(&name),
            file_id,
            directory: attributes & FILE_ATTRIBUTE_DIRECTORY != 0,
            redirected: attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0,
            created: u64::from_ne_bytes(field(
                record,
                offset_of!(FILE_ID_BOTH_DIR_INFORMATION, CreationTime),
            )?),
            modified: u64::from_ne_bytes(field(
                record,
                offset_of!(FILE_ID_BOTH_DIR_INFORMATION, LastWriteTime),
            )?),
            bytes: u64::from_ne_bytes(field(
                record,
                offset_of!(FILE_ID_BOTH_DIR_INFORMATION, EndOfFile),
            )?),
        },
        next,
    ))
}

fn field<const N: usize>(data: &[u8], offset: usize) -> Option<[u8; N]> {
    data.get(offset..offset + N)?.try_into().ok()
}

fn invalid_record() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid Windows directory entry.",
    )
}
