//! P5B-251: `rot-player --server` and the network test conditions, run as
//! real processes on 127.0.0.1 only. Every process a test starts is ended
//! by the test, also when it fails.
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use rot_scene::component_scene::ComponentScene;
use rot_scene::{Scene, Session, Transform};
use serde_json::{json, Value};

/// A package whose one object runs `script`.
fn package(root: &Path, id: &str, script: &str, development: bool) {
    fs::create_dir_all(root).unwrap();
    let scene = ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap()).unwrap();
    scene.save_new(root.join("scene.json")).unwrap();
    let path = root.join("scene.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    document["scene"]["script_files"] = json!({"flow": {
        "asset_id": "flow", "path": "flow.lua", "text": script
    }});
    document["scene"]["objects"] = json!([{
        "id":"controller", "name":"Controller", "enabled":true, "transform": Transform::default(),
        "components":[{"id":"script","enabled":true,"type":"script","binding":{
            "object_id":"controller","source_id":"flow","enabled":true,"properties":{}
        }}]
    }]);
    fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
    let mut descriptor = json!({
        "format": "rot-application", "version": 5, "title": id, "scene": "scene.json",
        "tick_nanos": 16_666_667_u64, "meshes": {}, "texture_roles": {}
    });
    if development {
        descriptor["development"] = json!(true);
    }
    fs::write(
        root.join("app.json"),
        serde_json::to_vec(&descriptor).unwrap(),
    )
    .unwrap();
}

/// A player with no display, no Vulkan driver and no sound server to
/// reach, and its saves in `home`.
fn player(app: &Path, home: &Path) -> Command {
    let runtime = home.join("runtime");
    fs::create_dir_all(&runtime).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rot-player"));
    command
        .arg("--creation")
        .arg(app)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("PULSE_SERVER")
        .env("VK_DRIVER_FILES", home.join("no-vulkan.json"))
        .env("VK_ICD_FILENAMES", home.join("no-vulkan.json"))
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("APPDATA", home.join("data"));
    command
}

/// Ends the process when dropped, whatever the test did.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Every line `child` writes to standard output, as it comes.
fn lines(child: &mut Child) -> mpsc::Receiver<String> {
    let stdout = child.stdout.take().unwrap();
    let (send, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if send.send(line).is_err() {
                break;
            }
        }
    });
    lines
}

/// Waits for a line that `wanted` picks, keeping every line seen.
fn wait_for(
    lines: &mpsc::Receiver<String>,
    seen: &mut Vec<String>,
    wanted: impl Fn(&str) -> bool,
) -> String {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(line) = seen.iter().find(|line| wanted(line)) {
            return line.clone();
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "timed out; output so far: {seen:#?}");
        match lines.recv_timeout(left) {
            Ok(line) => seen.push(line),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("the output ended; it was: {seen:#?}")
            }
        }
    }
}

/// The port in `[Server] Hosting on 127.0.0.1:PORT. Type stop ...`.
fn hosting_port(line: &str) -> u16 {
    let (address, _) = line
        .strip_prefix("[Server] Hosting on ")
        .and_then(|rest| rest.split_once(". "))
        .unwrap();
    address.rsplit(':').next().unwrap().parse().unwrap()
}

fn wait_exit(child: &mut Child) -> std::process::ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        assert!(Instant::now() < deadline, "the server did not stop");
        std::thread::sleep(Duration::from_millis(20));
    }
}

const SERVER_SCRIPT: &str = r#"local said = false
return {
  on_start = function(_, _, h)
    h.log("server " .. tostring(h.net.server))
    h.on("net_peer_joined", function(event, h) h.log("joined " .. event.peer) end)
  end,
  on_update = function(_, _, _, h)
    if not said and h.net.status() == "hosting" then
      said = true
      h.log("status hosting")
    end
  end,
}"#;

#[test]
fn a_server_hosts_with_no_window_logs_a_join_and_stops_when_asked() {
    let tmp_root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(tmp_root).unwrap();
    let directory = tempfile::tempdir_in(tmp_root).unwrap();
    let home = directory.path();
    package(&home.join("server"), "server-check", SERVER_SCRIPT, false);
    let mut server = player(&home.join("server/app.json"), home)
        .args(["--server", "--port", "0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let output = lines(&mut server);
    let stderr = server.stderr.take().unwrap();
    let errors = std::thread::spawn(move || std::io::read_to_string(stderr).unwrap_or_default());
    let mut server = Running(server);
    let mut seen = Vec::new();
    let hosting = wait_for(&output, &mut seen, |line| {
        line.starts_with("[Server] Hosting on 127.0.0.1:")
    });
    let port = hosting_port(&hosting);
    wait_for(&output, &mut seen, |line| line.ends_with("status hosting"));
    assert!(
        seen.iter().any(|line| line.ends_with("server true")),
        "{seen:#?}"
    );

    // It opened no window, GPU device or sound device: with no display a
    // window could not open at all, and no Vulkan, X11, Wayland or sound
    // library was ever loaded into it.
    #[cfg(target_os = "linux")]
    {
        let maps = fs::read_to_string(format!("/proc/{}/maps", server.0.id())).unwrap();
        for library in [
            "libvulkan",
            "libEGL",
            "libGLX",
            "libX11",
            "libxcb",
            "libwayland-client",
            "libxkbcommon",
            "libpipewire",
            "libpulse",
            "libjack",
            "libasound_module",
        ] {
            assert!(!maps.contains(library), "the server loaded {library}");
        }
        for fd in fs::read_dir(format!("/proc/{}/fd", server.0.id())).unwrap() {
            let target = fs::read_link(fd.unwrap().path()).unwrap_or_default();
            assert!(
                !target.starts_with("/dev/snd"),
                "the server opened {target:?}"
            );
            assert!(
                !target.starts_with("/dev/dri"),
                "the server opened {target:?}"
            );
        }
    }

    // A player with no window joins, plays three seconds and leaves.
    let joiner = format!(
        r#"return {{
  on_start = function(_, _, h)
    h.on("net_status", function(event, h) h.log("status " .. event.status) end)
    h.net.join("127.0.0.1", {port})
  end,
}}"#
    );
    package(&home.join("joiner"), "joiner-check", &joiner, false);
    let joined = player(&home.join("joiner/app.json"), home)
        .args(["--headless", "--ticks", "180", "--mute"])
        .args(["--play-player", "2", "--play-players", "2"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let joiner_log = String::from_utf8_lossy(&joined.stderr);
    assert!(joined.status.success(), "{joiner_log}");
    assert!(joiner_log.contains("status connected"), "{joiner_log}");
    wait_for(&output, &mut seen, |line| line == "[Server] Peer 2 joined.");
    wait_for(&output, &mut seen, |line| line == "[Server] Peer 2 left.");
    assert!(
        seen.iter().any(|line| line.ends_with("joined 2")),
        "{seen:#?}"
    );

    // Asked to stop on its input, it stops at once and closes its port.
    let mut input = server.0.stdin.take().unwrap();
    writeln!(input, "status").unwrap();
    writeln!(input, "stop").unwrap();
    let stopped = wait_exit(&mut server.0);
    assert!(stopped.success(), "{stopped:?}: {}", errors.join().unwrap());
    let last = wait_for(&output, &mut seen, |line| {
        line.starts_with("[Server] Stopped after ")
    });
    let ticks: u64 = last
        .trim_start_matches("[Server] Stopped after ")
        .trim_end_matches(" ticks.")
        .parse()
        .unwrap();
    assert!(ticks > 0, "{last}");
    assert!(seen
        .iter()
        .any(|line| line == "[Server] Type stop and press Enter to stop the server."));
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn test_conditions_need_a_development_build_and_say_they_are_on() {
    let tmp_root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(tmp_root).unwrap();
    let directory = tempfile::tempdir_in(tmp_root).unwrap();
    let home = directory.path();
    let run = |development: bool| {
        let folder = home.join(if development { "development" } else { "normal" });
        package(
            &folder,
            "conditions-check",
            "return { on_start = function() end }",
            development,
        );
        // The end of its input stops a server as soon as it is hosting.
        let child = player(&folder.join("app.json"), home)
            .args(["--server", "--port", "0", "--net-delay", "100"])
            .args(["--net-jitter", "20", "--net-stall", "1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut child = Running(child);
        let stdout = child.0.stdout.take().unwrap();
        let stderr = child.0.stderr.take().unwrap();
        let out = std::thread::spawn(move || std::io::read_to_string(stdout).unwrap());
        let err = std::thread::spawn(move || std::io::read_to_string(stderr).unwrap());
        let status = wait_exit(&mut child.0);
        (status, out.join().unwrap(), err.join().unwrap())
    };
    let (status, _, errors) = run(false);
    assert_eq!(status.code(), Some(2), "{errors}");
    assert!(
        errors.contains("--net-delay, --net-jitter and --net-stall need a Development Build"),
        "{errors}"
    );
    let (status, output, errors) = run(true);
    assert!(status.success(), "{errors}");
    assert!(
        errors.contains("[Net] Test conditions on: delay 100 ms, jitter 20 ms, stalls 1%"),
        "{errors}"
    );
    assert!(output.contains("[Server] Stopped after"), "{output}");
}
