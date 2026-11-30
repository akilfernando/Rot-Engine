//! Finding running editors through private, per-user locator records.
#[cfg(any(unix, windows))]
use crate::connection;
use crate::connection::Locator;
#[cfg(any(unix, windows))]
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `$XDG_RUNTIME_DIR/rot`. Some AI apps start MCP servers with a trimmed
/// environment, so without the variable `/run/user/<uid>` is used when it
/// exists, else a private folder in the system temporary directory.
pub fn directory() -> PathBuf {
    #[cfg(windows)]
    return std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Rot-Discovery");
    #[cfg(not(windows))]
    crate::platform::dirs::runtime_dir("rot")
}

#[cfg(windows)]
pub(crate) fn open_directory(
    requested: &Path,
    create: bool,
) -> io::Result<crate::platform::ipc::PrivateDir> {
    use crate::platform::ipc::PrivateDir;
    let expected = directory();
    if create && requested != expected {
        return Err(io::Error::other("unexpected Windows discovery directory"));
    }
    let opened = if create {
        PrivateDir::open_or_create("Rot-Discovery")?
    } else {
        PrivateDir::open("Rot-Discovery")?
    };
    if requested != expected && requested != opened.path() {
        return Err(io::Error::other("unexpected Windows discovery directory"));
    }
    Ok(opened)
}

/// Create the directory owner-only, or check that an existing one is ours.
pub fn prepare(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        crate::platform::ipc::create_private_dir(directory)
    }
    #[cfg(windows)]
    return open_directory(directory, true).map(drop);
    #[cfg(not(any(unix, windows)))]
    {
        let _ = directory;
        Err(crate::platform::ipc::unsupported())
    }
}

/// Start time of a live process, used to tell a reused process ID apart.
pub fn process_start(pid: u32) -> Option<String> {
    crate::platform::ipc::process_start(pid)
}

/// One running editor, as read from its record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    pub project: Option<PathBuf>,
    pub scene: Option<PathBuf>,
    pub record: PathBuf,
    locator: Box<Locator>,
    #[cfg(any(unix, windows))]
    stamp: connection::LocatorFile,
}
/// A chosen editor and document across fresh listeners for the same scene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pid: u32,
    started: Option<String>,
    incarnation: String,
    generation: String,
    project: Option<PathBuf>,
    scene: Option<PathBuf>,
}

impl Selection {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn is_alive(&self) -> bool {
        self.started.is_some() && process_start(self.pid) == self.started
    }
}

impl Running {
    #[cfg(any(unix, windows))]
    fn from_locator(record: PathBuf, locator: Locator, stamp: connection::LocatorFile) -> Self {
        Self {
            pid: locator.pid,
            project: locator.project.clone(),
            scene: locator.scene.clone(),
            record,
            locator: Box::new(locator),
            stamp,
        }
    }

    pub fn matches_client(&self, client: &crate::connection::Client) -> bool {
        #[cfg(any(unix, windows))]
        return client.matches_file(self.stamp) && client.matches_locator(&self.locator);
        #[cfg(not(any(unix, windows)))]
        client.matches_locator(&self.locator)
    }

    pub fn open_client(&self) -> io::Result<crate::connection::Client> {
        let client = crate::connection::Client::open(self.record.clone())?;
        if !self.matches_client(&client) {
            return Err(io::Error::other(
                "discovery record changed during selection",
            ));
        }
        Ok(client)
    }

    pub fn selection(&self) -> Selection {
        let locator = &self.locator;
        Selection {
            pid: locator.pid,
            started: locator.started.clone(),
            incarnation: locator.incarnation.clone(),
            generation: locator.generation.clone(),
            project: locator.project.clone(),
            scene: locator.scene.clone(),
        }
    }

    /// The project folder's name, or "Untitled" for an unsaved scene.
    pub fn name(&self) -> String {
        self.project
            .as_ref()
            .and_then(|p| p.file_name())
            .map_or_else(|| "Untitled".into(), |n| n.to_string_lossy().into_owned())
    }
    pub fn describe(&self) -> serde_json::Value {
        serde_json::json!({"id":self.pid.to_string(),"name":self.name(),"project":self.project,"scene":self.scene})
    }
}

/// Running editors, oldest process ID first. Records of editors that have
/// exited are removed.
#[cfg(unix)]
pub fn list(directory: &Path) -> Vec<Running> {
    if crate::platform::ipc::check_private_dir_writable_only_by_owner(directory).is_err() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut running = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(pid) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".json"))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok((locator, stamp)) = connection::read_unix_record(&path) else {
            continue;
        };
        if locator.pid != pid {
            continue;
        }
        let alive = locator.started.is_some() && process_start(pid) == locator.started;
        if !alive {
            if connection::read_unix_record(&path).is_ok_and(|current| current == (locator, stamp))
            {
                let _ = fs::remove_file(connection::socket_path(&path));
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        running.push(Running::from_locator(path, locator, stamp));
    }
    running.sort_by_key(|r| r.pid);
    running
}

#[cfg(windows)]
pub fn list(directory: &Path) -> Vec<Running> {
    let Ok(directory) = open_directory(directory, false) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(directory.path()) else {
        return Vec::new();
    };
    let mut running = Vec::new();
    for entry in entries.flatten() {
        let filename = entry.file_name();
        let Some(name) = filename.to_str().filter(|s| {
            s.ends_with(".json") && s.as_bytes().first().is_some_and(u8::is_ascii_digit)
        }) else {
            continue;
        };
        let Ok((locator, stamp)) = connection::read_windows_locator(&directory, name) else {
            continue;
        };
        use crate::platform::ipc::{process_identity, ProcessIdentity};
        let Some(started) = locator.started.as_deref() else {
            continue;
        };
        match process_identity(locator.pid, started) {
            ProcessIdentity::Current => {
                running.push(Running::from_locator(entry.path(), locator, stamp));
            }
            ProcessIdentity::Stale => {
                let _ = directory.remove_if_same(name, stamp);
            }
            // A failed query may mean an editor is live at a different integrity level.
            ProcessIdentity::Unknown => {}
        }
    }
    running.sort_by(|a, b| a.pid.cmp(&b.pid).then_with(|| a.record.cmp(&b.record)));
    running
}

#[cfg(not(any(unix, windows)))]
pub fn list(_directory: &Path) -> Vec<Running> {
    Vec::new()
}

pub enum Choice {
    One(Running),
    None,
    Several(Vec<Running>),
}

/// The editor whose project folder contains `cwd` (the innermost one), else
/// the only editor running.
pub fn choose(running: Vec<Running>, cwd: Option<&Path>) -> Choice {
    if let Some(cwd) = cwd.and_then(|cwd| cwd.canonicalize().ok()) {
        let mut containing: Vec<_> = running
            .iter()
            .filter(|r| r.project.as_ref().is_some_and(|p| cwd.starts_with(p)))
            .collect();
        if let Some(depth) = containing
            .iter()
            .filter_map(|r| r.project.as_ref().map(|p| p.components().count()))
            .max()
        {
            containing.retain(|r| {
                r.project
                    .as_ref()
                    .is_some_and(|p| p.components().count() == depth)
            });
            return match containing.as_slice() {
                [one] => Choice::One((*one).clone()),
                _ => Choice::Several(containing.into_iter().cloned().collect()),
            };
        }
    }
    match running.len() {
        0 => Choice::None,
        1 => Choice::One(running.into_iter().next().unwrap()),
        _ => Choice::Several(running),
    }
}

/// Editors matching a process ID, a project or scene path, or a project
/// folder name.
pub fn find(running: &[Running], target: &str, cwd: Option<&Path>) -> Vec<Running> {
    if let Ok(pid) = target.parse::<u32>() {
        return running.iter().filter(|r| r.pid == pid).cloned().collect();
    }
    let path = Path::new(target);
    let absolute = match (path.is_absolute(), cwd) {
        (true, _) => Some(path.to_path_buf()),
        (false, Some(cwd)) => Some(cwd.join(path)),
        _ => None,
    }
    .and_then(|p| p.canonicalize().ok());
    if let Some(absolute) = absolute {
        if absolute.is_file() {
            return running
                .iter()
                .filter(|editor| editor.scene.as_deref() == Some(absolute.as_path()))
                .cloned()
                .collect();
        }
        if absolute.is_dir() {
            let found: Vec<_> = running
                .iter()
                .filter(|editor| {
                    editor
                        .project
                        .as_ref()
                        .is_some_and(|project| absolute.starts_with(project))
                })
                .cloned()
                .collect();
            if !found.is_empty() {
                return found;
            }
        }
    }
    running
        .iter()
        .filter(|r| r.project.is_some() && r.name() == target)
        .cloned()
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    fn record(directory: &Path, pid: u32, started: Option<String>, project: &Path) {
        let mut locator: Locator = serde_json::from_value(serde_json::json!({
            "wire":connection::WIRE,"incarnation":"i","generation":"g","connection":"c",
            "pid":pid,"uid":crate::platform::ipc::current_uid(),
            "directory_dev":0,"directory_ino":0,"socket_dev":0,"socket_ino":0}))
        .unwrap();
        locator.project = Some(project.to_path_buf());
        locator.scene = Some(project.join("main.scene.json"));
        locator.started = started;
        let path = directory.join(format!("{pid}.json"));
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap()
            .write_all(&serde_json::to_vec(&locator).unwrap())
            .unwrap();
        fs::write(connection::socket_path(&path), "").unwrap();
    }

    #[test]
    fn explicit_scene_path_does_not_select_a_sibling_scene() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap();
        let directory = root.join("rot");
        prepare(&directory).unwrap();
        let project = root.join("Project");
        fs::create_dir(&project).unwrap();
        let open = project.join("main.scene.json");
        let other = project.join("other.scene.json");
        fs::write(&open, "{}").unwrap();
        fs::write(&other, "{}").unwrap();
        let pid = std::process::id();
        record(&directory, pid, process_start(pid), &project);

        let running = list(&directory);
        assert_eq!(find(&running, open.to_str().unwrap(), None).len(), 1);
        assert!(find(&running, other.to_str().unwrap(), None).is_empty());
        assert_eq!(find(&running, project.to_str().unwrap(), None).len(), 1);
    }

    #[test]
    fn two_editors_and_a_dead_record() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap();
        let directory = root.join("rot");
        prepare(&directory).unwrap();
        let (one, two) = (root.join("One"), root.join("Two"));
        fs::create_dir_all(one.join("Levels")).unwrap();
        fs::create_dir_all(&two).unwrap();
        let mut sleepers: Vec<_> = (0..2)
            .map(|_| {
                std::process::Command::new("sleep")
                    .arg("30")
                    .spawn()
                    .unwrap()
            })
            .collect();
        let mut dead = std::process::Command::new("true").spawn().unwrap();
        let dead_pid = dead.id();
        dead.wait().unwrap();
        for (child, project) in sleepers.iter().zip([&one, &two]) {
            record(&directory, child.id(), process_start(child.id()), project);
        }
        record(&directory, dead_pid, Some("1".into()), &one);
        // A live process whose start time differs is a reused process ID.
        record(&directory, std::process::id(), Some("0".into()), &two);

        let running = list(&directory);
        assert_eq!(running.len(), 2, "{running:?}");
        assert!(!directory.join(format!("{dead_pid}.json")).exists());
        assert!(!directory.join(format!("{dead_pid}.sock")).exists());
        assert!(!directory
            .join(format!("{}.json", std::process::id()))
            .exists());

        let inside = one.join("Levels");
        match choose(running.clone(), Some(&inside)) {
            Choice::One(r) => assert_eq!(r.project.as_deref(), Some(one.as_path())),
            _ => panic!("the editor containing the working directory"),
        }
        assert!(matches!(
            choose(running.clone(), Some(&root)),
            Choice::Several(ref s) if s.len() == 2
        ));
        assert_eq!(
            find(&running, "Two", None)[0].project.as_deref(),
            Some(two.as_path())
        );
        let mut same_root = running.clone();
        same_root[0].project = Some(one.clone());
        same_root[1].project = Some(one.clone());
        assert!(matches!(
            choose(same_root, Some(&inside)),
            Choice::Several(ref choices) if choices.len() == 2
        ));
        assert!(find(&running, "Three", Some(&root)).is_empty());
        assert_eq!(
            find(&running, ".", Some(&inside))[0].project.as_deref(),
            Some(one.as_path())
        );
        let pid = running[1].pid.to_string();
        assert_eq!(find(&running, &pid, None)[0].pid, running[1].pid);

        for sleeper in &mut sleepers {
            sleeper.kill().unwrap();
            sleeper.wait().unwrap();
        }
        assert!(list(&directory).is_empty());
        assert!(matches!(choose(Vec::new(), None), Choice::None));
    }
}
