//! Project-local Animation Clip files (`.anim.json`) and their stable
//! sidecar IDs. `rot-scene` reads the clip itself.
use super::*;
use std::sync::Arc;

pub const MAX_ANIMATION_CLIP_BYTES: usize = 4 * 1024 * 1024;
pub const ANIMATION_CLIP_EXTENSION: &str = ".anim.json";

/// A clip file's ID, path and bytes as read from `Assets/`.
#[derive(Clone, Debug)]
pub struct AnimationClipFile {
    pub id: String,
    pub source: String,
    pub hash: String,
    pub bytes: Arc<[u8]>,
}

impl PartialEq for AnimationClipFile {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.source == other.source && self.hash == other.hash
    }
}
impl Eq for AnimationClipFile {}

impl AssetStore {
    /// Every clip file in `Assets/`, giving a file without a sidecar a new
    /// ID. A file that cannot be read, or whose ID another asset holds, is
    /// an issue instead.
    pub fn read_project_animation_clips(&self) -> (Vec<AnimationClipFile>, Vec<ProjectFileIssue>) {
        let paths = match project_paths(&self.root, ANIMATION_CLIP_EXTENSION) {
            Ok(paths) => paths,
            Err(failure) => {
                return (
                    Vec::new(),
                    vec![ProjectFileIssue::invalid("Assets", failure)],
                )
            }
        };
        let mut issues = Vec::new();
        let mut files = Vec::new();
        let mut counts = BTreeMap::new();
        for source in paths {
            let result = (|| -> Result<AnimationClipFile, AssetError> {
                let path = confined_path(&self.root, &source, false)?;
                let sidecar = sidecar_path(&path);
                let id = match existing_metadata(&sidecar)? {
                    Some(entries) => clip_metadata(&entries)?.id.clone(),
                    None => {
                        let _lock = super::super::lock(&self.root)?;
                        if let Some(entries) = existing_metadata(&sidecar)? {
                            clip_metadata(&entries)?.id.clone()
                        } else {
                            let stamp = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_nanos();
                            let id =
                                format!("clip-{}", digest(format!("{stamp}/{source}").as_bytes()));
                            write_metadata(&sidecar, None, &[metadata(id.clone())])?;
                            id
                        }
                    }
                };
                *counts.entry(id.clone()).or_insert(0) += 1;
                let bytes: Arc<[u8]> = read_bounded(&path, MAX_ANIMATION_CLIP_BYTES)?.into();
                Ok(AnimationClipFile {
                    id,
                    source: source.clone(),
                    hash: digest(&bytes),
                    bytes,
                })
            })();
            match result {
                Ok(file) => files.push(file),
                Err(failure) => issues.push(ProjectFileIssue::invalid(source, failure)),
            }
        }
        files.retain(|file| {
            if counts[&file.id] != 1 || self.registry.has_asset_id(&file.id) {
                issues.push(ProjectFileIssue::invalid(
                    &file.source,
                    "Animation Clip asset ID is already in use.",
                ));
                false
            } else {
                true
            }
        });
        (files, issues)
    }
}

fn metadata(id: String) -> Metadata {
    Metadata {
        id,
        mesh_normal_policy: None,
        texture_role: None,
        sound_load_type: None,
        sound_encoding: Default::default(),
        texture_max_size: None,
        texture_filter: Default::default(),
        texture_edges: Default::default(),
        texture_compression: Default::default(),
        import_scale: None,
        lods: Vec::new(),
    }
}

fn clip_metadata(entries: &[Metadata]) -> Result<&Metadata, AssetError> {
    match entries {
        [entry]
            if entry.mesh_normal_policy.is_none()
                && entry.texture_role.is_none()
                && entry.sound_load_type.is_none()
                && entry.sound_encoding.is_preserve()
                && entry.texture_settings().is_default()
                && entry.import_scale.is_none()
                && entry.lods.is_empty() =>
        {
            Ok(entry)
        }
        _ => Err(error(
            "An Animation Clip requires one sidecar ID without mesh or texture settings.",
        )),
    }
}

fn validate_clip_source_path(source: &str) -> Result<(), AssetError> {
    if !source.starts_with("Assets/")
        || !source.ends_with(ANIMATION_CLIP_EXTENSION)
        || source.split('/').any(|part| part.starts_with('.'))
    {
        return Err(error("Choose a .anim.json file in Assets."));
    }
    Ok(())
}

/// Write, replace or remove a clip file and its sidecar. `before` must
/// match the file on disk; `None` creates a new file and sidecar and
/// refuses to replace one. The caller has already checked the clip.
pub fn publish_project_animation_clip(
    project_root: &Path,
    source: &str,
    id: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(), AssetError> {
    validate_clip_source_path(source)?;
    validate_id(id)?;
    if after.is_some_and(|bytes| bytes.len() > MAX_ANIMATION_CLIP_BYTES) {
        return Err(error("Animation Clip is too large."));
    }
    let root = fs::canonicalize(project_root)?;
    let _lock = super::super::lock(&root)?;
    let path = confined_path(&root, source, before.is_none())?;
    let sidecar = sidecar_path(&path);
    let parent = path.parent().expect("validated project directory");
    let entry = metadata(id.into());
    if let Some(expected) = before {
        if existing_metadata(&sidecar)?.as_deref() != Some(std::slice::from_ref(&entry))
            || read_bounded(&path, MAX_ANIMATION_CLIP_BYTES)? != expected
        {
            return Err(error(
                "The clip file or its sidecar changed. Reload it first.",
            ));
        }
    } else if !is_missing(&path)? || !is_missing(&sidecar)? {
        return Err(error(
            "A clip file or sidecar with this name already exists.",
        ));
    }
    match (before, after) {
        (None, Some(bytes)) => {
            let mut staged = tempfile::NamedTempFile::new_in(parent)?;
            staged.write_all(bytes)?;
            staged.as_file().sync_all()?;
            write_metadata(&sidecar, None, std::slice::from_ref(&entry))?;
            if let Err(failure) = staged.persist_noclobber(&path) {
                let _ = fs::remove_file(&sidecar);
                return Err(failure.error.into());
            }
        }
        (Some(_), Some(bytes)) => super::super::atomic_write(parent, &path, bytes)?,
        (Some(_), None) => {
            let staged = tempfile::NamedTempFile::new_in(parent)?.into_temp_path();
            fs::rename(&sidecar, &staged)?;
            if let Err(failure) = fs::remove_file(&path) {
                fs::rename(&staged, &sidecar)?;
                return Err(failure.into());
            }
        }
        (None, None) => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_files_get_a_stable_sidecar_id_and_publish_with_a_guard() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("Assets/Motion")).unwrap();
        fs::write(root.join("Assets/notes.json"), b"{}").unwrap();
        fs::write(
            root.join("Assets/Motion/Spin.anim.json"),
            b"{\"duration\":1}",
        )
        .unwrap();
        let store = AssetStore::open(root).unwrap();
        let (first, issues) = store.read_project_animation_clips();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(first.len(), 1);
        assert!(first[0].id.starts_with("clip-"));
        assert!(root.join("Assets/Motion/Spin.anim.json.rotmeta").is_file());
        let (again, _) = store.read_project_animation_clips();
        assert_eq!(again[0].id, first[0].id);

        let source = "Assets/Bob.anim.json";
        publish_project_animation_clip(root, source, "clip-bob", None, Some(b"{}")).unwrap();
        assert!(
            publish_project_animation_clip(root, source, "clip-bob", None, Some(b"{}")).is_err()
        );
        assert!(publish_project_animation_clip(
            root,
            source,
            "clip-bob",
            Some(b"stale"),
            Some(b"{\"duration\":2}")
        )
        .is_err());
        publish_project_animation_clip(
            root,
            source,
            "clip-bob",
            Some(b"{}"),
            Some(b"{\"duration\":2}"),
        )
        .unwrap();
        assert_eq!(fs::read(root.join(source)).unwrap(), b"{\"duration\":2}");
        let (files, _) = store.read_project_animation_clips();
        assert!(files.iter().any(|file| file.id == "clip-bob"));
        publish_project_animation_clip(root, source, "clip-bob", Some(b"{\"duration\":2}"), None)
            .unwrap();
        assert!(!root.join(source).exists());
        assert!(!root.join("Assets/Bob.anim.json.rotmeta").exists());
    }
}
