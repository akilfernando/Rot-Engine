//! Bounded, project-local mesh, opaque texture and WAV import. Sources are authoritative; caches are disposable.
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

pub const MAX_SOURCE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_LUA_SOURCE_BYTES: usize = 1024 * 1024;
const MAX_LUA_RESOLVED_BYTES: usize = 64 * 1024 * 1024;
/// Wavefront OBJ admission limits.
pub const MAX_TRIANGLES: usize = 262_144;
pub const MAX_VERTICES: usize = MAX_TRIANGLES * 3;
const MAX_MESH_TRIANGLES: usize = 524_288;
const MAX_MESH_VERTICES: usize = MAX_MESH_TRIANGLES * 3;
const MAX_MODEL_ITEMS: usize = 1024;
pub const MAX_SKIN_JOINTS: usize = 256;
pub const MAX_RESOLVED_BYTES: usize = 256 * 1024 * 1024;
pub mod atlas;
mod audio;
pub mod audio_cook;
pub mod cook_cache;
pub mod music;
use audio::SOUND_CACHE_VERSION;
mod fbx;
pub mod fracture;
mod glb;
mod glb_catalog;
mod glb_lod;
#[cfg(test)]
mod glb_lod_tests;
mod glb_retarget;
#[cfg(test)]
mod glb_retarget_tests;
pub use glb_retarget::{retarget_clip, RetargetedClip};
pub mod humanoid;
#[cfg(test)]
mod humanoid_tests;
mod mutations;
pub mod picture_sequence;
mod probe_panorama;
mod project_files;
#[cfg(test)]
mod retarget_import_tests;
pub mod rig2d;
pub mod simplify;
#[cfg(test)]
mod simplify_tests;
pub mod sound_beat;
pub use audio::{
    decode_sound, decode_sound_source, decode_wav, inspect_sound, sound_extension, AudioClip,
    ResolvedSound, SoundDecoder, SoundEncoding, SoundImportSettings, SoundLoadType, SoundMetadata,
    SoundStream, MAX_SOUND_RESOLVED_BYTES, MAX_SOUND_SECONDS, MAX_SOUND_SOURCE_BYTES,
};
pub use glb::{
    ClipProperty, ClipTarget, ModelAlphaMode, ModelCamera, ModelClip, ModelInfo, ModelLight,
    ModelMaterial, ModelNode, ModelOrthographicCamera, ModelPerspectiveCamera, ModelSkin,
    MAX_CLIP_BYTES, MAX_GLB_SOURCE_BYTES, MAX_MODEL_CLIPS,
};
pub use glb_catalog::{model_resource_paths, self_contained_model_hash};
pub use glb_lod::{validate_lods, LodRatio, DEFAULT_LOD_RATIOS, MAX_MODEL_LODS};
pub use probe_panorama::ProbePanoramaSource;
pub use sound_beat::SoundBeat;
#[doc(hidden)]
pub mod fixtures;
#[cfg(test)]
mod import_scale_tests;
pub mod runtime_fields;
mod shapes;
#[cfg(test)]
mod shapes_tests;
pub use shapes::{valid_shape_name, MeshShape, MAX_MESH_SHAPES, MAX_SHAPE_NAME_BYTES};
mod terrain;
mod terrain_path;
mod texture;
#[cfg(test)]
mod texture_settings_tests;
pub mod visual_script;
pub use atlas::{
    AtlasMap, SpriteAtlas, ATLAS_PAGE_PREFIX, MAX_SPRITE_ATLAS_BYTES, SPRITE_ATLAS_EXTENSION,
};
pub use mutations::{
    AssetAdoption, AssetCompletion, AssetMutation, AssetOutcome, AssetRequest, AssetStateIdentity,
    PreparedAsset,
};
pub use project_files::{
    address_key, checked_address, AddressKind, AddressedAsset, ProjectAddresses, MAX_ADDRESS_BYTES,
};
pub use project_files::{
    label_key, normalize_labels, ImportEdit, ImportValue, PublishedImports, MAX_IMPORT_EDITS,
    MAX_LABELS, MAX_LABEL_BYTES,
};
pub use project_files::{
    project_move_recovery_name, publish_project_material, publish_project_prefab,
    verify_project_material, verify_project_material_sidecar, verify_project_prefab,
    verify_project_prefab_read_only, verify_project_prefab_sidecar, watched_project_source,
    MaterialFile, PrefabFile, ProjectFileIssue, MATERIAL_EXTENSION, MAX_PROJECT_SIDECAR_BYTES,
};
pub use project_files::{
    publish_project_animation_clip, publish_project_material_function,
    publish_project_physics_material, publish_project_sprite_atlas, publish_project_timeline_file,
    verify_project_animation_clip_sidecar, AnimationClipFile, MaterialFunctionFile,
    PhysicsMaterialFile, SpriteAtlasFile, TimelineFile, ANIMATION_CLIP_EXTENSION,
    MATERIAL_FUNCTION_EXTENSION, MAX_ANIMATION_CLIP_BYTES, MAX_MATERIAL_FUNCTION_BYTES,
    MAX_PHYSICS_MATERIAL_BYTES, MAX_TIMELINE_FILE_BYTES, PHYSICS_MATERIAL_EXTENSION,
    TIMELINE_FILE_EXTENSION,
};
pub use project_files::{publish_project_rig2d, read_project_rig2d};
pub use project_files::{
    ChosenSettings, FirstImports, ImportRefusal, ImportRules, NewSource, PlannedImports,
};
pub use terrain::{
    publish_project_terrain, read_project_image, read_project_terrain, terrain_sample_counts,
    ShapedTerrain, Terrain, TerrainBrush, TerrainBrushMode, TerrainErosion, TerrainJoin,
    TerrainNeighbor, TerrainNoise, TerrainPaintRules, TerrainPicture, TerrainProgress,
    TerrainShape, TerrainSide, TerrainStamp, MAX_TERRAIN_EROSION_PASSES, MAX_TERRAIN_SAMPLES,
    MAX_TERRAIN_STROKE, TERRAIN_EXTENT,
};
pub use terrain_path::{TerrainPath, MAX_TERRAIN_PATH};
pub use texture::cooked as cooked_texture;
pub use texture::{
    cooked::{texture_build_cost, TextureBuildCost, Uncompressed},
    TextureCompression, TextureEdgeMode, TextureFilterMode, TextureImportSettings, TextureSampling,
    TEXTURE_MAX_SIZES,
};
pub use texture::{
    decode_png, decode_png_with_role, decode_texture_source, display_rgba8, validate_texture,
    Texture, TextureFormat, TextureMip, TextureRole, TextureSourceFormat, MAX_TEXTURE_BYTES,
    MAX_TEXTURE_EDGE, MAX_TEXTURE_RESOLVED_BYTES, MAX_TEXTURE_SOURCE_BYTES,
};
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PACKAGED_MESH_BYTES: usize = MAX_CACHE_BYTES;
pub const PACKAGED_MESH_EXTENSION: &str = "rotmesh";
const MAX_REGISTRY_BYTES: usize = 8 * 1024 * 1024;
const REGISTRY: &str = ".rot-assets.json";
const CACHE_MAGIC: &[u8; 8] = b"RUSTMESH";
const PACKAGE_MESH_MAGIC: &[u8; 8] = b"ROTMESH\0";
// Standalone resources have no source file to match. The checksum covers the
// header and the complete geometry, and Build verifies the GLB generation.
const PACKAGE_SOURCE_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";
// magic, version, vertex/index counts, ASCII source SHA-256, binary SHA-256.
const CACHE_SEMANTIC_BYTES: usize = 8 + 4 + 4 + 4 + 64;
const CACHE_HEADER_BYTES: usize = CACHE_SEMANTIC_BYTES + 32;
/// In the vertex count of a binary mesh: it comes from a terrain.
const COOKED_TERRAIN: u32 = 1 << 26;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Complete UVs in the OBJ convention, one per vertex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texcoords: Option<Vec<[f32; 2]>>,
    /// Complete glTF-convention tangents `(tx, ty, tz, sign)`, one per vertex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tangents: Option<Vec<[f32; 4]>>,
    /// Per-vertex skin joint indices (`JOINTS_0`), one 4-tuple per vertex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_joints: Option<Vec<[u16; 4]>>,
    /// Per-vertex normalized skin joint weights (`WEIGHTS_0`), one 4-tuple per vertex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_weights: Option<Vec<[f32; 4]>>,
    /// Complete linear RGBA vertex colors in UNORM16. Absent colors are white.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<Vec<[u16; 4]>>,
    /// Blend shapes, in source order with names of their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<MeshShape>,
    /// Made from a `.terrain` file. A model may have the same layout, but only
    /// a terrain is drawn in steps, and its colors are shares of layers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terrain: bool,
}
impl Mesh {
    pub fn has_complete_uvs(&self) -> bool {
        self.texcoords
            .as_ref()
            .is_some_and(|uv| uv.len() == self.vertices.len())
    }
    pub fn has_complete_tangents(&self) -> bool {
        self.tangents
            .as_ref()
            .is_some_and(|t| t.len() == self.vertices.len())
    }
    pub fn has_complete_skinning(&self) -> bool {
        self.skin_joints
            .as_ref()
            .is_some_and(|j| j.len() == self.vertices.len())
            && self
                .skin_weights
                .as_ref()
                .is_some_and(|w| w.len() == self.vertices.len())
    }
    /// Logical payload only, excluding container/Arc overhead and retained snapshots.
    pub fn payload_bytes(&self) -> usize {
        self.vertices.len() * 24
            + self.indices.len() * 4
            + self.texcoords.as_ref().map_or(0, |uv| uv.len() * 8)
            + self.tangents.as_ref().map_or(0, |t| t.len() * 16)
            + self.skin_joints.as_ref().map_or(0, |j| j.len() * 8)
            + self.skin_weights.as_ref().map_or(0, |w| w.len() * 16)
            + self.colors.as_ref().map_or(0, |colors| colors.len() * 8)
            + self
                .shapes
                .iter()
                .map(MeshShape::payload_bytes)
                .sum::<usize>()
    }
    pub fn uv_diagnostic(&self) -> Option<&'static str> {
        (!self.has_complete_uvs())
            .then_some("UVs missing/incomplete; textured materials require a complete UV set")
    }
}

/// Compute per-vertex orthonormal tangent + bitangent handedness matching the
/// renderer's V-flipped UV convention (`v' = 1 - v`).
pub fn compute_mesh_tangents(
    vertices: &[Vertex],
    indices: &[u32],
    texcoords: &[[f32; 2]],
) -> Vec<[f32; 4]> {
    let mut tan = vec![[0.0_f64; 3]; vertices.len()];
    let mut bitan = vec![[0.0_f64; 3]; vertices.len()];
    for &[i0, i1, i2] in indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (i0 as usize, i1 as usize, i2 as usize);
        if i0 >= vertices.len()
            || i1 >= vertices.len()
            || i2 >= vertices.len()
            || i0 >= texcoords.len()
            || i1 >= texcoords.len()
            || i2 >= texcoords.len()
        {
            continue;
        }
        let p0 = vertices[i0].position;
        let p1 = vertices[i1].position;
        let p2 = vertices[i2].position;
        let uv0 = texcoords[i0];
        let uv1 = texcoords[i1];
        let uv2 = texcoords[i2];
        let e1 = [
            f64::from(p1[0] - p0[0]),
            f64::from(p1[1] - p0[1]),
            f64::from(p1[2] - p0[2]),
        ];
        let e2 = [
            f64::from(p2[0] - p0[0]),
            f64::from(p2[1] - p0[1]),
            f64::from(p2[2] - p0[2]),
        ];
        let du1 = f64::from(uv1[0] - uv0[0]);
        let dv1 = f64::from(uv1[1] - uv0[1]);
        let du2 = f64::from(uv2[0] - uv0[0]);
        let dv2 = f64::from(uv2[1] - uv0[1]);
        let det = du1 * dv2 - du2 * dv1;
        if det.abs() <= 1e-12 || !det.is_finite() {
            continue;
        }
        let inv = 1.0 / det;
        let tx = (e1[0] * dv2 - e2[0] * dv1) * inv;
        let ty = (e1[1] * dv2 - e2[1] * dv1) * inv;
        let tz = (e1[2] * dv2 - e2[2] * dv1) * inv;
        let bx = (e2[0] * du1 - e1[0] * du2) * inv;
        let by = (e2[1] * du1 - e1[1] * du2) * inv;
        let bz = (e2[2] * du1 - e1[2] * du2) * inv;
        for idx in [i0, i1, i2] {
            tan[idx][0] += tx;
            tan[idx][1] += ty;
            tan[idx][2] += tz;
            bitan[idx][0] += bx;
            bitan[idx][1] += by;
            bitan[idx][2] += bz;
        }
    }
    vertices
        .iter()
        .enumerate()
        .map(|(i, vertex)| {
            let n = vertex.normal.map(f64::from);
            let t = tan[i];
            let ndott = n[0] * t[0] + n[1] * t[1] + n[2] * t[2];
            let mut ortho = [
                t[0] - n[0] * ndott,
                t[1] - n[1] * ndott,
                t[2] - n[2] * ndott,
            ];
            let len_sq = ortho[0] * ortho[0] + ortho[1] * ortho[1] + ortho[2] * ortho[2];
            if len_sq <= 1e-12 || !len_sq.is_finite() {
                let axis = if n[1].abs() < 0.99 {
                    [0.0, 1.0, 0.0]
                } else {
                    [1.0, 0.0, 0.0]
                };
                ortho = [
                    n[1] * axis[2] - n[2] * axis[1],
                    n[2] * axis[0] - n[0] * axis[2],
                    n[0] * axis[1] - n[1] * axis[0],
                ];
            }
            let norm = (ortho[0] * ortho[0] + ortho[1] * ortho[1] + ortho[2] * ortho[2]).sqrt();
            let unit = if norm > 1e-12 && norm.is_finite() {
                [ortho[0] / norm, ortho[1] / norm, ortho[2] / norm]
            } else {
                [1.0, 0.0, 0.0]
            };
            let cross = [
                n[1] * unit[2] - n[2] * unit[1],
                n[2] * unit[0] - n[0] * unit[2],
                n[0] * unit[1] - n[1] * unit[0],
            ];
            let b = bitan[i];
            let hand = cross[0] * b[0] + cross[1] * b[1] + cross[2] * b[2];
            let sign = if hand < 0.0 { -1.0 } else { 1.0 };
            [unit[0] as f32, unit[1] as f32, unit[2] as f32, sign]
        })
        .collect()
}

fn checked_payload_bytes(current: usize, additional: usize, limit: usize) -> Option<usize> {
    current
        .checked_add(additional)
        .filter(|&total| total <= limit)
}

/// Immutable interpretation selected when a mesh asset identity is imported.
/// Import another identity and use undoable mesh assignment to change appearance.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum MeshNormalPolicy {
    Flat,
    AuthoredWhenComplete,
}
impl MeshNormalPolicy {
    fn cache_version(self) -> u32 {
        match self {
            Self::Flat => 3,
            Self::AuthoredWhenComplete => 4,
        }
    }
}

/// A model's Import Scale: every position, node offset, bind pose and
/// animated translation is multiplied by it at import. 1 is not stored.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ImportScale(pub f32);
impl PartialEq for ImportScale {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}
impl Eq for ImportScale {}
impl ImportScale {
    pub const RANGE: std::ops::RangeInclusive<f32> = 0.0001..=10_000.0;

    pub fn validate(self) -> Result<(), AssetError> {
        if self.0.is_finite() && Self::RANGE.contains(&self.0) {
            Ok(())
        } else {
            Err(error("Import Scale must be a number from 0.0001 to 10000."))
        }
    }

    /// `None` for a scale of 1, so a default scale writes nothing.
    pub fn stored(scale: f32) -> Option<Self> {
        (scale != 1.0).then_some(Self(scale))
    }

    pub fn factor(scale: Option<Self>) -> f32 {
        scale.map_or(1.0, |scale| scale.0)
    }
}

/// Multiply every vertex position by `scale`. Normals and tangents keep
/// their directions under a uniform scale.
pub(crate) fn scale_mesh(mesh: &mut Mesh, scale: Option<ImportScale>) {
    let factor = ImportScale::factor(scale);
    if factor != 1.0 {
        for vertex in &mut mesh.vertices {
            vertex.position = vertex.position.map(|value| value * factor);
        }
        for delta in mesh.shapes.iter_mut().flat_map(|s| &mut s.positions) {
            *delta = delta.map(|value| value * factor);
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Mesh,
    Texture,
    Sound,
    Script,
}
impl AssetKind {
    fn from_source(source: &str) -> Result<Self, AssetError> {
        if source.ends_with(".obj")
            || source.ends_with(".terrain")
            || source.ends_with(rig2d::RIG2D_EXTENSION)
        {
            Ok(Self::Mesh)
        } else if TextureSourceFormat::from_path(Path::new(source)).is_some() {
            Ok(Self::Texture)
        } else if sound_extension(source).is_some() {
            Ok(Self::Sound)
        } else if source.ends_with(".lua") || visual_script::is_visual_script(source) {
            Ok(Self::Script)
        } else {
            Err(error(
                "source must use a supported .obj, .terrain, .rig2d, .png, .jpg, .jpeg, .tga, .hdr, .wav, .ogg, .mp3, .flac, .lua or .vscript extension",
            ))
        }
    }
    fn source_limit_name(self) -> &'static str {
        match self {
            Self::Mesh => "MAX_SOURCE_BYTES",
            Self::Texture => "MAX_TEXTURE_SOURCE_BYTES",
            Self::Sound => "MAX_SOUND_SOURCE_BYTES",
            Self::Script => "MAX_LUA_SOURCE_BYTES",
        }
    }
    fn source_limit(self, source: &str) -> usize {
        match self {
            Self::Mesh => MAX_SOURCE_BYTES,
            Self::Texture => TextureSourceFormat::from_path(Path::new(source))
                .map_or(MAX_TEXTURE_SOURCE_BYTES, TextureSourceFormat::source_limit),
            Self::Sound => MAX_SOUND_SOURCE_BYTES,
            Self::Script => MAX_LUA_SOURCE_BYTES,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AssetStatus {
    Ready,
    Missing,
    Invalid,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssetInfo {
    pub kind: AssetKind,
    pub mesh_normal_policy: Option<MeshNormalPolicy>,
    pub texture_role: Option<TextureRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_load_type: Option<SoundLoadType>,
    #[serde(default, skip_serializing_if = "SoundEncoding::is_preserve")]
    pub sound_encoding: SoundEncoding,
    /// The sound's tempo, beats in a bar and first beat, when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_beat: Option<SoundBeat>,
    #[serde(default, skip_serializing_if = "TextureImportSettings::is_default")]
    pub texture_settings: TextureImportSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_scale: Option<ImportScale>,
    pub id: String,
    pub source: String,
    pub hash: Option<String>,
    pub status: AssetStatus,
    pub diagnostic: Option<String>,
}
impl AssetInfo {
    /// Maximum source bytes allowed for this import's format.
    pub fn source_byte_limit(&self) -> usize {
        self.kind.source_limit(&self.source)
    }

    pub fn sound_settings(&self) -> SoundImportSettings {
        SoundImportSettings {
            load_type: self.sound_load_type,
            encoding: self.sound_encoding,
            beat: self.sound_beat,
        }
    }
}

#[derive(Debug)]
pub struct AssetError(pub String);
impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for AssetError {}
impl From<std::io::Error> for AssetError {
    fn from(value: std::io::Error) -> Self {
        Self(value.to_string())
    }
}
impl From<serde_json::Error> for AssetError {
    fn from(value: serde_json::Error) -> Self {
        Self(value.to_string())
    }
}
fn error(message: impl Into<String>) -> AssetError {
    AssetError(message.into())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    kind: AssetKind,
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
    #[serde(default, skip_serializing_if = "TextureImportSettings::is_default")]
    texture_settings: TextureImportSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    import_scale: Option<ImportScale>,
    source: String,
    hash: Option<String>,
}
impl Record {
    fn sound_settings(&self) -> SoundImportSettings {
        SoundImportSettings {
            load_type: self.sound_load_type,
            encoding: self.sound_encoding,
            beat: self.sound_beat,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    format: String,
    version: u32,
    revision: u64,
    assets: BTreeMap<String, Record>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    models: BTreeMap<String, ModelInfo>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            format: "rot-assets".into(),
            version: 4,
            revision: 0,
            assets: BTreeMap::new(),
            models: BTreeMap::new(),
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CachedMesh {
    format: String,
    version: u32,
    source_hash: String,
    mesh_hash: String,
    mesh: LegacyMesh,
}

// Decode historical representations strictly; new fields under old labels are errors.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyMesh {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyRecord {
    source: String,
    hash: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyRegistry {
    format: String,
    version: u32,
    revision: u64,
    assets: BTreeMap<String, LegacyRecord>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Version2Record {
    kind: AssetKind,
    source: String,
    hash: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Version2Registry {
    format: String,
    version: u32,
    revision: u64,
    assets: BTreeMap<String, Version2Record>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Version3Record {
    kind: AssetKind,
    #[serde(default)]
    mesh_normal_policy: Option<MeshNormalPolicy>,
    source: String,
    hash: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Version3Registry {
    format: String,
    version: u32,
    revision: u64,
    assets: BTreeMap<String, Version3Record>,
}
fn parse_registry(bytes: &[u8]) -> Result<Registry, AssetError> {
    let value: serde_json::Value = serde_json::from_slice(bytes)?;
    let version = value.get("version").and_then(serde_json::Value::as_u64);
    if !matches!(version, Some(5..=7)) && value.get("models").is_some() {
        return Err(error("models require asset catalog version 5 through 7"));
    }
    if version != Some(7)
        && value
            .get("models")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|models| models.values().any(|model| model.get("clips").is_some()))
    {
        return Err(error(
            "model animation clips require asset catalog version 7",
        ));
    }
    if let Some(assets) = value.get("assets").and_then(serde_json::Value::as_object) {
        for record in assets.values() {
            if record.get("kind").and_then(serde_json::Value::as_str) == Some("sound") {
                if !matches!(version, Some(6 | 7)) {
                    return Err(error("sound assets require asset catalog version 6 or 7"));
                }
                if record.get("mesh_normal_policy").is_some()
                    || record.get("texture_role").is_some()
                {
                    return Err(error("sound assets omit render interpretation fields"));
                }
            }
            if matches!(version, Some(1..=3)) && record.get("texture_role").is_some() {
                return Err(error("texture_role requires asset catalog version 4"));
            }
            if record.get("kind").and_then(serde_json::Value::as_str) == Some("texture")
                && record.get("mesh_normal_policy").is_some()
            {
                return Err(error("texture assets must omit mesh_normal_policy"));
            }
            if record.get("kind").and_then(serde_json::Value::as_str) == Some("mesh")
                && record.get("texture_role").is_some()
            {
                return Err(error("mesh assets must omit texture_role"));
            }
        }
    }
    if value.get("version").and_then(serde_json::Value::as_u64) == Some(1) {
        let old: LegacyRegistry = serde_json::from_slice(bytes)?;
        Ok(Registry {
            format: old.format,
            version: old.version,
            revision: old.revision,
            models: BTreeMap::new(),
            assets: old
                .assets
                .into_iter()
                .map(|(id, r)| {
                    (
                        id,
                        Record {
                            kind: AssetKind::Mesh,
                            mesh_normal_policy: Some(MeshNormalPolicy::Flat),
                            texture_role: None,
                            sound_load_type: None,
                            sound_encoding: SoundEncoding::PreserveSource,
                            sound_beat: None,
                            texture_settings: TextureImportSettings::default(),
                            import_scale: None,
                            source: r.source,
                            hash: r.hash,
                        },
                    )
                })
                .collect(),
        })
    } else if value.get("version").and_then(serde_json::Value::as_u64) == Some(2) {
        let old: Version2Registry = serde_json::from_slice(bytes)?;
        Ok(Registry {
            format: old.format,
            version: old.version,
            revision: old.revision,
            models: BTreeMap::new(),
            assets: old
                .assets
                .into_iter()
                .map(|(id, r)| {
                    (
                        id,
                        Record {
                            mesh_normal_policy: (r.kind == AssetKind::Mesh)
                                .then_some(MeshNormalPolicy::Flat),
                            texture_role: (r.kind == AssetKind::Texture)
                                .then_some(TextureRole::BaseColor),
                            kind: r.kind,
                            sound_load_type: None,
                            sound_encoding: SoundEncoding::PreserveSource,
                            sound_beat: None,
                            texture_settings: TextureImportSettings::default(),
                            import_scale: None,
                            source: r.source,
                            hash: r.hash,
                        },
                    )
                })
                .collect(),
        })
    } else if version == Some(3) {
        let old: Version3Registry = serde_json::from_slice(bytes)?;
        Ok(Registry {
            format: old.format,
            version: old.version,
            revision: old.revision,
            models: BTreeMap::new(),
            assets: old
                .assets
                .into_iter()
                .map(|(id, r)| {
                    (
                        id,
                        Record {
                            kind: r.kind,
                            mesh_normal_policy: r.mesh_normal_policy,
                            texture_role: (r.kind == AssetKind::Texture)
                                .then_some(TextureRole::BaseColor),
                            sound_load_type: None,
                            sound_encoding: SoundEncoding::PreserveSource,
                            sound_beat: None,
                            texture_settings: TextureImportSettings::default(),
                            import_scale: None,
                            source: r.source,
                            hash: r.hash,
                        },
                    )
                })
                .collect(),
        })
    } else {
        Ok(serde_json::from_slice(bytes)?)
    }
}
#[derive(Debug, PartialEq)]
enum Payload {
    Mesh(Mesh),
    Texture(Texture),
    Sound(ResolvedSound),
    Script(String),
}

/// A bounded in-memory last-good mesh, texture and sound catalog. Every mutation checks both the
/// expected revision and complete on-disk catalog baseline under an advisory lock.
#[derive(Debug)]
pub struct AssetStore {
    identity: AssetStateIdentity,
    root: PathBuf,
    registry: Registry,
    baseline: Option<Vec<u8>>,
    meshes: BTreeMap<String, Arc<Mesh>>,
    textures: BTreeMap<String, Arc<Texture>>,
    sounds: BTreeMap<String, Arc<ResolvedSound>>,
    scripts: BTreeMap<String, Arc<str>>,
    /// Encoded `rot-clip` payloads of accepted model generations.
    clips: BTreeMap<String, Arc<Vec<u8>>>,
    infos: BTreeMap<String, Arc<AssetInfo>>,
}

/// Accepted assets for a Play worker. Payloads are shared with the editor.
pub struct PlayAssetSnapshot(AssetStore);

impl AsRef<AssetStore> for PlayAssetSnapshot {
    fn as_ref(&self) -> &AssetStore {
        &self.0
    }
}

/// Read-only export authority for the selected, accepted asset sources. Capture
/// is filesystem-free; workers read only matching source bytes and never open
/// an AssetStore, acquire a project lock, rebuild caches or accept source edits.
#[derive(Clone, Debug)]
pub struct ExportSnapshot {
    root: PathBuf,
    baseline: Option<Vec<u8>>,
    revision: u64,
    sources: BTreeMap<String, ExportSource>,
    models: BTreeMap<String, ModelInfo>,
    /// Accepted `rot-clip` payloads captured in memory with the snapshot.
    clips: BTreeMap<String, Arc<Vec<u8>>>,
}

#[derive(Clone, Debug)]
struct ExportSource {
    kind: AssetKind,
    mesh_normal_policy: Option<MeshNormalPolicy>,
    texture_role: Option<TextureRole>,
    texture: Option<Arc<Texture>>,
    source: String,
    hash: String,
    model_id: Option<String>,
    streamed_sound: bool,
    sound_metadata: Option<SoundMetadata>,
    sound_settings: SoundImportSettings,
    texture_settings: TextureImportSettings,
    import_scale: Option<ImportScale>,
}

/// Verified package input. Streamed sound bytes stay on disk during export.
pub enum ExportPayload {
    Bytes(Vec<u8>),
    StreamedSound {
        file: File,
        pin: ResourcePin,
    },
    CookedSound {
        bytes: Vec<u8>,
        pin: audio_cook::CookedSoundPin,
        streaming: bool,
    },
}

impl ExportPayload {
    pub fn is_cooked_texture(&self) -> bool {
        matches!(self, Self::Bytes(bytes) if cooked_texture::has_magic(bytes))
    }

    pub fn write_to(self, path: &Path) -> Result<(), AssetError> {
        self.write_into(File::create(path)?)
    }

    /// Stream to a file the caller already holds, preserving the source
    /// digest check without opening an output name a second time.
    pub fn write_into(self, mut output: impl std::io::Write) -> Result<(), AssetError> {
        match self {
            Self::Bytes(bytes) | Self::CookedSound { bytes, .. } => Ok(output.write_all(&bytes)?),
            Self::StreamedSound { mut file, pin } => {
                let actual = audio::copy_sound_source(&mut file, output)?;
                if actual != pin.source_sha256 {
                    return Err(error("Streamed sound changed during export"));
                }
                Ok(())
            }
        }
    }
}

/// A verified source payload plus its immutable render interpretation.
/// Use ids as BTreeMap keys to hash the same closure in the editor and package.
#[derive(Clone, Copy)]
pub struct ResourcePin {
    source_sha256: [u8; 32],
    interpretation: u8,
    /// Scripts can read a sound's beat, so it is part of the identity.
    beat: Option<SoundBeat>,
}

impl ResourcePin {
    pub fn sound(bytes: &[u8]) -> Self {
        Self::sound_from_hash(Sha256::digest(bytes).into())
    }

    fn sound_from_hash(source_sha256: [u8; 32]) -> Self {
        Self {
            source_sha256,
            interpretation: 5,
            beat: None,
        }
    }

    pub fn sound_file(file: &mut File) -> Result<Self, AssetError> {
        file.rewind()?;
        Ok(Self {
            source_sha256: audio::copy_sound_source(file, std::io::sink())?,
            interpretation: 5,
            beat: None,
        })
    }

    /// This sound with the beat its import settings give it.
    pub fn with_beat(self, beat: Option<SoundBeat>) -> Self {
        Self { beat, ..self }
    }

    pub fn source_sha256(self) -> [u8; 32] {
        self.source_sha256
    }

    fn source_hash(self) -> String {
        hex_hash(self.source_sha256)
    }

    pub fn clip(bytes: &[u8]) -> Self {
        Self {
            source_sha256: Sha256::digest(bytes).into(),
            interpretation: 6,
            beat: None,
        }
    }

    pub fn mesh(bytes: &[u8], policy: MeshNormalPolicy) -> Self {
        Self::mesh_from_hash(Sha256::digest(bytes).into(), policy)
    }

    fn mesh_from_hash(source_sha256: [u8; 32], policy: MeshNormalPolicy) -> Self {
        let interpretation = match policy {
            MeshNormalPolicy::Flat => 1,
            MeshNormalPolicy::AuthoredWhenComplete => 2,
        };
        Self {
            source_sha256,
            interpretation,
            beat: None,
        }
    }

    pub fn texture(bytes: &[u8], role: TextureRole) -> Self {
        Self::texture_from_hash(Sha256::digest(bytes).into(), role)
    }

    fn texture_from_hash(source_sha256: [u8; 32], role: TextureRole) -> Self {
        let interpretation = match role {
            TextureRole::BaseColor => 3,
            TextureRole::Roughness => 4,
            TextureRole::Metallic => 7,
            TextureRole::Normal => 8,
            TextureRole::Emissive => 9,
            TextureRole::Occlusion => 10,
            TextureRole::Data => 11,
        };
        Self {
            source_sha256,
            interpretation,
            beat: None,
        }
    }
}

pub fn resource_identity(resources: &BTreeMap<String, ResourcePin>) -> String {
    let mut digest = Sha256::new();
    digest.update(b"rot-resource-closure-v1");
    for (id, resource) in resources {
        digest.update((id.len() as u64).to_be_bytes());
        digest.update(id.as_bytes());
        digest.update([resource.interpretation]);
        digest.update(resource.source_sha256);
        if let Some(beat) = &resource.beat {
            digest.update(b"beat");
            digest.update(beat.tempo.to_be_bytes());
            digest.update(beat.beats_in_bar.to_be_bytes());
            digest.update(beat.first_beat.to_be_bytes());
        }
    }
    format!("{:x}", digest.finalize())
}

pub fn empty_resource_identity() -> String {
    resource_identity(&BTreeMap::new())
}

impl ExportSnapshot {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Metadata-only dependency identities; does not inspect the filesystem.
    pub fn source_ids(&self) -> impl Iterator<Item = &str> {
        self.sources.keys().map(String::as_str)
    }

    /// Selected accepted animation clip payloads by clip resource ID.
    pub fn clips(&self) -> &BTreeMap<String, Arc<Vec<u8>>> {
        &self.clips
    }

    /// Kind of a selected accepted resource.
    pub fn kind(&self, id: &str) -> Option<AssetKind> {
        self.sources.get(id).map(|source| source.kind)
    }

    /// The beat a sound's import settings give it.
    pub fn sound_beat(&self, id: &str) -> Option<SoundBeat> {
        self.sources.get(id)?.sound_settings.beat
    }

    pub fn sound_package_extension(&self, id: &str) -> Option<&str> {
        let source = self.sources.get(id)?;
        sound_extension(&source.source)
    }

    pub fn script_path(&self, id: &str) -> Option<&str> {
        let source = self.sources.get(id)?;
        (source.kind == AssetKind::Script).then_some(source.source.as_str())
    }

    /// Frozen interpretation of an accepted mesh; textures/unknown IDs return None.
    pub fn mesh_normal_policy(&self, id: &str) -> Option<MeshNormalPolicy> {
        self.sources
            .get(id)
            .and_then(|source| source.mesh_normal_policy)
    }

    /// Mesh extension for `read_verified_payloads`. Builds instead use
    /// `read_verified_build_payloads` to cook all mesh resources.
    pub fn mesh_package_extension(&self, id: &str) -> Option<&'static str> {
        let source = self.sources.get(id)?;
        source.mesh_normal_policy?;
        Some(if source.model_id.is_some() {
            PACKAGED_MESH_EXTENSION
        } else {
            "obj"
        })
    }

    pub fn texture_package_extension(&self, id: &str) -> Option<&'static str> {
        let source = self.sources.get(id)?;
        source.texture_role?;
        if source.model_id.is_some() {
            Some("png")
        } else {
            Some(TextureSourceFormat::from_path(Path::new(&source.source))?.extension())
        }
    }

    /// Frozen interpretation of an accepted texture; meshes/unknown IDs return None.
    pub fn texture_role(&self, id: &str) -> Option<TextureRole> {
        self.sources.get(id).and_then(|source| source.texture_role)
    }

    /// A texture's Max Size, Filter and Edges; `None` for other kinds.
    pub fn texture_settings(&self, id: &str) -> Option<TextureImportSettings> {
        self.sources
            .get(id)
            .filter(|source| source.texture_role.is_some())
            .map(|source| source.texture_settings)
    }

    /// Verify the accepted closure before pinning payload and interpretation.
    pub fn resource_identity(&self) -> Result<String, AssetError> {
        self.resource_identity_with_scripts(|_, _| {})
    }

    /// Visit verified Lua sources while hashing the whole closure once.
    pub fn resource_identity_with_scripts(
        &self,
        mut script: impl FnMut(&str, String),
    ) -> Result<String, AssetError> {
        let mut resources = BTreeMap::new();
        self.read_verified_payloads(|id, payload| {
            let bytes = match payload {
                ExportPayload::Bytes(bytes) => bytes,
                ExportPayload::CookedSound { .. } => unreachable!("raw export cannot cook"),
                ExportPayload::StreamedSound { pin, .. } => {
                    resources.insert(id.to_owned(), pin);
                    return Ok(());
                }
            };
            let pin = if let Some(policy) = self.mesh_normal_policy(id) {
                ResourcePin::mesh(&bytes, policy)
            } else if let Some(role) = self.texture_role(id) {
                ResourcePin::texture(&bytes, role)
            } else if self.kind(id) == Some(AssetKind::Sound) {
                ResourcePin::sound(&bytes).with_beat(self.sound_beat(id))
            } else if self.kind(id) == Some(AssetKind::Script) {
                let pin = ResourcePin {
                    source_sha256: Sha256::digest(&bytes).into(),
                    interpretation: 7,
                    beat: None,
                };
                let path = self.script_path(id).expect("verified script path");
                script(id, visual_script::script_text(path, &bytes)?);
                pin
            } else {
                return Err(error(format!(
                    "resource {id:?} has no accepted interpretation"
                )));
            };
            resources.insert(id.to_owned(), pin);
            Ok(())
        })?;
        for (id, bytes) in &self.clips {
            resources.insert(id.clone(), ResourcePin::clip(bytes));
        }
        if resources.len() != self.sources.len() + self.clips.len() {
            return Err(error("accepted resource closure incomplete"));
        }
        Ok(resource_identity(&resources))
    }

    /// Read accepted sources using the per-kind source-byte bounds. Catalog
    /// equality is checked before and after reading against the editor's exact
    /// accepted baseline. Source hashes preserve that same accepted-content
    /// boundary without parsing the already validated content again. Like the shared
    /// file/path policy, this is not a hostile same-user filesystem race sandbox.
    pub fn read_sources(&self) -> Result<BTreeMap<String, Vec<u8>>, AssetError> {
        let mut sources = BTreeMap::new();
        self.read_verified_sources(|id, bytes| {
            sources.insert(id.into(), bytes);
            Ok(())
        })?;
        Ok(sources)
    }

    /// Verify one bounded source at a time. The owned buffer avoids copying when
    /// collecting through read_sources; streaming consumers can drop it after
    /// writing disposable staging. A callback or final catalog-check failure
    /// invalidates the whole traversal: publish nothing until this returns Ok.
    pub fn read_verified_sources(
        &self,
        mut visit: impl FnMut(&str, Vec<u8>) -> Result<(), AssetError>,
    ) -> Result<(), AssetError> {
        self.read_verified_payloads(|id, payload| {
            let bytes = match payload {
                ExportPayload::Bytes(bytes) => bytes,
                ExportPayload::CookedSound { .. } => unreachable!("raw export cannot cook"),
                ExportPayload::StreamedSound { file, pin } => {
                    let bytes = read_bounded_sound(file)?;
                    if ResourcePin::sound(&bytes).source_sha256 != pin.source_sha256 {
                        return Err(error("Streamed sound changed during export"));
                    }
                    bytes
                }
            };
            visit(id, bytes)
        })
    }

    pub fn read_verified_payloads(
        &self,
        visit: impl FnMut(&str, ExportPayload) -> Result<(), AssetError>,
    ) -> Result<(), AssetError> {
        self.read_verified_payloads_inner(None, visit)
    }

    /// Build traverses the same pinned closure and cooks eligible meshes and textures.
    /// Cache lookups occur only after verification of the selected source bytes.
    pub fn read_verified_build_payloads(
        &self,
        cache: &cook_cache::CookCache<'_>,
        visit: impl FnMut(&str, ExportPayload) -> Result<(), AssetError>,
    ) -> Result<(), AssetError> {
        self.read_verified_payloads_inner(Some(cache), visit)
    }

    fn read_verified_payloads_inner(
        &self,
        cook: Option<&cook_cache::CookCache<'_>>,
        mut visit: impl FnMut(&str, ExportPayload) -> Result<(), AssetError>,
    ) -> Result<(), AssetError> {
        use cook_cache::Artifact::Mesh as MeshArtifact;
        self.check_baseline()?;
        if cook.is_some() {
            self.check_sound_settings()?;
        }
        for (id, source) in &self.sources {
            if source.model_id.is_some() {
                continue;
            }
            let changed = || {
                error(format!(
                "asset {id:?} ({}) source changed since its accepted content; Refresh the asset and retry export", source.source,
            ))
            };
            let cooked_sound = cook
                .zip(source.sound_metadata)
                .filter(|_| !source.sound_settings.encoding.is_preserve());
            let payload = if let Some((cache, metadata)) = cooked_sound {
                let mut file = open_source_sound(&self.root, &source.source)?;
                let raw = ResourcePin::sound_file(&mut file)?;
                if raw.source_hash() != source.hash {
                    return Err(changed());
                }
                let (bytes, pin) =
                    audio_cook::cook(cache, file, raw, metadata, source.sound_settings.encoding)?;
                ExportPayload::CookedSound {
                    bytes,
                    pin,
                    streaming: source.streamed_sound,
                }
            } else if source.streamed_sound {
                let mut file = open_source_sound(&self.root, &source.source)?;
                let pin = ResourcePin::sound_file(&mut file)?;
                if pin.source_hash() != source.hash {
                    return Err(changed());
                }
                ExportPayload::StreamedSound { file, pin }
            } else {
                let bytes = read_source_bytes(&self.root, &source.source, source.kind)?;
                if digest(&bytes) != source.hash {
                    return Err(changed());
                }
                let bytes = if let (Some(cache), Some(policy)) = (cook, source.mesh_normal_policy) {
                    let mut digest = Sha256::new();
                    digest.update(b"rot-cooked-obj-v2");
                    cook_cache::field(&mut digest, source.hash.as_bytes());
                    digest.update(policy.cache_version().to_le_bytes());
                    if let Some(scale) = source.import_scale {
                        digest.update(b"import-scale");
                        digest.update(scale.0.to_bits().to_le_bytes());
                    }
                    let key = digest.finalize().into();
                    match cache.read(MeshArtifact, key, MAX_PACKAGED_MESH_BYTES) {
                        Some(cooked) => cooked,
                        None => {
                            let mut mesh = parse_mesh_source(&source.source, &bytes, policy)?;
                            scale_mesh(&mut mesh, source.import_scale);
                            let cooked = encode_binary_mesh(
                                PACKAGE_MESH_MAGIC,
                                &source.hash,
                                policy.cache_version(),
                                &mesh,
                            )?;
                            cache.write(MeshArtifact, key, &cooked);
                            cooked
                        }
                    }
                } else if let Some((cache, texture)) = cook.zip(source.texture.as_deref()) {
                    let compress =
                        source.texture_settings.compression == TextureCompression::Automatic;
                    if let Some(format) = compress
                        .then(|| cooked_texture::select_format(texture))
                        .flatten()
                    {
                        let pin = Sha256::digest(&bytes).into();
                        let generation = source.hash.as_bytes();
                        match cooked_texture::cached(
                            cache,
                            texture,
                            format,
                            generation,
                            None,
                            Some(pin),
                        ) {
                            Some(cooked) => cooked,
                            None => {
                                cooked_texture::cook(cache, texture, format, generation, None, pin)?
                            }
                        }
                    } else {
                        bytes
                    }
                } else {
                    bytes
                };
                ExportPayload::Bytes(bytes)
            };
            visit(id, payload)?;
        }
        for (model_id, info) in &self.models {
            let bytes = glb_catalog::verified_generation(&self.root, info)?;
            let model_identity = if cook.is_some() {
                Some(Sha256::digest(serde_json::to_vec(info)?))
            } else {
                None
            };
            let mut pending = BTreeMap::new();
            for (id, source) in &self.sources {
                if source.model_id.as_ref() != Some(model_id) {
                    continue;
                }
                let key = model_identity.as_ref().zip(source.mesh_normal_policy).map(
                    |(model, policy)| {
                        let mut digest = Sha256::new();
                        digest.update(b"rot-cooked-glb-mesh-v1");
                        digest.update(model);
                        cook_cache::field(&mut digest, id.as_bytes());
                        digest.update(policy.cache_version().to_le_bytes());
                        digest.finalize().into()
                    },
                );
                if let Some(payload) = cook
                    .zip(key)
                    .and_then(|(cache, key)| cache.read(MeshArtifact, key, MAX_PACKAGED_MESH_BYTES))
                {
                    visit(id, ExportPayload::Bytes(payload))?;
                } else if let Some(payload) =
                    cook.zip(model_identity.as_ref())
                        .and_then(|(cache, model)| {
                            let texture = source.texture.as_deref()?;
                            let format = cooked_texture::select_format(texture)?;
                            cooked_texture::cached(cache, texture, format, model, Some(id), None)
                        })
                {
                    visit(id, ExportPayload::Bytes(payload))?;
                } else {
                    pending.insert(id, key);
                }
            }
            if pending.is_empty() {
                continue;
            }
            let lods = cook_cache::CookCache(&self.root);
            let decoded = glb_catalog::decode_generation_cached(info, &bytes, Some(&lods))?;
            for (id, resource) in decoded.resources {
                if let Some(key) = pending.remove(&id) {
                    let cooked = cook
                        .zip(model_identity.as_ref())
                        .and_then(|(cache, model)| {
                            let Payload::Texture(texture) = &resource.payload else {
                                return None;
                            };
                            let format = cooked_texture::select_format(texture)?;
                            Some((cache, model, texture, format))
                        });
                    let bytes = if let Some((cache, model, texture, format)) = cooked {
                        // The replay pin is the exact former per-role encoded export.
                        let pin = resource.texture_source_pin(texture)?;
                        cooked_texture::cook(cache, texture, format, model, Some(&id), pin)?
                    } else {
                        resource.export_bytes()?
                    };
                    if let Some((cache, key)) = cook.zip(key) {
                        cache.write(MeshArtifact, key, &bytes);
                    }
                    visit(&id, ExportPayload::Bytes(bytes))?;
                }
            }
            if !pending.is_empty() {
                return Err(error(format!(
                    "accepted model {model_id:?} is missing export resources"
                )));
            }
        }
        self.check_baseline()?;
        if cook.is_some() {
            self.check_sound_settings()?;
        }
        Ok(())
    }

    fn check_sound_settings(&self) -> Result<(), AssetError> {
        for (id, source) in &self.sources {
            if source.kind == AssetKind::Sound {
                project_files::check_sound_settings(
                    &self.root,
                    id,
                    &source.source,
                    source.sound_settings,
                )?;
            }
        }
        Ok(())
    }

    fn check_baseline(&self) -> Result<(), AssetError> {
        if registry_bytes(&self.root)? != self.baseline {
            return Err(error(
                "asset catalog changed on disk; reopen the project before retrying export",
            ));
        }
        Ok(())
    }
}

impl AssetStore {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, AssetError> {
        let root = fs::canonicalize(root.as_ref())?;
        if !root.is_dir() {
            return Err(error("asset root must be an existing project directory"));
        }
        let _lock = lock(&root)?;
        let baseline = registry_bytes(&root)?;
        let registry: Registry = match &baseline {
            Some(bytes) => parse_registry(bytes)?,
            None => Registry::default(),
        };
        validate_registry(&registry)?;
        let mut store = Self {
            identity: AssetStateIdentity::new(),
            root,
            registry,
            baseline,
            meshes: BTreeMap::new(),
            textures: BTreeMap::new(),
            sounds: BTreeMap::new(),
            scripts: BTreeMap::new(),
            clips: BTreeMap::new(),
            infos: BTreeMap::new(),
        };
        // Recover last-good derived content before inspecting mutable sources.
        // Old mesh caches do not establish UV absence; matching sources are reparsed.
        for (id, record) in store.registry.assets.clone() {
            if record.kind == AssetKind::Sound {
                let info = store.restore_sound(&id, &record);
                store.infos.insert(id, Arc::new(info));
                continue;
            }
            let mut current_cache = false;
            if let Some(hash) = &record.hash {
                let cached = match record.kind {
                    AssetKind::Mesh => store
                        .read_cache(
                            hash,
                            record.mesh_normal_policy.expect("validated mesh policy"),
                        )
                        .map(|(mesh, current)| {
                            // A terrain cached before its mesh said so.
                            let current =
                                current && mesh.terrain == record.source.ends_with(".terrain");
                            (Payload::Mesh(mesh), current)
                        }),
                    AssetKind::Texture => store
                        .read_texture_cache(
                            hash,
                            record.texture_role.expect("validated texture role"),
                            &record.source,
                            record.texture_settings,
                        )
                        .map(|texture| (Payload::Texture(texture), true)),
                    AssetKind::Sound => unreachable!("sound restored separately"),
                    AssetKind::Script => store
                        .read_script_cache(hash, &record.source)
                        .map(|text| (Payload::Script(text), true)),
                };
                if let Ok((mut payload, current)) = cached {
                    if let Payload::Mesh(mesh) = &mut payload {
                        scale_mesh(mesh, record.import_scale);
                    }
                    if store.check_payload_budget(&id, &payload).is_ok() {
                        store.install_payload(&id, payload);
                        current_cache = current;
                    }
                }
            }
            let mut info = store.info(&id, AssetStatus::Ready, None);
            if current_cache && record.kind == AssetKind::Texture {
                match source_hash(&store.root, &record.source, record.kind) {
                    Ok(hash) if record.hash.as_ref() == Some(&hash) => (),
                    Ok(_) => {
                        info.status = AssetStatus::Invalid;
                        info.diagnostic =
                            Some("Source changed; Refresh to validate and accept".into());
                    }
                    Err(e) => {
                        info.status = store.failure_status(&record.source);
                        info.diagnostic = Some(e.to_string());
                    }
                }
                store.infos.insert(id, Arc::new(info));
                continue;
            }
            match read_source_bytes(&store.root, &record.source, record.kind) {
                Ok(bytes) => {
                    let hash = digest(&bytes);
                    if record.hash.as_ref() != Some(&hash) {
                        info.status = AssetStatus::Invalid;
                        info.diagnostic = Some(match record.kind {
                            // These bytes are not accepted. Avoid decoding/mip work
                            // whose result would be discarded; Refresh validates them.
                            AssetKind::Texture | AssetKind::Sound | AssetKind::Script => {
                                "Source changed; Refresh to validate and accept".into()
                            }
                            // Preserve the existing mesh-open format diagnostics.
                            AssetKind::Mesh => {
                                match parse_source(
                                    &record.source,
                                    record.kind,
                                    record.mesh_normal_policy,
                                    record.texture_role,
                                    record.texture_settings,
                                    &bytes,
                                ) {
                                    Ok(_) => "source changed; Refresh to accept new content".into(),
                                    Err(e) => e.to_string(),
                                }
                            }
                        });
                    } else if !current_cache {
                        match parse_source(
                            &record.source,
                            record.kind,
                            record.mesh_normal_policy,
                            record.texture_role,
                            record.texture_settings,
                            &bytes,
                        ) {
                            Ok(payload) => match store.check_payload_budget(&id, &payload) {
                                Ok(()) => {
                                    if let Err(e) = store.write_payload_cache(
                                        &hash,
                                        record.mesh_normal_policy,
                                        record.texture_settings.max_size,
                                        &payload,
                                        &bytes,
                                    ) {
                                        info.diagnostic =
                                            Some(format!("cache rebuild failed: {e}"));
                                    }
                                    let mut payload = payload;
                                    if let Payload::Mesh(mesh) = &mut payload {
                                        scale_mesh(mesh, record.import_scale);
                                    }
                                    store.install_payload(&id, payload);
                                }
                                Err(e) => {
                                    info.status = AssetStatus::Invalid;
                                    info.diagnostic = Some(e.to_string());
                                }
                            },
                            Err(e) => {
                                info.status = AssetStatus::Invalid;
                                info.diagnostic = Some(e.to_string());
                            }
                        }
                    }
                }
                Err(e) => {
                    info.status = store.failure_status(&record.source);
                    info.diagnostic = Some(e.to_string());
                }
            }
            store.infos.insert(id, Arc::new(info));
        }
        store.restore_models()?;
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn revision(&self) -> u64 {
        self.registry.revision
    }
    /// A Lua file edit takes effect on the next run, unlike other catalog edits.
    pub fn same_non_script_catalog(&self, previous: &Self) -> bool {
        self.registry.models == previous.registry.models
            && self
                .registry
                .assets
                .iter()
                .filter(|(_, item)| item.kind != AssetKind::Script)
                .eq(previous
                    .registry
                    .assets
                    .iter()
                    .filter(|(_, item)| item.kind != AssetKind::Script))
    }

    pub fn mesh(&self, id: &str) -> Option<&Mesh> {
        self.meshes.get(id).map(Arc::as_ref)
    }
    pub fn meshes(&self) -> BTreeMap<String, Mesh> {
        self.meshes
            .iter()
            .map(|(id, mesh)| (id.clone(), mesh.as_ref().clone()))
            .collect()
    }
    /// Capture accepted metadata and shared payloads for off-thread scene loads.
    pub fn play_snapshot(&self) -> PlayAssetSnapshot {
        PlayAssetSnapshot(Self {
            identity: self.identity.clone(),
            root: self.root.clone(),
            registry: self.registry.clone(),
            baseline: self.baseline.clone(),
            meshes: self.meshes.clone(),
            textures: self.textures.clone(),
            sounds: self.sounds.clone(),
            scripts: self.scripts.clone(),
            clips: self.clips.clone(),
            infos: self.infos.clone(),
        })
    }

    /// Unchanged meshes retain their Arc identity across refreshes.
    pub fn mesh_snapshots(&self) -> BTreeMap<String, Arc<Mesh>> {
        self.meshes.clone()
    }
    pub fn sound(&self, id: &str) -> Option<&ResolvedSound> {
        self.sounds.get(id).map(Arc::as_ref)
    }
    pub fn sound_snapshot(&self, id: &str) -> Option<Arc<ResolvedSound>> {
        self.sounds.get(id).cloned()
    }
    /// The ready sounds, each with the beat its import settings give it.
    pub fn sound_snapshots(&self) -> BTreeMap<String, Arc<ResolvedSound>> {
        let mut sounds = self.sounds.clone();
        for (id, sound) in &mut sounds {
            if let Some(beat) = self.registry.assets.get(id).and_then(|r| r.sound_beat) {
                *sound = Arc::new(sound.with_beat(Some(beat)));
            }
        }
        sounds
    }
    pub fn texture(&self, id: &str) -> Option<&Texture> {
        self.textures.get(id).map(Arc::as_ref)
    }
    pub fn texture_snapshots(&self) -> BTreeMap<String, Arc<Texture>> {
        self.textures.clone()
    }
    /// Capture only the IDs used by the runtime scene, excluding unrelated
    /// catalog/history assets. No files are inspected or changed here, so this
    /// bounded metadata capture may run on the editor thread.
    pub fn export_snapshot(&self, ids: &BTreeSet<String>) -> Result<ExportSnapshot, AssetError> {
        let mut sources = BTreeMap::new();
        let mut models = BTreeMap::new();
        let mut clips = BTreeMap::new();
        for id in ids {
            if self.registry.model_clip(id).is_some() {
                let bytes = self.clips.get(id).ok_or_else(|| {
                    error(format!(
                        "animation clip {id:?} has no accepted content; Refresh its model before exporting"
                    ))
                })?;
                clips.insert(id.clone(), bytes.clone());
                continue;
            }
            let Some(record) = self.registry.assets.get(id) else {
                let (model, kind) = self
                    .registry
                    .model_resource(id)
                    .ok_or_else(|| error(format!("unknown export asset ID {id:?}")))?;
                models
                    .entry(model.id.clone())
                    .or_insert_with(|| model.clone());
                sources.insert(
                    id.clone(),
                    ExportSource {
                        kind,
                        mesh_normal_policy: (kind == AssetKind::Mesh)
                            .then_some(MeshNormalPolicy::AuthoredWhenComplete),
                        texture_role: if kind == AssetKind::Texture {
                            self.model_texture(id).map(|(_, role)| role)
                        } else {
                            None
                        },
                        texture: self.textures.get(id).cloned(),
                        source: model.source.clone(),
                        hash: model.hash.clone(),
                        model_id: Some(model.id.clone()),
                        streamed_sound: false,
                        sound_metadata: None,
                        sound_settings: SoundImportSettings::default(),
                        texture_settings: TextureImportSettings::default(),
                        import_scale: None,
                    },
                );
                continue;
            };
            if record.kind == AssetKind::Script && self.ready_script(id).is_none() {
                return Err(error(format!(
                    "Lua source {} is unavailable; repair the file in Assets.",
                    record.source
                )));
            }
            let hash = record.hash.as_ref().ok_or_else(|| {
                error(format!(
                    "asset {id:?} has no accepted content; Refresh the asset before exporting"
                ))
            })?;
            if !match record.kind {
                AssetKind::Mesh => self.meshes.contains_key(id),
                AssetKind::Texture => self.textures.contains_key(id),
                AssetKind::Sound => self.sounds.contains_key(id),
                AssetKind::Script => {
                    self.scripts.contains_key(id)
                        && self
                            .asset_info(id)
                            .is_some_and(|info| info.status == AssetStatus::Ready)
                }
            } {
                return Err(error(format!(
                    "asset {id:?} has no accepted content; repair its source and Refresh before exporting"
                )));
            }
            sources.insert(
                id.clone(),
                ExportSource {
                    kind: record.kind,
                    mesh_normal_policy: record.mesh_normal_policy,
                    texture_role: record.texture_role,
                    texture: self.textures.get(id).cloned(),
                    source: record.source.clone(),
                    hash: hash.clone(),
                    model_id: None,
                    sound_metadata: self.sounds.get(id).map(|sound| sound.metadata()),
                    sound_settings: record.sound_settings(),
                    texture_settings: record.texture_settings,
                    import_scale: record.import_scale,
                    streamed_sound: self
                        .sounds
                        .get(id)
                        .is_some_and(|sound| sound.load_type() == SoundLoadType::Streaming),
                },
            );
        }
        Ok(ExportSnapshot {
            root: self.root.clone(),
            baseline: self.baseline.clone(),
            revision: self.revision(),
            sources,
            models,
            clips,
        })
    }
    pub fn asset_info(&self, id: &str) -> Option<&AssetInfo> {
        self.infos.get(id).map(Arc::as_ref)
    }
    /// Load the terrain that supplied the current imported mesh.
    pub fn read_accepted_terrain(&self, id: &str) -> Result<Terrain, AssetError> {
        let info = self
            .asset_info(id)
            .filter(|info| {
                info.kind == AssetKind::Mesh
                    && info.status == AssetStatus::Ready
                    && info.source.ends_with(".terrain")
            })
            .ok_or_else(|| error("The terrain mesh is unavailable."))?;
        let (terrain, bytes) = read_project_terrain(&self.root, &info.source)?;
        if info.hash.as_deref() != Some(&digest(&bytes)) {
            return Err(error("The terrain changed. Wait for Assets to refresh."));
        }
        Ok(terrain)
    }

    /// Borrow metadata in stable asset-ID order without cloning diagnostics.
    /// Callers can page and bound individual fields before creating owned output.
    pub fn infos(&self) -> impl ExactSizeIterator<Item = &AssetInfo> {
        self.infos.values().map(Arc::as_ref)
    }
    /// Owned compatibility snapshot; use infos() for bounded borrowed inspection.
    pub fn inspect(&self) -> Vec<AssetInfo> {
        self.infos().cloned().collect()
    }
    fn info(&self, id: &str, status: AssetStatus, diagnostic: Option<String>) -> AssetInfo {
        let record = &self.registry.assets[id];
        AssetInfo {
            kind: record.kind,
            mesh_normal_policy: record.mesh_normal_policy,
            texture_role: record.texture_role,
            sound_load_type: record.sound_load_type,
            sound_encoding: record.sound_encoding,
            sound_beat: record.sound_beat,
            texture_settings: record.texture_settings,
            import_scale: record.import_scale,
            id: id.into(),
            source: record.source.clone(),
            hash: record.hash.clone(),
            status,
            diagnostic,
        }
    }
    fn failure_status(&self, source: &str) -> AssetStatus {
        if self.root.join(source).exists() {
            AssetStatus::Invalid
        } else {
            AssetStatus::Missing
        }
    }
    fn guard(&self, expected: u64) -> Result<AssetLock, AssetError> {
        if expected != self.revision() {
            return Err(error(format!(
                "asset revision conflict: expected {expected}, current {}; inspect and retry explicitly",
                self.revision()
            )));
        }
        let lock = lock(&self.root)?;
        if registry_bytes(&self.root)? != self.baseline {
            return Err(error(
                "asset catalog changed on disk; reopen before retrying",
            ));
        }
        Ok(lock)
    }
    fn check_payload_budget(&self, id: &str, replacement: &Payload) -> Result<(), AssetError> {
        match replacement {
            Payload::Mesh(mesh) => {
                let total = self
                    .meshes
                    .iter()
                    .filter(|(key, _)| key.as_str() != id)
                    .map(|(_, mesh)| mesh.payload_bytes())
                    .chain(std::iter::once(mesh.payload_bytes()))
                    .try_fold(0, |total, bytes| {
                        checked_payload_bytes(total, bytes, MAX_RESOLVED_BYTES)
                    });
                if total.is_none() {
                    return Err(error(format!(
                        "resolved mesh payload exceeds {} MiB project limit",
                        MAX_RESOLVED_BYTES / (1024 * 1024)
                    )));
                }
            }
            Payload::Texture(texture) => {
                let total = self
                    .textures
                    .iter()
                    .filter(|(key, _)| key.as_str() != id)
                    .map(|(_, texture)| texture.payload_bytes())
                    .sum::<usize>()
                    + texture.payload_bytes();
                if total > MAX_TEXTURE_RESOLVED_BYTES {
                    return Err(error(
                        "resolved texture payload exceeds 512 MiB project limit",
                    ));
                }
            }
            Payload::Script(text) => {
                let total = self
                    .scripts
                    .iter()
                    .filter(|(key, _)| key.as_str() != id)
                    .map(|(_, text)| text.len())
                    .sum::<usize>()
                    + text.len();
                if total > MAX_LUA_RESOLVED_BYTES {
                    return Err(error(
                        "resolved Lua sources exceed 64 MiB project limit (MAX_LUA_RESOLVED_BYTES)",
                    ));
                }
            }
            Payload::Sound(sound) => {
                let total = self
                    .sounds
                    .iter()
                    .filter(|(key, _)| key.as_str() != id)
                    .map(|(_, sound)| sound.payload_bytes())
                    .sum::<usize>()
                    + sound.payload_bytes();
                if total > MAX_SOUND_RESOLVED_BYTES {
                    return Err(error("resolved samples exceed MAX_SOUND_RESOLVED_BYTES"));
                }
            }
        }
        Ok(())
    }
    fn install_payload(&mut self, id: &str, payload: Payload) {
        match payload {
            Payload::Mesh(mesh) => {
                if self.meshes.get(id).is_none_or(|old| old.as_ref() != &mesh) {
                    self.meshes.insert(id.into(), Arc::new(mesh));
                }
            }
            Payload::Texture(texture) => {
                if self
                    .textures
                    .get(id)
                    .is_none_or(|old| old.as_ref() != &texture)
                {
                    self.textures.insert(id.into(), Arc::new(texture));
                }
            }
            Payload::Script(text) => {
                self.scripts.insert(id.into(), Arc::from(text));
            }
            Payload::Sound(sound) => {
                if self.sounds.get(id).is_none_or(|old| old.as_ref() != &sound) {
                    self.sounds.insert(id.into(), Arc::new(sound));
                }
            }
        }
    }
    fn write_payload_cache(
        &self,
        hash: &str,
        policy: Option<MeshNormalPolicy>,
        max_size: Option<u32>,
        payload: &Payload,
        source: &[u8],
    ) -> Result<(), AssetError> {
        match payload {
            Payload::Mesh(mesh) => {
                self.write_cache(hash, mesh, policy.expect("validated mesh policy"))
            }
            Payload::Texture(texture) => self.write_texture_cache(hash, texture, max_size),
            Payload::Sound(_) | Payload::Script(_) => {
                let kind = if matches!(payload, Payload::Script(_)) {
                    "scripts"
                } else {
                    "sounds"
                };
                let directory = self.kind_cache_directory(kind, true)?;
                atomic_write(
                    &directory,
                    &directory.join(format!("v1-{hash}.bin")),
                    source,
                )
            }
        }
    }
    fn read_script_cache(&self, hash: &str, source: &str) -> Result<String, AssetError> {
        let directory = self.kind_cache_directory("scripts", false)?;
        let cached = read_bounded(
            &directory.join(format!("v1-{hash}.bin")),
            MAX_LUA_SOURCE_BYTES,
        )?;
        if digest(&cached) != hash {
            return Err(error("Lua cache source SHA-256 mismatch"));
        }
        visual_script::script_text(source, &cached)
    }

    pub fn script(&self, id: &str) -> Option<&str> {
        self.scripts.get(id).map(Arc::as_ref)
    }

    /// Current catalog admission; a last-good snapshot is never runnable when stale.
    pub fn ready_script(&self, id: &str) -> Option<(&AssetInfo, &Arc<str>)> {
        let info = self.asset_info(id)?;
        (info.kind == AssetKind::Script && info.status == AssetStatus::Ready)
            .then(|| self.scripts.get(id).map(|text| (info, text)))
            .flatten()
    }

    /// Check only a referenced source using the same confined and bounded read as import.
    pub fn verify_script(&self, id: &str) -> Result<(&AssetInfo, &Arc<str>), AssetError> {
        let (info, text) = self.ready_script(id).ok_or_else(|| {
            error(format!(
                "Lua source {} is unavailable; repair the file in Assets.",
                self.asset_info(id).map_or(id, |info| info.source.as_str())
            ))
        })?;
        let bytes = read_source_bytes(&self.root, &info.source, AssetKind::Script)
            .map_err(|failure| error(format!("Lua source {}: {failure}", info.source)))?;
        if visual_script::script_text(&info.source, &bytes)
            .ok()
            .as_deref()
            != Some(text.as_ref())
        {
            return Err(error(format!(
                "Lua source {} changed; wait for Assets to refresh.",
                info.source
            )));
        }
        Ok((info, text))
    }
    fn restore_sound(&mut self, id: &str, record: &Record) -> AssetInfo {
        let mut info = self.info(id, AssetStatus::Ready, None);
        let source = &record.source;
        let restore = || {
            let hash = record
                .hash
                .as_deref()
                .ok_or_else(|| error("Sound has no accepted content"))?;
            let cached = self.read_sound_cache(hash, source, record.sound_load_type);
            let verified = source_hash(&self.root, source, AssetKind::Sound).and_then(|actual| {
                if actual == hash {
                    Ok(())
                } else {
                    Err(error("Source changed; Refresh to validate and accept"))
                }
            });
            let payload = match cached {
                Ok(sound) => sound,
                Err(_) => {
                    verified
                        .as_ref()
                        .map_err(|failure| error(failure.to_string()))?;
                    let mut file = open_source_sound(&self.root, source)?;
                    let pin = ResourcePin::sound_file(&mut file)?;
                    let sound =
                        self.resolve_sound(file, source, hash, pin, record.sound_load_type)?;
                    let cache = self.write_sound_cache(source, hash)?;
                    if let ResolvedSound::Streaming(stream) = &sound {
                        stream.remember_verified(&cache)?;
                    }
                    sound
                }
            };
            let payload = Payload::Sound(payload);
            self.check_payload_budget(id, &payload)?;
            Ok::<_, AssetError>((payload, verified))
        };
        let diagnostic = match restore() {
            Ok((payload, verified)) => {
                self.install_payload(id, payload);
                verified.err()
            }
            Err(failure) => Some(failure),
        };
        if let Some(failure) = diagnostic {
            info.status = self.failure_status(source);
            info.diagnostic = Some(failure.to_string());
        }
        info
    }

    fn sound_cache_relative(hash: &str) -> PathBuf {
        format!(".rot-cache/sounds/v{SOUND_CACHE_VERSION}-{hash}.bin").into()
    }

    fn resolve_sound(
        &self,
        mut file: File,
        source: &str,
        hash: &str,
        pin: ResourcePin,
        load_type: Option<SoundLoadType>,
    ) -> Result<ResolvedSound, AssetError> {
        let metadata = audio::inspect_sound_source(source, file.try_clone()?)?;
        match load_type.unwrap_or_else(|| SoundLoadType::automatic(metadata)) {
            SoundLoadType::Streaming => Ok(ResolvedSound::Streaming(SoundStream::new(
                &self.root,
                Self::sound_cache_relative(hash),
                pin.source_sha256,
                metadata,
            ))),
            SoundLoadType::DecompressOnLoad => {
                file.rewind()?;
                let bytes = read_bounded_sound(file)?;
                if digest(&bytes) != hash {
                    return Err(error("Sound changed while decoding"));
                }
                Ok(ResolvedSound::Decoded(Arc::new(decode_sound_source(
                    source, &bytes,
                )?)))
            }
        }
    }

    fn read_sound_cache(
        &self,
        hash: &str,
        source: &str,
        load_type: Option<SoundLoadType>,
    ) -> Result<ResolvedSound, AssetError> {
        let (file, pin) = self.open_verified_sound_cache(hash)?;
        let sound = self.resolve_sound(file.try_clone()?, source, hash, pin, load_type)?;
        if let ResolvedSound::Streaming(stream) = &sound {
            stream.remember_verified(&file)?;
        }
        Ok(sound)
    }

    fn verified_sound_cache(&self, hash: &str) -> Result<File, AssetError> {
        self.open_verified_sound_cache(hash).map(|(file, _)| file)
    }

    fn open_verified_sound_cache(&self, hash: &str) -> Result<(File, ResourcePin), AssetError> {
        self.kind_cache_directory("sounds", false)?;
        let path = self.root.join(Self::sound_cache_relative(hash));
        let mut file = open_regular_file(&path)?;
        let pin = ResourcePin::sound_file(&mut file)?;
        if pin.source_hash() != hash {
            return Err(error("Sound cache source SHA-256 mismatch"));
        }
        Ok((file, pin))
    }

    fn write_sound_cache(&self, source: &str, hash: &str) -> Result<File, AssetError> {
        let directory = self.kind_cache_directory("sounds", true)?;
        let destination = self.root.join(Self::sound_cache_relative(hash));
        atomic_write_with(&directory, &destination, |file| {
            let mut source = open_source_sound(&self.root, source)?;
            let accepted = audio::copy_sound_source(&mut source, file)?;
            if hex_hash(accepted) != hash {
                return Err(error("Sound source changed during cache publication"));
            }
            Ok(())
        })
    }

    fn write_texture_cache(
        &self,
        hash: &str,
        texture: &Texture,
        max_size: Option<u32>,
    ) -> Result<(), AssetError> {
        let directory = self.kind_cache_directory("textures", true)?;
        let version = texture.format.cache_version(texture.role)?;
        atomic_write_with(
            &directory,
            &directory.join(texture_cache_name(version, hash, max_size)),
            |file| texture::write_cache(file, hash, texture),
        )
        .map(|_| ())
    }
    fn read_texture_cache(
        &self,
        hash: &str,
        role: TextureRole,
        source: &str,
        settings: TextureImportSettings,
    ) -> Result<Texture, AssetError> {
        let directory = self.kind_cache_directory("textures", false)?;
        let format = TextureSourceFormat::from_path(Path::new(source))
            .ok_or_else(|| error("unsupported texture source extension"))?
            .storage(role);
        let version = format.cache_version(role)?;
        let file = open_regular_file(&directory.join(texture_cache_name(
            version,
            hash,
            settings.max_size,
        )))?;
        let length = file.metadata()?.len();
        texture::read_cache(file, length, hash, role, format).map(|texture| settings.apply(texture))
    }
    fn cache_directory(&self, create: bool) -> Result<PathBuf, AssetError> {
        self.kind_cache_directory("meshes", create)
    }
    fn kind_cache_directory(&self, kind: &str, create: bool) -> Result<PathBuf, AssetError> {
        let directory = self.root.join(".rot-cache");
        let meshes = directory.join(kind);
        for path in [&directory, &meshes] {
            match fs::symlink_metadata(path) {
                Ok(meta) if meta.file_type().is_dir() => (),
                Ok(_) => return Err(error("cache path must be a directory, without symlinks")),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && create => {
                    fs::create_dir(path)?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(meshes)
    }
    fn read_cache(&self, hash: &str, policy: MeshNormalPolicy) -> Result<(Mesh, bool), AssetError> {
        let directory = self.cache_directory(false)?;
        if policy == MeshNormalPolicy::AuthoredWhenComplete {
            return read_bounded(&directory.join(format!("v4-{hash}.bin")), MAX_CACHE_BYTES)
                .and_then(|bytes| decode_cache(&bytes, hash, 4))
                .map(|mesh| (mesh, true));
        }
        read_bounded(&directory.join(format!("v3-{hash}.bin")), MAX_CACHE_BYTES)
            .and_then(|bytes| decode_cache(&bytes, hash, 3))
            .map(|mesh| (mesh, true))
            .or_else(|_| {
                read_bounded(&directory.join(format!("v2-{hash}.bin")), MAX_CACHE_BYTES)
                    .and_then(|bytes| decode_cache(&bytes, hash, 2))
                    .map(|mesh| (mesh, false))
            })
            .or_else(|_| {
                self.read_legacy_cache(&directory, hash)
                    .map(|mesh| (mesh, false))
            })
    }
    fn read_legacy_cache(&self, directory: &Path, hash: &str) -> Result<Mesh, AssetError> {
        let path = directory.join(format!("v1-{hash}.json"));
        let cache: CachedMesh = serde_json::from_slice(&read_bounded(&path, MAX_CACHE_BYTES)?)?;
        if cache.format != "rot-mesh"
            || cache.version != 1
            || cache.source_hash != hash
            || cache.mesh_hash != digest(&serde_json::to_vec(&cache.mesh)?)
        {
            return Err(error("invalid mesh cache identity/version/checksum"));
        }
        let mesh = Mesh {
            vertices: cache.mesh.vertices,
            indices: cache.mesh.indices,
            texcoords: None,
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        };
        validate_mesh(&mesh)?;
        Ok(mesh)
    }
    fn write_cache(
        &self,
        hash: &str,
        mesh: &Mesh,
        policy: MeshNormalPolicy,
    ) -> Result<(), AssetError> {
        let directory = self.cache_directory(true)?;
        let bytes = encode_mesh_cache(hash, mesh, policy)?;
        let version = policy.cache_version();
        let path = directory.join(format!("v{version}-{hash}.bin"));
        atomic_write(&directory, &path, &bytes)
    }
}
// All semantic header fields and the numeric payload are checksummed. The
// checksum itself is the only excluded field. No Rust struct layout is stored.
fn cache_checksum(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(&bytes[..CACHE_SEMANTIC_BYTES]);
    hasher.update(&bytes[CACHE_HEADER_BYTES..]);
    hasher.finalize().into()
}
fn binary_mesh_length(
    vertices: usize,
    indices: usize,
    uvs: bool,
    tangents: bool,
    skinning: bool,
    colors: bool,
) -> Result<usize, AssetError> {
    if vertices == 0
        || vertices > MAX_MESH_VERTICES
        || indices == 0
        || indices > MAX_MESH_TRIANGLES * 3
        || !indices.is_multiple_of(3)
    {
        return Err(error("invalid binary mesh counts"));
    }
    let vertex_bytes = 6 * 4
        + if uvs { 2 * 4 } else { 0 }
        + if tangents { 4 * 4 } else { 0 }
        + if skinning { 24 } else { 0 }
        + if colors { 8 } else { 0 };
    vertices
        .checked_mul(vertex_bytes)
        .and_then(|bytes| indices.checked_mul(4).and_then(|n| bytes.checked_add(n)))
        .and_then(|bytes| bytes.checked_add(CACHE_HEADER_BYTES))
        .filter(|&bytes| bytes <= MAX_CACHE_BYTES)
        .ok_or_else(|| {
            error(format!(
                "binary mesh exceeds {} MiB byte limit",
                MAX_CACHE_BYTES / (1024 * 1024)
            ))
        })
}
/// The cooked length of a whole mesh, its blend shapes included.
fn cooked_mesh_length(mesh: &Mesh) -> Result<usize, AssetError> {
    binary_mesh_length(
        mesh.vertices.len(),
        mesh.indices.len(),
        mesh.texcoords.is_some(),
        mesh.tangents.is_some(),
        mesh.has_complete_skinning(),
        mesh.colors.is_some(),
    )?
    .checked_add(shapes::cooked_length(&mesh.shapes))
    .filter(|&bytes| bytes <= MAX_CACHE_BYTES)
    .ok_or_else(|| {
        error(format!(
            "mesh with its blend shapes exceeds {} MiB",
            MAX_CACHE_BYTES / (1024 * 1024)
        ))
    })
}
#[cfg(test)]
fn encode_cache(hash: &str, mesh: &Mesh) -> Result<Vec<u8>, AssetError> {
    encode_mesh_cache(hash, mesh, MeshNormalPolicy::Flat)
}
fn encode_mesh_cache(
    hash: &str,
    mesh: &Mesh,
    policy: MeshNormalPolicy,
) -> Result<Vec<u8>, AssetError> {
    encode_binary_mesh(CACHE_MAGIC, hash, policy.cache_version(), mesh)
}
fn encode_packaged_mesh(mesh: &Mesh) -> Result<Vec<u8>, AssetError> {
    encode_binary_mesh(
        PACKAGE_MESH_MAGIC,
        PACKAGE_SOURCE_HASH,
        MeshNormalPolicy::AuthoredWhenComplete.cache_version(),
        mesh,
    )
}
fn encode_binary_mesh(
    magic: &[u8; 8],
    hash: &str,
    version: u32,
    mesh: &Mesh,
) -> Result<Vec<u8>, AssetError> {
    if hash.len() != 64 {
        return Err(error("invalid source SHA-256 for mesh cache"));
    }
    validate_mesh(mesh)?;
    let has_skinning = mesh.has_complete_skinning();
    let length = cooked_mesh_length(mesh)?;
    let mut bytes = Vec::with_capacity(length);
    bytes.extend_from_slice(magic);
    bytes.extend_from_slice(&version.to_le_bytes());
    let flags = if mesh.texcoords.is_some() { 1 << 31 } else { 0 }
        | if mesh.tangents.is_some() { 1 << 30 } else { 0 }
        | if has_skinning { 1 << 29 } else { 0 }
        | if mesh.colors.is_some() { 1 << 28 } else { 0 }
        | if mesh.shapes.is_empty() {
            0
        } else {
            shapes::COOKED_FLAG
        }
        | if mesh.terrain { COOKED_TERRAIN } else { 0 };
    bytes.extend_from_slice(&((mesh.vertices.len() as u32) | flags).to_le_bytes());
    bytes.extend_from_slice(&(mesh.indices.len() as u32).to_le_bytes());
    bytes.extend_from_slice(hash.as_bytes());
    bytes.extend_from_slice(&[0; 32]);
    for vertex in &mesh.vertices {
        for value in vertex.position.iter().chain(&vertex.normal) {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    if let Some(uvs) = &mesh.texcoords {
        for uv in uvs {
            for value in uv {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    if let Some(tangents) = &mesh.tangents {
        for tangent in tangents {
            for value in tangent {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    if let (Some(joints), Some(weights)) = (&mesh.skin_joints, &mesh.skin_weights) {
        for j in joints {
            for value in j {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        for w in weights {
            for value in w {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    if let Some(colors) = &mesh.colors {
        for color in colors {
            for value in color {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    for index in &mesh.indices {
        bytes.extend_from_slice(&index.to_le_bytes());
    }
    shapes::encode(&mesh.shapes, &mut bytes);
    let checksum = cache_checksum(&bytes);
    bytes[CACHE_SEMANTIC_BYTES..CACHE_HEADER_BYTES].copy_from_slice(checksum.as_ref());
    Ok(bytes)
}
fn decode_cache(bytes: &[u8], hash: &str, version: u32) -> Result<Mesh, AssetError> {
    decode_binary_mesh(bytes, CACHE_MAGIC, hash, version)
}

/// Decodes resolved portable mesh geometry and verifies the recorded import policy.
pub fn decode_packaged_mesh(bytes: &[u8], policy: MeshNormalPolicy) -> Result<Mesh, AssetError> {
    let hash = packaged_mesh_source_hash(bytes)?;
    decode_binary_mesh(bytes, PACKAGE_MESH_MAGIC, hash, policy.cache_version())
}

pub fn packaged_mesh_pin(
    bytes: &[u8],
    policy: MeshNormalPolicy,
) -> Result<ResourcePin, AssetError> {
    let hash = packaged_mesh_source_hash(bytes)?;
    decode_binary_mesh(bytes, PACKAGE_MESH_MAGIC, hash, policy.cache_version())?;
    if hash == PACKAGE_SOURCE_HASH {
        return Ok(ResourcePin::mesh(bytes, policy));
    }
    let mut source_sha256 = [0; 32];
    for (index, byte) in source_sha256.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hash[index * 2..][..2], 16)
            .map_err(|_| error("invalid packaged mesh source hash"))?;
    }
    Ok(ResourcePin::mesh_from_hash(source_sha256, policy))
}

fn packaged_mesh_source_hash(bytes: &[u8]) -> Result<&str, AssetError> {
    let field = bytes
        .get(20..CACHE_SEMANTIC_BYTES)
        .ok_or_else(|| error("truncated packaged mesh source hash"))?;
    if !field
        .iter()
        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(error("invalid packaged mesh source hash"));
    }
    Ok(std::str::from_utf8(field).expect("checked ASCII"))
}

fn decode_binary_mesh(
    bytes: &[u8],
    magic: &[u8; 8],
    hash: &str,
    version: u32,
) -> Result<Mesh, AssetError> {
    if bytes.len() < CACHE_HEADER_BYTES
        || &bytes[..8] != magic
        || bytes[8..12] != version.to_le_bytes()
        || &bytes[20..CACHE_SEMANTIC_BYTES] != hash.as_bytes()
    {
        return Err(error("invalid binary mesh identity/version/normal policy"));
    }
    let number = |field: &[u8]| u32::from_le_bytes(field.try_into().expect("four byte field"));
    let raw_count = number(&bytes[12..16]);
    let uvs = version >= 3 && raw_count & (1 << 31) != 0;
    let has_tangents = version >= 3 && raw_count & (1 << 30) != 0;
    let has_skinning = version >= 3 && raw_count & (1 << 29) != 0;
    let has_colors = version >= 3 && raw_count & (1 << 28) != 0;
    let has_shapes = version >= 3 && raw_count & shapes::COOKED_FLAG != 0;
    let terrain = version >= 3 && raw_count & COOKED_TERRAIN != 0;
    let vertex_count = (if version >= 3 {
        raw_count & !(0b11_1111 << 26)
    } else {
        raw_count
    }) as usize;
    let index_count = number(&bytes[16..20]) as usize;
    let length = binary_mesh_length(
        vertex_count,
        index_count,
        uvs,
        has_tangents,
        has_skinning,
        has_colors,
    )?;
    // Reject count overflows, truncation and trailing bytes before mesh allocation.
    // Shapes follow the indices and are checked as they are read.
    if (if has_shapes {
        bytes.len() <= length || bytes.len() > MAX_CACHE_BYTES
    } else {
        bytes.len() != length
    }) || cache_checksum(bytes).as_ref() != &bytes[CACHE_SEMANTIC_BYTES..CACHE_HEADER_BYTES]
    {
        return Err(error("invalid binary mesh length/checksum"));
    }
    let vertex_end = CACHE_HEADER_BYTES + vertex_count * 24;
    let vertices = bytes[CACHE_HEADER_BYTES..vertex_end]
        .as_chunks::<24>()
        .0
        .iter()
        .map(|chunk| {
            let value = |offset| f32::from_bits(number(&chunk[offset..offset + 4]));
            Vertex {
                position: [value(0), value(4), value(8)],
                normal: [value(12), value(16), value(20)],
            }
        })
        .collect();
    let uv_end = vertex_end + if uvs { vertex_count * 8 } else { 0 };
    let texcoords = uvs.then(|| {
        bytes[vertex_end..uv_end]
            .as_chunks::<8>()
            .0
            .iter()
            .map(|chunk| {
                [
                    f32::from_bits(number(&chunk[..4])),
                    f32::from_bits(number(&chunk[4..])),
                ]
            })
            .collect()
    });
    let tangent_end = uv_end + if has_tangents { vertex_count * 16 } else { 0 };
    let tangents = has_tangents.then(|| {
        bytes[uv_end..tangent_end]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|chunk| {
                [
                    f32::from_bits(number(&chunk[..4])),
                    f32::from_bits(number(&chunk[4..8])),
                    f32::from_bits(number(&chunk[8..12])),
                    f32::from_bits(number(&chunk[12..])),
                ]
            })
            .collect()
    });
    let skin_joints_end = tangent_end + if has_skinning { vertex_count * 8 } else { 0 };
    let skin_joints = has_skinning.then(|| {
        bytes[tangent_end..skin_joints_end]
            .as_chunks::<8>()
            .0
            .iter()
            .map(|chunk| {
                [
                    u16::from_le_bytes([chunk[0], chunk[1]]),
                    u16::from_le_bytes([chunk[2], chunk[3]]),
                    u16::from_le_bytes([chunk[4], chunk[5]]),
                    u16::from_le_bytes([chunk[6], chunk[7]]),
                ]
            })
            .collect()
    });
    let skin_weights_end = skin_joints_end + if has_skinning { vertex_count * 16 } else { 0 };
    let skin_weights = has_skinning.then(|| {
        bytes[skin_joints_end..skin_weights_end]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|chunk| {
                [
                    f32::from_bits(number(&chunk[..4])),
                    f32::from_bits(number(&chunk[4..8])),
                    f32::from_bits(number(&chunk[8..12])),
                    f32::from_bits(number(&chunk[12..])),
                ]
            })
            .collect()
    });
    let index_start = skin_weights_end + if has_colors { vertex_count * 8 } else { 0 };
    let colors = has_colors.then(|| {
        bytes[skin_weights_end..index_start]
            .as_chunks::<8>()
            .0
            .iter()
            .map(|row| std::array::from_fn(|i| u16::from_le_bytes([row[i * 2], row[i * 2 + 1]])))
            .collect()
    });
    let indices = bytes[index_start..length]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| number(chunk))
        .collect();
    let mesh = Mesh {
        vertices,
        indices,
        texcoords,
        tangents,
        skin_joints,
        skin_weights,
        colors,
        shapes: if has_shapes {
            shapes::decode(&bytes[length..])?
        } else {
            Vec::new()
        },
        terrain,
    };
    validate_mesh(&mesh)?;
    Ok(mesh)
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
/// A texture with a Max Size caches its smaller chain under its own name, so
/// the full-size cache of the same source stays valid.
fn texture_cache_name(version: u32, hash: &str, max_size: Option<u32>) -> String {
    match max_size {
        Some(size) => format!("v{version}-{hash}-max{size}.bin"),
        None => format!("v{version}-{hash}.bin"),
    }
}
fn parse_source(
    source: &str,
    kind: AssetKind,
    policy: Option<MeshNormalPolicy>,
    role: Option<TextureRole>,
    texture_settings: TextureImportSettings,
    bytes: &[u8],
) -> Result<Payload, AssetError> {
    match kind {
        AssetKind::Mesh => parse_mesh_source(source, bytes, policy.expect("validated mesh policy"))
            .map(Payload::Mesh),
        AssetKind::Texture => {
            let format = TextureSourceFormat::from_path(Path::new(source))
                .ok_or_else(|| error("unsupported texture source extension"))?;
            decode_texture_source(format, bytes, role.expect("validated texture role"))
                .map(|texture| Payload::Texture(texture_settings.apply(texture)))
        }
        AssetKind::Sound => unreachable!("sound resolved from a seekable source"),
        AssetKind::Script => visual_script::script_text(source, bytes).map(Payload::Script),
    }
    .map_err(|e| error(format!("source {source:?}: {e}")))
}

#[derive(Debug)]
struct AssetLock(File);
impl Drop for AssetLock {
    fn drop(&mut self) {
        // Explicit unlock ends the transaction even when a descriptor inherited
        // by another process temporarily keeps the open-file description alive.
        let _ = FileExt::unlock(&self.0);
    }
}
fn lock(root: &Path) -> Result<AssetLock, AssetError> {
    let path = root.join(".rot-assets.lock");
    reject_symlink(&path)?;
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(error("asset lock path must be a regular file"));
        }
        Ok(_) => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(error("asset lock path must be a regular file"));
    }
    file.try_lock_exclusive().map_err(|e| {
        // Windows has its own error for a lock that somebody else holds.
        if e.kind() == std::io::ErrorKind::WouldBlock
            || e.raw_os_error() == fs2::lock_contended_error().raw_os_error()
        {
            error("asset catalog Busy: another operation holds its lock; retry explicitly")
        } else {
            e.into()
        }
    })?;
    Ok(AssetLock(file))
}
/// The lock for one short write that a person waits for, such as Undo. A scan
/// of the project often holds it for a moment only.
fn lock_soon(root: &Path) -> Result<AssetLock, AssetError> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    loop {
        match lock(root) {
            Err(busy)
                if busy.to_string().contains("catalog Busy")
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            done => return done,
        }
    }
}
fn is_direct_entry(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT_ATTRIBUTE: u32 = 0x400;
        metadata.file_attributes() & REPARSE_POINT_ATTRIBUTE == 0
    }
    #[cfg(not(windows))]
    !metadata.is_symlink()
}

fn reject_symlink(path: &Path) -> Result<(), AssetError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !is_direct_entry(&meta) => Err(error(format!(
            "symlink paths are unsupported: {}",
            path.display()
        ))),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
fn registry_bytes(root: &Path) -> Result<Option<Vec<u8>>, AssetError> {
    let path = root.join(REGISTRY);
    reject_symlink(&path)?;
    match read_bounded(&path, MAX_REGISTRY_BYTES) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(_) if !path.exists() => Ok(None),
        Err(e) => Err(e),
    }
}
fn hex_hash(bytes: [u8; 32]) -> String {
    format!("{:x}", sha2::digest::Output::<Sha256>::from(bytes))
}

fn open_source_sound(root: &Path, source: &str) -> Result<File, AssetError> {
    let path = confined(root, source, false)?;
    open_regular_file(&path)
}

fn source_hash(root: &Path, source: &str, kind: AssetKind) -> Result<String, AssetError> {
    if kind == AssetKind::Sound {
        return Ok(ResourcePin::sound_file(&mut open_source_sound(root, source)?)?.source_hash());
    }
    if kind == AssetKind::Texture {
        let limit = kind.source_limit(source) as u64;
        let path = confined(root, source, false)?;
        let file = open_regular_file(&path)?;
        let too_big = || {
            error(format!(
                "source {source:?}: file exceeds {limit} byte limit ({})",
                kind.source_limit_name()
            ))
        };
        if file.metadata()?.len() > limit {
            return Err(too_big());
        }
        let mut hash = Sha256::new();
        if std::io::copy(&mut file.take(limit + 1), &mut hash)? > limit {
            return Err(too_big());
        }
        return Ok(format!("{:x}", hash.finalize()));
    }
    Ok(digest(&read_source_bytes(root, source, kind)?))
}

fn read_bounded_sound(file: File) -> Result<Vec<u8>, AssetError> {
    let mut bytes = Vec::new();
    file.take(MAX_SOUND_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_SOUND_SOURCE_BYTES {
        return Err(error("Sound source exceeds MAX_SOUND_SOURCE_BYTES"));
    }
    Ok(bytes)
}

fn read_source_bytes(root: &Path, source: &str, kind: AssetKind) -> Result<Vec<u8>, AssetError> {
    let path = confined(root, source, false)?;
    read_bounded(&path, kind.source_limit(source)).map_err(|e| {
        error(format!(
            "source {source:?}: {e} ({})",
            kind.source_limit_name()
        ))
    })
}
/// Shared bounded regular-file ingestion for project shader hosts as well as
/// asset sources. This rejects special files before opening; it is not a
/// hostile same-user filesystem race sandbox.
pub fn read_regular_file(path: &Path, limit: usize) -> Result<Vec<u8>, AssetError> {
    read_bounded(path, limit)
}

/// Read a bounded file in a canonical directory without following source links.
pub fn read_confined_file(root: &Path, source: &str, limit: usize) -> Result<Vec<u8>, AssetError> {
    read_bounded(&confined_path(root, source, false)?, limit)
}

/// Open one checked regular-file handle for consumers that decode from a stream.
pub fn open_regular_file(path: &Path) -> Result<File, AssetError> {
    // Preflight before open: opening a FIFO for reading can block indefinitely.
    // The post-open check still verifies the opened object; noncooperating
    // concurrent filesystem replacement is outside this crate's lock contract.
    if !fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(error(format!(
            "expected a regular file: {}",
            path.display()
        )));
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(error("expected a regular file"));
    }
    Ok(file)
}

fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, AssetError> {
    let file = open_regular_file(path)?;
    let length = file.metadata()?.len();
    if length > limit as u64 {
        return Err(error(format!("file exceeds {limit} byte limit")));
    }
    let mut bytes = Vec::with_capacity(length as usize);
    file.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(error(format!("file exceeds {limit} byte limit")));
    }
    Ok(bytes)
}
fn atomic_write(parent: &Path, destination: &Path, bytes: &[u8]) -> Result<(), AssetError> {
    atomic_write_with(parent, destination, |file| Ok(file.write_all(bytes)?)).map(|_| ())
}

fn atomic_write_with(
    parent: &Path,
    destination: &Path,
    write: impl FnOnce(&mut File) -> Result<(), AssetError>,
) -> Result<File, AssetError> {
    match fs::symlink_metadata(destination) {
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(error(
                "write destination must be a regular file, without symlinks",
            ));
        }
        Ok(_) => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    write(file.as_file_mut())?;
    file.as_file().sync_all()?;
    file.persist(destination).map_err(|e| error(e.to_string()))
}
fn validate_id(id: &str) -> Result<(), AssetError> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
    {
        return Err(error(
            "asset ID must be 1..128 ASCII letters, digits, _, - or .",
        ));
    }
    Ok(())
}
fn validate_relative(source: &str) -> Result<(), AssetError> {
    AssetKind::from_source(source)?;
    validate_project_relative(source)
}
fn validate_project_relative(source: &str) -> Result<(), AssetError> {
    if source.is_empty()
        || source.len() > 256
        || source.contains(['\\', '\0'])
        || Path::new(source)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        || source
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == ".." || c.starts_with(".rot-"))
    {
        return Err(error(
            "source must be a project-relative path (<=256 bytes), without parent/dot/reserved components or symlinks",
        ));
    }
    Ok(())
}
fn confined(root: &Path, source: &str, allow_missing_leaf: bool) -> Result<PathBuf, AssetError> {
    validate_relative(source)?;
    confined_path(root, source, allow_missing_leaf)
}
fn confined_path(
    root: &Path,
    source: &str,
    allow_missing_leaf: bool,
) -> Result<PathBuf, AssetError> {
    validate_project_relative(source)?;
    let mut path = root.to_path_buf();
    let parts: Vec<_> = Path::new(source).components().collect();
    for (index, part) in parts.iter().enumerate() {
        path.push(part.as_os_str());
        reject_symlink(&path)?;
        if allow_missing_leaf && index == parts.len() - 1 && !path.exists() {
            break;
        }
        let canonical =
            fs::canonicalize(&path).map_err(|e| error(format!("source path {source:?}: {e}")))?;
        if !canonical.starts_with(root) {
            return Err(error("source path escapes project directory"));
        }
    }
    Ok(path)
}
fn validate_registry(registry: &Registry) -> Result<(), AssetError> {
    if registry.format != "rot-assets" || !matches!(registry.version, 1..=7) {
        return Err(error(
            "unsupported asset catalog format/version; expected rot-assets version 1 through 7",
        ));
    }
    if registry.version == 5 && registry.models.is_empty() {
        return Err(error(
            "unsupported asset catalog version 5 without static models",
        ));
    }
    let has_sound = registry
        .assets
        .values()
        .any(|record| record.kind == AssetKind::Sound);
    // Retargeted copies are never written, so they do not count.
    let has_clips = registry
        .models
        .values()
        .any(|model| model.own_clips().next().is_some());
    if (registry.version == 7) != has_clips {
        return Err(error(
            "asset catalog version 7 requires model animation clips",
        ));
    }
    if !has_clips && (registry.version == 6) != has_sound {
        return Err(error("asset catalog version 6 requires sound assets"));
    }
    let mut sources = BTreeSet::new();
    for (id, record) in &registry.assets {
        validate_id(id)?;
        validate_relative(&record.source)?;
        if AssetKind::from_source(&record.source)? != record.kind {
            return Err(error(
                "catalog asset kind does not match its source extension",
            ));
        }
        if (record.kind == AssetKind::Mesh) != record.mesh_normal_policy.is_some() {
            return Err(error(
                "mesh assets require mesh_normal_policy; non-mesh assets omit it",
            ));
        }
        if (record.kind == AssetKind::Texture) != record.texture_role.is_some() {
            return Err(error(
                "texture assets require texture_role; non-texture assets omit it",
            ));
        }
        if record.kind != AssetKind::Sound
            && record.sound_settings() != SoundImportSettings::default()
        {
            return Err(error("Only sound assets have audio import settings"));
        }
        if let Some(beat) = &record.sound_beat {
            beat.validate()?;
        }
        if !sources.insert((
            &record.source,
            record.mesh_normal_policy,
            record.texture_role,
            record.sound_load_type,
            record.sound_encoding,
        )) {
            return Err(error(format!(
                "duplicate registered source {:?}; one stable asset ID is required per source path and import interpretation",
                record.source
            )));
        }
        if let Some(hash) = &record.hash {
            if hash.len() != 64
                || !hash
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            {
                return Err(error("invalid source SHA-256 in asset catalog"));
            }
        }
    }
    registry.validate_models()?;
    Ok(())
}
/// Validate bounded indexed triangles, finite positions and unit-length normals.
/// Shared by cached imports and application-provided immutable mesh snapshots.
pub fn validate_mesh(mesh: &Mesh) -> Result<(), AssetError> {
    if mesh.vertices.is_empty()
        || mesh.vertices.len() > MAX_MESH_VERTICES
        || mesh.indices.is_empty()
        || mesh.indices.len() > MAX_MESH_TRIANGLES * 3
        || !mesh.indices.len().is_multiple_of(3)
        || mesh
            .indices
            .iter()
            .any(|&i| i as usize >= mesh.vertices.len())
        || mesh.texcoords.as_ref().is_some_and(|uvs| {
            uvs.len() != mesh.vertices.len()
                || uvs
                    .iter()
                    .flatten()
                    .any(|v| !v.is_finite() || v.abs() > 1_000_000.0)
        })
        || mesh.tangents.as_ref().is_some_and(|tangents| {
            tangents.len() != mesh.vertices.len()
                || tangents.iter().any(|t| {
                    t.iter().any(|c| !c.is_finite())
                        || !(0.95..=1.05).contains(&(t[0] * t[0] + t[1] * t[1] + t[2] * t[2]))
                        || (t[3] != 1.0 && t[3] != -1.0)
                })
        })
        || mesh
            .colors
            .as_ref()
            .is_some_and(|colors| colors.len() != mesh.vertices.len())
        || mesh.skin_joints.is_some() != mesh.skin_weights.is_some()
        || mesh
            .skin_joints
            .as_ref()
            .is_some_and(|joints| joints.len() != mesh.vertices.len())
        || mesh.skin_weights.as_ref().is_some_and(|weights| {
            weights.len() != mesh.vertices.len()
                || weights.iter().any(|w| {
                    let sum: f32 = w.iter().sum();
                    w.iter().any(|c| !c.is_finite() || *c < 0.0) || !(0.001..=1.05).contains(&sum)
                })
        })
        || mesh.vertices.iter().any(|v| {
            v.position.iter().chain(&v.normal).any(|c| !c.is_finite())
                || v.position.iter().any(|c| c.abs() > 1_000_000.0)
                || v.normal.iter().map(|c| c * c).sum::<f32>() < 0.99
                || v.normal.iter().map(|c| c * c).sum::<f32>() > 1.01
        })
    {
        return Err(error("mesh contains invalid or out-of-bounds geometry"));
    }
    mesh.validate_shapes()
}

/// Imports triangle-only Wavefront OBJ. Positions, optional texture/normal
/// records and face index syntax are validated; generated flat normals are used.
/// Materials/textures, curves, polygon triangulation and arbitrary directives
/// are deliberately unsupported and return line-numbered errors.
pub fn parse_obj(bytes: &[u8]) -> Result<Mesh, AssetError> {
    parse_obj_with_normal_policy(bytes, MeshNormalPolicy::Flat)
}

fn triangle_normal([a, b, c]: [[f32; 3]; 3]) -> Option<[f32; 3]> {
    let ab = std::array::from_fn::<_, 3, _>(|i| b[i] - a[i]);
    let ac = std::array::from_fn::<_, 3, _>(|i| c[i] - a[i]);
    let cross = [
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ];
    let length = cross.iter().map(|v| v * v).sum::<f32>().sqrt();
    (length.is_finite() && length > 1e-12).then(|| cross.map(|v| v / length))
}

/// Authored mode accepts either no face-corner normals (flat fallback) or a complete
/// per-corner set. Partial/mixed sets reject rather than silently faceting a surface.
/// Parse a mesh source file by its extension: a `.terrain` height file, a
/// `.rig2d` 2D rig, or OBJ. The normals of the first two come from what they
/// are, so the policy, which is stored with every mesh, does not apply.
pub fn parse_mesh_source(
    source: &str,
    bytes: &[u8],
    policy: MeshNormalPolicy,
) -> Result<Mesh, AssetError> {
    if source.ends_with(".terrain") {
        terrain::Terrain::parse(bytes).and_then(|terrain| terrain.to_mesh())
    } else if source.ends_with(rig2d::RIG2D_EXTENSION) {
        rig2d::Rig2d::read_json(bytes).and_then(|rig| rig.to_mesh())
    } else {
        parse_obj_with_normal_policy(bytes, policy)
    }
}

pub fn parse_obj_with_normal_policy(
    bytes: &[u8],
    policy: MeshNormalPolicy,
) -> Result<Mesh, AssetError> {
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(error(format!(
            "OBJ exceeds {} MiB source limit",
            MAX_SOURCE_BYTES / (1024 * 1024)
        )));
    }
    let source = std::str::from_utf8(bytes).map_err(|_| error("OBJ must be UTF-8 text"))?;
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut textures: Vec<[f32; 2]> = Vec::new();
    let mut complete_uvs = true;
    let mut expanded_uvs = Vec::new();
    let mut normal_count = 0usize;
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut authored_normals = Vec::new();
    let mut corners_without_normals = false;
    let mut mesh = Mesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        texcoords: None,
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: None,
        shapes: Vec::new(),
        terrain: false,
    };
    for (number, line) in source.lines().enumerate() {
        let words: Vec<_> = line
            .split('#')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        let Some(directive) = words.first() else {
            continue;
        };
        let fail = |message: &str| error(format!("OBJ line {}: {message}", number + 1));
        match *directive {
            "v" | "vn" | "vt" => {
                let count = words.len() - 1;
                if (*directive == "vt" && !(1..=3).contains(&count))
                    || (*directive != "vt" && count != 3)
                {
                    return Err(fail("expected 3 coordinates for v/vn, or 1..3 for vt"));
                }
                let mut values = [0.0f32; 3];
                for (index, word) in words[1..].iter().enumerate() {
                    let value = word
                        .parse::<f32>()
                        .map_err(|_| fail("invalid floating-point coordinate"))?;
                    if !value.is_finite() || value.abs() > 1_000_000.0 {
                        return Err(fail("coordinates must be finite and within +/-1,000,000"));
                    }
                    values[index] = value;
                }
                match *directive {
                    "v" => {
                        if positions.len() >= MAX_VERTICES {
                            return Err(fail("position limit exceeded"));
                        }
                        positions.push(values);
                    }
                    "vt" => {
                        textures.push([values[0], values[1]]);
                        if textures.len() > MAX_VERTICES {
                            return Err(fail("texture-coordinate limit exceeded"));
                        }
                    }
                    _ => {
                        if policy == MeshNormalPolicy::AuthoredWhenComplete {
                            let length = values
                                .iter()
                                .map(|v| f64::from(*v).powi(2))
                                .sum::<f64>()
                                .sqrt();
                            if length == 0.0 || !length.is_finite() {
                                return Err(fail("authored normals must be finite and nonzero"));
                            }
                            values = values.map(|v| (f64::from(v) / length) as f32);
                            normals.push(values);
                        }
                        normal_count += 1;
                        if normal_count > MAX_VERTICES {
                            return Err(fail("normal limit exceeded"));
                        }
                    }
                }
            }
            "f" => {
                if words.len() != 4 {
                    return Err(fail(
                        "only triangle faces are supported; triangulate before export",
                    ));
                }
                if mesh.indices.len() / 3 >= MAX_TRIANGLES {
                    return Err(fail("triangle limit exceeded"));
                }
                let mut triangle = [[0.0; 3]; 3];
                let mut triangle_uvs = [[0.0; 2]; 3];
                for (i, word) in words[1..].iter().enumerate() {
                    let parts: Vec<_> = word.split('/').collect();
                    if parts.is_empty() || parts.len() > 3 {
                        return Err(fail("invalid face index syntax"));
                    }
                    let index = obj_index(parts[0], positions.len()).map_err(|e| fail(&e.0))?;
                    triangle[i] = positions[index];
                    if parts.len() >= 2 && !parts[1].is_empty() {
                        let uv_index =
                            obj_index(parts[1], textures.len()).map_err(|e| fail(&e.0))?;
                        triangle_uvs[i] = textures[uv_index];
                    } else {
                        complete_uvs = false;
                    }
                    if parts.len() == 3 {
                        if parts[2].is_empty() {
                            return Err(fail("missing normal index"));
                        }
                        let normal_index =
                            obj_index(parts[2], normal_count).map_err(|e| fail(&e.0))?;
                        if policy == MeshNormalPolicy::AuthoredWhenComplete {
                            authored_normals.push(normals[normal_index]);
                        }
                    } else {
                        corners_without_normals = true;
                        if parts.len() == 2 && parts[1].is_empty() {
                            return Err(fail("missing texture index"));
                        }
                    }
                }
                let normal = triangle_normal(triangle)
                    .ok_or_else(|| fail("degenerate triangle has no finite surface normal"))?;
                expanded_uvs.extend(triangle_uvs);
                for position in triangle {
                    mesh.indices.push(mesh.vertices.len() as u32);
                    mesh.vertices.push(Vertex { position, normal });
                }
            }
            "o" | "g" | "s" => (), // object/group/smoothing metadata only
            "mtllib" | "usemtl" => {
                return Err(fail(
                    "materials/textures are unsupported; export OBJ without materials",
                ));
            }
            _ => return Err(fail(&format!("unsupported OBJ directive {directive:?}"))),
        }
    }
    if policy == MeshNormalPolicy::AuthoredWhenComplete && !authored_normals.is_empty() {
        if corners_without_normals {
            return Err(error("OBJ authored normals must cover every face corner or be absent from all face corners"));
        }
        for (vertex, normal) in mesh.vertices.iter_mut().zip(authored_normals) {
            vertex.normal = normal;
        }
    }
    if complete_uvs {
        mesh.tangents = Some(compute_mesh_tangents(
            &mesh.vertices,
            &mesh.indices,
            &expanded_uvs,
        ));
        mesh.texcoords = Some(expanded_uvs);
    }
    validate_mesh(&mesh)?;
    Ok(mesh)
}
fn obj_index(word: &str, count: usize) -> Result<usize, AssetError> {
    let value = word
        .parse::<i64>()
        .map_err(|_| error("invalid face index"))?;
    let index = if value > 0 {
        value - 1
    } else {
        count as i64 + value
    };
    if value == 0 || index < 0 || index >= count as i64 {
        return Err(error("face index is zero, forward or out of range"));
    }
    Ok(index as usize)
}

#[cfg(test)]
mod tests {
    #[test]
    fn resource_identity_pins_id_bytes_and_import_interpretation() {
        use super::*;
        let closure = |id: &str, bytes: &[u8], policy| {
            resource_identity(&BTreeMap::from([(
                id.into(),
                ResourcePin::mesh(bytes, policy),
            )]))
        };
        let flat = closure("mesh", b"triangle", MeshNormalPolicy::Flat);
        assert_ne!(flat, empty_resource_identity());
        assert_ne!(flat, closure("other", b"triangle", MeshNormalPolicy::Flat));
        assert_ne!(flat, closure("mesh", b"changed", MeshNormalPolicy::Flat));
        assert_ne!(
            flat,
            closure("mesh", b"triangle", MeshNormalPolicy::AuthoredWhenComplete)
        );
        assert_ne!(
            resource_identity(&BTreeMap::from([(
                "image".into(),
                ResourcePin::texture(b"same", TextureRole::BaseColor)
            )])),
            resource_identity(&BTreeMap::from([(
                "image".into(),
                ResourcePin::texture(b"same", TextureRole::Roughness)
            )]))
        );
    }

    // Export must preserve the editor's accepted source/catalog identity without
    // touching project state or pulling unrelated catalog assets into a package.
    #[test]
    fn export_snapshot_reads_only_accepted_sources_without_project_writes() {
        use super::*;

        fn files(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
            let mut result = BTreeMap::new();
            for entry in fs::read_dir(root).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    result.extend(files(&path));
                } else {
                    result.insert(
                        path.clone(),
                        (
                            fs::read(&path).unwrap(),
                            path.metadata().unwrap().modified().unwrap(),
                        ),
                    );
                }
            }
            result
        }

        const TRIANGLE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("mesh.obj");
        let catalog = root.path().join(REGISTRY);
        fs::write(&source, TRIANGLE).unwrap();
        fs::write(root.path().join("unrelated.obj"), TRIANGLE).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        store.import("triangle", "mesh.obj").unwrap();
        store.import("unrelated", "unrelated.obj").unwrap();
        fs::remove_file(root.path().join("unrelated.obj")).unwrap();
        let selected = BTreeSet::from(["triangle".into()]);
        let original_mesh = store.mesh_snapshots()["triangle"].clone();
        let baseline = fs::read(&catalog).unwrap();
        // Capture is metadata-only even when the entire on-disk input is absent.
        fs::remove_file(&source).unwrap();
        fs::remove_file(&catalog).unwrap();
        let snapshot = store.export_snapshot(&selected).unwrap();
        assert_eq!(snapshot.revision(), store.revision());
        fs::write(&source, TRIANGLE).unwrap();
        fs::write(&catalog, &baseline).unwrap();
        assert!(store
            .export_snapshot(&BTreeSet::from(["unknown".into()]))
            .is_err());

        let before = files(root.path());
        // A held lock also proves reads do not reopen AssetStore or acquire it.
        let held = lock(root.path()).unwrap();
        assert_eq!(
            snapshot.clone().read_sources().unwrap(),
            BTreeMap::from([("triangle".into(), TRIANGLE.as_bytes().to_vec())])
        );
        drop(held);
        assert_eq!(files(root.path()), before);

        // Streaming callbacks may only write disposable staging: both consumer
        // failure and a catalog change at the end must invalidate publication.
        assert_eq!(snapshot.source_ids().collect::<Vec<_>>(), ["triangle"]);
        let mut visited = 0;
        let failed = snapshot
            .read_verified_sources(|_, bytes| {
                visited += 1;
                assert_eq!(bytes, TRIANGLE.as_bytes());
                Err(error("staging write failed"))
            })
            .unwrap_err();
        assert_eq!(visited, 1);
        assert_eq!(failed.to_string(), "staging write failed");
        assert_eq!(files(root.path()), before);
        let late_change = snapshot
            .read_verified_sources(|_, _| {
                fs::write(&catalog, b"external catalog change")?;
                Ok(())
            })
            .unwrap_err();
        assert!(late_change.to_string().contains("catalog changed"));
        fs::write(&catalog, &baseline).unwrap();
        // The fixture intentionally wrote this file, so its mtime changed.
        assert_eq!(fs::read(&catalog).unwrap(), baseline);

        let changed = TRIANGLE.replace("v 1 0 0", "v 2 0 0");
        fs::write(&source, &changed).unwrap();
        let before_failure = files(root.path());
        assert!(snapshot
            .read_sources()
            .unwrap_err()
            .to_string()
            .contains("Refresh"));
        assert!(Arc::ptr_eq(
            &original_mesh,
            &store.mesh_snapshots()["triangle"]
        ));
        assert_eq!(files(root.path()), before_failure);

        store.refresh("triangle").unwrap();
        let refreshed = store.export_snapshot(&selected).unwrap();
        assert_eq!(refreshed.revision(), snapshot.revision() + 1);
        assert_eq!(
            refreshed.read_sources().unwrap()["triangle"],
            changed.as_bytes()
        );
        // Even semantically identical external catalog edits conflict: exact
        // baseline bytes, rather than only the revision, are authoritative.
        let mut external = fs::read(&catalog).unwrap();
        external.push(b'\n');
        fs::write(&catalog, external).unwrap();
        let before_conflict = files(root.path());
        assert!(refreshed
            .read_sources()
            .unwrap_err()
            .to_string()
            .contains("reopen"));
        assert_eq!(files(root.path()), before_conflict);
    }

    #[test]
    fn packaged_mesh_checks_encoding_policy_and_geometry() {
        use super::*;
        let mesh = parse_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let policy = MeshNormalPolicy::AuthoredWhenComplete;
        let mut packed = encode_packaged_mesh(&mesh).unwrap();
        assert_eq!(decode_packaged_mesh(&packed, policy).unwrap(), mesh);
        assert!(decode_packaged_mesh(&packed, MeshNormalPolicy::Flat).is_err());
        assert!(decode_cache(&packed, PACKAGE_SOURCE_HASH, policy.cache_version()).is_err());
        assert!(decode_packaged_mesh(&packed[..packed.len() - 1], policy).is_err());

        let last_index = packed.len() - 4;
        packed[last_index..].copy_from_slice(&3u32.to_le_bytes());
        assert!(decode_packaged_mesh(&packed, policy)
            .unwrap_err()
            .0
            .contains("checksum"));
        let checksum = cache_checksum(&packed);
        packed[CACHE_SEMANTIC_BYTES..CACHE_HEADER_BYTES].copy_from_slice(&checksum);
        assert!(decode_packaged_mesh(&packed, policy)
            .unwrap_err()
            .0
            .contains("geometry"));

        packed[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode_packaged_mesh(&packed, policy)
            .unwrap_err()
            .0
            .contains("counts"));
    }

    // Supported old derived/catalog bytes remain usable, but cannot conceal UVs
    // discarded by the old importer when exact accepted source is available.
    #[test]
    fn uv_seams_and_old_cache_catalog_migration() {
        use super::*;
        let source = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvt 2 1\nf 1/1 2/2 3/3\nf 1/-1 2/-2 3/-3\n";
        let mapped = parse_obj(source).unwrap();
        assert_eq!(
            mapped.texcoords.as_ref().unwrap(),
            &[[0., 0.], [1., 0.], [0., 1.], [2., 1.], [0., 1.], [1., 0.]]
        );
        assert_eq!(mapped.vertices[0].position, mapped.vertices[3].position);
        assert_eq!(mapped.payload_bytes(), 6 * 52);
        let partial = parse_obj(
            &String::from_utf8(source.to_vec())
                .unwrap()
                .replace("1/-1", "1")
                .into_bytes(),
        )
        .unwrap();
        assert!(partial.texcoords.is_none());
        assert!(partial.uv_diagnostic().is_some());
        let mut invalid = mapped.clone();
        invalid.texcoords.as_mut().unwrap().pop();
        assert!(validate_mesh(&invalid).is_err());
        let hash = digest(source);
        assert_eq!(
            decode_cache(&encode_cache(&hash, &mapped).unwrap(), &hash, 3).unwrap(),
            mapped
        );
        let legacy = Mesh {
            vertices: mapped.vertices.clone(),
            indices: mapped.indices.clone(),
            texcoords: None,
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        };
        assert!(!serde_json::to_string(&legacy)
            .unwrap()
            .contains("texcoords"));
        let mut v2 = encode_cache(&hash, &legacy).unwrap();
        v2[8..12].copy_from_slice(&2u32.to_le_bytes());
        let sum = cache_checksum(&v2);
        v2[CACHE_SEMANTIC_BYTES..CACHE_HEADER_BYTES].copy_from_slice(&sum);
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("mesh.obj"), source).unwrap();
        let directory = root.path().join(".rot-cache/meshes");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(format!("v2-{hash}.bin")), &v2).unwrap();
        let catalog = serde_json::to_vec(
            &serde_json::json!({"format":"rot-assets", "version":1, "revision":7,
            "assets":{"mesh":{"source":"mesh.obj", "hash":hash}}}),
        )
        .unwrap();
        fs::write(root.path().join(REGISTRY), &catalog).unwrap();
        let upgraded = AssetStore::open(root.path()).unwrap();
        assert_eq!(upgraded.mesh("mesh"), Some(&mapped));
        assert_eq!(upgraded.revision(), 7);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), catalog);
        assert_eq!(
            fs::read(directory.join(format!("v2-{hash}.bin"))).unwrap(),
            v2
        );
        fs::remove_file(directory.join(format!("v3-{hash}.bin"))).unwrap();
        fs::remove_file(root.path().join("mesh.obj")).unwrap();
        assert_eq!(
            AssetStore::open(root.path()).unwrap().mesh("mesh"),
            Some(&legacy)
        );
        let mut wrong_label: serde_json::Value = serde_json::from_slice(&catalog).unwrap();
        wrong_label["assets"]["mesh"]["kind"] = serde_json::json!("mesh");
        fs::write(
            root.path().join(REGISTRY),
            serde_json::to_vec(&wrong_label).unwrap(),
        )
        .unwrap();
        assert!(AssetStore::open(root.path()).is_err());

        // Catalog policy is immutable per ID. Old catalog2 bytes mean Flat even
        // when authored normals exist; a second ID can explicitly opt in.
        let source = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 0 2 0\nf 1//1 2//1 3//1\n";
        let hash = digest(source);
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("mesh.obj"), source).unwrap();
        let old = serde_json::json!({"format":"rot-assets", "version":2, "revision":4,
            "assets":{"flat":{"kind":"mesh", "source":"mesh.obj", "hash":hash}}});
        let old_bytes = serde_json::to_vec(&old).unwrap();
        fs::write(root.path().join(REGISTRY), &old_bytes).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        assert_eq!(store.mesh("flat").unwrap().vertices[0].normal, [0., 0., 1.]);
        assert_eq!(
            store.inspect()[0].mesh_normal_policy,
            Some(MeshNormalPolicy::Flat)
        );
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), old_bytes);
        let flat_arc = store.mesh_snapshots()["flat"].clone();
        assert!(store
            .import_mesh_at(
                3,
                "smooth",
                "mesh.obj",
                MeshNormalPolicy::AuthoredWhenComplete
            )
            .is_err());
        let info = store
            .import_mesh_at(
                4,
                "smooth",
                "mesh.obj",
                MeshNormalPolicy::AuthoredWhenComplete,
            )
            .unwrap();
        assert_eq!(
            info.mesh_normal_policy,
            Some(MeshNormalPolicy::AuthoredWhenComplete)
        );
        assert_eq!(
            store.mesh("smooth").unwrap().vertices[0].normal,
            [0., 1., 0.]
        );
        assert!(Arc::ptr_eq(&flat_arc, &store.mesh_snapshots()["flat"]));
        assert!(store
            .import_mesh(
                "duplicate",
                "mesh.obj",
                MeshNormalPolicy::AuthoredWhenComplete
            )
            .is_err());
        assert!(store.rename("smooth", "renamed.obj").is_err());
        let snapshot = store
            .export_snapshot(&BTreeSet::from(["flat".into(), "smooth".into()]))
            .unwrap();
        assert_eq!(
            snapshot.mesh_normal_policy("flat"),
            Some(MeshNormalPolicy::Flat)
        );
        assert_eq!(
            snapshot.mesh_normal_policy("smooth"),
            Some(MeshNormalPolicy::AuthoredWhenComplete)
        );
        let catalog = fs::read(root.path().join(REGISTRY)).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&catalog).unwrap()["version"],
            4
        );
        let directory = root.path().join(".rot-cache/meshes");
        let v3 = fs::read(directory.join(format!("v3-{hash}.bin"))).unwrap();
        let v4 = fs::read(directory.join(format!("v4-{hash}.bin"))).unwrap();
        assert_eq!(
            AssetStore::open(root.path()).unwrap().mesh("smooth"),
            store.mesh("smooth")
        );
        fs::remove_file(directory.join(format!("v4-{hash}.bin"))).unwrap();
        fs::remove_file(root.path().join("mesh.obj")).unwrap();
        let missing = AssetStore::open(root.path()).unwrap();
        assert!(
            missing.mesh("smooth").is_none(),
            "flat cache cannot supply authored content"
        );
        assert!(missing.mesh("flat").is_some());
        fs::write(root.path().join("mesh.obj"), source).unwrap();
        let rebuilt = AssetStore::open(root.path()).unwrap();
        assert_eq!(rebuilt.mesh("smooth"), store.mesh("smooth"));
        assert_eq!(
            fs::read(directory.join(format!("v4-{hash}.bin"))).unwrap(),
            v4
        );
        assert_eq!(
            fs::read(directory.join(format!("v3-{hash}.bin"))).unwrap(),
            v3
        );
        let accepted = store.mesh_snapshots()["smooth"].clone();
        fs::write(
            root.path().join("mesh.obj"),
            String::from_utf8_lossy(source).replace("2//1", "2"),
        )
        .unwrap();
        let revision = store.revision();
        assert!(store.refresh("smooth").is_err());
        assert_eq!(store.revision(), revision);
        assert!(Arc::ptr_eq(&accepted, &store.mesh_snapshots()["smooth"]));
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), catalog);
        for version in [1, 2] {
            let mut invalid = old.clone();
            invalid["version"] = serde_json::json!(version);
            invalid["assets"]["flat"]["mesh_normal_policy"] =
                serde_json::json!("authored_when_complete");
            assert!(parse_registry(&serde_json::to_vec(&invalid).unwrap()).is_err());
        }
        let mut invalid: serde_json::Value = serde_json::from_slice(&catalog).unwrap();
        invalid["assets"]["smooth"]
            .as_object_mut()
            .unwrap()
            .remove("mesh_normal_policy");
        assert!(validate_registry(
            &parse_registry(&serde_json::to_vec(&invalid).unwrap()).unwrap()
        )
        .is_err());
        invalid["assets"]["smooth"]["mesh_normal_policy"] = serde_json::json!("unknown");
        assert!(parse_registry(&serde_json::to_vec(&invalid).unwrap()).is_err());
        for policy in [
            serde_json::Value::Null,
            serde_json::json!("flat"),
            serde_json::json!("authored_when_complete"),
        ] {
            let mut invalid: serde_json::Value = serde_json::from_slice(&catalog).unwrap();
            invalid["assets"]["texture"] = serde_json::json!({"kind":"texture", "source":"image.png", "hash":null, "mesh_normal_policy":policy});
            let bytes = serde_json::to_vec(&invalid).unwrap();
            fs::write(root.path().join(REGISTRY), &bytes).unwrap();
            assert!(AssetStore::open(root.path()).is_err());
            assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), bytes);
            assert_eq!(
                fs::read(directory.join(format!("v3-{hash}.bin"))).unwrap(),
                v3
            );
            assert_eq!(
                fs::read(directory.join(format!("v4-{hash}.bin"))).unwrap(),
                v4
            );
        }
        let mut legacy3: serde_json::Value = serde_json::from_slice(&catalog).unwrap();
        legacy3["version"] = serde_json::json!(3);
        let legacy3 = serde_json::to_vec(&legacy3).unwrap();
        fs::write(root.path().join(REGISTRY), &legacy3).unwrap();
        assert_eq!(
            AssetStore::open(root.path()).unwrap().inspect()[0].mesh_normal_policy,
            Some(MeshNormalPolicy::Flat)
        );
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), legacy3);
        for version in [1, 2, 3] {
            for role in [
                serde_json::Value::Null,
                serde_json::json!("base_color_srgb"),
                serde_json::json!("roughness_linear"),
            ] {
                let mut invalid: serde_json::Value = serde_json::from_slice(&catalog).unwrap();
                invalid["version"] = serde_json::json!(version);
                invalid["assets"]["flat"]["texture_role"] = role;
                let failure = parse_registry(&serde_json::to_vec(&invalid).unwrap()).unwrap_err();
                assert!(failure
                    .to_string()
                    .contains("texture_role requires asset catalog version 4"));
            }
        }
        for role in [
            serde_json::Value::Null,
            serde_json::json!("base_color_srgb"),
            serde_json::json!("roughness_linear"),
        ] {
            let mut invalid: serde_json::Value = serde_json::from_slice(&catalog).unwrap();
            invalid["assets"]["flat"]["texture_role"] = role;
            assert!(
                parse_registry(&serde_json::to_vec(&invalid).unwrap()).is_err(),
                "mesh must omit even null texture_role"
            );
        }
        for role in [
            None,
            Some(serde_json::Value::Null),
            Some(serde_json::json!("unknown")),
        ] {
            let mut invalid: serde_json::Value = serde_json::from_slice(&catalog).unwrap();
            invalid["assets"]["color"] =
                serde_json::json!({"kind":"texture", "source":"color.png", "hash":null});
            if let Some(role) = role {
                invalid["assets"]["color"]["texture_role"] = role;
            }
            assert!(parse_registry(&serde_json::to_vec(&invalid).unwrap())
                .and_then(|registry| validate_registry(&registry))
                .is_err());
        }
    }

    // One mixed-source case protects typed catalog transactions, immutable
    // texture last-good reopen and accepted-source export under source changes.
    #[test]
    fn texture_catalog_last_good_refresh_and_mixed_export() {
        use super::*;
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("mesh.obj"),
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        let first = texture::tests::png(
            1,
            1,
            png::ColorType::Rgb,
            png::BitDepth::Eight,
            &[12, 34, 56],
        );
        fs::write(root.path().join("color.png"), &first).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        store.import("mesh", "mesh.obj").unwrap();
        assert_eq!(
            store.import("color", "color.png").unwrap().kind,
            AssetKind::Texture
        );
        let old = store.texture_snapshots()["color"].clone();
        let revision = store.revision();
        let baseline = fs::read(root.path().join(REGISTRY)).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&baseline).unwrap()["version"],
            4
        );
        assert!(store.rename("color", "color.obj").is_err());
        assert!(!root.path().join("color.obj").exists());
        let ids = BTreeSet::from(["mesh".into(), "color".into()]);
        let snapshot = store.export_snapshot(&ids).unwrap();
        assert_eq!(snapshot.read_sources().unwrap()["color"], first);
        fs::write(root.path().join("color.png"), b"corrupt").unwrap();
        assert!(snapshot.read_sources().is_err());
        assert!(store.refresh("color").is_err());
        assert!(Arc::ptr_eq(&old, &store.texture_snapshots()["color"]));
        assert_eq!(store.revision(), revision);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), baseline);
        let mut reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.texture("color"), Some(old.as_ref()));
        let pending = reopened
            .inspect()
            .into_iter()
            .find(|i| i.id == "color")
            .unwrap();
        assert_eq!(
            pending.diagnostic.as_deref(),
            Some("Source changed; Refresh to validate and accept")
        );
        assert_eq!(reopened.revision(), revision);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), baseline);
        // Open reports unaccepted bytes without treating them as validated. Only
        // explicit Refresh produces a format diagnostic and may accept content.
        assert!(reopened
            .refresh("color")
            .unwrap_err()
            .to_string()
            .contains("PNG signature"));
        assert_eq!(reopened.texture("color"), Some(old.as_ref()));
        assert_eq!(reopened.revision(), revision);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), baseline);
        assert_eq!(
            reopened
                .inspect()
                .into_iter()
                .find(|i| i.id == "color")
                .unwrap()
                .status,
            AssetStatus::Invalid
        );
        fs::remove_file(root.path().join("color.png")).unwrap();
        assert_eq!(
            AssetStore::open(root.path()).unwrap().texture("color"),
            Some(old.as_ref())
        );
        // Filesystem failures retain their specific bounded-read diagnostics.
        fs::write(
            root.path().join("color.png"),
            vec![0; MAX_TEXTURE_SOURCE_BYTES + 1],
        )
        .unwrap();
        let oversized = AssetStore::open(root.path()).unwrap();
        let oversized_info = oversized
            .inspect()
            .into_iter()
            .find(|i| i.id == "color")
            .unwrap();
        assert_eq!(oversized_info.status, AssetStatus::Invalid);
        assert!(oversized_info.diagnostic.unwrap().contains("byte limit"));
        assert_eq!(oversized.texture("color"), Some(old.as_ref()));
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), baseline);
        // Repairing unchanged accepted bytes clears the prior failure, rebuilds
        // a missing cache and retains both Arc identity and catalog authority.
        fs::write(root.path().join("color.png"), &first).unwrap();
        let cache_directory = root.path().join(".rot-cache/textures");
        fs::remove_dir_all(&cache_directory).unwrap();
        let repaired = store.refresh("color").unwrap();
        assert_eq!(repaired.status, AssetStatus::Ready);
        assert!(repaired.diagnostic.is_none());
        assert!(Arc::ptr_eq(&old, &store.texture_snapshots()["color"]));
        assert_eq!(store.revision(), revision);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), baseline);
        let cache = cache_directory.join(format!("v1-{}.bin", digest(&first)));
        let cache_bytes = fs::read(&cache).unwrap();
        // Failed unchanged-content cache publication cannot report success or
        // change accepted state; a later same-content repair recovers status.
        fs::remove_file(&cache).unwrap();
        fs::create_dir(&cache).unwrap();
        assert!(store.refresh_at(revision - 1, "color").is_err());
        assert!(store.refresh("color").is_err());
        assert_eq!(store.revision(), revision);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), baseline);
        assert!(Arc::ptr_eq(&old, &store.texture_snapshots()["color"]));
        assert_eq!(
            store
                .inspect()
                .into_iter()
                .find(|i| i.id == "color")
                .unwrap()
                .status,
            AssetStatus::Invalid
        );
        fs::remove_dir(&cache).unwrap();
        assert_eq!(store.refresh("color").unwrap().status, AssetStatus::Ready);
        assert_eq!(fs::read(&cache).unwrap(), cache_bytes);
        assert!(Arc::ptr_eq(&old, &store.texture_snapshots()["color"]));
        assert_eq!(store.revision(), revision);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), baseline);
        let same = texture::tests::png(
            1,
            1,
            png::ColorType::Rgba,
            png::BitDepth::Eight,
            &[12, 34, 56, 255],
        );
        fs::write(root.path().join("color.png"), &same).unwrap();
        store.refresh("color").unwrap();
        assert_eq!(store.revision(), revision + 1);
        assert!(Arc::ptr_eq(&old, &store.texture_snapshots()["color"]));
        let changed = texture::tests::png(
            1,
            1,
            png::ColorType::Rgb,
            png::BitDepth::Eight,
            &[255, 0, 0],
        );
        fs::write(root.path().join("color.png"), &changed).unwrap();
        let mut changed_open = AssetStore::open(root.path()).unwrap();
        assert_eq!(changed_open.texture("color"), Some(old.as_ref()));
        let pending = changed_open
            .inspect()
            .into_iter()
            .find(|i| i.id == "color")
            .unwrap();
        assert_eq!(pending.status, AssetStatus::Invalid);
        assert_eq!(
            pending.diagnostic.as_deref(),
            Some("Source changed; Refresh to validate and accept")
        );
        let pending_revision = changed_open.revision();
        let pending_snapshot = changed_open.texture_snapshots()["color"].clone();
        assert_eq!(
            changed_open.refresh("color").unwrap().status,
            AssetStatus::Ready
        );
        assert_eq!(changed_open.revision(), pending_revision + 1);
        assert!(!Arc::ptr_eq(
            &pending_snapshot,
            &changed_open.texture_snapshots()["color"]
        ));
        assert_eq!(
            changed_open.texture("color").unwrap().mips[0].bytes,
            [255, 0, 0, 255]
        );
        store = changed_open;
        assert!(!Arc::ptr_eq(&old, &store.texture_snapshots()["color"]));
        assert_eq!(
            store.export_snapshot(&ids).unwrap().read_sources().unwrap()["color"],
            changed
        );
        fs::remove_dir_all(root.path().join(".rot-cache/textures")).unwrap();
        assert_eq!(
            AssetStore::open(root.path()).unwrap().texture("color"),
            store.texture("color")
        );
        // Matching catalog hash is insufficient when both source and last-good
        // cache were lost: restoring bytes must decode and repopulate a snapshot.
        fs::remove_dir_all(root.path().join(".rot-cache/textures")).unwrap();
        fs::remove_file(root.path().join("color.png")).unwrap();
        let mut unavailable = AssetStore::open(root.path()).unwrap();
        assert!(unavailable.texture("color").is_none());
        fs::write(root.path().join("color.png"), &changed).unwrap();
        let final_revision = unavailable.revision();
        assert_eq!(
            unavailable.refresh("color").unwrap().status,
            AssetStatus::Ready
        );
        assert_eq!(unavailable.revision(), final_revision);
        assert_eq!(unavailable.texture("color"), store.texture("color"));
        // No cache means no accepted payload: changed bytes, valid or corrupt,
        // remain visibly unresolved until explicit validation succeeds.
        fs::remove_dir_all(root.path().join(".rot-cache/textures")).unwrap();
        fs::write(root.path().join("color.png"), b"corrupt").unwrap();
        let mut unresolved = AssetStore::open(root.path()).unwrap();
        assert!(unresolved.texture("color").is_none());
        let unresolved_revision = unresolved.revision();
        let unresolved_baseline = fs::read(root.path().join(REGISTRY)).unwrap();
        let pending = unresolved
            .inspect()
            .into_iter()
            .find(|i| i.id == "color")
            .unwrap();
        assert_eq!(pending.status, AssetStatus::Invalid);
        assert_eq!(
            pending.diagnostic.as_deref(),
            Some("Source changed; Refresh to validate and accept")
        );
        assert!(unresolved.refresh("color").is_err());
        assert!(unresolved.texture("color").is_none());
        assert_eq!(unresolved.revision(), unresolved_revision);
        assert_eq!(
            fs::read(root.path().join(REGISTRY)).unwrap(),
            unresolved_baseline
        );
        fs::write(root.path().join("color.png"), &first).unwrap();
        let mut unresolved = AssetStore::open(root.path()).unwrap();
        assert!(unresolved.texture("color").is_none());
        assert_eq!(unresolved.revision(), unresolved_revision);
        assert_eq!(
            unresolved.refresh("color").unwrap().status,
            AssetStatus::Ready
        );
        assert_eq!(unresolved.revision(), unresolved_revision + 1);
        assert_eq!(unresolved.texture("color"), Some(old.as_ref()));
        // Rename changes location only, so an oversized/corrupt source remains
        // renameable without silently accepting or decoding its changed bytes.
        let accepted = unresolved.texture_snapshots()["color"].clone();
        let accepted_hash = unresolved
            .inspect()
            .into_iter()
            .find(|i| i.id == "color")
            .unwrap()
            .hash;
        fs::write(
            root.path().join("color.png"),
            vec![0; MAX_TEXTURE_SOURCE_BYTES + 1],
        )
        .unwrap();
        let renamed = unresolved.rename("color", "moved.png").unwrap();
        assert_eq!(renamed.hash, accepted_hash);
        assert!(Arc::ptr_eq(
            &accepted,
            &unresolved.texture_snapshots()["color"]
        ));
        assert!(!root.path().join("color.png").exists());
        assert_eq!(
            fs::metadata(root.path().join("moved.png")).unwrap().len(),
            (MAX_TEXTURE_SOURCE_BYTES + 1) as u64
        );

        // Genuine Catalog3 color/cache1 remains byte-identical on open and
        // unchanged Refresh; a new ID explicitly selects the second role.
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("shared.png"), &first).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        store.import("color", "shared.png").unwrap();
        let mut legacy: serde_json::Value =
            serde_json::from_slice(&fs::read(root.path().join(REGISTRY)).unwrap()).unwrap();
        legacy["version"] = serde_json::json!(3);
        legacy["assets"]["color"]
            .as_object_mut()
            .unwrap()
            .remove("texture_role");
        let legacy = serde_json::to_vec(&legacy).unwrap();
        fs::write(root.path().join(REGISTRY), &legacy).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        assert_eq!(
            store.inspect()[0].texture_role,
            Some(TextureRole::BaseColor)
        );
        let old = store.texture_snapshots()["color"].clone();
        let revision = store.revision();
        store.refresh("color").unwrap();
        assert_eq!(store.revision(), revision);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), legacy);
        let caches = root.path().join(".rot-cache/textures");
        let old_color_cache = fs::read(caches.join(format!("v1-{}.bin", digest(&first)))).unwrap();
        assert_eq!(old_color_cache, cache_bytes);
        let info = store
            .import_texture("roughness", "shared.png", TextureRole::Roughness)
            .unwrap();
        assert_eq!(info.texture_role, Some(TextureRole::Roughness));
        assert!(Arc::ptr_eq(&old, &store.texture_snapshots()["color"]));
        assert_eq!(store.texture("roughness").unwrap().mips[0].bytes, [12]);
        assert_eq!(
            store
                .texture_snapshots()
                .values()
                .map(|texture| texture.payload_bytes())
                .sum::<usize>(),
            5
        );
        assert!(store.import("duplicate", "shared.png").is_err());
        assert!(store
            .import_texture("duplicate", "shared.png", TextureRole::Roughness)
            .is_err());
        assert!(store
            .import_texture("wrong", "mesh.obj", TextureRole::Roughness)
            .is_err());
        assert!(store.rename("color", "renamed.png").is_err());
        let ids = BTreeSet::from(["color".into(), "roughness".into()]);
        let snapshot = store.export_snapshot(&ids).unwrap();
        assert_eq!(snapshot.texture_role("color"), Some(TextureRole::BaseColor));
        assert_eq!(
            snapshot.texture_role("roughness"),
            Some(TextureRole::Roughness)
        );
        assert_eq!(snapshot.texture_role("missing"), None);
        assert_eq!(snapshot.read_sources().unwrap().len(), 2);
        let catalog = fs::read(root.path().join(REGISTRY)).unwrap();
        let data_path = caches.join(format!("v2-{}.bin", digest(&first)));
        let data_cache = fs::read(&data_path).unwrap();
        assert_eq!(
            fs::read(caches.join(format!("v1-{}.bin", digest(&first)))).unwrap(),
            old_color_cache
        );
        fs::remove_file(&data_path).unwrap();
        fs::remove_file(root.path().join("shared.png")).unwrap();
        let missing = AssetStore::open(root.path()).unwrap();
        assert!(missing.texture("color").is_some());
        assert!(
            missing.texture("roughness").is_none(),
            "color cache cannot supply data pixels"
        );
        fs::write(root.path().join("shared.png"), &first).unwrap();
        let rebuilt = AssetStore::open(root.path()).unwrap();
        assert_eq!(rebuilt.texture("roughness"), store.texture("roughness"));
        assert_eq!(fs::read(&data_path).unwrap(), data_cache);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), catalog);
        let old_data = store.texture_snapshots()["roughness"].clone();
        fs::write(root.path().join("shared.png"), &changed).unwrap();
        store.refresh("roughness").unwrap();
        assert!(Arc::ptr_eq(&old, &store.texture_snapshots()["color"]));
        assert!(!Arc::ptr_eq(
            &old_data,
            &store.texture_snapshots()["roughness"]
        ));
        assert_eq!(store.texture("roughness").unwrap().mips[0].bytes, [255]);
        assert!(store.export_snapshot(&ids).unwrap().read_sources().is_err());
        assert!(store
            .export_snapshot(&BTreeSet::from(["roughness".into()]))
            .unwrap()
            .read_sources()
            .is_ok());
        let accepted = store.texture_snapshots()["roughness"].clone();
        let revision = store.revision();
        let catalog = fs::read(root.path().join(REGISTRY)).unwrap();
        fs::write(root.path().join("shared.png"), b"corrupt").unwrap();
        assert!(store.refresh("roughness").is_err());
        assert_eq!(store.revision(), revision);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), catalog);
        assert!(Arc::ptr_eq(
            &accepted,
            &store.texture_snapshots()["roughness"]
        ));

        // Count bytes for distinct asset identities, even if the same decoded
        // allocation serves several identities in this fixture.
        let root = tempfile::tempdir().unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let mut mips = Vec::new();
        for edge in (0..=12).rev().map(|power| 1u32 << power) {
            mips.push(TextureMip {
                width: edge,
                height: edge,
                bytes: vec![128; edge as usize * edge as usize * 4],
            });
        }
        let texture = Arc::new(Texture {
            sampling: Default::default(),
            role: TextureRole::BaseColor,
            format: TextureFormat::Rgba8Srgb,
            width: 4096,
            height: 4096,
            mips,
        });
        for i in 0..6 {
            store.textures.insert(format!("color-{i}"), texture.clone());
        }
        assert_eq!(
            store
                .texture_snapshots()
                .values()
                .map(|texture| texture.payload_bytes())
                .sum::<usize>(),
            MAX_TEXTURE_RESOLVED_BYTES - 8
        );
        let ready = texture::tests::png(
            1,
            1,
            png::ColorType::Grayscale,
            png::BitDepth::Eight,
            &[128],
        );
        fs::write(root.path().join("ready.png"), ready).unwrap();
        store
            .import_texture("ready", "ready.png", TextureRole::Roughness)
            .unwrap();
        let before = fs::read(root.path().join(REGISTRY)).unwrap();
        let revision = store.revision();
        let accepted = store.texture_snapshots()["ready"].clone();
        let tiny = texture::tests::png(
            8,
            1,
            png::ColorType::Grayscale,
            png::BitDepth::Eight,
            &[128; 8],
        );
        fs::write(root.path().join("overflow.png"), tiny).unwrap();
        assert!(store
            .import_texture("overflow", "overflow.png", TextureRole::Roughness)
            .unwrap_err()
            .to_string()
            .contains("512 MiB"));
        assert_eq!(store.revision(), revision);
        assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), before);
        assert!(Arc::ptr_eq(&accepted, &store.texture_snapshots()["ready"]));
    }

    // File close alone does not end an advisory lock with duplicated/inherited
    // descriptors. Scope exit must explicitly unlock the shared description.
    #[test]
    fn asset_lock_scope_unlocks_with_live_duplicate_descriptor() {
        let root = tempfile::tempdir().unwrap();
        let held = super::lock(root.path()).unwrap();
        let duplicate = held.0.try_clone().unwrap();
        assert!(super::lock(root.path())
            .unwrap_err()
            .to_string()
            .contains("Busy"));
        drop(held);
        let _next = super::lock(root.path()).unwrap();
        drop(duplicate);
    }

    /// Undo of a file while a scan reads the project waits for the scan; one
    /// that goes on is still told, and nothing is written.
    #[test]
    fn a_short_write_waits_for_a_scan_that_is_nearly_done() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("Assets")).unwrap();
        let terrain = |first: u16| {
            let ground = crate::terrain::Terrain {
                size: [8.0, 8.0],
                height: 4.0,
                columns: 2,
                rows: 2,
                heights: vec![first, 0, 0, 0],
                weights: None,
                holes: None,
            };
            ground.to_bytes().unwrap()
        };
        let (before, after) = (terrain(0), terrain(9));
        let path = root.path().join("Assets/Hill.terrain");
        std::fs::write(&path, &before).unwrap();
        let publish = || {
            crate::terrain::publish_project_terrain(
                root.path(),
                "Assets/Hill.terrain",
                &before,
                &after,
            )
        };
        let held = super::lock(root.path()).unwrap();
        assert!(publish().unwrap_err().to_string().contains("Busy"));
        assert_eq!(std::fs::read(&path).unwrap(), before);

        let (started, begin) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let write = scope.spawn(|| {
                started.send(()).unwrap();
                publish()
            });
            begin.recv().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(held);
            write.join().unwrap().unwrap();
        });
        assert_eq!(std::fs::read(&path).unwrap(), after);
    }

    #[test]
    fn tangents_are_computed_validated_and_cached_backwards_compatibly() {
        use super::*;

        let source = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n";
        let mesh = parse_obj(source).unwrap();
        assert!(mesh.has_complete_uvs());
        assert!(mesh.has_complete_tangents());
        let tangents = mesh.tangents.as_ref().unwrap();
        assert_eq!(tangents.len(), mesh.vertices.len());
        assert_eq!(tangents[0], [1.0, 0.0, 0.0, 1.0]);
        for (vertex, tangent) in mesh.vertices.iter().zip(tangents) {
            let len_sq =
                tangent[0] * tangent[0] + tangent[1] * tangent[1] + tangent[2] * tangent[2];
            assert!((len_sq - 1.0).abs() < 1e-4);
            let dot = vertex.normal[0] * tangent[0]
                + vertex.normal[1] * tangent[1]
                + vertex.normal[2] * tangent[2];
            assert!(
                dot.abs() < 1e-4,
                "tangent must be orthogonal to normal: {dot}"
            );
            assert!(tangent[3] == 1.0 || tangent[3] == -1.0);
        }

        // Validation rejects mismatched count, zero tangent, and invalid handedness.
        let mut bad = mesh.clone();
        bad.tangents.as_mut().unwrap().pop();
        assert!(validate_mesh(&bad).is_err());
        let mut zero_t = mesh.clone();
        zero_t.tangents.as_mut().unwrap()[0] = [0.0, 0.0, 0.0, 1.0];
        assert!(validate_mesh(&zero_t).is_err());
        let mut bad_w = mesh.clone();
        bad_w.tangents.as_mut().unwrap()[0][3] = 0.5;
        assert!(validate_mesh(&bad_w).is_err());

        // Binary cache roundtrips tangents (bit 30) and decodes v3 caches without tangents.
        let hash = digest(source);
        let encoded = encode_cache(&hash, &mesh).unwrap();
        assert_eq!(decode_cache(&encoded, &hash, 3).unwrap(), mesh);

        let no_tangents = Mesh {
            tangents: None,
            ..mesh.clone()
        };
        let encoded_no_t = encode_cache(&hash, &no_tangents).unwrap();
        assert_eq!(decode_cache(&encoded_no_t, &hash, 3).unwrap(), no_tangents);

        // Verify lifted cap above old 32,768 triangle limit works.
        let mut large = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
        large.push_str(&"f 1 2 3\n".repeat(40_000));
        let large_mesh = parse_obj(large.as_bytes()).unwrap();
        assert_eq!(large_mesh.indices.len(), 40_000 * 3);
    }

    #[test]
    fn skin_attributes_are_validated_cached_and_packaged_backwards_compatibly() {
        use super::*;

        let source = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n";
        let base_mesh = parse_obj(source).unwrap();
        let skinned = Mesh {
            skin_joints: Some(vec![[0, 1, 0, 0], [1, 2, 0, 0], [2, 0, 0, 0]]),
            colors: None,
            skin_weights: Some(vec![
                [0.75, 0.25, 0.0, 0.0],
                [0.5, 0.5, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
            ]),
            ..base_mesh.clone()
        };
        assert!(skinned.has_complete_skinning());
        validate_mesh(&skinned).unwrap();

        // Validation rejects incomplete pairs, wrong length, non-finite, negative, or zero-sum weights.
        let mut only_joints = skinned.clone();
        only_joints.skin_weights = None;
        assert!(validate_mesh(&only_joints).is_err());

        let mut bad_len = skinned.clone();
        bad_len.skin_joints.as_mut().unwrap().pop();
        assert!(validate_mesh(&bad_len).is_err());

        let mut neg_weight = skinned.clone();
        neg_weight.skin_weights.as_mut().unwrap()[0] = [1.5, -0.5, 0.0, 0.0];
        assert!(validate_mesh(&neg_weight).is_err());

        let mut zero_weight = skinned.clone();
        zero_weight.skin_weights.as_mut().unwrap()[1] = [0.0, 0.0, 0.0, 0.0];
        assert!(validate_mesh(&zero_weight).is_err());

        // Binary cache roundtrip (bit 29) and packaged mesh roundtrip preserve joints and weights.
        let hash = digest(source);
        let encoded = encode_cache(&hash, &skinned).unwrap();
        assert_eq!(decode_cache(&encoded, &hash, 3).unwrap(), skinned);

        let packaged = encode_packaged_mesh(&skinned).unwrap();
        let unpacked =
            decode_packaged_mesh(&packaged, MeshNormalPolicy::AuthoredWhenComplete).unwrap();
        assert_eq!(unpacked, skinned);
    }
}
