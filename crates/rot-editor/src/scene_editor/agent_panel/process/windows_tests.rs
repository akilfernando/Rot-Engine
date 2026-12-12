use super::{windows, Output, Provider, MAX_FRAME};
use rot_support::platform::ipc::process_start;
use serde_json::{json, Value};
use std::fs;
use std::io::{self, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::thread;
use std::time::{Duration, Instant};

const MODE: &str = "ROT_WINDOWS_PROVIDER_FIXTURE_MODE";
const DIRECTORY: &str = "ROT_WINDOWS_PROVIDER_FIXTURE_DIR";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TEST_TIMEOUT: Duration = Duration::from_secs(10);
const FIXTURE_TIMEOUT: Duration = Duration::from_secs(30);
const TOOL: &str = "Rot · scene_inspect";
const REPLY: &str = "The fixture inspected the scene.";

fn fixture_command(mode: &str, directory: &Path) -> Command {
    let module = module_path!().split_once("::").unwrap().1;
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .arg("--exact")
        .arg(format!("{module}::provider_fixture"))
        .args(["--ignored", "--nocapture"])
        .env(MODE, mode)
        .env(DIRECTORY, directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn await_file(path: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !path.is_file() {
        assert!(Instant::now() < deadline, "fixture timed out: {path:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn record_process(directory: &Path, role: &str) {
    let pid = std::process::id();
    let start = process_start(pid).expect("fixture must be able to record its process identity");
    let staged = directory.join(format!("{role}.tmp"));
    fs::write(&staged, format!("{pid}\n{start}")).unwrap();
    fs::rename(staged, directory.join(role)).unwrap();
}

fn fixture_is_running(directory: &Path, role: &str) -> bool {
    let identity = fs::read_to_string(directory.join(role)).unwrap();
    let (pid, start) = identity.split_once('\n').unwrap();
    process_start(pid.parse().unwrap()).as_deref() == Some(start)
}

fn assert_reaped(directory: &Path, role: &str) {
    // Job termination initiates exit and pipe closure can precede the
    // process handle becoming signaled. The fixture otherwise lives for 30 s.
    let deadline = Instant::now() + Duration::from_secs(2);
    while fixture_is_running(directory, role) {
        assert!(
            Instant::now() < deadline,
            "fixture {role} survived job closure"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn emit(event: Value) {
    let mut output = io::stdout().lock();
    // The test harness can leave its status prefix on the current line.
    writeln!(output, "\n{event}").unwrap();
    output.flush().unwrap();
}

fn emit_reply() {
    emit(json!({"type": "item.completed", "item": {"type": "agent_message", "text": REPLY}}));
}

#[test]
#[ignore = "provider subprocess for native job and pipe tests"]
fn provider_fixture() {
    let Some(mode) = std::env::var_os(MODE) else {
        return;
    };
    let directory = PathBuf::from(std::env::var_os(DIRECTORY).unwrap());
    match mode.to_str().unwrap() {
        "stream" => {
            let mut prompt = String::new();
            io::stdin().read_to_string(&mut prompt).unwrap();
            fs::write(directory.join("prompt"), prompt).unwrap();
            // A reader that waits for stdout first will stall on this pipe.
            {
                let mut diagnostic = io::stderr().lock();
                diagnostic.write_all(&vec![b'z'; 256 * 1024]).unwrap();
                diagnostic.flush().unwrap();
            }
            emit(
                json!({"type":"item.started","item":{"type":"mcp_tool_call","server":"rot","tool":"scene_inspect"}}),
            );
            await_file(&directory.join("tool-read"), FIXTURE_TIMEOUT);
            emit_reply();
            await_file(&directory.join("reply-read"), FIXTURE_TIMEOUT);
        }
        mode @ ("leader-exits" | "stop") => {
            record_process(&directory, "leader");
            let descendant = fixture_command("descendant", &directory)
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .spawn()
                .unwrap();
            // Dropping Child closes the local handle while the process continues.
            drop(descendant);
            await_file(&directory.join("descendant"), FIXTURE_TIMEOUT);
            if mode == "stop" {
                // Consume one byte and leave the rest of the large prompt blocked.
                let mut first = [0];
                io::stdin().read_exact(&mut first).unwrap();
                assert_eq!(first, [b'p']);
                emit_reply();
                thread::sleep(FIXTURE_TIMEOUT);
            } else {
                emit_reply();
            }
        }
        "supervisor" => {
            let mut output = Output::new(Provider::Codex);
            let result = windows::supervise(
                fixture_command("stop", &directory),
                "p",
                &mut output,
                &AtomicBool::new(false),
                None,
                |output| {
                    if output.text == REPLY {
                        fs::write(directory.join("ready"), []).unwrap();
                    }
                },
            );
            panic!("fixture supervisor was expected to be terminated: {result:?}");
        }
        "descendant" => {
            record_process(&directory, "descendant");
            thread::sleep(FIXTURE_TIMEOUT);
            return;
        }
        "oversize" => {
            record_process(&directory, "leader");
            let mut output = io::stdout().lock();
            output.write_all(b"\n").unwrap();
            output.write_all(&vec![b'x'; MAX_FRAME + 1]).unwrap();
            output.flush().unwrap();
            thread::sleep(FIXTURE_TIMEOUT);
            return;
        }
        mode => panic!("unexpected provider fixture mode {mode:?}"),
    }
    emit(json!({"type": "turn.completed"}));
}

fn run_provider(
    mode: &str,
    directory: &Path,
    prompt: String,
    during: impl Fn(&AtomicBool, &Output) + Send + 'static,
) -> (Result<(), String>, String) {
    let command = fixture_command(mode, directory);
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let (send, receive) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        let mut output = Output::new(Provider::Codex);
        let result = windows::supervise(
            command,
            &prompt,
            &mut output,
            &worker_cancel,
            None,
            |output| {
                during(&worker_cancel, output);
            },
        );
        let _ = send.send((result, output.text));
    });
    let result = receive.recv_timeout(TEST_TIMEOUT);
    cancel.store(true, Ordering::Release);
    let result = result.expect("provider worker did not finish within the test deadline");
    worker.join().unwrap();
    result
}

#[test]
fn windows_agent_provider_delivers_prompt_and_streams_events() {
    let fixture = tempfile::tempdir().unwrap();
    let directory = fixture.path().to_owned();
    let prompt = "Move the light 2 units.\nCheck the café façade.";
    let (result, reply) =
        run_provider("stream", fixture.path(), prompt.into(), move |_, output| {
            if output.tool.as_deref() == Some(TOOL) {
                fs::write(directory.join("tool-read"), []).unwrap();
            }
            if output.text == REPLY {
                fs::write(directory.join("reply-read"), []).unwrap();
            }
        });
    assert_eq!(result, Ok(()));
    assert_eq!(reply, REPLY);
    assert_eq!(
        fs::read(fixture.path().join("prompt")).unwrap(),
        prompt.as_bytes()
    );
}

#[test]
fn windows_agent_provider_reaps_descendant_on_leader_exit() {
    for _ in 0..8 {
        let fixture = tempfile::tempdir().unwrap();
        let (result, reply) =
            run_provider("leader-exits", fixture.path(), String::new(), |_, _| {});
        assert_eq!(result, Ok(()));
        assert_eq!(reply, REPLY);
        assert_reaped(fixture.path(), "leader");
        assert_reaped(fixture.path(), "descendant");
    }
}

#[test]
fn windows_agent_provider_stops_with_blocked_input() {
    let fixture = tempfile::tempdir().unwrap();
    let (result, reply) = run_provider(
        "stop",
        fixture.path(),
        "p".repeat(1024 * 1024),
        |cancel, output| {
            if output.text == REPLY {
                cancel.store(true, Ordering::Release);
            }
        },
    );
    assert_eq!(result, Err("Stopped.".into()));
    assert_eq!(reply, REPLY);
    assert_reaped(fixture.path(), "leader");
    assert_reaped(fixture.path(), "descendant");
}

#[test]
fn windows_agent_provider_rejects_oversized_event() {
    let fixture = tempfile::tempdir().unwrap();
    let (result, reply) = run_provider("oversize", fixture.path(), String::new(), |_, _| {});
    assert_eq!(result, Err("The Agent returned an oversized event.".into()));
    assert!(reply.is_empty());
    assert_reaped(fixture.path(), "leader");
}

struct FixtureChild(Child);

impl FixtureChild {
    fn spawn(mode: &str, directory: &Path) -> Self {
        Self(
            fixture_command(mode, directory)
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }
}

impl Drop for FixtureChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn windows_agent_provider_job_closes_when_supervisor_is_terminated() {
    let fixture = tempfile::tempdir().unwrap();
    let sibling_directory = tempfile::tempdir().unwrap();
    let mut sibling = FixtureChild::spawn("descendant", sibling_directory.path());
    await_file(&sibling_directory.path().join("descendant"), TEST_TIMEOUT);
    let mut supervisor = FixtureChild::spawn("supervisor", fixture.path());
    await_file(&fixture.path().join("ready"), TEST_TIMEOUT);
    for role in ["leader", "descendant"] {
        assert!(
            fixture_is_running(fixture.path(), role),
            "fixture {role} never ran"
        );
    }
    assert!(supervisor.0.try_wait().unwrap().is_none());

    // Terminate the process that owns the job without running Rust destructors.
    supervisor.0.kill().unwrap();
    assert!(!supervisor.0.wait().unwrap().success());
    for role in ["leader", "descendant"] {
        assert_reaped(fixture.path(), role);
    }
    assert!(
        sibling.0.try_wait().unwrap().is_none(),
        "job closure killed a separate process"
    );
}
