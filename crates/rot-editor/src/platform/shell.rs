//! Launch the host desktop's file manager on a validated folder path.
use std::io;
use std::path::Path;

/// Open `path` in the OS file manager without waiting on the external viewer.
pub fn open_in_file_manager(path: &Path) -> io::Result<()> {
    open_in_file_manager_program(path.as_os_str())
}

// Unit tests never reach the desktop's opener: they record the target instead,
// so no test can open a browser or a file manager on the creator's desktop.
#[cfg(test)]
thread_local! {
    static OPENED: std::cell::RefCell<Vec<std::ffi::OsString>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Every target this test thread handed to the opener, oldest first. Clears the record.
#[cfg(test)]
pub fn take_opened() -> Vec<String> {
    OPENED.with(|opened| {
        opened
            .take()
            .into_iter()
            .map(|target| target.to_string_lossy().into_owned())
            .collect()
    })
}

#[cfg(test)]
fn open_in_file_manager_program(target: &std::ffi::OsStr) -> io::Result<()> {
    OPENED.with(|opened| opened.borrow_mut().push(target.to_owned()));
    Ok(())
}

/// Hand `target` (a folder or an address) to the desktop's opener.
#[cfg(not(test))]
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
