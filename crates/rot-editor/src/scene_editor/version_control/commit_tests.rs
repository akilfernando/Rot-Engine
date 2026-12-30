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
        self.commit_agreed(
            files,
            Agreed {
                before: approved,
                now: None,
            },
        )
    }

    fn commit_agreed(&self, files: &[&str], agreed: Agreed<'_>) -> Result<Committed, Failure> {
        let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
        let gate = Gate::default();
        self.git.commit(
            &self.project,
            &files,
            None,
            "The gate",
            agreed,
            &never(),
            &gate,
        )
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
        let agreed = Agreed {
            before: None,
            now: Some(&hooks.fingerprint),
        };
        self.commit_agreed(files, agreed)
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
    // Taken out of Git but still in the folder: the commit lets go of it,
    // and it is a new file after that.
    repo.run(&["rm", "-q", "--cached", "game/Assets/a.lua"]);
    repo.write("Assets/a.lua", "return 4\n");
    made(repo.commit(&["Assets/a.lua"]));
    assert_eq!(repo.text(&["ls-tree", "-r", "HEAD", "game"]), "");
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert_eq!(status.file("Assets/a.lua"), Some(FileStatus::New));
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
        // A shell's programs in the background take no notice of it.
        repo.git.hook_grace.interrupt = Duration::from_millis(100);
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
        let agreed = Agreed::default();
        let gate = Gate::default();
        let result = git.commit(
            &repo.project,
            &files,
            None,
            "The gate",
            agreed,
            &never(),
            &gate,
        );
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
        (FileStatus::Deleted, vec!["Assets/a.lua".to_owned()])
    );
    made(repo.commit(&["Assets/moved.lua"]));
    assert_eq!(repo.committed(), ["game/Assets/moved.lua"]);
    assert_eq!(repo.text(&["show", "HEAD:game/Assets/a.lua"]), "return 1\n");
    // The staged files let go of the name; the file there now is new.
    for _ in 0..2 {
        made(repo.commit(&["Assets/a.lua"]));
        assert_eq!(repo.committed(), ["game/Assets/a.lua"]);
    }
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

fn row_files(repo: &Repo, path: &str) -> Vec<String> {
    let status = repo.git.status(&repo.project, &never()).unwrap();
    let row = status.rows.iter().find(|row| row.path == path);
    row.unwrap_or_else(|| panic!("no row {path}: {:?}", status.rows))
        .files
        .clone()
}

/// `git rm --cached` with a new line in `.gitignore` is how a file is taken
/// out of Git and kept on the computer. The pane lists it as deleted.
#[test]
fn a_file_taken_out_of_git_is_not_committed_again() {
    let Some(repo) = Repo::new() else { return };
    repo.write("secret.env", "PASSWORD=old\n");
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "oops"]);
    repo.run(&["rm", "-q", "--cached", "game/secret.env"]);
    repo.write(".gitignore", "secret.env\n");
    repo.write("secret.env", "PASSWORD=the new one\n");
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert_eq!(status.file("secret.env"), Some(FileStatus::Deleted));
    let result = repo.commit(&[".gitignore", "secret.env"]);
    let tree = repo.text(&["ls-tree", "-r", "--name-only", "HEAD"]);
    if tree.contains("secret.env") {
        panic!(
            "{result:?}\nin HEAD: {:?}\nstaged removal still there: {:?}",
            repo.text(&["show", "HEAD:game/secret.env"]),
            repo.staged()
        );
    }
}

/// `split_moves` leaves out moves that change only the case.
#[cfg(target_os = "linux")]
#[test]
fn a_new_file_at_a_name_that_differs_in_case_needs_its_own_tick() {
    let Some(repo) = Repo::new() else { return };
    if repo.project.join("Assets/A.LUA").exists() {
        eprintln!("skipping: the two names are one file here");
        return;
    }
    repo.run(&["mv", "game/Assets/a.lua", "game/Assets/A.lua"]);
    repo.write("Assets/a.lua", "return 'not ticked'\n");
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert!(status.rows.iter().any(|row| row.path == "Assets/a.lua"));
    let files = row_files(&repo, "Assets/A.lua");
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let result = repo.commit(&files);
    let lower = std::process::Command::new("git")
        .args(["show", "HEAD:game/Assets/a.lua"])
        .current_dir(&repo.top)
        .envs(repo.git.env.iter().map(|(key, value)| (key, value)))
        .output()
        .unwrap();
    let lower = String::from_utf8_lossy(&lower.stdout).into_owned();
    assert_ne!(lower, "return 'not ticked'\n", "{files:?} {result:?}");
}

/// Git pairs a deleted sidecar with any new one that reads alike.
#[test]
fn a_new_asset_does_not_take_another_assets_sidecar_along() {
    let Some(repo) = Repo::new() else { return };
    let sidecar = |id: &str| {
        format!(
            "{{\n  \"id\": \"{id}\",\n  \"kind\": \"texture\",\n  \"filter\": \"linear\",\n  \
             \"wrap\": \"repeat\",\n  \"mipmaps\": true,\n  \"max_size\": 2048\n}}\n"
        )
    };
    repo.write("Assets/tree.png", "tree tree tree");
    repo.write("Assets/tree.png.rotmeta", &sidecar("aaaaaaaa"));
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "tree"]);
    fs::remove_file(repo.project.join("Assets/tree.png")).unwrap();
    fs::remove_file(repo.project.join("Assets/tree.png.rotmeta")).unwrap();
    repo.write("Assets/car.png", "0123456789");
    repo.write("Assets/car.png.rotmeta", &sidecar("bbbbbbbb"));
    repo.run(&["add", "-A"]);
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert!(status.rows.iter().any(|row| row.path == "Assets/tree.png"));
    let files = row_files(&repo, "Assets/car.png");
    let names: Vec<&str> = files.iter().map(String::as_str).collect();
    repo.commit(&names).unwrap();
    assert_eq!(
        repo.committed(),
        ["game/Assets/car.png", "game/Assets/car.png.rotmeta"],
        "{:?}",
        status.rows
    );
}

/// A folder moved out of the project with a link left in its place.
#[cfg(unix)]
#[test]
fn a_link_in_place_of_a_folder_goes_in_as_a_link() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/doors/gate.lua", "return 1\n");
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "doors"]);
    let outside = repo.root.path().join("outside");
    fs::rename(repo.project.join("Assets/doors"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, repo.project.join("Assets/doors")).unwrap();
    fs::write(outside.join("gate.lua"), "text from outside the project\n").unwrap();
    let result = repo.commit(&["Assets/doors", "Assets/doors/gate.lua"]);
    let tree = repo.text(&["ls-tree", "-r", "HEAD", "game/Assets"]);
    assert!(tree.contains("120000"), "{result:?}\n{tree}");
}

/// The other direction of `Below`: the ticked file is below an unticked one.
#[test]
fn a_folder_in_place_of_a_file_never_brings_the_unticked_file_in() {
    let Some(repo) = Repo::new() else { return };
    fs::remove_file(repo.project.join("Assets/a.lua")).unwrap();
    repo.write("Assets/a.lua/x.lua", "return 'x'\n");
    let head = repo.head();
    assert_eq!(
        repo.commit(&["Assets/a.lua/x.lua"]),
        Err(Failure::Below("Assets/a.lua".into()))
    );
    assert_eq!(repo.head(), head);
    made(repo.commit(&["Assets/a.lua", "Assets/a.lua/x.lua"]));
    assert_eq!(
        repo.committed(),
        ["game/Assets/a.lua", "game/Assets/a.lua/x.lua"]
    );
}

/// The question is said to cover a script that the command names.
#[cfg(unix)]
#[test]
fn a_changed_script_never_runs_on_an_answer_kept_from_before() {
    let mut missed = Vec::new();
    for command in [
        "./check.sh",
        "./check.sh; true",
        "sh -c 'cd game && ./own.sh'",
        "sh ./check.sh>/dev/null",
        "$PWD/check.sh",
    ] {
        let Some(repo) = Repo::new() else { return };
        for file in [repo.top.join("check.sh"), repo.project.join("own.sh")] {
            use std::os::unix::fs::PermissionsExt;
            fs::write(&file, "#!/bin/sh\ntrue\n").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        }
        repo.run(&["add", "-A"]);
        repo.run(&["commit", "-q", "-m", "scripts"]);
        repo.run(&["config", "hook.check.command", command]);
        repo.run(&["config", "hook.check.event", "pre-commit"]);
        repo.write("Assets/a.lua", "return 2\n");
        let Ok(Committed::Ask(asked)) = repo.commit(&["Assets/a.lua"]) else {
            panic!("no question: {command}")
        };
        let ran = repo.root.path().join("ran");
        let script = format!("#!/bin/sh\necho ran > '{}'\n", ran.display());
        fs::write(repo.top.join("check.sh"), &script).unwrap();
        fs::write(repo.project.join("own.sh"), &script).unwrap();
        let _ = repo.commit_approved(&["Assets/a.lua"], Some(&asked.fingerprint));
        if ran.exists() {
            missed.push(command);
        }
    }
    assert!(missed.is_empty(), "changed scripts ran unasked: {missed:?}");
}

/// Only where names that differ in case are one file (Windows, macOS, or a
/// folder made so). Does nothing elsewhere.
#[test]
fn a_move_that_changes_only_the_case_is_committed_where_case_does_not_matter() {
    let Some(repo) = Repo::new() else { return };
    if !repo.project.join("Assets/A.LUA").exists() {
        eprintln!("skipping: names differ by case here");
        return;
    }
    repo.run(&["mv", "game/Assets/a.lua", "game/Assets/A.lua"]);
    let files = row_files(&repo, "Assets/A.lua");
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let result = repo.commit(&files);
    let tree = repo.text(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(
        tree.contains("game/Assets/A.lua") && !tree.contains("game/Assets/a.lua"),
        "{result:?}\n{tree}\n{}",
        repo.text(&["status", "--porcelain"])
    );
}

/// `update-index --replace` drops what was staged below a new file's name,
/// and only the new file is taken out again when no commit follows.
#[cfg(unix)]
#[test]
fn a_commit_that_fails_leaves_the_staged_files_as_they_were() {
    let Some(repo) = Repo::new() else { return };
    repo.write(
        "Assets/doors/gate.lua",
        "return 'staged and nowhere else'\n",
    );
    repo.run(&["add", "-A"]);
    fs::remove_dir_all(repo.project.join("Assets/doors")).unwrap();
    repo.write("Assets/doors", "a file\n");
    repo.hook("pre-commit", "exit 1");
    let before = repo.text(&["ls-files", "--stage"]);
    let both = ["Assets/doors", "Assets/doors/gate.lua"];
    let only_staged = Err(Failure::OnlyStaged(both[1].into()));
    assert_eq!(repo.commit(&both), only_staged);
    assert_eq!(repo.text(&["ls-files", "--stage"]), before);
    // A hook that fails, with another file staged and gone.
    repo.write("Assets/a.lua", "return 2\n");
    let result = repo.commit_with_hooks(&["Assets/a.lua"]);
    assert!(
        matches!(result, Err(Failure::NotCommitted(_))),
        "{result:?}"
    );
    assert_eq!(repo.text(&["ls-files", "--stage"]), before);
}

/// What a hook adds to the commit was not ticked by anybody.
#[cfg(unix)]
#[test]
fn a_hook_that_changes_what_goes_in_stops_the_commit() {
    let Some(repo) = Repo::new() else { return };
    repo.hook(
        "pre-commit",
        "echo '-- tidy' >> game/Assets/b.lua\ngit add game/Assets/b.lua",
    );
    repo.write("Assets/a.lua", "return 2\n");
    let (head, index) = (repo.head(), repo.text(&["ls-files", "--stage"]));
    assert_eq!(
        repo.commit_with_hooks(&["Assets/a.lua"]),
        Err(Failure::Failed(
            Text::VersionControlHookAdded.plain().into()
        ))
    );
    assert_eq!(repo.head(), head);
    assert_eq!(repo.text(&["ls-files", "--stage"]), index);
}

/// Hooks see the files that go in, the message and who commits, as with
/// `git commit`, and can change the message.
#[cfg(unix)]
#[test]
fn hooks_see_what_a_commit_shows_them() {
    let seen = |ours: bool| {
        let repo = Repo::new()?;
        let file = repo.root.path().join("seen");
        let note = |text: &str| format!("{text} >> '{}'", file.display());
        let who = note("echo \"$GIT_AUTHOR_NAME <$GIT_AUTHOR_EMAIL> $GIT_EDITOR $PWD\"");
        let who = who.replace("$PWD", "$(git rev-parse --show-prefix)");
        let files = note("git diff --cached --name-status");
        let changed = note("git diff --name-only");
        repo.hook("pre-commit", &format!("{who}\n{files}\n{changed}"));
        let args = note("echo \"$# $2 $(cat \"$1\")\"");
        repo.hook("prepare-commit-msg", &args);
        repo.hook(
            "commit-msg",
            &format!("{args}\necho 'Signed: hook' >> \"$1\""),
        );
        repo.hook(
            "post-commit",
            &note("{ git log -1 --format=%B; git status --short; }"),
        );
        repo.write("Assets/a.lua", "return 2\n");
        repo.write("Assets/b.lua", "return 'staged'\n");
        repo.run(&["add", "game/Assets/b.lua"]);
        repo.write("Assets/new.lua", "return 2\n");
        if ours {
            made(repo.commit_with_hooks(&["Assets/a.lua", "Assets/new.lua"]));
        } else {
            repo.run(&["add", "-N", "game/Assets/new.lua"]);
            let files = ["game/Assets/a.lua", "game/Assets/new.lua"];
            repo.run(&["commit", "-q", "-m", "The gate", "--", files[0], files[1]]);
        }
        let log = ["log", "-1", "--format=%an %ae %cn %ce%n%B"];
        Some((
            fs::read_to_string(file).unwrap(),
            repo.text(&log),
            repo.staged(),
        ))
    };
    let (Some(ours), Some(theirs)) = (seen(true), seen(false)) else {
        return;
    };
    assert!(ours.0.contains("Signed: hook"), "{}", ours.0);
    assert_eq!(ours, theirs);
}

/// Conflicts beside the project stop a commit too: Git would not commit
/// either.
#[test]
fn a_conflict_outside_the_project_stops_the_commit() {
    let Some(repo) = Repo::new() else { return };
    repo.run(&["checkout", "-q", "-b", "side"]);
    fs::write(repo.top.join("other.txt"), "side\n").unwrap();
    repo.run(&["commit", "-q", "-a", "-m", "side"]);
    repo.run(&["checkout", "-q", "main"]);
    fs::write(repo.top.join("other.txt"), "main\n").unwrap();
    repo.run(&["commit", "-q", "-a", "-m", "main"]);
    assert!(!setup(&repo.git, &repo.top, &["merge", "-q", "side"]));
    fs::remove_file(repo.top.join(".git/MERGE_HEAD")).unwrap();
    repo.write("Assets/a.lua", "return 2\n");
    assert_eq!(
        repo.commit(&["Assets/a.lua"]),
        Err(Failure::Conflict("other.txt".into()))
    );
}

/// Files that only look alike are no move, whatever Git's settings say.
#[test]
fn only_a_certain_move_is_one_row() {
    let Some(repo) = Repo::new() else { return };
    let long = "return 'a long line that both of them hold'\n".repeat(20);
    repo.write("Assets/same.lua", &format!("{long}-- same\n"));
    repo.write("Assets/like.lua", &format!("{long}-- like\n"));
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "long"]);
    repo.run(&["config", "status.renames", "copies"]);
    repo.run(&["mv", "game/Assets/same.lua", "game/Assets/moved.lua"]);
    repo.run(&["rm", "-q", "game/Assets/like.lua"]);
    repo.write("Assets/other.lua", &format!("{long}-- other\n"));
    repo.run(&["add", "-A"]);
    let status = repo.git.status(&repo.project, &never()).unwrap();
    let rows: Vec<_> = status.rows.iter().map(|r| (&r.path[..], r.kind)).collect();
    assert_eq!(
        rows,
        [
            ("Assets/like.lua", FileStatus::Deleted),
            ("Assets/moved.lua", FileStatus::Renamed),
            ("Assets/other.lua", FileStatus::New),
        ]
    );
    assert_eq!(status.rows[1].from.as_deref(), Some("Assets/same.lua"));
    assert_eq!(status.file("Assets/moved.lua"), Some(FileStatus::Renamed));
}

/// A file changed in the same moment as Git last looked, to a text as long
/// as before: only the time of the list of staged files gives it away.
#[test]
fn a_change_in_the_same_moment_is_seen_and_stays_seen() {
    let Some(repo) = Repo::new() else { return };
    // Its other time stamp cannot be set by hand.
    repo.run(&["config", "core.trustctime", "false"]);
    let moment = std::time::SystemTime::now() - Duration::from_secs(100);
    let stamp = |path: PathBuf| {
        let file = fs::OpenOptions::new().append(true).open(path).unwrap();
        file.set_modified(moment).unwrap();
    };
    let files = ["Assets/a.lua", "Assets/b.lua"].map(|file| repo.project.join(file));
    files.iter().cloned().for_each(stamp);
    repo.run(&["update-index", "--refresh"]);
    for file in &files {
        fs::write(file, "return 2\n").unwrap();
        stamp(file.clone());
    }
    stamp(repo.top.join(".git/index"));
    let status = || repo.git.status(&repo.project, &never()).unwrap();
    assert_eq!(status().changes.len(), 2);
    made(repo.commit(&["Assets/b.lua"]));
    assert_eq!(repo.committed(), ["game/Assets/b.lua"]);
    let left = status();
    assert_eq!(left.changes.len(), 1, "{left:?}");
    made(repo.commit(&["Assets/a.lua"]));
}

/// Were the staged files to stay behind the branch, the next commit made in
/// another program would undo this one.
#[cfg(unix)]
#[test]
fn staged_files_that_cannot_follow_the_commit_are_named() {
    let Some(repo) = Repo::new() else { return };
    let git = repo.top.join(".git");
    // Nothing takes the place of a folder.
    repo.hook(
        "reference-transaction",
        &format!(
            "[ \"$1\" = committed ] || exit 0\ncd '{}' && mv index saved && mkdir index",
            git.display()
        ),
    );
    repo.write("Assets/a.lua", "return 2\n");
    let Ok(Committed::Made { id, note }) = repo.commit_with_hooks(&["Assets/a.lua"]) else {
        panic!("the commit is there")
    };
    let note = note.unwrap();
    assert!(note.contains("git reset"), "{note}");
    assert!(!git.join("index.lock").exists());
    fs::remove_dir(git.join("index")).unwrap();
    fs::rename(git.join("saved"), git.join("index")).unwrap();
    fs::remove_file(git.join("hooks/reference-transaction")).unwrap();
    assert_eq!(repo.head().trim(), id);
    assert_eq!(repo.staged(), ["game/Assets/a.lua"]);
    repo.run(&["reset", "-q"]);
    assert_eq!(repo.text(&["status", "--porcelain"]), "");
}

/// A hook can write another one, or a program can while a hook runs.
#[cfg(unix)]
#[test]
fn a_hook_that_appears_during_the_commit_does_not_run() {
    let Some(repo) = Repo::new() else { return };
    let ran = repo.root.path().join("ran");
    let hooks = repo.top.join(".git/hooks");
    let writes = |name: &str| {
        let hook = hooks.join(name);
        let (hook, ran) = (hook.display(), ran.display());
        format!("printf '#!/bin/sh\\ntouch \"{ran}\"\\n' > '{hook}'; chmod +x '{hook}'")
    };
    repo.hook("pre-commit", &writes("commit-msg"));
    repo.write("Assets/a.lua", "return 2\n");
    let head = repo.head();
    assert_eq!(
        repo.commit_with_hooks(&["Assets/a.lua"]),
        Err(Failure::Failed(
            Text::VersionControlHooksChanged.plain().into()
        ))
    );
    assert_eq!(repo.head(), head);
    assert!(hooks.join("commit-msg").exists() && !ran.exists());
    // One that comes with the commit itself.
    fs::remove_file(hooks.join("commit-msg")).unwrap();
    fs::remove_file(hooks.join("pre-commit")).unwrap();
    let late = format!(
        "[ \"$1\" = committed ] || exit 0\n{}",
        writes("post-commit")
    );
    repo.hook("reference-transaction", &late);
    let Ok(Committed::Made { note, .. }) = repo.commit_with_hooks(&["Assets/a.lua"]) else {
        panic!("the commit is there")
    };
    assert_eq!(
        note.as_deref(),
        Some(Text::VersionControlHooksLeftOut.plain())
    );
    assert!(hooks.join("post-commit").exists() && !ran.exists());
}

/// Such a repository keeps no file for them.
#[test]
fn an_unfinished_step_stops_a_commit_where_branches_are_no_files() {
    for (name, busy) in [
        ("CHERRY_PICK_HEAD", Busy::CherryPick),
        ("REVERT_HEAD", Busy::Revert),
    ] {
        let Some(repo) = Repo::new() else { return };
        let to = ["refs", "migrate", "--ref-format=reftable"];
        if !setup(&repo.git, &repo.top, &to) {
            eprintln!("skipping: this Git keeps every branch in a file");
            return;
        }
        repo.write("Assets/a.lua", "return 2\n");
        repo.run(&["update-ref", name, "HEAD"]);
        assert!(!repo.top.join(".git").join(name).exists());
        assert_eq!(repo.commit(&["Assets/a.lua"]), Err(Failure::Busy(busy)));
        repo.run(&["update-ref", "-d", name]);
        made(repo.commit(&["Assets/a.lua"]));
    }
}

/// A check that writes much says at the end why it failed.
#[cfg(unix)]
#[test]
fn the_end_of_a_long_hooks_words_is_shown() {
    let Some(repo) = Repo::new() else { return };
    repo.hook(
        "pre-commit",
        "yes 'one more test' | head -c 300000\necho 'The gate has no hinge.'\nexit 1",
    );
    repo.write("Assets/a.lua", "return 2\n");
    let Err(Failure::NotCommitted(said)) = repo.commit_with_hooks(&["Assets/a.lua"]) else {
        panic!("the hook failed")
    };
    assert!(said.ends_with("The gate has no hinge."), "{said}");
    assert_eq!(said.lines().count(), MAX_LINES);
}

/// Its text is in no file, and a commit would not hold it either.
#[test]
fn a_file_that_is_only_staged_is_not_dropped_by_a_commit() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    repo.write("Assets/draft.lua", "return 'a day of work'\n");
    repo.run(&["add", "game/Assets/draft.lua"]);
    fs::remove_file(repo.project.join("Assets/draft.lua")).unwrap();
    let index = repo.text(&["ls-files", "--stage"]);
    assert_eq!(
        repo.commit(&["Assets/a.lua", "Assets/draft.lua"]),
        Err(Failure::OnlyStaged("Assets/draft.lua".into()))
    );
    assert_eq!(repo.text(&["ls-files", "--stage"]), index);
    made(repo.commit(&["Assets/a.lua"]));
    assert_eq!(repo.staged(), ["game/Assets/draft.lua"]);
}

/// The next message in another program would start with an old one.
#[test]
fn a_commit_takes_a_prepared_message_away_as_git_does() {
    let Some(repo) = Repo::new() else { return };
    repo.run(&["checkout", "-q", "-b", "side"]);
    repo.write("Assets/a.lua", "return 2\n");
    repo.run(&["commit", "-q", "-am", "side"]);
    repo.run(&["checkout", "-q", "main"]);
    repo.run(&["merge", "-q", "--squash", "side"]);
    let left = repo.top.join(".git/SQUASH_MSG");
    assert!(left.exists());
    made(repo.commit(&["Assets/a.lua"]));
    assert!(!left.exists());
}

/// Whoever left the commit alone finds nothing changed by it later.
#[test]
fn a_commit_that_was_given_up_moves_no_branch() {
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    let (head, index) = (repo.head(), repo.text(&["ls-files", "--stage"]));
    let gate = Gate::default();
    assert!(gate.give_up());
    let result = repo.git.commit(
        &repo.project,
        &["Assets/a.lua".to_owned()],
        None,
        "The gate",
        Agreed::default(),
        &never(),
        &gate,
    );
    let stopped = Text::VersionControlStopped.plain().into();
    assert_eq!(result, Err(Failure::Failed(stopped)));
    assert_eq!(repo.head(), head);
    assert_eq!(repo.text(&["ls-files", "--stage"]), index);
    assert!(!repo.top.join(".git/index.lock").exists());
}

/// Stop comes too late for the commit, and the hooks after it do not run.
#[cfg(unix)]
#[test]
fn a_stop_after_the_commit_says_only_that() {
    let Some(repo) = Repo::new() else { return };
    let (moved, ran) = (repo.root.path().join("moved"), repo.root.path().join("ran"));
    let wait = format!(
        "[ \"$1\" = committed ] || exit 0\ntouch '{}'\nsleep 600",
        moved.display()
    );
    repo.hook("reference-transaction", &wait);
    repo.hook("post-commit", &format!("touch '{}'", ran.display()));
    repo.write("Assets/a.lua", "return 2\n");
    let files = ["Assets/a.lua".to_owned()];
    let Ok(Committed::Ask(hooks)) = repo.commit(&["Assets/a.lua"]) else {
        panic!("no question")
    };
    let cancelled = never();
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            let start = Instant::now();
            while !moved.exists() && start.elapsed() < Duration::from_secs(120) {
                std::thread::sleep(Duration::from_millis(5));
            }
            cancelled.store(true, Relaxed);
        });
        let agreed = Agreed {
            before: None,
            now: Some(&hooks.fingerprint),
        };
        let gate = Gate::default();
        repo.git.commit(
            &repo.project,
            &files,
            None,
            "The gate",
            agreed,
            &cancelled,
            &gate,
        )
    });
    let Ok(Committed::Made { note, .. }) = result else {
        panic!("the commit is there: {result:?}")
    };
    assert_eq!(note.as_deref(), Some(Text::VersionControlStopped.plain()));
    assert!(!ran.exists());
    assert_eq!(repo.committed(), ["game/Assets/a.lua"]);
    assert_eq!(repo.staged(), Vec::<String>::new());
}

/// Commits what the pane listed.
fn commit_listed(repo: &Repo, files: &[&str], status: &Status) -> Result<Committed, Failure> {
    let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
    let (agreed, gate) = (Agreed::default(), Gate::default());
    repo.git.commit(
        &repo.project,
        &files,
        Some(status),
        "The gate",
        agreed,
        &never(),
        &gate,
    )
}

/// The commit, the staged files with their flags, and what the reflog says.
fn left_behind(repo: &Repo) -> Vec<(&'static str, String)> {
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

/// Its folder text is the last commit's again; only the staged one differs.
#[test]
fn a_file_with_only_its_staged_text_changed_is_refused_by_name() {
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
    let index = repo.text(&["ls-files", "--stage"]);
    let result = commit_listed(&repo, &files, &status);
    assert_eq!(result, Err(Failure::StagedText(files[0].into())));
    assert_eq!(repo.text(&["ls-files", "--stage"]), index);
}

/// The commit left alone holds `index.lock`; the person deletes it as the
/// guide says, and another program takes it.
#[test]
fn the_lock_of_another_program_is_neither_removed_nor_used() {
    let Some(repo) = Repo::new() else { return };
    let repository = repo.git.repository(&repo.project, &never()).unwrap();
    let path = repo.top.join(".git/index.lock");
    let left = Lock::take(&repository).unwrap();
    fs::remove_file(&path).unwrap();
    let other = Lock::take(&repository).unwrap();
    drop(left);
    assert!(path.exists(), "the lock of the other program was deleted");
    drop(other);
    assert!(!path.exists());
    // Neither is it put in the place of the staged files.
    let index = repo.top.join(".git/index");
    let mut left = Lock::take(&repository).unwrap();
    left.write(&index).unwrap();
    fs::remove_file(&path).unwrap();
    fs::write(&path, "half written").unwrap();
    let before = fs::read(&index).unwrap();
    assert!(left.install().is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "half written");
    assert_eq!(fs::read(&index).unwrap(), before);
}

#[cfg(unix)]
fn commit_until(repo: &Repo, files: &[&str], cancelled: &AtomicBool) -> Result<Committed, Failure> {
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
fn the_staged_files_follow_a_branch_that_cannot_be_read() {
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
        commit_until(&repo, &["Assets/a.lua"], &cancelled)
    });
    fs::remove_file(repo.top.join(".git/hooks/reference-transaction")).unwrap();
    fs::remove_file(&moved).unwrap();
    assert_ne!(repo.head(), before);
    let id = repo.head().trim().to_owned();
    assert_eq!(result, Err(Failure::Unsure(id, String::new())));
    assert_eq!(repo.staged(), Vec::<String>::new(), "{result:?}");
}

/// `git merge --no-commit` lets go of the staged files before it writes
/// `MERGE_HEAD`: the pane can take the lock between the two.
#[cfg(unix)]
#[test]
fn a_merge_that_begins_around_the_lock_stops_the_commit() {
    use std::os::unix::fs::PermissionsExt;
    for moment in ["porcelain=v2", "commit-tree"] {
        let Some(mut repo) = Repo::new() else { return };
        let git = repo.top.join(".git");
        let program = repo.root.path().join("merging-git");
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in *{1}*) [ -e '{0}/index.lock' ] && \
         cp '{0}/refs/heads/main' '{0}/MERGE_HEAD' && echo merge > '{0}/MERGE_MSG';; esac\n\
         exec git \"$@\"\n",
            git.display(),
            moment
        );
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        repo.git.program = program.into();
        repo.write("Assets/a.lua", "return 2\n");
        let result = repo.commit(&["Assets/a.lua"]);
        assert!(git.join("MERGE_HEAD").exists());
        assert_eq!(result, Err(Failure::Busy(Busy::Merge)));
        assert!(git.join("MERGE_MSG").exists());
    }
}

/// Each way to set a repository up, once with the pane and once with
/// `git commit -m … -- files`.
#[test]
fn a_commit_leaves_what_git_commit_leaves() {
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
                let result = repo.commit(&["Assets/a.lua"]);
                if !matches!(result, Ok(Committed::Made { note: None, .. })) {
                    return Some(Err(format!("{result:?}")));
                }
            } else {
                repo.run(&["commit", "-q", "-m", "The gate", "--", "game/Assets/a.lua"]);
            }
            Some(Ok(left_behind(&repo)))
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

/// A terminal can choose a branch while a hook runs, without the lock.
#[cfg(unix)]
#[test]
fn a_branch_chosen_while_a_hook_runs_gets_no_commit() {
    let Some(repo) = Repo::new() else { return };
    repo.hook("pre-commit", "git switch -q -c release");
    repo.write("Assets/a.lua", "return 2\n");
    let head = repo.head();
    let result = repo.commit_with_hooks(&["Assets/a.lua"]);
    assert_eq!(result, Err(Failure::OtherBranch("release".into())));
    assert_eq!(repo.text(&["branch", "--show-current"]).trim(), "release");
    assert_eq!(repo.head(), head);
}

/// Someone deleted the lock while a hook ran: the staged files could not
/// follow any more, so the branch stays.
#[cfg(unix)]
#[test]
fn a_lock_that_was_deleted_before_the_branch_moves_stops_the_commit() {
    let Some(repo) = Repo::new() else { return };
    let lock = repo.top.join(".git/index.lock");
    for again in ["", "echo other > "] {
        let path = lock.display();
        let again = if again.is_empty() {
            String::new()
        } else {
            format!("{again} '{path}'")
        };
        repo.hook("pre-commit", &format!("rm '{path}'\n{again}"));
        repo.write("Assets/a.lua", "return 2\n");
        let (head, index) = (repo.head(), repo.text(&["ls-files", "--stage"]));
        let result = repo.commit_with_hooks(&["Assets/a.lua"]);
        let lost = Text::VersionControlLockLost.plain().into();
        assert_eq!(result, Err(Failure::Failed(lost)));
        assert_eq!(repo.head(), head);
        assert_eq!(repo.text(&["ls-files", "--stage"]), index);
        // The other program's own file stays.
        assert_eq!(lock.exists(), !again.is_empty());
    }
}

/// Runs a commit whose hook writes `started`, and presses Stop then.
#[cfg(unix)]
fn stopped_in_a_hook(repo: &Repo, started: &Path) -> Result<Committed, Failure> {
    let cancelled = never();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let start = Instant::now();
            while !started.exists() && start.elapsed() < Duration::from_secs(120) {
                std::thread::sleep(Duration::from_millis(5));
            }
            cancelled.store(true, Relaxed);
        });
        commit_until(repo, &["Assets/a.lua"], &cancelled)
    })
}

/// Hook managers put changes that do not go in aside while they check, and
/// put them back when they are interrupted.
#[cfg(unix)]
#[test]
fn a_hook_that_is_stopped_can_put_files_back() {
    for signals in ["INT", "INT TERM"] {
        for late in [false, true] {
            let Some(mut repo) = Repo::new() else { return };
            let started = repo.root.path().join("started");
            repo.hook(
                "pre-commit",
                &format!(
                    "trap 'sleep 0.5; mv game/Assets/aside game/Assets/b.lua; exit 1' {signals}\n\
                     mv game/Assets/b.lua game/Assets/aside\ntouch '{}'\n\
                     while :; do sleep 0.05; done",
                    started.display()
                ),
            );
            repo.write("Assets/a.lua", "return 2\n");
            repo.write("Assets/b.lua", "return 'a day of work'\n");
            let head = repo.head();
            let result = if late {
                repo.git.commit_timeout = Duration::from_secs(3);
                repo.commit_with_hooks(&["Assets/a.lua"])
            } else {
                stopped_in_a_hook(&repo, &started)
            };
            assert!(started.exists() && result.is_err(), "{result:?}");
            assert_eq!(repo.head(), head);
            assert!(!repo.project.join("Assets/aside").exists(), "{result:?}");
            let text = fs::read_to_string(repo.project.join("Assets/b.lua"));
            assert_eq!(text.unwrap(), "return 'a day of work'\n");
        }
    }
}

/// The person has to know that files may lie elsewhere.
#[cfg(unix)]
#[test]
fn a_hook_that_was_ended_by_force_is_told() {
    let Some(mut repo) = Repo::new() else { return };
    let started = repo.root.path().join("started");
    let quick = Duration::from_millis(100);
    (repo.git.hook_grace.interrupt, repo.git.hook_grace.terminate) = (quick, quick);
    let script = format!(
        "trap '' INT TERM\ntouch '{}'\nwhile :; do sleep 0.05; done",
        started.display()
    );
    repo.write("Assets/a.lua", "return 2\n");
    repo.hook("pre-commit", &script);
    let head = repo.head();
    let killed = |why: &str| Failure::HooksKilled(why.to_owned());
    let result = stopped_in_a_hook(&repo, &started);
    assert_eq!(result, Err(killed(Text::VersionControlStopped.plain())));
    assert_eq!(repo.head(), head);
    // After the commit it is a note.
    fs::remove_file(repo.top.join(".git/hooks/pre-commit")).unwrap();
    fs::remove_file(&started).unwrap();
    repo.hook("post-commit", &script);
    let result = stopped_in_a_hook(&repo, &started);
    let text = killed(Text::VersionControlStopped.plain()).text();
    assert!(
        matches!(&result, Ok(Committed::Made { note: Some(note), .. }) if note.contains(&text)),
        "{result:?}"
    );
}

/// The difference the pane shows for the one changed file.
fn shown(repo: &Repo) -> super::super::Difference {
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert_eq!(status.rows.len(), 1, "{:?}", status.rows);
    let subjects = super::super::subjects(&status, &status.rows[0]);
    let difference = repo.git.difference(&repo.project, &subjects[0], &never());
    difference.unwrap()
}

/// A file is listed for a reason, also when its text is as before.
#[test]
fn a_listed_file_with_the_same_text_says_what_changed() {
    use super::super::{Difference::Same as Shown, Same};
    let Some(repo) = Repo::new() else { return };
    repo.write("Assets/a.lua", "return 2\n");
    repo.run(&["add", "-A"]);
    repo.write("Assets/a.lua", "return 1\n");
    assert_eq!(shown(&repo), Shown(Same::OnlyStaged));
    repo.run(&["add", "-A"]);
    repo.write("Assets/new.lua", "return 2\n");
    repo.run(&["add", "-A"]);
    fs::remove_file(repo.project.join("Assets/new.lua")).unwrap();
    assert_eq!(shown(&repo), Shown(Same::Gone));
    repo.run(&["add", "-A"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = repo.project.join("Assets/a.lua");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(shown(&repo), Shown(Same::Program(true)));
    }
}

/// Git is asked about the commit a submodule stands at and never looks at
/// its files: its own settings could name a program for that.
#[test]
fn a_submodule_that_changed_is_listed_and_stays_out() {
    let Some(repo) = Repo::new() else { return };
    let module = |args: &[&str]| {
        let mut all = vec!["-C", "game/module"];
        all.extend(args);
        repo.run(&all);
    };
    repo.write("module/a.txt", "1\n");
    module(&["init", "-q", "-b", "main"]);
    module(&["add", "-A"]);
    module(&["commit", "-q", "-m", "one"]);
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "module"]);
    let ran = repo.root.path().join("ran");
    let clean = format!("touch '{}'; cat", ran.display());
    module(&["config", "filter.own.clean", &clean]);
    repo.write("module/.gitattributes", "* filter=own\n");
    repo.write("module/a.txt", "2\n");
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert!(status.rows.is_empty() && !ran.exists());
    let plain = ["-c", "filter.own.clean=cat"];
    module(&[&plain[..], &["commit", "-q", "--allow-empty", "-m", "two"]].concat());
    let status = repo.git.status(&repo.project, &never()).unwrap();
    assert!(!ran.exists());
    let rows = status.rows.iter().map(|row| (&row.path[..], row.folder));
    assert_eq!(rows.collect::<Vec<_>>(), [("module", true)]);
    // Nothing of it goes into a commit.
    repo.write("Assets/a.lua", "return 2\n");
    assert!(repo.commit(&["module"]).is_err());
    repo.commit(&["Assets/a.lua"]).unwrap();
    assert_eq!(repo.committed(), ["game/Assets/a.lua"]);
    assert!(!ran.exists());
}
