use super::*;
use crate::platform::file_identity::{self, Identity};
use notify::{
    event::ModifyKind, Config, Event, EventKind, ReadDirectoryChangesWatcher, RecursiveMode,
    Watcher,
};
use std::fs;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    Arc,
};
use std::time::{Duration, Instant};

const ASSETS: &str = "Assets";
const CATALOG: &str = ".rot-assets.json";

enum Message {
    Event(notify::Result<Event>),
    Wake,
}

pub struct WakeSender(SyncSender<Message>);

pub struct WakeReceiver {
    events: Receiver<Message>,
    sender: SyncSender<Message>,
}

impl WakeSender {
    pub fn signal(&self) -> io::Result<()> {
        match self.0.try_send(Message::Wake) {
            Ok(()) | Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Disconnected(_)) => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
}

pub fn wake_channel() -> io::Result<(WakeSender, WakeReceiver)> {
    let (sender, events) = mpsc::sync_channel(1024);
    Ok((WakeSender(sender.clone()), WakeReceiver { events, sender }))
}

pub struct AssetWatcher {
    backend: Option<ReadDirectoryChangesWatcher>,
    stopped: Receiver<()>,
    overflow: Arc<AtomicBool>,
    root: PathBuf,
    assets: PathBuf,
    assets_id: Option<Identity>,
    folders: BTreeSet<PathBuf>,
}

impl AssetWatcher {
    pub fn new(root: &Path, wake: &WakeReceiver) -> io::Result<Self> {
        let sender = wake.sender.clone();
        let overflow = Arc::new(AtomicBool::new(false));
        let dropped_event = overflow.clone();
        let (finished, stopped) = mpsc::channel::<()>();
        let backend = ReadDirectoryChangesWatcher::new(
            move |event| {
                // Notify releases its final handler when the server shuts down.
                let _finished = &finished;
                // Set the flag before sending, so a woken receiver can never miss an overflow.
                // A full channel already contains an event or a job wake to drive the rescan.
                if let Err(TrySendError::Full(message)) = sender.try_send(Message::Event(event)) {
                    dropped_event.store(true, Ordering::Release);
                    let _ = sender.try_send(message);
                }
            },
            Config::default(),
        )
        .map_err(notify_error)?;
        let mut watcher = Self {
            backend: Some(backend),
            stopped,
            overflow,
            root: root.to_path_buf(),
            assets: root.join(ASSETS),
            assets_id: None,
            folders: BTreeSet::new(),
        };
        watcher.watch_root()?;
        watcher.rebuild(false)?;
        Ok(watcher)
    }

    pub fn folders(&self) -> Vec<PathBuf> {
        self.folders.iter().cloned().collect()
    }

    fn watch_root(&mut self) -> io::Result<()> {
        self.backend
            .as_mut()
            .expect("active backend")
            .watch(&self.root, RecursiveMode::NonRecursive)
            .map_err(notify_error)
    }

    fn rebuild(&mut self, force: bool) -> io::Result<()> {
        let identity = match file_identity::open_directory(&self.assets) {
            Ok(file) => Some(Identity::from_file(&file)?),
            // The project root stays watched if Assets does not exist or is a reparse point.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
                ) =>
            {
                None
            }
            Err(error) => return Err(error),
        };
        if identity != self.assets_id || force {
            let backend = self.backend.as_mut().expect("active backend");
            if self.assets_id.take().is_some() {
                let _ = backend.unwatch(&self.assets);
            }
            if identity.is_some() {
                match backend.watch(&self.assets, RecursiveMode::Recursive) {
                    Ok(()) => self.assets_id = identity,
                    // A second root notification covers a directory that vanished after opening.
                    Err(error) if matches!(error.kind, notify::ErrorKind::PathNotFound) => {}
                    Err(error) => return Err(notify_error(error)),
                }
            }
        }
        self.folders.clear();
        if self.assets_id.is_none() {
            return Ok(());
        }
        let mut pending = vec![PathBuf::from(ASSETS)];
        while let Some(relative) = pending.pop() {
            let Some(metadata) = direct_metadata(&self.root.join(&relative))? else {
                continue;
            };
            if !metadata.is_dir() {
                continue;
            }
            let entries = match fs::read_dir(self.root.join(&relative)) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            self.folders.insert(relative.clone());
            for entry in entries {
                let entry = entry?;
                if entry.file_type()?.is_dir() && visible(&entry.file_name()) {
                    pending.push(relative.join(entry.file_name()));
                }
            }
        }
        Ok(())
    }

    pub fn wait(&mut self, wake: &WakeReceiver) -> io::Result<Option<BTreeSet<PathBuf>>> {
        let mut changed = BTreeSet::new();
        let mut folders_changed = false;
        let mut rescan = false;
        let mut root_failed = false;
        let mut deadline: Option<Instant> = None;
        loop {
            if self.overflow.swap(false, Ordering::AcqRel) {
                rescan = true;
            }
            if rescan || !changed.is_empty() {
                deadline.get_or_insert_with(|| Instant::now() + Duration::from_millis(100));
            }
            let message = match deadline {
                Some(end) if Instant::now() >= end => break,
                Some(end) => wake
                    .events
                    .recv_timeout(end.saturating_duration_since(Instant::now())),
                None => wake
                    .events
                    .recv()
                    .map_err(|_| RecvTimeoutError::Disconnected),
            };
            match message {
                Ok(Message::Wake) | Err(RecvTimeoutError::Timeout) => break,
                Ok(Message::Event(Ok(event))) if event.need_rescan() => rescan = true,
                Ok(Message::Event(Ok(event))) => {
                    folders_changed |= self.record(event, &mut changed)?;
                }
                Ok(Message::Event(Err(error))) => {
                    root_failed |= error.paths.contains(&self.root);
                    rescan = true;
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
            }
        }
        if root_failed {
            self.watch_root()?;
        }
        if rescan {
            changed.insert(PathBuf::from(ASSETS));
            changed.insert(PathBuf::from(CATALOG));
        }
        if folders_changed || rescan {
            self.rebuild(rescan)?;
        }
        Ok(Some(changed))
    }

    fn record(&self, event: Event, changed: &mut BTreeSet<PathBuf>) -> io::Result<bool> {
        let topology = event.kind.is_create()
            || event.kind.is_remove()
            || matches!(event.kind, EventKind::Modify(ModifyKind::Name(_)));
        let mut folders_changed = false;
        for path in event.paths {
            let Ok(relative) = path.strip_prefix(&self.root) else {
                continue;
            };
            if relative == Path::new(CATALOG) {
                changed.insert(relative.to_path_buf());
                continue;
            }
            if relative == Path::new(ASSETS) {
                if topology {
                    changed.insert(relative.to_path_buf());
                    folders_changed = true;
                }
                continue;
            }
            let Ok(inside) = relative.strip_prefix(ASSETS) else {
                continue;
            };
            if !inside.iter().all(visible) {
                continue;
            }

            let was_directory = self.folders.contains(relative);
            let is_directory =
                topology && direct_metadata(&path)?.is_some_and(|meta| meta.is_dir());
            if was_directory || is_directory {
                if topology {
                    changed.insert(relative.to_path_buf());
                    folders_changed = true;
                }
            } else if let Some(source) = relative
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .and_then(rot_assets::watched_project_source)
            {
                changed.insert(relative.with_file_name(source));
            } else if topology && !path.exists() {
                // An old rename path could have been a directory that arrived and moved
                // again before the folder snapshot was updated.
                changed.insert(PathBuf::from(ASSETS));
                folders_changed = true;
            }
        }
        Ok(folders_changed)
    }
}

impl Drop for AssetWatcher {
    fn drop(&mut self) {
        if let Some(mut backend) = self.backend.take() {
            // Unwatch acknowledges cancellation before the editor worker can exit.
            if self.assets_id.is_some() {
                let _ = backend.unwatch(&self.assets);
            }
            let _ = backend.unwatch(&self.root);
            drop(backend);
            // Notify can leak a handler if native cancellation itself fails.
            let _ = self.stopped.recv_timeout(Duration::from_millis(250));
        }
    }
}

fn visible(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|name| !name.starts_with('.'))
}

fn direct_metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(metadata) => Ok(file_identity::is_direct(&metadata).then_some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn notify_error(error: notify::Error) -> io::Error {
    io::Error::other(error)
}
