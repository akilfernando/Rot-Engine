//! `rot-player --server`: the start scene hosts a session with no window,
//! no GPU and no sound device, ticking in real time until it is told to
//! stop. A line `stop` on standard input, or the end of the input, stops
//! it; so does the game quitting. Like `--headless`, it never creates the
//! native host, which is what opens the window, the GPU device and the
//! sound device. It keeps nothing that grows with the run.
use rot_app::Runtime;
use rot_player::player::PlayerApp;
use std::io::BufRead;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The port a server hosts on unless `--port` says otherwise.
pub const DEFAULT_PORT: u16 = 7777;
/// The address a server listens on unless `--address` says otherwise:
/// this computer only.
pub const DEFAULT_ADDRESS: &str = "127.0.0.1";
/// A server that falls this far behind, as when the computer slept, ticks
/// on from now rather than catching up all at once.
const MAX_BEHIND: Duration = Duration::from_secs(1);

/// Reads standard input on a thread of its own; sends once `stop` is
/// typed or the input ends.
fn stop_requests() -> mpsc::Receiver<()> {
    let (send, stop) = mpsc::channel();
    // If the thread cannot start, the dropped sender stops the server at
    // once, which is reported like any stop.
    let _ = std::thread::Builder::new()
        .name("rot-server-input".into())
        .spawn(move || {
            let stdin = std::io::stdin();
            for line in stdin.lock().lines() {
                let Ok(line) = line else { break };
                if line.trim().eq_ignore_ascii_case("stop") {
                    break;
                }
                if !line.trim().is_empty() {
                    println!("[Server] Type stop and press Enter to stop the server.");
                }
            }
            let _ = send.send(());
        });
    stop
}

/// Hosts and ticks `app` until it is stopped. An error ends the run with
/// exit code 2, as other player errors do.
pub fn run(app: PlayerApp, dt: Duration, address: &str, port: u16) -> Result<(), String> {
    let mut runtime = Runtime::new(app, dt)?;
    runtime.reset()?;
    let port = runtime.app_mut().host_server(address, port)?;
    println!("[Server] Hosting on {address}:{port}. Type stop and press Enter to stop.");
    let stop = stop_requests();
    let mut due = Instant::now();
    let mut ticks: u64 = 0;
    loop {
        match stop.recv_timeout(due.saturating_duration_since(Instant::now())) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if runtime.app().quit_requested() {
            println!("[Server] The game quit.");
            break;
        }
        runtime.step()?;
        ticks += 1;
        if let Some(reason) = runtime.app().server_session_ended() {
            return Err(format!(
                "The server's session ended after {ticks} ticks: {reason}"
            ));
        }
        due += dt;
        let now = Instant::now();
        if now > due + MAX_BEHIND {
            due = now;
        }
    }
    // Dropping the game closes every connection: each peer hears that the
    // host closed the session.
    drop(runtime);
    println!("[Server] Stopped after {ticks} ticks.");
    Ok(())
}
