use super::*;
use std::cell::Cell;
use std::fs;
use std::path::Path;

fn kind_of(name: &str, at_root: bool) -> Option<FileKind> {
    if at_root && name == ".rot-project.json" {
        Some(FileKind::ProjectSettings)
    } else if at_root && name.ends_with(".scene.json") {
        Some(FileKind::Scene)
    } else if !at_root && name.ends_with(".prefab") {
        Some(FileKind::Prefab)
    } else {
        None
    }
}

fn fixture() -> (tempfile::TempDir, ProjectDirectory) {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("Project");
    fs::create_dir_all(root.join("Assets/Nested")).unwrap();
    let project = ProjectDirectory::capture(&root).unwrap();
    (home, project)
}

fn found(project: &ProjectDirectory) -> Listing {
    list(project, &kind_of, &|| false)
}

#[test]
fn project_uses_walk_reads_only_visible_supported_files() {
    let (_home, project) = fixture();
    for (path, bytes) in [
        (".rot-project.json", "settings"),
        ("main.scene.json", "scene"),
        (".hidden.scene.json", "hidden"),
        ("Assets/.rot-project.json", "hidden settings"),
        ("Assets/Nested/ordinary.txt", "ordinary"),
        ("Assets/Nested/asset.prefab", "prefab"),
    ] {
        fs::write(project.root().join(path), bytes).unwrap();
    }
    fs::create_dir(project.root().join("Assets/.hidden")).unwrap();
    fs::write(project.root().join("Assets/.hidden/asset.prefab"), "hidden").unwrap();

    let listing = found(&project);
    assert!(!listing.truncated);
    assert!(listing.unreadable.is_empty(), "{:?}", listing.unreadable);
    let results = listing
        .files
        .into_iter()
        .map(|candidate| {
            let (_, bytes) = candidate.read(&project, &|| false).unwrap();
            assert_eq!(candidate.size(), bytes.len() as u64);
            (candidate.relative, bytes)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        results,
        [
            (".rot-project.json".into(), b"settings".to_vec()),
            ("Assets/Nested/asset.prefab".into(), b"prefab".to_vec()),
            ("main.scene.json".into(), b"scene".to_vec())
        ]
    );
}

#[test]
fn project_uses_walk_limits_root_candidates() {
    let (_home, project) = fixture();
    for index in 0..=MAX_FILES {
        let leaf = format!("{index:05}.scene.json");
        fs::write(project.root().join(leaf), []).unwrap();
    }
    let listing = found(&project);
    assert!(listing.truncated);
    assert_eq!(listing.files.len(), MAX_FILES);
    assert_eq!(listing.files[0].relative, "00000.scene.json");
}

#[test]
fn project_uses_walk_counts_hidden_and_unrelated_entries_across_folders() {
    let (_home, project) = fixture();
    fs::write(project.root().join("Assets/Nested/.hidden"), []).unwrap();
    fs::write(project.root().join("Assets/Nested/ordinary"), []).unwrap();
    let directory = Directory::open(&project).unwrap();
    let mut scan = Scan {
        read_names: &mut |_| Vec::new(),
        listing: Listing::default(),
        entries: MAX_ENTRIES - 3,
        halted: false,
        kind_of: &kind_of,
        cancelled: &|| false,
    };
    scan.folder(&directory, "", &mut vec![directory.identity().unwrap()]);
    assert_eq!(scan.entries, MAX_ENTRIES);
    assert!(scan.listing.truncated);
    assert!(scan.listing.files.is_empty());
}

#[test]
fn project_uses_walk_limits_depth_and_file_size() {
    let (_home, project) = fixture();
    let mut folder = project.root().join("Assets");
    for _ in 1..MAX_DEPTH {
        folder.push("sub");
    }
    fs::create_dir_all(folder.join("deeper")).unwrap();
    fs::write(folder.join("visible.prefab"), []).unwrap();
    fs::write(folder.join("deeper/inaccessible.prefab"), []).unwrap();
    File::create(project.root().join("big.scene.json"))
        .unwrap()
        .set_len(MAX_FILE_BYTES + 1)
        .unwrap();
    let listing = found(&project);
    assert!(listing.truncated);
    assert_eq!(listing.files.len(), 1);
    assert!(listing.files[0].relative.ends_with("/visible.prefab"));
    assert_eq!(listing.unreadable.len(), 1);
    assert_eq!(listing.unreadable[0].0, "big.scene.json");
    assert!(listing.unreadable[0].1.contains("larger"));
}

#[test]
fn project_uses_walk_invalidates_bytes_modified_during_parsing() {
    let (_dir, project) = fixture();
    let path = project.root().join("Before.scene.json");
    fs::write(&path, b"old").unwrap();
    let candidate = found(&project).files.pop().unwrap();
    let (handle, bytes) = candidate.read(&project, &|| false).unwrap();
    assert_eq!(bytes, b"old");
    #[cfg(windows)]
    drop(handle);
    fs::write(&path, b"newer").unwrap();
    #[cfg(target_os = "linux")]
    assert_eq!(handle.metadata().unwrap().len(), 5);
    assert!(candidate.verify_current(&project, &|| false).is_err());
}

#[test]
fn project_uses_walk_polls_enumeration_and_reads() {
    let (_home, project) = fixture();
    fs::write(project.root().join("Assets/Nested/asset.prefab"), [1; 8]).unwrap();
    let candidate = found(&project).files.pop().unwrap();
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        polls.get() > 1
    };
    let listing = list(&project, &kind_of, &cancel);
    assert!(listing.truncated);
    assert!(listing.files.is_empty());
    polls.set(0);
    assert_eq!(candidate.read(&project, &cancel).unwrap_err(), CANCELLED);
}

#[test]
fn project_uses_walk_refuses_replaced_or_modified_files() {
    let (_home, project) = fixture();
    let path = project.root().join("main.scene.json");
    fs::write(&path, "first").unwrap();
    let candidate = found(&project).files.pop().unwrap();
    fs::rename(&path, project.root().join("moved")).unwrap();
    fs::write(&path, "first").unwrap();
    assert!(candidate.read(&project, &|| false).is_err());

    let candidate = found(&project).files.pop().unwrap();
    fs::write(&path, "changed").unwrap();
    assert!(candidate.read(&project, &|| false).is_err());
}

#[test]
fn project_uses_walk_refuses_swapped_ancestors() {
    let (_home, project) = fixture();
    let path = project.root().join("Assets/Nested/asset.prefab");
    fs::write(&path, "first").unwrap();
    let candidate = found(&project).files.pop().unwrap();
    let assets = project.root().join("Assets");
    fs::rename(&assets, project.root().join("Moved")).unwrap();
    fs::create_dir_all(assets.join("Nested")).unwrap();
    fs::write(&path, "first").unwrap();
    assert!(candidate.read(&project, &|| false).is_err());
}

#[test]
fn project_uses_walk_allows_peer_file_writes_while_listing() {
    let (_home, project) = fixture();
    let path = project.root().join("Assets/Nested/asset.prefab");
    let peer = project.root().join("Assets/Nested/peer.txt");
    fs::write(&path, "prefab").unwrap();
    fs::write(&peer, "original").unwrap();
    let listing = list(
        &project,
        &|name, at_root| {
            if name == "asset.prefab" {
                fs::write(&peer, "edited").unwrap();
            }
            kind_of(name, at_root)
        },
        &|| false,
    );
    assert_eq!(listing.files.len(), 1, "{:?}", listing.unreadable);
    assert_eq!(fs::read(peer).unwrap(), b"edited");
}

#[test]
#[cfg(target_os = "linux")]
fn project_uses_walk_refuses_file_growth_during_read() {
    let (_home, project) = fixture();
    let path = project.root().join("main.scene.json");
    fs::write(&path, "a").unwrap();
    let candidate = found(&project).files.pop().unwrap();
    let polls = Cell::new(0);
    let grow = || {
        polls.set(polls.get() + 1);
        if polls.get() == 2 {
            fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_len(MAX_FILE_BYTES + 1)
                .unwrap();
        }
        false
    };
    assert_eq!(candidate.read(&project, &grow).unwrap_err(), CHANGED);
}

fn outside_prefab(home: &Path) -> std::path::PathBuf {
    let outside = home.join("Outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("outside.prefab"), "outside").unwrap();
    outside
}

#[test]
#[cfg(target_os = "linux")]
fn project_uses_walk_reports_links_and_ambiguous_paths() {
    use std::os::unix::{ffi::OsStringExt, fs::symlink};

    let (home, project) = fixture();
    let outside = outside_prefab(home.path());
    let assets = project.root().join("Assets");
    symlink(&outside, assets.join("Redirected")).unwrap();
    symlink(outside.join("outside.prefab"), assets.join("linked.prefab")).unwrap();
    fs::hard_link(outside.join("outside.prefab"), assets.join("hard.prefab")).unwrap();
    fs::write(assets.join("odd\\asset.prefab"), "ambiguous").unwrap();
    fs::write(assets.join(OsString::from_vec(vec![b'p', 255])), "invalid").unwrap();
    let listing = found(&project);
    assert!(listing.files.is_empty());
    assert_eq!(listing.unreadable.len(), 5, "{:?}", listing.unreadable);
    assert!(listing
        .unreadable
        .iter()
        .any(|(file, _)| file == "Assets/Redirected"));
}

#[test]
#[cfg(windows)]
fn project_uses_walk_reports_windows_junction() {
    let (home, project) = fixture();
    let outside = outside_prefab(home.path());
    let linked = std::process::Command::new("cmd")
        .current_dir(project.root().join("Assets"))
        .args(["/D", "/C", "mklink", "/J", "Redirected"])
        .arg(outside)
        .output()
        .unwrap();
    assert!(linked.status.success(), "{linked:?}");
    let listing = found(&project);
    assert!(listing.files.is_empty());
    assert_eq!(listing.unreadable[0].0, "Assets/Redirected");
}

#[cfg(windows)]
fn copy_windows_times(source: &Path, destination: &Path) {
    use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};

    const WRITE_ATTRIBUTES: u32 = 0x100;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let source = fs::metadata(source).unwrap();
    fs::OpenOptions::new()
        .access_mode(WRITE_ATTRIBUTES)
        .custom_flags(BACKUP_SEMANTICS)
        .open(destination)
        .unwrap()
        .set_times(
            fs::FileTimes::new()
                .set_created(source.created().unwrap())
                .set_modified(source.modified().unwrap()),
        )
        .unwrap();
}

// Windows can deny rename while the enumerator itself holds a parent.
// Keep the real enumerated entry, release those handles, then feed that
// entry to the same candidate or descent check after a successful swap.
// A second observation of the filename would instead bless its new owner.
#[cfg(windows)]
fn before_swap(project: &ProjectDirectory, parent: Option<&str>, name: &str) -> Entry {
    let root = Directory::open(project).unwrap();
    let folder = match parent {
        Some(folder) => root.open_child(folder).unwrap(),
        None => root,
    };
    folder
        .entries()
        .unwrap()
        .map(Result::unwrap)
        .find(|entry| entry.name == name)
        .unwrap()
}

#[cfg(windows)]
fn swap(original: &Path, replacement: &Path) {
    let moved = original.with_added_extension("moved");
    fs::rename(original, &moved).unwrap();
    fs::rename(replacement, original).unwrap();
    copy_windows_times(&moved, original);
    let old = fs::metadata(moved).unwrap();
    let new = fs::metadata(original).unwrap();
    assert_eq!(old.created().unwrap(), new.created().unwrap());
    assert_eq!(old.modified().unwrap(), new.modified().unwrap());
    if old.is_file() {
        assert_eq!(old.len(), new.len());
    }
}

#[test]
#[cfg(windows)]
fn project_uses_walk_refuses_same_metadata_file_swap_during_listing() {
    let (_home, project) = fixture();
    let name = "main.scene.json";
    let original = project.root().join(name);
    let replacement = project.root().join("replacement");
    fs::write(&original, "first").unwrap();
    fs::write(&replacement, "other").unwrap();
    let entry = before_swap(&project, None, name);
    swap(&original, &replacement);
    let root = Directory::open(&project).unwrap();
    let result = Scan::candidate(
        &root,
        &entry,
        name,
        name,
        FileKind::Scene,
        &[root.identity().unwrap()],
    );
    assert_eq!(result.err().as_deref(), Some(CHANGED));
    assert_eq!(found(&project).files.len(), 1);
}

#[test]
#[cfg(windows)]
fn project_uses_walk_refuses_same_metadata_directory_swap_during_listing() {
    let (_home, project) = fixture();
    let original = project.root().join("Assets/Nested");
    let replacement = project.root().join("Replacement");
    fs::create_dir(&replacement).unwrap();
    fs::write(replacement.join("replacement.prefab"), "other").unwrap();
    let entry = before_swap(&project, Some("Assets"), "Nested");
    swap(&original, &replacement);
    let root = Directory::open(&project).unwrap();
    let assets = root.open_child("Assets").unwrap();
    let mut scan = Scan {
        read_names: &mut |_| Vec::new(),
        listing: Listing::default(),
        entries: 0,
        halted: false,
        kind_of: &kind_of,
        cancelled: &|| false,
    };
    let mut ancestors = vec![root.identity().unwrap(), assets.identity().unwrap()];
    scan.descend(&assets, &entry, "Nested", "Assets/Nested", &mut ancestors);
    assert!(scan.listing.files.is_empty());
    assert_eq!(
        scan.listing.unreadable,
        [("Assets/Nested".into(), CHANGED.into())]
    );
    assert_eq!(
        found(&project).files[0].relative,
        "Assets/Nested/replacement.prefab"
    );
}
