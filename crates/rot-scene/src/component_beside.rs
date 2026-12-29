//! What another open scene draws, to show beside the one being edited.
//!
//! The editor adds these objects after the active scene's own, so the active
//! scene's object indices stay as they are. Every ID is made anew from a
//! prefix and an index: two files may hold the same IDs.
use super::references::{visit, Named};
use super::{Component, ComponentScene, ObjectNode};
use crate::OpaqueMaterial;
use std::collections::{BTreeMap, HashMap};

/// The drawn part of a scene, with IDs of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneBeside {
    prefix: String,
    objects: Vec<ObjectNode>,
    materials: BTreeMap<String, OpaqueMaterial>,
}

/// Whether the Scene view draws `kind` for a scene shown beside. Lights,
/// probes, Post Process Volumes, cameras, sound, navigation, physics and
/// scripts are the active scene's alone.
fn drawn(kind: &Component) -> bool {
    matches!(
        kind,
        Component::MeshRenderer { .. }
            | Component::Skin { .. }
            | Component::SpriteRenderer(_)
            | Component::Tilemap(_)
            | Component::Foliage(_)
            | Component::Water(_)
            | Component::Decal(_)
            | Component::Path(_)
            | Component::PathMesh(_)
    ) || crate::game_ui::is_ui_component(kind)
}

impl SceneBeside {
    /// The objects of `scene` that draw. `prefix` must start no ID of the
    /// scene it is shown with. `hidden` objects keep their place and draw
    /// nothing.
    pub fn new(scene: &ComponentScene, prefix: &str, hidden: &dyn Fn(&str) -> bool) -> Self {
        let object_id = |index: usize| format!("{prefix}{index}");
        let objects: HashMap<&str, String> = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), object_id(index)))
            .collect();
        let materials: HashMap<&str, String> = scene
            .materials
            .keys()
            .enumerate()
            .map(|(index, id)| (id.as_str(), format!("{prefix}m{index}")))
            .collect();
        let shown = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| {
                let hidden = hidden(&object.id);
                let kept = object
                    .components
                    .iter()
                    .enumerate()
                    .filter(|(_, component)| !hidden && drawn(&component.kind))
                    .map(|(at, component)| {
                        let mut component = component.clone();
                        component.id = format!("{prefix}{index}.{at}");
                        visit(&mut component.kind, &mut |named| {
                            if let Named::Object(id) = named {
                                if let Some(shown) = objects.get(id.as_str()) {
                                    id.clone_from(shown);
                                }
                            }
                        });
                        if let Component::MeshRenderer { material, .. } = &mut component.kind {
                            rename(material, &materials);
                        } else if let Component::Foliage(foliage) = &mut component.kind {
                            rename(&mut foliage.material, &materials);
                        }
                        component
                    })
                    .collect();
                ObjectNode {
                    tags: Vec::new(),
                    layer: object.layer,
                    layer_generation: object.layer_generation,
                    id: object_id(index),
                    name: object.name.clone(),
                    enabled: object.enabled,
                    parent: object
                        .parent
                        .as_deref()
                        .and_then(|parent| objects.get(parent).cloned()),
                    transform: object.transform.clone(),
                    components: kept,
                }
            })
            .collect();
        let materials = scene
            .materials
            .iter()
            .map(|(id, material)| {
                let mut material = material.clone();
                // Its camera is not drawn here.
                material.base_color_render_texture = None;
                (materials[id.as_str()].clone(), material)
            })
            .collect();
        Self {
            prefix: prefix.to_owned(),
            objects: shown,
            materials,
        }
    }

    /// The index in the scene's own objects that the shown object `id`
    /// stands for, if it is one of these.
    pub fn index_of(&self, id: &str) -> Option<usize> {
        let index: usize = id.strip_prefix(&self.prefix)?.parse().ok()?;
        (self.objects.get(index)?.id == id).then_some(index)
    }

    /// The shown ID of the scene's object at `index`.
    pub fn id_of(&self, index: usize) -> Option<&str> {
        self.objects.get(index).map(|object| object.id.as_str())
    }
}

fn rename(material: &mut Option<String>, shown: &HashMap<&str, String>) {
    if let Some(id) = material {
        if let Some(shown) = shown.get(id.as_str()) {
            id.clone_from(shown);
        }
    }
}

impl ComponentScene {
    /// This scene with what `others` draw after its own objects. Its lights,
    /// sky, fog, post-processing and other settings are the only ones used.
    pub fn with_beside<'a>(&self, others: impl Iterator<Item = &'a SceneBeside>) -> Self {
        let mut scene = self.clone();
        for other in others {
            scene.objects.extend(other.objects.iter().cloned());
            scene.materials.extend(
                other
                    .materials
                    .iter()
                    .map(|(id, material)| (id.clone(), material.clone())),
            );
        }
        scene
    }

    /// Whether an object, component or material ID starts with `prefix`.
    pub fn uses_id_prefix(&self, prefix: &str) -> bool {
        self.materials.keys().any(|id| id.starts_with(prefix))
            || self.objects.iter().any(|object| {
                object.id.starts_with(prefix)
                    || object
                        .components
                        .iter()
                        .any(|component| component.id.starts_with(prefix))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scene(value: serde_json::Value) -> ComponentScene {
        serde_json::from_value(value).unwrap()
    }

    fn object(id: &str, parent: Option<&str>, components: serde_json::Value) -> serde_json::Value {
        json!({"id":id,"name":id,"enabled":true,"parent":parent,
            "transform":{"translation":[1.0,0.0,0.0],"rotation":[0.0,0.0,0.0],"scale":[1.0,1.0,1.0]},
            "components":components})
    }

    #[test]
    fn a_scene_beside_draws_with_ids_of_its_own_and_brings_no_light_or_setting() {
        let same = |sky: bool| {
            let mut value = json!({"id":"scene","objects":[
                object("house", None, json!([
                    {"id":"walls","enabled":true,"type":"mesh_renderer","geometry":{"type":"cube"},
                     "tint":[1.0,1.0,1.0,1.0]},
                    {"id":"sun","enabled":true,"type":"light","color":[1.0,1.0,1.0],"intensity":2.0,
                     "kind":{"type":"point","range":4.0}}])),
                object("door", Some("house"), json!([
                    {"id":"panel","enabled":true,"type":"mesh_renderer","geometry":{"type":"cube"},
                     "tint":[1.0,1.0,1.0,1.0]}]))]});
            if sky {
                value["shadow_distance"] = json!(40.0);
            }
            scene(value)
        };
        let (active, other) = (same(false), same(true));
        assert!(!active.uses_id_prefix("beside.0."));
        let first = SceneBeside::new(&other, "beside.0.", &|_| false);
        let second = SceneBeside::new(&other, "beside.1.", &|id| id == "door");
        let shown = active.with_beside([&first, &second].into_iter());
        shown.validate().unwrap();
        assert_eq!(shown.objects[..2], active.objects[..]);
        assert_eq!(shown.objects.len(), 6);
        assert_eq!(shown.shadow_distance, None);
        assert_eq!(shown.objects[2].components.len(), 1, "no second sun");
        assert_eq!(shown.objects[3].parent, Some("beside.0.0".into()));
        assert!(shown.objects[5].components.is_empty(), "a hidden door");
        assert_eq!(first.index_of("beside.0.1"), Some(1));
        assert_eq!(first.index_of("beside.1.1"), None);
        assert_eq!(first.index_of("beside.0.01"), None);
        assert_eq!(first.index_of("beside.0.9"), None);
        assert_eq!(second.id_of(1), Some("beside.1.1"));
        assert_eq!(second.index_of("door"), None);
    }
}
