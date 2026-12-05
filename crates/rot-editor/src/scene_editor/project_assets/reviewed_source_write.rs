//! Publish an explicitly approved script replacement through the project asset worker.

use super::{open_source_folder, read_source_input, same_source_input};
use rot_assets::visual_script::{source_digest, EXTENSION as VISUAL_SCRIPT_EXTENSION};
use rot_assets::{
    AssetError, AssetStateIdentity, AssetStore, MAX_LUA_SOURCE_BYTES, MAX_PROJECT_SIDECAR_BYTES,
};
use rustix::fs as at;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::Path;

const CATALOG_CHANGED: &str = "asset catalog changed on disk; reopen before retrying";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::scene_editor) enum ReviewedScriptKind {
    Lua,
    VisualScript,
}

impl ReviewedScriptKind {
    pub(in crate::scene_editor) fn kind_name(self) -> &'static str {
        match self {
            Self::Lua => "Lua",
            Self::VisualScript => "Visual Script",
        }
    }
}

pub(in crate::scene_editor) struct ReviewedScriptWrite {
    pub(in crate::scene_editor) kind: ReviewedScriptKind,
    pub(in crate::scene_editor) id: String,
    pub(in crate::scene_editor) source: String,
    pub(in crate::scene_editor) expected_digest: String,
    pub(in crate::scene_editor) text: String,
    pub(in crate::scene_editor) catalog: AssetStateIdentity,
}

type SourceError = (String, String);
pub(in crate::scene_editor) type ReviewedScriptWriteResult = Result<(u64, String), SourceError>;

fn failure(code: &str, message: impl ToString) -> SourceError {
    (code.to_owned(), message.to_string())
}

pub(super) fn publish(
    store: &AssetStore,
    root: &File,
    job: &ReviewedScriptWrite,
    active: impl Fn() -> bool,
) -> Result<String, SourceError> {
    let source = Path::new(&job.source);
    let language = job.kind.kind_name();
    let (extension, stage_prefix) = match job.kind {
        ReviewedScriptKind::Lua => (".lua", ".rot-lua-"),
        ReviewedScriptKind::VisualScript => (VISUAL_SCRIPT_EXTENSION, ".rot-visual-script-"),
    };
    if !job.source.starts_with("Assets/")
        || !job.source.ends_with(extension)
        || job.source.contains('\\')
        || job
            .source
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.'))
        || job.text.len() > MAX_LUA_SOURCE_BYTES
    {
        return Err(failure(
            "source_write_failed",
            format!(
                "Choose a supported {language} source in Assets and keep it within the {language} source limit."
            ),
        ));
    }
    let source_changed =
        || format!("The {language} source or its folder changed. Review the latest source.");
    let project_changed =
        || format!("The project closed or moved before the {language} source was replaced.");
    let sidecar_changed = || {
        format!(
            "The {language} import metadata is missing or changed. Refresh the asset, then review the latest source."
        )
    };
    let (info, _) = store
        .ready_script(&job.id)
        .filter(|(info, _)| store.matches_identity(&job.catalog) && info.source == job.source)
        .ok_or_else(|| {
            failure(
                "stale_asset_revision",
                format!("The accepted {language} asset changed. Review the latest source."),
            )
        })?;
    // The catalog hashes file bytes even when a Visual Script runs compiled Lua.
    if info.hash.as_deref() != Some(job.expected_digest.as_str()) {
        return Err(failure("source_changed", source_changed()));
    }
    if !active() {
        return Err(failure("source_write_failed", project_changed()));
    }

    let (directory, leaf) = open_source_folder(root, source)
        .map_err(|_| failure("source_changed", source_changed()))?;
    let identity = at::fstat(&directory).map_err(|error| failure("source_write_failed", error))?;
    let (bytes, before) = read_source_input(&directory, leaf, MAX_LUA_SOURCE_BYTES)
        .map_err(|_| failure("source_changed", source_changed()))?;
    if format!("{:x}", Sha256::digest(bytes)) != job.expected_digest {
        return Err(failure("source_changed", source_changed()));
    }

    // The temporary file and cleanup stay inside the held directory, even
    // when the directory is moved. Respect the original file's permissions.
    let stage_directory = format!("/proc/self/fd/{}", directory.as_raw_fd());
    let mut staged = tempfile::Builder::new()
        .prefix(stage_prefix)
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
    let stage_leaf = staged.path().file_name().expect("staged script file name");
    let digest = source_digest(&job.text);
    let sidecar = format!("{leaf}.rotmeta");

    store
        .with_current_catalog(|| {
            if !active() {
                return Err(AssetError(project_changed()));
            }
            let (bytes, verified) = read_source_input(&directory, leaf, MAX_LUA_SOURCE_BYTES)
                .map_err(|_| AssetError(source_changed()))?;
            if !same_source_input(&before, &verified)
                || format!("{:x}", Sha256::digest(bytes)) != job.expected_digest
            {
                return Err(AssetError(source_changed()));
            }
            // The admitted write keeps its editor document attached. The
            // catalog lock serializes other Rot writers. An outside editor's
            // write in the final stat/rename interval is outside that lock.
            if !active() {
                return Err(AssetError(project_changed()));
            }
            // Reconciliation creates metadata for managed Assets. A prior
            // Ready catalog entry can outlive a change the watcher has not
            // imported, so verify the adjacent sidecar at publication.
            let (metadata, metadata_identity) =
                read_source_input(&directory, &sidecar, MAX_PROJECT_SIDECAR_BYTES)
                    .map_err(|_| AssetError(sidecar_changed()))?;
            store
                .verify_registered_source_sidecar(&job.source, &metadata)
                .map_err(|_| AssetError(sidecar_changed()))?;
            let (now, _) =
                open_source_folder(root, source).map_err(|_| AssetError(source_changed()))?;
            let now = at::fstat(&now).map_err(|_| AssetError(source_changed()))?;
            if now.st_dev != identity.st_dev
                || now.st_ino != identity.st_ino
                || !at::statat(&directory, leaf, at::AtFlags::SYMLINK_NOFOLLOW)
                    .is_ok_and(|current| same_source_input(&verified, &current))
            {
                return Err(AssetError(source_changed()));
            }
            if !at::statat(&directory, stage_leaf, at::AtFlags::SYMLINK_NOFOLLOW)
                .is_ok_and(|current| same_source_input(&staged_identity, &current))
            {
                return Err(AssetError(format!(
                    "The staged {language} source changed. Review again."
                )));
            }
            if !at::statat(&directory, sidecar.as_str(), at::AtFlags::SYMLINK_NOFOLLOW)
                .is_ok_and(|current| same_source_input(&metadata_identity, &current))
            {
                return Err(AssetError(sidecar_changed()));
            }
            at::renameat(&directory, stage_leaf, &directory, leaf)
                .map_err(|error| AssetError(error.to_string()))?;
            Ok(digest)
        })
        .map_err(|error| {
            let code = if error.0 == source_changed() {
                "source_changed"
            } else if error.0 == CATALOG_CHANGED || error.0 == sidecar_changed() {
                "stale_asset_revision"
            } else {
                "source_write_failed"
            };
            failure(code, error)
        })
}

pub(super) fn confirm(
    store: &AssetStore,
    job: &ReviewedScriptWrite,
    digest: String,
) -> ReviewedScriptWriteResult {
    if store.ready_script(&job.id).is_some_and(|(info, _)| {
        info.source == job.source && info.hash.as_deref() == Some(digest.as_str())
    }) {
        Ok((store.revision(), digest))
    } else {
        Err(failure(
            "source_import_failed",
            format!(
                "The {} file was replaced. Assets could not confirm the import. Check the file and its import status.",
                job.kind.kind_name()
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::project_assets::{ProjectAssets, VISUAL_SCRIPT_TEMPLATE};
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    const SOURCE: &str = "Assets/Logic/Walk.lua";
    const ORIGINAL: &str = "return { speed = 3 }\n";
    const REVIEWED: &str = "return { speed = 6 }\n";

    const GRAPH: &str = "Assets/Logic/Spin.vscript";

    fn project_with(source: &str, content: &str) -> tempfile::TempDir {
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&scratch).unwrap();
        let project = tempfile::tempdir_in(scratch).unwrap();
        fs::create_dir_all(project.path().join("Assets/Logic")).unwrap();
        fs::write(project.path().join(source), content).unwrap();
        project
    }

    fn project() -> tempfile::TempDir {
        project_with(SOURCE, ORIGINAL)
    }

    fn next_store(worker: &ProjectAssets) -> AssetStore {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(update) = worker.take_update() {
                return update.unwrap().store;
            }
            assert!(Instant::now() < deadline, "asset worker update timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn graph_proposal(store: &AssetStore) -> ReviewedScriptWrite {
        let info = store.infos().find(|info| info.source == GRAPH).unwrap();
        ReviewedScriptWrite {
            kind: ReviewedScriptKind::VisualScript,
            id: info.id.clone(),
            source: GRAPH.into(),
            expected_digest: source_digest(VISUAL_SCRIPT_TEMPLATE),
            text: VISUAL_SCRIPT_TEMPLATE.replace("45", "90"),
            catalog: store.state_identity(),
        }
    }

    fn proposal(store: &AssetStore) -> ReviewedScriptWrite {
        let info = store.infos().find(|info| info.source == SOURCE).unwrap();
        ReviewedScriptWrite {
            kind: ReviewedScriptKind::Lua,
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
        let original = next_store(&worker);
        let job = proposal(&original);
        let id = job.id.clone();
        let reopened = AssetStore::open(project.path()).unwrap();
        assert_eq!(original.revision(), reopened.revision());
        let stale = proposal(&reopened);
        assert_eq!(
            worker
                .write_reviewed_script(stale)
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
            .write_reviewed_script(job)
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        let accepted = next_store(&worker);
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
    fn reviewed_visual_script_write_confirms_raw_source_and_same_id() {
        let project = project_with(GRAPH, VISUAL_SCRIPT_TEMPLATE);
        let path = project.path().join(GRAPH);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let worker =
            ProjectAssets::start(project.path().to_owned(), &eframe::egui::Context::default())
                .expect("asset worker");
        let original = next_store(&worker);
        let job = graph_proposal(&original);
        let id = job.id.clone();
        let expected = job.text.clone();
        let sidecar = project.path().join(format!("{GRAPH}.rotmeta"));
        let metadata = fs::read(&sidecar).unwrap();
        let (info, runtime) = original.ready_script(&id).unwrap();
        assert_eq!(info.hash.as_deref(), Some(job.expected_digest.as_str()));
        assert_ne!(source_digest(runtime), job.expected_digest);

        let (revision, digest) = worker
            .write_reviewed_script(job)
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        let accepted = next_store(&worker);
        assert!(revision > original.revision());
        assert_eq!(revision, accepted.revision());
        assert_eq!(digest, source_digest(&expected));
        let (info, runtime) = accepted.ready_script(&id).unwrap();
        assert_eq!(info.source, GRAPH);
        assert_eq!(info.hash.as_deref(), Some(digest.as_str()));
        assert_eq!(
            runtime.as_ref(),
            rot_assets::visual_script::compile(&expected).unwrap()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        assert_eq!(fs::read(sidecar).unwrap(), metadata);
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[test]
    fn reviewed_visual_script_write_preserves_source_after_sidecar_change() {
        let project = project_with(GRAPH, VISUAL_SCRIPT_TEMPLATE);
        let path = project.path();
        let root = File::open(path).unwrap();
        let mut store = AssetStore::open(path).unwrap();
        assert!(store
            .reconcile_project_files(&BTreeSet::new(), || true)
            .is_empty());
        let job = graph_proposal(&store);
        let sidecar = path.join(format!("{GRAPH}.rotmeta"));
        let original = fs::read(&sidecar).unwrap();
        let replacement = br#"{"id":"different-graph-asset"}"#;
        fs::write(&sidecar, replacement).unwrap();

        let refusal = publish(&store, &root, &job, || true).unwrap_err();
        assert_eq!(refusal.0, "stale_asset_revision");
        assert!(refusal.1.contains("Visual Script import metadata"));
        assert_eq!(
            fs::read_to_string(path.join(GRAPH)).unwrap(),
            VISUAL_SCRIPT_TEMPLATE
        );
        assert_eq!(fs::read(&sidecar).unwrap(), replacement);

        let misplaced = path.join("misplaced.rotmeta");
        fs::write(&misplaced, original).unwrap();
        fs::remove_file(&sidecar).unwrap();
        std::os::unix::fs::symlink(&misplaced, &sidecar).unwrap();
        let refusal = publish(&store, &root, &job, || true).unwrap_err();
        assert_eq!(refusal.0, "stale_asset_revision");
        assert_eq!(
            fs::read_to_string(path.join(GRAPH)).unwrap(),
            VISUAL_SCRIPT_TEMPLATE
        );
        assert!(fs::symlink_metadata(sidecar)
            .unwrap()
            .file_type()
            .is_symlink());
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
