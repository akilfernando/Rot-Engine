//! Project-local Animation Clip files (`.anim.json`), Timeline files
//! (`.timeline.json`), Material Function files (`.matfn.json`), Physics
//! Material files (`.physmat.json`) and Sprite Atlas files (`.atlas`) with
//! their stable sidecar IDs, and the writing of 2D rig files (`.rig2d`). `rot-scene` reads the content itself.
use super::*;
use crate::atlas::{MAX_SPRITE_ATLAS_BYTES, SPRITE_ATLAS_EXTENSION};
use crate::rig2d::{MAX_RIG2D_BYTES, RIG2D_EXTENSION};
use std::sync::Arc;

pub const MAX_ANIMATION_CLIP_BYTES: usize = 4 * 1024 * 1024;
pub const ANIMATION_CLIP_EXTENSION: &str = ".anim.json";
pub const MAX_TIMELINE_FILE_BYTES: usize = 4 * 1024 * 1024;
pub const TIMELINE_FILE_EXTENSION: &str = ".timeline.json";
pub const MAX_MATERIAL_FUNCTION_BYTES: usize = 1024 * 1024;
pub const MATERIAL_FUNCTION_EXTENSION: &str = ".matfn.json";
pub const MAX_PHYSICS_MATERIAL_BYTES: usize = 64 * 1024;
pub const PHYSICS_MATERIAL_EXTENSION: &str = ".physmat.json";

/// A kind of keyed-motion JSON file in `Assets/`.
struct Kind {
    extension: &'static str,
    prefix: &'static str,
    label: &'static str,
    max_bytes: usize,
}

const CLIP: Kind = Kind {
    extension: ANIMATION_CLIP_EXTENSION,
    prefix: "clip",
    label: "Animation Clip",
    max_bytes: MAX_ANIMATION_CLIP_BYTES,
};

const TIMELINE: Kind = Kind {
    extension: TIMELINE_FILE_EXTENSION,
    prefix: "timeline",
    label: "Timeline file",
    max_bytes: MAX_TIMELINE_FILE_BYTES,
};

const MATERIAL_FUNCTION: Kind = Kind {
    extension: MATERIAL_FUNCTION_EXTENSION,
    prefix: "matfn",
    label: "Material Function file",
    max_bytes: MAX_MATERIAL_FUNCTION_BYTES,
};

const PHYSICS_MATERIAL: Kind = Kind {
    extension: PHYSICS_MATERIAL_EXTENSION,
    prefix: "physmat",
    label: "Physics Material file",
    max_bytes: MAX_PHYSICS_MATERIAL_BYTES,
};

const SPRITE_ATLAS: Kind = Kind {
    extension: SPRITE_ATLAS_EXTENSION,
    prefix: "atlas",
    label: "Sprite Atlas file",
    max_bytes: MAX_SPRITE_ATLAS_BYTES,
};

/// A 2D rig, unlike the others, imports as a mesh.
const RIG2D: Kind = Kind {
    extension: RIG2D_EXTENSION,
    prefix: "rig2d",
    label: "2D rig file",
    max_bytes: MAX_RIG2D_BYTES,
};

/// A clip or Timeline file's ID, path and bytes as read from `Assets/`.
#[derive(Clone, Debug)]
pub struct AnimationClipFile {
    pub id: String,
    pub source: String,
    pub hash: String,
    pub bytes: Arc<[u8]>,
}

/// A Timeline file's ID, path and bytes, held as a clip file's are.
pub type TimelineFile = AnimationClipFile;

/// A Material Function file's ID, path and bytes, held as a clip file's are.
pub type MaterialFunctionFile = AnimationClipFile;

/// A Physics Material file's ID, path and bytes, held as a clip file's are.
pub type PhysicsMaterialFile = AnimationClipFile;

/// A Sprite Atlas file's ID, path and bytes, held as a clip file's are.
pub type SpriteAtlasFile = AnimationClipFile;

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
        self.read_motion_files(&CLIP)
    }

    /// Every Timeline file in `Assets/`, read as clip files are.
    pub fn read_project_timeline_files(&self) -> (Vec<TimelineFile>, Vec<ProjectFileIssue>) {
        self.read_motion_files(&TIMELINE)
    }

    /// Every Material Function file in `Assets/`, read as clip files are.
    pub fn read_project_material_functions(
        &self,
    ) -> (Vec<MaterialFunctionFile>, Vec<ProjectFileIssue>) {
        self.read_motion_files(&MATERIAL_FUNCTION)
    }

    /// Every Physics Material file in `Assets/`, read as clip files are.
    pub fn read_project_physics_materials(
        &self,
    ) -> (Vec<PhysicsMaterialFile>, Vec<ProjectFileIssue>) {
        self.read_motion_files(&PHYSICS_MATERIAL)
    }

    /// Every Sprite Atlas file in `Assets/`, read as clip files are.
    pub fn read_project_sprite_atlases(&self) -> (Vec<SpriteAtlasFile>, Vec<ProjectFileIssue>) {
        self.read_motion_files(&SPRITE_ATLAS)
    }

    fn read_motion_files(&self, kind: &Kind) -> (Vec<AnimationClipFile>, Vec<ProjectFileIssue>) {
        let paths = match project_paths(&self.root, kind.extension) {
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
                    Some(entries) => clip_metadata(&entries, kind)?.id.clone(),
                    None => {
                        let _lock = super::super::lock(&self.root)?;
                        if let Some(entries) = existing_metadata(&sidecar)? {
                            clip_metadata(&entries, kind)?.id.clone()
                        } else {
                            let stamp = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_nanos();
                            let id = format!(
                                "{}-{}",
                                kind.prefix,
                                digest(format!("{stamp}/{source}").as_bytes())
                            );
                            write_metadata(&sidecar, None, &[metadata(id.clone())])?;
                            id
                        }
                    }
                };
                *counts.entry(id.clone()).or_insert(0) += 1;
                let bytes: Arc<[u8]> = read_bounded(&path, kind.max_bytes)?.into();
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
                    format!("{} asset ID is already in use.", kind.label),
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
        sound_beat: None,
        texture_max_size: None,
        texture_filter: Default::default(),
        texture_edges: Default::default(),
        texture_compression: Default::default(),
        import_scale: None,
        lods: Vec::new(),
        retarget_from: Vec::new(),
        humanoid: BTreeMap::new(),
        labels: Vec::new(),
        address: String::new(),
    }
}

fn clip_metadata<'a>(entries: &'a [Metadata], kind: &Kind) -> Result<&'a Metadata, AssetError> {
    match entries {
        [entry]
            if entry.mesh_normal_policy.is_none()
                && entry.texture_role.is_none()
                && entry.sound_load_type.is_none()
                && entry.sound_encoding.is_preserve()
                && entry.sound_beat.is_none()
                && entry.texture_settings().is_default()
                && entry.import_scale.is_none()
                && entry.lods.is_empty() =>
        {
            Ok(entry)
        }
        _ => Err(error(format!(
            "A {} requires one sidecar ID without mesh or texture settings.",
            kind.label
        ))),
    }
}

/// Validate an Animation Clip sidecar read from an already opened file.
pub fn verify_project_animation_clip_sidecar(id: &str, bytes: &[u8]) -> Result<(), AssetError> {
    if clip_metadata(&parse_metadata(bytes)?, &CLIP)?.id != id {
        return Err(error("The Animation Clip sidecar ID has changed."));
    }
    Ok(())
}

pub(super) fn verify_timeline_sidecar(id: &str, bytes: &[u8]) -> Result<(), AssetError> {
    if clip_metadata(&parse_metadata(bytes)?, &TIMELINE)?.id != id {
        return Err(error("The Timeline sidecar ID has changed."));
    }
    Ok(())
}

/// Check a Material Function, Physics Material or Sprite Atlas file's
/// sidecar before the file moves; `None` for any other source.
pub(super) fn verify_json_file_sidecar(
    source: &str,
    id: &str,
    bytes: &[u8],
) -> Option<Result<(), AssetError>> {
    let kind = [&MATERIAL_FUNCTION, &PHYSICS_MATERIAL, &SPRITE_ATLAS]
        .into_iter()
        .find(|kind| source.ends_with(kind.extension))?;
    Some((|| {
        if clip_metadata(&parse_metadata(bytes)?, kind)?.id != id {
            return Err(error(format!("The {} sidecar ID has changed.", kind.label)));
        }
        Ok(())
    })())
}

fn validate_source_path(source: &str, kind: &Kind) -> Result<(), AssetError> {
    if !source.starts_with("Assets/")
        || !source.ends_with(kind.extension)
        || source.split('/').any(|part| part.starts_with('.'))
    {
        return Err(error(format!(
            "Choose a {} file in Assets.",
            kind.extension
        )));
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
    publish_motion_file(&CLIP, project_root, source, id, before, after)
}

/// Write, replace or remove a Timeline file and its sidecar, guarded as
/// [`publish_project_animation_clip`] is.
pub fn publish_project_timeline_file(
    project_root: &Path,
    source: &str,
    id: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(), AssetError> {
    publish_motion_file(&TIMELINE, project_root, source, id, before, after)
}

/// Write, replace or remove a Material Function file and its sidecar,
/// guarded as [`publish_project_animation_clip`] is.
pub fn publish_project_material_function(
    project_root: &Path,
    source: &str,
    id: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(), AssetError> {
    publish_motion_file(&MATERIAL_FUNCTION, project_root, source, id, before, after)
}

/// Write, replace or remove a Physics Material file and its sidecar,
/// guarded as [`publish_project_animation_clip`] is.
pub fn publish_project_physics_material(
    project_root: &Path,
    source: &str,
    id: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(), AssetError> {
    publish_motion_file(&PHYSICS_MATERIAL, project_root, source, id, before, after)
}

/// Write, replace or remove a Sprite Atlas file and its sidecar, guarded
/// as [`publish_project_animation_clip`] is.
pub fn publish_project_sprite_atlas(
    project_root: &Path,
    source: &str,
    id: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(), AssetError> {
    publish_motion_file(&SPRITE_ATLAS, project_root, source, id, before, after)
}

/// Write, replace or remove a 2D rig file and its sidecar, guarded as
/// [`publish_project_animation_clip`] is. It imports as a mesh with this ID.
pub fn publish_project_rig2d(
    project_root: &Path,
    source: &str,
    id: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(), AssetError> {
    publish_motion_file(&RIG2D, project_root, source, id, before, after)
}

/// Read a project's 2D rig file: the rig and the bytes it came from.
pub fn read_project_rig2d(
    project_root: &Path,
    source: &str,
) -> Result<(crate::rig2d::Rig2d, Vec<u8>), AssetError> {
    validate_source_path(source, &RIG2D)?;
    let root = fs::canonicalize(project_root)?;
    let bytes = read_bounded(&confined_path(&root, source, false)?, MAX_RIG2D_BYTES)?;
    Ok((crate::rig2d::Rig2d::read_json(&bytes)?, bytes))
}

fn publish_motion_file(
    kind: &Kind,
    project_root: &Path,
    source: &str,
    id: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(), AssetError> {
    validate_source_path(source, kind)?;
    validate_id(id)?;
    if after.is_some_and(|bytes| bytes.len() > kind.max_bytes) {
        return Err(error(format!("{} is too large.", kind.label)));
    }
    let root = fs::canonicalize(project_root)?;
    let _lock = super::super::lock_soon(&root)?;
    let path = confined_path(&root, source, before.is_none())?;
    let sidecar = sidecar_path(&path);
    let parent = path.parent().expect("validated project directory");
    let mesh = kind.extension == RIG2D_EXTENSION;
    let entry = if mesh {
        Importer::Asset(AssetKind::Mesh).metadata(id.into())
    } else {
        metadata(id.into())
    };
    if let Some(expected) = before {
        let held = existing_metadata(&sidecar)?;
        // A mesh's import settings are the creator's to change.
        let own = is_only_import(held.as_deref(), &entry)
            || (mesh && matches!(held.as_deref(), Some([only]) if only.id == id));
        if !own || read_bounded(&path, kind.max_bytes)? != expected {
            return Err(error(format!(
                "The {} or its sidecar changed. Reload it first.",
                kind.label
            )));
        }
    } else if !is_missing(&path)? || !is_missing(&sidecar)? {
        return Err(error(format!(
            "A {} or sidecar with this name already exists.",
            kind.label
        )));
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
    fn animation_clip_attachment_sidecar_requires_one_matching_clip_id() {
        verify_project_animation_clip_sidecar("open", br#"{"id":"open"}"#).unwrap();
        for bytes in [
            br#"{"id":"spin"}"#.as_slice(),
            br#"{"id":"open","texture_max_size":512}"#,
            br#"{"imports":[{"id":"open"},{"id":"spin"}]}"#,
        ] {
            assert!(verify_project_animation_clip_sidecar("open", bytes).is_err());
        }
    }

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

    #[test]
    fn timeline_files_are_read_and_published_apart_from_clips() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("Assets")).unwrap();
        fs::write(root.join("Assets/Spin.anim.json"), b"{}").unwrap();
        fs::write(root.join("Assets/Lift.timeline.json"), b"{}").unwrap();
        let store = AssetStore::open(root).unwrap();
        let (timelines, issues) = store.read_project_timeline_files();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(timelines.len(), 1);
        assert_eq!(timelines[0].source, "Assets/Lift.timeline.json");
        assert!(timelines[0].id.starts_with("timeline-"));
        let (clips, _) = store.read_project_animation_clips();
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].source, "Assets/Spin.anim.json");

        let source = "Assets/Gate.timeline.json";
        assert!(publish_project_timeline_file(
            root,
            "Assets/Gate.anim.json",
            "t",
            None,
            Some(b"{}")
        )
        .is_err());
        publish_project_timeline_file(root, source, "timeline-gate", None, Some(b"{}")).unwrap();
        assert!(publish_project_timeline_file(
            root,
            source,
            "timeline-gate",
            Some(b"stale"),
            Some(b"{\"duration\":2}")
        )
        .is_err());
        let (files, _) = store.read_project_timeline_files();
        assert!(files.iter().any(|file| file.id == "timeline-gate"));
    }

    #[test]
    fn material_function_files_are_read_and_written_only_over_their_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("Assets")).unwrap();
        fs::write(root.join("Assets/Spin.anim.json"), b"{}").unwrap();
        fs::write(root.join("Assets/Belt Scroll.matfn.json"), b"{}").unwrap();
        let store = AssetStore::open(root).unwrap();
        let (functions, issues) = store.read_project_material_functions();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(functions.len(), 1);
        assert_eq!(functions[0].source, "Assets/Belt Scroll.matfn.json");
        assert!(functions[0].id.starts_with("matfn-"));
        assert_eq!(functions[0].hash, digest(b"{}"));
        assert_eq!(store.read_project_animation_clips().0.len(), 1);

        let (source, id) = ("Assets/Belt Scroll.matfn.json", functions[0].id.as_str());
        assert!(
            publish_project_material_function(root, source, id, Some(b"stale"), Some(b"[]"))
                .is_err(),
            "a file changed on disk is not written over"
        );
        publish_project_material_function(root, source, id, Some(b"{}"), Some(b"[]")).unwrap();
        assert_eq!(fs::read(root.join(source)).unwrap(), b"[]");
        assert!(publish_project_material_function(
            root,
            "Assets/Belt.anim.json",
            id,
            None,
            Some(b"{}")
        )
        .is_err());
    }

    #[test]
    fn physics_material_files_are_read_written_and_moved_with_their_ids() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("Assets")).unwrap();
        fs::write(root.join("Assets/Bouncy.physmat.json"), b"{}").unwrap();
        fs::write(root.join("Assets/Belt.matfn.json"), b"{}").unwrap();
        let store = AssetStore::open(root).unwrap();
        let (materials, issues) = store.read_project_physics_materials();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(materials.len(), 1);
        assert_eq!(materials[0].source, "Assets/Bouncy.physmat.json");
        assert!(materials[0].id.starts_with("physmat-"));
        assert_eq!(store.read_project_material_functions().0.len(), 1);

        let (source, id) = ("Assets/Bouncy.physmat.json", materials[0].id.clone());
        assert!(
            publish_project_physics_material(root, source, &id, Some(b"stale"), Some(b"[]"))
                .is_err()
        );
        publish_project_physics_material(root, source, &id, Some(b"{}"), Some(b"[]")).unwrap();
        assert_eq!(fs::read(root.join(source)).unwrap(), b"[]");
        assert!(publish_project_physics_material(
            root,
            "Assets/Ice.matfn.json",
            "physmat-ice",
            None,
            Some(b"{}")
        )
        .is_err());

        let sidecar = fs::read(root.join("Assets/Bouncy.physmat.json.rotmeta")).unwrap();
        store.verify_move_sidecar(&id, source, &sidecar).unwrap();
        assert!(store
            .verify_move_sidecar("physmat-other", source, &sidecar)
            .is_err());
    }
}
