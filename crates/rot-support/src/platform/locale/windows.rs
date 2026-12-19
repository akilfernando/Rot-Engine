//! The current user's display languages in Windows preference order.
use super::languages_from_windows;
use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

pub(super) fn read_system_languages() -> Vec<String> {
    // Windows needs space for the entire list, even though we keep at most 16.
    const MAX_UNITS: u32 = 4096;
    let mut count = 0;
    let mut units = 0;
    // SAFETY: A null buffer with zero capacity requests the size in UTF-16
    // units, including both terminating NULs. Both outputs are writable.
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            std::ptr::null_mut(),
            &mut units,
        )
    };
    if ok == 0 || !(2..=MAX_UNITS).contains(&units) {
        return Vec::new();
    }

    let mut buffer = vec![0u16; units as usize];
    // SAFETY: The vector owns exactly the supplied number of writable units
    // for the duration of the call. Discard failures, including a growing list.
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            buffer.as_mut_ptr(),
            &mut units,
        )
    };
    if ok == 0 || count == 0 || units as usize > buffer.len() {
        return Vec::new();
    }
    languages_from_windows(&buffer[..units as usize])
}
