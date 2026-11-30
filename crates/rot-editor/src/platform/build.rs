//! Platform-specific parts of publishing and launching a portable build.
use super::file_identity::{self, Identity};
use std::fs::File;
use std::io;
use std::path::Path;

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
        file_identity::open_regular(path)
    }
}

pub(crate) fn copy_player(path: &Path, player: &mut File, stage: &Path) -> io::Result<()> {
    let target = stage.join(APPLICATION);
    #[cfg(target_os = "linux")]
    {
        let _ = player;
        // Preserve the executable's Unix mode and existing filesystem copy path.
        std::fs::copy(path, target)?;
    }
    #[cfg(windows)]
    {
        let _ = path;
        io::copy(player, &mut File::create_new(target)?)?;
    }
    Ok(())
}

pub(crate) fn publish_folder(
    parent_dir: &File,
    stage: &Path,
    destination: &Path,
) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{renameat_with, RenameFlags};
        renameat_with(
            parent_dir,
            stage.file_name().expect("staging directory name"),
            parent_dir,
            destination.file_name().expect("build directory name"),
            RenameFlags::NOREPLACE,
        )?;
        Ok(())
    }
    #[cfg(windows)]
    {
        // Both paths are absolute siblings. The pins allow the staged directory
        // to move, and the caller verifies both identities after the move.
        let _ = parent_dir;
        renamore::rename_exclusive(stage, destination)
    }
}

pub(crate) fn launch(application: &Path) -> io::Result<()> {
    let folder = application
        .parent()
        .filter(|_| application.is_absolute())
        .ok_or(io::ErrorKind::InvalidInput)?;
    #[cfg(windows)]
    let _player = open_player(application)?;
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
        let parent_dir = open_directory(&parent).unwrap();
        let stage = parent.join(".rot-build-fixture");
        let target = parent.join("Game Folder");
        fs::create_dir(&stage).unwrap();
        let directory = open_directory(&stage).unwrap();
        fs::write(stage.join("ready"), b"build").unwrap();

        // These appear after the exporter's destination preflight.
        fs::create_dir(&target).unwrap();
        assert!(publish_folder(&parent_dir, &stage, &target).is_err());
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        fs::write(target.join("sentinel"), b"previous").unwrap();
        assert!(publish_folder(&parent_dir, &stage, &target).is_err());
        assert_eq!(fs::read(target.join("sentinel")).unwrap(), b"previous");
        fs::remove_dir_all(&target).unwrap();
        fs::write(&target, b"existing file").unwrap();
        assert!(publish_folder(&parent_dir, &stage, &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"existing file");
        assert!(directory_matches(&stage, &directory));

        fs::remove_file(&target).unwrap();
        publish_folder(&parent_dir, &stage, &target).unwrap();
        assert!(directory_matches(&target, &directory));
        #[cfg(windows)]
        assert_eq!(
            shell_folder(&target).unwrap().canonicalize().unwrap(),
            target
        );
        assert_eq!(fs::read(target.join("ready")).unwrap(), b"build");
    }
}
