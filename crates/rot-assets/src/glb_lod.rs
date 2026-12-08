//! Generated levels of detail for a model's unskinned meshes.
//!
//! A model's sidecar lists up to three triangle ratios. Each unskinned mesh
//! node gains one simplified mesh per ratio, named by its level, unless the
//! level keeps 90% or more of the triangles of the level before it. The
//! simplified meshes are kept in the project's cook cache, keyed by the
//! source mesh and the ratio, so reopening a project reads them back.

use super::{
    cook_cache::{self, CookCache},
    decode_packaged_mesh, encode_packaged_mesh, error,
    glb::{self, DecodedModel, ModelResource},
    simplify, AssetError, Mesh, MeshNormalPolicy, Payload, MAX_PACKAGED_MESH_BYTES,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The most generated levels a model can ask for.
pub const MAX_MODEL_LODS: usize = 3;
/// The Inspector's Triangles % for each new level.
pub const DEFAULT_LOD_RATIOS: [f32; MAX_MODEL_LODS] = [0.5, 0.25, 0.125];

/// The fraction of the source triangles one generated level keeps.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LodRatio(pub f32);
impl PartialEq for LodRatio {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}
impl Eq for LodRatio {}

/// None to three ratios, each above 0 and below 1, strictly descending.
pub fn validate_lods(lods: &[LodRatio]) -> Result<(), AssetError> {
    let mut previous = 1.0;
    if lods.len() > MAX_MODEL_LODS {
        return Err(error(format!(
            "A model has at most {MAX_MODEL_LODS} generated LODs."
        )));
    }
    for ratio in lods {
        if !(ratio.0 > 0.0 && ratio.0 < previous) {
            return Err(error(
                "LOD triangle ratios must be above 0, below 1 and each below the one before.",
            ));
        }
        previous = ratio.0;
    }
    Ok(())
}

/// The resource ID of one generated level. Levels are numbered from 1 in
/// the sidecar's order, so a level keeps its ID when its ratio changes.
fn lod_id(model: &str, path: &str, level: usize) -> String {
    // A node name never holds a control character, so no node path collides.
    glb::resource_id(model, "mesh", &format!("{path}\u{1f}lod{level}"))
}

fn simplified(
    cache: Option<&CookCache<'_>>,
    source: &[u8],
    mesh: &Mesh,
    ratio: LodRatio,
) -> Result<Mesh, AssetError> {
    let target = ((simplify::triangle_count(mesh) as f64) * f64::from(ratio.0)).round() as usize;
    let mut digest = Sha256::new();
    digest.update(b"rot-generated-lod-v1");
    cook_cache::field(&mut digest, source);
    digest.update(ratio.0.to_bits().to_le_bytes());
    let key: [u8; 32] = digest.finalize().into();
    let policy = MeshNormalPolicy::AuthoredWhenComplete;
    if let Some(mesh) = cache
        .and_then(|cache| cache.read(cook_cache::Artifact::Mesh, key, MAX_PACKAGED_MESH_BYTES))
        .and_then(|bytes| decode_packaged_mesh(&bytes, policy).ok())
    {
        return Ok(mesh);
    }
    let level = simplify::simplify(mesh, target.max(1));
    if let Some(cache) = cache {
        cache.write(
            cook_cache::Artifact::Mesh,
            key,
            &encode_packaged_mesh(&level)?,
        );
    }
    Ok(level)
}

/// Record `lods` on the model and add each unskinned mesh node's levels.
pub(super) fn apply_lods(
    decoded: &mut DecodedModel,
    lods: &[LodRatio],
    cache: Option<&CookCache<'_>>,
) -> Result<(), AssetError> {
    validate_lods(lods)?;
    decoded.info.lods = lods.to_vec();
    if lods.is_empty() {
        return Ok(());
    }
    let mut left_out = [0usize; MAX_MODEL_LODS];
    let model = decoded.info.id.clone();
    for (path, node) in &mut decoded.info.nodes {
        let Some(mesh_id) = &node.mesh_id else {
            continue;
        };
        if node.skin.is_some() {
            continue;
        }
        let Some(Payload::Mesh(mesh)) = decoded.resources.get(mesh_id).map(|r| &r.payload) else {
            continue;
        };
        if mesh.skin_joints.is_some() || mesh.skin_weights.is_some() {
            continue;
        }
        let source = encode_packaged_mesh(mesh)?;
        let mut previous = simplify::triangle_count(mesh);
        let mut levels = Vec::new();
        for (index, &ratio) in lods.iter().enumerate() {
            let level = simplified(cache, &source, mesh, ratio)?;
            let count = simplify::triangle_count(&level);
            if count * 10 >= previous * 9 {
                left_out[index] += 1;
                continue;
            }
            previous = count;
            levels.push((lod_id(&model, path, index + 1), level));
        }
        for (id, level) in levels {
            node.lod_mesh_ids.push(id.clone());
            decoded
                .resources
                .insert(id, ModelResource::generated(Payload::Mesh(level)));
        }
    }
    for (index, count) in left_out.into_iter().enumerate() {
        if count > 0 {
            decoded.info.warnings.push(format!(
                "LOD {} left out of {count} mesh(es): it keeps 90% or more of the triangles of the level before.",
                index + 1
            ));
        }
    }
    Ok(())
}
