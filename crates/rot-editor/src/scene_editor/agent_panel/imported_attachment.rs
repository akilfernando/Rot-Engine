//! Windows draft identity for a ready imported asset and its registration.
use crate::platform::file_identity::{pin_regular, Stamp};
use rot_assets::{AssetStore, MAX_PROJECT_SIDECAR_BYTES};
use rot_support::platform::PinnedDirectory;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) struct AcceptedImport {
    pub(super) hash: String,
    source: Stamp,
    sidecar: Stamp,
}

impl AcceptedImport {
    pub(super) fn capture(store: &AssetStore, source: &str, hash: &str) -> Option<Self> {
        let (path, sidecar_path, _parent) = paths(store, source)?;
        let source_file = pin_regular(&path).ok()?;
        let sidecar_file = pin_regular(&sidecar_path).ok()?;
        let mut bytes = Vec::new();
        (&sidecar_file)
            .take(MAX_PROJECT_SIDECAR_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > MAX_PROJECT_SIDECAR_BYTES {
            return None;
        }
        store
            .verify_registered_source_sidecar(source, &bytes)
            .ok()?;
        Some(Self {
            hash: hash.to_owned(),
            source: Stamp::read(&source_file).ok()?,
            sidecar: Stamp::read(&sidecar_file).ok()?,
        })
    }

    pub(super) fn is_current(&self, store: &AssetStore, source: &str) -> bool {
        let Some((path, sidecar_path, _parent)) = paths(store, source) else {
            return false;
        };
        // The caller also compares the accepted catalog hash. Checking the two
        // file stamps catches removal, replacement and ordinary in-place edits
        // before Assets refreshes, without rereading a large mesh or sound.
        self.source.matches(&path) && self.sidecar.matches(&sidecar_path)
    }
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
        let capture = || AcceptedImport::capture(&store, source, hash).unwrap();

        let attachment = capture();
        assert!(attachment.is_current(&store, source));
        fs::write(&path, b"return {changed = true}").unwrap();
        assert!(!attachment.is_current(&store, source));
        fs::write(&path, original).unwrap();

        let attachment = capture();
        fs::rename(&path, root.join("OldMarker.lua")).unwrap();
        assert!(!attachment.is_current(&store, source));
        fs::write(&path, original).unwrap();
        assert!(!attachment.is_current(&store, source));

        let attachment = capture();
        let sidecar = root.join("Assets/Marker.lua.rotmeta");
        let original_sidecar = fs::read(&sidecar).unwrap();
        fs::rename(&sidecar, root.join("old.rotmeta")).unwrap();
        assert!(!attachment.is_current(&store, source));
        fs::write(&sidecar, original_sidecar).unwrap();
        assert!(!attachment.is_current(&store, source));
        // No watcher or catalog refresh was involved in these checks.
        assert_eq!(
            store.asset_info(&info.id).unwrap().hash.as_deref(),
            Some(hash)
        );
    }
}
