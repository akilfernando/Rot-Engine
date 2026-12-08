//! Materials a scene's scripts name. A script swaps a Mesh Renderer's
//! material by asset ID, usually from an `"asset"` script property. The
//! scene keeps a copy of each such material, as it does for a material a
//! renderer draws, so Play and a built game can find it; these functions
//! find the IDs.
use crate::component_scene::{Component, ComponentScene, ObjectNode};
use crate::PropertyValue;
use std::collections::BTreeSet;

#[cfg(test)]
#[path = "material_script_tests.rs"]
mod tests;

/// Asset IDs one object's scripts hold in `"asset"` properties and lists.
/// Some may be materials; the caller checks which.
pub fn object_script_asset_references(object: &ObjectNode) -> impl Iterator<Item = &String> {
    object
        .components
        .iter()
        .filter_map(|component| match &component.kind {
            Component::Script { binding, .. } => Some(binding.properties.values()),
            _ => None,
        })
        .flatten()
        .flat_map(|value| match value {
            PropertyValue::AssetRef(id) => id.iter().collect::<Vec<_>>(),
            PropertyValue::AssetList(entries) => entries.iter().flatten().collect(),
            _ => Vec::new(),
        })
}

/// Asset IDs a scene's scripts hold in `"asset"` properties and lists,
/// including those of the prefabs a script may spawn.
pub fn script_asset_references(scene: &ComponentScene) -> BTreeSet<String> {
    std::iter::once(scene)
        .chain(scene.runtime_prefabs.values().map(|prefab| prefab.scene()))
        .flat_map(|scene| &scene.objects)
        .flat_map(object_script_asset_references)
        .cloned()
        .collect()
}

/// The materials a scene and its spawnable prefabs keep because a script
/// property names them, with the document that holds each copy.
pub fn script_materials(scene: &ComponentScene) -> Vec<&crate::OpaqueMaterial> {
    let named = script_asset_references(scene);
    std::iter::once(scene)
        .chain(scene.runtime_prefabs.values().map(|prefab| prefab.scene()))
        .flat_map(|document| &document.materials)
        .filter(|(id, _)| named.contains(*id))
        .map(|(_, material)| material)
        .collect()
}
