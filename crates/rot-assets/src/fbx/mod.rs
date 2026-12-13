//! FBX import written in this repository: binary FBX to a packed GLB.
//!
//! The GLB is the import candidate, so storage, hashing, reopen, Refresh and
//! Build treat an FBX model exactly like a GLB one. The conversion is
//! deterministic: the same FBX and textures give the same bytes.
use super::{error, AssetError};

mod container;
mod geometry;
mod scene;
mod skin;
mod to_glb;

/// `asset.extras` member carrying the FBX reader's warnings into the GLB,
/// so a reopened model reports what its import reported.
pub(super) const WARNINGS_KEY: &str = "rotFbxWarnings";

/// Whether a project source is read by this module.
pub(super) fn is_fbx(source: &str) -> bool {
    source.ends_with(".fbx")
}

pub(super) fn visit_resource_names(
    bytes: &[u8],
    visit: impl FnMut(&str) -> Result<(), AssetError>,
) -> Result<(), AssetError> {
    scene::visit_resource_names(&container::parse(bytes)?, visit)
}

/// Convert binary FBX bytes to GLB bytes. `read_beside` reads a texture
/// named relative to the FBX file.
pub(super) fn convert(
    bytes: &[u8],
    read_beside: &dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
) -> Result<Vec<u8>, AssetError> {
    let document = container::parse(bytes)?;
    let model = scene::read(&document, read_beside)?;
    if model.nodes.iter().all(|node| node.primitives.is_empty()) {
        return Err(error("FBX file has no polygon meshes to import"));
    }
    to_glb::write(&model)
}

#[cfg(test)]
mod tests;
