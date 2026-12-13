use super::*;

/// A project folder under the checkout's `target/tmp`, removed on drop.
fn project() -> tempfile::TempDir {
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&temporary).unwrap();
    tempfile::Builder::new()
        .prefix("script-files-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Every path a script might give that names something outside Assets, a
/// file the editor writes, or a name some file system cannot hold is
/// refused by name, before anything touches the disk.
#[test]
fn every_path_escape_and_unusable_name_is_refused_by_name() {
    let long = format!("{}.txt", "a".repeat(MAX_PATH_BYTES - 3));
    let deep = format!("{}x.txt", "d/".repeat(MAX_FOLDERS + 1));
    let cases: &[(&str, &str)] = &[
        ("", "needs a path in Assets, such as \"Data/levels.lua\""),
        (
            "/etc/passwd.txt",
            "must be relative to Assets, not start with / or a drive",
        ),
        ("C:/Windows/x.txt", "must be relative to Assets"),
        ("c:x.txt", "must be relative to Assets"),
        ("../x.txt", "must not use . or .. or an empty name"),
        ("Data/../../x.txt", "must not use . or .. or an empty name"),
        ("./x.txt", "must not use . or .. or an empty name"),
        ("Data/./x.txt", "must not use . or .. or an empty name"),
        ("Data//x.txt", "must not use . or .. or an empty name"),
        ("Data/", "must not use . or .. or an empty name"),
        ("Data\\x.txt", "must separate folders with /"),
        ("..\\x.txt", "must separate folders with /"),
        ("\\\\server\\share\\x.txt", "must separate folders with /"),
        ("Data/x\n.txt", "has a character file names cannot use"),
        ("x\0.txt", "has a character file names cannot use"),
        ("x\u{7f}.txt", "has a character file names cannot use"),
        ("ab:stream.txt", "has a character file names cannot use"),
        ("a<b.txt", "has a character file names cannot use"),
        ("a>b.txt", "has a character file names cannot use"),
        ("a|b.txt", "has a character file names cannot use"),
        ("a?.txt", "has a character file names cannot use"),
        ("a*.txt", "has a character file names cannot use"),
        ("a\"b.txt", "has a character file names cannot use"),
        (".hidden.txt", "must not name a hidden file or folder"),
        ("Data/.git/x.txt", "must not name a hidden file or folder"),
        (".rot-assets.json", "must not name a hidden file or folder"),
        ("x.txt.", "has a name that ends in a dot or a space"),
        ("x.txt ", "has a name that ends in a dot or a space"),
        ("Data./x.txt", "has a name that ends in a dot or a space"),
        ("Data /x.txt", "has a name that ends in a dot or a space"),
        (
            "CON.txt",
            "uses a name Windows reserves, such as CON or NUL",
        ),
        ("nul.txt", "uses a name Windows reserves"),
        ("Data/com1.txt", "uses a name Windows reserves"),
        ("lpt9.md", "uses a name Windows reserves"),
        ("aux/x.txt", "uses a name Windows reserves"),
        ("COM¹.txt", "uses a name Windows reserves"),
        ("conout$.txt", "uses a name Windows reserves"),
        ("Prn .txt", "uses a name Windows reserves"),
        (
            "Assets/x.txt",
            "must be relative to Assets; leave out Assets/",
        ),
        ("assets/Data/x.txt", "leave out Assets/"),
        (&long, "is longer than 200 bytes"),
        (&deep, "is more than 16 folders deep"),
        (
            "x.lua.rotmeta",
            "is not a file type scripts use: .lua .json .csv .txt .md .wgsl",
        ),
        ("x.rotmeta", "is not a file type scripts use"),
        ("Crate.prefab", "is not a file type scripts use"),
        ("Hero.vscript", "is not a file type scripts use"),
        ("tool.exe", "is not a file type scripts use"),
        ("photo.png", "is not a file type scripts use"),
        ("README", "is not a file type scripts use"),
        ("Data/x.json/", "must not use . or .. or an empty name"),
        (
            "main.scene.json",
            "is a file the editor writes; scripts cannot",
        ),
        ("Materials/Red.material.json", "is a file the editor writes"),
        ("x.SCENE.JSON", "is a file the editor writes"),
    ];
    for (path, expected) in cases {
        let error = check_path(path, &TYPES).unwrap_err();
        assert!(error.contains(expected), "{path:?}: {error}");
        // The message names the path, escaped, so a creator can find it.
        if !path.is_empty() {
            assert!(
                error.starts_with('"') || error.starts_with("a run"),
                "{error}"
            );
        }
    }
    // The escape of a control character keeps the message on one line.
    assert!(!check_path("x\n.txt", &TYPES).unwrap_err().contains('\n'));

    for (path, folders, name) in [
        ("levels.lua", vec![], "levels.lua"),
        ("Data/Levels/one.json", vec!["Data", "Levels"], "one.json"),
        ("Data/table.CSV", vec!["Data"], "table.CSV"),
        ("notes.md", vec![], "notes.md"),
        ("Shaders/water.wgsl", vec!["Shaders"], "water.wgsl"),
        ("a b/c d.txt", vec!["a b"], "c d.txt"),
        ("Ünï/ファイル.txt", vec!["Ünï"], "ファイル.txt"),
        ("Console.txt", vec![], "Console.txt"),
        ("COM10.txt", vec![], "COM10.txt"),
        ("Assets.txt", vec![], "Assets.txt"),
        ("x.v2.lua", vec![], "x.v2.lua"),
    ] {
        assert_eq!(
            check_path(path, &TYPES),
            Ok(AssetPath { folders, name }),
            "{path}"
        );
    }
}

/// A file is staged beside its destination under a hidden name and takes
/// its name only at commit; the folders it needed are made, and a
/// rollback after commit removes the file and those folders.
#[test]
fn a_write_takes_its_name_at_commit_and_a_rollback_removes_it_and_its_folders() {
    let folder = project();
    let root = folder.path();
    let mut files = RunFiles::default();
    files
        .write(root, "Data/Levels/list.lua", b"return { 1 }", false)
        .unwrap();
    let levels = root.join("Assets/Data/Levels");
    let staged = names(&levels);
    assert_eq!(staged.len(), 1);
    assert!(staged[0].starts_with(".rot-script-"), "{staged:?}");
    assert!(!levels.join("list.lua").exists());
    // The run reads what it wrote.
    assert_eq!(
        files.read(root, "Data/Levels/list.lua").unwrap(),
        "return { 1 }"
    );

    files.commit().unwrap();
    assert_eq!(names(&levels), ["list.lua"]);
    assert_eq!(fs::read(levels.join("list.lua")).unwrap(), b"return { 1 }");
    assert_eq!(files.written(), ["Assets/Data/Levels/list.lua"]);

    assert!(files.roll_back().is_empty());
    assert!(!root.join("Assets").exists(), "Assets was made by the run");
}

#[test]
fn replacing_needs_overwrite_and_a_rollback_restores_the_exact_bytes() {
    let folder = project();
    let root = folder.path();
    fs::create_dir_all(root.join("Assets/Data")).unwrap();
    let original = b"line one\r\nline two\xe2\x80\xa6\n".to_vec();
    fs::write(root.join("Assets/Data/table.csv"), &original).unwrap();

    let mut files = RunFiles::default();
    let error = files
        .write(root, "Data/table.csv", b"a,b\n", false)
        .unwrap_err();
    assert_eq!(
        error,
        "\"Data/table.csv\" exists; pass { overwrite = true } to replace it"
    );
    files.write(root, "Data/table.csv", b"a,b\n", true).unwrap();
    // A second write of the same file in the run needs nothing more.
    files
        .write(root, "Data/table.csv", b"c,d\n", false)
        .unwrap();
    files.write(root, "Data/new.txt", b"new", false).unwrap();
    // The file keeps its old text until commit.
    assert_eq!(
        fs::read(root.join("Assets/Data/table.csv")).unwrap(),
        original
    );
    files.commit().unwrap();
    assert_eq!(
        fs::read(root.join("Assets/Data/table.csv")).unwrap(),
        b"c,d\n"
    );

    assert!(files.roll_back().is_empty());
    assert_eq!(
        fs::read(root.join("Assets/Data/table.csv")).unwrap(),
        original
    );
    assert_eq!(names(&root.join("Assets/Data")), ["table.csv"]);
}

#[test]
fn a_file_that_appears_before_commit_is_not_replaced_and_the_run_is_put_back() {
    let folder = project();
    let root = folder.path();
    let mut files = RunFiles::default();
    files.write(root, "first.txt", b"one", false).unwrap();
    files.write(root, "second.txt", b"two", false).unwrap();
    // Another program saves second.txt during the run.
    fs::write(root.join("Assets/second.txt"), "theirs").unwrap();
    let error = files.commit().unwrap_err();
    assert!(error.starts_with("\"second.txt\" exists"), "{error}");
    assert_eq!(
        fs::read_to_string(root.join("Assets/second.txt")).unwrap(),
        "theirs"
    );
    assert!(!root.join("Assets/first.txt").exists());
    assert_eq!(names(&root.join("Assets")), ["second.txt"]);
}

#[test]
fn bounds_are_named_in_each_error() {
    let folder = project();
    let root = folder.path();
    let mut files = RunFiles::default();
    let big = vec![b'a'; MAX_FILE_BYTES + 1];
    assert_eq!(
        files.write(root, "big.txt", &big, false).unwrap_err(),
        "\"big.txt\" is over 1 MiB"
    );
    assert_eq!(
        files
            .write(root, "bad.txt", b"\xff\xfe", false)
            .unwrap_err(),
        "\"bad.txt\" is not UTF-8 text"
    );
    // A run writes at most 32 MiB in all.
    let full = vec![b'a'; MAX_FILE_BYTES];
    for index in 0..MAX_RUN_BYTES / MAX_FILE_BYTES {
        files
            .write(root, &format!("Big/{index}.txt"), &full, false)
            .unwrap();
    }
    assert_eq!(
        files.write(root, "one.txt", b"a", false).unwrap_err(),
        "a run writes at most 32 MiB in all"
    );
    drop(files);
    // A run writes at most 256 files.
    let mut files = RunFiles::default();
    for index in 0..MAX_WRITES {
        files
            .write(root, &format!("Many/{index}.txt"), b"x", false)
            .unwrap();
    }
    assert_eq!(
        files.write(root, "one.txt", b"a", false).unwrap_err(),
        "a run writes at most 256 files"
    );
    assert!(files.roll_back().is_empty());
    // A run reads at most 1,024 files, a file of at most 1 MiB, as UTF-8.
    fs::create_dir_all(root.join("Assets")).unwrap();
    fs::write(root.join("Assets/small.txt"), "small").unwrap();
    fs::write(root.join("Assets/large.txt"), &big).unwrap();
    fs::write(root.join("Assets/binary.txt"), b"\xff").unwrap();
    let mut files = RunFiles::default();
    assert_eq!(
        files.read(root, "large.txt").unwrap_err(),
        "\"large.txt\" is over 1 MiB"
    );
    assert_eq!(
        files.read(root, "binary.txt").unwrap_err(),
        "\"binary.txt\" is not UTF-8 text"
    );
    assert_eq!(
        files.read(root, "gone.txt").unwrap_err(),
        "\"gone.txt\" does not exist"
    );
    assert_eq!(
        files.read(root, "Gone/x.txt").unwrap_err(),
        "\"Gone/x.txt\" does not exist"
    );
    for _ in 4..MAX_READS {
        assert_eq!(files.read(root, "small.txt").unwrap(), "small");
    }
    assert_eq!(
        files.read(root, "small.txt").unwrap_err(),
        "a run reads at most 1024 files"
    );
    // Replacing a file over the size bound is refused too: it could not be
    // put back.
    let mut files = RunFiles::default();
    assert_eq!(
        files.write(root, "large.txt", b"x", true).unwrap_err(),
        "\"large.txt\" is over 1 MiB"
    );
}

#[test]
fn folders_and_files_that_are_not_what_the_path_says_are_refused() {
    let folder = project();
    let root = folder.path();
    fs::create_dir_all(root.join("Assets/Folder.txt")).unwrap();
    fs::write(root.join("Assets/Data"), "a file").unwrap();
    let mut files = RunFiles::default();
    assert_eq!(
        files.write(root, "Data/x.txt", b"x", false).unwrap_err(),
        "\"Data/x.txt\": Assets/Data is a file, not a folder"
    );
    assert_eq!(
        files.write(root, "Folder.txt", b"x", true).unwrap_err(),
        "\"Folder.txt\" is a folder or a special file"
    );
    assert_eq!(
        files.read(root, "Folder.txt").unwrap_err(),
        "\"Folder.txt\" is a folder or a special file"
    );
    assert!(files.roll_back().is_empty());
    assert_eq!(names(&root.join("Assets")), ["Data", "Folder.txt"]);
}

/// Symlinks made in the test's own folder: a folder link out of Assets, a
/// folder link inside Assets, a file link to a file outside, and Assets
/// itself as a link. None is written through or read through, and the
/// files outside are unchanged.
#[test]
#[cfg(unix)]
fn symlinks_are_never_written_or_read_through() {
    use std::os::unix::fs::symlink;
    let folder = project();
    let root = folder.path().join("Project");
    let outside = folder.path().join("Outside");
    fs::create_dir_all(root.join("Assets/Real")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "outside").unwrap();
    symlink(&outside, root.join("Assets/Out")).unwrap();
    symlink(root.join("Assets/Real"), root.join("Assets/In")).unwrap();
    symlink(outside.join("secret.txt"), root.join("Assets/secret.txt")).unwrap();
    symlink("../../Outside/secret.txt", root.join("Assets/relative.txt")).unwrap();

    let mut files = RunFiles::default();
    for (path, overwrite) in [
        ("Out/secret.txt", true),
        ("Out/new.txt", false),
        ("Out/Deeper/new.txt", false),
        ("In/new.txt", false),
        ("secret.txt", true),
        ("relative.txt", true),
    ] {
        let error = files.write(&root, path, b"script", overwrite).unwrap_err();
        assert_eq!(error, format!("\"{path}\" goes through a symlink"));
        let error = files.read(&root, path).unwrap_err();
        assert!(
            error == format!("\"{path}\" goes through a symlink")
                || error == format!("\"{path}\" does not exist"),
            "{error}"
        );
    }
    assert!(files.roll_back().is_empty());
    assert_eq!(
        fs::read_to_string(outside.join("secret.txt")).unwrap(),
        "outside"
    );
    assert_eq!(names(&outside), ["secret.txt"]);
    assert!(names(&root.join("Assets/Real")).is_empty());

    // Assets itself a link to a folder elsewhere.
    let linked = folder.path().join("Linked");
    fs::create_dir_all(&linked).unwrap();
    symlink(&outside, linked.join("Assets")).unwrap();
    let mut files = RunFiles::default();
    assert_eq!(
        files.write(&linked, "x.txt", b"x", false).unwrap_err(),
        "\"x.txt\" goes through a symlink"
    );
    assert_eq!(
        files.read(&linked, "secret.txt").unwrap_err(),
        "\"secret.txt\" goes through a symlink"
    );
    assert_eq!(names(&outside), ["secret.txt"]);

    // A hard link to a file outside is not read.
    fs::hard_link(
        outside.join("secret.txt"),
        root.join("Assets/Real/hard.txt"),
    )
    .unwrap();
    let mut files = RunFiles::default();
    assert_eq!(
        files.read(&root, "Real/hard.txt").unwrap_err(),
        "\"Real/hard.txt\" has other hard links"
    );
}

/// The temporary file sits in the destination folder: if a symlink takes
/// the destination's place after the write, the rename replaces the link
/// itself and the file it pointed at is unchanged.
#[test]
#[cfg(unix)]
fn a_symlink_put_in_place_before_commit_is_refused_and_never_followed() {
    use std::os::unix::fs::symlink;
    let folder = project();
    let root = folder.path().join("Project");
    let outside = folder.path().join("outside.txt");
    fs::create_dir_all(root.join("Assets")).unwrap();
    fs::write(&outside, "outside").unwrap();
    fs::write(root.join("Assets/data.txt"), "before").unwrap();
    let mut files = RunFiles::default();
    files.write(&root, "data.txt", b"script", true).unwrap();
    fs::remove_file(root.join("Assets/data.txt")).unwrap();
    symlink(&outside, root.join("Assets/data.txt")).unwrap();
    let error = files.commit().unwrap_err();
    assert_eq!(error, "\"data.txt\" goes through a symlink");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside");
}

/// What a rollback cannot put back is listed with why.
#[test]
fn a_rollback_that_cannot_remove_a_folder_says_which_and_why() {
    let folder = project();
    let root = folder.path();
    let mut files = RunFiles::default();
    files.write(root, "Made/x.txt", b"x", false).unwrap();
    files.commit().unwrap();
    // Something else puts a file in the folder the run made.
    fs::write(root.join("Assets/Made/other.txt"), "other").unwrap();
    let left = files.roll_back();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left[0].starts_with("Assets/Made ("), "{left:?}");
    assert!(left[1].starts_with("Assets ("), "{left:?}");
    assert!(!root.join("Assets/Made/x.txt").exists());
    assert!(left_message(&left).starts_with("These files could not be put back: Assets/Made ("));
}

#[test]
#[cfg(any(target_os = "linux", windows))]
fn path_references_block_script_publication_during_move_recheck() {
    use crate::scene_editor::project_startup::ProjectDirectory;
    let folder = project();
    let root = folder.path();
    fs::create_dir_all(root.join("Assets")).unwrap();
    let file = root.join("Assets/tool.lua");
    fs::write(&file, "return {}").unwrap();
    let mut files = RunFiles::default();
    files
        .write(root, "tool.lua", b"return require('helper')", true)
        .unwrap();
    let held = ProjectDirectory::capture(root).unwrap();
    held.with_move_lock(|| {
        assert!(files.commit().is_err());
        assert_eq!(fs::read(&file).unwrap(), b"return {}");
        Ok(())
    })
    .unwrap();
    files.commit().unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"return require('helper')");
    assert!(files.roll_back().is_empty());
    assert_eq!(fs::read(&file).unwrap(), b"return {}");
}
