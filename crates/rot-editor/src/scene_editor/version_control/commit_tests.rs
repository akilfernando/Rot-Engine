//! Commits in throwaway repositories: only the ticked files, and nothing
//! when anything stands in the way.
use super::super::tests::{isolated_git, printed, setup};
use super::super::Busy;
use super::*;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub(crate) fn never() -> AtomicBool {
    AtomicBool::new(false)
}

/// A repository with other files beside the project, which is `game` in it.
pub(crate) struct Repo {
    pub root: tempfile::TempDir,
    pub git: Git,
    pub top: PathBuf,
    pub project: PathBuf,
}

impl Repo {
    /// Without a commit yet.
    pub fn empty() -> Option<Self> {
        let root = tempfile::tempdir().unwrap();
        let git = isolated_git(root.path())?;
        let top = root.path().join("repo");
        let project = top.join("game");
        fs::create_dir_all(project.join("Assets")).unwrap();
        assert!(setup(&git, &top, &["init", "-q", "-b", "main"]));
        Some(Self {
            root,
            git,
            top,
            project,
        })
    }

    /// With `Assets/a.lua`, `Assets/b.lua` and `other.txt` committed.
    pub fn new() -> Option<Self> {
        let repo = Self::empty()?;
        repo.write("Assets/a.lua", "return 1\n");
        repo.write("Assets/b.lua", "return 1\n");
        fs::write(repo.top.join("other.txt"), "1\n").unwrap();
        repo.run(&["add", "-A"]);
        repo.run(&["commit", "-q", "-m", "start"]);
        Some(repo)
    }

    pub fn write(&self, path: &str, text: &str) {
        let path = self.project.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Runs Git at the top folder.
    pub fn run(&self, args: &[&str]) {
        assert!(setup(&self.git, &self.top, args), "{args:?}");
    }

    pub fn text(&self, args: &[&str]) -> String {
        printed(&self.git, &self.top, args)
    }

    pub fn head(&self) -> String {
        self.text(&["rev-parse", "HEAD"])
    }

    /// The files the last commit changed.
    pub fn committed(&self) -> Vec<String> {
        self.lines(&[
            "show",
            "--no-renames",
            "--name-only",
            "--format=",
            "-z",
            "HEAD",
        ])
    }

    pub fn staged(&self) -> Vec<String> {
        self.lines(&["diff", "--cached", "--no-renames", "--name-only", "-z"])
    }

    fn lines(&self, args: &[&str]) -> Vec<String> {
        self.text(args)
            .split('\0')
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    }

    fn commit(&self, files: &[&str]) -> Result<Committed, Failure> {
        self.commit_approved(files, None)
    }

    fn commit_approved(
        &self,
        files: &[&str],
        approved: Option<&str>,
    ) -> Result<Committed, Failure> {
        let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
        self.git
            .commit(&self.project, &files, None, "The gate", approved, &never())
    }

    #[cfg(unix)]
    pub fn hook(&self, name: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let hooks = self.top.join(".git/hooks");
        fs::create_dir_all(&hooks).unwrap();
        let hook = hooks.join(name);
        fs::write(&hook, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        hook
    }

    /// Answers the question about the hooks and commits.
    #[cfg(unix)]
    fn commit_with_hooks(&self, files: &[&str]) -> Result<Committed, Failure> {
        let Ok(Committed::Ask(hooks)) = self.commit(files) else {
            panic!("no question")
        };
        self.commit_approved(files, Some(&hooks.fingerprint))
    }
}

fn made(result: Result<Committed, Failure>) -> String {
    match result {
        Ok(Committed::Made { id, note: None }) => id,
        other => panic!("{other:?}"),
    }
}

#[test]
fn only_the_ticked_files_go_in_and_other_staged_files_stay_staged() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    repo.write("Assets/b.lua", "return 2\n");
    repo.write("Assets/new.lua", "return {}\n");
    repo.write("Assets/also new.lua", "return {}\n");
    fs::write(repo.top.join("other.txt"), "2\n").unwrap();
    // Staged by hand, inside the project and beside it.
    repo.run(&[
        "add",
        "other.txt",
        "game/Assets/b.lua",
        "game/Assets/also new.lua",
    ]);
    let before = repo.head();
    let id = made(repo.commit(&["Assets/a.lua", "Assets/new.lua"]));
    assert_eq!(id, repo.head().trim());
    assert_ne!(id, before.trim());
    assert_eq!(
        repo.committed(),
        ["game/Assets/a.lua", "game/Assets/new.lua"]
    );
    assert_eq!(
        repo.staged(),
        ["game/Assets/also new.lua", "game/Assets/b.lua", "other.txt"]
    );
    assert_eq!(repo.text(&["log", "-1", "--format=%s"]).trim(), "The gate");
    assert_eq!(repo.text(&["show", "HEAD:game/Assets/a.lua"]), "return 2\n");
}

#[test]
fn a_moved_asset_goes_in_with_its_sidecar_under_both_names() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua.rotmeta", "{ \"id\": \"a-script\" }\n");
    repo.write("Assets/b.lua.rotmeta", "{ \"id\": \"b-script\" }\n");
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "sidecars"]);
    fs::create_dir(repo.project.join("Assets/Doors")).unwrap();
    for file in ["a.lua", "a.lua.rotmeta"] {
        fs::rename(
            repo.project.join("Assets").join(file),
            repo.project.join("Assets/Doors").join(file),
        )
        .unwrap();
    }
    // The other one was moved with Git, which stages it.
    for file in ["b.lua", "b.lua.rotmeta"] {
        let (from, to) = (
            format!("game/Assets/{file}"),
            format!("game/Assets/c{file}"),
        );
        repo.run(&["mv", &from, &to]);
    }
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert_eq!(status.rows.len(), 2, "{:?}", status.rows);
    for (row, from, to) in [(0, "a", "Doors/a"), (1, "b", "cb")] {
        let row = &status.rows[row];
        assert_eq!(row.kind, FileStatus::Renamed, "{row:?}");
        let files: Vec<&str> = row.files.iter().map(String::as_str).collect();
        made(repo.commit(&files));
        let mut expected: Vec<String> = [from, to]
            .iter()
            .flat_map(|name| {
                [
                    format!("game/Assets/{name}.lua"),
                    format!("game/Assets/{name}.lua.rotmeta"),
                ]
            })
            .collect();
        expected.sort();
        assert_eq!(repo.committed(), expected);
    }
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert!(status.rows.is_empty(), "{:?}", status.rows);
}

#[test]
fn deleted_and_half_staged_files_go_in_as_the_folder_has_them() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    repo.run(&["add", "game/Assets/a.lua"]);
    repo.write("Assets/a.lua", "return 3\n");
    fs::remove_file(repo.project.join("Assets/b.lua")).unwrap();
    made(repo.commit(&["Assets/a.lua", "Assets/b.lua"]));
    assert_eq!(repo.committed(), ["game/Assets/a.lua", "game/Assets/b.lua"]);
    assert_eq!(repo.text(&["show", "HEAD:game/Assets/a.lua"]), "return 3\n");
    assert!(repo.staged().is_empty());
    // Taken out of the staged files but still in the folder.
    repo.run(&["rm", "-q", "--cached", "game/Assets/a.lua"]);
    repo.write("Assets/a.lua", "return 4\n");
    made(repo.commit(&["Assets/a.lua"]));
    assert_eq!(repo.text(&["show", "HEAD:game/Assets/a.lua"]), "return 4\n");
}

#[test]
fn the_first_commit_and_one_without_a_branch_take_only_the_ticked_files() {
    let Some(repo) = Repo::empty() else { return };
    repo.write("Assets/a.lua", "return 1\n");
    repo.write("Assets/b.lua", "return 1\n");
    repo.run(&["add", "game/Assets/b.lua"]);
    made(repo.commit(&["Assets/a.lua"]));
    assert_eq!(
        repo.text(&["ls-files", "--with-tree=HEAD"]).lines().count(),
        2
    );
    assert_eq!(
        repo.text(&["ls-tree", "-r", "--name-only", "HEAD"]).trim(),
        "game/Assets/a.lua"
    );
    assert_eq!(repo.staged(), ["game/Assets/b.lua"]);

    let main = repo.head();
    repo.run(&["checkout", "-q", "--detach"]);
    repo.write("Assets/a.lua", "return 2\n");
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert!(status.detached);
    made(repo.commit(&["Assets/a.lua"]));
    assert_eq!(repo.committed(), ["game/Assets/a.lua"]);
    assert_eq!(repo.text(&["rev-parse", "main"]), main);
}

#[test]
fn an_unfinished_merge_a_conflict_and_a_lock_stop_the_commit() {
    let Some(repo) = Repo::new() else { return };
    repo.run(&["checkout", "-q", "-b", "side"]);
    repo.write("Assets/a.lua", "return 'side'\n");
    repo.run(&["commit", "-q", "-a", "-m", "side"]);
    repo.run(&["checkout", "-q", "main"]);
    repo.write("Assets/a.lua", "return 'main'\n");
    repo.run(&["commit", "-q", "-a", "-m", "main"]);
    assert!(!setup(&repo.git, &repo.top, &["merge", "-q", "side"]));
    repo.write("Assets/b.lua", "return 2\n");
    let (head, status) = (repo.head(), repo.text(&["status", "--porcelain=v2"]));
    for file in ["Assets/a.lua", "Assets/b.lua"] {
        assert_eq!(repo.commit(&[file]), Err(Failure::Busy(Busy::Merge)));
    }
    // A conflict outlives the merge's own mark.
    fs::remove_file(repo.top.join(".git/MERGE_HEAD")).unwrap();
    assert_eq!(
        repo.commit(&["Assets/a.lua"]),
        Err(Failure::Conflict("Assets/a.lua".into()))
    );
    assert_eq!(repo.head(), head);
    assert_eq!(repo.text(&["status", "--porcelain=v2"]), status);

    let lock = repo.top.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let Err(Failure::Locked(named)) = repo.commit(&["Assets/b.lua"]) else {
        panic!("not locked")
    };
    assert!(named.ends_with("index.lock"), "{named}");
    assert!(lock.exists(), "the lock is another program's");
    assert_eq!(repo.head(), head);
}

/// Names Git would read as patterns, options or its own marks.
#[test]
fn a_name_is_only_a_name() {
    let Some(repo) = Repo::new() else { return };
    let mut names = vec![
        "-n.lua", "a b.lua", "Tür.lua", ".hidden", "#a.lua", "!b.lua",
    ];
    if cfg!(unix) {
        names.extend([
            "*.lua",
            ":(glob)**",
            ":!x",
            "[ab].lua",
            "line\nbreak.lua",
            "\"quoted\".lua",
            "back\\slash.lua",
        ]);
    }
    for name in &names {
        repo.write(name, "1\n");
    }
    for name in &names {
        made(repo.commit(&[name]));
        assert_eq!(repo.committed(), [format!("game/{name}")]);
    }
    for name in &names {
        repo.write(name, "2\n");
    }
    for name in &names {
        made(repo.commit(&[name]));
        assert_eq!(repo.committed(), [format!("game/{name}")]);
    }
}

#[test]
fn a_file_in_place_of_a_folder_never_brings_unticked_files_in() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/set/one.lua", "1\n");
    repo.write("Assets/set/two.lua", "1\n");
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "set"]);
    fs::remove_dir_all(repo.project.join("Assets/set")).unwrap();
    repo.write("Assets/set", "now a file\n");
    let head = repo.head();
    assert_eq!(
        repo.commit(&["Assets/set", "Assets/set/one.lua"]),
        Err(Failure::Below("Assets/set/two.lua".into()))
    );
    assert_eq!(repo.head(), head);
    made(repo.commit(&["Assets/set", "Assets/set/one.lua", "Assets/set/two.lua"]));
}

#[test]
fn a_file_that_did_not_change_or_a_missing_name_commits_nothing() {
    let Some(mut repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    let (head, before) = (repo.head(), repo.text(&["status", "--porcelain=v2"]));
    assert_eq!(
        repo.commit(&["Assets/a.lua", "Assets/b.lua"]),
        Err(Failure::NotChanged("Assets/b.lua".into()))
    );
    assert_eq!(
        repo.commit(&["../other.txt"]),
        Err(Failure::NotChanged("../other.txt".into()))
    );
    for name in ["NAME", "EMAIL"] {
        let env = repo.git.env.clone();
        repo.git
            .env
            .retain(|(key, _)| !key.to_string_lossy().ends_with(name));
        assert_eq!(repo.commit(&["Assets/a.lua"]), Err(Failure::NoIdentity));
        repo.git.env = env;
    }
    assert_eq!(repo.head(), head);
    assert_eq!(repo.text(&["status", "--porcelain=v2"]), before);
    // From the repository's settings, as from the user's.
    repo.git.env.retain(|(key, _)| {
        let key = key.to_string_lossy();
        !key.ends_with("NAME") && !key.ends_with("EMAIL")
    });
    repo.run(&["config", "user.name", "Rot Test"]);
    repo.run(&["config", "user.email", "test@example.invalid"]);
    made(repo.commit(&["Assets/a.lua"]));
}

#[cfg(unix)]
mod hooks {
    use super::*;

    #[test]
    fn a_hook_is_named_first_and_again_when_it_changed() {
        let Some(repo) = Repo::new() else { return };
        let ran = repo.root.path().join("ran");
        repo.hook("pre-commit", &format!("echo one >> '{}'", ran.display()));
        // Without the right to run it, Git passes a hook over.
        fs::write(
            repo.top.join(".git/hooks/commit-msg"),
            "#!/bin/sh\nexit 1\n",
        )
        .unwrap();
        repo.write("Assets/a.lua", "return 2\n");
        repo.write("Assets/new.lua", "return 2\n");
        let (head, before) = (repo.head(), repo.text(&["status", "--porcelain=v2"]));
        let files = ["Assets/a.lua", "Assets/new.lua"];
        let Ok(Committed::Ask(asked)) = repo.commit(&files) else {
            panic!("no question")
        };
        assert_eq!(
            asked.names,
            [("pre-commit".to_owned(), ".git/hooks/pre-commit".to_owned())]
        );
        assert!(!ran.exists());
        assert_eq!(repo.head(), head);
        assert_eq!(repo.text(&["status", "--porcelain=v2"]), before);

        // The answer was about another text.
        repo.hook("pre-commit", &format!("echo two >> '{}'", ran.display()));
        let Ok(Committed::Ask(again)) = repo.commit_approved(&files, Some(&asked.fingerprint))
        else {
            panic!("no question")
        };
        assert_ne!(again.fingerprint, asked.fingerprint);
        assert!(!ran.exists());
        made(repo.commit_approved(&files, Some(&again.fingerprint)));
        assert_eq!(fs::read_to_string(&ran).unwrap(), "two\n");
        assert_eq!(repo.committed().len(), 2);
    }

    #[test]
    fn hooks_from_another_folder_and_from_the_settings_are_named() {
        let Some(repo) = Repo::new() else { return };
        let ran = repo.root.path().join("ran");
        let hook = repo.hook("pre-commit", &format!("echo file >> '{}'", ran.display()));
        fs::create_dir(repo.top.join("tools")).unwrap();
        fs::rename(hook, repo.top.join("tools/pre-commit")).unwrap();
        repo.run(&["config", "core.hooksPath", "tools"]);
        let command = format!("echo named >> '{}'", ran.display());
        repo.run(&["config", "hook.check.command", &command]);
        repo.run(&["config", "hook.check.event", "pre-commit"]);
        repo.run(&["config", "hook.push.command", "exit 1"]);
        repo.run(&["config", "hook.push.event", "pre-push"]);
        repo.write("Assets/a.lua", "return 2\n");
        let Ok(Committed::Ask(asked)) = repo.commit(&["Assets/a.lua"]) else {
            panic!("no question")
        };
        assert_eq!(
            asked.names,
            [
                ("pre-commit".to_owned(), "tools/pre-commit".to_owned()),
                ("pre-commit".to_owned(), command)
            ]
        );
        assert!(!ran.exists());
        repo.run(&["config", "hook.check.enabled", "false"]);
        let Ok(Committed::Ask(fewer)) = repo.commit(&["Assets/a.lua"]) else {
            panic!("no question")
        };
        assert_eq!(fewer.names.len(), 1);
        made(repo.commit_approved(&["Assets/a.lua"], Some(&fewer.fingerprint)));
        assert_eq!(fs::read_to_string(&ran).unwrap(), "file\n");
    }

    #[test]
    fn a_hook_that_fails_makes_no_commit_and_its_words_are_shown() {
        let Some(repo) = Repo::new() else { return };
        repo.hook("pre-commit", "echo 'The gate has no hinge.'\nexit 1");
        repo.write("Assets/a.lua", "return 2\n");
        repo.write("Assets/new.lua", "return 2\n");
        let (head, before) = (repo.head(), repo.text(&["status", "--porcelain=v2"]));
        let result = repo.commit_with_hooks(&["Assets/a.lua", "Assets/new.lua"]);
        assert_eq!(
            result,
            Err(Failure::NotCommitted("The gate has no hinge.".into()))
        );
        assert_eq!(repo.head(), head);
        // The new file is as unknown to Git as it was.
        assert_eq!(repo.text(&["status", "--porcelain=v2"]), before);
    }

    #[test]
    fn a_hook_that_never_ends_is_stopped_with_all_it_started() {
        let Some(mut repo) = Repo::new() else { return };
        let started = repo.root.path().join("started");
        repo.hook(
            "pre-commit",
            &format!("sleep 600 &\necho $! > '{}'\nwait", started.display()),
        );
        repo.write("Assets/a.lua", "return 2\n");
        repo.write("Assets/new.lua", "return 2\n");
        let (head, before) = (repo.head(), repo.text(&["status", "--porcelain=v2"]));
        repo.git.commit_timeout = Duration::from_secs(3);
        let result = repo.commit_with_hooks(&["Assets/a.lua", "Assets/new.lua"]);
        assert_eq!(result, Err(Failure::TimedOut(repo.git.commit_timeout)));
        assert_eq!(repo.head(), head);
        assert_eq!(repo.text(&["status", "--porcelain=v2"]), before);
        assert!(!repo.top.join(".git/index.lock").exists());
        let sleeper = fs::read_to_string(started).unwrap();
        let process = PathBuf::from("/proc").join(sleeper.trim());
        let start = Instant::now();
        while cfg!(target_os = "linux") && process.join("exe").exists() {
            assert!(start.elapsed() < Duration::from_secs(60), "still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_hook_after_the_commit_cannot_make_it_look_failed() {
        let Some(mut repo) = Repo::new() else { return };
        repo.hook("post-commit", "sleep 600");
        repo.write("Assets/a.lua", "return 2\n");
        repo.git.commit_timeout = Duration::from_secs(3);
        let Ok(Committed::Made { id, note }) = repo.commit_with_hooks(&["Assets/a.lua"]) else {
            panic!("the commit is there")
        };
        assert_eq!(id, repo.head().trim());
        assert!(note.is_some());
        assert_eq!(repo.committed(), ["game/Assets/a.lua"]);
    }

    /// The list the question goes by, against what this Git runs: every hook
    /// `git help hooks` names is there and writes down that it ran.
    #[test]
    fn a_commit_runs_no_hook_that_the_question_leaves_out() {
        let Some(repo) = Repo::new() else { return };
        let ran = repo.root.path().join("ran");
        for name in [
            "applypatch-msg",
            "pre-applypatch",
            "post-applypatch",
            "pre-commit",
            "pre-merge-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
            "pre-rebase",
            "post-checkout",
            "post-merge",
            "pre-push",
            "pre-receive",
            "update",
            "proc-receive",
            "post-receive",
            "post-update",
            "reference-transaction",
            "push-to-checkout",
            "pre-auto-gc",
            "post-rewrite",
            "sendemail-validate",
            "fsmonitor-watchman",
            "p4-changelist",
            "p4-prepare-changelist",
            "p4-post-changelist",
            "p4-pre-submit",
            "post-index-change",
        ] {
            repo.hook(name, &format!("echo {name} >> '{}'", ran.display()));
        }
        repo.write("Assets/a.lua", "return 2\n");
        repo.write("Assets/new.lua", "return 2\n");
        let files = ["Assets/a.lua", "Assets/new.lua"];
        let Ok(Committed::Ask(asked)) = repo.commit(&files) else {
            panic!("no question")
        };
        assert!(!ran.exists(), "{:?}", fs::read_to_string(&ran));
        made(repo.commit_approved(&files, Some(&asked.fingerprint)));
        let named: HashSet<&str> = asked
            .names
            .iter()
            .map(|(event, _)| event.as_str())
            .collect();
        let ran = fs::read_to_string(ran).unwrap();
        let ran: HashSet<&str> = ran.lines().collect();
        assert!(ran.is_subset(&named), "{ran:?} but asked about {named:?}");
        assert!(ran.contains("pre-commit") && ran.contains("post-commit"));
    }

    #[test]
    fn a_signing_program_of_the_repository_refuses_the_commit() {
        use super::super::super::tests::marker_program;
        let Some(repo) = Repo::new() else { return };
        let (marker, program) = marker_program(repo.root.path(), "sign");
        repo.write("Assets/a.lua", "return 2\n");
        repo.run(&["config", "commit.gpgSign", "true"]);
        let head = repo.head();
        for key in [
            "gpg.program",
            "gpg.ssh.program",
            "gpg.ssh.defaultKeyCommand",
            "filter.x.smudge",
        ] {
            repo.run(&["config", key, &program]);
            // Reading goes on, and says nothing about it.
            assert!(repo.git.status(&repo.project, &never()).is_ok());
            let Err(Failure::Refused(named)) = repo.commit(&["Assets/a.lua"]) else {
                panic!("{key} is not refused")
            };
            assert_eq!(named.to_lowercase(), key.to_lowercase());
            repo.run(&["config", "--unset", key]);
        }
        assert!(!marker.exists());
        // The user's own program signs, and its failure is not passed over.
        let settings = repo.root.path().join("user-settings");
        fs::write(&settings, format!("[gpg]\n\tprogram = {program}\n")).unwrap();
        let mut git = repo.git.clone();
        for (key, value) in &mut git.env {
            if key == "GIT_CONFIG_GLOBAL" {
                *value = settings.clone().into();
            }
        }
        let files = ["Assets/a.lua".to_owned()];
        let result = git.commit(&repo.project, &files, None, "The gate", None, &never());
        assert!(
            matches!(result, Err(Failure::NotCommitted(_))),
            "{result:?}"
        );
        assert!(marker.exists());
        assert_eq!(repo.head(), head);
    }
}

/// Git was told of a move, and the old name is a new file since.
#[test]
fn a_new_file_at_the_earlier_name_is_a_row_of_its_own() {
    let Some(repo) = Repo::new() else { return };
    repo.run(&["mv", "game/Assets/a.lua", "game/Assets/moved.lua"]);
    repo.write("Assets/a.lua", "return 'not ticked'\n");
    let status = repo.git.status(&repo.project, &never()).unwrap();
    let row = |path: &str| {
        let row = status.rows.iter().find(|row| row.path == path).unwrap();
        (row.kind, row.files.clone())
    };
    assert_eq!(
        row("Assets/moved.lua"),
        (FileStatus::New, vec!["Assets/moved.lua".to_owned()])
    );
    assert_eq!(
        row("Assets/a.lua"),
        (FileStatus::Modified, vec!["Assets/a.lua".to_owned()])
    );
    made(repo.commit(&["Assets/moved.lua"]));
    assert_eq!(repo.committed(), ["game/Assets/moved.lua"]);
    assert_eq!(repo.text(&["show", "HEAD:game/Assets/a.lua"]), "return 1\n");
    made(repo.commit(&["Assets/a.lua"]));
    assert_eq!(
        repo.text(&["show", "HEAD:game/Assets/a.lua"]),
        "return 'not ticked'\n"
    );
}

/// The same with a move that only the sidecars tell of.
#[test]
fn a_new_file_at_a_moved_assets_name_is_a_row_of_its_own() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua.rotmeta", "{ \"id\": \"asset-a\" }\n");
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "sidecar"]);
    for end in ["", ".rotmeta"] {
        fs::rename(
            repo.project.join(format!("Assets/a.lua{end}")),
            repo.project.join(format!("Assets/moved.lua{end}")),
        )
        .unwrap();
    }
    repo.write("Assets/a.lua", "return 'not ticked'\n");
    let status = repo.git.status(&repo.project, &never()).unwrap();
    let row = |path: &str| status.rows.iter().find(|row| row.path == path);
    assert!(row("Assets/a.lua").is_some(), "{:?}", status.rows);
    let moved = row("Assets/moved.lua").unwrap();
    assert!(!moved.files.contains(&"Assets/a.lua".to_owned()));
}

/// A name that is not text cannot be turned off or shown.
#[cfg(unix)]
#[test]
fn a_hook_with_a_damaged_name_refuses_the_repository() {
    use std::io::Write;
    for enabled in [false, true] {
        let Some(repo) = Repo::new() else { return };
        let ran = repo.root.path().join("ran");
        repo.write("Assets/a.lua", "return 2\n");
        repo.write("Assets/new.lua", "return 2\n");
        let mut config = fs::OpenOptions::new()
            .append(true)
            .open(repo.top.join(".git/config"))
            .unwrap();
        config.write_all(b"[hook \"a\xff\"]\n").unwrap();
        writeln!(config, "\tcommand = \"touch '{}'\"", ran.display()).unwrap();
        writeln!(config, "\tevent = pre-commit\n\tevent = post-index-change").unwrap();
        if enabled {
            config
                .write_all(b"[hook \"a\xfe\"]\n\tenabled = false\n")
                .unwrap();
        }
        drop(config);
        let head = repo.head();
        let result = repo.commit(&["Assets/a.lua", "Assets/new.lua"]);
        assert!(matches!(result, Err(Failure::Refused(_))), "{result:?}");
        assert!(!ran.exists());
        assert_eq!(repo.head(), head);
    }
}

#[cfg(unix)]
#[test]
fn a_changed_script_of_a_named_hook_asks_again() {
    let Some(repo) = Repo::new() else { return };
    repo.write("check.sh", "exit 0\n");
    repo.run(&["config", "hook.check.command", "sh game/check.sh"]);
    repo.run(&["config", "hook.check.event", "pre-commit"]);
    repo.write("Assets/a.lua", "return 2\n");
    let ask = || match repo.commit(&["Assets/a.lua"]) {
        Ok(Committed::Ask(hooks)) => hooks.fingerprint,
        other => panic!("no question: {other:?}"),
    };
    let first = ask();
    assert_eq!(ask(), first);
    repo.write("check.sh", "exit 1\n");
    assert_ne!(ask(), first);
}
