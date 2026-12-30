//! Discards in throwaway repositories: a copy first, the files of the last
//! commit after it, and the project as it was when a step fails.
use super::super::commit::tests::{never, Repo};
use super::super::kept;
use super::*;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;

fn wanted(files: &[&str]) -> Discard {
    Discard {
        files: files.iter().map(|file| (*file).to_owned()).collect(),
        listed: None,
        unsaved: Vec::new(),
        time: 1_798_000_000,
    }
}

fn discard(repo: &Repo, files: &[&str]) -> Result<Option<Kept>, Failure> {
    let store = repo.root.path().join("recovery/game");
    repo.git.discard(
        &repo.project,
        &store,
        &wanted(files),
        &Arc::new(never()),
        &Gate::default(),
    )
}

fn restore(repo: &Repo, kept: &Kept, time: i64) -> Result<Option<Kept>, Failure> {
    let store = repo.root.path().join("recovery/game");
    kept::restore(
        &repo.project,
        &store,
        kept,
        time,
        &never(),
        &Gate::default(),
    )
}

/// The files below the project and what each holds.
fn picture(repo: &Repo) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut folders = vec![repo.project.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push((path.clone(), fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files
}

fn read(repo: &Repo, path: &str) -> String {
    fs::read_to_string(repo.project.join(path)).unwrap()
}

#[test]
fn changed_new_and_deleted_files_go_back_and_their_copies_open() {
    let Some(repo) = Repo::new() else { return };
    let clean = picture(&repo);
    repo.write("Assets/a.lua", "return 2\n");
    repo.write("Assets/new.lua", "return 'new'\n");
    fs::remove_file(repo.project.join("Assets/b.lua")).unwrap();
    // Not ticked: the repository's other file and one of the project.
    fs::write(repo.top.join("other.txt"), "2\n").unwrap();
    repo.run(&["add", "other.txt"]);
    repo.write("Assets/stays.lua", "return 'stays'\n");
    let head = repo.head();

    let files = ["Assets/a.lua", "Assets/b.lua", "Assets/new.lua"];
    let kept = discard(&repo, &files).unwrap().unwrap();
    assert_eq!(read(&repo, "Assets/a.lua"), "return 1\n");
    assert_eq!(read(&repo, "Assets/b.lua"), "return 1\n");
    assert!(!repo.project.join("Assets/new.lua").exists());
    assert_eq!(read(&repo, "Assets/stays.lua"), "return 'stays'\n");
    assert_eq!(
        fs::read_to_string(repo.top.join("other.txt")).unwrap(),
        "2\n"
    );
    assert_eq!(repo.staged(), ["other.txt"]);
    assert_eq!(repo.head(), head);
    // Nothing of the work is left beside the files.
    assert_eq!(picture(&repo).len(), clean.len() + 1);

    let paths: Vec<&str> = kept.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["Assets/a.lua", "Assets/new.lua"]);
    assert_eq!(
        fs::read_to_string(kept.file("Assets/new.lua")).unwrap(),
        "return 'new'\n"
    );
    let store = repo.root.path().join("recovery/game");
    assert_eq!(kept::list(&store).0, std::slice::from_ref(&kept));

    // Back again, after another change to one of them.
    repo.write("Assets/a.lua", "return 5\n");
    let replaced = restore(&repo, &kept, 1_798_000_100).unwrap();
    assert_eq!(read(&repo, "Assets/a.lua"), "return 2\n");
    assert_eq!(read(&repo, "Assets/new.lua"), "return 'new'\n");
    let replaced = replaced.unwrap();
    assert_eq!(
        fs::read_to_string(replaced.file("Assets/a.lua")).unwrap(),
        "return 5\n"
    );
    assert_eq!(kept::list(&store).0, [replaced, kept.clone()]);
    // A second time there is nothing to do.
    assert_eq!(restore(&repo, &kept, 1_798_000_200).unwrap(), None);
}

#[test]
fn staged_changes_and_moves_go_back_too() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    repo.write("Assets/new.lua", "return 'new'\n");
    repo.run(&["add", "-A"]);
    repo.write("Assets/a.lua", "return 3\n");
    repo.run(&["mv", "game/Assets/b.lua", "game/Assets/c.lua"]);
    let status = repo.git.status(&repo.project, &never()).unwrap();
    let files: Vec<&str> = status
        .rows
        .iter()
        .flat_map(|row| row.files.iter().map(String::as_str))
        .collect();
    assert_eq!(files.len(), 4, "{files:?}");
    let kept = discard(&repo, &files).unwrap().unwrap();
    assert_eq!(kept.files.len(), 3, "{kept:?}");
    // a.lua had a staged text and another one in the folder: both are kept.
    assert_eq!(kept.staged, ["Assets/a.lua"]);
    let staged = kept.folder.join(kept::STAGED).join("Assets/a.lua");
    assert_eq!(fs::read_to_string(staged).unwrap(), "return 2\n");
    assert_eq!(
        fs::read_to_string(kept.file("Assets/a.lua")).unwrap(),
        "return 3\n"
    );
    assert_eq!(repo.text(&["status", "--porcelain"]), "");
    assert_eq!(read(&repo, "Assets/b.lua"), "return 1\n");
}

#[test]
fn a_repository_without_a_commit_keeps_what_it_takes_away() {
    let Some(repo) = Repo::empty() else { return };
    repo.write("Assets/a.lua", "return 1\n");
    repo.write("Assets/b.lua", "return 1\n");
    repo.run(&["add", "game/Assets/a.lua"]);
    let kept = discard(&repo, &["Assets/a.lua", "Assets/b.lua"])
        .unwrap()
        .unwrap();
    assert_eq!(kept.files.len(), 2);
    assert!(picture(&repo).is_empty());
    assert!(repo.staged().is_empty());
}

#[test]
fn what_cannot_go_back_changes_nothing() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    repo.write("Assets/new.lua", "return 2\n");
    let before = picture(&repo);
    let store = repo.root.path().join("recovery/game");
    let refused = |files: &[&str], expected: Failure| {
        assert_eq!(discard(&repo, files), Err(expected));
        assert_eq!(picture(&repo), before);
        // No half copy stays either.
        assert!(kept::list(&store).0.is_empty());
        assert_eq!(fs::read_dir(&store).map_or(0, Iterator::count), 0);
    };
    refused(
        &["Assets/a.lua", "Assets/b.lua"],
        Failure::NotChanged("Assets/b.lua".into()),
    );
    refused(
        &["Assets/a.lua", "../other.txt"],
        Failure::NotChanged("../other.txt".into()),
    );
    let lock = repo.top.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let result = discard(&repo, &["Assets/a.lua"]);
    assert!(matches!(result, Err(Failure::Locked(_))), "{result:?}");
    assert!(lock.exists());
    fs::remove_file(&lock).unwrap();
    // The place for the copies cannot be made.
    let blocked = repo.root.path().join("blocked");
    fs::write(&blocked, "a file").unwrap();
    let result = repo.git.discard(
        &repo.project,
        &blocked.join("game"),
        &wanted(&["Assets/a.lua", "Assets/new.lua"]),
        &Arc::new(never()),
        &Gate::default(),
    );
    assert!(matches!(result, Err(Failure::Failed(_))), "{result:?}");
    assert_eq!(picture(&repo), before);
}

/// A failure at each step of the exchange, first and last file alike.
#[test]
fn a_step_that_fails_puts_every_file_back() {
    use kept::{Becomes, Item, Note};
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    repo.write("Assets/new.lua", "return 'new'\n");
    let before = picture(&repo);
    let store = repo.root.path().join("recovery/game");
    let (gates, never) = (<[Gate; 4]>::default(), never());
    let mut gates = gates.iter();
    let note = |gate| Note {
        time: 5,
        branch: "main",
        unsaved: &[],
        staged: &[],
        write_staged: &|_, _| Ok(()),
        cancelled: &never,
        gate,
        undoes: None,
    };
    let written = |text: &'static str| Becomes::Content {
        program: None,
        write: Box::new(move |mut file: fs::File| {
            file.write_all(text.as_bytes()).unwrap();
            Ok(())
        }),
    };
    let item = |path: &str, becomes| Item {
        path: path.into(),
        becomes,
    };
    // The third file's new content cannot be made.
    let items = vec![
        item("Assets/a.lua", written("1")),
        item("Assets/new.lua", Becomes::Nothing),
        item(
            "Assets/deep/er/c.lua",
            Becomes::Content {
                program: None,
                write: Box::new(|_| Err(Failure::HeadMoved)),
            },
        ),
    ];
    let result = kept::replace(
        &repo.project,
        &store,
        items,
        &note(gates.next().unwrap()),
        || Ok(()),
        |()| Ok(()),
    );
    assert_eq!(result, Err(Failure::HeadMoved));
    assert_eq!(picture(&repo), before);
    assert!(!repo.project.join("Assets/deep").exists());
    // The last step fails after every file was exchanged.
    let items = vec![
        item("Assets/a.lua", written("1")),
        item("Assets/new.lua", Becomes::Nothing),
        item("Assets/deep/er/c.lua", written("1")),
    ];
    let project = repo.project.clone();
    let result = kept::replace(
        &repo.project,
        &store,
        items,
        &note(gates.next().unwrap()),
        || Ok(()),
        |()| {
            assert!(!project.join("Assets/new.lua").exists());
            assert!(project.join("Assets/deep/er/c.lua").exists());
            Err(Failure::HeadMoved)
        },
    );
    assert_eq!(result, Err(Failure::HeadMoved));
    assert_eq!(picture(&repo), before);
    assert_eq!(fs::read_dir(&store).unwrap().count(), 0);
    // Another program writes to a file while its new content is made.
    let target = repo.project.join("Assets/a.lua");
    let late = target.clone();
    let items = vec![
        item("Assets/new.lua", Becomes::Nothing),
        item(
            "Assets/a.lua",
            Becomes::Content {
                program: None,
                write: Box::new(move |_| {
                    fs::write(&late, "return 'late'\n").unwrap();
                    Ok(())
                }),
            },
        ),
    ];
    let result = kept::replace(
        &repo.project,
        &store,
        items,
        &note(gates.next().unwrap()),
        || Ok(()),
        |()| Ok(()),
    );
    assert_eq!(result, Err(Failure::Moved("Assets/a.lua".into())));
    assert_eq!(fs::read_to_string(&target).unwrap(), "return 'late'\n");
    assert_eq!(read(&repo, "Assets/new.lua"), "return 'new'\n");
    // Another program replaces a file after the exchange, and then a step
    // fails: its file stays and the earlier one is in the copies.
    fs::write(&target, "return 2\n").unwrap();
    let items = vec![item("Assets/a.lua", written("1"))];
    let result = kept::replace(
        &repo.project,
        &store,
        items,
        &note(gates.next().unwrap()),
        || Ok(()),
        |()| {
            fs::write(&target, "return 'later'\n").unwrap();
            Err(Failure::HeadMoved)
        },
    );
    assert_eq!(result, Err(Failure::HeadMoved));
    assert_eq!(fs::read_to_string(&target).unwrap(), "return 'later'\n");
    let kept = kept::list(&store).0;
    assert_eq!(kept.len(), 1);
    assert_eq!(
        fs::read_to_string(kept[0].file("Assets/a.lua")).unwrap(),
        "return 2\n"
    );
}

#[test]
fn unsaved_scenes_are_kept_beside_the_files() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    let mut request = wanted(&["Assets/a.lua"]);
    request.unsaved = vec![("yard.scene.json".into(), b"unsaved".to_vec())];
    let store = repo.root.path().join("recovery/game");
    let kept = repo
        .git
        .discard(
            &repo.project,
            &store,
            &request,
            &Arc::new(never()),
            &Gate::default(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(kept.unsaved, ["yard.scene.json"]);
    let copy = kept.folder.join(kept::UNSAVED).join("yard.scene.json");
    assert_eq!(fs::read(copy).unwrap(), b"unsaved");
}

#[test]
fn line_endings_come_back_as_git_writes_them() {
    let Some(repo) = Repo::new() else { return };
    fs::write(repo.top.join(".gitattributes"), "*.txt text eol=crlf\n").unwrap();
    repo.write("notes.txt", "one\r\ntwo\r\n");
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "notes"]);
    assert_eq!(repo.text(&["show", "HEAD:game/notes.txt"]), "one\ntwo\n");
    repo.write("notes.txt", "one\r\n");
    discard(&repo, &["notes.txt"]).unwrap().unwrap();
    assert_eq!(read(&repo, "notes.txt"), "one\r\ntwo\r\n");
    assert_eq!(repo.text(&["status", "--porcelain"]), "");
}

/// A stored file of Git LFS comes from this computer; one that is not here
/// is not fetched and nothing is replaced by its note.
#[test]
fn large_files_come_from_this_computer_or_not_at_all() {
    let Some(repo) = Repo::new() else { return };
    let content = b"a large picture";
    let sha256 = format!("{:x}", Sha256::digest(content));
    let note = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{sha256}\nsize {}\n",
        content.len()
    );
    // Committed as Git LFS would, without needing it.
    repo.write("big.bin", &note);
    repo.run(&["add", "-A"]);
    fs::write(repo.top.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
    repo.run(&["add", ".gitattributes"]);
    repo.run(&["commit", "-q", "-m", "big"]);
    repo.write("big.bin", "mine");
    assert_eq!(
        discard(&repo, &["big.bin"]),
        Err(Failure::NotHere("big.bin".into()))
    );
    assert_eq!(read(&repo, "big.bin"), "mine");
    let stored = repo
        .top
        .join(".git/lfs/objects")
        .join(&sha256[..2])
        .join(&sha256[2..4]);
    fs::create_dir_all(&stored).unwrap();
    fs::write(stored.join(&sha256), "damaged").unwrap();
    assert_eq!(
        discard(&repo, &["big.bin"]),
        Err(Failure::NotHere("big.bin".into()))
    );
    fs::write(stored.join(&sha256), content).unwrap();
    discard(&repo, &["big.bin"]).unwrap().unwrap();
    assert_eq!(read(&repo, "big.bin").as_bytes(), content);
}

#[cfg(unix)]
#[test]
fn links_are_left_alone_and_programs_stay_programs() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let Some(repo) = Repo::new() else { return };
    let outside = repo.root.path().join("outside.txt");
    fs::write(&outside, "private").unwrap();
    let tool = repo.project.join("tool.sh");
    fs::write(&tool, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "tool"]);

    fs::remove_file(repo.project.join("Assets/a.lua")).unwrap();
    symlink(&outside, repo.project.join("Assets/a.lua")).unwrap();
    assert_eq!(
        discard(&repo, &["Assets/a.lua"]),
        Err(Failure::Unsafe("Assets/a.lua".into()))
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "private");

    fs::write(&tool, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o644)).unwrap();
    let kept = discard(&repo, &["tool.sh"]).unwrap().unwrap();
    let mode = |path: &Path| path.metadata().unwrap().permissions().mode();
    assert_ne!(mode(&tool) & 0o100, 0);
    assert_eq!(read(&repo, "tool.sh"), "#!/bin/sh\n");
    // Only this user reads the copies.
    assert_eq!(mode(&kept.folder) & 0o077, 0);
}

#[cfg(unix)]
#[test]
fn a_discard_runs_no_hook() {
    let Some(repo) = Repo::new() else { return };
    let ran = repo.root.path().join("ran");
    let script = format!("echo ran >> '{}'", ran.display());
    for name in [
        "post-index-change",
        "post-checkout",
        "reference-transaction",
    ] {
        repo.hook(name, &script);
    }
    repo.run(&["config", "hook.mark.command", &script]);
    repo.run(&["config", "hook.mark.event", "post-index-change"]);
    repo.write("Assets/a.lua", "return 2\n");
    repo.run(&["add", "-A"]);
    assert!(ran.exists(), "the fixture's hook did not run");
    fs::remove_file(&ran).unwrap();
    discard(&repo, &["Assets/a.lua"]).unwrap().unwrap();
    assert_eq!(repo.staged(), Vec::<String>::new());
    assert!(!ran.exists());
}

#[test]
fn a_staged_file_that_left_the_folder_is_kept() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/new.lua", "return 'staged'\n");
    repo.run(&["add", "-A"]);
    fs::remove_file(repo.project.join("Assets/new.lua")).unwrap();
    let kept = discard(&repo, &["Assets/new.lua"]).unwrap().unwrap();
    assert!(kept.files.is_empty());
    let staged = kept.folder.join(kept::STAGED).join("Assets/new.lua");
    assert_eq!(fs::read_to_string(staged).unwrap(), "return 'staged'\n");
    assert_eq!(repo.text(&["status", "--porcelain"]), "");
}

/// Git LFS accepts a note with space around it, and would start a program
/// the repository names to download what it stands for.
#[cfg(unix)]
#[test]
fn a_note_of_git_lfs_never_starts_its_filter() {
    use crate::scene_editor::version_control::tests::marker_program;
    let Some(mut repo) = Repo::new() else { return };
    let note = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 6\n",
        "1".repeat(64)
    );
    let long = format!("{note}{}", " ".repeat(4000));
    let early = format!("\n{note}");
    repo.write("early.bin", &early);
    repo.write("long.bin", &long);
    repo.write("plain.bin", "a small file\n");
    repo.run(&["add", "-A"]);
    fs::write(repo.top.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
    repo.run(&["add", ".gitattributes"]);
    repo.run(&["commit", "-q", "-m", "notes"]);
    // The user's own Git LFS, as a program that says it ran.
    let (marker, program) = marker_program(repo.root.path(), "lfs");
    let settings = repo.root.path().join("user.gitconfig");
    fs::write(
        &settings,
        format!("[filter \"lfs\"]\n\tsmudge = {program}\n"),
    )
    .unwrap();
    for (key, value) in &mut repo.git.env {
        if key == "GIT_CONFIG_GLOBAL" {
            *value = settings.clone().into();
        }
    }
    for name in ["early.bin", "long.bin"] {
        repo.write(name, "mine");
        assert_eq!(
            discard(&repo, &[name]),
            Err(Failure::NotHere(name.into())),
            "{name}"
        );
        assert_eq!(read(&repo, name), "mine");
        assert!(!marker.exists(), "{name}");
    }
    repo.write("plain.bin", "mine");
    discard(&repo, &["plain.bin"]).unwrap().unwrap();
    assert_eq!(read(&repo, "plain.bin"), "a small file\n");
    assert!(!marker.exists());
}

#[test]
fn putting_a_copy_back_takes_the_files_that_returned_away_again() {
    let Some(repo) = Repo::new() else { return };
    let store = repo.root.path().join("recovery/game");
    fs::create_dir_all(repo.project.join("Assets/Doors")).unwrap();
    fs::rename(
        repo.project.join("Assets/a.lua"),
        repo.project.join("Assets/Doors/a.lua"),
    )
    .unwrap();
    fs::remove_file(repo.project.join("Assets/b.lua")).unwrap();
    let files = ["Assets/a.lua", "Assets/Doors/a.lua", "Assets/b.lua"];
    let kept = discard(&repo, &files).unwrap().unwrap();
    assert_eq!(read(&repo, "Assets/a.lua"), "return 1\n");
    // One that came back was worked on since: it stays.
    repo.write("Assets/b.lua", "return 'worked on'\n");
    let second = restore(&repo, &kept, 1_798_000_100).unwrap().unwrap();
    assert_eq!(read(&repo, "Assets/Doors/a.lua"), "return 1\n");
    assert!(!repo.project.join("Assets/a.lua").exists());
    assert_eq!(read(&repo, "Assets/b.lua"), "return 'worked on'\n");
    // And back once more.
    restore(&repo, &second, 1_798_000_200).unwrap().unwrap();
    assert_eq!(read(&repo, "Assets/a.lua"), "return 1\n");
    assert!(!repo.project.join("Assets/Doors/a.lua").exists());
    assert_eq!(kept::list(&store).0.len(), 3);
}

#[test]
fn another_programs_file_is_never_replaced() {
    let folder = tempfile::tempdir().unwrap();
    let [new, target] = ["new", "target"].map(|name| folder.path().join(name));
    fs::write(&new, "new").unwrap();
    fs::write(&target, "saved meanwhile").unwrap();
    assert!(kept::place(&new, &target).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "saved meanwhile");
    fs::remove_file(&target).unwrap();
    kept::place(&new, &target).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    assert!(!new.exists());
}

#[test]
fn a_stop_before_the_exchange_and_files_that_changed_kind_end_it() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    let store = repo.root.path().join("recovery/game");
    let note = Note {
        time: 5,
        branch: "main",
        unsaved: &[],
        staged: &[],
        write_staged: &|_, _| Ok(()),
        cancelled: &AtomicBool::new(true),
        gate: &Gate::default(),
        undoes: None,
    };
    let items = vec![Item {
        path: "Assets/a.lua".into(),
        becomes: Becomes::Nothing,
    }];
    let result = kept::replace(&repo.project, &store, items, &note, || Ok(()), |()| Ok(()));
    assert!(matches!(result, Err(Failure::Failed(_))), "{result:?}");
    assert_eq!(read(&repo, "Assets/a.lua"), "return 2\n");
    assert!(kept::list(&store).0.is_empty());
    // It was listed as changed and is deleted by now.
    let mut request = wanted(&["Assets/a.lua"]);
    request.listed = Some(Arc::new(repo.git.status(&repo.project, &never()).unwrap()));
    fs::remove_file(repo.project.join("Assets/a.lua")).unwrap();
    let result = repo.git.discard(
        &repo.project,
        &store,
        &request,
        &Arc::new(never()),
        &Gate::default(),
    );
    assert_eq!(result, Err(Failure::NotChanged("Assets/a.lua".into())));
}

/// Git may have let go of the staged text before it failed.
#[test]
fn the_copy_of_staged_text_outlives_a_failure_at_the_end() {
    let Some(repo) = Repo::new() else { return };
    let store = repo.root.path().join("recovery/game");
    let staged = ["Assets/a.lua".to_owned()];
    let note = Note {
        time: 5,
        branch: "main",
        unsaved: &[],
        staged: &staged,
        write_staged: &|_, mut file| {
            file.write_all(b"staged").unwrap();
            Ok(())
        },
        cancelled: &never(),
        gate: &Gate::default(),
        undoes: None,
    };
    let items = vec![Item {
        path: "Assets/a.lua".into(),
        becomes: Becomes::Nothing,
    }];
    let result = kept::replace(
        &repo.project,
        &store,
        items,
        &note,
        || Ok(()),
        |()| Err(Failure::HeadMoved),
    );
    assert_eq!(result, Err(Failure::HeadMoved));
    assert_eq!(read(&repo, "Assets/a.lua"), "return 1\n");
    let kept = kept::list(&store).0;
    let copy = kept[0].folder.join(kept::STAGED).join("Assets/a.lua");
    assert_eq!(fs::read_to_string(copy).unwrap(), "staged");
}

/// The attributes of the last commit say how its files are written, not the
/// ones that are being discarded with them.
#[test]
fn attributes_that_go_back_too_hold_for_the_files_beside_them() {
    let Some(repo) = Repo::new() else { return };
    let picture = "the picture itself";
    let sha256 = format!("{:x}", Sha256::digest(picture));
    let note = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{sha256}\nsize {}\n",
        picture.len()
    );
    let stored = repo
        .top
        .join(".git/lfs/objects")
        .join(&sha256[..2])
        .join(&sha256[2..4]);
    fs::create_dir_all(&stored).unwrap();
    fs::write(stored.join(&sha256), picture).unwrap();
    repo.write("Assets/big.bin", &note);
    repo.write("Assets/lines.txt", "one\ntwo\n");
    repo.run(&["add", "-A"]);
    repo.write(
        "Assets/.gitattributes",
        "*.bin filter=lfs\n*.txt text eol=crlf\n",
    );
    repo.run(&["add", "game/Assets/.gitattributes"]);
    repo.run(&["commit", "-q", "-m", "attributes"]);

    repo.write("Assets/.gitattributes", "# nothing\n");
    repo.write("Assets/big.bin", "my picture");
    repo.write("Assets/lines.txt", "mine\n");
    let files = [
        "Assets/.gitattributes",
        "Assets/big.bin",
        "Assets/lines.txt",
    ];
    discard(&repo, &files).unwrap().unwrap();
    let now = (
        read(&repo, "Assets/big.bin"),
        read(&repo, "Assets/lines.txt"),
    );
    assert_eq!(now, (picture.to_owned(), "one\r\ntwo\r\n".to_owned()));
}

/// Only where names that differ in case are one file (Windows, macOS, or a
/// folder made so). Does nothing elsewhere.
#[test]
fn a_move_that_changes_only_the_case_goes_back_where_case_does_not_matter() {
    let Some(repo) = Repo::new() else { return };
    if !repo.project.join("Assets/A.LUA").exists() {
        eprintln!("skipping: names differ by case here");
        return;
    }
    repo.run(&["mv", "game/Assets/a.lua", "game/Assets/A.lua"]);
    let status = repo.git.status(&repo.project, &never()).unwrap();
    let files: Vec<&str> = status.rows[0].files.iter().map(String::as_str).collect();
    let result = discard(&repo, &files);
    let left: Vec<_> = fs::read_dir(repo.project.join("Assets"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    let back = result
        .as_ref()
        .ok()
        .and_then(Option::as_ref)
        .map(|kept| restore(&repo, kept, 1_798_000_100));
    assert!(
        repo.project.join("Assets/a.lua").exists(),
        "Put Back: {back:?}; the file is gone from the project: {files:?} {result:?} {left:?}"
    );
}

/// The person stopped waiting for the copies: nothing is touched any more.
#[test]
fn work_that_was_given_up_changes_nothing_when_it_wakes_up() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    let store = repo.root.path().join("recovery/game");
    let run = |early: bool| {
        let gate = Gate::default();
        let note = Note {
            time: 5,
            branch: "main",
            unsaved: &[],
            staged: &[],
            write_staged: &|_, _| Ok(()),
            cancelled: &never(),
            gate: &gate,
            undoes: None,
        };
        let items = vec![Item {
            path: "Assets/a.lua".into(),
            becomes: Becomes::Nothing,
        }];
        let first = || {
            assert!(!early || gate.give_up());
            Ok(())
        };
        // Too late once files are exchanged.
        let last = |()| {
            assert!(!gate.give_up());
            Ok(())
        };
        kept::replace(&repo.project, &store, items, &note, first, last)
    };
    let before = picture(&repo);
    assert!(matches!(run(true), Err(Failure::Failed(_))));
    assert_eq!(picture(&repo), before);
    assert_eq!(fs::read_dir(&store).unwrap().count(), 0);
    assert!(run(false).unwrap().is_some());
}

/// A file that Git was told to let go of comes back like the others, and
/// the one in the folder is kept.
#[test]
fn a_file_taken_out_of_git_is_kept_before_it_is_replaced() {
    let Some(repo) = Repo::new() else { return };
    repo.run(&["rm", "-q", "--cached", "game/Assets/a.lua"]);
    repo.write(".gitignore", "Assets/a.lua\n");
    repo.write("Assets/a.lua", "return 'mine'\n");
    let kept = discard(&repo, &["Assets/a.lua"]).unwrap().unwrap();
    assert_eq!(read(&repo, "Assets/a.lua"), "return 1\n");
    assert_eq!(
        fs::read_to_string(kept.file("Assets/a.lua")).unwrap(),
        "return 'mine'\n"
    );
    assert!(repo.staged().is_empty());
    restore(&repo, &kept, 1_798_000_100).unwrap();
    assert_eq!(read(&repo, "Assets/a.lua"), "return 'mine'\n");
}

/// Attributes that are new and staged go too, and so does what they say.
#[test]
fn staged_attributes_that_go_do_not_shape_the_files_that_come_back() {
    let Some(repo) = Repo::new() else { return };
    repo.write(".gitattributes", "*.lua text eol=crlf\n");
    repo.run(&["add", "game/.gitattributes"]);
    repo.write("Assets/a.lua", "return 2\n");
    discard(&repo, &[".gitattributes", "Assets/a.lua"])
        .unwrap()
        .unwrap();
    assert_eq!(read(&repo, "Assets/a.lua"), "return 1\n");
    assert_eq!(repo.text(&["status", "--porcelain"]), "");
}

/// A name that Git was told and whose file is gone again was in no commit,
/// though Git lists it like a deleted file without a text.
#[test]
fn a_name_without_a_file_does_not_come_back_as_an_empty_one() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/named.lua", "return 1\n");
    repo.write("Assets/empty.lua", "");
    repo.run(&["add", "game/Assets/empty.lua"]);
    repo.run(&["commit", "-q", "-m", "empty"]);
    repo.run(&["add", "-N", "game/Assets/named.lua"]);
    for file in ["Assets/named.lua", "Assets/empty.lua"] {
        fs::remove_file(repo.project.join(file)).unwrap();
    }
    discard(&repo, &["Assets/named.lua", "Assets/empty.lua"]).unwrap();
    assert!(!repo.project.join("Assets/named.lua").exists());
    assert_eq!(read(&repo, "Assets/empty.lua"), "");
    assert_eq!(repo.text(&["status", "--porcelain"]), "");
}

/// A program that had the file open can still write to it.
#[test]
fn text_written_to_a_replaced_file_is_not_dropped() {
    let Some(repo) = Repo::new() else { return };
    let store = repo.root.path().join("recovery/game");
    let note = Note {
        time: 5,
        branch: "main",
        unsaved: &[],
        staged: &[],
        write_staged: &|_, _| Ok(()),
        cancelled: &never(),
        gate: &Gate::default(),
        undoes: None,
    };
    let items = vec![Item {
        path: "Assets/a.lua".into(),
        becomes: Becomes::Nothing,
    }];
    let replaced = || {
        let folder = fs::read_dir(&repo.project)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.to_string_lossy().contains(".rot-discard-"))
            .unwrap();
        folder.join("0-before")
    };
    let last = |()| {
        fs::write(replaced(), "written late").unwrap();
        Ok(())
    };
    let kept = kept::replace(&repo.project, &store, items, &note, || Ok(()), last);
    let left = kept.unwrap().unwrap().left.unwrap();
    assert_eq!(left, replaced().parent().unwrap());
    assert_eq!(fs::read_to_string(replaced()).unwrap(), "written late");
}

/// Discard is the way out that Commit names, also where something else has
/// the name by now. That stays.
#[test]
fn a_file_that_is_only_staged_goes_alone_where_its_place_is_taken() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/doors/gate.lua", "return 'staged'\n");
    repo.write("Assets/set", "staged too\n");
    repo.run(&["add", "-A"]);
    fs::remove_dir_all(repo.project.join("Assets/doors")).unwrap();
    fs::remove_file(repo.project.join("Assets/set")).unwrap();
    repo.write("Assets/doors", "a file\n");
    repo.write("Assets/set/one.lua", "return 1\n");
    let before = picture(&repo);
    let gone = ["Assets/doors/gate.lua", "Assets/set"];
    let kept = discard(&repo, &gone).unwrap().unwrap();
    assert_eq!(kept.staged, gone);
    let copy = kept.folder.join(kept::STAGED).join(gone[0]);
    assert_eq!(fs::read_to_string(copy).unwrap(), "return 'staged'\n");
    assert_eq!(picture(&repo), before);
    assert_eq!(repo.staged(), Vec::<String>::new());
}

/// `git merge` lets go of the staged files before it says that it goes on.
#[cfg(unix)]
#[test]
fn a_merge_that_begins_just_before_the_lock_stops_a_discard() {
    use std::os::unix::fs::PermissionsExt;
    let Some(mut repo) = Repo::new() else { return };
    let git = repo.top.join(".git");
    let program = repo.root.path().join("merging-git");
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in *porcelain=v2*) [ -e '{0}/index.lock' ] && \
         cp '{0}/refs/heads/main' '{0}/MERGE_HEAD';; esac\nexec git \"$@\"\n",
        git.display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    repo.git.program = program.into();
    repo.write("Assets/a.lua", "return 2\n");
    let before = picture(&repo);
    let result = discard(&repo, &["Assets/a.lua"]);
    assert_eq!(result, Err(Failure::Busy(super::super::Busy::Merge)));
    assert_eq!(picture(&repo), before);
    assert!(!git.join("index.lock").exists());
}

fn staged_copy(kept: &Kept, path: &str) -> Option<String> {
    let listed = kept.staged.iter().any(|staged| staged == path);
    let file = kept.folder.join(kept::STAGED).join(path);
    assert_eq!(listed, file.exists(), "{path}");
    listed.then(|| fs::read_to_string(file).unwrap())
}

/// Git leaves out what a sparse checkout does not put in the folder, and
/// says of its files only that they are staged.
#[test]
fn staged_text_outside_a_sparse_checkout_is_kept() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Other/old.lua", "return 1\n");
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "more"]);
    repo.write("Other/old.lua", "return 'staged'\n");
    repo.write("Other/new.lua", "return 'staged'\n");
    repo.run(&["add", "-A"]);
    repo.run(&["sparse-checkout", "set", "--cone", "game/Assets"]);
    for file in ["Other/old.lua", "Other/new.lua"] {
        // Some versions of Git leave them in the folder.
        let _ = fs::remove_file(repo.project.join(file));
        let kept = discard(&repo, &[file]).unwrap().expect("a copy");
        assert!(kept.files.is_empty());
        assert_eq!(
            staged_copy(&kept, file).as_deref(),
            Some("return 'staged'\n")
        );
    }
    assert!(repo.staged().is_empty());
}

/// Git can be told not to look at a file, and then does not say that the
/// folder has another text than the staged one.
#[test]
fn staged_text_of_a_file_git_does_not_look_at_is_kept() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let Some(repo) = Repo::new() else { return };
        repo.write("Assets/a.lua", "return 2\n");
        repo.write("Assets/b.lua", "return 2\n");
        repo.run(&["add", "-A"]);
        repo.run(&["update-index", flag, "game/Assets/a.lua"]);
        repo.write("Assets/a.lua", "return 3\n");
        let kept = discard(&repo, &["Assets/a.lua", "Assets/b.lua"]);
        let kept = kept.unwrap().unwrap();
        assert_eq!(
            fs::read_to_string(kept.file("Assets/a.lua")).unwrap(),
            "return 3\n"
        );
        assert_eq!(
            staged_copy(&kept, "Assets/a.lua").as_deref(),
            Some("return 2\n"),
            "{flag}"
        );
        // The copy of the folder's file is the staged text.
        assert_eq!(staged_copy(&kept, "Assets/b.lua"), None);
        assert_eq!(read(&repo, "Assets/a.lua"), "return 1\n");
    }
}

/// A project's copies are found by its place: after a move the list is empty
/// and says so, and Open Folder leads to where they are.
#[test]
fn copies_are_not_hidden_when_they_cannot_be_listed() {
    let Some(repo) = Repo::new() else { return };
    let root = repo.root.path().join("recovery");
    let store = kept::project_folder(&root, &repo.project).unwrap();
    assert_eq!(kept::to_open(&store), None);
    repo.write("Assets/a.lua", "return 2\n");
    let request = wanted(&["Assets/a.lua"]);
    let (stop, gate) = (Arc::new(never()), Gate::default());
    let kept = repo
        .git
        .discard(&repo.project, &store, &request, &stop, &gate);
    let kept = kept.unwrap().unwrap();
    assert_eq!(kept::list(&store), (vec![kept.clone()], 0));
    assert_eq!(kept::to_open(&store), Some(store.as_path()));

    let moved = repo.top.join("moved");
    fs::rename(&repo.project, &moved).unwrap();
    let other = kept::project_folder(&root, &moved).unwrap();
    assert_eq!(kept::list(&other), (Vec::new(), 0));
    assert_eq!(kept::to_open(&other), store.parent());
    assert!(!other.exists());

    fs::write(kept.folder.join("discarded.json"), "{").unwrap();
    assert_eq!(kept::list(&store), (Vec::new(), 1));
    assert_eq!(
        fs::read_to_string(kept.file("Assets/a.lua")).unwrap(),
        "return 2\n"
    );
}
