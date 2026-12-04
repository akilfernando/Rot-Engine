//! Publish an explicitly approved Lua replacement through the project asset worker.

use super::{open_source_folder, read_source_input, same_source_input};
use rot_assets::visual_script::source_digest;
use rot_assets::{
    AssetError, AssetStateIdentity, AssetStore, MAX_LUA_SOURCE_BYTES, MAX_PROJECT_SIDECAR_BYTES,
};
use rustix::fs as at;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::Path;

const SOURCE_CHANGED: &str = "The Lua source or its folder changed. Review the latest source.";
const PROJECT_CHANGED: &str = "The project closed or moved before the Lua source was replaced.";
const CATALOG_CHANGED: &str = "asset catalog changed on disk; reopen before retrying";
const SIDECAR_CHANGED: &str =
    "The Lua import metadata is missing or changed. Refresh the asset, then review the latest source.";

pub(in crate::scene_editor) struct LuaSourceWrite {
    pub(in crate::scene_editor) id: String,
    pub(in crate::scene_editor) source: String,
    pub(in crate::scene_editor) expected_digest: String,
    pub(in crate::scene_editor) text: String,
    pub(in crate::scene_editor) catalog: AssetStateIdentity,
}

type SourceError = (String, String);
pub(in crate::scene_editor) type LuaSourceWriteResult = Result<(u64, String), SourceError>;

fn failure(code: &str, message: impl ToString) -> SourceError {
    (code.to_owned(), message.to_string())
}

pub(super) fn publish(
    store: &AssetStore,
    root: &File,
    job: &LuaSourceWrite,
    active: impl Fn() -> bool,
) -> Result<String, SourceError> {
    let source = Path::new(&job.source);
    if !job.source.starts_with("Assets/")
        || !job.source.ends_with(".lua")
        || job.source.contains('\\')
        || job
            .source
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.'))
        || job.text.len() > MAX_LUA_SOURCE_BYTES
    {
        return Err(failure(
            "source_write_failed",
            "Choose a supported Lua source in Assets and keep it within the Lua source limit.",
        ));
    }
    let (info, _) = store
        .ready_script(&job.id)
        .filter(|(info, _)| store.matches_identity(&job.catalog) && info.source == job.source)
        .ok_or_else(|| {
            failure(
                "stale_asset_revision",
                "The accepted Lua asset changed. Review the latest source.",
            )
        })?;
    if info.hash.as_deref() != Some(job.expected_digest.as_str()) {
        return Err(failure("source_changed", SOURCE_CHANGED));
    }
    if !active() {
        return Err(failure("source_write_failed", PROJECT_CHANGED));
    }

    let (directory, leaf) =
        open_source_folder(root, source).map_err(|_| failure("source_changed", SOURCE_CHANGED))?;
    let identity = at::fstat(&directory).map_err(|error| failure("source_write_failed", error))?;
    let (bytes, before) = read_source_input(&directory, leaf, MAX_LUA_SOURCE_BYTES)
        .map_err(|_| failure("source_changed", SOURCE_CHANGED))?;
    if format!("{:x}", Sha256::digest(bytes)) != job.expected_digest {
        return Err(failure("source_changed", SOURCE_CHANGED));
    }

    // The temporary file and cleanup stay inside the held directory, even
    // when the directory is moved. Respect the original file's permissions.
    let stage_directory = format!("/proc/self/fd/{}", directory.as_raw_fd());
    let mut staged = tempfile::Builder::new()
        .prefix(".rot-lua-")
        .tempfile_in(stage_directory)
        .map_err(|error| failure("source_write_failed", error))?;
    staged
        .write_all(job.text.as_bytes())
        .map_err(|error| failure("source_write_failed", error))?;
    at::fchmod(
        staged.as_file(),
        at::Mode::from_raw_mode(before.st_mode & 0o777),
    )
    .map_err(|error| failure("source_write_failed", error))?;
    staged
        .as_file()
        .sync_all()
        .map_err(|error| failure("source_write_failed", error))?;
    let staged_identity =
        at::fstat(staged.as_file()).map_err(|error| failure("source_write_failed", error))?;
    let stage_leaf = staged.path().file_name().expect("staged Lua file name");
    let digest = source_digest(&job.text);
    let sidecar = format!("{leaf}.rotmeta");

    store
        .with_current_catalog(|| {
            if !active() {
                return Err(AssetError(PROJECT_CHANGED.into()));
            }
            let (bytes, verified) = read_source_input(&directory, leaf, MAX_LUA_SOURCE_BYTES)
                .map_err(|_| AssetError(SOURCE_CHANGED.into()))?;
            if !same_source_input(&before, &verified)
                || format!("{:x}", Sha256::digest(bytes)) != job.expected_digest
            {
                return Err(AssetError(SOURCE_CHANGED.into()));
            }
            // The admitted write keeps its editor document attached. The
            // catalog lock serializes other Rot writers. An outside editor's
            // write in the final stat/rename interval is outside that lock.
            if !active() {
                return Err(AssetError(PROJECT_CHANGED.into()));
            }
            // Reconciliation creates metadata for managed Assets. A prior
            // Ready catalog entry can outlive a change the watcher has not
            // imported, so verify the adjacent sidecar at publication.
            let (metadata, metadata_identity) =
                read_source_input(&directory, &sidecar, MAX_PROJECT_SIDECAR_BYTES)
                    .map_err(|_| AssetError(SIDECAR_CHANGED.into()))?;
            store
                .verify_registered_source_sidecar(&job.source, &metadata)
                .map_err(|_| AssetError(SIDECAR_CHANGED.into()))?;
            let (now, _) =
                open_source_folder(root, source).map_err(|_| AssetError(SOURCE_CHANGED.into()))?;
            let now = at::fstat(&now).map_err(|_| AssetError(SOURCE_CHANGED.into()))?;
            if now.st_dev != identity.st_dev
                || now.st_ino != identity.st_ino
                || !at::statat(&directory, leaf, at::AtFlags::SYMLINK_NOFOLLOW)
                    .is_ok_and(|current| same_source_input(&verified, &current))
            {
                return Err(AssetError(SOURCE_CHANGED.into()));
            }
            if !at::statat(&directory, stage_leaf, at::AtFlags::SYMLINK_NOFOLLOW)
                .is_ok_and(|current| same_source_input(&staged_identity, &current))
            {
                return Err(AssetError(
                    "The staged Lua source changed. Review again.".into(),
                ));
            }
            if !at::statat(&directory, sidecar.as_str(), at::AtFlags::SYMLINK_NOFOLLOW)
                .is_ok_and(|current| same_source_input(&metadata_identity, &current))
            {
                return Err(AssetError(SIDECAR_CHANGED.into()));
            }
            at::renameat(&directory, stage_leaf, &directory, leaf)
                .map_err(|error| AssetError(error.to_string()))?;
            Ok(digest)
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

pub(super) fn confirm(
    store: &AssetStore,
    job: &LuaSourceWrite,
    digest: String,
) -> LuaSourceWriteResult {
    if store.ready_script(&job.id).is_some_and(|(info, _)| {
        info.source == job.source && info.hash.as_deref() == Some(digest.as_str())
    }) {
        Ok((store.revision(), digest))
    } else {
        Err(failure(
            "source_import_failed",
            "The Lua file was replaced. Assets could not confirm the import. Check the file and its import status.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::project_assets::ProjectAssets;
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    const SOURCE: &str = "Assets/Logic/Walk.lua";
    const ORIGINAL: &str = "return { speed = 3 }\n";
    const REVIEWED: &str = "return { speed = 6 }\n";

    fn project() -> tempfile::TempDir {
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&scratch).unwrap();
        let project = tempfile::tempdir_in(scratch).unwrap();
        fs::create_dir_all(project.path().join("Assets/Logic")).unwrap();
        fs::write(project.path().join(SOURCE), ORIGINAL).unwrap();
        project
    }

    fn proposal(store: &AssetStore) -> LuaSourceWrite {
        let info = store.infos().find(|info| info.source == SOURCE).unwrap();
        LuaSourceWrite {
            id: info.id.clone(),
            source: SOURCE.into(),
            expected_digest: source_digest(ORIGINAL),
            text: REVIEWED.into(),
            catalog: store.state_identity(),
        }
    }

    #[test]
    fn lua_source_write_confirms_reimport_of_the_same_asset() {
        let project = project();
        let source = project.path().join(SOURCE);
        fs::set_permissions(&source, fs::Permissions::from_mode(0o640)).unwrap();
        let worker =
            ProjectAssets::start(project.path().to_owned(), &eframe::egui::Context::default())
                .expect("asset worker");
        let next_store = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(update) = worker.take_update() {
                    return update.unwrap().store;
                }
                assert!(Instant::now() < deadline, "asset worker update timed out");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let original = next_store();
        let job = proposal(&original);
        let id = job.id.clone();
        let reopened = AssetStore::open(project.path()).unwrap();
        assert_eq!(original.revision(), reopened.revision());
        let stale = proposal(&reopened);
        assert_eq!(
            worker
                .write_lua_source(stale)
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap_err()
                .0,
            "stale_asset_revision"
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), ORIGINAL);
        assert_eq!(
            confirm(&original, &job, source_digest(REVIEWED))
                .unwrap_err()
                .0,
            "source_import_failed"
        );
        let (revision, digest) = worker
            .write_lua_source(job)
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        let accepted = next_store();
        assert!(revision > original.revision());
        assert_eq!(revision, accepted.revision());
        assert_eq!(digest, source_digest(REVIEWED));
        let (info, text) = accepted.ready_script(&id).unwrap();
        assert_eq!(info.source, SOURCE);
        assert_eq!(info.hash.as_deref(), Some(digest.as_str()));
        assert_eq!(text.as_ref(), REVIEWED);
        assert_eq!(fs::read_to_string(&source).unwrap(), REVIEWED);
        assert_eq!(
            fs::metadata(source).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[test]
    fn lua_source_write_preserves_external_edits_and_displaced_sources() {
        for displacement in ["edit", "file", "folder", "symlink", "closed"] {
            let project = project();
            let path = project.path();
            let root = File::open(path).unwrap();
            let mut store = AssetStore::open(path).unwrap();
            assert!(store
                .reconcile_project_files(&BTreeSet::new(), || true)
                .is_empty());
            let job = proposal(&store);
            let source = path.join(SOURCE);
            let old_source = path.join("previous.lua");
            let old_folder = path.join("Assets/previous");
            let calls = Cell::new(0);
            const EXTERNAL_EDIT: &str = "return { speed = 4 }\n";
            let active = || {
                let call = calls.get() + 1;
                calls.set(call);
                if call == 2 {
                    match displacement {
                        "edit" => fs::write(&source, EXTERNAL_EDIT).unwrap(),
                        "file" | "symlink" => {
                            fs::rename(&source, &old_source).unwrap();
                            if displacement == "file" {
                                fs::write(&source, ORIGINAL).unwrap();
                            } else {
                                std::os::unix::fs::symlink(&old_source, &source).unwrap();
                            }
                        }
                        "folder" => {
                            fs::rename(source.parent().unwrap(), &old_folder).unwrap();
                            fs::create_dir(source.parent().unwrap()).unwrap();
                            fs::write(&source, ORIGINAL).unwrap();
                        }
                        "closed" => return false,
                        _ => unreachable!(),
                    }
                }
                true
            };
            let failure = publish(&store, &root, &job, active).unwrap_err();
            let expected = match displacement {
                "edit" => EXTERNAL_EDIT,
                "closed" => {
                    assert_eq!(failure.0, "source_write_failed");
                    ORIGINAL
                }
                _ => ORIGINAL,
            };
            if displacement != "closed" {
                assert_eq!(failure.0, "source_changed", "{displacement}");
            }
            assert_eq!(
                fs::read_to_string(&source).unwrap(),
                expected,
                "{displacement}"
            );
            assert_eq!(
                fs::symlink_metadata(&source)
                    .unwrap()
                    .file_type()
                    .is_symlink(),
                displacement == "symlink"
            );
            let moved = match displacement {
                "file" | "symlink" => Some(old_source),
                "folder" => Some(old_folder.join("Walk.lua")),
                _ => None,
            };
            if let Some(file) = moved {
                assert_eq!(fs::read_to_string(file).unwrap(), ORIGINAL);
            }
            for folder in [PathBuf::from(source.parent().unwrap()), old_folder] {
                if let Ok(entries) = fs::read_dir(folder) {
                    assert!(!entries
                        .flatten()
                        .any(|entry| entry.file_name().to_string_lossy().starts_with(".rot-lua-")));
                }
            }
        }
    }

    #[test]
    fn lua_source_write_refuses_stale_or_missing_import_metadata() {
        let project = project();
        let path = project.path();
        let root = File::open(path).unwrap();
        let mut store = AssetStore::open(path).unwrap();
        assert!(store
            .reconcile_project_files(&BTreeSet::new(), || true)
            .is_empty());
        let job = proposal(&store);
        let sidecar = path.join(format!("{SOURCE}.rotmeta"));
        let accepted = fs::read(&sidecar).unwrap();
        let replacement = serde_json::json!({"id": "different-lua-asset"}).to_string();
        fs::write(&sidecar, &replacement).unwrap();
        assert_eq!(
            publish(&store, &root, &job, || true).unwrap_err().0,
            "stale_asset_revision"
        );
        assert_eq!(fs::read_to_string(path.join(SOURCE)).unwrap(), ORIGINAL);
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), replacement);

        fs::remove_file(&sidecar).unwrap();
        assert_eq!(
            publish(&store, &root, &job, || true).unwrap_err().0,
            "stale_asset_revision"
        );
        assert_eq!(fs::read_to_string(path.join(SOURCE)).unwrap(), ORIGINAL);
        assert!(!sidecar.exists());

        let other_file = path.join("metadata-copy");
        fs::write(&other_file, &accepted).unwrap();
        std::os::unix::fs::symlink(&other_file, &sidecar).unwrap();
        assert_eq!(
            publish(&store, &root, &job, || true).unwrap_err().0,
            "stale_asset_revision"
        );
        assert_eq!(fs::read_to_string(path.join(SOURCE)).unwrap(), ORIGINAL);
        assert!(fs::symlink_metadata(sidecar)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read(other_file).unwrap(), accepted);
    }
}
