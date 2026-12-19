//! Asset packages: one folder of a project's Assets, with its sidecars, as a
//! single file another project can unpack. References survive because the
//! sidecars carry the asset IDs.
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

/// The file extension of a package.
pub(super) const EXTENSION: &str = "rotpackage";
/// The sidecar that holds an asset's ID.
const SIDECAR: &str = ".rotmeta";
const MAX_ENTRIES: usize = 20_000;
const MAX_BYTES: u64 = 4 << 30;

/// What an export or an import did.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Summary {
    /// The folder exported, or the folder the import made, relative to the project.
    pub(super) folder: PathBuf,
    pub(super) files: usize,
}

fn failed(what: &str, error: impl std::fmt::Display) -> String {
    format!("{what}: {error}")
}

/// Packages travel between projects on different operating systems.
fn plain_name(name: &str) -> bool {
    !name.starts_with('.') && rot_support::platform::valid_windows_leaf(name)
}

fn name_taken(assets: &Path, name: &str) -> io::Result<bool> {
    // Also let the filesystem catch aliases such as Windows short names.
    if assets.join(name).try_exists()? {
        return Ok(true);
    }
    #[cfg(not(windows))]
    let folded = name.to_uppercase();
    for entry in fs::read_dir(assets)? {
        let existing = entry?.file_name();
        let Some(existing) = existing.to_str() else {
            continue;
        };
        #[cfg(windows)]
        let same = rot_support::platform::windows_names_equal(existing, name);
        #[cfg(not(windows))]
        let same = existing.to_uppercase() == folded;
        if same {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Write `folder` (relative to the project, inside `Assets`) to `destination`.
pub(super) fn export(project: &Path, folder: &Path, destination: &Path) -> Result<Summary, String> {
    let mut parts = folder.components();
    if parts.next() != Some(Component::Normal("Assets".as_ref()))
        || parts.any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err("A package is made from a folder inside Assets.".into());
    }
    let source = project.join(folder);
    if !fs::symlink_metadata(&source).is_ok_and(|meta| meta.is_dir()) {
        return Err(format!("{} is not a folder.", folder.display()));
    }
    // The whole of Assets is packaged under the project's name, or as
    // "Assets" when that name cannot be a folder in a package.
    let name = |path: &Path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .filter(|name| plain_name(name))
            .map(str::to_owned)
    };
    let top = if folder == Path::new("Assets") {
        name(project).unwrap_or_else(|| "Assets".into())
    } else {
        name(folder).ok_or("The folder's name cannot be used for a package.")?
    };

    let partial = destination.with_extension(format!("{EXTENSION}.part"));
    let written = (|| -> Result<usize, String> {
        let file =
            File::create(&partial).map_err(|error| failed("Cannot write the package", error))?;
        let mut archive = tar::Builder::new(GzEncoder::new(file, Compression::default()));
        let mut files = 0;
        let mut entries = 0;
        append_folder(
            &mut archive,
            &source,
            Path::new(&top),
            &mut files,
            &mut entries,
        )?;
        let file = archive
            .into_inner()
            .and_then(GzEncoder::finish)
            .map_err(|error| failed("Cannot write the package", error))?;
        file.sync_all()
            .map_err(|error| failed("Cannot write the package", error))?;
        Ok(files)
    })();
    match written {
        Ok(files) => {
            fs::rename(&partial, destination)
                .map_err(|error| failed("Cannot write the package", error))?;
            Ok(Summary {
                folder: folder.into(),
                files,
            })
        }
        Err(error) => {
            let _ = fs::remove_file(&partial);
            Err(error)
        }
    }
}

fn append_folder(
    archive: &mut tar::Builder<GzEncoder<File>>,
    source: &Path,
    member: &Path,
    files: &mut usize,
    entries: &mut usize,
) -> Result<(), String> {
    let unreadable = |error| failed("Cannot read the folder", error);
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Directory);
    header.set_mode(0o755);
    header.set_size(0);
    archive
        .append_data(&mut header, member, io::empty())
        .map_err(|error| failed("Cannot write the package", error))?;
    let mut names = fs::read_dir(source)
        .map_err(unreadable)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<io::Result<Vec<_>>>()
        .map_err(unreadable)?;
    names.sort_unstable();
    for name in names {
        let Some(text) = name.to_str() else {
            return Err("A file name in the folder is not valid text.".into());
        };
        // Caches and other hidden files are not part of the content.
        if text.starts_with('.') {
            continue;
        }
        if !plain_name(text) {
            return Err(format!(
                "Rename {text} before exporting. Use a name valid on Windows."
            ));
        }
        *entries += 1;
        if *entries > MAX_ENTRIES {
            return Err("The folder has too many files for one package.".into());
        }
        let path = source.join(&name);
        let meta = fs::symlink_metadata(&path).map_err(unreadable)?;
        if meta.is_dir() {
            append_folder(archive, &path, &member.join(&name), files, entries)?;
        } else if meta.is_file() {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_mode(0o644);
            header.set_size(meta.len());
            let file = File::open(&path).map_err(unreadable)?;
            archive
                .append_data(&mut header, member.join(&name), file.take(meta.len()))
                .map_err(|error| failed("Cannot write the package", error))?;
            *files += 1;
        } else {
            return Err(format!(
                "{} is a link or a special file; a package holds only files and folders.",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Unpack `archive` into the project's Assets as a new folder.
pub(super) fn import(project: &Path, archive: &Path) -> Result<Summary, String> {
    let assets = project.join("Assets");
    if !assets.is_dir() {
        return Err("This project has no Assets folder.".into());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let staging = project.join(format!(".rot-package-{}-{stamp}", std::process::id()));
    fs::create_dir(&staging).map_err(|error| failed("Cannot unpack here", error))?;
    let result = unpack(&assets, archive, &staging);
    let _ = fs::remove_dir_all(&staging);
    result
}

fn unpack(assets: &Path, archive: &Path, staging: &Path) -> Result<Summary, String> {
    let unreadable = |error| failed("Cannot read the package", error);
    let file = File::open(archive).map_err(unreadable)?;
    let mut reader = tar::Archive::new(GzDecoder::new(file));
    let mut top: Option<String> = None;
    let (mut entries, mut bytes, mut files) = (0usize, 0u64, 0usize);
    for entry in reader.entries().map_err(unreadable)? {
        let mut entry = entry.map_err(unreadable)?;
        entries += 1;
        if entries > MAX_ENTRIES {
            return Err("The package has too many files.".into());
        }
        let kind = entry.header().entry_type();
        if !matches!(kind, tar::EntryType::Regular | tar::EntryType::Directory) {
            return Err("The package holds something other than files and folders.".into());
        }
        // Check the archive spelling before the host can interpret backslashes,
        // drive prefixes or dot components. Tar uses / on every platform.
        let raw = entry.path_bytes();
        let path =
            std::str::from_utf8(&raw).map_err(|error| failed("Cannot read the package", error))?;
        let path = if kind == tar::EntryType::Directory {
            path.strip_suffix('/').unwrap_or(path)
        } else {
            path
        };
        if !path.split('/').all(plain_name) {
            return Err(format!("The package has an unsafe path: {path}"));
        }
        let (folder, child) = path.split_once('/').unwrap_or((path, ""));
        match &top {
            None => {
                if name_taken(assets, folder)
                    .map_err(|error| failed("Cannot read Assets", error))?
                {
                    return Err(format!(
                        "Assets already has a folder or file named {folder}. Rename it or the package's folder first."
                    ));
                }
                top = Some(folder.to_owned());
            }
            Some(top) if top == folder => {}
            Some(_) => return Err("The package has more than one top-level folder.".into()),
        }
        let target = staging.join(path);
        if kind == tar::EntryType::Directory {
            fs::create_dir_all(&target).map_err(|error| failed("Cannot unpack", error))?;
            continue;
        }
        if child.is_empty() {
            return Err("The package has a file outside its folder.".into());
        }
        bytes = bytes.saturating_add(entry.size());
        if bytes > MAX_BYTES {
            return Err("The package is larger than 4 GiB.".into());
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| failed("Cannot unpack", error))?;
        }
        let mut out = File::create_new(&target).map_err(|error| failed("Cannot unpack", error))?;
        io::copy(&mut entry, &mut out).map_err(|error| failed("Cannot unpack", error))?;
        files += 1;
    }
    let top = top.ok_or("The package is empty.")?;
    if !staging.join(&top).is_dir() {
        return Err("The package has a file outside its folder.".into());
    }
    // An ID this project already has would make two assets answer to it.
    let mut existing = BTreeMap::new();
    asset_ids(assets, &mut existing)?;
    let mut incoming = BTreeMap::new();
    asset_ids(&staging.join(&top), &mut incoming)?;
    let unique: BTreeSet<_> = incoming.values().collect();
    if unique.len() != incoming.len() {
        return Err("The package has two assets with the same ID.".into());
    }
    if let Some((sidecar, _)) = incoming
        .iter()
        .find(|(_, id)| existing.values().any(|known| known == *id))
    {
        return Err(format!(
            "This project already has the asset of {}. A package can be imported once.",
            sidecar
                .strip_prefix(staging)
                .unwrap_or(sidecar)
                .with_extension("")
                .to_string_lossy()
                .replace('\\', "/")
        ));
    }
    fs::rename(staging.join(&top), assets.join(&top))
        .map_err(|error| failed("Cannot move the folder into Assets", error))?;
    Ok(Summary {
        folder: Path::new("Assets").join(top),
        files,
    })
}

/// The ID in each sidecar under `folder`, by sidecar path. A sidecar that is
/// not a readable `{"id": ...}` is left for the asset import to report.
fn asset_ids(folder: &Path, ids: &mut BTreeMap<PathBuf, String>) -> Result<(), String> {
    let unreadable = |error| failed("Cannot read the folder", error);
    for entry in fs::read_dir(folder).map_err(unreadable)? {
        let path = entry.map_err(unreadable)?.path();
        let meta = fs::symlink_metadata(&path).map_err(unreadable)?;
        if meta.is_dir() {
            asset_ids(&path, ids)?;
        } else if meta.is_file()
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(SIDECAR))
        {
            let id = fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                .and_then(|value| value["id"].as_str().map(str::to_owned));
            if let Some(id) = id {
                ids.insert(path, id);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project whose Assets holds a Props folder with two assets, one of
    /// them in a nested folder, a cache and a hidden file.
    fn source_project() -> tempfile::TempDir {
        let project = tempfile::tempdir().unwrap();
        let props = project.path().join("Assets/Props");
        fs::create_dir_all(props.join("Sounds")).unwrap();
        fs::create_dir_all(props.join(".rot-cache")).unwrap();
        fs::write(props.join("crate.lua"), "return {}\n").unwrap();
        fs::write(props.join("crate.lua.rotmeta"), r#"{"id": "asset-crate"}"#).unwrap();
        fs::write(props.join("Sounds/thud.wav"), [1u8, 2, 3, 4]).unwrap();
        fs::write(
            props.join("Sounds/thud.wav.rotmeta"),
            r#"{"id": "asset-thud"}"#,
        )
        .unwrap();
        fs::write(props.join(".rot-cache/cooked.bin"), [9u8; 16]).unwrap();
        fs::write(props.join(".hidden"), "x").unwrap();
        fs::write(project.path().join("Assets/other.lua"), "return {}\n").unwrap();
        project
    }

    fn empty_project() -> tempfile::TempDir {
        let project = tempfile::tempdir().unwrap();
        fs::create_dir(project.path().join("Assets")).unwrap();
        project
    }

    fn listing(root: &Path) -> Vec<String> {
        fn walk(root: &Path, folder: &Path, found: &mut Vec<String>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, found);
                } else {
                    found.push(
                        path.strip_prefix(root)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        let mut found = Vec::new();
        walk(root, root, &mut found);
        found.sort();
        found
    }

    fn package(project: &Path) -> PathBuf {
        let file = project.join("props.rotpackage");
        let made = export(project, Path::new("Assets/Props"), &file).unwrap();
        assert_eq!(
            made,
            Summary {
                folder: "Assets/Props".into(),
                files: 4
            }
        );
        file
    }

    #[test]
    fn a_folder_round_trips_into_another_project_with_its_ids() {
        let source = source_project();
        let file = package(source.path());
        assert!(!source.path().join("props.rotpackage.part").exists());
        let target = empty_project();
        fs::write(target.path().join("Assets/keep.lua"), "return {}\n").unwrap();
        let made = import(target.path(), &file).unwrap();
        assert_eq!(
            made,
            Summary {
                folder: "Assets/Props".into(),
                files: 4
            }
        );
        // The content and its sidecars arrive; the cache and hidden file do not.
        assert_eq!(
            listing(&target.path().join("Assets")),
            [
                "Props/Sounds/thud.wav",
                "Props/Sounds/thud.wav.rotmeta",
                "Props/crate.lua",
                "Props/crate.lua.rotmeta",
                "keep.lua",
            ]
        );
        assert_eq!(
            fs::read(target.path().join("Assets/Props/Sounds/thud.wav")).unwrap(),
            [1, 2, 3, 4]
        );
        let mut ids = BTreeMap::new();
        asset_ids(&target.path().join("Assets"), &mut ids).unwrap();
        assert_eq!(
            ids.values().collect::<Vec<_>>(),
            ["asset-thud", "asset-crate"]
        );
        // Nothing is left beside Assets.
        assert_eq!(
            fs::read_dir(target.path()).unwrap().count(),
            1,
            "only Assets remains"
        );
        // The asset store reads the imported script as an asset with its ID.
        let (store, _) = rot_assets::AssetStore::open_project(target.path()).unwrap();
        assert!(store.asset_info("asset-crate").is_some());
    }

    #[test]
    fn importing_twice_or_over_a_folder_is_refused_and_changes_nothing() {
        let source = source_project();
        let file = package(source.path());
        let target = empty_project();
        import(target.path(), &file).unwrap();
        let before = listing(target.path());
        let again = import(target.path(), &file).unwrap_err();
        assert!(
            again.contains("already has a folder or file named Props"),
            "{again}"
        );
        // With the folder renamed, the IDs still say it is here already.
        fs::rename(
            target.path().join("Assets/Props"),
            target.path().join("Assets/Old"),
        )
        .unwrap();
        let ids = import(target.path(), &file).unwrap_err();
        assert!(ids.contains("already has the asset of Props/"), "{ids}");
        assert!(ids.contains("imported once"), "{ids}");
        fs::rename(
            target.path().join("Assets/Old"),
            target.path().join("Assets/Props"),
        )
        .unwrap();
        assert_eq!(listing(target.path()), before);
    }

    /// A gzip tar holding these entries, for archives `export` never writes.
    fn archive(entries: &[(&str, tar::EntryType, &[u8])]) -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("bad.rotpackage");
        let mut builder = tar::Builder::new(GzEncoder::new(
            File::create(&file).unwrap(),
            Compression::fast(),
        ));
        for (path, kind, bytes) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(*kind);
            header.set_mode(0o644);
            header.set_size(bytes.len() as u64);
            if *kind == tar::EntryType::Symlink {
                header.set_link_name("/etc/passwd").unwrap();
            }
            // Write the name bytes directly: `append_data` refuses `..`.
            let name = &mut header.as_old_mut().name;
            name[..path.len()].copy_from_slice(path.as_bytes());
            header.set_cksum();
            builder.append(&header, *bytes).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
        (folder, file)
    }

    #[test]
    fn nonportable_member_names_are_refused_before_publication() {
        use tar::EntryType::Regular;
        for path in [
            "Nul/crate.lua",
            "Props/aux.txt",
            "Props/cOm1.lua",
            "Props/LPT²/thud.wav",
            "Props/con .lua",
            "Props/bad./a.lua",
            "Props/bad ",
            "Props/a:b",
            "Props/a?b",
            "Props/back\\slash",
            "Props/a|b",
            "Props/a*b",
            "Props/a<b",
            "Props/a>b",
            "Props/a\"b",
            "Props/a\nb",
        ] {
            let (_keep, file) = archive(&[(path, Regular, b"x")]);
            let target = empty_project();
            let error = import(target.path(), &file).unwrap_err();
            assert!(error.contains("unsafe path"), "{path}: {error}");
            assert_eq!(fs::read_dir(target.path()).unwrap().count(), 1);
            assert_eq!(
                fs::read_dir(target.path().join("Assets")).unwrap().count(),
                0
            );
        }
    }

    #[test]
    fn case_only_folder_clashes_preserve_existing_content() {
        for (incoming, existing) in [("Props", "pROPS"), ("Été", "été")] {
            let (_keep, file) = archive(&[(
                &format!("{incoming}/new.lua"),
                tar::EntryType::Regular,
                b"x",
            )]);
            let target = empty_project();
            let assets = target.path().join("Assets");
            let folder = assets.join(existing);
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("keep.lua"), b"kept").unwrap();
            let error = import(target.path(), &file).unwrap_err();
            assert!(error.contains("already has a folder or file"), "{error}");
            assert_eq!(fs::read_dir(&assets).unwrap().count(), 1);
            assert_eq!(listing(&folder), ["keep.lua"]);
            assert_eq!(fs::read(folder.join("keep.lua")).unwrap(), b"kept");
        }
    }

    #[test]
    fn plain_single_folder_archive_needs_no_manifest() {
        use tar::EntryType::{Directory, Regular};
        let (_keep, file) = archive(&[
            ("Étude/", Directory, b""),
            ("Étude/COM10.lua", Regular, b"return {}"),
            ("Étude/COM10.lua.rotmeta", Regular, br#"{"id":"old"}"#),
        ]);
        let target = empty_project();
        let imported = import(target.path(), &file).unwrap();
        assert_eq!(imported.files, 2);
        assert_eq!(imported.folder, Path::new("Assets/Étude"));
        assert_eq!(
            fs::read(
                target
                    .path()
                    .join(imported.folder)
                    .join("COM10.lua.rotmeta")
            )
            .unwrap(),
            br#"{"id":"old"}"#
        );
    }

    #[cfg(unix)]
    #[test]
    fn export_refuses_nonportable_children_and_keeps_previous_package() {
        let source = source_project();
        let file = package(source.path());
        let before = fs::read(&file).unwrap();
        fs::write(source.path().join("Assets/Props/Sounds/aux.wav"), b"x").unwrap();
        let error = export(source.path(), Path::new("Assets/Props"), &file).unwrap_err();
        assert!(error.contains("aux.wav"), "{error}");
        assert_eq!(fs::read(&file).unwrap(), before);
        assert!(!file.with_extension("rotpackage.part").exists());
    }

    #[test]
    fn unsafe_archives_are_refused_and_leave_the_project_alone() {
        use tar::EntryType::{Directory, Regular, Symlink};
        for (entries, reason) in [
            (
                vec![
                    ("Props", Directory, &b""[..]),
                    ("Props/../../escape.lua", Regular, b"x"),
                ],
                "unsafe path",
            ),
            (vec![("/tmp/abs.lua", Regular, &b"x"[..])], "unsafe path"),
            (
                vec![
                    ("Props", Directory, &b""[..]),
                    ("Props/.hidden", Regular, b"x"),
                ],
                "unsafe path",
            ),
            (
                vec![("Props", Directory, &b""[..]), ("Props/link", Symlink, b"")],
                "other than files and folders",
            ),
            (
                vec![
                    ("Props", Directory, &b""[..]),
                    ("Props/a.lua", Regular, b"x"),
                    ("Other/b.lua", Regular, b"x"),
                ],
                "more than one top-level folder",
            ),
            (
                vec![("loose.lua", Regular, &b"x"[..])],
                "outside its folder",
            ),
            (vec![], "empty"),
            (
                vec![
                    ("Props", Directory, &b""[..]),
                    ("Props/a.lua.rotmeta", Regular, br#"{"id":"same"}"#),
                    ("Props/b.lua.rotmeta", Regular, br#"{"id":"same"}"#),
                ],
                "two assets with the same ID",
            ),
        ] {
            let (_keep, file) = archive(&entries);
            let target = empty_project();
            fs::write(target.path().join("Assets/keep.lua"), "return {}\n").unwrap();
            let error = import(target.path(), &file).unwrap_err();
            assert!(error.contains(reason), "{reason}: {error}");
            assert_eq!(listing(target.path()), ["Assets/keep.lua"], "{reason}");
            assert_eq!(fs::read_dir(target.path()).unwrap().count(), 1, "{reason}");
        }
        // Not a package at all.
        let target = empty_project();
        let junk = target.path().join("junk.rotpackage");
        fs::write(&junk, b"not an archive").unwrap();
        assert!(import(target.path(), &junk)
            .unwrap_err()
            .contains("Cannot read the package"));
    }

    #[test]
    fn export_refuses_links_and_folders_outside_assets() {
        let source = source_project();
        let out = source.path().join("out.rotpackage");
        for folder in ["", "Library", "Assets/../..", "/etc"] {
            let error = export(source.path(), Path::new(folder), &out).unwrap_err();
            assert!(error.contains("inside Assets"), "{folder}: {error}");
        }
        assert!(export(source.path(), Path::new("Assets/Missing"), &out)
            .unwrap_err()
            .contains("is not a folder"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc/hostname", source.path().join("Assets/Props/link"))
                .unwrap();
            let error = export(source.path(), Path::new("Assets/Props"), &out).unwrap_err();
            assert!(error.contains("is a link or a special file"), "{error}");
            assert!(!out.exists() && !source.path().join("out.rotpackage.part").exists());
        }
        // The whole of Assets goes under the project's own name.
        let parent = tempfile::tempdir().unwrap();
        let whole = parent.path().join("Yard");
        fs::create_dir_all(whole.join("Assets/Props")).unwrap();
        fs::write(whole.join("Assets/a.lua"), "return {}\n").unwrap();
        fs::write(whole.join("Assets/Props/b.lua"), "return {}\n").unwrap();
        let file = parent.path().join("all.rotpackage");
        assert_eq!(export(&whole, Path::new("Assets"), &file).unwrap().files, 2);
        let target = empty_project();
        let imported = import(target.path(), &file).unwrap();
        assert_eq!(imported.folder, Path::new("Assets/Yard"));
        assert_eq!(
            listing(&target.path().join("Assets")),
            ["Yard/Props/b.lua", "Yard/a.lua"]
        );
        // A project folder whose own name is hidden is packaged as Assets.
        let hidden = parent.path().join(".scratch");
        fs::create_dir_all(hidden.join("Assets")).unwrap();
        fs::write(hidden.join("Assets/c.lua"), "return {}\n").unwrap();
        let file = parent.path().join("hidden.rotpackage");
        export(&hidden, Path::new("Assets"), &file).unwrap();
        let target = empty_project();
        assert_eq!(
            import(target.path(), &file).unwrap().folder,
            Path::new("Assets/Assets")
        );
    }
}
