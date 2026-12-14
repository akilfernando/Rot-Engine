//! Windows attachment identity and preflight for project sources and sidecars.
use crate::platform::file_identity::{pin_regular, Stamp};
use rot_assets::{
    verify_project_animation_clip_sidecar, verify_project_material_sidecar,
    verify_project_prefab_sidecar, AnimationClipFile, AssetInfo, AssetStore, MaterialFile,
    PrefabFile, MAX_PROJECT_SIDECAR_BYTES,
};
use rot_support::platform::PinnedDirectory;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy)]
pub(super) enum Registration<'a> {
    Imported(&'a AssetInfo),
    Prefab(&'a PrefabFile),
    AnimationClip(&'a AnimationClipFile),
    Material {
        file: &'a MaterialFile,
        resolved_hash: &'a str,
    },
}

#[derive(Clone)]
enum AcceptedRegistration {
    Imported(AssetInfo),
    Prefab {
        id: String,
        source_hash: String,
    },
    AnimationClip {
        id: String,
        source_hash: String,
    },
    Material {
        id: String,
        source_hash: String,
        resolved_hash: String,
    },
}

#[derive(Clone)]
pub(super) struct AcceptedSource {
    registration: AcceptedRegistration,
    source: Stamp,
    sidecar: Stamp,
    sidecar_hash: [u8; 32],
}

impl AcceptedSource {
    pub(super) fn capture(
        store: &AssetStore,
        path: &str,
        registration: Registration<'_>,
    ) -> Option<Self> {
        let (registration, byte_limit) = match registration {
            Registration::Imported(info) => {
                info.hash.as_ref()?;
                (
                    AcceptedRegistration::Imported(info.clone()),
                    info.source_byte_limit(),
                )
            }
            Registration::Prefab(file) => (
                AcceptedRegistration::Prefab {
                    id: file.id.clone(),
                    source_hash: file.hash.clone(),
                },
                file.bytes.len(),
            ),
            Registration::AnimationClip(file) => (
                AcceptedRegistration::AnimationClip {
                    id: file.id.clone(),
                    source_hash: file.hash.clone(),
                },
                file.bytes.len(),
            ),
            Registration::Material {
                file,
                resolved_hash,
            } => (
                AcceptedRegistration::Material {
                    id: file.id.clone(),
                    source_hash: file.hash.clone(),
                    resolved_hash: resolved_hash.into(),
                },
                file.bytes.len(),
            ),
        };
        let files = PinnedFiles::open(store, path)?;
        let source = Stamp::read(&files.source).ok()?;
        if source.size > byte_limit as u64 {
            return None;
        }
        let sidecar_bytes = read_sidecar(&files.sidecar)?;
        registration.verify_sidecar(store, &sidecar_bytes)?;
        Some(Self {
            registration,
            source,
            sidecar: Stamp::read(&files.sidecar).ok()?,
            sidecar_hash: Sha256::digest(&sidecar_bytes).into(),
        })
    }

    pub(super) fn matches(&self, registration: Registration<'_>) -> bool {
        match (&self.registration, registration) {
            (AcceptedRegistration::Imported(accepted), Registration::Imported(info)) => {
                accepted == info
            }
            (AcceptedRegistration::Prefab { id, source_hash }, Registration::Prefab(file)) => {
                id == &file.id && source_hash == &file.hash
            }
            (
                AcceptedRegistration::AnimationClip { id, source_hash },
                Registration::AnimationClip(file),
            ) => id == &file.id && source_hash == &file.hash,
            (
                AcceptedRegistration::Material {
                    id,
                    source_hash,
                    resolved_hash,
                },
                Registration::Material {
                    file,
                    resolved_hash: current_resolved_hash,
                },
            ) => {
                id == &file.id
                    && source_hash == &file.hash
                    && resolved_hash == current_resolved_hash
            }
            _ => false,
        }
    }

    pub(super) fn prepare(&self, store: &AssetStore, path: &str) -> Option<SourceVerification> {
        let files = PinnedFiles::open(store, path)?;
        if Stamp::read(&files.source).ok()? != self.source
            || Stamp::read(&files.sidecar).ok()? != self.sidecar
        {
            return None;
        }
        let sidecar_bytes = read_sidecar(&files.sidecar)?;
        let sidecar_hash: [u8; 32] = Sha256::digest(&sidecar_bytes).into();
        if sidecar_hash != self.sidecar_hash {
            return None;
        }
        self.registration.verify_sidecar(store, &sidecar_bytes)?;
        let expected_hash = match &self.registration {
            AcceptedRegistration::Imported(info) => info.hash.clone()?,
            AcceptedRegistration::Prefab { source_hash, .. }
            | AcceptedRegistration::AnimationClip { source_hash, .. }
            | AcceptedRegistration::Material { source_hash, .. } => source_hash.clone(),
        };
        Some(SourceVerification {
            files,
            size: self.source.size,
            expected_hash,
        })
    }
}

impl AcceptedRegistration {
    fn verify_sidecar(&self, store: &AssetStore, bytes: &[u8]) -> Option<()> {
        match self {
            Self::Imported(info) => store.verify_ready_import_sidecar(&info.id, bytes).ok(),
            Self::Prefab { id, .. } => verify_project_prefab_sidecar(id, bytes).ok(),
            Self::AnimationClip { id, .. } => verify_project_animation_clip_sidecar(id, bytes).ok(),
            Self::Material { id, .. } => verify_project_material_sidecar(id, bytes).ok(),
        }
    }
}

pub(in crate::scene_editor) struct SourceVerification {
    files: PinnedFiles,
    size: u64,
    expected_hash: String,
}

impl SourceVerification {
    /// Hash the pinned source on the turn worker, before it launches Codex.
    pub(super) fn verify(&self, cancel: &AtomicBool) -> bool {
        let mut hash = Sha256::new();
        let mut buffer = [0; 32 * 1024];
        let mut remaining = self.size;
        let mut source = &self.files.source;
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

fn read_sidecar(file: &File) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_PROJECT_SIDECAR_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_PROJECT_SIDECAR_BYTES).then_some(bytes)
}

struct PinnedFiles {
    source: File,
    sidecar: File,
    _parent: PinnedDirectory,
}

impl PinnedFiles {
    fn open(store: &AssetStore, source: &str) -> Option<Self> {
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
        Some(Self {
            source: pin_regular(&path).ok()?,
            sidecar: pin_regular(Path::new(&sidecar)).ok()?,
            _parent: parent,
        })
    }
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
        let capture =
            || AcceptedSource::capture(&store, source, Registration::Imported(info)).unwrap();
        let verify = |attachment: &AcceptedSource| {
            attachment
                .prepare(&store, source)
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

    #[test]
    fn material_attachment_rejects_pre_watcher_source_and_sidecar_changes() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let source = "Assets/Brick.material.json";
        let path = root.join(source);
        let sidecar = root.join("Assets/Brick.material.json.rotmeta");
        fs::create_dir(path.parent().unwrap()).unwrap();
        let original =
            br#"{"format":"rot-material","format_version":1,"material":{"name":"Brick"}}"#;
        let changed =
            br#"{"format":"rot-material","format_version":1,"material":{"name":"Stone"}}"#;
        let id = "material-brick";
        let store = AssetStore::open(root).unwrap();
        rot_assets::publish_project_material(root, source, id, None, Some(original)).unwrap();
        let (files, issues) = store.read_project_materials();
        assert!(issues.is_empty(), "{issues:?}");
        let file = &files[0];
        let capture = || {
            AcceptedSource::capture(
                &store,
                source,
                Registration::Material {
                    file,
                    resolved_hash: &file.hash,
                },
            )
        };
        let verify = |attachment: &AcceptedSource| {
            attachment
                .prepare(&store, source)
                .is_some_and(|check| check.verify(&AtomicBool::new(false)))
        };

        let attachment = capture().unwrap();
        assert!(verify(&attachment));
        fs::write(&path, changed).unwrap();
        // Even a draft first attached after an equal-length edit must reject
        // the changed bytes before the watcher publishes a new catalog.
        let check = capture().unwrap().prepare(&store, source).unwrap();
        assert!(!check.verify(&AtomicBool::new(false)));
        drop(check);
        fs::rename(&path, root.join("old-material")).unwrap();
        assert!(attachment.prepare(&store, source).is_none());
        fs::write(&path, original).unwrap();
        assert!(attachment.prepare(&store, source).is_none());

        let attachment = capture().unwrap();
        let original_sidecar = fs::read(&sidecar).unwrap();
        fs::write(&sidecar, br#"{"id":"replacement"}"#).unwrap();
        assert!(attachment.prepare(&store, source).is_none());
        assert!(capture().is_none());
        fs::rename(&sidecar, root.join("old-sidecar")).unwrap();
        assert!(attachment.prepare(&store, source).is_none());
        assert!(capture().is_none());
        fs::write(&sidecar, original_sidecar).unwrap();
        assert!(attachment.prepare(&store, source).is_none());
        assert!(verify(&capture().unwrap()));
    }

    #[test]
    fn prefab_attachment_rejects_pre_watcher_source_and_sidecar_changes() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let source = "Assets/Door.prefab";
        let path = root.join(source);
        let sidecar = root.join("Assets/Door.prefab.rotmeta");
        let original = b"accepted prefab bytes";
        let replacement = b"replaced prefab bytes";
        let store = AssetStore::open(root).unwrap();
        rot_assets::publish_project_prefab(root, source, "door", None, Some(original)).unwrap();
        let (prefabs, issues) = store.read_project_prefabs();
        assert!(issues.is_empty(), "{issues:?}");
        let capture = || AcceptedSource::capture(&store, source, Registration::Prefab(&prefabs[0]));
        let attachment = capture().unwrap();
        let cancel = AtomicBool::new(false);
        assert!(attachment.prepare(&store, source).unwrap().verify(&cancel));

        fs::write(&path, replacement).unwrap();
        // An attachment made while the accepted catalog is still old must
        // also refuse an equal-length edit on the turn worker.
        assert!(!capture()
            .unwrap()
            .prepare(&store, source)
            .unwrap()
            .verify(&cancel));
        fs::rename(&path, root.join("old-prefab")).unwrap();
        assert!(attachment.prepare(&store, source).is_none());
        fs::write(&path, original).unwrap();
        assert!(attachment.prepare(&store, source).is_none());

        let attachment = capture().unwrap();
        let expected_sidecar = fs::read(&sidecar).unwrap();
        fs::write(&sidecar, br#"{"id":"gate"}"#).unwrap();
        assert!(attachment.prepare(&store, source).is_none());
        assert!(capture().is_none());
        fs::rename(&sidecar, root.join("old-sidecar")).unwrap();
        assert!(attachment.prepare(&store, source).is_none());
        assert!(capture().is_none());
        fs::write(&sidecar, expected_sidecar).unwrap();
        assert!(attachment.prepare(&store, source).is_none());
        assert!(capture()
            .unwrap()
            .prepare(&store, source)
            .unwrap()
            .verify(&cancel));
    }

    #[test]
    fn animation_clip_attachment_rejects_pre_watcher_source_and_sidecar_changes() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let store = AssetStore::open(root).unwrap();
        let source = "Assets/Open.anim.json";
        let path = root.join(source);
        let sidecar = root.join("Assets/Open.anim.json.rotmeta");
        let original = br#"{"duration":1}"#;
        rot_assets::publish_project_animation_clip(root, source, "open", None, Some(original))
            .unwrap();
        let (clips, issues) = store.read_project_animation_clips();
        assert!(issues.is_empty(), "{issues:?}");
        let capture =
            || AcceptedSource::capture(&store, source, Registration::AnimationClip(&clips[0]));
        let verify = |attachment: &AcceptedSource| {
            attachment
                .prepare(&store, source)
                .is_some_and(|source| source.verify(&AtomicBool::new(false)))
        };
        let attachment = capture().unwrap();
        assert!(verify(&attachment));

        fs::write(&path, br#"{"duration":2}"#).unwrap();
        assert!(!verify(&attachment));
        // The worker also compares the hash if a draft is attached after the
        // edit but before the watcher adopts the replacement.
        let check = capture().unwrap().prepare(&store, source).unwrap();
        assert!(!check.verify(&AtomicBool::new(false)));
        drop(check);
        fs::rename(&path, root.join("old-clip")).unwrap();
        assert!(capture().is_none());
        fs::write(&path, original).unwrap();
        assert!(attachment.prepare(&store, source).is_none());

        let attachment = capture().unwrap();
        fs::rename(&sidecar, root.join("old-sidecar")).unwrap();
        assert!(attachment.prepare(&store, source).is_none());
        assert!(capture().is_none());
        fs::write(&sidecar, br#"{"id":"spin"}"#).unwrap();
        assert!(attachment.prepare(&store, source).is_none());
        assert!(capture().is_none());
    }
}
