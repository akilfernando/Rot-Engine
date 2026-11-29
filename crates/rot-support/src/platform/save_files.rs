//! Directory-relative save file operations and atomic publication.
use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(unix)]
pub use unix::SaveDirectory;
#[cfg(windows)]
pub use windows::SaveDirectory;

fn unique_name(prefix: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
    format!(".rot-save-{prefix}-{}-{nonce}", std::process::id())
}

fn unsafe_entry() -> io::Error {
    io::Error::new(
        ErrorKind::InvalidInput,
        "save path must be an ordinary file or directory without links",
    )
}

fn read_bounded(file: File, limit: usize) -> io::Result<Vec<u8>> {
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(unsafe_entry());
    }
    let mut bytes = Vec::with_capacity(metadata.len().min(limit as u64 + 1) as usize);
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}
