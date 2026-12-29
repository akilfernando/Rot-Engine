//! The computer's offset from UTC now, from Windows.
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::{Foundation::FILETIME, Storage::FileSystem::FileTimeToLocalFileTime};

/// Seconds from 1601, where Windows counts from, to 1970.
const EPOCH: u64 = 11_644_473_600;
const TICKS: u64 = 10_000_000;

/// Seconds to add to UTC for the local clock, with today's summer time.
pub(super) fn offset_now() -> Option<i32> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let utc = (now.as_secs() + EPOCH) * TICKS;
    let time = FILETIME {
        dwLowDateTime: utc as u32,
        dwHighDateTime: (utc >> 32) as u32,
    };
    let mut local = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: both pointers are to FILETIMEs that live through the call.
    if unsafe { FileTimeToLocalFileTime(&time, &mut local) } == 0 {
        return None;
    }
    let local = u64::from(local.dwHighDateTime) << 32 | u64::from(local.dwLowDateTime);
    let offset = (local as i64 - utc as i64) / TICKS as i64;
    i32::try_from(offset).ok()
}
