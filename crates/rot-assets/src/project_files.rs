//! Project sources and their adjacent metadata are the inputs to the catalog.
use super::glb_retarget::validate_retarget_from;
use super::{
    atomic_write, confined_path, digest, error, read_bounded, validate_id,
    validate_project_relative, validate_registry, AssetError, AssetKind, AssetMutation,
    AssetStatus, AssetStore, ImportScale, LodRatio, MeshNormalPolicy, SoundBeat, SoundEncoding,
    SoundImportSettings, SoundLoadType, TextureCompression, TextureEdgeMode, TextureFilterMode,
    TextureImportSettings, TextureRole, REGISTRY,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const METADATA_EXTENSION: &str = ".rotmeta";
const MOVE_RECOVERY_PREFIX: &str = ".rot-move-";
const MOVE_RECOVERY_SUFFIX: &str = ".recovery";

/// A move may leave its original settings here when another program has
/// taken one of the names. Keep those IDs reserved until recovery.
pub fn project_move_recovery_name(nonce: u128) -> String {
    format!("{MOVE_RECOVERY_PREFIX}{nonce:032x}{MOVE_RECOVERY_SUFFIX}")
}

fn move_recovery_name(name: &str) -> bool {
    name.strip_prefix(MOVE_RECOVERY_PREFIX)
        .and_then(|rest| rest.strip_suffix(MOVE_RECOVERY_SUFFIX))
        .is_some_and(|nonce| {
            nonce.len() == 32 && nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

pub const MAX_PROJECT_SIDECAR_BYTES: usize = 4096;

#[path = "project_addresses.rs"]
mod addresses;
#[path = "project_clips.rs"]
mod clips;
#[path = "project_edits.rs"]
mod edits;
#[path = "project_first_import.rs"]
mod first_import;
#[path = "project_import_plan.rs"]
mod import_plan;
#[path = "project_import_request.rs"]
mod import_request;
#[path = "project_materials.rs"]
mod materials;
#[path = "project_prefabs.rs"]
mod prefabs;
pub use addresses::{
    address_key, checked_address, AddressKind, AddressedAsset, ProjectAddresses, MAX_ADDRESS_BYTES,
};
pub use clips::{
    publish_project_animation_clip, publish_project_material_function,
    publish_project_physics_material, publish_project_sprite_atlas, publish_project_timeline_file,
    verify_project_animation_clip_sidecar, AnimationClipFile, MaterialFunctionFile,
    PhysicsMaterialFile, SpriteAtlasFile, TimelineFile, ANIMATION_CLIP_EXTENSION,
    MATERIAL_FUNCTION_EXTENSION, MAX_ANIMATION_CLIP_BYTES, MAX_MATERIAL_FUNCTION_BYTES,
    MAX_PHYSICS_MATERIAL_BYTES, MAX_TIMELINE_FILE_BYTES, PHYSICS_MATERIAL_EXTENSION,
    TIMELINE_FILE_EXTENSION,
};
pub use clips::{publish_project_rig2d, read_project_rig2d};
pub use edits::{
    label_key, normalize_labels, ImportEdit, ImportValue, PublishedImports, MAX_IMPORT_EDITS,
    MAX_LABELS, MAX_LABEL_BYTES,
};
pub use first_import::{ChosenSettings, FirstImports, ImportRefusal, ImportRules, NewSource};
pub use import_plan::PlannedImports;
pub use materials::{
    publish_project_material, verify_project_material, verify_project_material_sidecar,
    MaterialFile, MATERIAL_EXTENSION,
};
pub use prefabs::{
    publish_project_prefab, verify_project_prefab, verify_project_prefab_read_only,
    verify_project_prefab_sidecar, PrefabFile,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectFileIssue {
    /// The failing interpretation, if other imports can still use this source.
    pub asset_id: Option<String>,
    pub texture_role: Option<TextureRole>,
    /// Even a sound import that failed can reserve its settings in the sidecar.
    pub sound_settings: Option<SoundImportSettings>,
    pub path: String,
    pub status: AssetStatus,
    pub message: String,
}

impl ProjectFileIssue {
    fn invalid(path: impl Into<String>, error: impl std::fmt::Display) -> Self {
        Self {
            asset_id: None,
            texture_role: None,
            sound_settings: None,
            path: path.into(),
            status: AssetStatus::Invalid,
            message: error.to_string(),
        }
    }
}

impl std::fmt::Display for ProjectFileIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Metadata {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mesh_normal_policy: Option<MeshNormalPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    texture_role: Option<TextureRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sound_load_type: Option<SoundLoadType>,
    #[serde(default, skip_serializing_if = "SoundEncoding::is_preserve")]
    sound_encoding: SoundEncoding,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sound_beat: Option<SoundBeat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    texture_max_size: Option<u32>,
    #[serde(default, skip_serializing_if = "is_default_value")]
    texture_filter: TextureFilterMode,
    #[serde(default, skip_serializing_if = "is_default_value")]
    texture_edges: TextureEdgeMode,
    #[serde(default, skip_serializing_if = "is_default_value")]
    texture_compression: TextureCompression,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    import_scale: Option<ImportScale>,
    /// A model's generated LOD triangle ratios.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lods: Vec<LodRatio>,
    /// The models whose clips a model takes retargeted copies of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retarget_from: Vec<String>,
    /// A model's edited humanoid bones over the automatic map.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    humanoid: crate::humanoid::HumanoidMap,
    /// The creator's labels: sorted, compared without case, and left out
    /// when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    labels: Vec<String>,
    /// The name a script loads the asset by, and left out without one. One
    /// that cannot be used is reported and stops nothing else.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    address: String,
}

pub(super) type ModelSettings = (
    Option<ImportScale>,
    Vec<LodRatio>,
    Vec<String>,
    crate::humanoid::HumanoidMap,
);

fn is_default_value<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Metadata {
    /// A model's Import Scale, LODs, retarget sources and humanoid bones.
    pub(super) fn model_settings(self) -> ModelSettings {
        (
            self.import_scale,
            self.lods,
            self.retarget_from,
            self.humanoid,
        )
    }

    /// Whether this entry holds the same settings as `other`. Labels and the
    /// address change nothing about how a file imports, so guards leave them
    /// out.
    fn same_import(&self, other: &Self) -> bool {
        let settings = |entry: &Self| Self {
            labels: Vec::new(),
            address: String::new(),
            ..entry.clone()
        };
        settings(self) == settings(other)
    }

    fn sound_settings(&self) -> SoundImportSettings {
        SoundImportSettings {
            load_type: self.sound_load_type,
            encoding: self.sound_encoding,
            beat: self.sound_beat,
        }
    }

    fn texture_settings(&self) -> TextureImportSettings {
        TextureImportSettings {
            max_size: self.texture_max_size,
            filter: self.texture_filter,
            edges: self.texture_edges,
            compression: self.texture_compression,
        }
    }

    fn set_texture_settings(&mut self, settings: TextureImportSettings) {
        let settings = settings.normalized();
        self.texture_max_size = settings.max_size;
        self.texture_filter = settings.filter;
        self.texture_edges = settings.edges;
        self.texture_compression = settings.compression;
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportList {
    imports: Vec<Metadata>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Sidecar {
    Single(Metadata),
    Multiple(ImportList),
}

#[derive(Clone, Copy)]
enum Importer {
    Asset(AssetKind),
    Model,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reconcile {
    Discover,
    Changed,
    Reimport,
}

impl Importer {
    fn from_path(path: &str) -> Option<Self> {
        if path.ends_with(".glb") || path.ends_with(".gltf") || path.ends_with(".fbx") {
            Some(Self::Model)
        } else {
            AssetKind::from_source(path).ok().map(Self::Asset)
        }
    }

    fn metadata(self, id: String) -> Metadata {
        Metadata {
            id,
            mesh_normal_policy: matches!(self, Self::Asset(AssetKind::Mesh))
                .then_some(MeshNormalPolicy::AuthoredWhenComplete),
            texture_role: matches!(self, Self::Asset(AssetKind::Texture))
                .then_some(TextureRole::BaseColor),
            sound_load_type: None,
            sound_encoding: SoundEncoding::PreserveSource,
            sound_beat: None,
            texture_max_size: None,
            texture_filter: TextureFilterMode::Smooth,
            texture_edges: TextureEdgeMode::Repeat,
            texture_compression: TextureCompression::Automatic,
            import_scale: None,
            lods: Vec::new(),
            retarget_from: Vec::new(),
            humanoid: BTreeMap::new(),
            labels: Vec::new(),
            address: String::new(),
        }
    }
}

/// The source whose reconciliation can be affected by a watched filename.
pub fn watched_project_source(name: &str) -> Option<&str> {
    if name.starts_with('.') {
        return None;
    }
    let source = name.strip_suffix(METADATA_EXTENSION).unwrap_or(name);
    (project_source_limit(source).is_some()
        // An external glTF buffer can change a model without being an asset.
        || source.ends_with(".bin"))
    .then_some(source)
}

fn project_source_limit(source: &str) -> Option<usize> {
    if source.ends_with(".prefab") {
        return Some(prefabs::MAX_PREFAB_BYTES);
    }
    if source.ends_with(MATERIAL_EXTENSION) {
        return Some(materials::MAX_MATERIAL_BYTES);
    }
    if source.ends_with(ANIMATION_CLIP_EXTENSION) {
        return Some(MAX_ANIMATION_CLIP_BYTES);
    }
    if source.ends_with(TIMELINE_FILE_EXTENSION) {
        return Some(MAX_TIMELINE_FILE_BYTES);
    }
    if source.ends_with(MATERIAL_FUNCTION_EXTENSION) {
        return Some(MAX_MATERIAL_FUNCTION_BYTES);
    }
    if source.ends_with(PHYSICS_MATERIAL_EXTENSION) {
        return Some(MAX_PHYSICS_MATERIAL_BYTES);
    }
    if source.ends_with(crate::SPRITE_ATLAS_EXTENSION) {
        return Some(crate::MAX_SPRITE_ATLAS_BYTES);
    }
    match Importer::from_path(source)? {
        Importer::Asset(kind) => Some(kind.source_limit(source)),
        Importer::Model => Some(super::MAX_GLB_SOURCE_BYTES),
    }
}

fn project_paths(root: &Path, suffix: &str) -> Result<Vec<String>, AssetError> {
    let mut directories = vec![String::from("Assets")];
    let mut sources = Vec::new();
    while let Some(directory) = directories.pop() {
        let path = root.join(&directory);
        let entries = match path.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() && super::is_direct_entry(&metadata) => {
                fs::read_dir(path)?
            }
            Ok(_) => continue,
            Err(failure) if failure.kind() == ErrorKind::NotFound => continue,
            Err(failure) => return Err(failure.into()),
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|name| !name.starts_with('.')) else {
                continue;
            };
            let kind = entry.file_type()?;
            // Catalog source names always use slashes, including on Windows.
            if kind.is_dir() {
                directories.push(format!("{directory}/{name}"));
            } else if kind.is_file() && name.ends_with(suffix) {
                sources.push(format!("{directory}/{name}"));
            }
        }
    }
    sources.sort_unstable();
    Ok(sources)
}

/// Prevent Build from publishing an earlier interpretation while the project
/// worker is adopting a sidecar edit (including Undo or Redo).
pub(super) fn check_sound_settings(
    root: &Path,
    id: &str,
    source: &str,
    expected: SoundImportSettings,
) -> Result<(), AssetError> {
    if !source.starts_with("Assets/") {
        return Ok(());
    }
    let path = sidecar_path(&confined_path(root, source, false)?);
    if let Some(entries) = existing_metadata(&path)? {
        if !entries
            .iter()
            .any(|entry| entry.id == id && entry.sound_settings() == expected)
        {
            return Err(error(format!("Sound import settings for {id:?} changed; wait for the asset to refresh and retry.")));
        }
    }
    Ok(())
}

impl AssetStore {
    /// Apply a guarded sidecar preference. The project worker adopts the new
    /// interpretation through its normal file reconciliation.
    pub fn edit_sound_settings(
        &self,
        id: &str,
        source: &str,
        expected: SoundImportSettings,
        replacement: SoundImportSettings,
    ) -> Result<(), AssetError> {
        self.with_current_catalog(|| {
            let record = self
                .registry
                .assets
                .get(id)
                .ok_or_else(|| error("The sound asset no longer exists."))?;
            if record.hash.as_ref().is_none_or(|hash| {
                !super::source_hash(&self.root, source, AssetKind::Sound)
                    .is_ok_and(|current| current == *hash)
            }) {
                return Err(error(
                    "The sound source changed; reimport it before changing its settings.",
                ));
            }
            self.write_sound_settings(id, source, expected, replacement)
        })
    }

    /// Apply a guarded texture sidecar edit (Undo, Redo or an outside
    /// change). The project worker re-imports the texture on reconcile.
    pub fn edit_texture_settings(
        &self,
        id: &str,
        source: &str,
        expected: TextureImportSettings,
        replacement: TextureImportSettings,
    ) -> Result<(), AssetError> {
        self.with_current_catalog(|| {
            let record = self
                .registry
                .assets
                .get(id)
                .ok_or_else(|| error("The texture asset no longer exists."))?;
            if record.hash.as_ref().is_none_or(|hash| {
                !super::source_hash(&self.root, source, AssetKind::Texture)
                    .is_ok_and(|current| current == *hash)
            }) {
                return Err(error(
                    "The texture source changed; reimport it before changing its settings.",
                ));
            }
            self.write_texture_settings(id, source, expected, replacement)
        })
    }

    /// Caller owns the current catalog lock.
    pub(super) fn write_sound_settings(
        &self,
        id: &str,
        source: &str,
        expected: SoundImportSettings,
        replacement: SoundImportSettings,
    ) -> Result<(), AssetError> {
        if self
            .registry
            .assets
            .get(id)
            .is_none_or(|record| record.kind != AssetKind::Sound || record.source != source)
            || !source.starts_with("Assets/")
        {
            return Err(error("The sound asset moved or was removed."));
        }
        let path = sidecar_path(&confined_path(&self.root, source, false)?);
        let previous = load_metadata(&path)?;
        let mut entries = previous.clone();
        let entry = entries
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or_else(|| error("The sound sidecar no longer has the accepted ID."))?;
        if entry.sound_settings() != expected {
            return Err(error(
                "The sound import settings changed on disk; refresh and retry.",
            ));
        }
        if expected == replacement {
            return Ok(());
        }
        entry.sound_load_type = replacement.load_type;
        entry.sound_encoding = replacement.encoding;
        entry.sound_beat = replacement.beat;
        self.verify_sidecar(
            source,
            Importer::Asset(AssetKind::Sound),
            &entries,
            &BTreeMap::new(),
        )?;
        write_metadata(&path, Some(&previous), &entries)
    }

    /// The Import Scale a model's sidecar sets for `id`, if any. A source
    /// with no sidecar (a catalog-only import) has none.
    pub(super) fn sidecar_import_scale(
        &self,
        id: &str,
        source: &str,
    ) -> Result<Option<ImportScale>, AssetError> {
        if !source.starts_with("Assets/") {
            return Ok(None);
        }
        let path = sidecar_path(&confined_path(&self.root, source, false)?);
        Ok(existing_metadata(&path)?
            .and_then(|entries| entries.into_iter().find(|entry| entry.id == id))
            .and_then(|entry| entry.import_scale))
    }

    /// The generated LOD ratios a model's sidecar sets for `id`. A source
    /// with no sidecar has none.
    pub(super) fn sidecar_lods(&self, id: &str, source: &str) -> Result<Vec<LodRatio>, AssetError> {
        if !source.starts_with("Assets/") {
            return Ok(Vec::new());
        }
        let path = sidecar_path(&confined_path(&self.root, source, false)?);
        Ok(existing_metadata(&path)?
            .and_then(|entries| entries.into_iter().find(|entry| entry.id == id))
            .map(|entry| entry.lods)
            .unwrap_or_default())
    }

    /// The retarget sources and edited humanoid bones a model's sidecar
    /// sets for `id`. A source with no sidecar has none.
    pub(super) fn sidecar_retarget(
        &self,
        id: &str,
        source: &str,
    ) -> Result<(Vec<String>, crate::humanoid::HumanoidMap), AssetError> {
        if !source.starts_with("Assets/") {
            return Ok(Default::default());
        }
        let path = sidecar_path(&confined_path(&self.root, source, false)?);
        let retarget = existing_metadata(&path)?
            .and_then(|entries| entries.into_iter().find(|entry| entry.id == id))
            .map(|entry| (entry.retarget_from, entry.humanoid))
            .unwrap_or_default();
        validate_retarget_from(id, &retarget.0)?;
        Ok(retarget)
    }

    /// Write the models a model takes clips from to its sidecar when the
    /// sidecar still holds `expected`. The watcher re-imports the model.
    pub fn edit_model_retarget(
        &self,
        id: &str,
        source: &str,
        expected: &[String],
        replacement: &[String],
    ) -> Result<(), AssetError> {
        validate_retarget_from(id, replacement)?;
        self.with_current_catalog(|| {
            let known = self
                .registry
                .models
                .get(id)
                .is_some_and(|model| model.source == source);
            if !known || !source.starts_with("Assets/") {
                return Err(error("The model moved or was removed."));
            }
            if let Some(unknown) = replacement
                .iter()
                .find(|from| !self.registry.models.contains_key(*from))
            {
                return Err(error(format!("No model has the ID {unknown:?}.")));
            }
            let path = sidecar_path(&confined_path(&self.root, source, false)?);
            let previous = load_metadata(&path)?;
            let mut entries = previous.clone();
            let entry = entries
                .iter_mut()
                .find(|entry| entry.id == id)
                .ok_or_else(|| error("The model sidecar no longer has the accepted ID."))?;
            if entry.retarget_from != expected {
                return Err(error("Take Clips From changed on disk; refresh and retry."));
            }
            if expected == replacement {
                return Ok(());
            }
            entry.retarget_from = replacement.to_vec();
            write_metadata(&path, Some(&previous), &entries)
        })
    }

    /// Write a model's edited humanoid bones to its sidecar when the sidecar
    /// still holds `expected`; an empty map returns the model to its
    /// automatic map. The watcher re-imports the model and its copies.
    pub fn edit_model_humanoid(
        &self,
        id: &str,
        source: &str,
        expected: &crate::humanoid::HumanoidMap,
        replacement: &crate::humanoid::HumanoidMap,
    ) -> Result<(), AssetError> {
        self.with_current_catalog(|| {
            let model = self
                .registry
                .models
                .get(id)
                .filter(|model| model.source == source && source.starts_with("Assets/"))
                .ok_or_else(|| error("The model moved or was removed."))?;
            crate::humanoid::validate_edits(model, replacement)?;
            let path = sidecar_path(&confined_path(&self.root, source, false)?);
            let previous = load_metadata(&path)?;
            let mut entries = previous.clone();
            let entry = entries
                .iter_mut()
                .find(|entry| entry.id == id)
                .ok_or_else(|| error("The model sidecar no longer has the accepted ID."))?;
            if entry.humanoid != *expected {
                return Err(error(
                    "The Humanoid map changed on disk; refresh and retry.",
                ));
            }
            if expected == replacement {
                return Ok(());
            }
            entry.humanoid.clone_from(replacement);
            write_metadata(&path, Some(&previous), &entries)
        })
    }

    /// Write a model's generated LOD ratios to its sidecar when the sidecar
    /// still holds `expected`. The watcher re-imports the model.
    pub fn edit_model_lods(
        &self,
        id: &str,
        source: &str,
        expected: &[LodRatio],
        replacement: &[LodRatio],
    ) -> Result<(), AssetError> {
        crate::validate_lods(replacement)?;
        self.with_current_catalog(|| {
            let known = self
                .registry
                .models
                .get(id)
                .is_some_and(|model| model.source == source);
            if !known || !source.starts_with("Assets/") {
                return Err(error("The model moved or was removed."));
            }
            let path = sidecar_path(&confined_path(&self.root, source, false)?);
            let previous = load_metadata(&path)?;
            let mut entries = previous.clone();
            let entry = entries
                .iter_mut()
                .find(|entry| entry.id == id)
                .ok_or_else(|| error("The model sidecar no longer has the accepted ID."))?;
            if entry.lods != expected {
                return Err(error(
                    "The LOD settings changed on disk; refresh and retry.",
                ));
            }
            if expected == replacement {
                return Ok(());
            }
            entry.lods = replacement.to_vec();
            write_metadata(&path, Some(&previous), &entries)
        })
    }

    /// Write an OBJ's or a model's Import Scale to its sidecar when the
    /// sidecar still holds `expected`. The watcher re-imports the asset.
    pub fn edit_import_scale(
        &self,
        id: &str,
        source: &str,
        expected: Option<ImportScale>,
        replacement: Option<ImportScale>,
    ) -> Result<(), AssetError> {
        if let Some(scale) = replacement {
            scale.validate()?;
        }
        let replacement = replacement.and_then(|scale| ImportScale::stored(scale.0));
        self.with_current_catalog(|| {
            let known = self.registry.assets.get(id).is_some_and(|record| {
                record.kind == AssetKind::Mesh
                    && record.source == source
                    && source.ends_with(".obj")
            }) || self
                .registry
                .models
                .get(id)
                .is_some_and(|model| model.source == source);
            if !known || !source.starts_with("Assets/") {
                return Err(error("The model moved or was removed."));
            }
            let path = sidecar_path(&confined_path(&self.root, source, false)?);
            let previous = load_metadata(&path)?;
            let mut entries = previous.clone();
            let entry = entries
                .iter_mut()
                .find(|entry| entry.id == id)
                .ok_or_else(|| error("The model sidecar no longer has the accepted ID."))?;
            if entry.import_scale != expected {
                return Err(error(
                    "The Import Scale changed on disk; refresh and retry.",
                ));
            }
            if expected == replacement {
                return Ok(());
            }
            entry.import_scale = replacement;
            write_metadata(&path, Some(&previous), &entries)
        })
    }

    /// Write a texture's Max Size, Filter and Edges to its sidecar when the
    /// sidecar still holds `expected`. Caller owns the current catalog lock.
    pub(super) fn write_texture_settings(
        &self,
        id: &str,
        source: &str,
        expected: TextureImportSettings,
        replacement: TextureImportSettings,
    ) -> Result<(), AssetError> {
        let record = self
            .registry
            .assets
            .get(id)
            .filter(|record| {
                record.kind == AssetKind::Texture
                    && record.source == source
                    && source.starts_with("Assets/")
            })
            .ok_or_else(|| error("The texture asset moved or was removed."))?;
        replacement.validate()?;
        let path = sidecar_path(&confined_path(&self.root, source, false)?);
        let previous = load_metadata(&path)?;
        let mut entries = previous.clone();
        let entry = entries
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or_else(|| {
                error("The texture sidecar no longer has the accepted ID. Refresh and retry.")
            })?;
        if settings(AssetKind::Texture, entry)?.1 != record.texture_role
            || entry.texture_settings() != expected.normalized()
        {
            return Err(error(
                "The texture import settings changed on disk; refresh and retry.",
            ));
        }
        if expected.normalized() == replacement.normalized() {
            return Ok(());
        }
        entry.set_texture_settings(replacement);
        write_metadata(&path, Some(&previous), &entries)
    }

    /// Size limit for a project source accepted by the automatic importer.
    pub fn project_source_limit(source: &str) -> Result<usize, AssetError> {
        validate_project_relative(source)?;
        project_source_limit(source).ok_or_else(|| {
            error(
                "Rot imports OBJ, FBX, PNG, JPEG, TGA, HDR, WAV, OGG, MP3, FLAC, GLB, glTF, prefab, and material files.",
            )
        })
    }

    /// Open a v23 project and reconcile supported sources from its Assets tree.
    /// Callers must run this as file I/O. Diagnostics name only failed sources.
    pub fn open_project(root: impl AsRef<Path>) -> Result<(Self, Vec<String>), AssetError> {
        let mut store = Self::open(root)?;
        let diagnostics = store.update_project_files(&BTreeSet::new(), || true);
        Ok((store, diagnostics))
    }

    /// Reconcile source files on the asset worker. A changed directory covers
    /// all files beneath it. The empty set is the initial discovery pass.
    pub fn update_project_files(
        &mut self,
        changed: &BTreeSet<PathBuf>,
        active: impl Fn() -> bool,
    ) -> Vec<String> {
        self.reconcile_project_files(changed, active)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    pub fn reconcile_project_files(
        &mut self,
        changed: &BTreeSet<PathBuf>,
        active: impl Fn() -> bool,
    ) -> Vec<ProjectFileIssue> {
        self.reconcile_project_files_with_reimport(changed, None, active)
    }

    /// A creator's explicit reimport can adopt a new model interpretation
    /// even when the source hash and accepted dependency IDs are unchanged.
    pub fn reconcile_project_files_with_reimport(
        &mut self,
        changed: &BTreeSet<PathBuf>,
        reimport: Option<&Path>,
        active: impl Fn() -> bool,
    ) -> Vec<ProjectFileIssue> {
        let mut first = FirstImports::default();
        self.reconcile_project_files_with_rules(changed, reimport, &mut first, active)
    }

    /// As above, asking `first` for the settings of new sources. The caller
    /// keeps `first` between scans: it remembers which files were refused.
    pub fn reconcile_project_files_with_rules(
        &mut self,
        changed: &BTreeSet<PathBuf>,
        reimport: Option<&Path>,
        first: &mut FirstImports,
        active: impl Fn() -> bool,
    ) -> Vec<ProjectFileIssue> {
        first.begin_scan();
        let changed = |source: &str| {
            let source = Path::new(source);
            changed.iter().any(|path| source.starts_with(path))
        };
        let mut diagnostics = Vec::new();
        let mut pending = vec![String::from("Assets")];
        let mut sources = Vec::new();
        let mut sidecar_ids = BTreeMap::<String, usize>::new();
        let mut sidecars = Vec::new();
        while let Some(relative) = pending.pop() {
            if !active() {
                return diagnostics;
            }
            let path = match confined_path(&self.root, &relative, true) {
                Ok(path) => path,
                Err(err) => {
                    diagnostics.push(ProjectFileIssue::invalid(&relative, err));
                    continue;
                }
            };
            let entries = match fs::read_dir(&path) {
                Ok(entries) => entries,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => {
                    diagnostics.push(ProjectFileIssue::invalid(&relative, err));
                    continue;
                }
            };
            for entry in entries {
                let result = entry.and_then(|entry| Ok((entry.file_name(), entry.file_type()?)));
                let (name, kind) = match result {
                    Ok(result) => result,
                    Err(err) => {
                        diagnostics.push(ProjectFileIssue::invalid(&relative, err));
                        continue;
                    }
                };
                let Some(name) = name.to_str() else {
                    continue;
                };
                if name.starts_with('.') {
                    if kind.is_file() && move_recovery_name(name) {
                        // A reserved name cannot be opened as a project source.
                        // Read only this direct entry in the confined directory.
                        // Keep its IDs out of automatic import even after restart.
                        let recovery = format!("{relative}/{name}");
                        match load_metadata(&path.join(name)) {
                            Ok(entries) => {
                                for entry in entries {
                                    *sidecar_ids.entry(entry.id).or_default() += 1;
                                }
                                diagnostics.push(ProjectFileIssue::invalid(
                                    recovery, error("An asset move needs recovery. Back up both folders before restoring the original settings."),
                                ));
                            }
                            Err(error) => {
                                diagnostics.push(ProjectFileIssue::invalid(recovery, error));
                                return diagnostics;
                            }
                        }
                    }
                    continue;
                }
                let source = format!("{relative}/{name}");
                if kind.is_dir() {
                    pending.push(source);
                } else if kind.is_file() {
                    if let Some(importer) = Importer::from_path(&source) {
                        sources.push((source, importer));
                    } else if source
                        .strip_suffix(METADATA_EXTENSION)
                        .is_some_and(|path| Importer::from_path(path).is_some())
                    {
                        sidecars.push(source);
                    }
                }
            }
        }
        // Legacy sources can live elsewhere in the project. Give their
        // registered paths a sidecar so the creator can move the pair into
        // Assets without changing scene references.
        let legacy_sources = self
            .registry
            .assets
            .values()
            .map(|record| &record.source)
            .chain(self.registry.models.values().map(|record| &record.source));
        for source in legacy_sources.filter(|source| !source.starts_with("Assets/")) {
            if let Some(importer) = Importer::from_path(source) {
                if self.root.join(source).is_file() {
                    sources.push((source.clone(), importer));
                }
            }
        }
        sources.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        sources.dedup_by(|a, b| a.0 == b.0);
        // A sidecar can arrive before its source during a directory move.
        // Reserve its IDs so the old source does not regenerate the sidecar.
        for sidecar in sidecars {
            let source = sidecar
                .strip_suffix(METADATA_EXTENSION)
                .expect("sidecar extension");
            if sources
                .binary_search_by(|entry| entry.0.as_str().cmp(source))
                .is_ok()
            {
                continue;
            }
            match confined_path(&self.root, &sidecar, false).and_then(|path| load_metadata(&path)) {
                Ok(entries) => {
                    for entry in entries {
                        *sidecar_ids.entry(entry.id).or_default() += 1;
                    }
                }
                Err(error) => diagnostics.push(ProjectFileIssue::invalid(sidecar, error)),
            }
        }
        let mut candidates = Vec::with_capacity(sources.len());
        for (source, importer) in sources {
            let metadata = confined_path(&self.root, &source, false)
                .and_then(|path| existing_metadata(&sidecar_path(&path)));
            match metadata {
                Ok(metadata) => {
                    if let Some(metadata) = &metadata {
                        for interpretation in metadata {
                            *sidecar_ids.entry(interpretation.id.clone()).or_default() += 1;
                        }
                    }
                    candidates.push((source, importer, metadata));
                }
                Err(err) => diagnostics.push(ProjectFileIssue::invalid(source, err)),
            }
        }
        for (source, importer, metadata) in candidates {
            if !active() {
                return diagnostics;
            }
            let mode = if reimport == Some(Path::new(&source)) {
                Reconcile::Reimport
            } else if changed(&source) {
                Reconcile::Changed
            } else {
                Reconcile::Discover
            };
            let outcome = self.reconcile_source(
                &source,
                importer,
                metadata,
                &sidecar_ids,
                mode,
                first,
                &active,
            );
            match outcome {
                Ok(issues) => diagnostics.extend(issues),
                Err(err) => diagnostics.push(ProjectFileIssue::invalid(source, err)),
            }
        }
        first.end_scan(&self.root);
        let missing: Vec<_> = self
            .registry
            .assets
            .iter()
            .filter(|(_, record)| {
                record.source.starts_with("Assets/")
                    && changed(&record.source)
                    && !self.root.join(&record.source).is_file()
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in missing {
            if !active() {
                break;
            }
            if let Err(err) =
                self.publish_project_change(AssetMutation::Refresh { id: id.clone() }, &active)
            {
                diagnostics.push(ProjectFileIssue::invalid(
                    &self.registry.assets[&id].source,
                    err,
                ));
            }
        }
        for model in self.registry.models.values() {
            if model.source.starts_with("Assets/") && !self.root.join(&model.source).is_file() {
                diagnostics.push(ProjectFileIssue {
                    asset_id: Some(model.id.clone()),
                    texture_role: None,
                    sound_settings: None,
                    path: model.source.clone(),
                    status: AssetStatus::Missing,
                    message: "Source file is missing.".into(),
                });
            }
        }
        diagnostics
    }

    #[allow(clippy::too_many_arguments)]
    fn reconcile_source(
        &mut self,
        source: &str,
        importer: Importer,
        metadata: Option<Vec<Metadata>>,
        sidecar_ids: &BTreeMap<String, usize>,
        mode: Reconcile,
        first: &mut FirstImports,
        active: &impl Fn() -> bool,
    ) -> Result<Vec<ProjectFileIssue>, AssetError> {
        let registered = self.registered_interpretations(source);
        let old_metadata = metadata;
        let mut metadata = old_metadata.clone().unwrap_or_default();
        for entry in registered {
            if !metadata.iter().any(|old| old.id == entry.id) {
                if sidecar_ids.contains_key(&entry.id) {
                    return Err(error(format!("Duplicate sidecar asset ID {}.", entry.id)));
                }
                metadata.push(entry);
            }
        }
        let is_new = metadata.is_empty();
        if is_new {
            if self.awaiting_moved_sidecar(source, importer)? {
                return Err(error("Move the asset's sidecar next to the source."));
            }
            let hash = digest(source.as_bytes());
            let base = format!("asset-{}", &hash[..24]);
            let mut id = base.clone();
            for suffix in 1.. {
                if !self.registry.assets.contains_key(&id)
                    && !self.registry.models.contains_key(&id)
                    && !sidecar_ids.contains_key(&id)
                {
                    break;
                }
                id = format!("{base}-{suffix}");
            }
            let mut entry = importer.metadata(id);
            if matches!(importer, Importer::Asset(AssetKind::Sound)) {
                let path = confined_path(&self.root, source, false)?;
                entry.sound_beat = crate::music::rendered_beat(&self.root, &path);
            }
            metadata.push(first.choose(self, source, importer, entry)?);
        }
        let previous = self.verify_sidecar(source, importer, &metadata, sidecar_ids)?;
        let path = confined_path(&self.root, source, false)?;
        let sidecar = sidecar_path(&path);
        if old_metadata.as_ref() != Some(&metadata) {
            if previous.is_some() {
                return Err(error(
                    "The destination has other registered imports. Move to a new source path.",
                ));
            }
            self.with_current_catalog(|| {
                if !active() {
                    return Err(error("Project closed during import."));
                }
                write_metadata(&sidecar, old_metadata.as_deref(), &metadata)
            })?;
            first.count(is_new);
        }
        let mode = if let Some(previous) = previous {
            self.relocate_source(&previous, source, importer, &metadata, active)?;
            if mode == Reconcile::Discover {
                Reconcile::Changed
            } else {
                mode
            }
        } else {
            mode
        };

        let mut failures = Vec::new();
        for interpretation in metadata {
            if !active() {
                break;
            }
            let id = interpretation.id.clone();
            let sound_settings = matches!(importer, Importer::Asset(AssetKind::Sound))
                .then(|| interpretation.sound_settings());
            let texture_role = match importer {
                Importer::Asset(AssetKind::Texture) => Some(
                    interpretation
                        .texture_role
                        .unwrap_or(TextureRole::BaseColor),
                ),
                _ => None,
            };
            if let Err(error) =
                self.reconcile_interpretation(source, importer, interpretation, mode, active)
            {
                let mut issue = ProjectFileIssue::invalid(source, error);
                issue.asset_id = Some(id);
                issue.texture_role = texture_role;
                issue.sound_settings = sound_settings;
                failures.push(issue);
            }
        }
        Ok(failures)
    }

    /// Catalog-only hint. A candidate still needs its exact cache and sidecar verified.
    pub fn missing_source_restore_available(&self, id: &str) -> Option<bool> {
        let info = self.asset_info(id)?;
        if info.status != AssetStatus::Missing
            || info.hash.is_none()
            || !Path::new(&info.source).starts_with("Assets")
            || validate_project_relative(&info.source).is_err()
        {
            return None;
        }
        match info.kind {
            AssetKind::Script => Some(self.script(id).is_some()),
            AssetKind::Sound => Some(self.sound(id).is_some()),
            _ => None,
        }
    }

    /// Root-relative location and byte limit for the accepted original encoding.
    pub fn missing_source_restore_cache(&self, id: &str) -> Result<(PathBuf, usize), AssetError> {
        if self.missing_source_restore_available(id) != Some(true) {
            return Err(error(
                "No accepted source bytes are available for this missing asset.",
            ));
        }
        let info = self.asset_info(id).expect("missing asset");
        let hash = info.hash.as_ref().expect("accepted asset hash");
        let (directory, version) = match info.kind {
            AssetKind::Script => ("scripts", 1),
            AssetKind::Sound => ("sounds", super::SOUND_CACHE_VERSION),
            _ => unreachable!("restorable source kind"),
        };
        Ok((
            Path::new(".rot-cache")
                .join(directory)
                .join(format!("v{version}-{hash}.bin")),
            info.kind.source_limit(&info.source),
        ))
    }

    /// Validate bytes from descriptor-pinned reads before restoring a source.
    pub fn verify_missing_source_restore(
        &self,
        id: &str,
        sidecar: &[u8],
        source: &[u8],
    ) -> Result<(), AssetError> {
        if self.missing_source_restore_available(id) != Some(true) {
            return Err(error(
                "No accepted source bytes are available for this missing asset.",
            ));
        }
        let info = self.asset_info(id).expect("accepted missing asset");
        let imports = parse_metadata(sidecar)?;
        if !matches!(&imports[..], [metadata] if metadata.id == id && metadata.mesh_normal_policy.is_none() && metadata.texture_role.is_none() && metadata.sound_settings() == info.sound_settings())
        {
            return Err(error(
                "The asset sidecar does not match the accepted catalog identity.",
            ));
        }
        if source.len() > info.kind.source_limit(&info.source)
            || info.hash.as_deref() != Some(&digest(source))
        {
            return Err(error(
                "The cached source failed its accepted SHA-256 check. Restore a backup.",
            ));
        }
        Ok(())
    }

    /// Validate the interpretation identities before moving a registered source.
    /// File actions call this while holding the current catalog lock.
    pub fn validate_movable_sidecar(&self, source: &str) -> Result<(), AssetError> {
        let accepted = self.registered_interpretations(source);
        if accepted.is_empty() {
            return Ok(());
        }
        let path = confined_path(&self.root, source, false)?;
        let sidecar = read_bounded(&sidecar_path(&path), MAX_PROJECT_SIDECAR_BYTES)?;
        self.validate_sidecar_interpretations(source, &accepted, &sidecar)
    }

    /// Validate the sidecar read under a held directory before replacing
    /// a managed source. The caller holds the current catalog lock.
    pub fn verify_registered_source_sidecar(
        &self,
        source: &str,
        sidecar: &[u8],
    ) -> Result<(), AssetError> {
        let accepted = self.registered_interpretations(source);
        if accepted.is_empty() {
            return Err(error(
                "The source has no interpretation in the accepted catalog.",
            ));
        }
        self.validate_sidecar_interpretations(source, &accepted, sidecar)
    }

    /// Check a held source's identity and all settings before its directory
    /// changes. Import reconciliation normally accepts changed settings, but
    /// moving a file must not silently reimport a different interpretation.
    pub fn verify_move_sidecar(
        &self,
        id: &str,
        source: &str,
        sidecar: &[u8],
    ) -> Result<(), AssetError> {
        if source.ends_with(MATERIAL_EXTENSION) {
            return verify_project_material_sidecar(id, sidecar);
        }
        if source.ends_with(".prefab") {
            return verify_project_prefab_sidecar(id, sidecar);
        }
        if source.ends_with(ANIMATION_CLIP_EXTENSION) {
            return verify_project_animation_clip_sidecar(id, sidecar);
        }
        if source.ends_with(TIMELINE_FILE_EXTENSION) {
            return clips::verify_timeline_sidecar(id, sidecar);
        }
        if let Some(result) = clips::verify_json_file_sidecar(source, id, sidecar) {
            return result;
        }
        let accepted = self.registered_interpretations(source);
        if !accepted.iter().any(|entry| entry.id == id) {
            return Err(error("The selected asset no longer belongs to this file."));
        }
        self.validate_sidecar_interpretations(source, &accepted, sidecar)?;
        let entries = parse_metadata(sidecar)?;
        if entries.len() != accepted.len()
            || entries.iter().any(|entry| {
                let Some(old) = accepted.iter().find(|item| item.id == entry.id) else {
                    return true;
                };
                old.sound_settings() != entry.sound_settings()
                    || old.texture_settings() != entry.texture_settings()
                    || old.import_scale != entry.import_scale
                    || old.lods != entry.lods
            })
        {
            return Err(error(
                "The import settings changed. Refresh Assets before moving the file.",
            ));
        }
        Ok(())
    }

    /// Validate an attached import against its accepted settings and stable ID.
    pub fn verify_ready_import_sidecar(&self, id: &str, sidecar: &[u8]) -> Result<(), AssetError> {
        let info = self
            .asset_info(id)
            .filter(|info| info.status == AssetStatus::Ready)
            .ok_or_else(|| error("The imported asset is unavailable."))?;
        self.verify_registered_source_sidecar(&info.source, sidecar)?;
        let entries = parse_metadata(sidecar)?;
        let entry = entries
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| error("The sidecar is missing the attached asset ID."))?;
        // The registration check verifies the mesh policy and texture role. It
        // permits settings changes on the current path so Assets can adopt them.
        if info.sound_settings() != entry.sound_settings()
            || info.texture_settings != entry.texture_settings()
            || info.import_scale != entry.import_scale
        {
            return Err(error(
                "The import settings differ from the accepted catalog.",
            ));
        }
        Ok(())
    }

    fn validate_sidecar_interpretations(
        &self,
        source: &str,
        accepted: &[Metadata],
        sidecar: &[u8],
    ) -> Result<(), AssetError> {
        let entries = parse_metadata(sidecar)?;
        if accepted
            .iter()
            .any(|entry| !entries.iter().any(|metadata| metadata.id == entry.id))
        {
            return Err(error("The sidecar is missing a registered asset ID."));
        }
        let importer =
            Importer::from_path(source).ok_or_else(|| error("Unsupported asset source."))?;
        if self
            .verify_sidecar(source, importer, &entries, &BTreeMap::new())?
            .is_some()
        {
            return Err(error("The sidecar belongs to another source."));
        }
        Ok(())
    }

    /// Publish another interpretation of a managed texture through the same
    /// transaction as a guarded asset import.
    pub fn interpret_project_texture(
        &mut self,
        source: &str,
        role: TextureRole,
        active: impl Fn() -> bool,
    ) -> Result<(), AssetError> {
        Self::project_source_limit(source)?;
        let path = Path::new(source);
        let format = super::TextureSourceFormat::from_path(path)
            .filter(|_| path.starts_with("Assets"))
            .ok_or_else(|| error("Choose a supported texture in the Assets folder."))?;
        format.storage(role).cache_version(role)?;
        let path = confined_path(&self.root, source, false)?;
        let sidecar = sidecar_path(&path);
        let metadata = existing_metadata(&sidecar)?.unwrap_or_default();
        let id = if let Some(entry) = metadata
            .iter()
            .find(|entry| entry.texture_role == Some(role))
        {
            entry.id.clone()
        } else {
            let mut reserved: BTreeSet<_> = metadata.into_iter().map(|entry| entry.id).collect();
            self.visit_other_sidecar_ids(&sidecar, |id| {
                reserved.insert(id.to_owned());
                Ok(())
            })?;
            let hash = digest(source.as_bytes());
            (1..)
                .map(|suffix| format!("asset-{}-{suffix}", &hash[..24]))
                .find(|id| !self.registry.has_asset_id(id) && !reserved.contains(id))
                .expect("finite catalog")
        };
        let request = self.request_at(
            self.revision(),
            AssetMutation::ImportTexture {
                id,
                source: source.into(),
                role,
                settings: TextureImportSettings::default(),
            },
        )?;
        self.publish_project_request(request.prepare(), active)
            .map(|_| ())
    }

    /// Clear a failed Base Color reservation beside an accepted Roughness import.
    pub fn clear_failed_base_color(
        &self,
        source: &str,
        id: &str,
        active: impl FnOnce() -> bool,
    ) -> Result<(), AssetError> {
        Self::project_source_limit(source)?;
        let path = Path::new(source);
        let format = super::TextureSourceFormat::from_path(path)
            .filter(|_| path.starts_with("Assets"))
            .ok_or_else(|| error("Choose a supported texture in the Assets folder."))?;
        let sidecar = sidecar_path(&confined_path(&self.root, source, false)?);
        self.with_current_catalog(|| {
            let unavailable = || error("No failed Base Color import beside a ready Roughness map.");
            if self.registry.has_asset_id(id) {
                return Err(unavailable());
            }
            let previous = existing_metadata(&sidecar)?.ok_or_else(unavailable)?;
            let mut entries = previous.clone();
            let index = entries
                .iter()
                .position(|entry| {
                    entry.id == id
                        && entry.mesh_normal_policy.is_none()
                        && entry.texture_role.unwrap_or(TextureRole::BaseColor)
                            == TextureRole::BaseColor
                })
                .ok_or_else(unavailable)?;
            let bytes = super::read_source_bytes(&self.root, source, AssetKind::Texture)?;
            let hash = digest(&bytes);
            let has_roughness = entries.iter().any(|entry| {
                entry.texture_role == Some(TextureRole::Roughness)
                    && self.asset_info(&entry.id).is_some_and(|info| {
                        info.source == source
                            && info.texture_role == Some(TextureRole::Roughness)
                            && info.status == AssetStatus::Ready
                            && info.hash.as_deref() == Some(hash.as_str())
                    })
            });
            if !has_roughness
                || super::decode_texture_source(format, &bytes, TextureRole::BaseColor).is_ok()
            {
                return Err(unavailable());
            }
            if !active() {
                return Err(error("Project closed before clearing the failed import."));
            }
            entries.remove(index);
            write_metadata(&sidecar, Some(&previous), &entries)
        })
    }

    /// Give a copied source new identities while retaining its accepted import settings.
    pub fn duplicate_import_settings(
        &self,
        source: &str,
        target: &str,
        active: impl Fn() -> bool,
    ) -> Result<(), AssetError> {
        let mut entries = self.registered_interpretations(source);
        if entries.is_empty() {
            return self.duplicate_labels(source, target, active);
        }
        // The catalog holds the accepted settings; labels are only in the file.
        for old in self.sidecar_entries(source) {
            if let Some(entry) = entries.iter_mut().find(|entry| entry.id == old.id) {
                entry.labels = old.labels;
            }
        }
        let hash = digest(target.as_bytes());
        let mut candidates = (1..)
            .map(|suffix| format!("asset-{}-{suffix}", &hash[..24]))
            .filter(|id| !self.registry.has_asset_id(id));
        for entry in &mut entries {
            entry.id = candidates.next().expect("finite catalog");
        }
        let path = sidecar_path(&confined_path(&self.root, target, false)?);
        self.with_current_catalog(|| {
            if !active() {
                return Err(error("Project closed during duplication."));
            }
            write_metadata(&path, None, &entries)
        })
    }

    fn registered_interpretations(&self, source: &str) -> Vec<Metadata> {
        self.registry
            .assets
            .iter()
            .filter(|(_, record)| record.source == source)
            .map(|(id, record)| Metadata {
                id: id.clone(),
                mesh_normal_policy: record.mesh_normal_policy,
                texture_role: record.texture_role,
                sound_load_type: record.sound_load_type,
                sound_encoding: record.sound_encoding,
                sound_beat: record.sound_beat,
                texture_max_size: record.texture_settings.max_size,
                texture_filter: record.texture_settings.filter,
                texture_edges: record.texture_settings.edges,
                texture_compression: record.texture_settings.compression,
                import_scale: record.import_scale,
                lods: Vec::new(),
                retarget_from: Vec::new(),
                humanoid: BTreeMap::new(),
                labels: Vec::new(),
                address: String::new(),
            })
            .chain(
                self.registry
                    .models
                    .values()
                    .filter(|record| record.source == source)
                    .map(|record| Metadata {
                        import_scale: record.import_scale,
                        lods: record.lods.clone(),
                        retarget_from: record.retarget_from.clone(),
                        humanoid: record.humanoid.clone(),
                        ..Importer::Model.metadata(record.id.clone())
                    }),
            )
            .collect()
    }

    fn verify_sidecar(
        &self,
        source: &str,
        importer: Importer,
        metadata: &[Metadata],
        sidecar_ids: &BTreeMap<String, usize>,
    ) -> Result<Option<String>, AssetError> {
        let mut settings_seen = BTreeSet::new();
        let mut previous = None;
        for entry in metadata {
            if sidecar_ids.get(&entry.id).is_some_and(|count| *count > 1) {
                return Err(error(format!("Duplicate sidecar asset ID {}.", entry.id)));
            }
            let registered_source = match importer {
                Importer::Asset(kind) => {
                    let (policy, role) = settings(kind, entry)?;
                    let mode = (policy, role, entry.sound_load_type, entry.sound_encoding);
                    if !settings_seen.insert(mode) {
                        return Err(error("Multiple asset IDs use the same import settings."));
                    }
                    if self.registry.models.contains_key(&entry.id) {
                        return Err(existing_asset_id(&entry.id));
                    }
                    if let Some(record) = self.registry.assets.get(&entry.id) {
                        if record.kind != kind {
                            return Err(existing_asset_id(&entry.id));
                        }
                        if kind == AssetKind::Texture
                            && super::TextureSourceFormat::from_path(Path::new(&record.source))
                                != super::TextureSourceFormat::from_path(Path::new(source))
                        {
                            return Err(error(
                                "Moving a sidecar cannot change a texture's file format.",
                            ));
                        }
                        if (record.mesh_normal_policy, record.texture_role) != (policy, role)
                            || record.source != source
                                && (record.sound_settings() != entry.sound_settings()
                                    || record.texture_settings != entry.texture_settings()
                                    || record.import_scale != entry.import_scale)
                        {
                            return Err(error(
                                "Sidecar import settings differ from the accepted catalog.",
                            ));
                        }
                        Some(record.source.as_str())
                    } else {
                        None
                    }
                }
                Importer::Model => {
                    if metadata.len() != 1
                        || entry.mesh_normal_policy.is_some()
                        || entry.texture_role.is_some()
                        || entry.sound_settings() != SoundImportSettings::default()
                        || !entry.texture_settings().is_default()
                    {
                        return Err(error(
                            "GLB requires one ID without OBJ or texture settings.",
                        ));
                    }
                    validate_retarget_from(&entry.id, &entry.retarget_from)?;
                    if self.registry.assets.contains_key(&entry.id) {
                        return Err(existing_asset_id(&entry.id));
                    }
                    self.registry
                        .models
                        .get(&entry.id)
                        .map(|model| model.source.as_str())
                }
            };
            if let Some(registered_source) = registered_source.filter(|path| *path != source) {
                if previous.is_some_and(|previous| previous != registered_source) {
                    return Err(error(
                        "One sidecar cannot move IDs from different source files.",
                    ));
                }
                previous = Some(registered_source);
            }
        }
        if let Some(previous) = previous {
            let all_registered = self.registered_interpretations(previous);
            if all_registered
                .iter()
                .any(|registered| !metadata.iter().any(|entry| entry.id == registered.id))
            {
                return Err(error(
                    "The moved sidecar must contain every registered import of its source.",
                ));
            }
        }
        Ok(previous.map(str::to_owned))
    }

    fn reconcile_interpretation(
        &mut self,
        source: &str,
        importer: Importer,
        metadata: Metadata,
        mode: Reconcile,
        active: &impl Fn() -> bool,
    ) -> Result<(), AssetError> {
        let mutation = match importer {
            Importer::Asset(kind) => {
                settings(kind, &metadata)?;
                if let Some(record) = self.registry.assets.get(&metadata.id) {
                    let ready = self.infos[&metadata.id].status == AssetStatus::Ready;
                    if record.sound_settings() != metadata.sound_settings() {
                        let settings = metadata.sound_settings();
                        return self.publish_project_change(
                            AssetMutation::SetSoundSettings {
                                id: metadata.id,
                                settings,
                            },
                            active,
                        );
                    }
                    if kind == AssetKind::Mesh && record.import_scale != metadata.import_scale {
                        return self.publish_project_change(
                            AssetMutation::SetImportScale {
                                id: metadata.id,
                                scale: metadata.import_scale,
                            },
                            active,
                        );
                    }
                    if record.texture_settings != metadata.texture_settings() {
                        let settings = metadata.texture_settings();
                        return self.publish_project_change(
                            AssetMutation::SetTextureSettings {
                                id: metadata.id,
                                settings,
                            },
                            active,
                        );
                    }
                    if ready
                        && (mode == Reconcile::Discover
                            || record.hash.as_ref().is_some_and(|hash| {
                                super::source_hash(&self.root, source, kind)
                                    .is_ok_and(|actual| actual == *hash)
                            }))
                    {
                        return Ok(());
                    }
                    AssetMutation::Refresh { id: metadata.id }
                } else {
                    import_mutation(source, importer, metadata)?
                }
            }
            Importer::Model => {
                if let Some(model) = self.registry.models.get(&metadata.id) {
                    if mode != Reconcile::Reimport
                        && model.import_scale == metadata.import_scale
                        && model.lods == metadata.lods
                        && model.retarget_from == metadata.retarget_from
                        && model.humanoid == metadata.humanoid
                        && digest(&super::glb_catalog::read_candidate(&self.root, source)?)
                            == model.hash
                    {
                        return Ok(());
                    }
                    AssetMutation::RefreshGlb { id: metadata.id }
                } else {
                    import_mutation(source, importer, metadata)?
                }
            }
        };
        self.publish_project_change(mutation, active)
    }

    fn awaiting_moved_sidecar(&self, source: &str, importer: Importer) -> Result<bool, AssetError> {
        let orphaned_sidecar = |id: &str, previous: &str| -> Result<bool, AssetError> {
            let old = self.root.join(previous);
            Ok(is_missing(&old)?
                && existing_metadata(&sidecar_path(&old))
                    .ok()
                    .flatten()
                    .is_some_and(|entries| entries.iter().any(|metadata| metadata.id == id)))
        };
        let mut orphaned = Vec::new();
        match importer {
            Importer::Asset(kind) => {
                for (id, record) in &self.registry.assets {
                    if record.kind == kind && orphaned_sidecar(id, &record.source)? {
                        orphaned.extend(record.hash.as_deref());
                    }
                }
            }
            Importer::Model => {
                for (id, model) in &self.registry.models {
                    if orphaned_sidecar(id, &model.source)? {
                        orphaned.push(model.hash.as_str());
                    }
                }
            }
        }
        if orphaned.is_empty() {
            return Ok(false);
        }
        let bytes = match importer {
            Importer::Asset(kind) => super::read_source_bytes(&self.root, source, kind)?,
            Importer::Model => super::glb_catalog::read_candidate(&self.root, source)?,
        };
        Ok(orphaned.contains(&digest(&bytes).as_str()))
    }

    fn relocate_source(
        &mut self,
        previous: &str,
        destination: &str,
        importer: Importer,
        metadata: &[Metadata],
        active: &impl Fn() -> bool,
    ) -> Result<(), AssetError> {
        let _lock = self.guard(self.revision())?;
        let old = self.root.join(previous);
        if !is_missing(&old)? || !is_missing(&sidecar_path(&old))? {
            return Err(existing_asset_id(&metadata[0].id));
        }
        let new = confined_path(&self.root, destination, false)?;
        if load_metadata(&sidecar_path(&new))? != metadata || !active() {
            return Err(error("The asset or project changed during the move."));
        }
        let mut registry = self.registry.clone();
        for entry in metadata {
            let path = match importer {
                Importer::Asset(_) => registry
                    .assets
                    .get_mut(&entry.id)
                    .map(|asset| &mut asset.source),
                Importer::Model => registry
                    .models
                    .get_mut(&entry.id)
                    .map(|model| &mut model.source),
            };
            if let Some(path) = path.filter(|path| path.as_str() == previous) {
                *path = destination.into();
            }
        }
        validate_registry(&registry)?;
        let prepared = super::mutations::encode_registry(registry)?;
        if !active() {
            return Err(error("Project closed during the move."));
        }
        atomic_write(&self.root, &self.root.join(REGISTRY), &prepared.bytes)?;
        self.install_registry(prepared);
        for entry in metadata {
            if let Some(info) = self.infos.get_mut(&entry.id) {
                Arc::make_mut(info).source = destination.into();
            }
        }
        Ok(())
    }

    // Explicit imports must honor reserved (including as-yet unimported)
    // sidecar IDs and preserve other interpretations of the same source.
    // The publisher calls this with the same catalog lock it uses to commit.
    pub(super) fn validate_project_import_sidecar(
        &self,
        mutation: &AssetMutation,
    ) -> Result<(), AssetError> {
        let Some((source, importer, requested)) = requested_import(mutation)? else {
            return Ok(());
        };
        let id = &requested.id;
        let path = confined_path(&self.root, source, false)?;
        let sidecar = sidecar_path(&path);
        let mut entries = existing_metadata(&sidecar)?.unwrap_or_default();
        for registered in self.registered_interpretations(source) {
            if !entries.iter().any(|entry| entry.id == registered.id) {
                entries.push(registered);
            }
        }
        if let Some(entry) = entries.iter().find(|entry| entry.id == *id) {
            let agrees = match importer {
                Importer::Asset(kind) => {
                    settings(kind, entry)? == settings(kind, &requested)?
                        && entry.sound_settings() == requested.sound_settings()
                        && entry.texture_settings() == requested.texture_settings()
                        && entry.import_scale == requested.import_scale
                }
                // A model takes its Import Scale from the sidecar it has.
                Importer::Model => {
                    Metadata {
                        import_scale: entry.import_scale,
                        lods: entry.lods.clone(),
                        retarget_from: entry.retarget_from.clone(),
                        humanoid: entry.humanoid.clone(),
                        labels: entry.labels.clone(),
                        address: entry.address.clone(),
                        ..requested.clone()
                    } == *entry
                }
            };
            if !agrees {
                return Err(error("Import settings differ from the source sidecar."));
            }
        } else {
            entries.push(requested.clone());
        }
        if self
            .verify_sidecar(source, importer, &entries, &BTreeMap::new())?
            .is_some()
        {
            return Err(error(
                "This sidecar belongs to a moved asset. Let the watcher adopt the move first.",
            ));
        }
        self.visit_other_sidecar_ids(&sidecar, |candidate| {
            if candidate == id {
                return Err(error(format!(
                    "Asset ID {id} is reserved by another sidecar."
                )));
            }
            Ok(())
        })
    }

    fn visit_other_sidecar_ids(
        &self,
        sidecar: &Path,
        mut visit: impl FnMut(&str) -> Result<(), AssetError>,
    ) -> Result<(), AssetError> {
        // Include sidecars whose source is missing. Those IDs are still
        // reserved for the creator's source files.
        let mut dirs = vec![self.root.join("Assets")];
        while let Some(dir) = dirs.pop() {
            let children = match fs::symlink_metadata(&dir) {
                Ok(metadata) if metadata.is_dir() && super::is_direct_entry(&metadata) => {
                    fs::read_dir(&dir)?
                }
                Ok(_) => continue,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            for child in children {
                let child = child?;
                let name = child.file_name();
                let Some(name) = name.to_str().filter(|name| !name.starts_with('.')) else {
                    continue;
                };
                let kind = child.file_type()?;
                let other = child.path();
                if kind.is_dir() {
                    dirs.push(other);
                } else if kind.is_file()
                    && other != sidecar
                    && name.strip_suffix(METADATA_EXTENSION).is_some_and(|stem| {
                        Importer::from_path(stem).is_some()
                            || stem.ends_with(".prefab")
                            || stem.ends_with(materials::MATERIAL_EXTENSION)
                            || stem.ends_with(ANIMATION_CLIP_EXTENSION)
                            || stem.ends_with(TIMELINE_FILE_EXTENSION)
                            || stem.ends_with(MATERIAL_FUNCTION_EXTENSION)
                            || stem.ends_with(PHYSICS_MATERIAL_EXTENSION)
                            || stem.ends_with(crate::SPRITE_ATLAS_EXTENSION)
                    })
                {
                    if let Ok(entries) = load_metadata(&other) {
                        for entry in entries {
                            visit(&entry.id)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn publish_project_change(
        &mut self,
        mutation: AssetMutation,
        active: &impl Fn() -> bool,
    ) -> Result<(), AssetError> {
        let prepared = self.request_at(self.revision(), mutation)?.prepare();
        self.adopt_project_request(prepared, active, false)
            .map(|_| ())
    }

    /// Run the same guarded publication used for file imports and reimports.
    /// The caller owns the project worker and any editor request lease.
    pub fn publish_project_request(
        &mut self,
        prepared: super::PreparedAsset,
        active: impl Fn() -> bool,
    ) -> Result<super::AssetOutcome, AssetError> {
        self.adopt_project_request(prepared, active, true)
    }

    fn adopt_project_request(
        &mut self,
        prepared: super::PreparedAsset,
        active: impl Fn() -> bool,
        validate_sidecar: bool,
    ) -> Result<super::AssetOutcome, AssetError> {
        if !self.matches_identity(prepared.state_identity()) {
            return Err(error("Asset state changed during import."));
        }
        if !active() {
            return Err(error("Project closed during import."));
        }
        let completion = prepared.publish_with_project_validation(active, validate_sidecar);
        self.adopt(completion)
            .map_err(|_| error("Asset state changed during import."))?
            .result
    }

    /// Read-only editor consumers keep accepted Arc payloads while the project
    /// worker owns mutations. The snapshot itself must not publish changes.
    pub fn project_snapshot(&self) -> Self {
        self.shallow_snapshot()
    }
}

/// The source an import request names and the sidecar entry it stands for.
/// None for a request that imports nothing new.
fn requested_import(
    mutation: &AssetMutation,
) -> Result<Option<(&str, Importer, Metadata)>, AssetError> {
    let (id, source) = match mutation {
        AssetMutation::Import { id, source }
        | AssetMutation::ImportMesh { id, source, .. }
        | AssetMutation::ImportTexture { id, source, .. }
        | AssetMutation::ImportSound { id, source, .. }
        | AssetMutation::ImportGlb { id, source } => (id, source),
        _ => return Ok(None),
    };
    let importer = Importer::from_path(source).ok_or_else(|| error("Unsupported asset source."))?;
    let mut requested = importer.metadata(id.clone());
    if requested.mesh_normal_policy.is_some() {
        requested.mesh_normal_policy = Some(match mutation {
            AssetMutation::ImportMesh { normal_policy, .. } => *normal_policy,
            _ => MeshNormalPolicy::Flat,
        });
    }
    if let AssetMutation::ImportTexture { role, settings, .. } = mutation {
        requested.texture_role = Some(*role);
        requested.set_texture_settings(*settings);
    }
    if let AssetMutation::ImportMesh { import_scale, .. } = mutation {
        requested.import_scale = *import_scale;
    }
    if let AssetMutation::ImportSound { settings, .. } = mutation {
        requested.sound_load_type = settings.load_type;
        requested.sound_encoding = settings.encoding;
        requested.sound_beat = settings.beat;
    }
    Ok(Some((source, importer, requested)))
}

/// The request that imports `source` with a sidecar entry's settings. A
/// model takes the settings only a sidecar holds from there.
fn import_mutation(
    source: &str,
    importer: Importer,
    metadata: Metadata,
) -> Result<AssetMutation, AssetError> {
    let source = source.to_owned();
    let Importer::Asset(kind) = importer else {
        return Ok(AssetMutation::ImportGlb {
            id: metadata.id,
            source,
        });
    };
    let (policy, role) = settings(kind, &metadata)?;
    Ok(match kind {
        AssetKind::Mesh => AssetMutation::ImportMesh {
            import_scale: metadata.import_scale,
            id: metadata.id,
            source,
            normal_policy: policy.expect("mesh policy"),
        },
        AssetKind::Texture => AssetMutation::ImportTexture {
            settings: metadata.texture_settings(),
            id: metadata.id,
            source,
            role: role.expect("texture role"),
        },
        AssetKind::Sound => AssetMutation::ImportSound {
            settings: metadata.sound_settings(),
            id: metadata.id,
            source,
        },
        AssetKind::Script => AssetMutation::Import {
            id: metadata.id,
            source,
        },
    })
}

fn existing_asset_id(id: &str) -> AssetError {
    error(format!(
        "Asset ID {id} already belongs to another source. Move both the file and its sidecar."
    ))
}

fn is_missing(path: &Path) -> Result<bool, AssetError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.into()),
    }
}

fn settings(
    kind: AssetKind,
    metadata: &Metadata,
) -> Result<(Option<MeshNormalPolicy>, Option<TextureRole>), AssetError> {
    let mesh = kind == AssetKind::Mesh;
    let texture = kind == AssetKind::Texture;
    if metadata.mesh_normal_policy.is_some() && !mesh
        || metadata.texture_role.is_some() && !texture
        || metadata.sound_settings() != SoundImportSettings::default() && kind != AssetKind::Sound
        || !metadata.texture_settings().is_default() && !texture
        || metadata.import_scale.is_some() && !mesh
        || !metadata.lods.is_empty()
        || !metadata.retarget_from.is_empty()
        || !metadata.humanoid.is_empty()
    {
        return Err(error(
            "Sidecar import settings do not apply to this source type.",
        ));
    }
    metadata.texture_settings().validate()?;
    if let Some(beat) = &metadata.sound_beat {
        beat.validate()?;
    }
    if let Some(scale) = metadata.import_scale {
        scale.validate()?;
    }
    Ok((
        mesh.then(|| {
            metadata
                .mesh_normal_policy
                .unwrap_or(MeshNormalPolicy::AuthoredWhenComplete)
        }),
        texture.then(|| metadata.texture_role.unwrap_or(TextureRole::BaseColor)),
    ))
}

pub(super) fn sidecar_path(source: &Path) -> PathBuf {
    let mut path = source.as_os_str().to_os_string();
    path.push(METADATA_EXTENSION);
    path.into()
}

/// Give every import of a sound rendered from a score the score's beat. The
/// caller holds the catalog lock.
pub(crate) fn set_rendered_beat(source: &Path, beat: Option<SoundBeat>) -> Result<(), AssetError> {
    let path = sidecar_path(source);
    let Some(previous) = existing_metadata(&path)? else {
        return Ok(());
    };
    let mut entries = previous.clone();
    for entry in &mut entries {
        entry.sound_beat = beat;
    }
    if entries == previous {
        return Ok(());
    }
    write_metadata(&path, Some(&previous), &entries)
}

fn existing_metadata(path: &Path) -> Result<Option<Vec<Metadata>>, AssetError> {
    match fs::symlink_metadata(path) {
        Ok(_) => load_metadata(path).map(Some),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// Whether a sidecar holds only `entry`, whatever its labels and address.
fn is_only_import(entries: Option<&[Metadata]>, entry: &Metadata) -> bool {
    matches!(entries, Some([only]) if only.same_import(entry))
}

fn load_metadata(path: &Path) -> Result<Vec<Metadata>, AssetError> {
    parse_metadata(&read_bounded(path, MAX_PROJECT_SIDECAR_BYTES)?)
}

fn parse_metadata(bytes: &[u8]) -> Result<Vec<Metadata>, AssetError> {
    if bytes.len() > MAX_PROJECT_SIDECAR_BYTES {
        return Err(error("The asset sidecar exceeds its size limit."));
    }
    let mut imports = match serde_json::from_slice(bytes)? {
        Sidecar::Single(metadata) => vec![metadata],
        Sidecar::Multiple(list) => list.imports,
    };
    if imports.is_empty() {
        return Err(error("A sidecar needs at least one import."));
    }
    let mut ids = BTreeSet::new();
    for metadata in &imports {
        validate_id(&metadata.id)?;
        if !ids.insert(metadata.id.as_str()) {
            return Err(error(format!(
                "Duplicate sidecar asset ID {}.",
                metadata.id
            )));
        }
    }
    for metadata in &mut imports {
        if !metadata.labels.is_empty() {
            metadata.labels = edits::checked_labels(&metadata.labels)?;
        }
    }
    Ok(imports)
}

/// Parse a sidecar and serialize it the way the editor writes one.
#[cfg(test)]
pub(super) fn parse_sidecar_for_test(bytes: &[u8]) -> Result<Vec<u8>, AssetError> {
    parse_metadata(bytes)?;
    // Keep the file's own form (one import or a list) so only fields differ.
    let mut bytes = match serde_json::from_slice::<Sidecar>(bytes)? {
        Sidecar::Single(entry) => serde_json::to_vec_pretty(&entry)?,
        Sidecar::Multiple(list) => serde_json::to_vec_pretty(&list)?,
    };
    bytes.push(b'\n');
    Ok(bytes)
}

/// The bytes of a sidecar as the editor writes it. A file over the cap could
/// not be read back, so it is refused before anything is written.
fn encode_metadata(metadata: &[Metadata]) -> Result<Vec<u8>, AssetError> {
    let mut bytes = match metadata {
        [entry] => serde_json::to_vec_pretty(entry)?,
        entries => serde_json::to_vec_pretty(&ImportList {
            imports: entries.to_vec(),
        })?,
    };
    bytes.push(b'\n');
    if bytes.len() > MAX_PROJECT_SIDECAR_BYTES {
        return Err(error(format!(
            "The asset's .rotmeta file would be over its {MAX_PROJECT_SIDECAR_BYTES} byte limit."
        )));
    }
    Ok(bytes)
}

fn write_metadata(
    path: &Path,
    previous: Option<&[Metadata]>,
    metadata: &[Metadata],
) -> Result<(), AssetError> {
    let parent = path
        .parent()
        .ok_or_else(|| error("Missing asset directory."))?;
    let bytes = encode_metadata(metadata)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    if existing_metadata(path)?.as_deref() != previous {
        return Err(error("Asset sidecar changed; retry on the next scan."));
    }
    if previous.is_some() {
        file.persist(path).map_err(|failure| failure.error)?;
    } else {
        file.persist_noclobber(path)
            .map_err(|failure| failure.error)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    const OBJ: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

    #[test]
    fn roughness_interpretation_preserves_ready_and_reserved_base_color_ids() {
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("Assets");
        fs::create_dir(&assets).unwrap();
        let gray = "Assets/Gray.png";
        let rgb = "Assets/Rgb.png";
        for (path, mode, pixels) in [
            (gray, png::ColorType::Grayscale, &[128u8][..]),
            (rgb, png::ColorType::Rgb, &[18u8, 99, 207][..]),
        ] {
            let mut png = Vec::new();
            let mut encoder = png::Encoder::new(&mut png, 1, 1);
            encoder.set_color(mode);
            encoder.set_depth(png::BitDepth::Eight);
            if path == gray {
                // gAMA 100000 fails sRGB preflight but passes linear.
                encoder.set_source_gamma(png::ScaledFloat::from_scaled(100_000));
            }
            encoder
                .write_header()
                .unwrap()
                .write_image_data(pixels)
                .unwrap();
            fs::write(dir.path().join(path), png).unwrap();
        }
        let hash = digest(gray.as_bytes());
        let previously_reserved = format!("asset-{}-1", &hash[..24]);
        write_metadata(
            &sidecar_path(&assets.join("Missing.png")),
            None,
            &[Importer::Asset(AssetKind::Texture).metadata(previously_reserved.clone())],
        )
        .unwrap();
        let (mut store, diagnostics) = AssetStore::open_project(dir.path()).unwrap();
        assert_eq!(diagnostics.len(), 1);
        let gray_sidecar = sidecar_path(&dir.path().join(gray));
        let reservation = load_metadata(&gray_sidecar).unwrap().remove(0);
        assert_eq!(reservation.texture_role, Some(TextureRole::BaseColor));
        let color_id = store
            .infos()
            .find(|info| info.source == rgb)
            .unwrap()
            .id
            .clone();
        let original = store.texture_snapshots()[&color_id].clone();
        let original_bytes = fs::read(dir.path().join(rgb)).unwrap();
        assert!(store
            .interpret_project_texture(rgb, TextureRole::Roughness, || false)
            .is_err());
        assert_eq!(store.infos().filter(|info| info.source == rgb).count(), 1);
        for path in [rgb, gray] {
            store
                .interpret_project_texture(path, TextureRole::Roughness, || true)
                .unwrap();
        }
        let issues =
            store.reconcile_project_files(&BTreeSet::from([gray.into(), rgb.into()]), || true);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].asset_id.as_deref(), Some(reservation.id.as_str()));
        let gray_roles = load_metadata(&gray_sidecar).unwrap();
        assert!(gray_roles.contains(&reservation));
        let roughness = gray_roles
            .iter()
            .find(|entry| entry.texture_role == Some(TextureRole::Roughness))
            .unwrap();
        assert_ne!(roughness.id, reservation.id);
        assert_ne!(roughness.id, previously_reserved);
        assert_eq!(store.texture(&roughness.id).unwrap().mips[0].bytes, [128]);
        assert!(std::sync::Arc::ptr_eq(
            &store.texture_snapshots()[&color_id],
            &original
        ));
        assert_eq!(fs::read(dir.path().join(rgb)).unwrap(), original_bytes);
        let (mut reopened, _) = AssetStore::open_project(dir.path()).unwrap();
        let issues = reopened.reconcile_project_files(&BTreeSet::new(), || true);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].asset_id.as_deref(), Some(reservation.id.as_str()));
        assert_eq!(
            reopened.asset_info(&roughness.id).unwrap().status,
            AssetStatus::Ready
        );
        let source_bytes = fs::read(dir.path().join(gray)).unwrap();
        let accepted = reopened.texture_snapshots()[&roughness.id].clone();
        let revision = reopened.revision();
        assert!(reopened
            .clear_failed_base_color(gray, &roughness.id, || true)
            .is_err());
        assert!(reopened
            .clear_failed_base_color(gray, &reservation.id, || false)
            .is_err());
        fs::write(dir.path().join(gray), &original_bytes).unwrap();
        assert!(reopened
            .clear_failed_base_color(gray, &reservation.id, || true)
            .is_err());
        fs::write(dir.path().join(gray), &source_bytes).unwrap();
        assert_eq!(load_metadata(&gray_sidecar).unwrap(), gray_roles);
        reopened
            .clear_failed_base_color(gray, &reservation.id, || true)
            .unwrap();
        assert_eq!(
            load_metadata(&gray_sidecar).unwrap(),
            vec![roughness.clone()]
        );
        assert_eq!(reopened.revision(), revision);
        assert!(Arc::ptr_eq(
            &reopened.texture_snapshots()[&roughness.id],
            &accepted
        ));
        assert_eq!(fs::read(dir.path().join(gray)).unwrap(), source_bytes);
        let (clean, diagnostics) = AssetStore::open_project(dir.path()).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(clean.texture(&roughness.id), Some(accepted.as_ref()));
    }

    #[test]
    fn project_sources_rebuild_with_their_sidecar_identity() {
        let root = tempfile::tempdir().unwrap();
        let folders = root.path().join("Assets/Props");
        fs::create_dir_all(&folders).unwrap();
        let source = folders.join("Triangle.obj");
        fs::write(&source, OBJ).unwrap();
        let (store, diagnostics) = AssetStore::open_project(root.path()).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let record = store.infos().next().unwrap().clone();
        assert_eq!(record.source, "Assets/Props/Triangle.obj");
        let mesh = store.mesh(&record.id).unwrap().clone();
        let metadata = fs::read(sidecar_path(&source)).unwrap();
        drop(store);

        fs::remove_file(root.path().join(super::super::REGISTRY)).unwrap();
        fs::remove_dir_all(root.path().join(".rot-cache")).unwrap();
        let (rebuilt, diagnostics) = AssetStore::open_project(root.path()).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(rebuilt.infos().next(), Some(&record));
        assert_eq!(rebuilt.mesh(&record.id), Some(&mesh));
        assert_eq!(fs::read(sidecar_path(&source)).unwrap(), metadata);

        // Rebuilding a derived catalog must not silently choose between copies.
        drop(rebuilt);
        let duplicate = folders.join("Copy.obj");
        fs::write(&duplicate, OBJ).unwrap();
        fs::write(sidecar_path(&duplicate), metadata).unwrap();
        fs::remove_file(root.path().join(super::super::REGISTRY)).unwrap();
        let (ambiguous, diagnostics) = AssetStore::open_project(root.path()).unwrap();
        assert_eq!(ambiguous.infos().len(), 0);
        assert_eq!(diagnostics.len(), 2);
        assert!(diagnostics
            .iter()
            .all(|line| line.contains("Duplicate sidecar asset ID")));
    }

    #[test]
    fn move_requires_both_files_and_preserves_the_accepted_mesh_identity() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("Assets");
        fs::create_dir(&folder).unwrap();
        let source = folder.join("Before.obj");
        let destination = folder.join("After.obj");
        fs::write(&source, OBJ).unwrap();
        let (mut store, _) = AssetStore::open_project(root.path()).unwrap();
        let record = store.infos().next().unwrap().clone();
        let snapshot = store.mesh_snapshots().remove(&record.id).unwrap();
        let paths = [PathBuf::from("Assets")].into_iter().collect();
        fs::rename(&source, &destination).unwrap();
        let pending = store.update_project_files(&paths, || true);
        assert!(pending
            .iter()
            .any(|message| message.contains("Move the asset's sidecar")));
        assert!(is_missing(&sidecar_path(&destination)).unwrap());
        assert_eq!(store.infos().len(), 1);
        fs::copy(sidecar_path(&source), sidecar_path(&destination)).unwrap();
        let collision = store.update_project_files(&paths, || true);
        assert!(
            collision
                .iter()
                .any(|message| message.contains("Duplicate sidecar asset ID")),
            "{collision:?}"
        );
        assert_eq!(store.asset_info(&record.id).unwrap().source, record.source);

        fs::remove_file(sidecar_path(&source)).unwrap();
        let diagnostics = store.update_project_files(&paths, || true);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(
            store.asset_info(&record.id).unwrap().source,
            "Assets/After.obj"
        );
        assert!(Arc::ptr_eq(&snapshot, &store.mesh_snapshots()[&record.id]));
        assert_eq!(
            AssetStore::open(root.path())
                .unwrap()
                .asset_info(&record.id)
                .unwrap()
                .source,
            "Assets/After.obj"
        );
    }

    #[test]
    fn migration_does_not_copy_an_id_claimed_by_another_sidecar() {
        let root = tempfile::tempdir().unwrap();
        let assets = root.path().join("Assets");
        fs::create_dir(&assets).unwrap();
        fs::write(assets.join("Original.obj"), OBJ).unwrap();
        fs::write(assets.join("Duplicate.obj"), OBJ).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let accepted = store.import("original", "Assets/Original.obj").unwrap();
        let duplicate = assets.join("Duplicate.obj.rotmeta");
        let metadata = Metadata {
            id: accepted.id.clone(),
            mesh_normal_policy: Some(MeshNormalPolicy::Flat),
            texture_role: None,
            sound_load_type: None,
            sound_encoding: SoundEncoding::PreserveSource,
            sound_beat: None,
            texture_max_size: None,
            texture_filter: TextureFilterMode::Smooth,
            texture_edges: TextureEdgeMode::Repeat,
            texture_compression: TextureCompression::Automatic,
            import_scale: None,
            lods: Vec::new(),
            retarget_from: Vec::new(),
            humanoid: BTreeMap::new(),
            labels: Vec::new(),
            address: String::new(),
        };
        write_metadata(&duplicate, None, &[metadata]).unwrap();
        let before = fs::read(root.path().join(REGISTRY)).unwrap();

        let (migrated, diagnostics) = AssetStore::open_project(root.path()).unwrap();
        assert!(!assets.join("Original.obj.rotmeta").exists());
        assert_eq!(migrated.asset_info(&accepted.id), Some(&accepted));
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), before);
        assert!(diagnostics
            .iter()
            .any(|line| line.contains("Duplicate sidecar asset ID")));

        fs::remove_file(duplicate).unwrap();
        fs::remove_file(assets.join("Duplicate.obj")).unwrap();
        let (migrated, diagnostics) = AssetStore::open_project(root.path()).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(
            load_metadata(&assets.join("Original.obj.rotmeta")).unwrap()[0].id,
            accepted.id
        );
        assert_eq!(migrated.asset_info(&accepted.id), Some(&accepted));
    }

    #[test]
    fn legacy_imports_keep_all_ids_when_migrated_moved_and_rebuilt() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let folder = root.join("Assets");
        fs::create_dir(&folder).unwrap();
        let obj = folder.join("Legacy.obj");
        fs::write(&obj, OBJ).unwrap();
        let model = root.join("Legacy.glb");
        fs::write(&model, crate::fixtures::animated_glb(Default::default())).unwrap();
        let mut old = AssetStore::open(root).unwrap();
        old.import_mesh("flat-id", "Assets/Legacy.obj", MeshNormalPolicy::Flat)
            .unwrap();
        old.import_mesh(
            "normals-id",
            "Assets/Legacy.obj",
            MeshNormalPolicy::AuthoredWhenComplete,
        )
        .unwrap();
        let accepted_model = old
            .import_glb_at(old.revision(), "animated-id", "Legacy.glb")
            .unwrap();
        drop(old);
        // A project that already has metadata for one interpretation can
        // acquire the remaining catalog IDs without replacing the first.
        let first = Metadata {
            id: "flat-id".into(),
            mesh_normal_policy: Some(MeshNormalPolicy::Flat),
            texture_role: None,
            sound_load_type: None,
            sound_encoding: SoundEncoding::PreserveSource,
            sound_beat: None,
            texture_max_size: None,
            texture_filter: TextureFilterMode::Smooth,
            texture_edges: TextureEdgeMode::Repeat,
            texture_compression: TextureCompression::Automatic,
            import_scale: None,
            lods: Vec::new(),
            retarget_from: Vec::new(),
            humanoid: BTreeMap::new(),
            labels: Vec::new(),
            address: String::new(),
        };
        write_metadata(&sidecar_path(&obj), None, std::slice::from_ref(&first)).unwrap();
        let before = fs::read(root.join(REGISTRY)).unwrap();
        let (mut migrated, diagnostics) = AssetStore::open_project(root).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(fs::read(root.join(REGISTRY)).unwrap(), before);
        let migrated_imports = load_metadata(&sidecar_path(&obj)).unwrap();
        assert_eq!(migrated_imports[0], first);
        assert_eq!(migrated_imports.len(), 2);
        assert_eq!(migrated_imports[1].id, "normals-id");
        assert_eq!(
            load_metadata(&sidecar_path(&model)).unwrap()[0].id,
            "animated-id"
        );

        let destination = folder.join("Moved.obj");
        let changed = [PathBuf::from("Assets")].into_iter().collect();
        fs::rename(sidecar_path(&obj), sidecar_path(&destination)).unwrap();
        let between = migrated.update_project_files(&changed, || true);
        assert!(between
            .iter()
            .any(|message| message.contains("Duplicate sidecar asset ID")));
        assert!(is_missing(&sidecar_path(&obj)).unwrap());
        fs::rename(&obj, &destination).unwrap();
        let moved_model = folder.join("Moved.glb");
        fs::rename(&model, &moved_model).unwrap();
        fs::rename(sidecar_path(&model), sidecar_path(&moved_model)).unwrap();
        let diagnostics = migrated.update_project_files(&changed, || true);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        for id in ["flat-id", "normals-id"] {
            assert_eq!(migrated.asset_info(id).unwrap().source, "Assets/Moved.obj");
        }
        let mut expected_model = accepted_model;
        expected_model.source = "Assets/Moved.glb".into();
        assert_eq!(migrated.model("animated-id"), Some(&expected_model));
        drop(migrated);

        fs::remove_file(root.join(REGISTRY)).unwrap();
        fs::remove_dir_all(root.join(".rot-cache")).unwrap();
        fs::remove_dir_all(root.join(".rot-models")).unwrap();
        let (rebuilt, diagnostics) = AssetStore::open_project(root).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(
            rebuilt.asset_info("flat-id").unwrap().mesh_normal_policy,
            Some(MeshNormalPolicy::Flat)
        );
        assert_eq!(
            rebuilt.asset_info("normals-id").unwrap().mesh_normal_policy,
            Some(MeshNormalPolicy::AuthoredWhenComplete)
        );
        assert_eq!(rebuilt.model("animated-id"), Some(&expected_model));
        for clip in expected_model.clips.values() {
            assert!(rebuilt.clip(&clip.id).is_some());
        }
    }

    #[test]
    fn file_discovery_uses_the_existing_image_sound_and_model_importers() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("Assets");
        fs::create_dir(&folder).unwrap();
        let mut encoder = png::Encoder::new(File::create(folder.join("pixel.png")).unwrap(), 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[10, 20, 30, 255])
            .unwrap();
        let mut wave = hound::WavWriter::create(
            folder.join("tone.wav"),
            hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        wave.write_sample(42_i16).unwrap();
        wave.finalize().unwrap();
        fs::write(
            folder.join("animated.glb"),
            crate::fixtures::animated_glb(Default::default()),
        )
        .unwrap();

        let (store, diagnostics) = AssetStore::open_project(root.path()).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let id = |name: &str| {
            load_metadata(&sidecar_path(&folder.join(name)))
                .unwrap()
                .remove(0)
                .id
        };
        assert!(store.texture(&id("pixel.png")).is_some());
        assert!(store.sound(&id("tone.wav")).is_some());
        assert_eq!(store.model(&id("animated.glb")).unwrap().clips.len(), 1);
    }

    #[test]
    fn invalid_managed_sources_keep_accepted_content_and_do_not_block_valid_files() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("Assets");
        fs::create_dir(&folder).unwrap();
        let bad = folder.join("bad.obj");
        fs::write(&bad, OBJ).unwrap();
        let (store, _) = AssetStore::open_project(root.path()).unwrap();
        let accepted = store.infos().next().unwrap().clone();
        let mesh = store.mesh(&accepted.id).unwrap().clone();
        drop(store);

        fs::write(&bad, "unreadable geometry").unwrap();
        fs::write(folder.join("good.obj"), OBJ).unwrap();
        let (store, diagnostics) = AssetStore::open_project(root.path()).unwrap();
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("Assets/bad.obj"));
        let invalid = store.infos().find(|asset| asset.id == accepted.id).unwrap();
        assert_eq!(invalid.status, AssetStatus::Invalid);
        assert_eq!(invalid.hash, accepted.hash);
        assert_eq!(store.mesh(&accepted.id), Some(&mesh));
        assert!(store
            .infos()
            .any(|asset| asset.status == AssetStatus::Ready));
    }
}
