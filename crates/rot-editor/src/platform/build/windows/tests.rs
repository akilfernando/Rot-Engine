//! Exercise handoff and Run independently of the editor's progress callbacks.
use super::*;
use std::fs;

fn prepare(parent: &Path) -> Staging {
    let mut stage = Staging::new(parent, parent).unwrap();
    stage
        .write(stage.path.join(APPLICATION), b"player")
        .unwrap();
    let scenes = stage.path.join("scenes/second");
    stage.mkdir_all(&scenes).unwrap();
    stage.write(scenes.join("app.json"), b"scene").unwrap();
    stage
}

#[test]
fn windows_folder_build_reclaims_only_unchanged_files_after_a_move() {
    for kind in ["added", "replaced", "rewritten", "moved"] {
        let area = tempfile::tempdir().unwrap();
        let parent = area.path().canonicalize().unwrap();
        let mut stage = prepare(&parent);
        let destination = parent.join("Game");
        let child = destination.join("scenes/second/app.json");
        let outside = parent.join("Moved");
        let extra = destination.join("extra");
        let result = stage.transfer(&destination, true, |stage| {
            let path = stage.path();
            assert_eq!(path, destination);
            assert!(fs::rename(path, parent.join("wrong")).is_err());
            match kind {
                "added" => fs::write(&extra, b"extra").unwrap(),
                "rewritten" => fs::write(&child, b"other").unwrap(),
                "replaced" => {
                    // Keep the old file live so a fresh copy cannot reuse its ID.
                    fs::rename(&child, &outside).unwrap();
                    fs::write(&child, b"scene").unwrap();
                }
                _ => {
                    fs::rename(path.join("scenes"), &outside).unwrap();
                    fs::create_dir_all(child.parent().unwrap()).unwrap();
                    fs::write(&child, b"other").unwrap();
                }
            }
        });
        assert!(result.is_err(), "accepted {kind}");
        let message = stage.discard().unwrap_err().to_string();
        assert!(message.contains(&*destination.to_string_lossy()));
        drop(stage);
        assert!(!destination.join(APPLICATION).exists());
        match kind {
            "added" => {
                assert_eq!(fs::read(extra).unwrap(), b"extra");
                assert!(!destination.join("scenes").exists());
            }
            "replaced" => {
                assert_eq!(fs::read(child).unwrap(), b"scene");
                assert_eq!(fs::read(outside).unwrap(), b"scene");
            }
            "rewritten" => assert_eq!(fs::read(child).unwrap(), b"other"),
            _ => {
                assert_eq!(fs::read(child).unwrap(), b"other");
                assert_eq!(fs::read(outside.join("second/app.json")).unwrap(), b"scene");
            }
        }
    }
}

#[test]
fn windows_folder_build_reopens_after_closing_children_on_both_rename_outcomes() {
    let area = tempfile::tempdir().unwrap();
    let parent = area.path().canonicalize().unwrap();
    let destination = parent.join("Game");
    for occupied in [true, false] {
        let mut stage = prepare(&parent);
        let start = stage.path.clone();
        if occupied {
            fs::write(&destination, b"winner").unwrap();
            assert!(stage
                .transfer(&destination, true, |_| panic!("overwrote a winner"))
                .is_err());
            stage.discard().unwrap();
            drop(stage);
            assert_eq!(fs::read(&destination).unwrap(), b"winner");
            fs::remove_file(&destination).unwrap();
        } else {
            let finished = stage.transfer(&destination, true, |_| {}).unwrap();
            drop(stage);
            assert!(finished.matches(&destination));
            assert_eq!(
                fs::read(destination.join("scenes/second/app.json")).unwrap(),
                b"scene"
            );
        }
        assert!(!start.exists());
    }
}

#[test]
fn windows_folder_build_run_rejects_changed_bytes_replacements_and_extra_files() {
    let area = tempfile::tempdir().unwrap();
    let parent = area.path().canonicalize().unwrap();
    let target = parent.join("Game");
    let app = target.join(APPLICATION);
    let mut stage = prepare(&parent);
    let finished = stage.publish(&target).unwrap();
    drop(stage);
    {
        let _pins = finished.for_run(&app, &AtomicBool::new(false)).unwrap();
        assert!(fs::rename(&target, parent.join("move")).is_err());
        assert!(fs::rename(&app, parent.join("move.exe")).is_err());
        assert!(fs::write(&app, b"other!").is_err());
        assert!(fs::write(target.join("scenes/second/app.json"), b"other").is_err());
    }
    fs::write(target.join("extra.dll"), b"extra").unwrap();
    assert!(finished.for_run(&app, &AtomicBool::new(false)).is_err());
    fs::remove_file(target.join("extra.dll")).unwrap();
    fs::write(&app, b"other!").unwrap();
    assert!(finished.for_run(&app, &AtomicBool::new(false)).is_err());
    fs::write(&app, b"player").unwrap();
    assert!(finished.for_run(&app, &AtomicBool::new(false)).is_ok());
    fs::rename(&app, parent.join("other.exe")).unwrap();
    fs::write(&app, b"player").unwrap();
    assert!(finished.for_run(&app, &AtomicBool::new(false)).is_err());
    fs::rename(&target, parent.join("moved")).unwrap();
    fs::create_dir(&target).unwrap();
    fs::write(&app, b"player").unwrap();
    assert!(finished.for_run(&app, &AtomicBool::new(false)).is_err());
    assert_eq!(fs::read(&app).unwrap(), b"player");
}

#[test]
fn windows_folder_build_cleans_its_canonical_output_when_an_alias_changes() {
    let area = tempfile::tempdir().unwrap();
    let parent = area.path().canonicalize().unwrap();
    let other = parent.join("Elsewhere");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("keep"), b"other").unwrap();
    let destination = parent.join("Game");
    let mut stage = prepare(&parent);
    let result = stage.transfer(&destination, true, |stage| {
        // Inject the result of an alias resolving to a different directory
        // between closing child handles and checking the submitted parent.
        stage.submitted = other.clone();
    });
    assert!(result.is_err());
    stage.discard().unwrap();
    drop(stage);
    assert!(!destination.exists());
    assert_eq!(fs::read(other.join("keep")).unwrap(), b"other");
}

#[test]
fn windows_folder_build_honors_cancellation_while_hashing_and_at_both_moves() {
    let area = tempfile::tempdir().unwrap();
    let parent = area.path().canonicalize().unwrap();
    let destination = parent.join("Game");
    for cancel_at in 0..=2 {
        let mut stage = prepare(&parent);
        let starting_path = stage.path.clone();
        let inventory = stage.inventory(&AtomicBool::new(cancel_at == 0));
        if cancel_at == 0 {
            assert_eq!(inventory.err().unwrap().kind(), io::ErrorKind::Interrupted);
        } else {
            let calls = std::cell::Cell::new(0);
            let result = stage.handoff(
                &destination,
                inventory.unwrap(),
                cancel_at == 2,
                || {
                    calls.set(calls.get() + 1);
                    calls.get() == cancel_at
                },
                |_| panic!("published after cancellation"),
            );
            assert_eq!(result.err().unwrap().kind(), io::ErrorKind::Interrupted);
            assert_eq!(calls.get(), cancel_at);
        }
        stage.discard().unwrap();
        drop(stage);
        assert!(!starting_path.exists());
        assert!(!destination.exists());
    }
}

#[test]
fn windows_folder_build_holds_the_checked_game_until_run_and_then_releases_it() {
    let area = tempfile::tempdir().unwrap();
    let parent = area.path().canonicalize().unwrap();
    let target = parent.join("Game");
    let app = target.join(APPLICATION);
    let mut stage = prepare(&parent);
    let mut finished = stage.publish(&target).unwrap();
    drop(stage);
    let other = target.join("extra.dll");
    assert!(finished
        .launch_with(&app, |_| panic!("unverified launch"))
        .is_err());
    finished.prepare_run(&app, &AtomicBool::new(false));
    assert!(fs::write(&app, b"other!").is_err());
    fs::write(&other, b"extra").unwrap();
    assert!(finished
        .launch_with(&app, |_| panic!("unexpected entry"))
        .is_err());
    fs::remove_file(&other).unwrap();
    finished
        .launch_with(&app, |actual| {
            assert_eq!(actual, app);
            assert!(fs::rename(&app, parent.join("old")).is_err());
            assert!(fs::write(&app, b"other!").is_err());
            Ok(())
        })
        .unwrap();
    finished.finish_run();
    assert!(finished
        .launch_with(&app, |_| panic!("replayed launch"))
        .is_err());
    fs::rename(&target, parent.join("moved")).unwrap();
}

#[test]
#[ignore = "set ROT_CANOPY_PLAYER to the native rot-player executable"]
fn windows_game_starts_with_verified_handles_held() {
    let player = PathBuf::from(std::env::var_os("ROT_CANOPY_PLAYER").unwrap());
    let area = tempfile::tempdir().unwrap();
    let parent = area.path().canonicalize().unwrap();
    let target = parent.join("Game");
    let app = target.join(APPLICATION);
    let mut stage = Staging::new(&parent, &parent).unwrap();
    stage
        .copy_player(&player, &mut super::super::open_player(&player).unwrap())
        .unwrap();
    let mut finished = stage.publish(&target).unwrap();
    drop(stage);
    finished.prepare_run(&app, &AtomicBool::new(false));
    finished
        .launch_with(&app, |application| {
            let child = std::process::Command::new(application)
                .arg("--help")
                .current_dir(&target)
                .output()?;
            assert!(child.status.success());
            assert!(String::from_utf8_lossy(&child.stdout).contains("Rot Engine Player"));
            Ok(())
        })
        .unwrap();
    finished.finish_run();
    fs::rename(&target, parent.join("moved")).unwrap();
}
