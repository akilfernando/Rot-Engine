//! Windows draft identity for a ready imported asset and its registration.
use crate::platform::file_identity::{pin_regular, Stamp};
use rot_assets::{AssetInfo, AssetStore, MAX_PROJECT_SIDECAR_BYTES};
use rot_support::platform::PinnedDirectory;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone)]
pub(super) struct AcceptedImport {
    pub(super) info: AssetInfo,
    source: Stamp,
    sidecar: Stamp,
}

impl AcceptedImport {
    pub(super) fn capture(store: &AssetStore, info: &AssetInfo) -> Option<Self> {
        info.hash.as_ref()?;
        let (path, sidecar_path, _parent) = paths(store, &info.source)?;
        let source_file = pin_regular(&path).ok()?;
        let sidecar_file = pin_regular(&sidecar_path).ok()?;
        let source = Stamp::read(&source_file).ok()?;
        if source.size > info.source_byte_limit() as u64 {
            return None;
        }
        verify_sidecar(store, info, &sidecar_file)?;
        Some(Self {
            info: info.clone(),
            source,
            sidecar: Stamp::read(&sidecar_file).ok()?,
        })
    }

    pub(super) fn prepare(&self, store: &AssetStore) -> Option<SourceVerification> {
        let (path, sidecar_path, parent) = paths(store, &self.info.source)?;
        let source = pin_regular(&path).ok()?;
        let sidecar = pin_regular(&sidecar_path).ok()?;
        if Stamp::read(&source).ok()? != self.source || Stamp::read(&sidecar).ok()? != self.sidecar
        {
            return None;
        }
        verify_sidecar(store, &self.info, &sidecar)?;
        Some(SourceVerification {
            source,
            size: self.source.size,
            expected_hash: self.info.hash.clone()?,
            _sidecar: sidecar,
            _parent: parent,
        })
    }
}

pub(in crate::scene_editor) struct SourceVerification {
    source: File,
    size: u64,
    expected_hash: String,
    _sidecar: File,
    _parent: PinnedDirectory,
}

impl SourceVerification {
    /// Hash the pinned source on the turn worker, before it launches Codex.
    pub(super) fn verify(&self, cancel: &AtomicBool) -> bool {
        let mut hash = Sha256::new();
        let mut buffer = [0; 32 * 1024];
        let mut remaining = self.size;
        let mut source = &self.source;
        while !cancel.load(Ordering::Acquire) {
            let Ok(count) = source.read(&mut buffer) else {
                return false;
            };
            if count == 0 {
                return remaining == 0 && format!("{:x}", hash.finalize()) == self.expected_hash;
            }
            let Some(unread) = remaining.checked_sub(count as u64) else {
                return false;
            };
            remaining = unread;
            hash.update(&buffer[..count]);
        }
        false
    }
}

fn verify_sidecar(store: &AssetStore, info: &AssetInfo, file: &File) -> Option<()> {
    let mut bytes = Vec::new();
    file.take(MAX_PROJECT_SIDECAR_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    store.verify_ready_import_sidecar(&info.id, &bytes).ok()
}

fn paths(store: &AssetStore, source: &str) -> Option<(PathBuf, PathBuf, PinnedDirectory)> {
    let path = Path::new(source);
    if source.contains([':', '\\', '\0'])
        || !path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
        || source
            .split('/')
            .any(|part| part.is_empty() || part.ends_with(['.', ' ']))
    {
        return None;
    }
    let path = store.root().join(path);
    let parent = PinnedDirectory::open(path.parent()?).ok()?;
    let mut sidecar = path.as_os_str().to_os_string();
    sidecar.push(".rotmeta");
    Some((path, sidecar.into(), parent))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn imported_attachment_rejects_pre_watcher_source_and_sidecar_changes() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let source = "Assets/Marker.lua";
        let path = root.join(source);
        fs::create_dir(path.parent().unwrap()).unwrap();
        let original = b"return {}";
        fs::write(&path, original).unwrap();
        let (store, issues) = AssetStore::open_project(root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let info = store.infos().next().unwrap();
        let hash = info.hash.as_deref().unwrap();
        let capture = || AcceptedImport::capture(&store, info).unwrap();
        let verify = |attachment: &AcceptedImport| {
            attachment
                .prepare(&store)
                .is_some_and(|check| check.verify(&AtomicBool::new(false)))
        };

        let attachment = capture();
        assert!(verify(&attachment));
        fs::write(&path, b"return {changed = true}").unwrap();
        assert!(!verify(&attachment));
        // A draft first attached after this edit still points to the accepted
        // registration. The turn worker must refuse its unaccepted bytes.
        assert!(!verify(&capture()));
        fs::write(&path, original).unwrap();

        let attachment = capture();
        fs::rename(&path, root.join("OldMarker.lua")).unwrap();
        assert!(!verify(&attachment));
        fs::write(&path, original).unwrap();
        assert!(!verify(&attachment));

        let attachment = capture();
        let sidecar = root.join("Assets/Marker.lua.rotmeta");
        let original_sidecar = fs::read(&sidecar).unwrap();
        fs::rename(&sidecar, root.join("old.rotmeta")).unwrap();
        assert!(!verify(&attachment));
        fs::write(&sidecar, original_sidecar).unwrap();
        assert!(!verify(&attachment));
        // No watcher or catalog refresh was involved in these checks.
        assert_eq!(
            store.asset_info(&info.id).unwrap().hash.as_deref(),
            Some(hash)
        );
    }
}
