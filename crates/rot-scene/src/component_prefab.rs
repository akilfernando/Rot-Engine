//! Authoring source for a reusable v23 object hierarchy.
use super::{Component, ComponentScene, ObjectHierarchy, ObjectNode};
use crate::camera_output::{CameraOutput, RenderTextureName};
use crate::{
    validate_id, BehaviorSource, BindingTarget, OpaqueMaterial, PropertyValue, SceneError,
    Transform,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, OnceLock};

#[path = "component_prefab_changes.rs"]
mod changes;
#[path = "component_prefab_members.rs"]
mod members;
pub use changes::component_field;
pub use changes::names_scene_ids;

#[derive(Clone, Debug, PartialEq)]
pub struct PrefabSource {
    scene: Arc<ComponentScene>,
    root: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrefabFields {
    Position,
    Rotation,
    Scale,
}

impl PrefabFields {
    const ALL: [Self; 3] = [Self::Position, Self::Rotation, Self::Scale];

    fn value(self, transform: &Transform) -> [f32; 3] {
        match self {
            Self::Position => transform.translation,
            Self::Rotation => transform.rotation,
            Self::Scale => transform.scale,
        }
    }

    fn copy(self, from: &Transform, to: &mut Transform) {
        *match self {
            Self::Position => &mut to.translation,
            Self::Rotation => &mut to.rotation,
            Self::Scale => &mut to.scale,
        } = self.value(from);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrefabProperty {
    Transform(PrefabFields),
    /// Stable component ID from the scene instance.
    Tint(String),
    /// A Mesh Renderer's Static flag: its stable ID from the scene instance.
    Static(String),
    /// Stable Mesh Renderer ID from the scene instance.
    Material(String),
    /// The object's tags.
    Tags,
    /// The object's physics layer.
    Layer,
    /// One Script property: the Script's stable component ID from the scene
    /// instance, then the property name.
    Script(String, String),
    /// One field of a component: its stable ID from the scene instance, then
    /// the field's dotted name in the file, such as `kind.range`.
    Field(String, String),
    /// A component the instance added: its ID in the scene instance.
    Added(String),
    /// A prefab component the instance removed: the stable ID it would have.
    Removed(String),
    /// A child object the instance added: its scene ID. The object that holds
    /// the property is its parent.
    AddedObject(String),
    /// A prefab object the instance removed: its ID in the prefab. The object
    /// that holds the property is the instance's root.
    RemovedObject(String),
}

/// The scene IDs an object had before the instance removed it, so Revert
/// can give them back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemovedObject {
    pub object: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub components: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabPart {
    pub object: String,
    pub components: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub transform_overrides: BTreeSet<PrefabFields>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub tint_overrides: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub static_overrides: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub material_overrides: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub script_overrides: BTreeMap<String, BTreeMap<String, Option<PropertyValue>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_override: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_override: Option<crate::physics_settings::LayerAssignment>,
    /// Changed fields of prefab components by source component ID: each
    /// field's dotted name in the file. The values are the instance's own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub field_overrides: BTreeMap<String, BTreeSet<String>>,
    /// Components the instance added to this object, by their ID in the
    /// instance. They follow the prefab's own components.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub added_components: BTreeSet<String>,
    /// Prefab components the instance removed, by source component ID.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub removed_components: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabInstance {
    pub asset: String,
    pub source_hash: String,
    pub source_root: String,
    pub parts: BTreeMap<String, PrefabPart>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sources: BTreeMap<String, String>,
    /// Child objects the instance added, by scene ID: each one's parent is a
    /// part. What is below an added child is not listed.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub added_objects: BTreeSet<String>,
    /// Prefab objects the instance removed, by source ID, with the IDs that
    /// they and the prefab objects below them had. What is below a removed
    /// object is gone too.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub removed_objects: BTreeMap<String, BTreeMap<String, RemovedObject>>,
}

pub(super) struct Materialization {
    pub instance: PrefabInstance,
    pub objects: Vec<ObjectNode>,
    pub materials: BTreeMap<String, OpaqueMaterial>,
    pub sources: BTreeMap<String, BehaviorSource>,
    /// Changed fields the base no longer has, dropped: one message each.
    pub dropped: Vec<String>,
}

pub(super) fn instance_id(root: &str, kind: &str, source: &str) -> String {
    let hash = Sha256::digest(format!("{root}/{kind}/{source}").as_bytes());
    format!("prefab-{hash:x}")
}

/// [`instance_id`], or the next like it that is not `taken`.
pub(super) fn unused_id(
    root: &str,
    kind: &str,
    source: &str,
    taken: impl Fn(&str) -> bool,
) -> String {
    std::iter::once(instance_id(root, kind, source))
        .chain((2..).map(|n| instance_id(root, kind, &format!("{source}/{n}"))))
        .find(|id| !taken(id))
        .expect("an unused prefab ID")
}

impl PrefabInstance {
    pub(super) fn record_object_edit(
        &mut self,
        old: &ObjectNode,
        new: &ObjectNode,
    ) -> Result<bool, SceneError> {
        let Some((source, part)) = self
            .parts
            .iter_mut()
            .find(|(_, part)| part.object == old.id)
        else {
            return Ok(false);
        };
        let mut allowed = old.clone();
        let mut changed = false;
        if source == &self.source_root {
            allowed.name.clone_from(&new.name);
            allowed.parent.clone_from(&new.parent);
        } else {
            if old.parent != new.parent {
                return Err(members::moved(&old.name));
            }
            for field in PrefabFields::ALL {
                if field.value(&old.transform) != field.value(&new.transform) {
                    changed |= part.transform_overrides.insert(field);
                }
            }
        }
        allowed.transform = new.transform.clone();
        if old.tags != new.tags {
            allowed.tags.clone_from(&new.tags);
            part.tag_override = Some(new.tags.clone());
            changed = true;
        }
        if old.layer_assignment() != new.layer_assignment() {
            allowed.set_layer_assignment(new.layer_assignment());
            part.layer_override = Some(new.layer_assignment());
            changed = true;
        }
        for (source, id) in &part.components {
            let old_component = allowed
                .components
                .iter_mut()
                .find(|component| &component.id == id);
            let new_component = new.components.iter().find(|component| &component.id == id);
            if let (Some(old_component), Some(new_component)) = (old_component, new_component) {
                match (&mut old_component.kind, &new_component.kind) {
                    (
                        Component::MeshRenderer {
                            tint: before,
                            is_static: was_static,
                            ..
                        },
                        Component::MeshRenderer {
                            tint: after,
                            is_static: now_static,
                            ..
                        },
                    ) => {
                        if before != after {
                            changed |= part.tint_overrides.insert(source.clone());
                            *before = *after;
                        }
                        if was_static != now_static {
                            changed |= part.static_overrides.insert(source.clone());
                            *was_static = *now_static;
                        }
                    }
                    (
                        Component::Script {
                            binding: before, ..
                        },
                        Component::Script { binding: after, .. },
                    ) if before.properties != after.properties => {
                        let overrides = part.script_overrides.entry(source.clone()).or_default();
                        for (name, value) in &after.properties {
                            if before.properties.get(name) != Some(value) {
                                overrides.insert(name.clone(), Some(value.clone()));
                            }
                        }
                        for name in before.properties.keys() {
                            if !after.properties.contains_key(name) {
                                overrides.insert(name.clone(), None);
                            }
                        }
                        before.properties.clone_from(&after.properties);
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        changed |= changes::record(part, &mut allowed, new)?;
        if allowed != *new {
            return Err(invalid(
                "Edit the prefab source to change its structure or other properties.",
            ));
        }
        Ok(changed)
    }

    pub(super) fn take_override(
        &mut self,
        object: &str,
        property: &PrefabProperty,
    ) -> Result<(String, PrefabProperty), SceneError> {
        let (source, part) = self
            .parts
            .iter_mut()
            .find(|(_, part)| part.object == object)
            .ok_or_else(|| invalid("Choose a prefab instance property."))?;
        let source_property = match property {
            PrefabProperty::Transform(field) if part.transform_overrides.remove(field) => {
                property.clone()
            }
            PrefabProperty::Tint(id) => {
                let source = part
                    .components
                    .iter()
                    .find_map(|(source, actual)| (actual == id).then_some(source))
                    .ok_or_else(|| invalid("The prefab renderer is missing."))?;
                if !part.tint_overrides.remove(source) {
                    return Err(invalid("This prefab property has no override."));
                }
                PrefabProperty::Tint(source.clone())
            }
            PrefabProperty::Static(id) => {
                let source = part
                    .components
                    .iter()
                    .find_map(|(source, actual)| (actual == id).then_some(source))
                    .ok_or_else(|| invalid("The prefab renderer is missing."))?;
                if !part.static_overrides.remove(source) {
                    return Err(invalid("This prefab property has no override."));
                }
                PrefabProperty::Static(source.clone())
            }
            PrefabProperty::Material(id) => {
                let source = part
                    .components
                    .iter()
                    .find_map(|(source, actual)| (actual == id).then_some(source))
                    .ok_or_else(|| invalid("The prefab renderer is missing."))?;
                part.material_overrides
                    .remove(source)
                    .ok_or_else(|| invalid("This prefab property has no override."))?;
                PrefabProperty::Material(source.clone())
            }
            PrefabProperty::Tags if part.tag_override.take().is_some() => PrefabProperty::Tags,
            PrefabProperty::Layer if part.layer_override.take().is_some() => PrefabProperty::Layer,
            PrefabProperty::Script(id, name) => {
                let source = part
                    .components
                    .iter()
                    .find_map(|(source, actual)| (actual == id).then_some(source))
                    .ok_or_else(|| invalid("The prefab Script is missing."))?;
                let values = part
                    .script_overrides
                    .get_mut(source)
                    .filter(|values| values.contains_key(name))
                    .ok_or_else(|| invalid("This prefab property has no override."))?;
                values.remove(name);
                if values.is_empty() {
                    part.script_overrides.remove(source);
                }
                PrefabProperty::Script(source.clone(), name.clone())
            }
            PrefabProperty::Field(id, path) => {
                let source = part
                    .components
                    .iter()
                    .find_map(|(source, actual)| (actual == id).then_some(source))
                    .ok_or_else(|| invalid("The prefab component is missing."))?;
                let paths = part
                    .field_overrides
                    .get_mut(source)
                    .ok_or_else(|| invalid("This prefab property has no override."))?;
                if !paths.remove(path) {
                    return Err(invalid("This prefab property has no override."));
                }
                if paths.is_empty() {
                    part.field_overrides.remove(source);
                }
                PrefabProperty::Field(source.clone(), path.clone())
            }
            PrefabProperty::Added(id) if part.added_components.remove(id) => property.clone(),
            PrefabProperty::Removed(id) => {
                let source = part
                    .components
                    .iter()
                    .find_map(|(source, actual)| (actual == id).then_some(source))
                    .filter(|source| part.removed_components.remove(*source))
                    .ok_or_else(|| invalid("This prefab property has no override."))?;
                PrefabProperty::Removed(source.clone())
            }
            PrefabProperty::AddedObject(id) if self.added_objects.remove(id) => property.clone(),
            PrefabProperty::RemovedObject(id) if self.removed_objects.remove(id).is_some() => {
                property.clone()
            }
            _ => return Err(invalid("This prefab property has no override.")),
        };
        Ok((source.clone(), source_property))
    }
}

/// A Timeline in a prefab names `id`, which the prefab does not hold.
fn timeline_outside(object: &str, id: &str) -> SceneError {
    invalid(format!(
        "The Timeline on {object} names {id}, which is outside the prefab."
    ))
}

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

pub(super) fn validate_instances(
    scene: &ComponentScene,
    indices: &HashMap<&str, usize>,
) -> Result<(), SceneError> {
    if scene.prefabs.is_empty() {
        return Ok(());
    }
    let inherited_materials = std::cell::LazyCell::new(|| {
        scene
            .prefabs
            .values()
            .flat_map(|instance| instance.materials.values().map(String::as_str))
            .collect::<HashSet<_>>()
    });
    let mut owners = HashMap::new();
    for (root, instance) in &scene.prefabs {
        validate_id(&instance.asset)?;
        validate_id(&instance.source_root)?;
        if instance.source_hash.len() != 64
            || !instance
                .source_hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || instance
                .parts
                .get(&instance.source_root)
                .is_none_or(|part| &part.object != root || !part.transform_overrides.is_empty())
        {
            return Err(invalid(format!("Invalid prefab link on {root}.")));
        }
        for (source, part) in &instance.parts {
            validate_id(source)?;
            let index = indices.get(part.object.as_str()).ok_or_else(|| {
                invalid(format!(
                    "Prefab {root} has a missing object {}.",
                    part.object
                ))
            })?;
            let object = &scene.objects[*index];
            let components: HashSet<_> = object
                .components
                .iter()
                .map(|component| component.id.as_str())
                .collect();
            let mapped: HashSet<_> = part.components.values().map(String::as_str).collect();
            // The object holds the prefab's components less the removed
            // ones, and the added ones.
            let expected: HashSet<_> = part
                .components
                .iter()
                .filter(|(source, _)| !part.removed_components.contains(*source))
                .map(|(_, id)| id.as_str())
                .chain(part.added_components.iter().map(String::as_str))
                .collect();
            if owners.insert(part.object.as_str(), root.as_str()).is_some()
                || components != expected
                || mapped.len() != part.components.len()
                || part
                    .added_components
                    .iter()
                    .any(|id| mapped.contains(id.as_str()))
                || part
                    .removed_components
                    .iter()
                    .chain(part.field_overrides.keys())
                    .any(|source| !part.components.contains_key(source))
                || part.field_overrides.iter().any(|(source, paths)| {
                    paths.is_empty()
                        || part.removed_components.contains(source)
                        || !paths.iter().all(|path| changes::valid_path(path))
                })
                || part
                    .tint_overrides
                    .iter()
                    .chain(&part.static_overrides)
                    .any(|source| {
                        part.components.get(source).is_none_or(|id| {
                            !object.components.iter().any(|component| {
                                &component.id == id
                                    && matches!(component.kind, Component::MeshRenderer { .. })
                            })
                        })
                    })
            {
                return Err(invalid(format!(
                    "Invalid prefab membership on {}.",
                    part.object
                )));
            }
            for (source, material) in &part.material_overrides {
                validate_id(material)?;
                if inherited_materials.contains(material.as_str())
                    || !scene.materials.contains_key(material)
                    || !part.components.get(source).is_some_and(|id| object.components.iter().any(|component| {
                        &component.id == id && matches!(&component.kind,
                           Component::MeshRenderer { material: Some(bound), .. } if bound == material)
                    }))
                {
                    return Err(invalid(format!("Invalid prefab material override on {}.", part.object)));
                }
            }
            for (source, overrides) in &part.script_overrides {
                let properties = part
                    .components
                    .get(source)
                    .and_then(|id| {
                        object
                            .components
                            .iter()
                            .find_map(|component| match &component.kind {
                                Component::Script { binding, .. } if component.id == *id => {
                                    Some(&binding.properties)
                                }
                                _ => None,
                            })
                    })
                    .ok_or_else(|| {
                        invalid(format!(
                            "Invalid prefab script override on {}.",
                            part.object
                        ))
                    })?;
                for (name, value) in overrides {
                    validate_id(name)?;
                    if properties.get(name) != value.as_ref() {
                        return Err(invalid(format!(
                            "Invalid prefab script property {name:?} on {}.",
                            part.object
                        )));
                    }
                }
            }
            if part
                .tag_override
                .as_ref()
                .is_some_and(|tags| tags != &object.tags)
            {
                return Err(invalid(format!(
                    "Invalid prefab tag override on {}.",
                    part.object
                )));
            }
            if part
                .layer_override
                .is_some_and(|layer| layer != object.layer_assignment())
            {
                return Err(invalid(format!(
                    "Invalid prefab layer override on {}.",
                    part.object
                )));
            }
            for id in part.components.keys() {
                validate_id(id)?;
            }
        }
        for (kind, ids) in [
            ("material", &instance.materials),
            ("source", &instance.sources),
        ] {
            for (source, id) in ids {
                validate_id(source)?;
                let exists = if kind == "material" {
                    scene.materials.contains_key(id)
                } else {
                    scene.sources.contains_key(id)
                };
                if id != &instance_id(root, kind, source) || !exists {
                    return Err(invalid(format!(
                        "Prefab {root} has an invalid {kind} link."
                    )));
                }
            }
        }
    }
    members::validate(scene, indices, &owners)
}

/// Accepted prefab document carried in Play and portable builds.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RuntimePrefab(
    Arc<ComponentScene>,
    /// Set once the document was accepted. Copies share it, so a scene that
    /// carries many is not held up by them each time it is validated.
    #[serde(skip)]
    Arc<OnceLock<()>>,
);

impl PartialEq for RuntimePrefab {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

#[derive(Clone)]
pub struct RuntimePrefabInstance {
    pub objects: Vec<ObjectNode>,
    pub materials: BTreeMap<String, OpaqueMaterial>,
    pub sources: BTreeMap<String, BehaviorSource>,
    pub script_files: BTreeMap<String, super::ScriptFile>,
}

impl RuntimePrefab {
    pub fn new(asset: &str, mut scene: ComponentScene) -> Result<Self, SceneError> {
        if !scene.prefabs.is_empty() {
            return Err(invalid(format!(
                "Resolve the prefabs inside {asset} before baking it."
            )));
        }
        let keys: BTreeMap<_, _> = std::mem::take(&mut scene.script_files)
            .into_iter()
            .map(|(id, file)| {
                let key = instance_id(asset, "runtime-file", &id);
                scene.script_files.insert(key.clone(), file);
                (id, key)
            })
            .collect();
        for component in scene
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
        {
            if let Component::Script {
                binding,
                source_kind: None,
                ..
            } = &mut component.kind
            {
                if let Some(key) = keys.get(&binding.source_id) {
                    binding.source_id.clone_from(key);
                }
            }
        }
        let source = PrefabSource::from_document(scene)?;
        Ok(Self(source.scene, Arc::new(OnceLock::from(()))))
    }

    pub fn scene(&self) -> &ComponentScene {
        &self.0
    }

    pub(super) fn flip_joint_directions(&mut self) {
        Arc::make_mut(&mut self.0).flip_joint_directions();
        self.1 = Arc::default();
    }

    pub(super) fn validate(&self) -> Result<(), SceneError> {
        if self.1.get().is_some() {
            return Ok(());
        }
        if !self.0.prefabs.is_empty() {
            return Err(invalid("A runtime prefab cannot link other prefabs."));
        }
        PrefabSource::from_shared_document(Arc::clone(&self.0))?;
        let _ = self.1.set(());
        Ok(())
    }

    pub fn instantiate(
        &self,
        asset: &str,
        root_id: &str,
        pose: Transform,
        parent: Option<String>,
    ) -> Result<RuntimePrefabInstance, SceneError> {
        let root = self
            .0
            .objects
            .iter()
            .find(|object| object.parent.is_none())
            .ok_or_else(|| invalid("Missing prefab root"))?;
        let source = PrefabSource {
            scene: Arc::clone(&self.0),
            root: root.id.clone(),
        };
        let mut instance = source.new_instance(root_id, asset.into(), String::new(), false);
        instance.materials = self
            .0
            .materials
            .keys()
            .map(|id| (id.clone(), instance_id(asset, "runtime-material", id)))
            .collect();
        instance.sources = self
            .0
            .sources
            .keys()
            .map(|id| (id.clone(), instance_id(asset, "runtime-source", id)))
            .collect();
        let mut instance =
            source.materialize(root_id, instance, &HashMap::new(), Some((pose, parent)))?;
        let root_index = instance
            .objects
            .iter()
            .position(|object| object.id == root_id)
            .expect("materialized prefab root");
        instance.objects.swap(0, root_index);
        Ok(RuntimePrefabInstance {
            objects: instance.objects,
            materials: instance.materials,
            sources: instance.sources,
            script_files: self.0.script_files.clone(),
        })
    }
}

impl PrefabSource {
    pub(super) fn new_instance(
        &self,
        root: &str,
        asset: String,
        source_hash: String,
        original: bool,
    ) -> PrefabInstance {
        let mut parts = BTreeMap::new();
        if original {
            for object in &self.scene.objects {
                parts.insert(
                    object.id.clone(),
                    PrefabPart {
                        object: object.id.clone(),
                        components: object
                            .components
                            .iter()
                            .map(|component| (component.id.clone(), component.id.clone()))
                            .collect(),
                        transform_overrides: BTreeSet::new(),
                        tint_overrides: BTreeSet::new(),
                        static_overrides: BTreeSet::new(),
                        material_overrides: BTreeMap::new(),
                        script_overrides: BTreeMap::new(),
                        tag_override: None,
                        layer_override: None,
                        field_overrides: BTreeMap::new(),
                        added_components: BTreeSet::new(),
                        removed_components: BTreeSet::new(),
                    },
                );
            }
        } else {
            parts.insert(
                self.root.clone(),
                PrefabPart {
                    object: root.to_owned(),
                    components: BTreeMap::new(),
                    transform_overrides: BTreeSet::new(),
                    tint_overrides: BTreeSet::new(),
                    static_overrides: BTreeSet::new(),
                    material_overrides: BTreeMap::new(),
                    script_overrides: BTreeMap::new(),
                    tag_override: None,
                    layer_override: None,
                    field_overrides: BTreeMap::new(),
                    added_components: BTreeSet::new(),
                    removed_components: BTreeSet::new(),
                },
            );
        }
        PrefabInstance {
            asset,
            source_hash,
            source_root: self.root.clone(),
            parts,
            materials: BTreeMap::new(),
            sources: BTreeMap::new(),
            added_objects: BTreeSet::new(),
            removed_objects: BTreeMap::new(),
        }
    }

    pub(super) fn materialize(
        &self,
        root: &str,
        mut instance: PrefabInstance,
        current: &HashMap<&str, &ObjectNode>,
        placement: Option<(Transform, Option<String>)>,
    ) -> Result<Materialization, SceneError> {
        if instance.source_root != self.root {
            return Err(invalid("The prefab source root ID changed."));
        }
        if !self.scene.prefabs.is_empty() {
            return Err(invalid("Resolve the prefabs inside this prefab first."));
        }
        let object_ids: HashSet<_> = self
            .scene
            .objects
            .iter()
            .map(|object| object.id.as_str())
            .collect();
        // Objects below one the instance removed are not made.
        instance
            .removed_objects
            .retain(|id, _| object_ids.contains(id.as_str()));
        let hidden = members::hidden(&self.scene, &self.root, &instance)?;
        if let Some((id, part)) = instance.parts.iter().find(|(id, part)| {
            (!object_ids.contains(id.as_str()) || hidden.contains_key(id.as_str()))
                && (!part.transform_overrides.is_empty()
                    || !part.tint_overrides.is_empty()
                    || !part.static_overrides.is_empty()
                    || !part.material_overrides.is_empty()
                    || !part.script_overrides.is_empty()
                    || part.tag_override.is_some()
                    || part.layer_override.is_some()
                    || !part.field_overrides.is_empty()
                    || !part.added_components.is_empty())
        }) {
            let name = current
                .get(part.object.as_str())
                .map_or(id, |object| &object.name);
            return Err(invalid(format!(
                "A removed prefab part still has instance overrides: {name}."
            )));
        }
        members::settle(&mut instance, &self.scene, &hidden, current);
        instance
            .parts
            .retain(|id, _| object_ids.contains(id.as_str()));
        // Change Prefab keeps an object's ID under another source ID, so a
        // later object of the prefab could be given one already in use here.
        let kept: HashSet<String> = instance
            .parts
            .values()
            .flat_map(|part| part.components.values().chain([&part.object]))
            .chain(
                instance
                    .removed_objects
                    .values()
                    .flat_map(BTreeMap::values)
                    .flat_map(|ids| ids.components.values().chain([&ids.object])),
            )
            .cloned()
            .collect();
        let fresh =
            |kind: &str, source: &str| unused_id(root, kind, source, |id| kept.contains(id));
        let shown = |object: &&ObjectNode| !hidden.contains_key(object.id.as_str());
        let mut dropped = Vec::new();
        for object in self.scene.objects.iter().filter(shown) {
            let part = instance
                .parts
                .entry(object.id.clone())
                .or_insert_with(|| PrefabPart {
                    object: fresh("object", &object.id),
                    components: BTreeMap::new(),
                    transform_overrides: BTreeSet::new(),
                    tint_overrides: BTreeSet::new(),
                    static_overrides: BTreeSet::new(),
                    material_overrides: BTreeMap::new(),
                    script_overrides: BTreeMap::new(),
                    tag_override: None,
                    layer_override: None,
                    field_overrides: BTreeMap::new(),
                    added_components: BTreeSet::new(),
                    removed_components: BTreeSet::new(),
                });
            let live: HashSet<_> = object
                .components
                .iter()
                .map(|component| component.id.as_str())
                .collect();
            if part
                .tint_overrides
                .iter()
                .chain(&part.static_overrides)
                .any(|id| !live.contains(id.as_str()))
            {
                return Err(invalid(
                    "A removed prefab renderer still has an instance override.",
                ));
            }
            if part.material_overrides.keys().any(|id| {
                !object.components.iter().any(|component| {
                    &component.id == id && matches!(component.kind, Component::MeshRenderer { .. })
                })
            }) {
                return Err(invalid(
                    "A removed or changed prefab renderer still has a material override.",
                ));
            }
            if part.script_overrides.keys().any(|id| {
                !object.components.iter().any(|component| {
                    &component.id == id && matches!(component.kind, Component::Script { .. })
                })
            }) {
                return Err(invalid(
                    "A removed or changed prefab Script still has property overrides.",
                ));
            }
            // A removed component the base deleted is forgotten; a changed
            // field of one is dropped with a message.
            part.removed_components
                .retain(|id| live.contains(id.as_str()));
            let deleted: Vec<String> = part
                .field_overrides
                .keys()
                .filter(|id| !live.contains(id.as_str()))
                .cloned()
                .collect();
            for source in deleted {
                let kind = part
                    .components
                    .get(&source)
                    .and_then(|id| {
                        current
                            .get(part.object.as_str())?
                            .components
                            .iter()
                            .find(|c| &c.id == id)
                    })
                    .map_or("component", |component| {
                        crate::timeline_property::component_type(&component.kind)
                    });
                for path in part.field_overrides.remove(&source).unwrap_or_default() {
                    dropped.push(changes::dropped(&object.name, kind, &path));
                }
            }
            part.components.retain(|id, _| live.contains(id.as_str()));
            for component in &object.components {
                part.components
                    .entry(component.id.clone())
                    .or_insert_with(|| fresh("component", &component.id));
            }
        }
        instance
            .materials
            .retain(|id, _| self.scene.materials.contains_key(id));
        instance
            .sources
            .retain(|id, _| self.scene.sources.contains_key(id));
        for id in self.scene.materials.keys() {
            instance
                .materials
                .entry(id.clone())
                .or_insert_with(|| instance_id(root, "material", id));
        }
        for id in self.scene.sources.keys() {
            instance
                .sources
                .entry(id.clone())
                .or_insert_with(|| instance_id(root, "source", id));
        }
        // A Timeline or Camera Area names components on other objects of the
        // prefab, so it maps through every part's component IDs at once.
        let component_ids: HashMap<&str, &str> = if self
            .scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .any(|component| {
                matches!(
                    component.kind,
                    Component::Timeline(_) | Component::CameraArea(_)
                )
            }) {
            instance
                .parts
                .values()
                .flat_map(|part| &part.components)
                .map(|(source, id)| (source.as_str(), id.as_str()))
                .collect()
        } else {
            HashMap::new()
        };
        let scene_id = |id: &str| {
            instance
                .parts
                .get(id)
                .map(|part| part.object.clone())
                .ok_or_else(|| invalid(format!("Prefab reference {id} is outside its hierarchy.")))
        };
        let removed = members::Removed::new(&self.scene, &self.root, &hidden);
        let mut objects = Vec::with_capacity(self.scene.objects.len());
        let mut lost_fields = Vec::new();
        for source in self.scene.objects.iter().filter(shown) {
            let part = &instance.parts[&source.id];
            let old = current.get(part.object.as_str()).copied();
            let mut object = source.clone();
            object.id = part.object.clone();
            if !part.removed_components.is_empty() {
                object
                    .components
                    .retain(|component| !part.removed_components.contains(&component.id));
            }
            if let Some(tags) = &part.tag_override {
                object.tags.clone_from(tags);
            }
            if let Some(assignment) = part.layer_override {
                object.set_layer_assignment(assignment);
            }
            object.parent = object.parent.as_deref().map(scene_id).transpose()?;
            if source.id == self.root {
                if let Some((transform, parent)) = &placement {
                    object.transform = transform.clone();
                    object.parent.clone_from(parent);
                } else if let Some(old) = old {
                    object.transform = old.transform.clone();
                    object.parent.clone_from(&old.parent);
                    object.name.clone_from(&old.name);
                }
            } else if let Some(old) = old {
                for field in &part.transform_overrides {
                    field.copy(&old.transform, &mut object.transform);
                }
            }
            for component in &mut object.components {
                let source_id = component.id.clone();
                // The prefab's own references to what the instance removed.
                let cleared = removed.clear(component)?;
                component.id.clone_from(&part.components[&source_id]);
                match &mut component.kind {
                    Component::MeshRenderer {
                        material,
                        tint,
                        is_static,
                        ..
                    } => {
                        if let Some(local) = part.material_overrides.get(&source_id) {
                            *material = Some(local.clone());
                        } else if let Some(id) = material {
                            *id = instance.materials[id].clone();
                        }
                        if part.tint_overrides.contains(&source_id) {
                            let previous = old.and_then(|object| {
                                object
                                    .components
                                    .iter()
                                    .find(|item| item.id == component.id)
                            });
                            let Some(Component::MeshRenderer { tint: previous, .. }) =
                                previous.map(|component| &component.kind)
                            else {
                                return Err(invalid(
                                    "A prefab renderer changed type while it has a tint override.",
                                ));
                            };
                            *tint = *previous;
                        }
                        if part.static_overrides.contains(&source_id) {
                            let previous = old.and_then(|object| {
                                object
                                    .components
                                    .iter()
                                    .find(|item| item.id == component.id)
                            });
                            let Some(Component::MeshRenderer {
                                is_static: previous,
                                ..
                            }) = previous.map(|component| &component.kind)
                            else {
                                return Err(invalid(
                                    "A prefab renderer changed type while it has a Static override.",
                                ));
                            };
                            *is_static = *previous;
                        }
                    }
                    Component::Foliage(foliage) => {
                        if let Some(id) = &mut foliage.material {
                            *id = instance.materials[id].clone();
                        }
                    }
                    Component::Script {
                        binding,
                        source_kind,
                        ..
                    } => {
                        if source_kind.is_none()
                            && !self.scene.script_files.contains_key(&binding.source_id)
                        {
                            binding.source_id = instance
                                .sources
                                .get(&binding.source_id)
                                .ok_or_else(|| invalid("Prefab script source is missing."))?
                                .clone();
                        }
                        match &mut binding.target {
                            BindingTarget::Object(id) | BindingTarget::Group(id) => {
                                *id = scene_id(id)?
                            }
                            BindingTarget::Application => {
                                return Err(invalid(
                                    "Application scripts cannot belong to a prefab.",
                                ))
                            }
                        }
                        for value in binding.properties.values_mut() {
                            for id in value.object_ids_mut() {
                                *id = scene_id(id)?;
                            }
                        }
                        if let Some(overrides) = part.script_overrides.get(&source_id) {
                            for (name, value) in overrides {
                                if let Some(value) = value {
                                    binding.properties.insert(name.clone(), value.clone());
                                } else {
                                    binding.properties.remove(name);
                                }
                            }
                        }
                    }
                    Component::Camera { view, output, .. } => {
                        if let Some(target) = view.followed_target_mut() {
                            *target = scene_id(target)?;
                        }
                        if let Some(target) = view.look_at_target_mut() {
                            *target = scene_id(target)?;
                        }
                        if let Some(target) = view.follow_2d_target_mut() {
                            *target = scene_id(target)?;
                        }
                        for target in view.path_objects_mut() {
                            *target = scene_id(target)?;
                        }
                        if let Some(target) = view.confine_object_mut() {
                            *target = scene_id(target)?;
                        }
                        if let Some(CameraOutput::Texture {
                            name,
                            excluded_objects,
                            ..
                        }) = output
                        {
                            name.0 = instance_id(root, "render-texture", &name.0);
                            for id in excluded_objects {
                                *id = scene_id(id)?;
                            }
                        }
                    }
                    Component::Animator {
                        binding,
                        root_motion,
                        ..
                    } => {
                        for id in binding.targets.values_mut() {
                            *id = scene_id(id)?;
                        }
                        if let Some(id) = root_motion.as_mut().and_then(|root| root.target.as_mut())
                        {
                            *id = scene_id(id)?;
                        }
                    }
                    Component::Joint {
                        connected_body: Some(id),
                        ..
                    } => {
                        *id = scene_id(id)?;
                    }
                    Component::Skin { joints, .. } => {
                        for id in joints {
                            *id = scene_id(id)?;
                        }
                    }
                    Component::TwoBoneIk(ik) => {
                        let hips = ik
                            .stick_to_ground
                            .as_mut()
                            .and_then(|ground| ground.hips.as_mut());
                        for id in ik.target.iter_mut().chain(ik.pole.iter_mut()).chain(hips) {
                            *id = scene_id(id)?;
                        }
                    }
                    Component::LookAt(look) => {
                        if let Some(id) = &mut look.target {
                            *id = scene_id(id)?;
                        }
                    }
                    // A followed object outside the prefab stays as named.
                    Component::UiRect(rect) => {
                        if let Some(follow) = &mut rect.follow {
                            if let Ok(id) = scene_id(&follow.object) {
                                follow.object = id;
                            }
                        }
                    }
                    Component::CameraArea(area) => {
                        if let Some(id) = &mut area.target {
                            *id = scene_id(id)?;
                        }
                        if let Some(id) = &mut area.camera {
                            *id = component_ids
                                .get(id.as_str())
                                .map(|&mapped| mapped.to_owned())
                                .ok_or_else(|| {
                                    invalid(format!(
                                        "Prefab reference {id} is outside its hierarchy."
                                    ))
                                })?;
                        }
                    }
                    Component::Vehicle(vehicle) => {
                        for id in crate::vehicle::wheel_objects_mut(vehicle) {
                            *id = scene_id(id)?;
                        }
                    }
                    Component::TargetGroup(group) => {
                        for member in &mut group.members {
                            member.object = scene_id(&member.object)?;
                        }
                    }
                    // An object outside the prefab stays as named.
                    Component::WorldPart(part) => {
                        if let Some(from) = &mut part.from {
                            if let Ok(id) = scene_id(from) {
                                *from = id;
                            }
                        }
                    }
                    Component::ParticleSystem(system) => {
                        for sub in &mut system.sub_emitters {
                            sub.target = scene_id(&sub.target)?;
                        }
                        if let Some(id) =
                            system.mesh.as_mut().and_then(|mesh| mesh.material.as_mut())
                        {
                            *id = instance.materials[id].clone();
                        }
                    }
                    Component::Timeline(timeline) => {
                        for id in timeline.object_ids_mut() {
                            *id = instance
                                .parts
                                .get(id.as_str())
                                .map(|part| part.object.clone())
                                .ok_or_else(|| timeline_outside(&source.name, id))?;
                        }
                        for id in timeline.component_ids_mut() {
                            *id = component_ids
                                .get(id.as_str())
                                .map(|&mapped| mapped.to_owned())
                                .ok_or_else(|| timeline_outside(&source.name, id))?;
                        }
                    }
                    _ => {}
                }
                if let Some(paths) = part.field_overrides.get(&source_id) {
                    let live = old.and_then(|object| {
                        object
                            .components
                            .iter()
                            .find(|item| item.id == component.id)
                    });
                    let lost = changes::apply_fields(component, live, paths)?;
                    if !lost.is_empty() {
                        let kind = crate::timeline_property::component_type(&component.kind);
                        for path in &lost {
                            dropped.push(changes::dropped(&source.name, kind, path));
                        }
                        lost_fields.push((source.id.clone(), source_id.clone(), lost));
                    }
                }
                if !cleared.is_empty() {
                    let live =
                        old.and_then(|old| old.components.iter().find(|c| c.id == component.id));
                    dropped.extend(members::check_cleared(
                        source, component, &source_id, part, live, &cleared,
                    )?);
                }
            }
            if !part.added_components.is_empty() {
                let added = old.map_or_else(Vec::new, |old| {
                    old.components
                        .iter()
                        .filter(|component| part.added_components.contains(&component.id))
                        .cloned()
                        .collect()
                });
                if added.len() != part.added_components.len() {
                    return Err(invalid(format!(
                        "A component added to {} is missing.",
                        source.name
                    )));
                }
                object.components.extend(added);
            }
            objects.push(object);
        }
        for (object, source, lost) in lost_fields {
            let part = instance.parts.get_mut(&object).expect("materialized part");
            if let Some(paths) = part.field_overrides.get_mut(&source) {
                paths.retain(|path| !lost.contains(path));
                if paths.is_empty() {
                    part.field_overrides.remove(&source);
                }
            }
        }
        let materials = self
            .scene
            .materials
            .iter()
            .map(|(id, value)| {
                let mut material = value.clone();
                if let Some(name) = &material.base_color_render_texture {
                    material.base_color_render_texture = Some(RenderTextureName(instance_id(
                        root,
                        "render-texture",
                        &name.0,
                    )));
                }
                (instance.materials[id].clone(), material)
            })
            .collect();
        let sources = self
            .scene
            .sources
            .iter()
            .map(|(id, value)| (instance.sources[id].clone(), value.clone()))
            .collect();
        Ok(Materialization {
            instance,
            objects,
            materials,
            sources,
            dropped,
        })
    }

    pub(super) fn with_override(
        &self,
        source_id: &str,
        source_property: PrefabProperty,
        instance: &ObjectNode,
        property: &PrefabProperty,
        materials: &BTreeMap<String, OpaqueMaterial>,
    ) -> Result<Self, SceneError> {
        let mut edited = self.clone();
        let scene = Arc::make_mut(&mut edited.scene);
        Self::copy_property(
            scene,
            source_id,
            source_property,
            instance,
            property,
            materials,
        )?;
        Self::from_shared_document(edited.scene)
    }

    /// Give `source_id` in `scene` the value of one property of `instance`.
    pub(super) fn copy_property(
        scene: &mut ComponentScene,
        source_id: &str,
        source_property: PrefabProperty,
        instance: &ObjectNode,
        property: &PrefabProperty,
        materials: &BTreeMap<String, OpaqueMaterial>,
    ) -> Result<(), SceneError> {
        let object = scene
            .objects
            .iter_mut()
            .find(|object| object.id == source_id)
            .ok_or_else(|| invalid("The prefab source part is missing."))?;
        let tint = |id: &str| {
            instance.components.iter().find_map(|component| {
                if component.id == id {
                    if let Component::MeshRenderer { tint, .. } = component.kind {
                        return Some(tint);
                    }
                }
                None
            })
        };
        match (source_property, property) {
            (PrefabProperty::Transform(field), PrefabProperty::Transform(_)) => {
                field.copy(&instance.transform, &mut object.transform)
            }
            (PrefabProperty::Tint(source), PrefabProperty::Tint(id)) => {
                let target = object
                    .components
                    .iter_mut()
                    .find(|component| component.id == source)
                    .map(|component| &mut component.kind);
                let (Some(Component::MeshRenderer { tint: value, .. }), Some(selected)) =
                    (target, tint(id))
                else {
                    return Err(invalid("The prefab renderer is missing."));
                };
                *value = selected;
            }
            (PrefabProperty::Static(source), PrefabProperty::Static(id)) => {
                let selected =
                    instance
                        .components
                        .iter()
                        .find_map(|component| match component.kind {
                            Component::MeshRenderer { is_static, .. } if component.id == *id => {
                                Some(is_static)
                            }
                            _ => None,
                        });
                let target = object
                    .components
                    .iter_mut()
                    .find(|component| component.id == source)
                    .map(|component| &mut component.kind);
                let (Some(Component::MeshRenderer { is_static, .. }), Some(selected)) =
                    (target, selected)
                else {
                    return Err(invalid("The prefab renderer is missing."));
                };
                *is_static = selected;
            }
            (PrefabProperty::Material(source), PrefabProperty::Material(id)) => {
                let target = object
                    .components
                    .iter_mut()
                    .find(|component| component.id == source)
                    .map(|component| &mut component.kind);
                let local = instance
                    .components
                    .iter()
                    .find(|component| component.id == *id)
                    .and_then(|component| match &component.kind {
                        Component::MeshRenderer {
                            material: Some(id), ..
                        } => materials.get(id),
                        _ => None,
                    })
                    .ok_or_else(|| invalid("The prefab material is missing."))?;
                let Some(Component::MeshRenderer { material, .. }) = target else {
                    return Err(invalid("The prefab renderer is missing."));
                };
                let next = (1..)
                    .map(|index| format!("finish-{index}"))
                    .find(|id| !scene.materials.contains_key(id))
                    .expect("bounded prefab materials");
                *material = Some(next.clone());
                scene.materials.insert(next, local.clone());
            }
            (PrefabProperty::Tags, PrefabProperty::Tags) => object.tags.clone_from(&instance.tags),
            (PrefabProperty::Layer, PrefabProperty::Layer) => {
                object.set_layer_assignment(instance.layer_assignment())
            }
            (PrefabProperty::Script(source, name), PrefabProperty::Script(id, _)) => {
                let value = instance
                    .components
                    .iter()
                    .find_map(|component| match &component.kind {
                        Component::Script { binding, .. } if component.id == *id => {
                            Some(binding.properties.get(&name).cloned())
                        }
                        _ => None,
                    })
                    .ok_or_else(|| invalid("The prefab Script is missing."))?;
                // A scene object ID means nothing inside the prefab file.
                if value
                    .as_ref()
                    .is_some_and(|value| value.object_ids().next().is_some())
                {
                    return Err(invalid(
                        "An object reference can't be applied. Change it in the prefab.",
                    ));
                }
                let target = object
                    .components
                    .iter_mut()
                    .find(|component| component.id == source)
                    .map(|component| &mut component.kind);
                let Some(Component::Script { binding, .. }) = target else {
                    return Err(invalid("The prefab Script is missing."));
                };
                match value {
                    Some(value) => binding.properties.insert(name, value),
                    None => binding.properties.remove(&name),
                };
            }
            (PrefabProperty::Field(source, path), PrefabProperty::Field(id, _)) => {
                let live = instance
                    .components
                    .iter()
                    .find(|component| component.id == *id)
                    .ok_or_else(|| invalid("The prefab component is missing."))?;
                let target = object
                    .components
                    .iter_mut()
                    .find(|component| component.id == source)
                    .ok_or_else(|| invalid("The prefab component is missing."))?;
                changes::copy_component_field(target, live, &path)?;
            }
            (PrefabProperty::Added(local), PrefabProperty::Added(id)) => {
                let mut component = instance
                    .components
                    .iter()
                    .find(|component| component.id == *id)
                    .cloned()
                    .ok_or_else(|| invalid("The added component is missing."))?;
                component.id = local;
                object.components.push(component);
            }
            (PrefabProperty::Removed(source), PrefabProperty::Removed(_)) => {
                let count = object.components.len();
                object.components.retain(|component| component.id != source);
                if object.components.len() == count {
                    return Err(invalid("The prefab component is missing."));
                }
            }
            _ => return Err(invalid("Incompatible prefab property.")),
        }
        Ok(())
    }

    /// Extract a selected subtree, keeping its source-local IDs and its own
    /// scale. Position, rotation and parent belong to the scene instance,
    /// including the original selection.
    pub fn from_selection(scene: &ComponentScene, root: &str) -> Result<Self, SceneError> {
        let hierarchy = ObjectHierarchy::build(&scene.objects)?;
        let root_index = scene
            .objects
            .iter()
            .position(|object| object.id == root)
            .ok_or_else(|| SceneError::Invalid("Choose an object to save as a prefab.".into()))?;
        if let Some((_, link)) = scene
            .prefabs
            .iter()
            .find(|(_, link)| link.parts.values().any(|part| part.object == root))
        {
            return Err(SceneError::Invalid(format!(
                "{} belongs to an instance of {}. Unpack it to save it as a new prefab.",
                scene.objects[root_index].name, link.asset
            )));
        }
        let mut included = vec![false; scene.objects.len()];
        for index in hierarchy.order {
            included[index] = index == root_index
                || hierarchy.parents[index].is_some_and(|parent| included[parent]);
        }
        let mut objects: Vec<_> = scene
            .objects
            .iter()
            .zip(included)
            .filter(|&(_, include)| include)
            .map(|(object, _)| object.clone())
            .collect();
        let selected = objects
            .iter_mut()
            .find(|object| object.id == root)
            .expect("selected root retained");
        selected.parent = None;
        selected.transform = Transform {
            scale: selected.transform.scale,
            ..Transform::default()
        };

        let mut materials = BTreeMap::new();
        let mut sources = BTreeMap::new();
        // Whole inner instances keep their links inside the new prefab.
        let ids: HashSet<_> = objects.iter().map(|object| object.id.as_str()).collect();
        let prefabs: BTreeMap<_, _> = scene
            .prefabs
            .iter()
            .filter(|(root, _)| ids.contains(root.as_str()))
            .map(|(root, link)| (root.clone(), link.clone()))
            .collect();
        for link in prefabs.values() {
            for id in link.materials.values() {
                let material = scene
                    .materials
                    .get(id)
                    .ok_or_else(|| SceneError::Invalid(format!("Missing prefab material {id}.")))?;
                materials.insert(id.clone(), material.clone());
            }
            for id in link.sources.values() {
                let source = scene.sources.get(id).ok_or_else(|| {
                    SceneError::Invalid(format!("Missing prefab script source {id}."))
                })?;
                sources.insert(id.clone(), source.clone());
            }
        }
        for component in objects.iter().flat_map(|object| &object.components) {
            if let Some((_, Some(id), _)) = component.kind.render_geometry() {
                let material = scene
                    .materials
                    .get(id)
                    .ok_or_else(|| SceneError::Invalid(format!("Missing prefab material {id}.")))?;
                materials
                    .entry(id.clone())
                    .or_insert_with(|| material.clone());
            }
            if let Component::Script {
                binding,
                source_kind: None,
                ..
            } = &component.kind
            {
                let id = &binding.source_id;
                let source = scene.sources.get(id).ok_or_else(|| {
                    SceneError::Invalid(format!("Missing prefab script source {id}."))
                })?;
                sources.entry(id.clone()).or_insert_with(|| source.clone());
            }
        }
        Self::from_document(ComponentScene {
            folders: Default::default(),
            id: root.to_owned(),
            objects,
            prefabs,
            runtime_prefabs: BTreeMap::new(),
            open_parts: Vec::new(),
            materials,
            display: Default::default(),
            background: None,
            sky: None,
            sky_image: None,
            fog: None,
            post_process: None,
            screen_color: None,
            ambient: None,
            sources,
            script_files: BTreeMap::new(),
            script_modules: BTreeMap::new(),
            animation_clips: BTreeMap::new(),
            timeline_sequences: BTreeMap::new(),
            physics_materials: BTreeMap::new(),
            actions: BTreeMap::new(),
            hud: Default::default(),
            gameplay_camera: None,
            gravity: None,
            shadow_distance: None,
            wind: None,
            baked_lighting: None,
            lightmap_texels_per_metre: None,
        })
    }

    fn from_document(scene: ComponentScene) -> Result<Self, SceneError> {
        Self::from_shared_document(Arc::new(scene))
    }

    pub(super) fn from_shared_document(scene: Arc<ComponentScene>) -> Result<Self, SceneError> {
        let root = Self::validate_document(&scene)?.to_owned();
        Ok(Self { scene, root })
    }

    pub(super) fn into_document(self) -> (Arc<ComponentScene>, String) {
        (self.scene, self.root)
    }

    /// The flat source: the links of an accepted document whose inner
    /// instances are already current. Their objects stay as plain objects.
    pub(super) fn without_links(mut self) -> Self {
        if !self.scene.prefabs.is_empty() {
            Arc::make_mut(&mut self.scene).prefabs.clear();
        }
        self
    }

    pub(super) fn validate_document(scene: &ComponentScene) -> Result<&str, SceneError> {
        if !scene.runtime_prefabs.is_empty() {
            return Err(invalid("Runtime prefabs do not belong to a prefab."));
        }
        if !scene.folders.is_empty() {
            return Err(invalid("A prefab has no folders."));
        }
        if scene.display != Default::default()
            || scene.background.is_some()
            || scene.sky.is_some()
            || scene.fog.is_some()
            || scene.post_process.is_some()
            || scene.screen_color.is_some()
            || scene.ambient.is_some()
            || !scene.actions.is_empty()
            || scene.hud != Default::default()
            || scene.gameplay_camera.is_some()
            || scene.gravity.is_some()
        {
            return Err(invalid(
                "Scene-wide display, input, HUD, and camera settings do not belong to a prefab.",
            ));
        }
        let mut roots = scene
            .objects
            .iter()
            .filter(|object| object.parent.is_none());
        let root = roots
            .next()
            .filter(|object| {
                object.transform.translation == [0.0; 3] && object.transform.rotation == [0.0; 3]
            })
            .filter(|_| roots.next().is_none())
            .ok_or_else(|| {
                SceneError::Invalid("A prefab needs one root at its local origin.".into())
            })?;
        root.transform.validate()?;
        let root = root.id.as_str();
        // A root that is itself a link makes this prefab a Prefab Variant of
        // the linked prefab; see `component_prefab_variant.rs`.
        let ids: HashSet<_> = scene
            .objects
            .iter()
            .map(|object| object.id.as_str())
            .collect();
        for component in scene.objects.iter().flat_map(|object| &object.components) {
            match &component.kind {
                Component::Camera { view, .. }
                    if view
                        .followed_target()
                        .is_some_and(|target| !ids.contains(target)) =>
                {
                    return Err(SceneError::Invalid(format!(
                        "Camera {} follows an object outside the prefab.",
                        component.id
                    )));
                }
                Component::Camera { view, .. }
                    if view
                        .look_at_target()
                        .is_some_and(|target| !ids.contains(target)) =>
                {
                    return Err(SceneError::Invalid(format!(
                        "Camera {} looks at an object outside the prefab.",
                        component.id
                    )));
                }
                Component::Camera { view, .. }
                    if view
                        .follow_2d_target()
                        .is_some_and(|target| !ids.contains(target)) =>
                {
                    return Err(SceneError::Invalid(format!(
                        "Camera {} follows an object outside the prefab.",
                        component.id
                    )));
                }
                Component::Camera { view, .. }
                    if view.path_objects().any(|target| !ids.contains(target)) =>
                {
                    return Err(SceneError::Invalid(format!(
                        "Camera {} rides a Path or tracks an object outside the prefab.",
                        component.id
                    )));
                }
                Component::Camera { view, .. }
                    if view
                        .confine_object()
                        .is_some_and(|target| !ids.contains(target)) =>
                {
                    return Err(SceneError::Invalid(format!(
                        "Camera {} is confined to an object outside the prefab.",
                        component.id
                    )));
                }
                Component::TargetGroup(group)
                    if group
                        .members
                        .iter()
                        .any(|member| !ids.contains(member.object.as_str())) =>
                {
                    return Err(SceneError::Invalid(format!(
                        "Target Group {} lists an object outside the prefab.",
                        component.id
                    )));
                }
                Component::TwoBoneIk(ik)
                    if ik
                        .target
                        .iter()
                        .chain(&ik.pole)
                        .chain(ik.stick_to_ground.iter().flat_map(|ground| &ground.hips))
                        .any(|id| !ids.contains(id.as_str())) =>
                {
                    return Err(invalid(format!(
                        "Two Bone IK {} reaches for an object outside the prefab.",
                        component.id
                    )));
                }
                Component::LookAt(look)
                    if look
                        .target
                        .as_ref()
                        .is_some_and(|id| !ids.contains(id.as_str())) =>
                {
                    return Err(invalid(format!(
                        "Look At {} turns toward an object outside the prefab.",
                        component.id
                    )));
                }
                Component::ParticleSystem(system)
                    if system
                        .sub_emitters
                        .iter()
                        .any(|sub| !ids.contains(sub.target.as_str())) =>
                {
                    return Err(invalid(format!(
                        "Particle System {} has a sub emitter outside the prefab.",
                        component.id
                    )));
                }
                Component::Vehicle(vehicle)
                    if vehicle
                        .wheels
                        .iter()
                        .filter_map(|wheel| wheel.object.as_deref())
                        .any(|id| !ids.contains(id)) =>
                {
                    return Err(invalid(format!(
                        "Vehicle {} shows a wheel on an object outside the prefab.",
                        component.id
                    )));
                }
                Component::Animator {
                    root_motion:
                        Some(crate::RootMotion {
                            target: Some(target),
                            ..
                        }),
                    ..
                } if !ids.contains(target.as_str()) => {
                    return Err(invalid(format!(
                        "Animator {} moves an object outside the prefab with Root Motion.",
                        component.id
                    )));
                }
                Component::Script { binding, .. }
                    if binding.target == BindingTarget::Application =>
                {
                    return Err(SceneError::Invalid(format!(
                        "Application script {} cannot belong to a prefab.",
                        component.id
                    )));
                }
                Component::Script { binding, .. }
                    if binding
                        .properties
                        .values()
                        .any(|value| value.object_ids().any(|id| !ids.contains(id))) =>
                {
                    return Err(invalid(format!(
                        "Script {} references an object outside the prefab.",
                        component.id
                    )));
                }
                _ => {}
            }
        }
        let components: HashSet<_> = scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .map(|component| component.id.as_str())
            .collect();
        for object in &scene.objects {
            for component in &object.components {
                if let Component::CameraArea(area) = &component.kind {
                    if area
                        .target
                        .as_ref()
                        .is_some_and(|id| !ids.contains(id.as_str()))
                        || area
                            .camera
                            .as_ref()
                            .is_some_and(|id| !components.contains(id.as_str()))
                    {
                        return Err(invalid(format!(
                            "Camera Area {} names a camera or target outside the prefab.",
                            component.id
                        )));
                    }
                }
                let Component::Timeline(timeline) = &component.kind else {
                    continue;
                };
                if let Some(id) = timeline
                    .object_ids()
                    .find(|id| !ids.contains(id.as_str()))
                    .or_else(|| {
                        timeline
                            .component_ids()
                            .find(|id| !components.contains(id.as_str()))
                    })
                {
                    return Err(timeline_outside(&object.name, id));
                }
            }
        }
        scene.validate()?;
        Ok(root)
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, SceneError> {
        Self::from_document(ComponentScene::open(path)?)
    }

    pub fn read_json(bytes: &[u8]) -> Result<Self, SceneError> {
        Self::from_document(ComponentScene::read_json(bytes)?)
    }

    pub fn bytes(&self) -> Result<Vec<u8>, SceneError> {
        let mut bytes = Vec::new();
        self.scene.write_json(&mut bytes)?;
        Ok(bytes)
    }

    pub fn content_hash(&self) -> Result<String, SceneError> {
        Ok(format!("{:x}", Sha256::digest(self.bytes()?)))
    }

    pub fn save_new(&self, path: impl AsRef<Path>) -> Result<(), SceneError> {
        self.scene.save_new(path)
    }

    pub fn scene(&self) -> &ComponentScene {
        &self.scene
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    /// Where a copy goes when nothing says otherwise: its parent's origin,
    /// at the scale the prefab was saved with.
    pub fn default_placement(&self) -> Transform {
        self.scene
            .objects
            .iter()
            .find(|object| object.id == self.root)
            .map(|object| object.transform.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "component_prefab_override_tests.rs"]
mod override_tests;

#[cfg(test)]
#[path = "component_script_list_tests.rs"]
mod script_list_tests;

#[cfg(test)]
#[path = "component_prefab_timeline_tests.rs"]
pub(crate) mod timeline_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{ComponentSession, PrefabFileEdit};
    use crate::{Scene, Session};
    use std::cell::RefCell;
    use std::sync::Arc;

    #[test]
    fn a_baked_part_is_checked_once_and_again_when_it_was_read_or_changed() {
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let source = PrefabSource::from_selection(&scene, "left").unwrap();
        let mut baked = RuntimePrefab::new("left", source.scene().clone()).unwrap();
        assert!(baked.1.get().is_some());

        let mut bad = source.scene().clone();
        bad.gravity = Some([f32::MAX; 3]);
        let mut bytes = serde_json::to_vec(&bad).unwrap();
        assert!(serde_json::from_slice::<RuntimePrefab>(&bytes)
            .unwrap()
            .validate()
            .is_err());

        bytes = serde_json::to_vec(&baked).unwrap();
        let read: RuntimePrefab = serde_json::from_slice(&bytes).unwrap();
        let copy = read.clone();
        assert_eq!(read, baked);
        assert!(copy.1.get().is_none());
        read.validate().unwrap();
        assert!(copy.1.get().is_some(), "a copy knows what was checked");

        baked.flip_joint_directions();
        assert!(baked.1.get().is_none());
    }

    #[test]
    fn prefab_document_rejects_scene_owned_screen_color() {
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let prefab = PrefabSource::from_selection(&scene, "left").unwrap();
        let mut document = prefab.scene().clone();
        let mut bytes = Vec::new();
        document.write_json(&mut bytes).unwrap();
        assert!(PrefabSource::read_json(&bytes).is_ok());

        document.screen_color = Some(Arc::from(
            "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return rgb; }",
        ));
        bytes.clear();
        document.write_json(&mut bytes).unwrap();
        assert!(matches!(
            PrefabSource::read_json(&bytes),
            Err(SceneError::Invalid(reason)) if reason.contains("Scene-wide display")
        ));
    }

    #[test]
    fn material_override_promotes_one_renderer_rolls_back_and_releases_owned_copies() {
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let base = OpaqueMaterial {
            name: Some("Oak".into()),
            base_color_texture: Some("oak-color".into()),
            roughness_texture: Some("oak-roughness".into()),
            response: crate::MaterialResponse::Dielectric { roughness: 0.71 },
            ..Default::default()
        };
        scene.materials.insert("oak".into(), base.clone());
        let root = &mut scene.objects[0];
        let Component::MeshRenderer { material, .. } = &mut root.components[0].kind else {
            unreachable!()
        };
        *material = Some("oak".into());
        let primary = root.components[0].id.clone();
        let mut sibling = root.components[0].clone();
        sibling.id = "second-renderer".into();
        root.components.push(sibling);
        let source = PrefabSource::from_selection(&scene, "left").unwrap();
        let mut session = ComponentSession::new(scene).unwrap();
        let file = RefCell::new(None::<Arc<[u8]>>);
        let publish = |edit: &PrefabFileEdit| {
            let mut live = file.borrow_mut();
            if *live != edit.before {
                return Err(SceneError::Conflict);
            }
            *live = edit.after.clone();
            Ok(())
        };
        let path = "Assets/Display.prefab";
        session
            .link_prefab(0, "display".into(), path.into(), &source, publish)
            .unwrap();
        let hash = source.content_hash().unwrap();
        for id in ["second", "third"] {
            session
                .place_prefab(
                    session.revision(),
                    "display".into(),
                    hash.clone(),
                    &source,
                    id,
                    Transform::default(),
                    None,
                )
                .unwrap();
        }
        let live_component = |session: &ComponentSession, root: &str, source: &str| {
            session.scene().prefabs[root].parts["left"].components[source].clone()
        };
        let bound = |scene: &ComponentScene, root: &str, source: &str| {
            let id = &scene.prefabs[root].parts["left"].components[source];
            let component = scene
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .find(|component| &component.id == id)
                .unwrap();
            let Component::MeshRenderer {
                material: Some(material),
                ..
            } = &component.kind
            else {
                unreachable!()
            };
            material.clone()
        };
        let mut finish = base.clone();
        finish.tint = [0.5, 0.6, 0.7];
        let mut other = base.clone();
        other.tint = [0.3, 0.4, 0.5];
        session
            .set_unique_material(3, "finish-local", finish.clone(), "left", &primary)
            .unwrap();
        let peer = live_component(&session, "second", &primary);
        session
            .set_unique_material(4, "peer-local", other.clone(), "second", &peer)
            .unwrap();
        assert_eq!(
            session.scene().prefabs["left"].parts["left"].material_overrides[&primary],
            "finish-local"
        );
        assert!(!session.scene().prefabs["left"]
            .materials
            .values()
            .any(|id| id == "finish-local"));

        let prior = session.scene().clone();
        let mut changed = source.scene().clone();
        changed.objects[0].components[0].kind = Component::Camera {
            view: super::super::CameraView::transform_perspective(45.),
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        };
        let changed = PrefabSource::from_document(changed).unwrap();
        assert!(session
            .refresh_prefab(5, "display", &changed.content_hash().unwrap(), &changed)
            .is_err());
        let bytes = file.borrow().clone().unwrap();
        let property = PrefabProperty::Material(primary.clone());
        assert!(session
            .apply_prefab_override(
                5,
                "left",
                "left",
                &property,
                bytes.clone(),
                path.into(),
                |_| Err(SceneError::Conflict)
            )
            .is_err());
        assert_eq!(session.scene(), &prior);
        assert_eq!(session.revision(), 5);

        session
            .apply_prefab_override(
                5,
                "left",
                "left",
                &property,
                bytes.clone(),
                path.into(),
                publish,
            )
            .unwrap();
        assert!(!session.scene().materials.contains_key("finish-local"));
        assert_eq!(
            session.scene().materials[&bound(session.scene(), "third", &primary)],
            finish
        );
        assert_eq!(
            session.scene().materials[&bound(session.scene(), "third", "second-renderer")],
            base
        );
        assert_eq!(bound(session.scene(), "second", &primary), "peer-local");
        let updated = PrefabSource::read_json(file.borrow().as_deref().unwrap()).unwrap();
        assert_eq!(updated.scene().materials.len(), 2);
        let mut reused = session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == "center")
            .unwrap()
            .clone();
        let Component::MeshRenderer { material, .. } = &mut reused.components[0].kind else {
            unreachable!()
        };
        *material = Some("peer-local".into());
        reused.components[0].enabled = false;
        session.put_object(6, reused).unwrap();
        session
            .revert_prefab_override(
                7,
                "second",
                "second",
                &PrefabProperty::Material(peer),
                &updated,
                &updated.content_hash().unwrap(),
            )
            .unwrap();
        assert_eq!(session.scene().materials["peer-local"], other);
        assert_eq!(
            session.scene().materials[&bound(session.scene(), "second", &primary)],
            finish
        );

        let third = live_component(&session, "third", &primary);
        session
            .set_unique_material(8, "obsolete", base.clone(), "third", &third)
            .unwrap();
        session
            .set_unique_material(9, "deleting", base, "third", &third)
            .unwrap();
        assert!(!session.scene().materials.contains_key("obsolete"));
        session.remove_subtree(10, "third").unwrap();
        assert!(!session.scene().materials.contains_key("deleting"));
        session.undo(11).unwrap();
        assert_eq!(bound(session.scene(), "third", &primary), "deleting");
        let root = tempfile::tempdir().unwrap();
        let saved = root.path().join("scene.json");
        session.save(&saved).unwrap();
        assert_eq!(
            ComponentSession::open(saved).unwrap().scene(),
            session.scene()
        );
    }

    #[test]
    fn prefab_roundtrip_keeps_only_the_subtree_and_its_child_pose() {
        let legacy = Session::new(Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.objects[1].parent = Some("left".into());
        scene.objects[1].transform.rotation[2] = 0.6;
        let selected_pose = scene.objects[0].transform.clone();
        let source = PrefabSource::from_selection(&scene, "left").unwrap();
        assert_eq!(source.root(), "left");
        assert_eq!(source.scene().objects.len(), 2);
        assert_eq!(
            source.scene().objects[0].transform.scale,
            selected_pose.scale
        );
        assert_eq!(source.scene().objects[1], scene.objects[1]);
        assert_eq!(scene.objects[0].transform, selected_pose);
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Cottage.prefab");
        source.save_new(&path).unwrap();
        assert_eq!(PrefabSource::open(&path).unwrap(), source);
    }

    #[test]
    fn one_apply_updates_three_instances_and_undo_restores_the_source() {
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[1].parent = Some("left".into());
        let mut session = ComponentSession::new(scene).unwrap();
        let source = PrefabSource::from_selection(session.scene(), "left").unwrap();
        let file = RefCell::new(None::<Arc<[u8]>>);
        let publish = |edit: &PrefabFileEdit| {
            let mut live = file.borrow_mut();
            if *live != edit.before {
                return Err(SceneError::Conflict);
            }
            *live = edit.after.clone();
            Ok(())
        };
        let path = "Assets/Cottage.prefab";
        session
            .link_prefab(0, "cottage".into(), path.into(), &source, publish)
            .unwrap();
        let original = file.borrow().clone().unwrap();
        let hash = source.content_hash().unwrap();
        for (id, x, heading) in [("second", 8., 0.7), ("third", 15., 1.2)] {
            session
                .place_prefab(
                    session.revision(),
                    "cottage".into(),
                    hash.clone(),
                    &source,
                    id,
                    Transform {
                        translation: [x, 0., 0.],
                        rotation: [0., heading, 0.],
                        ..Transform::default()
                    },
                    None,
                )
                .unwrap();
        }
        let roof = |session: &ComponentSession, root: &str| {
            let id = &session.scene().prefabs[root].parts["center"].object;
            session
                .scene()
                .objects
                .iter()
                .find(|object| &object.id == id)
                .unwrap()
                .clone()
        };
        let mut third = roof(&session, "third");
        third.transform.translation[1] = 2.3;
        let renderer = third.components[0].id.clone();
        let Component::MeshRenderer { tint, .. } = &mut third.components[0].kind else {
            panic!("mesh")
        };
        *tint = [0.45, 0.55, 0.65, 1.0];
        session
            .put_object(session.revision(), third.clone())
            .unwrap();
        let mut first = roof(&session, "left");
        first.transform.rotation[2] = 0.67;
        session
            .put_object(session.revision(), first.clone())
            .unwrap();
        let before_apply = session.scene().clone();
        let revision = session.revision();
        assert!(session
            .apply_prefab_override(
                revision,
                "left",
                &first.id,
                &PrefabProperty::Transform(PrefabFields::Rotation),
                original.clone(),
                path.into(),
                |_| Err(SceneError::Conflict)
            )
            .is_err());
        assert_eq!(session.revision(), revision);
        assert_eq!(session.scene(), &before_apply);
        session
            .apply_prefab_override(
                revision,
                "left",
                &first.id,
                &PrefabProperty::Transform(PrefabFields::Rotation),
                original.clone(),
                path.into(),
                publish,
            )
            .unwrap();
        let applied = file.borrow().clone().unwrap();
        assert_ne!(applied, original);
        for root in ["left", "second", "third"] {
            assert_eq!(roof(&session, root).transform.rotation[2], 0.67);
        }
        assert_eq!(roof(&session, "third").transform.translation[1], 2.3);
        assert_eq!(roof(&session, "third").components, third.components);
        let placed = session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == "third")
            .unwrap();
        assert_eq!(
            (
                placed.transform.translation[0],
                placed.transform.rotation[1]
            ),
            (15., 1.2)
        );
        assert!(session.undo(session.revision()).is_err());
        session
            .move_history(session.revision(), true, |edit| {
                publish(edit)?;
                Ok(edit.path_hint.clone())
            })
            .unwrap();
        assert_eq!(session.scene(), &before_apply);
        assert_eq!(file.borrow().as_ref().unwrap(), &original);
        session
            .move_history(session.revision(), false, |edit| {
                publish(edit)?;
                Ok(edit.path_hint.clone())
            })
            .unwrap();
        assert_eq!(file.borrow().as_ref().unwrap(), &applied);
        let updated = PrefabSource::read_json(&applied).unwrap();
        session
            .revert_prefab_override(
                session.revision(),
                "third",
                &third.id,
                &PrefabProperty::Tint(renderer),
                &updated,
                &updated.content_hash().unwrap(),
            )
            .unwrap();
        assert_eq!(roof(&session, "third").transform.translation[1], 2.3);
        assert_ne!(roof(&session, "third").components, third.components);
        let before_group = session.scene().clone();
        let revision = session.revision();
        assert!(session
            .group_selection(revision, "village", "Village", &["second", &third.id])
            .is_err());
        assert_eq!(session.scene(), &before_group);
        session
            .group_selection(revision, "village", "Village", &["third", "second"])
            .unwrap();
        assert_eq!(session.scene().prefabs, before_group.prefabs);
        assert_eq!(file.borrow().as_ref().unwrap(), &applied);
        session.undo(revision + 1).unwrap();
        assert_eq!(session.scene(), &before_group);

        let directory = tempfile::tempdir().unwrap();
        let saved = directory.path().join("scene.json");
        session.save(&saved).unwrap();
        assert_eq!(
            ComponentSession::open(saved).unwrap().scene(),
            session.scene()
        );
    }

    #[test]
    fn a_static_override_is_kept_applied_and_reverted() {
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[1].parent = Some("left".into());
        let mut session = ComponentSession::new(scene).unwrap();
        let source = PrefabSource::from_selection(session.scene(), "left").unwrap();
        let file = RefCell::new(None::<Arc<[u8]>>);
        let publish = |edit: &PrefabFileEdit| {
            let mut live = file.borrow_mut();
            if *live != edit.before {
                return Err(SceneError::Conflict);
            }
            *live = edit.after.clone();
            Ok(())
        };
        let path = "Assets/Stall.prefab";
        session
            .link_prefab(0, "stall".into(), path.into(), &source, publish)
            .unwrap();
        let original = file.borrow().clone().unwrap();
        let hash = source.content_hash().unwrap();
        session
            .place_prefab(
                session.revision(),
                "stall".into(),
                hash.clone(),
                &source,
                "second",
                Transform {
                    translation: [8., 0., 0.],
                    ..Transform::default()
                },
                None,
            )
            .unwrap();
        let part = |session: &ComponentSession, root: &str| {
            let id = &session.scene().prefabs[root].parts["center"].object;
            session
                .scene()
                .objects
                .iter()
                .find(|object| &object.id == id)
                .unwrap()
                .clone()
        };
        let is_static = |object: &ObjectNode| match object.components[0].kind {
            Component::MeshRenderer { is_static, .. } => is_static,
            _ => panic!("mesh"),
        };
        let mut second = part(&session, "second");
        let renderer = second.components[0].id.clone();
        let Component::MeshRenderer {
            is_static: value, ..
        } = &mut second.components[0].kind
        else {
            panic!("mesh")
        };
        *value = true;
        session
            .put_object(session.revision(), second.clone())
            .unwrap();
        assert_eq!(
            session.scene().prefabs["second"].parts["center"]
                .static_overrides
                .len(),
            1
        );
        assert!(is_static(&part(&session, "second")));
        assert!(!is_static(&part(&session, "left")));

        let directory = tempfile::tempdir().unwrap();
        let saved = directory.path().join("scene.json");
        session.save(&saved).unwrap();
        assert!(std::fs::read_to_string(&saved)
            .unwrap()
            .contains("\"static_overrides\""));
        assert_eq!(
            ComponentSession::open(&saved).unwrap().scene(),
            session.scene()
        );

        session
            .apply_prefab_override(
                session.revision(),
                "second",
                &second.id,
                &PrefabProperty::Static(renderer),
                original,
                path.into(),
                publish,
            )
            .unwrap();
        assert!(is_static(&part(&session, "left")), "applied to the source");
        assert!(session.scene().prefabs["second"].parts["center"]
            .static_overrides
            .is_empty());

        let mut left = part(&session, "left");
        let renderer = left.components[0].id.clone();
        let Component::MeshRenderer {
            is_static: value, ..
        } = &mut left.components[0].kind
        else {
            panic!("mesh")
        };
        *value = false;
        session
            .put_object(session.revision(), left.clone())
            .unwrap();
        assert!(!is_static(&part(&session, "left")));
        let updated = PrefabSource::read_json(file.borrow().as_ref().unwrap()).unwrap();
        session
            .revert_prefab_override(
                session.revision(),
                "left",
                &left.id,
                &PrefabProperty::Static(renderer),
                &updated,
                &updated.content_hash().unwrap(),
            )
            .unwrap();
        assert!(is_static(&part(&session, "left")), "reverted to the source");
    }

    #[test]
    fn linked_script_reference_and_tags_survive_source_refresh_and_reopen() {
        use super::super::{ComponentInstance, ScriptMovement, ScriptSourceKind};
        use crate::BehaviorBinding;

        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].tags.push("source-tag".into());
        scene.objects[0].components.push(ComponentInstance {
            id: "script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("left".into()),
                    source_id: "targeting".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: Some(ScriptSourceKind::Asset),
                movement: ScriptMovement::Ordinary,
            },
        });
        let source = PrefabSource::from_selection(&scene, "left").unwrap();
        let mut session = ComponentSession::new(scene).unwrap();
        session
            .place_prefab(
                0,
                "shared".into(),
                source.content_hash().unwrap(),
                &source,
                "instance",
                Transform::default(),
                None,
            )
            .unwrap();
        let find = |scene: &ComponentScene| {
            scene
                .objects
                .iter()
                .find(|object| object.id == "instance")
                .unwrap()
                .clone()
        };
        let before = session.scene().clone();
        let mut edited = find(&before);
        edited.tags = vec!["instance-tag".into()];
        let Component::Script { binding, .. } = &mut edited.components[1].kind else {
            panic!("a Script at index 1")
        };
        binding.properties.insert(
            "target".into(),
            PropertyValue::ObjectRef(Some("right".into())),
        );
        session.put_object(1, edited.clone()).unwrap();
        session.undo(2).unwrap();
        assert_eq!(session.scene(), &before);
        session.redo(3).unwrap();
        assert_eq!(find(session.scene()), edited);

        let mut changed = source.scene().clone();
        changed.objects[0].tags.push("new-source-tag".into());
        let Component::Script { binding, .. } = &mut changed.objects[0].components[1].kind else {
            unreachable!()
        };
        binding
            .properties
            .insert("label".into(), PropertyValue::Text("new source".into()));
        let changed = PrefabSource::from_document(changed).unwrap();
        session
            .refresh_prefab(4, "shared", &changed.content_hash().unwrap(), &changed)
            .unwrap();
        let refreshed = find(session.scene());
        assert_eq!(refreshed.tags, edited.tags);
        let Component::Script { binding, .. } = &refreshed.components[1].kind else {
            unreachable!()
        };
        assert_eq!(
            binding.properties["target"],
            PropertyValue::ObjectRef(Some("right".into()))
        );
        assert_eq!(
            binding.properties["label"],
            PropertyValue::Text("new source".into())
        );
        assert!(!changed.scene().objects[0].components.iter().any(|component| {
            matches!(&component.kind, Component::Script { binding, .. } if binding.properties.contains_key("target"))
        }));

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("level.scene.json");
        session.save(&path).unwrap();
        let reopened = ComponentSession::open(&path).unwrap();
        assert_eq!(find(reopened.scene()), refreshed);
    }

    #[test]
    fn linked_layer_overrides_survive_refresh_reopen_and_slot_reuse() {
        use crate::physics_settings::{LayerAssignment, PhysicsSettings};

        let mut settings = PhysicsSettings::default();
        settings.set_layer_name(31, Some("Ground".into())).unwrap();
        settings.set_layer_name(1, Some("Enemy".into())).unwrap();
        let ground = settings.assignment(31).unwrap();
        let enemy = settings.assignment(1).unwrap();

        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].set_layer_assignment(ground);
        let source = PrefabSource::from_selection(&scene, "left").unwrap();
        let mut session = ComponentSession::new(scene).unwrap();
        for id in ["default", "override", "inherited"] {
            session
                .place_prefab(
                    session.revision(),
                    "shared".into(),
                    source.content_hash().unwrap(),
                    &source,
                    id,
                    Transform::default(),
                    None,
                )
                .unwrap();
        }
        let find = |session: &ComponentSession, id| {
            session
                .scene()
                .objects
                .iter()
                .find(|object| object.id == id)
                .unwrap()
                .clone()
        };
        assert_eq!(find(&session, "default").layer_assignment(), ground);
        for (id, assignment) in [
            ("default", LayerAssignment::default()),
            ("override", ground),
        ] {
            let mut edited = find(&session, id);
            if id == "override" {
                edited.set_layer_assignment(enemy);
                session
                    .put_object(session.revision(), edited.clone())
                    .unwrap();
            }
            edited.set_layer_assignment(assignment);
            session.put_object(session.revision(), edited).unwrap();
        }

        settings.set_layer_name(31, None).unwrap();
        settings.set_layer_name(31, Some("Pickup".into())).unwrap();
        let pickup = settings.assignment(31).unwrap();
        let mut changed = source.scene().clone();
        changed.objects[0].set_layer_assignment(pickup);
        let changed = PrefabSource::from_document(changed).unwrap();
        session
            .refresh_prefab(
                session.revision(),
                "shared",
                &changed.content_hash().unwrap(),
                &changed,
            )
            .unwrap();
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("level.scene.json");
        session.save(&path).unwrap();
        let reopened = ComponentSession::open(path).unwrap();
        assert_eq!(
            find(&reopened, "default").layer_assignment(),
            LayerAssignment::default()
        );
        let stale = find(&reopened, "override").layer_assignment();
        assert_eq!(stale, ground);
        assert_eq!(settings.effective_layer(stale), 0);
        assert_eq!(find(&reopened, "inherited").layer_assignment(), pickup);
        assert_eq!(
            settings.effective_layer(source.scene().objects[0].layer_assignment()),
            0
        );
    }

    #[test]
    fn external_reload_keeps_override_but_cannot_undo_into_old_source_or_alias_resources() {
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[1].parent = Some("left".into());
        scene
            .materials
            .insert("unrelated".into(), OpaqueMaterial::default());
        let mut session = ComponentSession::new(scene).unwrap();
        let source = PrefabSource::from_selection(session.scene(), "left").unwrap();
        session
            .link_prefab(
                0,
                "cottage".into(),
                "Assets/Cottage.prefab".into(),
                &source,
                |_| Ok(()),
            )
            .unwrap();
        let mut tampered = session.scene().clone();
        tampered
            .prefabs
            .get_mut("left")
            .unwrap()
            .materials
            .insert("paint".into(), "unrelated".into());
        let mut serialized = Vec::new();
        let mut raw: serde_json::Value = serde_json::from_slice(&source.bytes().unwrap()).unwrap();
        raw["scene"] = serde_json::to_value(tampered).unwrap();
        serde_json::to_writer(&mut serialized, &raw).unwrap();
        let failure = ComponentScene::read_json(serialized.as_slice()).unwrap_err();
        assert!(failure.to_string().contains("invalid material link"));

        let mut roof = session.scene().objects[1].clone();
        roof.transform.translation[1] = 2.0;
        session.put_object(1, roof).unwrap();
        let mut updated = source.scene().clone();
        updated.objects[1].transform.scale[1] = 1.25;
        let updated = PrefabSource::from_document(updated).unwrap();
        session
            .refresh_prefab(2, "cottage", &updated.content_hash().unwrap(), &updated)
            .unwrap();
        assert_eq!(session.scene().objects[1].transform.translation[1], 2.0);
        assert_eq!(session.scene().objects[1].transform.scale[1], 1.25);
        assert!(matches!(session.undo(3), Err(SceneError::NoUndo)));
        let mut another = session.scene().objects[1].clone();
        another.transform.translation[1] = 3.0;
        session.put_object(3, another).unwrap();
        session.undo(4).unwrap();
        assert_eq!(session.scene().objects[1].transform.translation[1], 2.0);
        assert_eq!(session.scene().objects[1].transform.scale[1], 1.25);
    }

    #[test]
    #[ignore = "explicit 5,000-object linked prefab scale check"]
    fn update_and_reopen_5000_linked_prefab_objects() {
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[1].parent = Some("left".into());
        let source = PrefabSource::from_selection(&scene, "left").unwrap();
        let bytes: Arc<[u8]> = source.bytes().unwrap().into();
        let hash = source.content_hash().unwrap();
        scene.objects.clear();
        for i in 0..2500 {
            let id = format!("cottage-{i}");
            let instance = source.new_instance(&id, "cottage".into(), hash.clone(), false);
            let mut update = source
                .materialize(
                    &id,
                    instance,
                    &HashMap::new(),
                    Some((
                        Transform {
                            translation: [i as f32 % 50. * 4., 0., (i / 50) as f32 * 4.],
                            ..Transform::default()
                        },
                        None,
                    )),
                )
                .unwrap();
            scene.objects.append(&mut update.objects);
            scene.prefabs.insert(id, update.instance);
        }
        let mut session = ComponentSession::new(scene).unwrap();
        let part = session.scene().prefabs["cottage-0"].parts["center"]
            .object
            .clone();
        let mut roof = session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == part)
            .unwrap()
            .clone();
        roof.transform.scale[1] = 1.25;
        session.put_object(0, roof).unwrap();
        let start = std::time::Instant::now();
        session
            .apply_prefab_override(
                1,
                "cottage-0",
                &part,
                &PrefabProperty::Transform(PrefabFields::Scale),
                bytes,
                "Assets/Cottage.prefab".into(),
                |_| Ok(()),
            )
            .unwrap();
        let elapsed = start.elapsed();
        assert_eq!(session.scene().objects.len(), 5000);
        assert_eq!(
            session
                .scene()
                .objects
                .iter()
                .filter(|object| object.transform.scale[1] == 1.25)
                .count(),
            2500
        );
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Village.json");
        session.save(&path).unwrap();
        assert_eq!(
            ComponentSession::open(path).unwrap().scene(),
            session.scene()
        );
        println!(
            "5,000 linked prefab objects: Apply and validation in {:.2} ms before source I/O",
            elapsed.as_secs_f64() * 1000.
        );
    }
}
