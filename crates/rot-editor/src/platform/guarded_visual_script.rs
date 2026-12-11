//! Read and publish checked Visual Script source on Windows.

use super::file_identity::{open_regular, Identity};
use rot_assets::visual_script::{compile, is_visual_script, source_digest, SOURCE_CHANGED};
use rot_assets::{AssetError, AssetStore, MAX_LUA_SOURCE_BYTES, MAX_PROJECT_SIDECAR_BYTES};
use rot_support::platform::PinnedDirectory;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const CATALOG_CHANGED: &str = "asset catalog changed on disk; reopen before retrying";
const SIDECAR_CHANGED: &str = "The Visual Script import metadata is missing or changed. Refresh the asset and inspect the source again.";
const PROJECT_CHANGED: &str =
    "The project closed or moved before the Visual Script could be saved.";
const STAGE_CHANGED: &str = "The staged Visual Script changed before it could be saved.";
const STAGE_PREFIX: &str = ".rot-visual-script-";

#[derive(PartialEq, Eq)]
struct Stamp {
    identity: Identity,
    size: u64,
    last_write: u64,
}

impl Stamp {
    fn read(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            identity: Identity::from_file(file)?,
            size: metadata.len(),
            last_write: metadata.last_write_time(),
        })
    }

    fn matches(&self, path: &Path) -> bool {
        open_regular(path)
            .and_then(|file| Self::read(&file))
            .is_ok_and(|current| current == *self)
    }
}

fn read_checked(file: &File, limit: usize) -> io::Result<(Stamp, Vec<u8>)> {
    let stamp = Stamp::read(file)?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit || bytes.len() as u64 != stamp.size || Stamp::read(file)? != stamp {
        return Err(io::Error::other("File changed or exceeded its size limit."));
    }
    Ok((stamp, bytes))
}

fn matches_digest(bytes: &[u8], expected: &str) -> bool {
    std::str::from_utf8(bytes).is_ok_and(|text| source_digest(text) == expected)
}

fn failure(code: &str, message: impl ToString) -> (String, String) {
    (
        code.into(),
        message.to_string().chars().take(1024).collect(),
    )
}

fn source_path(store: &AssetStore, source: &str) -> Result<PathBuf, &'static str> {
    if !source.starts_with("Assets/")
        || !is_visual_script(source)
        || source.contains(['\\', ':', '\0'])
        || source
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(['.', ' ']))
    {
        return Err("Choose a regular Visual Script in Assets.");
    }
    Ok(store.root().join(source))
}

/// Read the graph resolved from the accepted asset ID without waiting for the catalog lock.
pub(crate) fn read(store: &AssetStore, source: &str) -> Result<String, String> {
    let path = source_path(store, source)?;
    let parent = path.parent().expect("Visual Script is inside Assets");
    let _pin = PinnedDirectory::open(parent).map_err(|_| SOURCE_CHANGED)?;
    let file = open_regular(&path).map_err(|_| SOURCE_CHANGED)?;
    let (stamp, bytes) = read_checked(&file, MAX_LUA_SOURCE_BYTES).map_err(|_| SOURCE_CHANGED)?;
    if !stamp.matches(&path) {
        return Err(SOURCE_CHANGED.into());
    }
    String::from_utf8(bytes).map_err(|_| "The Visual Script source must be UTF-8 text.".into())
}

/// The worker resolves `source` from the accepted Visual Script asset ID.
pub(crate) fn publish(
    store: &AssetStore,
    source: &str,
    expected_digest: &str,
    text: &str,
    active: impl Fn() -> bool,
) -> Result<(), (String, String)> {
    let failed = |message: &str| failure("source_write_failed", message);
    let changed = || failure("source_changed", SOURCE_CHANGED);
    let path = source_path(store, source).map_err(failed)?;
    if text.len() > MAX_LUA_SOURCE_BYTES {
        return Err(failure(
            "source_write_failed",
            format!("the file is over {MAX_LUA_SOURCE_BYTES} bytes"),
        ));
    }
    compile(text).map_err(|error| failure("source_write_failed", error))?;
    if !active() {
        return Err(failed(PROJECT_CHANGED));
    }

    let parent = path.parent().expect("Visual Script is inside Assets");
    let _pin = PinnedDirectory::open(parent).map_err(|_| changed())?;
    let original = open_regular(&path).map_err(|_| changed())?;
    let (before, bytes) = read_checked(&original, MAX_LUA_SOURCE_BYTES).map_err(|_| changed())?;
    if !matches_digest(&bytes, expected_digest) {
        return Err(changed());
    }

    let mut staged = tempfile::Builder::new()
        .prefix(STAGE_PREFIX)
        .tempfile_in(parent)
        .map_err(|error| failure("source_write_failed", error))?;
    staged
        .write_all(text.as_bytes())
        .and_then(|()| staged.as_file().sync_all())
        .map_err(|error| failure("source_write_failed", error))?;
    let staged_stamp =
        Stamp::read(staged.as_file()).map_err(|error| failure("source_write_failed", error))?;
    let metadata_path = store.root().join(format!("{source}.rotmeta"));

    store
        .with_current_catalog(|| {
            if !active() {
                return Err(AssetError(PROJECT_CHANGED.into()));
            }
            // Registration can change on disk before the watcher updates the catalog.
            let metadata_file =
                open_regular(&metadata_path).map_err(|_| AssetError(SIDECAR_CHANGED.into()))?;
            let (metadata_stamp, metadata) =
                read_checked(&metadata_file, MAX_PROJECT_SIDECAR_BYTES)
                    .map_err(|_| AssetError(SIDECAR_CHANGED.into()))?;
            store
                .verify_registered_source_sidecar(source, &metadata)
                .map_err(|_| AssetError(SIDECAR_CHANGED.into()))?;

            let staged_file =
                open_regular(staged.path()).map_err(|_| AssetError(STAGE_CHANGED.into()))?;
            let (staged_now, staged_bytes) = read_checked(&staged_file, MAX_LUA_SOURCE_BYTES)
                .map_err(|_| AssetError(STAGE_CHANGED.into()))?;
            if staged_stamp.identity != staged_now.identity || staged_bytes != text.as_bytes() {
                return Err(AssetError(STAGE_CHANGED.into()));
            }

            let verified = open_regular(&path).map_err(|_| AssetError(SOURCE_CHANGED.into()))?;
            let (current, bytes) = read_checked(&verified, MAX_LUA_SOURCE_BYTES)
                .map_err(|_| AssetError(SOURCE_CHANGED.into()))?;
            if current != before || !matches_digest(&bytes, expected_digest) {
                return Err(AssetError(SOURCE_CHANGED.into()));
            }
            if !metadata_stamp.matches(&metadata_path) {
                return Err(AssetError(SIDECAR_CHANGED.into()));
            }
            if !staged_now.matches(staged.path()) {
                return Err(AssetError(STAGE_CHANGED.into()));
            }
            if !active() {
                return Err(AssetError(PROJECT_CHANGED.into()));
            }
            if !current.matches(&path) {
                return Err(AssetError(SOURCE_CHANGED.into()));
            }

            // The directory stays pinned through replacement. The catalog lock
            // coordinates Rot writers. Outside editors can still change an
            // entry between its last check and the Windows rename.
            drop(original);
            drop(verified);
            drop(staged_file);
            staged
                .persist(&path)
                .map_err(|error| AssetError(error.to_string()))?;
            Ok(())
        })
        .map_err(|error| {
            let code = match error.0.as_str() {
                SOURCE_CHANGED => "source_changed",
                CATALOG_CHANGED | SIDECAR_CHANGED => "stale_asset_revision",
                _ => "source_write_failed",
            };
            failure(code, error)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::fs;

    const SOURCE: &str = "Assets/Logic/Counter.vscript";
    const SIDECAR: &str = "Assets/Logic/Counter.vscript.rotmeta";
    const ID: &str = "asset-b7c3e1a95d2f4a6c8e0b1d3f";
    const ORIGINAL: &str =
        include_str!("../../../../examples/content/button-counter/Assets/Counter.vscript");
    const METADATA: &[u8] = include_bytes!(
        "../../../../examples/content/button-counter/Assets/Counter.vscript.rotmeta"
    );

    fn project() -> (tempfile::TempDir, AssetStore) {
        let project = tempfile::tempdir().unwrap();
        fs::create_dir_all(project.path().join("Assets/Logic")).unwrap();
        fs::write(project.path().join(SOURCE), ORIGINAL).unwrap();
        fs::write(project.path().join(SIDECAR), METADATA).unwrap();
        let mut store = AssetStore::open(project.path()).unwrap();
        assert!(store
            .reconcile_project_files(&BTreeSet::new(), || true)
            .is_empty());
        assert_eq!(store.asset_info(ID).unwrap().source, SOURCE);
        (project, store)
    }

    fn stage_exists(parent: &Path) -> bool {
        fs::read_dir(parent).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(STAGE_PREFIX)
        })
    }

    fn assert_files(root: &Path, source: &str, metadata: &[u8]) {
        assert_eq!(fs::read(root.join(SOURCE)).unwrap(), source.as_bytes());
        assert_eq!(fs::read(root.join(SIDECAR)).unwrap(), metadata);
        assert!(!stage_exists(&root.join("Assets/Logic")));
    }

    fn replacement() -> String {
        assert_eq!(ORIGINAL.matches(r#""right": 3"#).count(), 1);
        ORIGINAL.replace(r#""right": 3"#, r#""right": 4"#)
    }

    #[test]
    fn replacement_reimports_the_original_id() {
        let (project, mut store) = project();
        assert_eq!(read(&store, SOURCE).unwrap(), ORIGINAL);
        let replacement = replacement();
        publish(
            &store,
            SOURCE,
            &source_digest(ORIGINAL),
            &replacement,
            || true,
        )
        .unwrap();
        assert_files(project.path(), &replacement, METADATA);
        let changed = BTreeSet::from([SOURCE.into()]);
        assert!(store.reconcile_project_files(&changed, || true).is_empty());
        let asset = store.asset_info(ID).unwrap();
        assert_eq!(asset.source, SOURCE);
        assert_eq!(
            asset.hash.as_deref(),
            Some(source_digest(&replacement).as_str())
        );
    }

    #[test]
    fn detects_an_edit_arriving_after_staging() {
        let (project, store) = project();
        let newer = format!("{ORIGINAL}\n");
        let edited = Cell::new(false);
        let result = publish(
            &store,
            SOURCE,
            &source_digest(ORIGINAL),
            &replacement(),
            || {
                if !edited.get() && stage_exists(&project.path().join("Assets/Logic")) {
                    fs::write(project.path().join(SOURCE), &newer).unwrap();
                    edited.set(true);
                }
                true
            },
        );
        assert!(edited.get());
        assert_eq!(result.unwrap_err().0, "source_changed");
        assert_files(project.path(), &newer, METADATA);
    }

    #[test]
    fn refuses_an_unreconciled_sidecar_change() {
        let (project, store) = project();
        let changed = br#"{"id":"changed-counter-id"}"#;
        fs::write(project.path().join(SIDECAR), changed).unwrap();
        assert_eq!(
            publish(
                &store,
                SOURCE,
                &source_digest(ORIGINAL),
                &replacement(),
                || true
            )
            .unwrap_err(),
            ("stale_asset_revision".into(), SIDECAR_CHANGED.into())
        );
        assert_files(project.path(), ORIGINAL, changed);
    }

    #[test]
    fn refuses_a_reparse_source_parent() {
        let (project, store) = project();
        let outside = tempfile::tempdir().unwrap();
        let assets = project.path().join("Assets");
        let parent = assets.join("Logic");
        let original_parent = project.path().join("Original Logic");
        fs::rename(&parent, &original_parent).unwrap();
        fs::write(outside.path().join("Counter.vscript"), ORIGINAL).unwrap();
        fs::write(outside.path().join("Counter.vscript.rotmeta"), METADATA).unwrap();
        let output = std::process::Command::new("cmd")
            .current_dir(&assets)
            .args(["/D", "/C", "mklink", "/J", "Logic"])
            .arg(outside.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let unavailable = read(&store, SOURCE);
        let result = publish(
            &store,
            SOURCE,
            &source_digest(ORIGINAL),
            &replacement(),
            || true,
        );
        fs::remove_dir(&parent).unwrap();
        assert_eq!(unavailable.unwrap_err(), SOURCE_CHANGED);
        assert_eq!(result.unwrap_err().0, "source_changed");
        for location in [outside.path(), &original_parent] {
            assert_eq!(
                fs::read(location.join("Counter.vscript")).unwrap(),
                ORIGINAL.as_bytes()
            );
            assert_eq!(
                fs::read(location.join("Counter.vscript.rotmeta")).unwrap(),
                METADATA
            );
            assert!(!stage_exists(location));
        }
    }

    #[test]
    fn cleans_the_stage_if_the_worker_is_no_longer_active() {
        let (project, store) = project();
        assert_eq!(
            publish(
                &store,
                SOURCE,
                &source_digest(ORIGINAL),
                &replacement(),
                || { !stage_exists(&project.path().join("Assets/Logic")) }
            )
            .unwrap_err(),
            ("source_write_failed".into(), PROJECT_CHANGED.into())
        );
        assert_files(project.path(), ORIGINAL, METADATA);
    }
}
