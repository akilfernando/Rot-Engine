//! Copy external asset sources into the open project on its asset worker.

use super::numbered_import_names;
use super::windows_files::{relative_asset_path, valid_component, AssetDirectory, StagedFile};
use rot_assets::{AssetError, AssetStore};
use rot_support::platform::PublicationDirectory;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const SHARE_READ: u32 = 1;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const REPARSE_POINT_ATTRIBUTE: u32 = 0x400;

const CANCELLED: &str = "The project closed or the import was cancelled.";
const BAD_FILE: &str = "Choose a supported regular asset file.";
const BAD_FOLDER: &str = "Choose an existing regular folder inside Assets.";

struct Published {
    _source: StagedFile,
    _sidecar: StagedFile,
}

pub(super) struct ImportDestination {
    published: Vec<Published>,
    directory: AssetDirectory,
}

impl ImportDestination {
    pub(super) fn open(
        root: &Path,
        folder: &Path,
        active: impl FnOnce(&File) -> bool,
    ) -> Result<Self, String> {
        let root = PublicationDirectory::open(root).map_err(|error| error.to_string())?;
        if !active(root.as_file()) {
            return Err(CANCELLED.into());
        }
        let directory = AssetDirectory::open(root, folder, true).ok_or(BAD_FOLDER)?;
        Ok(Self {
            published: Vec::new(),
            directory,
        })
    }

    pub(super) fn copy(
        &mut self,
        store: &AssetStore,
        file: &Path,
        active: impl Fn() -> bool,
    ) -> Result<PathBuf, String> {
        let leaf = file
            .file_name()
            .and_then(|leaf| leaf.to_str())
            .filter(|leaf| valid_component(leaf))
            .ok_or(BAD_FILE)?;
        let path = format!("{}/{leaf}", self.directory.source);
        let limit = AssetStore::project_source_limit(&path).map_err(|error| error.to_string())?;
        let original = file.canonicalize().map_err(|error| error.to_string())?;
        let input = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(&original)
            .map_err(|error| error.to_string())?;
        let metadata = input.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT_ATTRIBUTE != 0 {
            return Err(BAD_FILE.into());
        }
        if metadata.len() > limit as u64 {
            return Err(format!("File exceeds the {limit}-byte import limit."));
        }
        if let Some(source) = relative_asset_path(store.root(), &original) {
            AssetStore::project_source_limit(&source).map_err(|error| error.to_string())?;
            return Ok(source.into());
        }

        let mut entropy = [0; 16];
        rot_support::platform::ipc::unpredictable_bytes(&mut entropy)
            .map_err(|error| error.to_string())?;
        let nonce = u128::from_le_bytes(entropy);
        let id = format!("asset-{nonce:032x}");
        let stage = |kind| format!(".rot-import-{nonce:032x}-{kind}");
        let mut source_file = StagedFile::create(&self.directory, &stage("source"))
            .map_err(|error| error.to_string())?;
        copy_bounded(input, source_file.as_file(), metadata.len(), limit, &active)?;
        let metadata = format!("{{\n  \"id\": \"{id}\"\n}}\n");
        let (source, published) = store
            .with_current_catalog(|| {
                let error = |error: io::Error| AssetError(error.to_string());
                if store.asset_info(&id).is_some() || store.model(&id).is_some() {
                    return Err(AssetError(
                        "Couldn't allocate a new asset ID. Try again.".into(),
                    ));
                }
                for name in
                    numbered_import_names(leaf).ok_or_else(|| AssetError(BAD_FILE.into()))?
                {
                    if !active() {
                        return Err(AssetError(CANCELLED.into()));
                    }
                    let source = format!("{}/{name}", self.directory.source);
                    AssetStore::project_source_limit(&source)?;
                    let sidecar = format!("{name}.rotmeta");
                    if self.directory.occupied(&name).map_err(error)?
                        || self.directory.occupied(&sidecar).map_err(error)?
                        || store
                            .infos()
                            .any(|info| info.source.eq_ignore_ascii_case(&source))
                        || store
                            .models()
                            .any(|model| model.source.eq_ignore_ascii_case(&source))
                    {
                        continue;
                    }

                    // Reserve the sidecar before publishing the source. If a
                    // file arrives first or the job is cancelled, drop removes
                    // only the sidecar held by this operation.
                    let mut sidecar_file = StagedFile::write_bytes(
                        &self.directory,
                        &stage("sidecar"),
                        metadata.as_bytes(),
                    )
                    .map_err(error)?;
                    if !publish_if_vacant(&self.directory, &sidecar_file, &sidecar)
                        .map_err(error)?
                    {
                        continue;
                    }
                    if !active() {
                        return Err(AssetError(CANCELLED.into()));
                    }
                    if !publish_if_vacant(&self.directory, &source_file, &name).map_err(error)? {
                        continue;
                    }
                    source_file.keep();
                    sidecar_file.keep();
                    return Ok((
                        source,
                        Published {
                            _source: source_file,
                            _sidecar: sidecar_file,
                        },
                    ));
                }
                unreachable!("unbounded import name sequence")
            })
            .map_err(|error| error.to_string())?;
        // Keep both entries and their directory in place through reconciliation.
        self.published.push(published);
        Ok(source.into())
    }
}

fn publish_if_vacant(
    directory: &AssetDirectory,
    file: &StagedFile,
    target: &str,
) -> io::Result<bool> {
    match file.publish(target) {
        Ok(()) => Ok(true),
        Err(error)
            if error.kind() == io::ErrorKind::AlreadyExists
                || directory.occupied(target).is_ok_and(|occupied| occupied) =>
        {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

fn copy_bounded(
    input: File,
    mut output: &File,
    original_len: u64,
    limit: usize,
    active: impl Fn() -> bool,
) -> Result<(), String> {
    let error = |error: io::Error| error.to_string();
    let mut input = input.take(limit as u64 + 1);
    let mut buffer = [0; 64 * 1024];
    let mut copied = 0;
    loop {
        if !active() {
            return Err(CANCELLED.into());
        }
        let read = input.read(&mut buffer).map_err(error)?;
        if read == 0 {
            break;
        }
        output.write_all(&buffer[..read]).map_err(error)?;
        copied += read as u64;
    }
    if copied > limit as u64 {
        return Err(format!("File exceeds the {limit}-byte import limit."));
    }
    if copied != original_len {
        return Err("File changed during import. Try again.".into());
    }
    output.sync_all().map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fs;

    #[test]
    fn a_rejected_project_identity_leaves_a_missing_assets_directory_untouched() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let refused = ImportDestination::open(&root, Path::new("Assets"), |held_root| {
            assert!(held_root.metadata().unwrap().is_dir());
            false
        });
        assert_eq!(refused.err().as_deref(), Some(CANCELLED));
        assert!(!root.join("Assets").exists());
    }

    #[test]
    fn a_late_source_collision_preserves_the_other_file_and_retries_the_name() {
        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let source = outside.path().join("Script.lua");
        let script = b"return {}";
        fs::write(&source, script).unwrap();
        let store = AssetStore::open(project.path()).unwrap();
        let assets = project.path().join("Assets");
        let target = assets.join("Script.lua");
        let sidecar = assets.join("Script.lua.rotmeta");
        let mut destination =
            ImportDestination::open(store.root(), Path::new("Assets"), |_| true).unwrap();
        let collided = Cell::new(false);
        let source = destination
            .copy(&store, &source, || {
                if sidecar.exists() && !collided.get() {
                    assert!(fs::rename(&assets, project.path().join("Other")).is_err());
                    assert!(fs::rename(&sidecar, assets.join("Other.rotmeta")).is_err());
                    fs::write(&target, b"other editor").unwrap();
                    collided.set(true);
                }
                true
            })
            .unwrap();
        assert!(collided.get());
        assert_eq!(source, Path::new("Assets/Script 2.lua"));
        assert!(
            !sidecar.exists(),
            "The failed reservation must be cleaned up"
        );
        assert_eq!(fs::read(&target).unwrap(), b"other editor");
        assert_eq!(fs::read(project.path().join(&source)).unwrap(), script);
        assert!(assets.join("Script 2.lua.rotmeta").is_file());
        assert_eq!(fs::read_dir(&assets).unwrap().count(), 3);
    }

    #[test]
    fn cancelling_after_reservation_removes_the_sidecar_and_staged_source() {
        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let source = outside.path().join("Script.lua");
        fs::write(&source, b"return {}").unwrap();
        let store = AssetStore::open(project.path()).unwrap();
        let assets = project.path().join("Assets");
        let sidecar = assets.join("Script.lua.rotmeta");
        let mut destination =
            ImportDestination::open(store.root(), Path::new("Assets"), |_| true).unwrap();
        let answer = destination.copy(&store, &source, || !sidecar.exists());
        assert!(answer.unwrap_err().contains("cancelled"));
        assert_eq!(fs::read_dir(&assets).unwrap().count(), 0);
    }
}
