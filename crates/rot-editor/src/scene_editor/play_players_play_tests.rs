//! P5B-242 end to end: editor Play of the net-session sample with Players
//! at 2. The editor's game hosts; one real `rot-player`, headless because
//! this is a test build, joins it on 127.0.0.1; each sees the other's
//! capsule. Stop ends the player. Needs a built player:
//! `ROT_PLAY_PLAYERS_PLAYER=target/debug/rot-player`.
use super::loading_screen_play_tests::Rig;
use super::*;
use crate::behavior_ui::PlayShortcut;
use rot_scene::component_scene::ComponentSession;
use std::time::{Duration, Instant};

fn step_until(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    what: &str,
    mut done: impl FnMut(&mut ComponentWorkspace) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        rig.until(editor, |_| true);
        if done(editor) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {}",
            editor.runtime.status
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn canvas_text(editor: &ComponentWorkspace, component: &str) -> String {
    editor
        .runtime
        .displayed_frame()
        .and_then(|frame| {
            frame
                .draw_frame
                .as_ref()?
                .ui()?
                .overrides
                .get(component)?
                .text
                .as_deref()
                .map(str::to_owned)
        })
        .unwrap_or_default()
}

// With Players at 1, Play is exactly as before: it runs, but nothing is
// cooked and no extra player is asked for or spawned.
#[test]
fn play_with_one_player_cooks_nothing_and_starts_no_player() {
    let project =
        crate::scene_editor::component_build::play_players_test::unassigned_net_session_copy();
    let root = project.path().canonicalize().unwrap();
    let path = root.join("session.scene.json");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(crate::workspace::Workspace::at_for_test(
        root.join("editor.json"),
    ));
    editor.workspace.set_play_players(&root, 1);
    let mut rig = Rig {
        ctx: egui::Context::default(),
        time: 0.0,
    };
    crate::editor_theme::configure(&rig.ctx);
    step_until(&mut rig, &mut editor, "assets", |editor| {
        !editor.assets_loading()
    });
    assert_eq!(editor.play_players_choice(), 1);

    // The Play button's own entry: the same queued Play the toolbar sends.
    editor.runtime.queue_shortcut(PlayShortcut::Play);
    step_until(&mut rig, &mut editor, "Play to run 30 ticks", |editor| {
        editor.runtime.in_play_mode()
            && editor
                .runtime
                .displayed_frame()
                .is_some_and(|frame| frame.tick >= 30)
    });
    let cache = root.join(crate::scene_editor::component_build::play_players::FOLDER);
    assert!(!cache.exists(), "{} was made", cache.display());
    assert_eq!(editor.extra_players.start_attempts, 0);
    assert_eq!(editor.extra_players.spawn_attempts, 0);
    assert!(editor.extra_players.running().is_empty());
    assert!(!editor.extra_players.cooking());

    editor.runtime.queue_shortcut(PlayShortcut::Play);
    step_until(&mut rig, &mut editor, "Stop", |editor| {
        !editor.runtime.in_play_mode()
    });
    assert!(!cache.exists(), "{} was made", cache.display());
    assert_eq!(editor.extra_players.start_attempts, 0);
    assert_eq!(editor.extra_players.spawn_attempts, 0);
}

#[test]
#[ignore = "set ROT_PLAY_PLAYERS_PLAYER to a rot-player built from this tree"]
fn play_with_two_players_hosts_in_the_editor_and_the_extra_player_joins() {
    assert!(
        std::env::var_os("ROT_PLAY_PLAYERS_PLAYER").is_some(),
        "set ROT_PLAY_PLAYERS_PLAYER"
    );
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let project =
        crate::scene_editor::component_build::play_players_test::unassigned_net_session_copy();
    let root = project.path().canonicalize().unwrap();
    // Start "auto" on a port the OS just handed out.
    let path = root.join("session.scene.json");
    let mut scene: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let objects = scene["scene"]["objects"].as_array_mut().unwrap();
    let session = objects.iter_mut().find(|o| o["id"] == "session").unwrap();
    let properties = &mut session["components"][0]["binding"]["properties"];
    properties["start"] = serde_json::json!({"type": "text", "value": "auto"});
    properties["port"] = serde_json::json!({"type": "number", "value": port});
    std::fs::write(&path, serde_json::to_vec_pretty(&scene).unwrap()).unwrap();

    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(crate::workspace::Workspace::at_for_test(
        root.join("editor.json"),
    ));
    editor.workspace.set_play_players(&root, 2);
    let mut rig = Rig {
        ctx: egui::Context::default(),
        time: 0.0,
    };
    crate::editor_theme::configure(&rig.ctx);
    step_until(&mut rig, &mut editor, "assets", |editor| {
        !editor.assets_loading()
    });
    assert_eq!(editor.play_players_choice(), 2);

    editor.runtime.queue_shortcut(PlayShortcut::Play);
    step_until(&mut rig, &mut editor, "player 2 to start", |editor| {
        editor.extra_players.running() == [2]
    });
    let pid = editor.extra_players.process_ids()[0];
    // The editor hosts and gives capsule 2 to the player that joined.
    step_until(&mut rig, &mut editor, "player 2 to join", |editor| {
        editor
            .runtime
            .displayed_frame()
            .and_then(|frame| frame.net_owners.as_ref()?.get("capsule-2").copied())
            == Some((2, false))
    });
    step_until(
        &mut rig,
        &mut editor,
        "both capsules in the editor",
        |editor| canvas_text(editor, "scores-text") == "Capsule 1: 0    Capsule 2: 0",
    );
    assert!(
        canvas_text(&editor, "status-text").starts_with("Hosting as peer 1.")
            && canvas_text(&editor, "status-text").ends_with("Others here: 1."),
        "{}",
        canvas_text(&editor, "status-text")
    );
    // The headless player runs its ticks, reports what it saw and exits;
    // the editor forgets it without an error.
    step_until(&mut rig, &mut editor, "player 2 to finish", |editor| {
        editor.extra_players.running().is_empty()
    });
    assert!(editor.runtime.in_play_mode(), "{}", editor.runtime.status);
    let folder = root.join(crate::scene_editor::component_build::play_players::FOLDER);
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(folder.join("player-2.json")).unwrap()).unwrap();
    assert_eq!(
        report["net_owners"]["capsule-2"],
        serde_json::json!({"peer": 2, "mine": true}),
        "{}",
        std::fs::read_to_string(folder.join("player-2.log")).unwrap_or_default()
    );
    assert_eq!(
        report["net_owners"]["capsule-1"],
        serde_json::json!({"peer": 1, "mine": false})
    );

    // Play again: the cooked folder is reused, a new player starts, and
    // Stop ends it.
    editor.runtime.queue_shortcut(PlayShortcut::Play);
    step_until(&mut rig, &mut editor, "Stop", |editor| {
        !editor.runtime.in_play_mode()
    });
    editor.runtime.queue_shortcut(PlayShortcut::Play);
    step_until(&mut rig, &mut editor, "player 2 to start again", |editor| {
        editor.extra_players.running() == [2]
    });
    assert!(editor.extra_players.last_cook.as_ref().unwrap().reused);
    let second = editor.extra_players.process_ids()[0];
    assert_ne!(second, pid);
    editor.runtime.queue_shortcut(PlayShortcut::Play);
    step_until(&mut rig, &mut editor, "Stop to end player 2", |editor| {
        editor.extra_players.running().is_empty() && !editor.runtime.in_play_mode()
    });
    #[cfg(target_os = "linux")]
    assert!(!std::path::Path::new(&format!("/proc/{second}")).exists());
}

// P5B-251: the Connection beside Players is kept for the project in the
// editor's own settings, reaches the editor's game when Play starts, and
// comes back after a restart. Extra players get it as flags (see
// `extra_players_get_the_connection_as_flags`).
#[test]
fn the_connection_reaches_the_editors_game_and_survives_a_restart() {
    use crate::play_connection::{Connection, Numbers};
    let project = crate::scene_editor::component_build::play_players_test::net_session_copy();
    let root = project.path().canonicalize().unwrap();
    let path = root.join("session.scene.json");
    let settings = root.join("editor.json");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(crate::workspace::Workspace::at_for_test(settings.clone()));
    editor.workspace.set_play_players(&root, 1);
    let mut rig = Rig {
        ctx: egui::Context::default(),
        time: 0.0,
    };
    crate::editor_theme::configure(&rig.ctx);
    step_until(&mut rig, &mut editor, "assets", |editor| {
        !editor.assets_loading()
    });
    assert_eq!(editor.play_connection_choice(), Connection::Good);
    assert_eq!(editor.runtime.net_conditions().0, None);

    // A preset, then Custom with its own numbers.
    editor
        .workspace
        .set_play_connection(&root, Connection::Poor);
    rig.until(&mut editor, |_| true);
    assert_eq!(
        editor.runtime.net_conditions().0,
        Connection::Poor.conditions()
    );
    let custom = Connection::Custom(Numbers {
        delay_ms: 90,
        jitter_ms: 15,
        stall_percent: 1.5,
        loss_percent: 2.0,
        reorder_percent: 1.0,
    });
    editor.workspace.set_play_connection(&root, custom);
    rig.until(&mut editor, |_| true);
    let conditions = editor.runtime.net_conditions().0.unwrap();
    assert_eq!(
        (
            conditions.delay_ms,
            conditions.jitter_ms,
            conditions.stall_percent,
            conditions.loss_percent,
            conditions.reorder_percent
        ),
        (90, 15, 1.5, 2.0, 1.0)
    );

    // Play hands it to the game's worker, which gives it to the session.
    editor.runtime.queue_shortcut(PlayShortcut::Play);
    step_until(&mut rig, &mut editor, "Play to run 10 ticks", |editor| {
        editor.runtime.in_play_mode()
            && editor
                .runtime
                .displayed_frame()
                .is_some_and(|frame| frame.tick >= 10)
    });
    assert_eq!(editor.runtime.net_conditions().1, Some(Some(conditions)));
    editor.runtime.queue_shortcut(PlayShortcut::Play);
    step_until(&mut rig, &mut editor, "Stop", |editor| {
        !editor.runtime.in_play_mode()
    });

    // A restart reads it back; the scene does not hold it.
    let reopened = crate::workspace::Workspace::at_for_test(settings);
    assert_eq!(reopened.play_connection(&root), custom);
    let scene = std::fs::read_to_string(&path).unwrap();
    assert!(!scene.contains("delay_ms") && !scene.contains("play_connection"));
}
