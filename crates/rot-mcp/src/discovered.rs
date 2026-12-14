//! With no configuration, `rot-mcp` talks to the running editor it finds in
//! the discovery directory. The editor's approval step still decides access.
use super::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const NOT_RUNNING: &str = if cfg!(any(target_os = "linux", windows)) {
    "No Rot Engine project is available through MCP. Use project_connect to open an existing project, or call project_new_request through rot_tools to show New Project for the creator."
} else {
    "No Rot Engine project is available through MCP. Open a project in Rot Engine, or call project_connect with its project folder or scene file."
};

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
                let mut result = json!({"ok":true,"result":{"projects":projects}});
                if cfg!(any(target_os = "linux", windows)) && projects.is_empty() {
                    result["result"]["new_project"] = json!({
                        "tool": "rot_tools", "arguments": {"action":"call", "name":project_start::NAME,
                            "arguments":{"action":"open"}}
                    });
                }
                result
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
                let reused_stream = match self.select(&editor) {
                    Ok(reused_stream) => reused_stream,
                    Err(error) => return error,
                };
                let mut observed = self.call_selected("scene_inspect", &json!({}));
                // An explicit connect can discover EOF before any ordinary call
                // did. Open a new stream to this exact selection once.
                if reused_stream && self.client.is_none() {
                    if let Err(error) = self.select(&editor) {
                        return error;
                    }
                    observed = self.call_selected("scene_inspect", &json!({}));
                }
                if observed["ok"] == true {
                    observed["result"]["editor"] = editor.describe();
                    observed["result"]["connection"] = self.binding.clone();
                }
                observed
            }
            "project_disconnect" => {
                if arguments
                    .get("connection")
                    .is_some_and(|binding| binding != &self.binding)
                {
                    return connection_changed();
                }
                let unconfirmed = self
                    .client
                    .take()
                    .is_some_and(|mut client| client.disconnect().is_err());
                self.disconnected = true;
                self.binding = Value::Null;
                if unconfirmed {
                    return domain_error(
                        "disconnect_unconfirmed",
                        "The adapter closed its local connection. The editor did not confirm that it will ask for fresh approval. Call project_connect to reconnect.",
                    );
                }
                json!({"ok":true,"result":{"disconnected":true}})
            }
            _ => {
                if let Some(binding) = arguments.get("connection") {
                    if binding != &self.binding {
                        return connection_changed();
                    }
                }
                if let Err(error) = self.reach(directory, cwd.as_deref()) {
                    return error;
                }
                let mut native = arguments.clone();
                native.as_object_mut().unwrap().remove("connection");
                self.call_selected(name, &native)
            }
        }
    }

    fn call_selected(&mut self, name: &str, arguments: &Value) -> Value {
        let client = self.client.as_mut().expect("selected editor");
        let result = client.call(name, arguments);
        if result["error"]["code"] == "bridge_unavailable" && !client.available() {
            self.client = None;
            self.binding = Value::Null;
        }
        result
    }

    /// Lazy selection is only for adapters that have never selected or disconnected.
    fn reach(&mut self, directory: &Path, cwd: Option<&Path>) -> Result<(), Value> {
        if self
            .client
            .as_ref()
            .is_some_and(|client| client.available())
        {
            return Ok(());
        }
        self.client = None;
        self.binding = Value::Null;
        if self.disconnected {
            return Err(project_disconnected());
        }
        let running = discovery::list(directory);
        if let Some(pinned) = &self.pinned {
            if !pinned.is_alive() {
                return Err(domain_error("editor_closed", "The Rot Engine editor this app was connected to has closed. Call project_connect to choose another."));
            }
            if running
                .iter()
                .any(|editor| editor.pid == pinned.pid() && editor.selection() != *pinned)
            {
                return Err(connection_changed());
            }
            return Err(project_disconnected());
        }
        match discovery::choose(running, cwd) {
            discovery::Choice::One(editor) => self.select(&editor).map(|_| ()),
            discovery::Choice::None => Err(domain_error("rot_not_running", NOT_RUNNING)),
            discovery::Choice::Several(several) => {
                Err(several_running("editor_choice_required", &several))
            }
        }
    }

    /// Returns whether the existing stream was reused.
    fn select(&mut self, editor: &discovery::Running) -> Result<bool, Value> {
        let selection = editor.selection();
        let current = self.pinned.as_ref() == Some(&selection)
            && self
                .client
                .as_ref()
                .is_some_and(|client| editor.matches_client(client) && client.available());
        if current {
            return Ok(true);
        }

        self.client = None;
        self.binding = Value::Null;
        self.pinned = Some(selection);
        self.disconnected = false;
        let mut client = editor.open_client().map_err(|_| bridge_unavailable())?;
        let epoch = connection::unpredictable().map_err(|_| bridge_unavailable())?;
        // Name the app and present its token so the editor can apply remembered trust.
        let name = self.client_name.clone().unwrap_or_else(|| "AI app".into());
        match trust::Store::token_for(&trust::path(), &name) {
            Ok(token) => client.identify(json!({"name":name,"token":token})),
            Err(error) => eprintln!("rot-mcp: cannot read trusted AI apps: {error}"),
        }
        self.binding = json!({"project_id":editor.pid.to_string(),"epoch":epoch});
        self.client = Some(client);
        Ok(false)
    }
}

fn connection_changed() -> Value {
    domain_error(
        "connection_changed",
        "The selected connection changed. Call project_connect to choose the active document.",
    )
}

fn project_disconnected() -> Value {
    domain_error(
        "project_disconnected",
        "The selected connection is disconnected. Call project_connect to reconnect.",
    )
}

fn bridge_unavailable() -> Value {
    domain_error(
        "bridge_unavailable",
        "The selected editor connection is unavailable. Call project_connect to try again.",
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

pub(super) fn installed_editor() -> Option<PathBuf> {
    let editor_name = format!("rot-editor{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .filter(|exe| exe.is_absolute())
        .map(|exe| exe.with_file_name(&editor_name))
        .filter(|exe| exe.is_file())
}

pub(super) fn editor_command(editor: PathBuf) -> std::process::Command {
    let mut command = std::process::Command::new(editor);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("ROT_MCP_") {
            command.env_remove(key);
        }
    }
    command
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    detach_child(&mut command);
    command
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
    let installed_editor = installed_editor();
    #[cfg(windows)]
    let editor = installed_editor.ok_or_else(|| {
        domain_error(
            "editor_start_failed",
            "The installed Rot Engine editor was not found next to rot-mcp.exe.",
        )
    })?;
    #[cfg(not(windows))]
    let editor = installed_editor
        .unwrap_or_else(|| PathBuf::from(format!("rot-editor{}", std::env::consts::EXE_SUFFIX)));
    let mut command = editor_command(editor);
    command
        .arg("--scene")
        .arg(&scene)
        .stdout(std::process::Stdio::null());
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
    fn same_process_relisten_preserves_the_retired_selection_until_explicit_connect() {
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

        let mut adapter = Adapter::default();
        adapter.select(&relistened).unwrap();
        let old_binding = adapter.binding.clone();
        assert_eq!(
            adapter.call_discovered(
                &directory,
                "project_disconnect",
                &json!({"connection":{"project_id":"other","epoch":"old"}})
            )["error"]["code"],
            "connection_changed"
        );
        assert_eq!(adapter.binding, old_binding);
        assert_eq!(
            adapter.call_discovered(
                &directory,
                "project_disconnect",
                &json!({"connection":old_binding})
            )["ok"],
            true
        );
        assert_eq!(
            adapter.reach(&directory, None).unwrap_err()["error"]["code"],
            "project_disconnected"
        );
        assert_eq!(adapter.pinned.as_ref(), Some(&original.selection()));
        adapter.select(&relistened).unwrap();
        assert_ne!(adapter.binding, old_binding);
        assert!(adapter.reach(&directory, None).is_ok());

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
            let error = adapter.reach(&directory, None).unwrap_err();
            assert_eq!(error["error"]["code"], "connection_changed");
            assert_eq!(adapter.pinned.as_ref(), Some(&original.selection()));
            assert!(adapter.client.is_none());
        }
    }

    #[test]
    fn explicit_disconnect_uses_only_the_selected_stream_and_retires_it_without_retry() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().canonicalize().unwrap().join("rot");
        discovery::prepare(&directory).unwrap();
        let (listener, record) = advertise(&directory, "Project", "first");
        let pinned = discovery::list(&directory).pop().unwrap().selection();
        for acknowledge in [true, false] {
            let binding = json!({"project_id":"test","epoch":"a".repeat(64)});
            let mut adapter = Adapter {
                client: Some(connection::Client::open(record.clone()).unwrap()),
                pinned: Some(pinned.clone()),
                binding: binding.clone(),
                ..Adapter::default()
            };
            std::thread::scope(|scope| {
                let server = scope.spawn(|| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut framing = connection::Framing::default();
                    let mut next_frame = |stream: &mut _| {
                        let deadline = Instant::now() + Duration::from_secs(3);
                        loop {
                            assert!(Instant::now() < deadline, "frame did not arrive");
                            if let Some(value) = framing.poll(stream).unwrap() {
                                break value;
                            }
                        }
                    };
                    let hello = next_frame(&mut stream);
                    let binding = &hello["binding"];
                    connection::send(
                        &mut stream,
                        &json!({"state":"approval_required","binding":binding}),
                    )
                    .unwrap();
                    assert_eq!(next_frame(&mut stream)["bind"], hello["hello"]);
                    connection::send(&mut stream, &json!({"state":"approval_required"})).unwrap();
                    assert_eq!(
                        next_frame(&mut stream),
                        json!({"wire":connection::WIRE,"binding":binding,"disconnect":hello["hello"]})
                    );
                    if acknowledge {
                        connection::send(&mut stream, &json!({"disconnected":true})).unwrap();
                    }
                });
                assert_eq!(
                    adapter.call_discovered(&directory, "scene_inspect", &json!({}))["error"]
                        ["code"],
                    "approval_required"
                );
                let result = adapter.call_discovered(
                    &directory,
                    "project_disconnect",
                    &json!({"connection":binding}),
                );
                if acknowledge {
                    assert_eq!(result["result"]["disconnected"], true);
                } else {
                    assert_eq!(result["error"]["code"], "disconnect_unconfirmed");
                }
                server.join().unwrap();
            });
            assert!(adapter.binding.is_null());
            assert_eq!(adapter.pinned.as_ref(), Some(&pinned));
            assert_eq!(
                adapter.call_discovered(&directory, "scene_inspect", &json!({}))["error"]["code"],
                "project_disconnected"
            );
            assert_eq!(
                adapter.call_discovered(&directory, "project_disconnect", &json!({}))["result"]
                    ["disconnected"],
                true
            );
        }
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn review_requests_route_with_the_selected_envelope_and_strip_it_from_wire_arguments() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().canonicalize().unwrap().join("rot");
        discovery::prepare(&directory).unwrap();
        let (listener, record) = advertise(&directory, "Project", "first");
        listener.set_nonblocking(true).unwrap();
        let binding = json!({"project_id":"chosen","epoch":"a".repeat(64)});
        let mut adapter = Adapter {
            client: Some(connection::Client::open(record).unwrap()),
            discovery: Some(directory),
            binding: binding.clone(),
            ..Adapter::default()
        };
        let mut server = crate::tests::ready();
        let mut invoke = |name, arguments| {
            let rpc = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"rot_tools","arguments":{"action":"call","name":name,"arguments":arguments}}});
            server
                .handle(&serde_json::to_vec(&rpc).unwrap(), |name, args| {
                    adapter.call(name, args)
                })
                .unwrap()["result"]["structuredContent"]
                .clone()
        };
        let inspect = "creation_build_request_inspect";
        let stale = json!({"project_id":"chosen","epoch":"b".repeat(64)});
        assert_eq!(
            invoke(inspect, json!({"request_id":17,"connection":stale}))["error"]["code"],
            "connection_changed"
        );
        let calls = [
            (
                build_request_tools::REQUEST,
                json!({"expected_session_token":"session","expected_revision":"1","expected_asset_revision":"0"}),
                json!({"request_id":17}),
            ),
            (inspect, json!({"request_id":17}), json!({"request_id":17})),
            (
                project_scene_tools::OPEN_REQUEST,
                json!({"file":"Second Room.scene.json","expected_listing":"a1".repeat(32),"expected_session_token":"session","expected_revision":"1"}),
                json!({"file":"Second Room.scene.json","status":"awaiting_creator"}),
            ),
            (
                project_scene_tools::CREATE_REQUEST,
                json!({"name":"Landing","expected_session_token":"session","expected_revision":"1"}),
                json!({"name":"Landing","file":"Landing.scene.json","status":"awaiting_creator"}),
            ),
        ];
        std::thread::scope(|scope| {
            let peer = scope.spawn(|| {
                let deadline = Instant::now() + Duration::from_secs(3);
                let mut stream = loop {
                    assert!(Instant::now() < deadline, "adapter did not connect");
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("{error}"),
                    }
                };
                let mut framing = connection::Framing::default();
                let mut next_frame = |stream: &mut _| {
                    let deadline = Instant::now() + Duration::from_secs(3);
                    loop {
                        assert!(Instant::now() < deadline, "frame did not arrive");
                        if let Some(value) = framing.poll(stream).unwrap() {
                            break value;
                        }
                    }
                };
                let hello = next_frame(&mut stream);
                let binding = &hello["binding"];
                connection::send(
                    &mut stream,
                    &json!({"state":"approval_required","binding":binding}),
                )
                .unwrap();
                assert_eq!(next_frame(&mut stream)["bind"], hello["hello"]);
                connection::send(
                    &mut stream,
                    &json!({"capability":"test-capability","binding":binding}),
                )
                .unwrap();
                for (method, args, result) in &calls {
                    let request = next_frame(&mut stream);
                    assert_eq!(request["operation"], *method);
                    assert_eq!(&request["arguments"], args);
                    connection::send(&mut stream, &json!({"ok":true,"result":result})).unwrap();
                }
            });
            for (method, args, result) in &calls {
                let mut routed = args.clone();
                routed["connection"] = binding.clone();
                assert_eq!(&invoke(*method, routed)["result"], result);
            }
            peer.join().unwrap();
        });
    }

    #[test]
    fn uncertain_write_retires_transport_without_reconnecting_to_the_same_editor() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().canonicalize().unwrap().join("rot");
        discovery::prepare(&directory).unwrap();
        let (listener, _) = advertise(&directory, "Project", "first");
        let mut adapter = Adapter::default();
        std::thread::scope(|scope| {
            let server = scope.spawn(|| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut framing = connection::Framing::default();
                let mut next_frame = |stream: &mut _| {
                    let deadline = Instant::now() + Duration::from_secs(2);
                    loop {
                        assert!(Instant::now() < deadline, "frame did not arrive");
                        if let Some(value) = framing.poll(stream).unwrap() {
                            break value;
                        }
                    }
                };
                let hello = next_frame(&mut stream);
                let binding = &hello["binding"];
                connection::send(
                    &mut stream,
                    &json!({"state":"approval_required","binding":binding}),
                )
                .unwrap();
                assert_eq!(next_frame(&mut stream)["bind"], hello["hello"]);
                connection::send(
                    &mut stream,
                    &json!({"capability":"test-capability","binding":binding}),
                )
                .unwrap();
                assert_eq!(next_frame(&mut stream)["operation"], "scene_transform");
                // The request reached the editor, but its outcome is unknown.
            });
            assert_eq!(
                adapter.call_discovered(&directory, "scene_transform", &json!({}))["error"]["code"],
                "bridge_unavailable"
            );
            server.join().unwrap();
        });
        assert_eq!(
            adapter.call_discovered(&directory, "scene_inspect", &json!({}))["error"]["code"],
            "project_disconnected"
        );
        assert!(adapter.client.is_none());
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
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
            let error = adapter.reach(&directory, None).unwrap_err();
            assert_eq!(error["error"]["code"], "editor_closed");
            assert_eq!(adapter.pinned.as_ref(), Some(&old));
            assert!(adapter.client.is_none());
        }
    }
}
