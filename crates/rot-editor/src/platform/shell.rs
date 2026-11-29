//! Launch the host desktop's file manager on a validated folder path.
use std::io;
use std::path::Path;

/// Open `path` in the OS file manager without waiting on the external viewer.
pub fn open_in_file_manager(path: &Path) -> io::Result<()> {
    open_in_file_manager_program(path.as_os_str())
}

/// Hand `target` (a folder or an address) to the desktop's opener.
fn open_in_file_manager_program(target: &std::ffi::OsStr) -> io::Result<()> {
    let program = {
        #[cfg(target_os = "linux")]
        {
            "xdg-open"
        }
        #[cfg(target_os = "macos")]
        {
            "open"
        }
        #[cfg(windows)]
        {
            "explorer"
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            let _ = target;
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Opening the file manager is not yet supported on this platform.",
            ));
        }
    };
    let mut child = std::process::Command::new(program).arg(target).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Open an `https` address in the desktop's default browser without waiting.
pub fn open_url(url: &str) -> io::Result<()> {
    if !url.starts_with("https://") || url.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Only https addresses open in the browser.",
        ));
    }
    open_in_file_manager_program(std::ffi::OsStr::new(url))
}
