//! Linux Hub-only request admission. The creator's picker owns the form.
use super::request::Event;
use eframe::egui;
use rot_support::{connection, discovery, platform::ipc, project_hub};
use rustix::event::{poll, PollFd, PollFlags};
use std::fs;
use std::io::{self, Read};
use std::os::unix::{
    fs::{FileTypeExt, MetadataExt},
    net::{UnixListener, UnixStream},
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::time::Duration;

pub(super) struct HubEndpoint {
    _socket: PublishedSocket,
    incoming: Receiver<UnixStream>,
    _shutdown: UnixStream,
}

struct PublishedSocket {
    path: PathBuf,
    device: u64,
    inode: u64,
}

impl Drop for PublishedSocket {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path).is_ok_and(|metadata| {
            metadata.file_type().is_socket()
                && metadata.dev() == self.device
                && metadata.ino() == self.inode
        }) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl HubEndpoint {
    pub(super) fn start(ctx: egui::Context) -> io::Result<Option<Self>> {
        let directory = discovery::directory();
        let Some(path) = project_hub::socket_path(&directory)? else {
            return Ok(None);
        };
        discovery::prepare(&directory)?;
        connection::no_symlinks(&directory)?;
        Self::at(&path, ctx).map(Some)
    }

    pub(super) fn at(path: &Path, ctx: egui::Context) -> io::Result<Self> {
        let listener = connection::bind_socket(path)?;
        let metadata = fs::symlink_metadata(path)?;
        let socket = PublishedSocket {
            path: path.to_owned(),
            device: metadata.dev(),
            inode: metadata.ino(),
        };
        listener.set_nonblocking(true)?;
        let (shutdown, wake) = UnixStream::pair()?;
        let (sender, incoming) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("rot-project-hub".into())
            .spawn(move || listen(listener, wake, sender, ctx))?;
        Ok(Self {
            _socket: socket,
            incoming,
            _shutdown: shutdown,
        })
    }

    pub(super) fn take(&self) -> Option<UnixStream> {
        self.incoming.try_recv().ok()
    }
}

fn listen(
    listener: UnixListener,
    wake: UnixStream,
    sender: SyncSender<UnixStream>,
    ctx: egui::Context,
) {
    loop {
        let mut descriptors = [
            PollFd::new(&wake, PollFlags::IN),
            PollFd::new(&listener, PollFlags::IN),
        ];
        match poll(&mut descriptors, -1) {
            Ok(_) if !descriptors[0].revents().is_empty() => break,
            Ok(_) if descriptors[1].revents().contains(PollFlags::IN) => {}
            Err(rustix::io::Errno::INTR) => continue,
            _ => break,
        }
        let Ok((mut stream, _)) = listener.accept() else {
            continue;
        };
        if !read_open_request(&mut stream) {
            continue;
        }
        match sender.try_send(stream) {
            Ok(()) => ctx.request_repaint(),
            Err(TrySendError::Full(mut stream)) => Event::Busy.report(&mut stream),
            Err(TrySendError::Disconnected(_)) => break,
        }
    }
}

fn read_open_request(stream: &mut UnixStream) -> bool {
    let mut action = [0];
    connection::peer(stream).is_ok_and(|(uid, _)| uid == ipc::current_uid())
        && stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .is_ok()
        && stream.read_exact(&mut action).is_ok()
        && action == [project_hub::OPEN_REQUEST]
        // The form's bounded reports must not wait for the requesting app.
        && stream.set_nonblocking(true).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    fn connect(path: &Path) -> UnixStream {
        let result = connection::connect_socket(path).unwrap();
        result
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        result
    }

    fn state(stream: UnixStream) -> String {
        let mut response = String::new();
        BufReader::new(stream).read_line(&mut response).unwrap();
        serde_json::from_str::<serde_json::Value>(&response).unwrap()["state"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn passive_and_invalid_connections_do_not_request_a_form() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("hub.sock");
        let endpoint = HubEndpoint::at(&path, egui::Context::default()).unwrap();
        assert_eq!(connect(&path).read(&mut [0]).unwrap(), 0);
        let mut invalid = connect(&path);
        invalid.write_all(&[0]).unwrap();
        assert_eq!(invalid.read(&mut [0]).unwrap(), 0);
        assert!(endpoint.take().is_none());
    }

    #[test]
    fn queued_open_refuses_a_second_stream_and_keeps_reports_private() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("hub.sock");
        let endpoint = HubEndpoint::at(&path, egui::Context::default()).unwrap();
        let mut first = connect(&path);
        first.write_all(&[project_hub::OPEN_REQUEST]).unwrap();
        let mut second = connect(&path);
        second.write_all(&[project_hub::OPEN_REQUEST]).unwrap();
        assert_eq!(state(second), "busy");
        Event::Cancelled.report(&mut endpoint.take().unwrap());
        assert_eq!(state(first), "cancelled");
    }

    #[test]
    fn closing_unpublishes_before_a_new_hub_can_reuse_the_path() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("hub.sock");
        let endpoint = HubEndpoint::at(&path, egui::Context::default()).unwrap();
        let mut silent = connect(&path);
        drop(endpoint);
        assert!(!path.exists());
        let replacement = HubEndpoint::at(&path, egui::Context::default()).unwrap();
        match silent.read(&mut [0]) {
            Ok(0) => {}
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
            result => panic!("retired endpoint retained its silent peer: {result:?}"),
        }
        assert!(path.exists());
        assert!(replacement.take().is_none());
    }
}
