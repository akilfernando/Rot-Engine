//! Painted terrain layers: a material's `terrain_layers` are Base Color
//! textures at material bindings 7 to 9, blended by the mesh's vertex colour
//! (RGB are the shares of layers 1 to 3; the base layer gets the rest).
use super::material_gpu::BindingKey;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The per-draw flag in `Instance::normal[2][3]`: 1 when the material has
/// terrain layers. Draws without it keep multiplying by vertex colour.
pub(super) fn flag(material: Option<&rot_scene::OpaqueMaterial>) -> f32 {
    f32::from(u8::from(
        material.is_some_and(|material| !material.terrain_layers.is_empty()),
    ))
}

/// The layer texture IDs of a draw's binding; none without complete UVs.
pub(super) fn ids(material: &rot_scene::OpaqueMaterial, has_uvs: bool) -> [Option<&str>; 3] {
    std::array::from_fn(|index| {
        material
            .terrain_layers
            .get(index)
            .filter(|_| has_uvs)
            .map(String::as_str)
    })
}

/// The accepted textures behind a binding's layer IDs.
pub(super) fn sources(
    binding: &BindingKey<&str>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
) -> [Option<Arc<rot_assets::Texture>>; 3] {
    binding
        .layers
        .map(|id| id.and_then(|id| textures.get(id)).cloned())
}

#[cfg(test)]
#[path = "terrain_layers_probe.rs"]
mod probe;
