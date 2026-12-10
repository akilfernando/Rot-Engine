//! Discovery for a Linux Project Hub's single creator-confirmed request.
use crate::{connection, discovery, platform};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::{
    ffi::OsStrExt,
    fs::{FileTypeExt, MetadataExt},
    net::UnixStream,
};
use std::path::{Path, PathBuf};

/// The only accepted request on the Hub socket.
pub const OPEN_REQUEST: u8 = 1;

/// Address of this process's Hub on its display and preferences profile.
pub fn socket_path(directory: &Path) -> io::Result<Option<PathBuf>> {
    let Some(prefix) = session_prefix()? else {
        return Ok(None);
    };
    let pid = std::process::id();
    let start = discovery::process_start(pid)
        .ok_or_else(|| io::Error::other("Could not identify the Hub process start time."))?;
    Ok(Some(directory.join(format!("{prefix}{pid}-{start}.sock"))))
}

/// Connect without delivering a request. Only the installed editor may
/// receive the request marker, and the response belongs to this verified PID.
pub fn connect(directory: &Path, editor: &Path) -> Option<(u32, UnixStream)> {
    let prefix = session_prefix().ok().flatten()?;
    connect_in(directory, editor, &prefix)
}

fn session_prefix() -> io::Result<Option<String>> {
    // An inherited compositor descriptor has no stable display name to match.
    if std::env::var_os("WAYLAND_SOCKET").is_some_and(|socket| !socket.is_empty()) {
        return Ok(None);
    }
    let profile = std::env::var_os("ROT_EDITOR_STATE")
        .map(PathBuf::from)
        .or_else(|| platform::dirs::config_dir().map(|dir| dir.join("rot/editor.json")));
    let Some(profile) = profile else {
        return Ok(None);
    };
    Ok(display_prefix(
        std::env::var_os("WAYLAND_DISPLAY"),
        std::env::var_os("DISPLAY"),
        &std::path::absolute(profile)?,
    ))
}

fn display_prefix(
    wayland: Option<OsString>,
    x11: Option<OsString>,
    profile: &Path,
) -> Option<String> {
    let (family, display) = wayland
        .filter(|name| !name.is_empty())
        .map(|name| (b'w', name))
        .or_else(|| x11.filter(|name| !name.is_empty()).map(|name| (b'x', name)))?;
    let mut digest = Sha256::new();
    digest.update([family]);
    for input in [display.as_bytes(), profile.as_os_str().as_bytes()] {
        digest.update((input.len() as u64).to_be_bytes());
        digest.update(input);
    }
    let key = format!("{:x}", digest.finalize());
    Some(format!("hub-{}-", &key[..32]))
}

fn endpoint(name: &str, prefix: &str) -> Option<(u32, String)> {
    let (pid, start) = name
        .strip_prefix(prefix)?
        .strip_suffix(".sock")?
        .split_once('-')?;
    let parsed = pid.parse::<u32>().ok()?;
    if parsed == 0
        || parsed.to_string() != pid
        || start.is_empty()
        || !start.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some((parsed, start.to_owned()))
}

fn connect_in(directory: &Path, editor: &Path, prefix: &str) -> Option<(u32, UnixStream)> {
    let uid = platform::ipc::current_uid();
    let metadata = fs::symlink_metadata(directory).ok()?;
    if !metadata.is_dir() || metadata.uid() != uid || metadata.mode() & 0o777 != 0o700 {
        return None;
    }
    let editor = fs::metadata(editor).ok()?;
    let mut candidates: Vec<_> = fs::read_dir(directory)
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let (pid, start) = endpoint(entry.file_name().to_str()?, prefix)?;
            entry
                .file_type()
                .ok()?
                .is_socket()
                .then(|| (pid, start, entry.path()))
        })
        .collect();
    candidates.sort_unstable();
    candidates.into_iter().find_map(|(pid, start, path)| {
        if discovery::process_start(pid).as_deref() != Some(start.as_str()) {
            return None;
        }
        let stream = platform::ipc::connect_socket_now(&path).ok()?;
        let (peer_uid, peer_pid) = connection::peer(&stream).ok()?;
        if (peer_uid, peer_pid) != (uid, pid)
            || discovery::process_start(peer_pid).as_deref() != Some(start.as_str())
        {
            return None;
        }
        let executable = fs::metadata(format!("/proc/{peer_pid}/exe")).ok()?;
        (executable.dev() == editor.dev() && executable.ino() == editor.ino())
            .then_some((peer_pid, stream))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn display_family_and_profile_are_part_of_the_namespace() {
        let profile = Path::new("/home/creator/.config/rot/editor.json");
        let wayland =
            |profile: &Path| display_prefix(Some("desktop".into()), Some(":0".into()), profile);
        assert_eq!(
            wayland(profile),
            display_prefix(Some("desktop".into()), None, profile)
        );
        assert_ne!(
            wayland(profile),
            display_prefix(Some("other".into()), Some(":0".into()), profile)
        );
        assert_ne!(
            wayland(profile),
            wayland(Path::new("/home/creator/.config/rot/alternative.json"))
        );
        assert_eq!(
            display_prefix(Some("".into()), Some(":0".into()), profile),
            display_prefix(None, Some(":0".into()), profile)
        );
        assert_ne!(
            display_prefix(Some(":0".into()), None, profile),
            display_prefix(None, Some(":0".into()), profile)
        );
        assert!(display_prefix(None, None, profile).is_none());
    }

    #[test]
    fn route_checks_scope_start_time_socket_type_and_kernel_peer_identity() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("rot");
        discovery::prepare(&directory).unwrap();
        let pid = std::process::id();
        let start = discovery::process_start(pid).unwrap();
        let prefix = "test-";
        let socket = |start: &str, pid| directory.join(format!("{prefix}{pid}-{start}.sock"));

        let stale = connection::bind_socket(&socket("0", pid)).unwrap();
        stale.set_nonblocking(true).unwrap();
        let different_session =
            connection::bind_socket(&directory.join(format!("other-{pid}-{start}.sock"))).unwrap();
        different_session.set_nonblocking(true).unwrap();
        let exe = std::env::current_exe().unwrap();
        let path = socket(&start, pid);
        fs::write(&path, []).unwrap();
        assert!(connect_in(&directory, &exe, prefix).is_none());
        assert_eq!(
            stale.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            different_session.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        fs::remove_file(&path).unwrap();

        let parent = rustix::process::getppid().unwrap().as_raw_nonzero().get() as u32;
        let parent_start = discovery::process_start(parent).unwrap();
        let wrong_pid = connection::bind_socket(&socket(&parent_start, parent)).unwrap();
        wrong_pid.set_nonblocking(true).unwrap();
        assert!(connect_in(&directory, &exe, prefix).is_none());
        assert_eq!(wrong_pid.accept().unwrap().0.read(&mut [0]).unwrap(), 0);

        let hub = connection::bind_socket(&path).unwrap();
        hub.set_nonblocking(true).unwrap();
        let wrong_exe = temp.path().join("not-rot-editor");
        fs::write(&wrong_exe, []).unwrap();
        assert!(connect_in(&directory, &wrong_exe, prefix).is_none());
        assert_eq!(hub.accept().unwrap().0.read(&mut [0]).unwrap(), 0);

        let (observed, stream) = connect_in(&directory, &exe, prefix).unwrap();
        assert_eq!(observed, pid);
        drop(stream);
        assert_eq!(hub.accept().unwrap().0.read(&mut [0]).unwrap(), 0);
    }
}
