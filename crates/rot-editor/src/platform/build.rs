//! Platform-specific parts of publishing and launching a portable build.
use super::file_identity::{self, Identity};
use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::{PublishedFolder, Staging};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{PublishedFolder, Staging};

#[cfg(target_os = "linux")]
pub(crate) const PLAYER: &str = "rot-player";
#[cfg(windows)]
pub(crate) const PLAYER: &str = "rot-player.exe";
#[cfg(target_os = "linux")]
pub(crate) const APPLICATION: &str = "application";
#[cfg(windows)]
pub(crate) const APPLICATION: &str = "application.exe";

#[cfg(target_os = "linux")]
pub(crate) fn open_directory(path: &Path) -> io::Result<File> {
    use rustix::fs::{open, Mode, OFlags};
    Ok(File::from(open(
        path,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?))
}

#[cfg(windows)]
pub(crate) use super::file_identity::open_directory;

pub(crate) fn directory_matches(path: &Path, directory: &File) -> bool {
    let matches = || {
        let current = open_directory(path)?;
        Ok::<_, io::Error>(
            Identity::from_file(&current)? == Identity::from_file(directory)?
                && path.canonicalize()? == path,
        )
    };
    matches().unwrap_or(false)
}

pub(crate) fn open_player(path: &Path) -> io::Result<File> {
    let metadata = path.symlink_metadata()?;
    if !file_identity::is_direct(&metadata) || !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a regular player executable.",
        ));
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Expected an executable player file.",
            ));
        }
        File::open(path)
    }
    #[cfg(windows)]
    {
        file_identity::open_directory(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        file_identity::pin_regular(path)
    }
}

fn spawn(application: &Path) -> io::Result<()> {
    let folder = application
        .parent()
        .filter(|_| application.is_absolute())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let mut child = std::process::Command::new(application)
        .current_dir(folder)
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(windows)]
fn shell_folder(path: &Path) -> io::Result<std::path::PathBuf> {
    // Explorer expects a shell path rather than the verbatim DOS/UNC path
    // used for canonical filesystem access. Keep native UTF-16 spelling.
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let units = path.as_os_str().encode_wide().collect::<Vec<_>>();
    let unc_prefix = r"\\?\UNC\".encode_utf16().collect::<Vec<_>>();
    let disk_prefix = r"\\?\".encode_utf16().collect::<Vec<_>>();
    let shell_path = if let Some(unc) = units.strip_prefix(unc_prefix.as_slice()) {
        let unc = [u16::from(b'\\'), u16::from(b'\\')]
            .into_iter()
            .chain(unc.iter().copied())
            .collect::<Vec<_>>();
        std::ffi::OsString::from_wide(&unc)
    } else if let Some(disk) = units
        .strip_prefix(disk_prefix.as_slice())
        .filter(|rest| rest.get(1) == Some(&u16::from(b':')))
    {
        std::ffi::OsString::from_wide(disk)
    } else {
        return Ok(path.to_path_buf());
    };
    let shell_path = std::path::PathBuf::from(shell_path);
    if shell_path.canonicalize()? != path {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The folder has no equivalent Explorer path.",
        ));
    }
    Ok(shell_path)
}

pub(crate) fn open_folder(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    let shell_path = shell_folder(path)?;
    #[cfg(windows)]
    let path = &shell_path;
    super::shell::open_in_file_manager(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn folder_publication_refuses_late_competitors() {
        let parent = tempfile::tempdir().unwrap();
        let parent = parent.path().canonicalize().unwrap();
        let mut stage = Staging::new(&parent, &parent).unwrap();
        let target = parent.join("Game Folder");
        stage
            .write(stage.path().join(APPLICATION), b"build")
            .unwrap();

        // These appear after the exporter's destination preflight.
        fs::create_dir(&target).unwrap();
        assert!(stage.publish(&target).is_err());
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        fs::write(target.join("sentinel"), b"previous").unwrap();
        assert!(stage.publish(&target).is_err());
        assert_eq!(fs::read(target.join("sentinel")).unwrap(), b"previous");
        fs::remove_dir_all(&target).unwrap();
        fs::write(&target, b"existing file").unwrap();
        assert!(stage.publish(&target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"existing file");
        assert!(stage.stage_matches());

        fs::remove_file(&target).unwrap();
        let published = stage.publish(&target).unwrap();
        assert!(published.matches(&target));
        #[cfg(windows)]
        assert_eq!(
            shell_folder(&target).unwrap().canonicalize().unwrap(),
            target
        );
        assert_eq!(fs::read(target.join(APPLICATION)).unwrap(), b"build");
    }
}
