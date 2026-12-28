//! Fixed-session local transport. Cooperating same-UID boundary, not a sandbox.
//! The locator contains public identity only; authority travels on an approved
//! persistent owner socket and is never persisted or selected again per call.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(unix)]
use std::fs;
use std::io;
#[cfg(unix)]
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(unix)]
pub type Stream = std::os::unix::net::UnixStream;
#[cfg(windows)]
mod windows;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;
#[cfg(any(unix, windows))]
use std::time::Instant;
#[cfg(windows)]
pub(crate) use windows::read_in as read_windows_locator;
#[cfg(windows)]
pub use windows::{Endpoint, Listener, LocatorFile, Stream};

pub const WIRE: &str = "rot-owner-1";
pub const LIMIT: usize = 65536;
pub const POLL: Duration = Duration::from_millis(20);
pub const DEADLINE: Duration = Duration::from_secs(2);

/// Response and admission limit after a complete command frame.
pub fn operation_timeout(operation: &str) -> Duration {
    match operation {
        "project_music_render_sound"
        | "project_music_export_midi"
        | "scene_reflection_probe_bake"
        | "scene_light_probe_bake"
        | "scene_lighting_bake" => Duration::from_secs(30),
        _ => DEADLINE,
    }
}

pub fn unpredictable() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    crate::platform::ipc::unpredictable_bytes(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(unix)]
pub fn connect_socket(path: &Path) -> io::Result<Stream> {
    crate::platform::ipc::connect_socket(path)
}

#[cfg(unix)]
pub fn bind_socket(path: &Path) -> io::Result<std::os::unix::net::UnixListener> {
    crate::platform::ipc::bind_socket(path)
}

#[cfg(unix)]
pub fn peer(stream: &Stream) -> io::Result<(u32, u32)> {
    crate::platform::ipc::peer_credentials(stream)
}

#[cfg(unix)]
pub fn no_symlinks(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(io::Error::other("absolute locator required"));
    }
    let mut part = PathBuf::new();
    for component in path.components() {
        if matches!(
            component,
            Component::ParentDir | Component::CurDir | Component::Prefix(_)
        ) {
            return Err(io::Error::other("noncanonical locator"));
        }
        part.push(component);
        if fs::symlink_metadata(&part)?.file_type().is_symlink() {
            return Err(io::Error::other("symlink locator component"));
        }
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn no_symlinks(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(io::Error::other("absolute locator required"));
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err(io::Error::other("noncanonical locator"));
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Locator {
    pub wire: String,
    pub incarnation: String,
    pub generation: String,
    pub connection: String,
    pub pid: u32,
    #[cfg(unix)]
    pub uid: u32,
    #[cfg(unix)]
    pub directory_dev: u64,
    #[cfg(unix)]
    pub directory_ino: u64,
    #[cfg(unix)]
    pub socket_dev: u64,
    #[cfg(unix)]
    pub socket_ino: u64,
    #[cfg(windows)]
    user_sid: String,
    /// Discovery fields: the editor's project folder, scene file and process
    /// start time. Absent for private test endpoints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<String>,
}

#[cfg(unix)]
/// The socket that belongs to a locator file: `<stem>.json` → `<stem>.sock`.
pub fn socket_path(locator: &Path) -> PathBuf {
    locator.with_extension("sock")
}
impl Locator {
    #[cfg(unix)]
    pub fn validate_file(&self, path: &Path, dev: u64, ino: u64) -> io::Result<()> {
        let (current, identity) = read_unix_locator(path)?;
        if identity != (dev, ino) || current != *self {
            return Err(io::Error::other("locator replaced"));
        }
        Ok(())
    }
    #[cfg(unix)]
    pub fn capture(path: &Path, incarnation: String, generation: String) -> io::Result<Self> {
        let dir =
            fs::symlink_metadata(path.parent().ok_or_else(|| io::Error::other("no parent"))?)?;
        let socket = fs::symlink_metadata(path)?;
        let locator = Self {
            wire: WIRE.into(),
            incarnation,
            generation,
            connection: unpredictable()?,
            pid: std::process::id(),
            uid: crate::platform::ipc::current_uid(),
            directory_dev: dir.dev(),
            directory_ino: dir.ino(),
            socket_dev: socket.dev(),
            socket_ino: socket.ino(),
            project: None,
            scene: None,
            started: None,
        };
        locator.validate_socket(path)?;
        Ok(locator)
    }
    #[cfg(unix)]
    pub fn validate_socket(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::FileTypeExt;
        no_symlinks(path)?;
        let dir =
            fs::symlink_metadata(path.parent().ok_or_else(|| io::Error::other("no parent"))?)?;
        let socket = fs::symlink_metadata(path)?;
        if self.wire != WIRE
            || self.uid != crate::platform::ipc::current_uid()
            || !dir.is_dir()
            || dir.mode() & 0o777 != 0o700
            || dir.uid() != self.uid
            || dir.dev() != self.directory_dev
            || dir.ino() != self.directory_ino
            || !socket.file_type().is_socket()
            || socket.mode() & 0o777 != 0o600
            || socket.uid() != self.uid
            || socket.dev() != self.socket_dev
            || socket.ino() != self.socket_ino
        {
            return Err(io::Error::other(
                "retired, replaced or incompatible endpoint",
            ));
        }
        Ok(())
    }
    pub fn binding(&self) -> Value {
        json!({"wire": self.wire,"incarnation":self.incarnation,"generation":self.generation,"connection":self.connection})
    }
}

#[cfg(unix)]
pub(crate) type LocatorFile = (u64, u64);

#[cfg(unix)]
pub(crate) fn read_unix_record(path: &Path) -> io::Result<(Locator, LocatorFile)> {
    use std::os::unix::fs::OpenOptionsExt;
    no_symlinks(path)?;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.mode() & 0o777 != 0o600
        || meta.uid() != crate::platform::ipc::current_uid()
        || meta.len() > 4096
    {
        return Err(io::Error::other("invalid private locator"));
    }
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes)?;
    if bytes.len() > 4096 {
        return Err(io::Error::other("oversized locator"));
    }
    let locator: Locator = serde_json::from_slice(&bytes)?;
    Ok((locator, (meta.dev(), meta.ino())))
}

#[cfg(unix)]
fn read_unix_locator(path: &Path) -> io::Result<(Locator, LocatorFile)> {
    let (locator, stamp) = read_unix_record(path)?;
    locator.validate_socket(&socket_path(path))?;
    Ok((locator, stamp))
}

#[cfg(unix)]
pub fn peer_pid(stream: &Stream) -> io::Result<u32> {
    let (uid, pid) = peer(stream)?;
    if uid != crate::platform::ipc::current_uid() {
        return Err(io::Error::other("wrong connected user"));
    }
    Ok(pid)
}

#[cfg(windows)]
pub use windows::peer_pid;

/// Incremental framing has a total deadline, not a fresh timeout per byte.
/// Idle polling is permitted only on the owning persistent connection.
#[cfg(any(unix, windows))]
#[derive(Default)]
pub struct Framing {
    bytes: Vec<u8>,
    started: Option<Instant>,
    last_deadline: Option<Instant>,
}
#[cfg(any(unix, windows))]
impl Framing {
    pub fn deadline(&self) -> Instant {
        self.last_deadline.expect("complete frame")
    }
    /// Read one newline-terminated frame. Reads in chunks rather than a byte
    /// per system call; a peer sends one frame and waits, so bytes after the
    /// newline are a protocol error rather than a queued request.
    pub fn poll(&mut self, stream: &mut Stream) -> io::Result<Option<Value>> {
        let mut chunk = [0u8; 8192];
        loop {
            if self
                .started
                .is_some_and(|start| start.elapsed() >= DEADLINE)
            {
                return Err(io::Error::other("framing deadline"));
            }
            let timeout = self.started.map_or(POLL, |start| {
                POLL.min(DEADLINE.saturating_sub(start.elapsed()))
            });
            #[cfg(unix)]
            let read = {
                stream.set_read_timeout(Some(timeout.max(Duration::from_nanos(1))))?;
                stream.read(&mut chunk)
            };
            #[cfg(windows)]
            let read = stream.read_with_timeout(&mut chunk, timeout);
            match read {
                Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "owner closed")),
                Ok(read) => {
                    self.started.get_or_insert_with(Instant::now);
                    self.bytes.extend_from_slice(&chunk[..read]);
                    let Some(end) = self.bytes.iter().position(|b| *b == b'\n') else {
                        if self.bytes.len() > LIMIT {
                            return Err(io::Error::other("oversized frame"));
                        }
                        continue;
                    };
                    if end + 1 != self.bytes.len() {
                        return Err(io::Error::other("pipelined frame"));
                    }
                    if self.bytes.len() > LIMIT {
                        return Err(io::Error::other("oversized frame"));
                    }
                    let value = crate::strict_json::parse(&self.bytes)
                        .map_err(|_| io::Error::other("invalid frame"))?;
                    self.bytes.clear();
                    self.last_deadline = self.started.map(|start| start + DEADLINE);
                    self.started = None;
                    return Ok(Some(value));
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None)
                }
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(any(unix, windows))]
pub fn send(stream: &mut Stream, value: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    if bytes.len() >= LIMIT {
        return Err(io::Error::other("oversized reply"));
    }
    bytes.push(b'\n');
    #[cfg(windows)]
    return stream.write_with_timeout(&bytes, POLL);
    #[cfg(unix)]
    write_socket(stream, &bytes)
}

#[cfg(unix)]
fn write_socket(stream: &mut Stream, mut remaining: &[u8]) -> io::Result<()> {
    let deadline = Instant::now() + POLL;
    while !remaining.is_empty() {
        let timeout = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| io::Error::other("write deadline"))?;
        stream.set_write_timeout(Some(timeout))?;
        let written = stream.write(remaining)?;
        if written == 0 {
            return Err(io::Error::other("closed writer"));
        }
        remaining = &remaining[written..];
    }
    Ok(())
}

/// One adapter instance, one immutable locator and one socket. Discovery never
/// constructs this object. Any transport/identity failure permanently disables
/// this instance; a replacement adapter needs fresh human approval.
#[cfg(any(unix, windows))]
pub struct Client {
    locator_path: PathBuf,
    file_identity: LocatorFile,
    locator: Locator,
    owner: String,
    stream: Option<Stream>,
    capability: Option<String>,
    client: Option<Value>,
    failed: bool,
}
#[cfg(any(unix, windows))]
impl Client {
    pub fn disconnect(&mut self) -> io::Result<()> {
        self.capability.take();
        self.failed = true;
        let Some(mut stream) = self.stream.take() else {
            return Ok(());
        };
        self.validate()?;
        #[cfg(windows)]
        self.locator.verify_peer(&stream)?;
        let reply = Self::exchange(
            &mut stream,
            json!({"wire":WIRE,"binding":self.locator.binding(),"disconnect":self.owner}),
        )?;
        if reply != json!({"disconnected":true}) {
            return Err(io::Error::other("unconfirmed disconnect"));
        }
        Ok(())
    }
    pub fn available(&self) -> bool {
        !self.failed && self.validate().is_ok()
    }
    /// Name the AI app and present its trust token: `{"name","token"}`.
    pub fn identify(&mut self, client: Value) {
        self.client = Some(client);
    }
    pub fn native_pid(&self) -> u32 {
        self.locator.pid
    }
    /// Public routing identity only, never the socket-bound approval capability.
    pub fn binding(&self) -> Value {
        self.locator.binding()
    }
    pub fn open(path: PathBuf) -> io::Result<Self> {
        #[cfg(unix)]
        let (locator, file_identity) = read_unix_locator(&path)?;
        #[cfg(windows)]
        let (locator, file_identity) = {
            let (locator, file_identity) = windows::read_locator(&path)?;
            locator.validate_process()?;
            (locator, file_identity)
        };
        Ok(Self {
            locator_path: path,
            file_identity,
            locator,
            owner: unpredictable()?,
            stream: None,
            capability: None,
            client: None,
            failed: false,
        })
    }
    fn validate(&self) -> io::Result<()> {
        #[cfg(unix)]
        return self.locator.validate_file(
            &self.locator_path,
            self.file_identity.0,
            self.file_identity.1,
        );
        #[cfg(windows)]
        self.locator
            .validate_file(&self.locator_path, self.file_identity)
    }
    pub(crate) fn matches_file(&self, stamp: LocatorFile) -> bool {
        self.file_identity == stamp
    }
    pub fn matches_locator(&self, locator: &Locator) -> bool {
        &self.locator == locator
    }
    fn exchange(stream: &mut Stream, request: Value) -> io::Result<Value> {
        let timeout = request["operation"]
            .as_str()
            .map_or(DEADLINE, operation_timeout);
        send(stream, &request)?;
        let start = Instant::now();
        let mut framing = Framing::default();
        while start.elapsed() < timeout + POLL {
            if let Some(reply) = framing.poll(stream)? {
                return Ok(reply);
            }
        }
        Err(io::Error::other(
            "response deadline; outcome may be unknown, never replay automatically",
        ))
    }
    fn bind(&mut self) -> io::Result<bool> {
        if self.failed {
            return Err(io::Error::other(
                "owner transport retired; explicit reconnection required",
            ));
        }
        self.validate()?;
        if self.stream.is_none() {
            #[cfg(unix)]
            let mut stream = connect_socket(&socket_path(&self.locator_path))?;
            #[cfg(windows)]
            let mut stream = Stream::connect(&self.locator.generation_pipe())?;
            self.validate()?;
            #[cfg(unix)]
            if peer(&stream)? != (self.locator.uid, self.locator.pid) {
                return Err(io::Error::other("wrong connected editor peer"));
            }
            #[cfg(windows)]
            self.locator.verify_peer(&stream)?;
            let mut request =
                json!({"wire":WIRE,"hello":self.owner,"binding":self.locator.binding()});
            if let Some(client) = &self.client {
                request["client"] = client.clone();
            }
            let hello = Self::exchange(&mut stream, request)?;
            if hello["binding"] != self.locator.binding() || hello["state"] != "approval_required" {
                return Err(io::Error::other("incompatible editor handshake"));
            }
            self.stream = Some(stream);
        }
        let stream = self.stream.as_mut().expect("owner stream");
        #[cfg(windows)]
        self.locator.verify_peer(stream)?;
        if self.capability.is_none() {
            let reply = Self::exchange(stream, json!({"wire":WIRE,"bind":self.owner}))?;
            if reply["state"] == "approval_required" {
                return Ok(false);
            }
            if reply["binding"] != self.locator.binding() || !reply["capability"].is_string() {
                return Err(io::Error::other("unapproved handshake"));
            }
            self.capability = reply["capability"].as_str().map(str::to_owned);
        }
        Ok(true)
    }

    /// Poll the exact session's approval without sending a project operation.
    /// A transport failure retires the session, including before approval.
    pub fn poll_approval(&mut self) -> io::Result<bool> {
        self.bind().inspect_err(|_| self.retire())
    }

    fn retire(&mut self) {
        self.failed = true;
        self.stream.take();
        self.capability.take();
    }

    fn call_inner(&mut self, operation: &str, arguments: &Value) -> io::Result<Value> {
        if !self.bind()? {
            return Ok(
                json!({"ok":false,"error":{"code":"approval_required","message":"Approve this adapter owner in the selected editor before project access."}}),
            );
        }
        Self::exchange(
            self.stream.as_mut().expect("bound owner stream"),
            json!({"wire":WIRE,"binding":self.locator.binding(),"capability":self.capability,"operation":operation,"arguments":arguments}),
        )
    }
    pub fn call(&mut self, operation: &str, arguments: &Value) -> Value {
        match self.call_inner(operation, arguments) {
            Ok(value) => value,
            Err(_) => {
                self.retire();
                json!({"ok":false,"error":{"code":"bridge_unavailable","message":"Selected owner transport unavailable or retired. Outcome may be unknown; do not replay. New explicit editor consent is required."}})
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
pub struct Client;
#[cfg(not(any(unix, windows)))]
impl Client {
    pub fn matches_locator(&self, _locator: &Locator) -> bool {
        false
    }
    pub fn disconnect(&mut self) -> io::Result<()> {
        Ok(())
    }
    pub fn available(&self) -> bool {
        false
    }
    pub fn identify(&mut self, _client: Value) {}
    pub fn native_pid(&self) -> u32 {
        0
    }
    pub fn binding(&self) -> Value {
        Value::Null
    }
    pub fn open(_path: PathBuf) -> io::Result<Self> {
        Err(crate::platform::ipc::unsupported())
    }
    pub fn poll_approval(&mut self) -> io::Result<bool> {
        Err(crate::platform::ipc::unsupported())
    }
    pub fn call(&mut self, _operation: &str, _arguments: &Value) -> Value {
        json!({"ok":false,"error":{"code":"bridge_unavailable","message":"Local editor IPC is not yet implemented on this platform."}})
    }
}

#[cfg(test)]
mod timeout_tests {
    use super::*;

    #[test]
    fn long_workers_get_a_larger_window_but_regular_calls_keep_two_seconds() {
        for operation in [
            "project_music_render_sound",
            "project_music_export_midi",
            "scene_reflection_probe_bake",
            "scene_light_probe_bake",
            "scene_lighting_bake",
        ] {
            assert_eq!(operation_timeout(operation), Duration::from_secs(30));
        }
        for operation in [
            "",
            "project_music_inspect",
            "project_music_edit",
            "scene_save",
        ] {
            assert_eq!(operation_timeout(operation), DEADLINE);
        }
        assert_eq!(DEADLINE, Duration::from_secs(2));
    }
}
