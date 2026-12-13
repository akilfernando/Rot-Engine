use super::*;
use crate::platform::file_identity::{self, Identity};
use notify::{
    event::ModifyKind, Config, Event, EventKind, ReadDirectoryChangesWatcher, RecursiveMode,
    Watcher,
};
use std::collections::BTreeMap;
use std::fs;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    Arc,
};
use std::time::{Duration, Instant};

const ASSETS: &str = "Assets";
const CATALOG: &str = ".rot-assets.json";
const EDITOR: &str = "Editor";

enum Message {
    Event(notify::Result<Event>),
    Wake,
}

pub struct WakeSender {
    sender: SyncSender<Message>,
    signalled: Arc<AtomicBool>,
}

pub struct WakeReceiver {
    events: Receiver<Message>,
    sender: SyncSender<Message>,
    signalled: Arc<AtomicBool>,
}

impl WakeSender {
    pub fn signal(&self) -> io::Result<()> {
        self.signalled.store(true, Ordering::Release);
        match self.sender.try_send(Message::Wake) {
            Ok(()) | Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Disconnected(_)) => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
}

pub fn wake_channel() -> io::Result<(WakeSender, WakeReceiver)> {
    let (sender, events) = mpsc::sync_channel(1024);
    let signalled = Arc::new(AtomicBool::new(false));
    Ok((
        WakeSender {
            sender: sender.clone(),
            signalled: signalled.clone(),
        },
        WakeReceiver {
            events,
            sender,
            signalled,
        },
    ))
}

pub struct AssetWatcher {
    backend: Option<ReadDirectoryChangesWatcher>,
    stopped: Receiver<()>,
    overflow: Arc<AtomicBool>,
    root: PathBuf,
    assets: PathBuf,
    assets_id: Option<Identity>,
    folders: BTreeSet<PathBuf>,
    folder_ids: Arc<BTreeMap<PathBuf, [u64; 3]>>,
    /// Whether `Editor/` is watched (not recursively).
    editor_watched: bool,
    /// Changes to `Editor/*.lua` since `take_editor_events`.
    editor_events: usize,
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
                // Record overflow before retrying the send. Either the retry wakes the
                // consumer or the still-full queue gives it more messages to process.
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
            folder_ids: Arc::default(),
            editor_watched: false,
            editor_events: 0,
        };
        watcher.watch_root()?;
        watcher.rebuild(false)?;
        Ok(watcher)
    }

    pub fn folders(&self) -> Vec<PathBuf> {
        self.folders.iter().cloned().collect()
    }

    /// Identity of each accessible folder from the last watcher rebuild.
    pub(crate) fn folder_ids(&self) -> Arc<BTreeMap<PathBuf, [u64; 3]>> {
        Arc::clone(&self.folder_ids)
    }

    fn watch_root(&mut self) -> io::Result<()> {
        let _root = file_identity::open_directory(&self.root)?;
        self.backend
            .as_mut()
            .expect("active backend")
            .watch(&self.root, RecursiveMode::NonRecursive)
            .map_err(notify_error)
    }

    /// Watch `Editor/` again after it appeared, moved or was replaced. A
    /// folder that cannot be watched only means no reload on save.
    fn watch_editor(&mut self) {
        let editor = self.root.join(EDITOR);
        let backend = self.backend.as_mut().expect("active backend");
        if self.editor_watched {
            let _ = backend.unwatch(&editor);
            self.editor_watched = false;
        }
        if matches!(direct_metadata(&editor), Ok(Some(metadata)) if metadata.is_dir()) {
            self.editor_watched = backend.watch(&editor, RecursiveMode::NonRecursive).is_ok();
        }
    }

    /// How many times a `.lua` file in `Editor/`, or the folder itself,
    /// changed since the last call.
    pub fn take_editor_events(&mut self) -> usize {
        std::mem::take(&mut self.editor_events)
    }

    /// A worker can publish or roll back the first Assets folder before its watch
    /// notification arrives. Include its identity in the first snapshot.
    pub(crate) fn refresh_asset_folders(&mut self) -> io::Result<()> {
        self.rebuild(false)
    }

    fn rebuild(&mut self, force: bool) -> io::Result<()> {
        self.watch_editor();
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
        let Some(assets_id) = self.assets_id.as_ref() else {
            self.folder_ids = Arc::default();
            return Ok(());
        };
        let mut folder_ids = BTreeMap::new();
        let mut pending = vec![PathBuf::from(ASSETS)];
        while let Some(relative) = pending.pop() {
            let path = self.root.join(&relative);
            let Some(metadata) = direct_metadata(&path)? else {
                continue;
            };
            if !metadata.is_dir() {
                continue;
            }
            let entries = match fs::read_dir(&path) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            self.folders.insert(relative.clone());
            let identity = if relative == Path::new(ASSETS) {
                Some(assets_id.volume_and_file_id())
            } else {
                file_identity::open_directory(&path)
                    .and_then(|file| Identity::from_file(&file))
                    .ok()
                    .map(|id| id.volume_and_file_id())
            };
            if let Some(identity) = identity {
                folder_ids.insert(relative.clone(), identity);
            }
            for entry in entries {
                let entry = entry?;
                if entry.file_type()?.is_dir() && visible(&entry.file_name()) {
                    pending.push(relative.join(entry.file_name()));
                }
            }
        }
        if self.folder_ids.as_ref() != &folder_ids {
            self.folder_ids = Arc::new(folder_ids);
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
            // An already-full notification queue can still carry a job or shutdown wake.
            if wake.signalled.swap(false, Ordering::AcqRel) {
                break;
            }
            if self.overflow.swap(false, Ordering::AcqRel) {
                rescan = true;
            }
            if rescan || !changed.is_empty() || self.editor_events > 0 {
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
            self.editor_events += 1;
        }
        if folders_changed || rescan {
            self.rebuild(rescan)?;
        }
        Ok(Some(changed))
    }

    fn record(&mut self, event: Event, changed: &mut BTreeSet<PathBuf>) -> io::Result<bool> {
        let topology = event.kind.is_create()
            || event.kind.is_remove()
            || matches!(event.kind, EventKind::Modify(ModifyKind::Name(_)));
        let mut folders_changed = false;
        for path in event.paths {
            if topology && path == self.root {
                return Err(io::Error::other("The project folder moved or was removed."));
            }
            let Ok(relative) = path.strip_prefix(&self.root) else {
                continue;
            };
            if relative == Path::new(CATALOG) {
                changed.insert(relative.to_path_buf());
                continue;
            }
            if relative == Path::new(EDITOR) {
                if topology {
                    self.editor_events += 1;
                    folders_changed = true;
                }
                continue;
            }
            if let Ok(inside) = relative.strip_prefix(EDITOR) {
                if inside.iter().all(visible)
                    && inside.extension() == Some(std::ffi::OsStr::new("lua"))
                {
                    self.editor_events += 1;
                }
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
            if self.editor_watched {
                let _ = backend.unwatch(&self.root.join(EDITOR));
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
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn notify_error(error: notify::Error) -> io::Error {
    io::Error::other(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{Flag, RemoveKind, RenameMode};

    #[test]
    fn windows_rescan_notification_rebuilds_assets() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let (_signal, wake) = wake_channel().unwrap();
        let mut watcher = AssetWatcher::new(&root, &wake).unwrap();
        assert!(watcher.folders().is_empty());
        assert!(watcher.folder_ids().is_empty());

        fs::create_dir_all(root.join("Assets/Added")).unwrap();
        wake.sender
            .send(Message::Event(Ok(
                Event::new(EventKind::Other).set_flag(Flag::Rescan)
            )))
            .unwrap();

        let changed = watcher.wait(&wake).unwrap().unwrap();
        assert!(changed.contains(Path::new(ASSETS)));
        assert!(changed.contains(Path::new(CATALOG)));
        assert_eq!(
            watcher.folders(),
            [PathBuf::from(ASSETS), PathBuf::from("Assets/Added")]
        );
        assert!(watcher.assets_id.is_some());
        assert_eq!(
            watcher.folder_ids().keys().cloned().collect::<Vec<_>>(),
            watcher.folders()
        );

        let root_removed = Event::new(EventKind::Remove(RemoveKind::Folder)).add_path(root);
        assert!(watcher.record(root_removed, &mut BTreeSet::new()).is_err());
    }

    #[test]
    fn windows_folder_ids_detect_same_path_replacement() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let folder = Path::new("Assets/Glazes");
        let nested = folder.join("Matériaux");
        let sibling = Path::new("Assets/Clay");
        fs::create_dir_all(root.join(&nested)).unwrap();
        fs::create_dir(root.join(sibling)).unwrap();
        let (_signal, wake) = wake_channel().unwrap();
        let mut watcher = AssetWatcher::new(&root, &wake).unwrap();
        let folders = watcher.folders();
        let before = watcher.folder_ids();
        assert!(Arc::ptr_eq(&before, &watcher.folder_ids()));
        assert_eq!(
            before[folder],
            Identity::from_file(&file_identity::open_directory(&root.join(folder)).unwrap())
                .unwrap()
                .volume_and_file_id()
        );

        fs::rename(root.join(folder), root.join("Assets/.Before")).unwrap();
        fs::create_dir_all(root.join(&nested)).unwrap();
        assert!(Arc::ptr_eq(&before, &watcher.folder_ids()));
        wake.sender
            .send(Message::Event(Ok(Event::new(EventKind::Modify(
                ModifyKind::Name(RenameMode::Any),
            ))
            .add_path(root.join(folder)))))
            .unwrap();
        let changed = watcher.wait(&wake).unwrap().unwrap();
        assert!(changed.contains(folder));
        let after = watcher.folder_ids();
        assert_eq!(watcher.folders(), folders);
        assert_ne!(before[folder], after[folder]);
        assert_ne!(before[&nested], after[&nested]);
        assert_eq!(before[sibling], after[sibling]);
        assert_eq!(before[Path::new(ASSETS)], after[Path::new(ASSETS)]);
    }

    #[test]
    fn windows_folder_ids_exclude_junctions() {
        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir(outside.path().join("Elsewhere")).unwrap();
        let root = project.path().canonicalize().unwrap();
        let folder = Path::new("Assets/Redirected");
        fs::create_dir(root.join(ASSETS)).unwrap();
        let linked = std::process::Command::new("cmd")
            .current_dir(project.path().join("Assets"))
            .args(["/D", "/C", "mklink", "/J", "Redirected"])
            .arg(outside.path())
            .output()
            .unwrap();
        assert!(linked.status.success(), "{linked:?}");

        let (_signal, wake) = wake_channel().unwrap();
        let watcher = AssetWatcher::new(&root, &wake).unwrap();
        assert_eq!(watcher.folders(), [PathBuf::from(ASSETS)]);
        assert!(watcher.folder_ids().contains_key(Path::new(ASSETS)));
        assert!(!watcher.folder_ids().contains_key(folder));
        assert!(!watcher.folder_ids().contains_key(&folder.join("Elsewhere")));
        drop(watcher);
        fs::remove_dir(root.join(folder)).unwrap();
    }
}
