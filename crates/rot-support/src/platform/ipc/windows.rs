//! Windows local transport and private state for the editor and adapter.

mod private_dir;
pub use private_dir::{FileStamp, PrivateDir};

use interprocess::os::windows::{
    named_pipe::{
        pipe_mode::{Bytes, Messages},
        DuplexPipeStream, PipeListener, PipeListenerOptions, PipeMode,
    },
    security_descriptor::SecurityDescriptor,
};
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    num::NonZeroU8,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsHandle, OwnedHandle},
    },
    thread,
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use widestring::U16CString;
use windows_permissions::{utilities::current_process_sid, wrappers::ConvertSidToStringSid};
use winsafe::{co, guard::CloseHandleGuard, HPROCESS};

pub fn unpredictable_bytes(bytes: &mut [u8]) -> io::Result<()> {
    getrandom::fill(bytes).map_err(io::Error::other)
}

pub fn current_user_sid() -> io::Result<String> {
    let sid = current_process_sid()?;
    ConvertSidToStringSid(&sid)?
        .into_string()
        .map_err(|_| permission_denied("Invalid Windows user SID"))
}

pub fn process_start(pid: u32) -> Option<String> {
    let process = open_process(pid).ok()?;
    let creation = process_creation(&process).ok()?;
    process_alive(&process).then(|| creation.to_string())
}

pub(crate) enum ProcessIdentity {
    Current,
    Stale,
    Unknown,
}

pub(crate) fn process_identity(pid: u32, expected: &str) -> ProcessIdentity {
    let process = match open_process(pid) {
        Ok(process) => process,
        Err(error) if error.raw_os_error() == Some(co::ERROR::INVALID_PARAMETER.raw() as i32) => {
            return ProcessIdentity::Stale
        }
        Err(_) => return ProcessIdentity::Unknown,
    };
    match process.WaitForSingleObject(Some(0)) {
        Ok(co::WAIT::OBJECT_0) => ProcessIdentity::Stale,
        Ok(co::WAIT::TIMEOUT) => match process_creation(&process) {
            Ok(time) if time.to_string() == expected => ProcessIdentity::Current,
            Ok(_) => ProcessIdentity::Stale,
            Err(_) => ProcessIdentity::Unknown,
        },
        _ => ProcessIdentity::Unknown,
    }
}

pub struct Peer {
    pid: u32,
    user_sid: String,
    creation: u64,
    process: CloseHandleGuard<HPROCESS>,
}

impl Peer {
    fn open(pid: u32) -> io::Result<Self> {
        let process = open_process(pid)?;
        let creation = process_creation(&process)?;
        if !process_alive(&process) {
            return Err(permission_denied("Windows pipe peer already exited"));
        }
        // Refresh resolves the PID separately. The retained handle must still
        // refer to a live process afterward, ruling out PID reuse mid-query.
        let user_sid = process_user_sid(pid)?;
        if user_sid != current_user_sid()? || !process_alive(&process) {
            return Err(permission_denied(
                "Windows pipe peer is not a live process of this user",
            ));
        }
        Ok(Self {
            pid,
            user_sid,
            creation,
            process,
        })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn user_sid(&self) -> &str {
        &self.user_sid
    }

    pub fn creation(&self) -> u64 {
        self.creation
    }

    pub fn alive(&self) -> bool {
        process_alive(&self.process)
    }
}

fn open_process(pid: u32) -> io::Result<CloseHandleGuard<HPROCESS>> {
    HPROCESS::OpenProcess(
        co::PROCESS::QUERY_LIMITED_INFORMATION | co::PROCESS::SYNCHRONIZE,
        false,
        pid,
    )
    .map_err(win_error)
}

fn process_creation(process: &HPROCESS) -> io::Result<u64> {
    process
        .GetProcessTimes()
        .map(|(creation, ..)| creation.into())
        .map_err(win_error)
}

fn process_alive(process: &HPROCESS) -> bool {
    process.WaitForSingleObject(Some(0)) == Ok(co::WAIT::TIMEOUT)
}

fn process_user_sid(pid: u32) -> io::Result<String> {
    let pid = Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_user(UpdateKind::Always),
    );
    let sid = system
        .process(pid)
        .and_then(sysinfo::Process::user_id)
        .ok_or_else(|| permission_denied("Windows pipe peer SID is unavailable"))?;
    let mut text = String::new();
    std::fmt::write(&mut text, format_args!("{}", **sid)).map_err(io::Error::other)?;
    Ok(text)
}

fn win_error(error: co::ERROR) -> io::Error {
    io::Error::from_raw_os_error(error.raw() as i32)
}

// Nonblocking message-type pipes accept a whole message or no bytes. Bound
// each write below the configured queue size and read as a byte stream.
const PIPE_WRITE_CHUNK: usize = 4096;
const PIPE_BUFFER_SIZE: u32 = 16 * 1024;

pub struct Listener(PipeListener<Bytes, Bytes>);

impl Listener {
    /// The name is generated locally or validated against this limited pipe namespace.
    pub fn bind(name: &str) -> io::Result<Self> {
        let path = pipe_path(name)?;
        let sddl = U16CString::from_str(format!("D:P(A;;FA;;;{})", current_user_sid()?))
            .map_err(io::Error::other)?;
        let descriptor = SecurityDescriptor::deserialize(&sddl)?;
        PipeListenerOptions::new()
            .path(path.as_str())
            // PeekNamedPipe reports idle vs closed on a message-type pipe.
            // DuplexPipeStream<Bytes> still reads it in byte mode.
            .mode(PipeMode::Messages)
            .input_buffer_size_hint(PIPE_BUFFER_SIZE)
            .output_buffer_size_hint(PIPE_BUFFER_SIZE)
            .security_descriptor(Some(descriptor))
            .accept_remote(false)
            .inheritable(false)
            .nonblocking(true)
            // Eight admitted peers, one transient rejection and the listener.
            // Accept creates the replacement before returning the connected instance.
            .instance_limit(NonZeroU8::new(10))
            .create_duplex::<Bytes>()
            .map(Self)
    }

    pub fn try_accept(&self) -> io::Result<Option<Stream>> {
        self.try_accept_with(|pipe| Stream::new(pipe, true))
    }

    fn try_accept_with(
        &self,
        initialize: impl FnOnce(DuplexPipeStream<Bytes>) -> io::Result<Stream>,
    ) -> io::Result<Option<Stream>> {
        match self.0.accept() {
            // The listener already has a replacement instance. Reject only the
            // accepted pipe if its stream setup fails, e.g. if the peer exits.
            Ok(pipe) => Ok(initialize(pipe).ok()),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }
}

pub struct Stream {
    pipe: DuplexPipeStream<Bytes>,
    peek: DuplexPipeStream<Messages>,
    peer: Peer,
}

impl Stream {
    pub fn connect(name: &str) -> io::Result<Self> {
        const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
        const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
        // Data, attributes, READ_CONTROL and SYNCHRONIZE. GENERIC_WRITE also
        // grants FILE_CREATE_PIPE_INSTANCE, which a client does not need.
        const CLIENT_ACCESS: u32 = 0x0012_0183;

        let file = OpenOptions::new()
            .access_mode(CLIENT_ACCESS)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(pipe_path(name)?)?;
        let pipe = DuplexPipeStream::try_from(OwnedHandle::from(file))
            .map_err(|error| io::Error::other(error.to_string()))?;
        Self::new(pipe, false)
    }

    fn new(pipe: DuplexPipeStream<Bytes>, server: bool) -> io::Result<Self> {
        pipe.set_nonblocking(true)?;
        let pid = || {
            if server {
                pipe.client_process_id()
            } else {
                pipe.server_process_id()
            }
        };
        let peer = Peer::open(pid()?)?;
        if pid()? != peer.pid() || !peer.alive() {
            return Err(permission_denied(
                "Windows pipe peer changed during connection",
            ));
        }
        // A duplicate handle exposes PeekNamedPipe without changing the byte
        // mode shared by both handles or initiating I/O on the peek wrapper.
        let peek = DuplexPipeStream::<Messages>::try_from(pipe.as_handle().try_clone_to_owned()?)
            .map_err(io::Error::from)?;
        peek.assume_flushed();
        Ok(Self { pipe, peek, peer })
    }

    pub fn peer(&self) -> &Peer {
        &self.peer
    }

    pub fn read_with_timeout(&self, bytes: &mut [u8], timeout: Duration) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        poll(timeout, || match (&self.pipe).read(bytes) {
            // The byte wrapper collapses ERROR_NO_DATA and broken pipe to
            // the same result. Peek distinguishes a live empty queue from EOF.
            Ok(0) => self.confirm_eof(),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
            result => result.map(Some),
        })
    }

    fn confirm_eof(&self) -> io::Result<Option<usize>> {
        match self.peek.peek_msg_len() {
            Ok(_) if self.peer.alive() => Ok(None),
            Ok(_) => Ok(Some(0)),
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(Some(0)),
            Err(error) => Err(error),
        }
    }

    /// Sends the entire buffer within one deadline, including partial writes.
    pub fn write_with_timeout(&self, mut bytes: &[u8], timeout: Duration) -> io::Result<()> {
        let start = Instant::now();
        let mut remaining = timeout;
        while !bytes.is_empty() {
            let chunk = &bytes[..bytes.len().min(PIPE_WRITE_CHUNK)];
            let written = poll(remaining, || match (&self.pipe).write(chunk) {
                Ok(0) => Ok(None),
                Ok(written) => Ok(Some(written)),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
                Err(error) => Err(error),
            })?;
            bytes = &bytes[written..];
            remaining = timeout.saturating_sub(start.elapsed());
            if !bytes.is_empty() && remaining.is_zero() {
                return Err(pipe_timeout());
            }
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // The protocol observes completion through reads. Never retain a
        // disconnected owner in interprocess's background flush queue.
        self.pipe.assume_flushed();
    }
}

fn pipe_path(name: &str) -> io::Result<String> {
    if name.is_empty()
        || name.len() > 128
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid local pipe name",
        ));
    }
    Ok(format!(r"\\.\pipe\rot-engine-{name}"))
}

fn poll<T>(
    timeout: Duration,
    mut operation: impl FnMut() -> io::Result<Option<T>>,
) -> io::Result<T> {
    let start = Instant::now();
    loop {
        if let Some(result) = operation()? {
            return Ok(result);
        }
        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Err(pipe_timeout());
        }
        thread::sleep(remaining.min(Duration::from_millis(2)));
    }
}

fn pipe_timeout() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "Windows pipe operation timed out")
}

fn permission_denied(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_pipe_rejects_failed_peer_setup_without_stopping_listener() {
        let mut nonce = [0; 32];
        unpredictable_bytes(&mut nonce).unwrap();
        let name = nonce.map(|byte| format!("{byte:02x}")).join("");
        let listener = Listener::bind(&name).unwrap();
        let sibling = Stream::connect(&name).unwrap();
        let sibling_server = listener.try_accept().unwrap().unwrap();

        let rejected = Stream::connect(&name).unwrap();
        assert!(listener
            .try_accept_with(|pipe| {
                assert_eq!(pipe.client_process_id().unwrap(), std::process::id());
                Err(permission_denied("Windows pipe peer already exited"))
            })
            .unwrap()
            .is_none());

        let timeout = Duration::from_secs(2);
        let mut byte = [0];
        assert_eq!(rejected.read_with_timeout(&mut byte, timeout).unwrap(), 0);

        let next = Stream::connect(&name).unwrap();
        let next_server = listener.try_accept().unwrap().unwrap();
        for (client, server) in [(&sibling, &sibling_server), (&next, &next_server)] {
            client.write_with_timeout(b"x", timeout).unwrap();
            assert_eq!(server.read_with_timeout(&mut byte, timeout).unwrap(), 1);
            assert_eq!(&byte, b"x");
        }
    }

    #[test]
    fn windows_pipe_verifies_identity_and_exchanges_bytes() {
        let mut nonce = [0; 32];
        unpredictable_bytes(&mut nonce).unwrap();
        let name = nonce.map(|byte| format!("{byte:02x}")).join("");
        let listener = Listener::bind(&name).unwrap();
        assert!(Listener::bind(&name).is_err());
        assert!(listener.try_accept().unwrap().is_none());

        let client = Stream::connect(&name).unwrap();
        let server = listener.try_accept().unwrap().unwrap();
        let sid = current_user_sid().unwrap();
        for stream in [&client, &server] {
            assert_eq!(stream.peer().pid(), std::process::id());
            assert_eq!(stream.peer().user_sid(), sid);
            assert!(stream.peer().alive());
            assert_eq!(
                Some(stream.peer().creation().to_string()),
                process_start(std::process::id())
            );
        }

        let timeout = Duration::from_secs(2);
        let mut bytes = [0; 5];
        assert_eq!(
            client
                .read_with_timeout(&mut bytes, Duration::from_millis(20))
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        for (writer, reader, payload) in
            [(&client, &server, b"hello"), (&server, &client, b"reply")]
        {
            writer.write_with_timeout(payload, timeout).unwrap();
            assert_eq!(reader.read_with_timeout(&mut bytes, timeout).unwrap(), 5);
            assert_eq!(&bytes, payload);
        }
        let payload = [0x5a; PIPE_WRITE_CHUNK + 1];
        client.write_with_timeout(&payload, timeout).unwrap();
        let mut received = [0; PIPE_WRITE_CHUNK + 1];
        let mut offset = 0;
        while offset < received.len() {
            let count = server
                .read_with_timeout(&mut received[offset..], timeout)
                .unwrap();
            assert_ne!(count, 0);
            offset += count;
        }
        assert_eq!(received, payload);

        drop(client);
        assert_eq!(server.read_with_timeout(&mut bytes, timeout).unwrap(), 0);
        drop(server);

        let client = Stream::connect(&name).unwrap();
        let server = listener.try_accept().unwrap().unwrap();
        drop(server);
        assert_eq!(client.read_with_timeout(&mut bytes, timeout).unwrap(), 0);
    }
}
