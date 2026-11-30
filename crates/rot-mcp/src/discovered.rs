//! With no configuration, `rot-mcp` talks to the running editor it finds in
//! the discovery directory. The editor's approval step still decides access.
use super::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const NOT_RUNNING: &str = "Rot Engine is not running. Open the project in Rot Engine, or call project_connect with the project folder or scene file to start it.";

impl Adapter {
    pub(super) fn call_discovered(
        &mut self,
        directory: &Path,
        name: &str,
        arguments: &Value,
    ) -> Value {
        let cwd = std::env::current_dir().ok();
        match name {
            "project_list" => {
                let running = discovery::list(directory);
                let projects: Vec<_> = running
                    .iter()
                    .map(|editor| {
                        let mut entry = editor.describe();
                        entry["connected"] = json!(
                            self.pinned.as_ref() == Some(&editor.selection())
                                && self
                                    .client
                                    .as_ref()
                                    .is_some_and(|c| editor.matches_client(c) && c.available())
                        );
                        entry
                    })
                    .collect();
                json!({"ok":true,"result":{"projects":projects}})
            }
            "project_connect" => {
                let target = arguments["project"].as_str().unwrap_or("");
                let running = discovery::list(directory);
                let found = discovery::find(&running, target, cwd.as_deref());
                let editor = match found.as_slice() {
                    [one] => one.clone(),
                    [] => match launch(directory, target, cwd.as_deref()) {
                        Ok(editor) => editor,
                        Err(error) => return error,
                    },
                    several => return several_running("project_ambiguous", several),
                };
                if let Err(error) = self.select(&editor) {
                    return error;
                }
                let mut observed = self
                    .client
                    .as_mut()
                    .unwrap()
                    .call("scene_inspect", &json!({}));
                if observed["ok"] == true {
                    observed["result"]["editor"] = editor.describe();
                    observed["result"]["connection"] = self.binding.clone();
                }
                observed
            }
            "project_disconnect" => {
                if let Some(client) = &mut self.client {
                    client.disconnect();
                }
                self.client = None;
                self.pinned = None;
                self.binding = Value::Null;
                json!({"ok":true,"result":{"disconnected":true}})
            }
            _ => {
                if let Some(binding) = arguments.get("connection") {
                    if binding != &self.binding {
                        return domain_error("connection_changed", "That connection is no longer current. Call project_connect again, or leave out connection.");
                    }
                }
                if let Err(error) = self.reach(directory, cwd.as_deref()) {
                    return error;
                }
                let mut native = arguments.clone();
                native.as_object_mut().unwrap().remove("connection");
                self.client.as_mut().unwrap().call(name, &native)
            }
        }
    }

    /// Keep the current editor connection, or find the editor to use.
    fn reach(&mut self, directory: &Path, cwd: Option<&Path>) -> Result<(), Value> {
        if self.client.as_ref().is_some_and(|c| c.available()) {
            return Ok(());
        }
        // After a dropped connection the editor listens again within a frame
        // or two; wait briefly for it rather than failing the call.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match self.reach_once(directory, cwd) {
                Err(error)
                    if error["error"]["code"] == "bridge_unavailable"
                        && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
                result => return result,
            }
        }
    }

    fn reach_once(&mut self, directory: &Path, cwd: Option<&Path>) -> Result<(), Value> {
        let running = discovery::list(directory);
        if let Some(pinned) = &self.pinned {
            if let Some(editor) = running.iter().find(|editor| editor.selection() == *pinned) {
                return self.select(editor);
            }
            self.client = None;
            if running.iter().any(|editor| editor.pid == pinned.pid()) {
                return Err(domain_error("connection_changed", "The selected editor or document changed. Call project_connect to choose the active document."));
            }
            if pinned.is_alive() {
                return Err(bridge_unavailable());
            }
            return Err(domain_error("editor_closed", "The Rot Engine editor this app was connected to has closed. Call project_connect to choose another."));
        }
        match discovery::choose(running, cwd) {
            discovery::Choice::One(editor) => self.select(&editor),
            discovery::Choice::None => Err(domain_error("rot_not_running", NOT_RUNNING)),
            discovery::Choice::Several(several) => {
                Err(several_running("editor_choice_required", &several))
            }
        }
    }

    fn select(&mut self, editor: &discovery::Running) -> Result<(), Value> {
        let selection = editor.selection();
        if self.pinned.as_ref() != Some(&selection) {
            self.client = None;
            self.pinned = Some(selection);
            self.binding = json!({"project_id":editor.pid.to_string(),"epoch":connection::unpredictable().map_err(|_| bridge_unavailable())?});
        }
        let current = self
            .client
            .as_ref()
            .is_some_and(|client| editor.matches_client(client) && client.available());
        if !current {
            let mut client = editor.open_client().map_err(|_| bridge_unavailable())?;
            // Name the app and present its token, so an app the creator
            // allowed always connects without asking again.
            let name = self.client_name.clone().unwrap_or_else(|| "AI app".into());
            match trust::Store::token_for(&trust::path(), &name) {
                Ok(token) => client.identify(json!({"name":name,"token":token})),
                Err(error) => eprintln!("rot-mcp: cannot read trusted AI apps: {error}"),
            }
            self.client = Some(client);
        }
        Ok(())
    }
}

fn bridge_unavailable() -> Value {
    domain_error(
        "bridge_unavailable",
        "Rot Engine is still opening or another AI app is connected to it. Try again shortly.",
    )
}

fn several_running(code: &str, several: &[discovery::Running]) -> Value {
    let mut error = domain_error(code, "Several Rot Engine editors are open. Call project_connect with one of these project names, paths or IDs.");
    error["error"]["projects"] = several.iter().map(discovery::Running::describe).collect();
    error
}

/// The scene file for a path: the file itself, or a project folder's
/// `scene.json`, or its only `*.scene.json`.
fn scene_file(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let main = path.join("scene.json");
    if main.is_file() {
        return Some(main);
    }
    let mut scenes = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(".scene.json"))
        });
    let only = scenes.next()?;
    scenes.next().is_none().then_some(only)
}

fn detach_child(command: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
}

/// Start the editor on a scene and wait until it can be found.
fn launch(directory: &Path, target: &str, cwd: Option<&Path>) -> Result<discovery::Running, Value> {
    let path = Path::new(target);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.map(|c| c.join(path)).unwrap_or_default()
    };
    let Some(scene) = path
        .canonicalize()
        .ok()
        .and_then(|p| scene_file(&p))
        .and_then(|scene| scene.canonicalize().ok())
    else {
        return Err(domain_error("project_not_found", &format!("No open Rot Engine project matches \"{target}\", and it is not a scene file or a project folder with one scene. Call project_list to see open projects.")));
    };
    let editor_name = format!("rot-editor{}", std::env::consts::EXE_SUFFIX);
    let installed_editor = std::env::current_exe()
        .ok()
        .filter(|exe| exe.is_absolute())
        .map(|exe| exe.with_file_name(&editor_name))
        .filter(|exe| exe.is_file());
    #[cfg(windows)]
    let editor = installed_editor.ok_or_else(|| {
        domain_error(
            "editor_start_failed",
            "The installed Rot Engine editor was not found next to rot-mcp.exe.",
        )
    })?;
    #[cfg(not(windows))]
    let editor = installed_editor.unwrap_or_else(|| PathBuf::from(&editor_name));
    let mut command = std::process::Command::new(editor);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("ROT_MCP_") {
            command.env_remove(key);
        }
    }
    command
        .arg("--scene")
        .arg(&scene)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    detach_child(&mut command);
    let mut child = command.spawn().map_err(|e| {
        domain_error(
            "editor_start_failed",
            &format!("Could not start Rot Engine: {e}"),
        )
    })?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(editor) = discovery::list(directory).into_iter().find(|editor| {
            editor.pid == child.id() && editor.scene.as_deref() == Some(scene.as_path())
        }) {
            std::thread::spawn(move || child.wait());
            return Ok(editor);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(domain_error(
                "editor_start_failed",
                &format!(
                    "Rot Engine exited while opening {} ({status}).",
                    scene.display()
                ),
            ));
        }
        if Instant::now() >= deadline {
            std::thread::spawn(move || child.wait());
            return Err(domain_error(
                "editor_start_failed",
                "Rot Engine is still starting. Try again in a moment.",
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions, Permissions};
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    fn advertise(
        directory: &Path,
        project: &str,
        generation: &str,
    ) -> (std::os::unix::net::UnixListener, PathBuf) {
        let record = directory.join(format!("{}.json", std::process::id()));
        let socket = connection::socket_path(&record);
        let listener = connection::bind_socket(&socket).unwrap();
        fs::set_permissions(&socket, Permissions::from_mode(0o600)).unwrap();
        let mut locator =
            connection::Locator::capture(&socket, "editor-incarnation".into(), generation.into())
                .unwrap();
        locator.started = discovery::process_start(std::process::id());
        locator.project = Some(directory.join(project));
        locator.scene = Some(directory.join(project).join("scene.json"));
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&record)
            .unwrap()
            .write_all(&serde_json::to_vec(&locator).unwrap())
            .unwrap();
        (listener, record)
    }

    #[test]
    fn same_process_relisten_preserves_selection_but_new_document_requires_explicit_connect() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let directory = root.join("rot");
        discovery::prepare(&directory).unwrap();
        let (listener, record) = advertise(&directory, "Project", "first");
        let original = discovery::list(&directory).pop().unwrap();
        // Hold the old record open so a replacement cannot reuse its inode.
        let _record_pin = fs::File::open(&record).unwrap();
        drop(listener);
        fs::remove_file(connection::socket_path(&record)).unwrap();
        fs::remove_file(&record).unwrap();
        let (listener, _) = advertise(&directory, "Project", "first");
        let relistened = discovery::list(&directory).pop().unwrap();
        assert_eq!(original.selection(), relistened.selection());
        assert!(original.open_client().is_err());
        assert!(relistened.open_client().is_ok());
        drop(listener);
        fs::remove_file(connection::socket_path(&record)).unwrap();
        fs::remove_file(&record).unwrap();
        // Opening another scene session at the same path is still a new document.
        let (_listener, _) = advertise(&directory, "Project", "second");
        let mut adapter = Adapter {
            pinned: Some(original.selection()),
            ..Adapter::default()
        };
        for _ in 0..2 {
            let error = adapter.reach_once(&directory, None).unwrap_err();
            assert_eq!(error["error"]["code"], "connection_changed");
            assert_eq!(adapter.pinned.as_ref(), Some(&original.selection()));
            assert!(adapter.client.is_none());
        }
    }

    #[test]
    fn closed_editor_stays_pinned_even_when_only_another_editor_is_running() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let directory = root.join("rot");
        discovery::prepare(&directory).unwrap();
        let (_listener, record) = advertise(&directory, "Other", "second");
        let mut old_editor = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let mut old_locator: connection::Locator =
            serde_json::from_slice(&fs::read(record).unwrap()).unwrap();
        old_locator.pid = old_editor.id();
        old_locator.started = discovery::process_start(old_editor.id());
        old_locator.project = Some(root.join("First"));
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(directory.join(format!("{}.json", old_editor.id())))
            .unwrap()
            .write_all(&serde_json::to_vec(&old_locator).unwrap())
            .unwrap();
        let old = discovery::list(&directory)
            .into_iter()
            .find(|editor| editor.pid == old_editor.id())
            .unwrap()
            .selection();
        old_editor.kill().unwrap();
        old_editor.wait().unwrap();
        let mut adapter = Adapter {
            pinned: Some(old.clone()),
            ..Adapter::default()
        };
        for _ in 0..2 {
            let error = adapter.reach_once(&directory, None).unwrap_err();
            assert_eq!(error["error"]["code"], "editor_closed");
            assert_eq!(adapter.pinned.as_ref(), Some(&old));
            assert!(adapter.client.is_none());
        }
    }
}
