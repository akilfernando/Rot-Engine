//! P5B-242: extra players end on Stop, on a restart and on a failed start;
//! one that exits by itself is forgotten; none outlives its test. The
//! children here are this test binary running `stand_in_player`, so these
//! tests need no `rot-player` build and never open a window.
use super::*;
use std::time::{Duration, Instant};

const STAND_IN: &str = "ROT_EXTRA_PLAYER_STAND_IN";

/// A child that lives `seconds`, then exits.
fn stand_in(seconds: u64) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "scene_editor::extra_players::tests::stand_in_player",
            "--ignored",
            "--quiet",
        ])
        .env(STAND_IN, seconds.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
#[ignore = "a stand-in child process for the extra player tests"]
fn stand_in_player() {
    if let Some(seconds) = std::env::var(STAND_IN)
        .ok()
        .and_then(|value| value.parse().ok())
    {
        std::thread::sleep(Duration::from_secs(seconds));
    }
}

/// Whether a process the tests started still exists. Windows has no
/// `/proc`; there the reaped `Child` handles are the evidence.
fn alive(pid: u32) -> bool {
    cfg!(target_os = "linux") && Path::new(&format!("/proc/{pid}")).exists()
}

fn until(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn launch(player: PathBuf) -> Launch {
    Launch {
        player,
        players: 3,
        mute: false,
        window: Window::Native,
        conditions: None,
    }
}

#[test]
fn a_test_build_never_starts_a_windowed_or_audible_player() {
    assert!(matches!(Window::for_desktop(), Window::Headless { .. }));
    let descriptor = Path::new("project/.rot-cache/play-players/game/app.json");
    let command = command(&launch("rot-player".into()), descriptor, 2);
    let args: Vec<_> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(args.contains(&"--headless".into()), "{args:?}");
    assert!(args.contains(&"--mute".into()), "{args:?}");
    assert!(!args.contains(&"--title-suffix".into()), "{args:?}");
    let at = |flag: &str| args.iter().position(|arg| arg == flag).unwrap() + 1;
    assert_eq!(args[at("--play-player")], "2");
    assert_eq!(args[at("--play-players")], "3");
    assert_eq!(args[at("--creation")], descriptor.to_string_lossy());
    assert!(
        !args.iter().any(|arg| arg.starts_with("--net-")),
        "{args:?}"
    );
}

// P5B-251: the Connection beside Players reaches each extra player as the
// player's own flags.
#[test]
fn extra_players_get_the_connection_as_flags() {
    let mut slow = launch("rot-player".into());
    slow.conditions = crate::play_connection::Connection::Slow.conditions();
    let descriptor = Path::new("project/.rot-cache/play-players/game/app.json");
    let args: Vec<_> = command(&slow, descriptor, 3)
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let at = |flag: &str| args.iter().position(|arg| arg == flag).unwrap() + 1;
    assert_eq!(
        [
            &args[at("--net-delay")],
            &args[at("--net-jitter")],
            &args[at("--net-stall")],
            &args[at("--net-loss")],
            &args[at("--net-reorder")]
        ],
        ["120", "40", "0.5", "0.5", "0.5"]
    );
    assert_eq!(args[at("--play-player")], "3");
}

#[test]
fn stop_ends_the_players_and_one_that_exits_is_forgotten() {
    let mut players = ExtraPlayers::default();
    players.adopt(2, stand_in(120));
    players.adopt(3, stand_in(0));
    players.adopt(4, stand_in(120));
    let ids = players.process_ids();
    // Player 3 exits by itself: it is forgotten, with no error.
    until(|| {
        assert_eq!(players.update(true), None);
        players.running() == [2, 4]
    });
    assert!(alive(ids[0]) || !cfg!(target_os = "linux"));
    // Stop.
    assert_eq!(players.update(false), None);
    assert!(players.running().is_empty());
    for id in ids {
        assert!(!alive(id), "process {id} outlived Stop");
    }
}

#[test]
fn a_restart_or_a_failed_start_ends_the_players() {
    let project = super::super::component_build::play_players_test::net_session_copy();
    let root = project.path().canonicalize().unwrap();
    let directory = crate::scene_editor::project_startup::ProjectDirectory::capture(&root).unwrap();
    let (assets, _) = rot_assets::AssetStore::open_project(&root).unwrap();
    let session =
        rot_scene::component_scene::ComponentSession::open(root.join("session.scene.json"))
            .unwrap();
    let cook =
        || PlayCook::capture(&directory, &session, "session.scene.json", Some(&assets)).unwrap();

    let mut players = ExtraPlayers::default();
    players.adopt(2, stand_in(120));
    players.adopt(3, stand_in(120));
    let ids = players.process_ids();
    // Play restarts: the old players end before the new cook starts.
    let missing = root.join("no-such-player");
    players
        .start(cook(), launch(missing.clone()), || {})
        .unwrap();
    assert!(players.running().is_empty());
    for id in &ids {
        assert!(!alive(*id), "process {id} outlived the restart");
    }
    // The cook finishes, and the player cannot start: Play fails to start,
    // with the reason, and nothing is left running.
    let mut failure = None;
    until(|| {
        failure = players.update(true);
        failure.is_some()
    });
    let failure = failure.unwrap();
    assert!(failure.starts_with("Couldn't start Player 2."), "{failure}");
    assert!(failure.contains("no-such-player"), "{failure}");
    assert!(players.running().is_empty() && !players.cooking());

    // Play stops while the cook runs: nothing starts afterwards.
    players.start(cook(), launch(missing), || {}).unwrap();
    assert!(players.cooking());
    assert_eq!(players.update(false), None);
    assert!(!players.cooking() && players.running().is_empty());
}
