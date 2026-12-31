//! Commits beside a terminal, stopped at any moment, signed, and in unusual repositories.
use super::commit::tests::{never, Repo};
use super::commit::Agreed;
use super::kept::Gate;
use super::*;
use std::fs;

fn commit(repo: &Repo, files: &[&str], listed: Option<&Status>) -> Result<Committed, Failure> {
    let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
    let (agreed, gate) = (Agreed::default(), Gate::default());
    repo.git.commit(
        &repo.project,
        &files,
        listed,
        "The gate",
        agreed,
        &never(),
        &gate,
    )
}

/// The commit, the staged files with their flags, and what the reflog says.
fn picture(repo: &Repo) -> Vec<(&'static str, String)> {
    let text = |args: &[&str]| repo.text(args);
    vec![
        ("tree", text(&["ls-tree", "-r", "HEAD"])),
        ("index", text(&["ls-files", "--stage"])),
        ("flags v", text(&["ls-files", "-v"])),
        ("flags t", text(&["ls-files", "-t"])),
        ("status", text(&["status", "--porcelain=v2", "-uall"])),
        (
            "log",
            text(&["log", "-1", "--format=%an|%ae|%cn|%ce|%B|%e|%G?"]),
        ),
        (
            "reflog",
            text(&["log", "-g", "-1", "--format=%gs|%gn|%ge", "HEAD"]),
        ),
        ("count", text(&["rev-list", "--count", "HEAD"])),
    ]
}

/// Each way to set a repository up, once with the pane and once with
/// `git commit -m … -- files`.
#[test]
fn a_commit_leaves_every_flag_as_git_commit_does() {
    type Prepare = fn(&Repo);
    let cases: &[(&str, Prepare)] = &[
        ("plain", |_| {}),
        ("detached", |r| r.run(&["checkout", "-q", "--detach"])),
        ("split index", |r| {
            r.run(&["config", "core.splitIndex", "true"]);
            r.run(&["update-index", "--split-index"]);
        }),
        ("index version 4", |r| {
            r.run(&["update-index", "--index-version", "4"])
        }),
        ("many files", |r| {
            r.run(&["config", "feature.manyFiles", "true"])
        }),
        ("skip hash", |r| {
            r.run(&["config", "index.skipHash", "true"])
        }),
        ("untracked cache", |r| {
            r.run(&["update-index", "--force-untracked-cache"])
        }),
        ("assume unchanged", |r| {
            r.run(&["update-index", "--assume-unchanged", "other.txt"]);
            fs::write(r.top.join("other.txt"), "hidden\n").unwrap();
        }),
        ("skip worktree", |r| {
            r.run(&["update-index", "--skip-worktree", "game/Assets/b.lua"]);
            r.write("Assets/b.lua", "return 'hidden'\n");
        }),
        ("sparse", |r| {
            r.run(&["sparse-checkout", "set", "--no-cone", "/game/"])
        }),
        ("sparse cone", |r| {
            r.run(&["sparse-checkout", "set", "--cone", "game"])
        }),
        ("sparse index", |r| {
            r.run(&["sparse-checkout", "set", "--cone", "--sparse-index", "game"]);
        }),
        ("intent to add", |r| {
            r.write("Assets/later.lua", "return 'later'\n");
            r.run(&["add", "-N", "game/Assets/later.lua"]);
        }),
        ("autocrlf", |r| {
            r.run(&["config", "core.autocrlf", "true"]);
            r.write("Assets/a.lua", "return 2\r\n");
        }),
        ("other staged", |r| {
            fs::write(r.top.join("other.txt"), "staged\n").unwrap();
            r.run(&["add", "other.txt"]);
        }),
        ("other deleted and staged", |r| {
            r.run(&["rm", "-q", "other.txt"])
        }),
        ("squash", |r| {
            fs::write(r.top.join(".git/MERGE_MSG"), "old\n").unwrap();
        }),
        ("reflog identity", |r| {
            r.run(&["config", "core.logAllRefUpdates", "always"]);
        }),
    ];
    let mut wrong = Vec::new();
    for (name, prepare) in cases {
        let run = |ours: bool| {
            let repo = Repo::new()?;
            fs::create_dir_all(repo.top.join("big/deep")).unwrap();
            fs::write(repo.top.join("big/deep/x.txt"), "1\n").unwrap();
            repo.run(&["add", "-A"]);
            repo.run(&[
                "commit",
                "-q",
                "--amend",
                "-m",
                "start",
                "--date=@1700000000 +0000",
            ]);
            repo.write("Assets/a.lua", "return 2\n");
            prepare(&repo);
            if ours {
                let result = commit(&repo, &["Assets/a.lua"], None);
                if !matches!(result, Ok(Committed::Made { note: None, .. })) {
                    return Some(Err(format!("{result:?}")));
                }
            } else {
                repo.run(&["commit", "-q", "-m", "The gate", "--", "game/Assets/a.lua"]);
            }
            Some(Ok(picture(&repo)))
        };
        let (Some(ours), Some(theirs)) = (run(true), run(false)) else {
            return;
        };
        match (ours, theirs) {
            (Ok(ours), Ok(theirs)) => {
                for ((what, ours), (_, theirs)) in ours.into_iter().zip(theirs) {
                    if ours != theirs {
                        wrong.push(format!("{name}: {what}\n--ours\n{ours}\n--git\n{theirs}"));
                    }
                }
            }
            (ours, _) => wrong.push(format!("{name}: {:?}", ours.err())),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n=====\n"));
}

/// Its folder text is the last commit's again; only the staged one differs.
#[test]
fn a_ticked_file_that_does_not_go_in_is_not_reported_as_committed() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 'a day of work'\n");
    repo.run(&["add", "game/Assets/a.lua"]);
    repo.write("Assets/a.lua", "return 1\n");
    repo.write("Assets/b.lua", "return 2\n");
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert_eq!(
        status.rows.len(),
        2,
        "both can be ticked: {:?}",
        status.rows
    );
    let files = ["Assets/a.lua", "Assets/b.lua"];
    let result = commit(&repo, &files, Some(&status));
    if let Ok(Committed::Made { note: None, .. }) = result {
        assert_eq!(repo.committed(), ["game/Assets/a.lua", "game/Assets/b.lua"]);
    }
}

/// The commit left alone holds `index.lock`; the person deletes it as the
/// guide says, and another program takes it.
#[test]
fn a_lock_that_was_deleted_and_taken_by_another_is_left_alone() {
    let Some(repo) = Repo::new() else { return };
    let repository = repo.git.repository(&repo.project, &never()).unwrap();
    let path = repo.top.join(".git/index.lock");
    let left = staged::Lock::take(&repository).unwrap();
    fs::remove_file(&path).unwrap();
    let other = staged::Lock::take(&repository).unwrap();
    drop(left);
    assert!(path.exists(), "the lock of the other program was deleted");
    drop(other);
}

#[cfg(unix)]
fn with_hooks(repo: &Repo, files: &[&str], cancelled: &AtomicBool) -> Result<Committed, Failure> {
    let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
    let run = |now: Option<&str>, cancelled: &AtomicBool| {
        let (agreed, gate) = (Agreed { before: None, now }, Gate::default());
        repo.git.commit(
            &repo.project,
            &files,
            None,
            "The gate",
            agreed,
            cancelled,
            &gate,
        )
    };
    match run(None, &never()) {
        Ok(Committed::Ask(hooks)) => run(Some(&hooks.fingerprint), cancelled),
        other => other,
    }
}

/// Stop comes while the branch moves, and Git is too slow to say where it is.
#[cfg(unix)]
#[test]
fn a_branch_that_moved_unseen_does_not_leave_the_staged_files_behind() {
    use std::os::unix::fs::PermissionsExt;
    let Some(mut repo) = Repo::new() else { return };
    let moved = repo.root.path().join("moved");
    repo.hook(
        "reference-transaction",
        &format!(
            "[ \"$1\" = committed ] || exit 0\ntouch '{}'\nsleep 600",
            moved.display()
        ),
    );
    // A Git whose drive is slow once the branch moved.
    let slow = repo.root.path().join("slow-git");
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in *'HEAD^{{commit}}'*) [ -e '{}' ] && sleep 60;; esac\nexec git \"$@\"\n",
        moved.display()
    );
    fs::write(&slow, script).unwrap();
    fs::set_permissions(&slow, fs::Permissions::from_mode(0o755)).unwrap();
    repo.git.program = slow.into();
    repo.write("Assets/a.lua", "return 2\n");
    let before = repo.head();
    let cancelled = never();
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !moved.exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            cancelled.store(true, Relaxed);
        });
        with_hooks(&repo, &["Assets/a.lua"], &cancelled)
    });
    fs::remove_file(repo.top.join(".git/hooks/reference-transaction")).unwrap();
    fs::remove_file(&moved).unwrap();
    if repo.head() != before {
        assert_eq!(
            repo.staged(),
            Vec::<String>::new(),
            "the next commit undoes this one: {result:?}"
        );
    }
}

/// Stop at any moment: either nothing happened, or all of it.
#[cfg(unix)]
#[test]
fn a_stop_at_any_moment_leaves_nothing_half_done() {
    let Some(repo) = Repo::new() else { return };
    repo.hook("reference-transaction", "exec sleep 0.03");
    repo.hook("pre-commit", "exec sleep 0.03");
    fs::write(repo.top.join("other.txt"), "staged\n").unwrap();
    repo.run(&["add", "other.txt"]);
    let (mut made, mut stopped) = (0, 0);
    for round in 0..30u64 {
        repo.write("Assets/a.lua", &format!("return 'round {round}'\n"));
        let (head, index) = (repo.head(), repo.text(&["ls-files", "--stage"]));
        let cancelled = never();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_micros(100_000 + round * 13_500));
                cancelled.store(true, Relaxed);
            });
            with_hooks(&repo, &["Assets/a.lua"], &cancelled)
        });
        let now = repo.head();
        match &result {
            Ok(Committed::Made { id, .. }) => {
                made += 1;
                assert_eq!(now.trim(), id);
                assert_eq!(repo.committed(), ["game/Assets/a.lua"]);
                assert_eq!(repo.staged(), ["other.txt"], "{result:?}");
            }
            Err(_) => {
                stopped += 1;
                assert_eq!(now, head, "{result:?}");
                assert_eq!(repo.text(&["ls-files", "--stage"]), index);
            }
            other => panic!("{other:?}"),
        }
        for entry in fs::read_dir(repo.top.join(".git")).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            assert!(
                !name.starts_with("rot-") && !name.ends_with(".lock"),
                "{name} {result:?}"
            );
        }
        assert!(
            !repo.top.join(".git/refs/heads/main.lock").exists(),
            "{result:?}"
        );
    }
    assert!(stopped > 0, "made {made}");
}

/// A terminal commits, stages and tidies meanwhile.
#[test]
fn a_busy_terminal_and_the_pane_do_not_undo_each_other() {
    let Some(repo) = Repo::new() else { return };
    let done = never();
    let (ours, theirs) = std::thread::scope(|scope| {
        let terminal = scope.spawn(|| {
            let mut made = 0;
            let mut step = 0;
            while !done.load(Relaxed) {
                step += 1;
                let git = |args: &[&str]| super::tests::setup(&repo.git, &repo.top, args);
                fs::write(repo.top.join("other.txt"), format!("{step}\n")).unwrap();
                if git(&["add", "other.txt"]) && git(&["commit", "-q", "-m", "terminal"]) {
                    made += 1;
                }
                if step % 5 == 0 {
                    git(&["gc", "-q"]);
                }
            }
            made
        });
        let mut ours = Vec::new();
        // Told after the terminal has stopped: a panic here would leave it going.
        let mut unexpected = Vec::new();
        for round in 0..60 {
            repo.write("Assets/a.lua", &format!("return 'round {round}'\n"));
            match commit(&repo, &["Assets/a.lua"], None) {
                Ok(Committed::Made { id, note }) => {
                    if note.is_some() {
                        unexpected.push(format!("{round}: {note:?}"));
                    }
                    ours.push((id, round));
                }
                Err(Failure::Locked(_) | Failure::NotCommitted(_) | Failure::HeadMoved) => {}
                other => unexpected.push(format!("{round}: {other:?}")),
            }
        }
        done.store(true, Relaxed);
        let theirs = terminal.join().unwrap();
        assert_eq!(unexpected, Vec::<String>::new());
        (ours, theirs)
    });
    eprintln!("pane {} terminal {theirs}", ours.len());
    assert!(!ours.is_empty() && theirs > 0);
    for (id, round) in &ours {
        let files = repo.text(&["diff-tree", "-r", "--no-commit-id", "--name-only", id]);
        assert_eq!(files, "game/Assets/a.lua\n");
        assert_eq!(
            repo.text(&["show", &format!("{id}:game/Assets/a.lua")]),
            format!("return 'round {round}'\n")
        );
        repo.run(&["merge-base", "--is-ancestor", id, "HEAD"]);
    }
    let log = repo.text(&["log", "--format=%H %s"]);
    for line in log.lines().filter(|line| line.ends_with(" terminal")) {
        let files = repo.text(&[
            "diff-tree",
            "-r",
            "--no-commit-id",
            "--name-only",
            &line[..40],
        ]);
        assert_eq!(files, "other.txt\n", "{line}");
    }
    repo.run(&["fsck", "--strict"]);
}

/// Repositories of other shapes.
#[test]
fn other_kinds_of_repositories_take_a_commit() {
    // SHA-256, from its first commit on.
    let Some(mut repo) = Repo::empty() else {
        return;
    };
    fs::remove_dir_all(repo.top.join(".git")).unwrap();
    repo.run(&["init", "-q", "-b", "main", "--object-format=sha256"]);
    repo.write("Assets/a.lua", "return 1\n");
    repo.write("Assets/b.lua", "return 1\n");
    for text in ["return 1\n", "return 2\n"] {
        repo.write("Assets/a.lua", text);
        let made = commit(&repo, &["Assets/a.lua"], None);
        assert!(
            matches!(made, Ok(Committed::Made { note: None, .. })),
            "{made:?}"
        );
        assert_eq!(repo.committed(), ["game/Assets/a.lua"]);
    }
    assert_eq!(
        repo.text(&["reflog", "--format=%gs"]),
        "commit: The gate\ncommit (initial): The gate\n"
    );
    assert_eq!(
        repo.text(&["status", "--porcelain"]),
        "?? game/Assets/b.lua\n"
    );

    // Another working folder of the repository.
    let Some(mut linked) = Repo::new() else {
        return;
    };
    let main_index = linked.text(&["ls-files", "--stage"]);
    let main_head = linked.head();
    linked.run(&["worktree", "add", "-q", "-b", "side", "../linked"]);
    let first = linked.top.clone();
    linked.top = linked.root.path().join("linked");
    linked.project = linked.top.join("game");
    linked.write("Assets/a.lua", "return 2\n");
    let made = commit(&linked, &["Assets/a.lua"], None);
    assert!(
        matches!(made, Ok(Committed::Made { note: None, .. })),
        "{made:?}"
    );
    assert_eq!(linked.text(&["status", "--porcelain"]), "");
    assert_eq!(linked.text(&["symbolic-ref", "HEAD"]), "refs/heads/side\n");
    linked.top = first;
    assert_eq!(linked.head(), main_head);
    assert_eq!(linked.text(&["ls-files", "--stage"]), main_index);
    assert_eq!(linked.text(&["status", "--porcelain"]), "");

    // The project is a submodule, and one with a submodule beside it.
    let Some(inner) = Repo::new() else { return };
    repo = match Repo::new() {
        Some(repo) => repo,
        None => return,
    };
    let url = inner.top.to_str().unwrap();
    repo.run(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "-q",
        "add",
        url,
        "module",
    ]);
    repo.run(&["commit", "-q", "-m", "module"]);
    repo.write("Assets/a.lua", "return 2\n");
    fs::write(repo.top.join("module/other.txt"), "2\n").unwrap();
    let outer = repo.top.clone();
    let made = commit(&repo, &["Assets/a.lua"], None);
    assert!(
        matches!(made, Ok(Committed::Made { note: None, .. })),
        "{made:?}"
    );
    assert_eq!(repo.committed(), ["game/Assets/a.lua"]);
    repo.top = outer.join("module");
    repo.project = repo.top.join("game");
    repo.write("Assets/a.lua", "return 3\n");
    let made = commit(&repo, &["Assets/a.lua"], None);
    assert!(
        matches!(made, Ok(Committed::Made { note: None, .. })),
        "{made:?}"
    );
    assert_eq!(repo.text(&["status", "--porcelain"]), " M other.txt\n");
}

/// A signed commit, and one whose key is gone.
#[cfg(unix)]
#[test]
fn a_commit_is_signed_or_not_made() {
    let Some(repo) = Repo::new() else { return };
    let key = repo.root.path().join("key");
    let made = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key)
        .status();
    if !made.is_ok_and(|made| made.success()) {
        return;
    }
    for (name, value) in [
        ("gpg.format", "ssh"),
        ("commit.gpgSign", "true"),
        ("user.signingKey", key.to_str().unwrap()),
    ] {
        repo.run(&["config", name, value]);
    }
    repo.write("Assets/a.lua", "return 2\n");
    let made = commit(&repo, &["Assets/a.lua"], None);
    assert!(
        matches!(made, Ok(Committed::Made { note: None, .. })),
        "{made:?}"
    );
    assert!(repo
        .text(&["cat-file", "commit", "HEAD"])
        .contains("gpgsig "));
    fs::remove_file(&key).unwrap();
    let head = repo.head();
    repo.write("Assets/a.lua", "return 3\n");
    let made = commit(&repo, &["Assets/a.lua"], None);
    eprintln!("{made:?}");
    assert!(matches!(made, Err(Failure::NotCommitted(_))), "{made:?}");
    assert_eq!(repo.head(), head);
    assert_eq!(repo.staged(), Vec::<String>::new());
}

/// A hook, or a terminal beside it, tidies away what no branch holds.
#[cfg(unix)]
#[test]
fn objects_tidied_away_meanwhile_make_no_broken_commit() {
    for script in [
        "git gc -q --prune=now",
        "unset GIT_INDEX_FILE; git gc -q --prune=now",
    ] {
        let Some(repo) = Repo::new() else { return };
        repo.hook("pre-commit", script);
        repo.write("Assets/a.lua", "return 'pruned'\n");
        let head = repo.head();
        let result = with_hooks(&repo, &["Assets/a.lua"], &never());
        eprintln!("{script}: {result:?}");
        repo.run(&["fsck", "--strict"]);
        if !matches!(result, Ok(Committed::Made { .. })) {
            assert_eq!(repo.head(), head);
        }
        // What `git commit` makes of it.
        repo.write("Assets/a.lua", "return 'pruned too'\n");
        let theirs = super::tests::setup(
            &repo.git,
            &repo.top,
            &["commit", "-q", "-m", "x", "--", "game/Assets/a.lua"],
        );
        eprintln!("git: {theirs}");
    }
}

/// `git merge --no-commit` lets go of the staged files before it writes
/// `MERGE_HEAD`: the pane can take the lock between the two.
#[cfg(unix)]
#[test]
fn a_merge_that_began_just_before_the_lock_stops_the_commit() {
    use std::os::unix::fs::PermissionsExt;
    let Some(mut repo) = Repo::new() else { return };
    let git = repo.top.join(".git");
    let program = repo.root.path().join("merging-git");
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in *porcelain=v2*) [ -e '{0}/index.lock' ] && \
         cp '{0}/refs/heads/main' '{0}/MERGE_HEAD' && echo merge > '{0}/MERGE_MSG';; esac\n\
         exec git \"$@\"\n",
        git.display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    repo.git.program = program.into();
    repo.write("Assets/a.lua", "return 2\n");
    let result = commit(&repo, &["Assets/a.lua"], None);
    assert!(git.join("MERGE_HEAD").exists());
    assert_eq!(result, Err(Failure::Busy(Busy::Merge)));
    assert!(git.join("MERGE_MSG").exists());
}
