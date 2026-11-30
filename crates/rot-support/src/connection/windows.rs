use super::{unpredictable, Locator, WIRE};
use crate::platform::ipc::{self, PrivateDir};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};

pub use ipc::{FileStamp as LocatorFile, Listener, Stream};

const MAX_LOCATOR_BYTES: usize = 16 * 1024;

pub fn peer_pid(stream: &Stream) -> io::Result<u32> {
    let peer = stream.peer();
    if !peer.alive() || peer.user_sid() != ipc::current_user_sid()? {
        return Err(invalid("wrong connected user"));
    }
    Ok(peer.pid())
}

pub(crate) fn read_locator(path: &Path) -> io::Result<(Locator, LocatorFile)> {
    let directory = crate::discovery::open_directory(
        path.parent()
            .ok_or_else(|| invalid("missing locator parent"))?,
        false,
    )?;
    read_in(&directory, filename(path)?)
}

pub(crate) fn read_in(directory: &PrivateDir, name: &str) -> io::Result<(Locator, LocatorFile)> {
    let (bytes, stamp) = directory.read_file(name, MAX_LOCATOR_BYTES)?;
    let locator: Locator = serde_json::from_slice(&bytes)?;
    locator.validate_record_name(name)?;
    Ok((locator, stamp))
}

fn filename(path: &Path) -> io::Result<&str> {
    path.file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| invalid("invalid locator name"))
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

fn nonce(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Locator {
    /// Gather the current process binding for one local named-pipe listener.
    pub fn capture(incarnation: String, generation: String) -> io::Result<Self> {
        let pid = std::process::id();
        let started =
            ipc::process_start(pid).ok_or_else(|| invalid("missing editor start time"))?;
        Ok(Self {
            wire: WIRE.into(),
            incarnation,
            generation,
            connection: unpredictable()?,
            pid,
            user_sid: ipc::current_user_sid()?,
            project: None,
            scene: None,
            started: Some(started),
        })
    }

    fn record_name(&self, discoverable: bool) -> String {
        let prefix = if discoverable { "" } else { "private-" };
        format!("{prefix}{}-{}.json", self.pid, self.connection)
    }

    fn validate_record_name(&self, name: &str) -> io::Result<()> {
        if self.wire != WIRE
            || self.user_sid != ipc::current_user_sid()?
            || self
                .started
                .as_ref()
                .and_then(|s| s.parse::<u64>().ok())
                .is_none()
            || !nonce(&self.connection)
            || name != self.record_name(!name.starts_with("private-"))
        {
            return Err(invalid("invalid private locator binding"));
        }
        Ok(())
    }

    pub(super) fn validate_process(&self) -> io::Result<()> {
        if ipc::process_start(self.pid) != self.started {
            return Err(invalid("editor process retired"));
        }
        Ok(())
    }

    /// Opaque pipe token derived locally from the document generation and the
    /// fresh listener nonce. Locator fields are never interpreted as a path.
    pub(super) fn generation_pipe(&self) -> String {
        format!(
            "{:x}",
            Sha256::new()
                .chain_update(&self.connection)
                .chain_update(&self.generation)
                .finalize()
        )
    }

    pub fn validate_file(&self, path: &Path, stamp: LocatorFile) -> io::Result<()> {
        let (current, identity) = read_locator(path)?;
        if identity != stamp || current != *self {
            return Err(invalid("locator replaced"));
        }
        current.validate_process()
    }

    pub(super) fn verify_peer(&self, stream: &Stream) -> io::Result<()> {
        let peer = stream.peer();
        if peer.pid() != self.pid
            || peer.user_sid() != self.user_sid
            || self.started.as_deref() != Some(&peer.creation().to_string())
            || !peer.alive()
        {
            return Err(invalid("wrong connected editor peer"));
        }
        Ok(())
    }
}

/// Holds the directory and the identity of the record owned by this listener.
pub struct Endpoint {
    directory: PrivateDir,
    locator: Locator,
    path: PathBuf,
    stamp: Option<LocatorFile>,
}

impl Endpoint {
    pub fn bind(
        directory: &Path,
        incarnation: String,
        generation: String,
        discoverable: bool,
    ) -> io::Result<(Self, Listener)> {
        let directory = crate::discovery::open_directory(directory, true)?;
        let locator = Locator::capture(incarnation, generation)?;
        let path = directory.path().join(locator.record_name(discoverable));
        let listener = Listener::bind(&locator.generation_pipe())?;
        Ok((
            Self {
                directory,
                locator,
                path,
                stamp: None,
            },
            listener,
        ))
    }

    pub fn publish(&mut self, project: Option<PathBuf>, scene: Option<PathBuf>) -> io::Result<()> {
        if self.stamp.is_some() {
            return Err(invalid("endpoint already published"));
        }
        self.locator.project = project;
        self.locator.scene = scene;
        let bytes = serde_json::to_vec(&self.locator)?;
        if bytes.len() > MAX_LOCATOR_BYTES {
            return Err(invalid("oversized locator"));
        }
        self.stamp = Some(
            self.directory
                .publish(filename(&self.path)?, &bytes, None)?,
        );
        Ok(())
    }

    pub fn locator(&self) -> &Locator {
        &self.locator
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn identity(&self) -> Option<LocatorFile> {
        self.stamp
    }

    pub fn validate(&self) -> io::Result<()> {
        let stamp = self
            .stamp
            .ok_or_else(|| invalid("endpoint not published"))?;
        let (locator, current) = read_in(&self.directory, filename(&self.path)?)?;
        if current != stamp || locator != self.locator {
            return Err(invalid("locator replaced"));
        }
        // The editor itself owns this endpoint and necessarily remains alive.
        Ok(())
    }

    pub fn retire(&self) {
        if let (Some(stamp), Ok(name)) = (self.stamp, filename(&self.path)) {
            let _ = self.directory.remove_if_same(name, stamp);
        }
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.retire();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{discovery, trust};
    use std::process::{self, Command};

    #[test]
    fn windows_locator_and_trust_round_trip_in_disposable_profile() {
        const CHILD: &str = "ROT_IPC_PROFILE_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let local = std::env::var_os("LOCALAPPDATA").unwrap();
            let profile = tempfile::Builder::new()
                .prefix("rot-profile-test-")
                .tempdir_in(local)
                .unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "connection::windows::tests::windows_locator_and_trust_round_trip_in_disposable_profile",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("LOCALAPPDATA", profile.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(profile.path().join("Rot-Discovery").exists());
            assert!(profile.path().join("Rot-Trust").exists());
            return;
        }

        let directory = discovery::directory();
        let (mut endpoint, _listener) =
            Endpoint::bind(&directory, "editor".into(), "document".into(), true).unwrap();
        assert!(discovery::list(&directory).is_empty());
        endpoint.publish(None, None).unwrap();
        let mut records = discovery::list(&directory);
        assert_eq!(records.len(), 1);
        let record = records.pop().unwrap();
        assert_eq!(record.pid, process::id());
        let client = record.open_client().unwrap();
        assert!(client.available());
        assert!(endpoint.validate().is_ok());
        assert!(endpoint.publish(None, None).is_err());
        endpoint.retire();
        assert!(endpoint.validate().is_err());
        assert!(!client.available());
        assert!(record.open_client().is_err());

        let path = trust::path();
        assert!(trust::Store::read(&path).unwrap().is_none());
        let token = trust::Store::token_for(&path, "test-adapter").unwrap();
        assert!(!trust::Store::load(&path).allowed("test-adapter", &token));
        trust::Store::allow(&path, "test-adapter", &token).unwrap();
        assert_eq!(
            trust::Store::token_for(&path, "test-adapter").unwrap(),
            token
        );
        assert!(trust::Store::load(&path).allowed("test-adapter", &token));
        trust::Store::revoke(&path, "test-adapter").unwrap();
        assert!(!trust::Store::load(&path).allowed("test-adapter", &token));
        assert_ne!(
            trust::Store::token_for(&path, "test-adapter").unwrap(),
            token
        );
    }
}
