//! Many sets of changes nobody thought of: a commit holds exactly what was
//! ticked, and everything else in the folder and among the staged files is
//! as it was. Discard and Put Back leave the folder as they found it.
use super::commit::tests::{never, Repo};
use super::commit::Agreed;
use super::kept::{self, Gate};
use super::tests::{printed, setup};
use super::*;
use std::collections::BTreeMap;
use std::fs;

/// Each number is one set of changes, the same on every run.
fn sets() -> u64 {
    // More of them by hand, now and then.
    let more = std::env::var("ROT_RANDOM_SETS").ok();
    more.and_then(|more| more.parse().ok()).unwrap_or(60)
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, count: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % count as u64) as usize
    }
}

/// What the folder holds: a file with its text and whether it is a program,
/// a link, or a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    File(Vec<u8>, bool),
    Link(PathBuf),
    Folder,
}

/// A name as the folder tells it from others.
fn key(repo: &Repo, name: &str) -> String {
    let probe = repo.root.path().join("probe");
    fs::write(&probe, "").unwrap();
    if probe.with_file_name("PROBE").exists() {
        name.to_lowercase()
    } else {
        name.to_owned()
    }
}

fn folder(repo: &Repo) -> BTreeMap<String, Found> {
    let mut found = BTreeMap::new();
    let mut folders = vec![repo.top.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(&repo.top).unwrap().to_str().unwrap();
            let name = name.replace('\\', "/");
            if name == ".git" {
                continue;
            }
            let kind = path.symlink_metadata().unwrap();
            let what = if kind.is_symlink() {
                Found::Link(fs::read_link(&path).unwrap())
            } else if kind.is_dir() {
                folders.push(path);
                Found::Folder
            } else {
                #[cfg(unix)]
                let program = std::os::unix::fs::PermissionsExt::mode(&kind.permissions()) & 0o100;
                #[cfg(not(unix))]
                let program = 0;
                Found::File(fs::read(&path).unwrap(), program != 0)
            };
            found.insert(key(repo, &name), what);
        }
    }
    found
}

type Entries = BTreeMap<String, String>;

/// `mode id stage` of every staged name.
fn staged(repo: &Repo) -> Entries {
    let all = repo.text(&["ls-files", "-s", "-z"]);
    let lines = all.split('\0').filter_map(|line| line.split_once('\t'));
    lines
        .map(|(entry, path)| (path.to_owned(), entry.to_owned()))
        .collect()
}

/// The same for the last commit.
fn committed(repo: &Repo) -> Entries {
    let all = repo.text(&["ls-tree", "-r", "-z", "HEAD"]);
    let lines = all.split('\0').filter_map(|line| line.split_once('\t'));
    lines
        .map(|(entry, path)| {
            let fields: Vec<&str> = entry.split(' ').collect();
            (path.to_owned(), format!("{} {} 0", fields[0], fields[2]))
        })
        .collect()
}

/// What Git would hold for a file as the folder has it.
fn entry(repo: &Repo, path: &str, found: &Found) -> String {
    let (mode, text) = match found {
        Found::File(text, false) => ("100644", text.clone()),
        Found::File(text, true) => ("100755", text.clone()),
        Found::Link(target) => ("120000", target.to_str().unwrap().into()),
        Found::Folder => panic!("{path} is a folder"),
    };
    let copy = repo.root.path().join("content");
    fs::write(&copy, text).unwrap();
    let args = ["hash-object", "--no-filters", copy.to_str().unwrap()];
    format!("{mode} {} 0", printed(&repo.git, &repo.top, &args).trim())
}

fn sidecar(id: &str) -> String {
    format!(
        "{{\n  \"id\": \"{id}\",\n  \"kind\": \"texture\",\n  \"filter\": \"linear\",\n  \
         \"wrap\": \"repeat\",\n  \"mipmaps\": true\n}}\n"
    )
}

/// A project with a few changes of every kind.
fn changed(number: u64) -> Option<(Repo, Dice)> {
    let repo = Repo::new()?;
    let mut dice = Dice(number);
    for asset in ["tree.png", "car.png", "Doors/gate.png"] {
        repo.write(&format!("Assets/{asset}"), &format!("the picture {asset}"));
        repo.write(&format!("Assets/{asset}.rotmeta"), &sidecar(asset));
    }
    for file in [
        "set/one.lua",
        "set/two.lua",
        "set/deep/three.lua",
        "c.lua",
        "d.lua",
    ] {
        repo.write(&format!("Assets/{file}"), &format!("return '{file}'\n"));
    }
    repo.write("yard.scene.json", "{ \"objects\": [] }\n");
    repo.write(".gitignore", "*.ignored\n");
    repo.run(&["add", "-A"]);
    repo.run(&["commit", "-q", "-m", "many"]);
    for step in 0..3 + dice.below(9) {
        change(&repo, &mut dice, step);
    }
    Some((repo, dice))
}

/// One change. Git refuses some of them after the ones before, which is as
/// good as another change.
fn change(repo: &Repo, dice: &mut Dice, step: usize) {
    let git = |args: &[&str]| setup(&repo.git, &repo.top, args);
    let files: Vec<String> = folder(repo)
        .into_iter()
        .filter(|(name, found)| name.starts_with("game/") && *found != Found::Folder)
        .map(|(name, _)| name)
        .collect();
    let Some(file) = files.get(dice.below(files.len().max(1))) else {
        return;
    };
    let path = repo.top.join(file);
    let text = format!("return 'step {step}'\n");
    // Never through a link, and not where a folder is by now.
    let write = |path: &Path, text: &str| {
        if path
            .symlink_metadata()
            .is_ok_and(|found| found.is_symlink())
        {
            fs::remove_file(path).unwrap();
        }
        let _ = fs::write(path, text);
    };
    let new = format!("game/Assets/new{step}.lua");
    let remove = |path: &Path| {
        if path.symlink_metadata().is_ok_and(|found| found.is_dir()) {
            fs::remove_dir_all(path).unwrap();
        } else {
            let _ = fs::remove_file(path);
        }
    };
    let set = repo.project.join("Assets/set");
    match dice.below(20) {
        0 => write(&path, &text),
        1 => {
            write(&path, &text);
            git(&["add", file]);
        }
        2 => {
            write(&path, &text);
            git(&["add", file]);
            write(&path, &format!("{text}-- and more\n"));
        }
        3 => remove(&path),
        4 => {
            git(&["rm", "-q", "-f", file]);
        }
        5 => {
            git(&["rm", "-q", "--cached", file]);
        }
        6 => write(&repo.top.join(&new), &text),
        7 => {
            write(&repo.top.join(&new), &text);
            git(&["add", &new]);
        }
        8 => {
            write(&repo.top.join(&new), &text);
            git(&["add", "-N", &new]);
        }
        9 => {
            git(&["mv", file, &format!("{file}.moved")]);
        }
        // An asset with its sidecar, as the Assets pane moves it.
        10 => {
            let _ = fs::create_dir_all(repo.project.join("Assets/Moved"));
            for end in ["", ".rotmeta"] {
                let _ = fs::rename(
                    repo.project.join(format!("Assets/tree.png{end}")),
                    repo.project.join(format!("Assets/Moved/tree.png{end}")),
                );
            }
            if dice.below(2) == 0 {
                git(&["add", "-A", "game"]);
            }
        }
        // A folder in place of a file, and a file in place of a folder.
        11 => {
            remove(&path);
            fs::create_dir(&path).unwrap();
            fs::write(path.join("in.lua"), text).unwrap();
        }
        12 => {
            remove(&set);
            fs::write(&set, text).unwrap();
            if dice.below(2) == 0 {
                git(&["add", "game/Assets/set"]);
            }
        }
        // A name that differs only in case, with another file at the old one.
        13 => {
            git(&["mv", "game/Assets/c.lua", "game/Assets/C.lua"]);
            if dice.below(2) == 0 {
                write(&repo.project.join("Assets/c.lua"), &text);
            }
        }
        14 => {
            fs::write(repo.project.join(format!("{step}.ignored")), &text).unwrap();
            write(&repo.top.join("other.txt"), &text);
            git(&["add", "other.txt"]);
        }
        15 => {
            git(&["rm", "-q", "--cached", file]);
            let ignore = repo.project.join(".gitignore");
            let before = fs::read_to_string(&ignore).unwrap_or_default();
            let name = file.strip_prefix("game/").unwrap();
            write(&ignore, &format!("{before}{name}\n"));
        }
        // An asset like one that is gone.
        16 => {
            for end in ["", ".rotmeta"] {
                remove(&repo.project.join(format!("Assets/car.png{end}")));
            }
            write(&repo.project.join("Assets/bus.png"), "the picture car.png");
            write(
                &repo.project.join("Assets/bus.png.rotmeta"),
                &sidecar("bus"),
            );
            git(&["add", "-A", "game"]);
        }
        #[cfg(unix)]
        17 => {
            use std::os::unix::fs::{symlink, PermissionsExt};
            if dice.below(2) == 0 {
                remove(&path);
                symlink("../elsewhere", &path).unwrap();
            } else if path.is_file() {
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        #[cfg(unix)]
        18 => {
            let away = repo.root.path().join(format!("away{step}"));
            if set.is_dir() && fs::rename(&set, &away).is_ok() {
                std::os::unix::fs::symlink(&away, &set).unwrap();
            }
        }
        // As long as before, and right after Git looked at it.
        19 => {
            git(&["add", file]);
            if let Ok(text) = fs::read(&path) {
                write(&path, &"x".repeat(text.len()));
            }
        }
        _ => {}
    }
}

/// Some rows of the pane, as ticks.
fn ticked(status: &Status, dice: &mut Dice) -> Vec<String> {
    let some = 1 + dice.below(4);
    let rows = status.rows.iter().filter(|row| !row.folder);
    let mut files: Vec<String> = rows
        .filter(|_| dice.below(4) < some)
        .flat_map(|row| row.files.clone())
        .collect();
    files.sort();
    files.dedup();
    files
}

/// What stands for a refusal that names a file. Any other failure is one.
fn refused(failure: &Failure) -> bool {
    matches!(
        failure,
        Failure::Below(_)
            | Failure::Unsafe(_)
            | Failure::NotChanged(_)
            | Failure::OnlyStaged(_)
            | Failure::StagedText(_)
    )
}

fn nothing_left(repo: &Repo) {
    for entry in fs::read_dir(repo.top.join(".git")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(!name.starts_with("rot-") && name != "index.lock", "{name}");
    }
}

#[test]
fn a_commit_holds_exactly_the_ticked_files_and_the_rest_stays() {
    let mut made = 0;
    for number in 0..sets() {
        let Some((repo, mut dice)) = changed(number) else {
            return;
        };
        let status = repo.git.status(&repo.project, &never()).unwrap();
        let files = ticked(&status, &mut dice);
        if files.is_empty() {
            continue;
        }
        let shown = repo.text(&["status", "--porcelain", "-uall", "--no-renames"]);
        let (on_disk, mut index, mut tree) = (folder(&repo), staged(&repo), committed(&repo));
        let head = repo.head();
        let result = repo.git.commit(
            &repo.project,
            &files,
            Some(&status),
            "Some of it",
            Agreed::default(),
            &never(),
            &Gate::default(),
        );
        assert_eq!(folder(&repo), on_disk, "set {number}");
        nothing_left(&repo);
        match result {
            Ok(Committed::Made { note: None, .. }) => made += 1,
            Err(failure) if refused(&failure) => {
                assert_eq!(repo.head(), head, "set {number}");
                assert_eq!(staged(&repo), index, "set {number}: {failure:?}");
                continue;
            }
            other => panic!("set {number}: {other:?}\n{files:?}\n{:#?}", status.changes),
        }
        for file in &files {
            let change = status.changes.iter().find(|c| c.path == *file).unwrap();
            let path = format!("game/{file}");
            if change.kind == FileStatus::Deleted {
                tree.remove(&path);
                index.remove(&path);
            } else {
                let entry = entry(&repo, &path, &on_disk[&key(&repo, &path)]);
                tree.insert(path.clone(), entry.clone());
                index.insert(path, entry);
            }
        }
        assert_eq!(committed(&repo), tree, "set {number}: {files:?}");
        assert_eq!(staged(&repo), index, "set {number}: {files:?}");
        // Git still sees each of the other changes, the unstaged ones too.
        let others = |all: &str| -> Vec<String> {
            let own = |line: &&str| !files.iter().any(|file| line[3..] == format!("game/{file}"));
            all.lines().filter(own).map(str::to_owned).collect()
        };
        let now = repo.text(&["status", "--porcelain", "-uall", "--no-renames"]);
        assert_eq!(others(&now), others(&shown), "set {number}: {files:?}");
    }
    assert!(made > sets() / 2, "only {made} commits were made");
}

#[test]
fn a_discard_and_putting_it_back_leave_the_folder_as_it_was() {
    let mut done = 0;
    for number in 0..sets() {
        let Some((repo, mut dice)) = changed(number) else {
            return;
        };
        let store = repo.root.path().join("recovery");
        let status = repo.git.status(&repo.project, &never()).unwrap();
        let files = ticked(&status, &mut dice);
        if files.is_empty() {
            continue;
        }
        let before = folder(&repo);
        let (mut index, tree) = (staged(&repo), committed(&repo));
        let request = Discard {
            files: files.clone(),
            listed: Some(Arc::new(status)),
            unsaved: Vec::new(),
            time: 5,
        };
        let cancelled = Arc::new(never());
        let result = repo.git.discard(
            &repo.project,
            &store,
            &request,
            &cancelled,
            &Gate::default(),
        );
        nothing_left(&repo);
        let kept = match result {
            Ok(kept) => kept,
            Err(failure) if refused(&failure) => {
                assert_eq!(folder(&repo), before, "set {number}: {failure:?}");
                assert_eq!(staged(&repo), index, "set {number}: {failure:?}");
                assert!(kept::list(&store).0.is_empty());
                continue;
            }
            Err(failure) => panic!("set {number}: {failure:?} {files:?}"),
        };
        done += 1;
        // The files as the commit has them, and nothing else is different.
        let files_only = |all: &BTreeMap<String, Found>| -> BTreeMap<String, Found> {
            let files = all.iter().filter(|(_, found)| **found != Found::Folder);
            files
                .map(|(name, found)| (name.clone(), found.clone()))
                .collect()
        };
        let after = files_only(&folder(&repo));
        let mut expected = files_only(&before);
        let mut back = std::collections::BTreeSet::new();
        for file in &files {
            let path = format!("game/{file}");
            let name = key(&repo, &path);
            // A move that changes only the case has it under both names.
            if !back.contains(&name) {
                expected.remove(&name);
            }
            index.remove(&path);
            if let Some(entry_then) = tree.get(&path) {
                let now = after.get(&name);
                let now = now.unwrap_or_else(|| panic!("set {number}: {path} is not back"));
                assert_eq!(
                    entry(&repo, &path, now),
                    *entry_then,
                    "set {number}: {path}"
                );
                expected.insert(name.clone(), now.clone());
                back.insert(name);
                index.insert(path, entry_then.clone());
            }
        }
        assert_eq!(after, expected, "set {number}: {files:?}");
        assert_eq!(staged(&repo), index, "set {number}: {files:?}");
        if let Some(kept) = kept {
            let gate = Gate::default();
            kept::restore(&repo.project, &store, &kept, 6, &never(), &gate).unwrap();
        }
        assert_eq!(folder(&repo), before, "set {number}: {files:?}");
    }
    assert!(done > sets() / 3, "only {done} were discarded");
}
