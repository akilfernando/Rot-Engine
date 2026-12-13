//! Exercise handoff and Run independently of the editor's progress callbacks.
use super::*;
use std::fs;

fn prepare(parent: &Path) -> Staging {
    let mut stage = Staging::new(parent, parent).unwrap();
    stage
        .write(stage.path.join(APPLICATION), b"player")
        .unwrap();
    let scenes = stage.path.join("scenes/second");
    stage.mkdir(&scenes).unwrap();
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
        let result = stage.transfer(&destination, true, |path| {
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
        let _pins = finished.for_run(&app).unwrap();
        assert!(fs::rename(&target, parent.join("move")).is_err());
        assert!(fs::rename(&app, parent.join("move.exe")).is_err());
        assert!(fs::write(&app, b"other!").is_err());
        assert!(fs::write(target.join("scenes/second/app.json"), b"other").is_err());
    }
    fs::write(target.join("extra.dll"), b"extra").unwrap();
    assert!(finished.for_run(&app).is_err());
    fs::remove_file(target.join("extra.dll")).unwrap();
    fs::write(&app, b"other!").unwrap();
    assert!(finished.for_run(&app).is_err());
    fs::write(&app, b"player").unwrap();
    assert!(finished.for_run(&app).is_ok());
    fs::rename(&app, parent.join("other.exe")).unwrap();
    fs::write(&app, b"player").unwrap();
    assert!(finished.for_run(&app).is_err());
    fs::rename(&target, parent.join("moved")).unwrap();
    fs::create_dir(&target).unwrap();
    fs::write(&app, b"player").unwrap();
    assert!(finished.for_run(&app).is_err());
    assert_eq!(fs::read(&app).unwrap(), b"player");
}
