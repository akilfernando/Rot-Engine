use super::*;
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};

const PANEL: &str = "rot-panel-codex-0123456789abcdef01234567";
const DENIED_PANEL: &str = "rot-panel-codex-89abcdef0123456789abcdef";
const EXTERNAL: &str = "Button Counter external test";
const TIMEOUT: Duration = Duration::from_secs(10);
const ADAPTER_ENV: &str = "ROT_AGENT_PANEL_SMOKE_MCP";

fn in_disposable_profile(test: &str, exercise: impl FnOnce()) {
    const CHILD: &str = "ROT_WINDOWS_PANEL_TEST_CHILD";
    if std::env::var_os(CHILD).is_some_and(|name| name == test) {
        exercise();
        return;
    }

    // Set LOCALAPPDATA only in the fixture child. Other tests may be looking
    // up their own profile on another thread.
    let profile = tempfile::Builder::new()
        .prefix("rot-panel-binding-")
        .tempdir_in(std::env::var_os("LOCALAPPDATA").unwrap())
        .unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--include-ignored", "--nocapture"])
        .env(CHILD, test)
        .env("LOCALAPPDATA", profile.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(profile.path().join("Rot-Discovery").is_dir());
    assert!(!profile
        .path()
        .join("Rot-Trust")
        .join("ai-apps.json")
        .exists());
    print!("{}", String::from_utf8_lossy(&output.stdout));
}

fn wait_until<T>(mut condition: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(value) = condition() {
            return value;
        }
        assert!(Instant::now() < deadline, "Windows panel fixture timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn fixture_scene(directory: &Path, name: &str) -> PathBuf {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/button-counter")
        .join(name);
    let fixture = directory.join(name);
    std::fs::copy(sample, &fixture).unwrap();
    fixture
}

fn start(scene: &Path, incarnation: &str) -> Bridge {
    Bridge::start_discoverable_with_consent(
        egui::Context::default(),
        incarnation.into(),
        connection::unpredictable().unwrap(),
        &crate::discovery::directory(),
        Some(scene),
        Some(crate::trust::path()),
        Arc::default(),
    )
    .unwrap()
}

fn client(bridge: &Bridge, name: &str, token: &str) -> connection::Client {
    let mut client = connection::Client::open(bridge.locator_path()).unwrap();
    client.identify(json!({"name": name, "token": token}));
    client
}

fn pending(bridge: &Bridge, name: &str) -> PeerInfo {
    wait_until(|| {
        bridge
            .pending_peer(true)
            .filter(|(peer, _)| peer.app.as_deref() == Some(name))
            .map(|(peer, _)| peer)
    })
}

fn approve_once(bridge: &Bridge, peer: &PeerInfo, remember: bool) {
    bridge.approve_named(&peer.key, remember).unwrap().unwrap();
    let authority = bridge.peer_for(&peer.key).unwrap();
    assert!(!authority.state.lock().unwrap().remembered);
}

fn dispatch_scene_inspect(bridge: &mut Bridge, scene: &Path) -> String {
    assert_eq!(
        bridge.wait_for_request(Instant::now() + TIMEOUT).as_deref(),
        Some("scene_inspect")
    );
    let fixture: Value = serde_json::from_slice(&std::fs::read(scene).unwrap()).unwrap();
    let scene_id = fixture["scene"]["id"].as_str().unwrap().to_owned();
    assert!(bridge.dispatch_request(|_, operation, arguments, lease| {
        assert_eq!(operation, "scene_inspect");
        assert_eq!(arguments, json!({}));
        assert!(lease.run_immediate(|| json!({"ok":true,"result":{"scene_id":scene_id}})));
    }));
    scene_id
}

fn read_scene(
    bridge: &mut Bridge,
    mut client: connection::Client,
    scene: &Path,
) -> connection::Client {
    let call = std::thread::spawn(move || {
        let reply = client.call("scene_inspect", &json!({}));
        (client, reply)
    });
    let scene_id = dispatch_scene_inspect(bridge, scene);
    let (client, reply) = call.join().unwrap();
    assert_eq!(reply, json!({"ok":true,"result":{"scene_id":scene_id}}));
    client
}

fn retire(bridge: &mut Bridge) {
    bridge.disconnect();
    wait_until(|| bridge.poll_retired().then_some(()));
    assert!(!bridge.locator_path().exists());
}

#[test]
fn windows_editor_owned_panel_lifecycle() {
    in_disposable_profile(
        "bridge::panel_windows_tests::windows_editor_owned_panel_lifecycle",
        || {
            let directory = tempfile::tempdir().unwrap();
            let scene = fixture_scene(directory.path(), "counter.scene.json");
            let mut bridge = start(&scene, &connection::unpredictable().unwrap());

            let external_token = connection::unpredictable().unwrap();
            let mut external = client(&bridge, EXTERNAL, &external_token);
            assert!(!external.poll_approval().unwrap());
            approve_once(&bridge, &pending(&bridge, EXTERNAL), false);
            assert!(external.poll_approval().unwrap());

            let token = connection::unpredictable().unwrap();
            let binding = bridge
                .begin_panel_turn(PANEL.into(), token.clone())
                .unwrap();
            assert!(bridge
                .begin_panel_turn(DENIED_PANEL.into(), token.clone())
                .is_none());
            let wrong = connection::unpredictable().unwrap();
            assert!(client(&bridge, PANEL, &wrong).poll_approval().is_err());
            assert!(bridge.pending_peer(true).is_none());

            let mut panel = client(&bridge, PANEL, &token);
            assert_eq!(panel.binding(), binding);
            assert!(!panel.poll_approval().unwrap());
            assert!(bridge.waiting().is_none());
            let peer = pending(&bridge, PANEL);
            // The backend must reject persistent approval even if asked for it.
            approve_once(&bridge, &peer, true);
            assert!(panel.poll_approval().unwrap());
            let mut panel = read_scene(&mut bridge, panel, &scene);

            let edit = std::thread::spawn(move || {
                panel.call(
                    "scene_transform",
                    &json!({"object_id":"marker","transform":{"translation":[1.0,0.0,0.0]}}),
                )
            });
            assert_eq!(
                bridge.wait_for_request(Instant::now() + TIMEOUT).as_deref(),
                Some("scene_transform")
            );
            bridge.end_panel_turn(PANEL);
            assert!(!bridge
                .peer_for(&peer.key)
                .is_some_and(|peer| peer.authorized()));
            bridge.dispatch_request(|_, _, _, lease| {
                assert!(!lease.run_immediate(|| panic!("stopped panel committed a queued edit")));
            });
            assert_eq!(edit.join().unwrap()["ok"], false);
            assert!(client(&bridge, PANEL, &token).poll_approval().is_err());
            drop(read_scene(&mut bridge, external, &scene));

            let denied_token = connection::unpredictable().unwrap();
            assert_eq!(
                bridge.begin_panel_turn(DENIED_PANEL.into(), denied_token.clone()),
                Some(binding)
            );
            let mut denied = client(&bridge, DENIED_PANEL, &denied_token);
            assert!(!denied.poll_approval().unwrap());
            let peer = pending(&bridge, DENIED_PANEL);
            assert!(bridge.deny_peer(&peer.key));
            assert!(denied.poll_approval().is_err());
            assert!(bridge.approve_named(&peer.key, false).is_none());
            assert!(client(&bridge, DENIED_PANEL, &denied_token)
                .poll_approval()
                .is_err());
            assert!(bridge.pending_peer(true).is_none());
            assert!(bridge.waiting().is_none());
            retire(&mut bridge);

            println!(
                "Windows named pipe passed one-time consent, Deny, Stop and independent peer read."
            );
        },
    );
}

struct Adapter {
    child: Child,
    output: Option<JoinHandle<Vec<u8>>>,
}

impl Adapter {
    fn start(binary: &Path, locator: &Path, binding: &Value, token: &str) -> Self {
        let mut child = Command::new(binary)
            .args(["--panel", PANEL])
            .env("ROT_MCP_LOCATOR", locator)
            .env("ROT_MCP_PANEL_BINDING", binding.to_string())
            .env("ROT_MCP_PANEL_TOKEN", token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let output = std::thread::spawn(move || {
            let mut output = Vec::new();
            stdout.take(64 * 1024).read_to_end(&mut output).unwrap();
            output
        });
        let mut adapter = Self {
            child,
            output: Some(output),
        };
        let mut stdin = adapter.child.stdin.take().unwrap();
        for request in [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"Rot hosted panel test","version":"1"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"project_list","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"scene_inspect","arguments":{}}}),
        ] {
            writeln!(stdin, "{request}").unwrap();
        }
        adapter
    }

    fn read(mut self) -> Value {
        let status = wait_until(|| self.child.try_wait().unwrap());
        assert!(status.success(), "stock rot-mcp exited with {status}");
        let bytes = self.output.take().unwrap().join().unwrap();
        assert!(bytes.len() < 64 * 1024, "unexpectedly large rot-mcp output");
        let replies: Vec<Value> = String::from_utf8(bytes)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(replies.len(), 3, "{replies:?}");
        assert_eq!(replies[0]["id"], 1);
        assert!(replies[0]["result"]["serverInfo"].is_object());
        assert_eq!(replies[1]["id"], 2);
        assert_eq!(
            replies[1]["result"]["structuredContent"]["error"]["code"], "locator_mode",
            "panel rediscovery must be refused"
        );
        assert_eq!(replies[2]["id"], 3);
        replies[2]["result"]["structuredContent"].clone()
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(output) = self.output.take() {
            let _ = output.join();
        }
    }
}

#[test]
#[ignore = "requires the built stock rot-mcp.exe in ROT_AGENT_PANEL_SMOKE_MCP"]
fn windows_editor_owned_panel_stock_adapter() {
    in_disposable_profile(
        "bridge::panel_windows_tests::windows_editor_owned_panel_stock_adapter",
        || {
            let binary = PathBuf::from(std::env::var_os(ADAPTER_ENV).expect(ADAPTER_ENV));
            assert!(binary.is_absolute() && binary.is_file());
            let directory = tempfile::tempdir().unwrap();
            let counter = fixture_scene(directory.path(), "counter.scene.json");
            let tally = fixture_scene(directory.path(), "tally.scene.json");
            let incarnation = connection::unpredictable().unwrap();
            let mut first = start(&counter, &incarnation);

            let token = connection::unpredictable().unwrap();
            let binding = first.begin_panel_turn(PANEL.into(), token.clone()).unwrap();
            let locator = first.locator_path();
            let adapter = Adapter::start(&binary, &locator, &binding, &token);
            let peer = pending(&first, PANEL);
            assert!(first.waiting().is_none());
            assert!(first.approved_peers().is_empty());
            approve_once(&first, &peer, true);
            assert_eq!(
                dispatch_scene_inspect(&mut first, &counter),
                "button-counter"
            );
            assert_eq!(
                adapter.read(),
                json!({"ok":true,"result":{"scene_id":"button-counter"}})
            );
            retire(&mut first);

            let mut second = start(&tally, &incarnation);
            let replacement = second.locator_path();
            let new_binding = second
                .begin_panel_turn(PANEL.into(), token.clone())
                .unwrap();
            assert_ne!(locator, replacement);
            assert_ne!(binding, new_binding);
            assert_eq!(
                Adapter::start(&binary, &replacement, &binding, &token).read()["error"]["code"],
                "bridge_unavailable"
            );
            assert!(
                !second.has_peers(),
                "stale adapter reached the replacement pipe"
            );
            assert!(second.waiting().is_none());

            let adapter = Adapter::start(&binary, &replacement, &new_binding, &token);
            let peer = pending(&second, PANEL);
            assert!(second.waiting().is_none());
            approve_once(&second, &peer, false);
            assert_eq!(
                dispatch_scene_inspect(&mut second, &tally),
                "button-counter-tally"
            );
            assert_eq!(
                adapter.read(),
                json!({"ok":true,"result":{"scene_id":"button-counter-tally"}})
            );
            retire(&mut second);

            println!("Stock Windows panel adapter required fresh approval and refused the retired binding.");
        },
    );
}
