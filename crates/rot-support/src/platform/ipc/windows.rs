//! Windows local transport and private state for the editor and adapter.

mod private_dir;
pub use private_dir::{FileStamp, PrivateDir};

use interprocess::os::windows::{
    named_pipe::{pipe_mode::Bytes, DuplexPipeStream, PipeListener, PipeListenerOptions},
    security_descriptor::SecurityDescriptor,
};
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    num::NonZeroU8,
    os::windows::{fs::OpenOptionsExt, io::OwnedHandle},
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
            .security_descriptor(Some(descriptor))
            .accept_remote(false)
            .inheritable(false)
            .nonblocking(true)
            // Accept creates a replacement before returning the connected instance.
            .instance_limit(NonZeroU8::new(2))
            .create_duplex::<Bytes>()
            .map(Self)
    }

    pub fn try_accept(&self) -> io::Result<Option<Stream>> {
        match self.0.accept() {
            Ok(pipe) => Stream::new(pipe, true).map(Some),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }
}

pub struct Stream {
    pipe: DuplexPipeStream<Bytes>,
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
        Ok(Self { pipe, peer })
    }

    pub fn peer(&self) -> &Peer {
        &self.peer
    }

    pub fn read_with_timeout(&self, bytes: &mut [u8], timeout: Duration) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let no_data = Some(co::ERROR::NO_DATA.raw() as i32);
        poll(timeout, || match (&self.pipe).read(bytes) {
            // PIPE_NOWAIT maps a connected but empty pipe to ERROR_NO_DATA.
            Err(error) if error.raw_os_error() == no_data && self.peer.alive() => Ok(None),
            Err(error) if error.raw_os_error() == no_data => Ok(Some(0)),
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(Some(0)),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
            result => result.map(Some),
        })
    }

    /// Sends the entire buffer within one deadline, including partial writes.
    pub fn write_with_timeout(&self, mut bytes: &[u8], timeout: Duration) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        poll(timeout, || match (&self.pipe).write(bytes) {
            Ok(written) => {
                bytes = &bytes[written..];
                Ok(bytes.is_empty().then_some(()))
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        })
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
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Windows pipe operation timed out",
            ));
        }
        thread::sleep(remaining.min(Duration::from_millis(2)));
    }
}

fn permission_denied(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        drop(client);
        assert_eq!(server.read_with_timeout(&mut bytes, timeout).unwrap(), 0);
    }
}
