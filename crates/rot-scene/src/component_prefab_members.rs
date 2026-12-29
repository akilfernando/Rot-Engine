//! Child objects an instance added to its prefab's objects, and prefab
//! objects it removed. The instance lists both; its parts are only the
//! prefab objects that are there. An added child is an ordinary scene object
//! whose parent is a part, so it keeps its place in the scene when the
//! prefab changes. A removed object takes everything below it along.
use super::{invalid, ObjectNode, PrefabInstance, PrefabPart, RemovedObject};
use crate::component_scene::references::{Cleared, Gone};
use crate::component_scene::{Component, ComponentInstance, ComponentScene};
use crate::timeline_property::component_type;
use crate::{validate_id, SceneError};
use std::collections::{HashMap, HashSet};

/// The refusal for giving one of the prefab's own objects another parent.
pub(super) fn moved(name: &str) -> SceneError {
    invalid(format!(
        "{name} belongs to a prefab. Open the prefab or unpack this one to move it."
    ))
}

/// Every object under an instance is one of its parts or listed as added,
/// and the lists name nothing else. `owners` gives each part's instance.
pub(super) fn validate(
    scene: &ComponentScene,
    indices: &HashMap<&str, usize>,
    owners: &HashMap<&str, &str>,
) -> Result<(), SceneError> {
    let name = |id: &str| {
        indices
            .get(id)
            .map_or_else(|| id.to_owned(), |&index| scene.objects[index].name.clone())
    };
    for (root, instance) in &scene.prefabs {
        let refuse = |list: &str, id: &str, why: &str| {
            Err(invalid(format!(
                "Prefab instance {} ({root}): {list} names {id}, {why}",
                name(root)
            )))
        };
        for id in &instance.added_objects {
            let Some(&index) = indices.get(id.as_str()) else {
                return refuse("added_objects", id, "which is not in the scene.");
            };
            if owners.get(id.as_str()) == Some(&root.as_str()) {
                return refuse("added_objects", id, "which is one of the prefab's parts.");
            }
            let parent = scene.objects[index].parent.as_deref();
            if parent.and_then(|parent| owners.get(parent)) != Some(&root.as_str()) {
                return refuse(
                    "added_objects",
                    id,
                    "whose parent is not a part of the instance.",
                );
            }
        }
        let mut seen = HashSet::new();
        for (top, ids) in &instance.removed_objects {
            validate_id(top)?;
            if *top == instance.source_root {
                return refuse("removed_objects", top, "the prefab's root, which stays.");
            }
            for (source, ids) in ids {
                validate_id(source)?;
                validate_id(&ids.object)?;
                for (source, id) in &ids.components {
                    validate_id(source)?;
                    validate_id(id)?;
                }
                if !seen.insert(source.as_str()) {
                    return refuse("removed_objects", source, "which is listed twice.");
                }
            }
            for id in ids.keys().chain([top]) {
                if instance.parts.contains_key(id) {
                    return refuse("removed_objects", id, "which is still in parts.");
                }
            }
        }
    }
    for object in &scene.objects {
        let owner = owners.get(object.id.as_str()).copied();
        let above = object
            .parent
            .as_deref()
            .and_then(|id| owners.get(id))
            .copied();
        if above == owner {
            continue;
        }
        if let Some(owner) = owner.filter(|owner| *owner != object.id) {
            return Err(invalid(format!(
                "{} is a part of the prefab instance {} and must stay under it.",
                object.name,
                name(owner)
            )));
        }
        if let Some(above) = above {
            if !scene.prefabs[above].added_objects.contains(&object.id) {
                return Err(invalid(format!(
                    "{} is under the prefab instance {} but not in its added_objects.",
                    object.name,
                    name(above)
                )));
            }
        }
    }
    Ok(())
}

impl ComponentScene {
    /// Unpack each prefab instance whose objects no longer fit its link: a
    /// part or an added child is gone, or something else is under a part.
    /// For a running game, where links are only editing metadata.
    pub fn unpack_changed_prefabs(&mut self) {
        if self.prefabs.is_empty() {
            return;
        }
        let parents: HashMap<&str, Option<&str>> = self
            .objects
            .iter()
            .map(|object| (object.id.as_str(), object.parent.as_deref()))
            .collect();
        let owners: HashMap<&str, &str> = self
            .prefabs
            .iter()
            .flat_map(|(root, link)| {
                let parts = link.parts.values();
                parts.map(move |part| (part.object.as_str(), root.as_str()))
            })
            .collect();
        let owner_above = |id: &str| {
            let parent = parents.get(id).copied().flatten()?;
            owners.get(parent).copied()
        };
        let mut changed: HashSet<String> = HashSet::new();
        for (root, link) in &self.prefabs {
            let here = Some(root.as_str());
            if link
                .parts
                .values()
                .any(|part| !parents.contains_key(part.object.as_str()))
                || link.added_objects.iter().any(|id| owner_above(id) != here)
            {
                changed.insert(root.clone());
            }
        }
        for object in &self.objects {
            let id = object.id.as_str();
            if let Some(above) = owner_above(id) {
                if owners.get(id) != Some(&above) && !self.prefabs[above].added_objects.contains(id)
                {
                    changed.insert(above.to_owned());
                }
            }
        }
        self.prefabs.retain(|root, _| !changed.contains(root));
    }
}

/// The prefab objects that are gone from `instance`, each with the listed
/// removed object it is or is below.
pub(super) fn hidden<'a>(
    source: &'a ComponentScene,
    root: &str,
    instance: &PrefabInstance,
) -> Result<HashMap<&'a str, &'a str>, SceneError> {
    let mut hidden = HashMap::new();
    if instance.removed_objects.is_empty() {
        return Ok(hidden);
    }
    if instance.removed_objects.contains_key(root) {
        return Err(invalid("The root of a prefab instance cannot be removed."));
    }
    let parents: HashMap<&str, Option<&str>> = source
        .objects
        .iter()
        .map(|object| (object.id.as_str(), object.parent.as_deref()))
        .collect();
    // Each object is walked over once: a path ends at one already known.
    let mut known: HashMap<&'a str, Option<&'a str>> = HashMap::new();
    for object in &source.objects {
        let mut path = Vec::new();
        let mut at = Some(object.id.as_str());
        let top = loop {
            let Some(id) = at else { break None };
            if let Some(top) = known.get(id) {
                break *top;
            }
            path.push(id);
            if instance.removed_objects.contains_key(id) {
                break Some(id);
            }
            at = parents.get(id).copied().flatten();
        };
        for id in path {
            known.insert(id, top);
        }
    }
    hidden.extend(known.into_iter().filter_map(|(id, top)| Some((id, top?))));
    Ok(hidden)
}

impl RemovedObject {
    /// The part to put back. An ID something in `current` took since is
    /// numbered.
    fn unused(self, current: &HashMap<&str, &ObjectNode>) -> PrefabPart {
        let free = |id: &str, taken: &dyn Fn(&str) -> bool| {
            std::iter::once(id.to_owned())
                .chain((2..).map(|n| format!("{id}-{n}")))
                .find(|id| !taken(id))
                .expect("an unused ID")
        };
        let mut components = self.components;
        let taken: HashSet<&str> = current
            .values()
            .flat_map(|object| &object.components)
            .map(|component| component.id.as_str())
            .collect();
        for id in components.values_mut() {
            *id = free(id, &|id| taken.contains(id));
        }
        PrefabPart {
            object: free(&self.object, &|id| current.contains_key(id)),
            components,
            ..PrefabPart::default()
        }
    }
}

/// Bring the recorded IDs in step with the prefab: a part that moved below
/// a removed object goes with it, and one that moved out comes back.
pub(super) fn settle(
    instance: &mut PrefabInstance,
    source: &ComponentScene,
    hidden: &HashMap<&str, &str>,
    current: &HashMap<&str, &ObjectNode>,
) {
    let mut pool = std::collections::BTreeMap::new();
    for ids in instance.removed_objects.values_mut() {
        pool.append(ids);
    }
    if hidden.is_empty() && pool.is_empty() {
        return;
    }
    for object in &source.objects {
        if let Some(&top) = hidden.get(object.id.as_str()) {
            let ids = match instance.parts.remove(&object.id) {
                Some(part) => Some(RemovedObject {
                    object: part.object,
                    components: part.components,
                }),
                None => pool.remove(&object.id),
            };
            if let (Some(ids), Some(branch)) = (ids, instance.removed_objects.get_mut(top)) {
                branch.insert(object.id.clone(), ids);
            }
        } else if !instance.parts.contains_key(&object.id) {
            if let Some(ids) = pool.remove(&object.id) {
                instance
                    .parts
                    .insert(object.id.clone(), ids.unused(current));
            }
        }
    }
}

impl PrefabInstance {
    /// Take the prefab object `source` off the parts and list it under
    /// `top`, the removed object it is or is below. Its overrides go: their
    /// values were on the object.
    pub(in crate::component_scene) fn remove_part(&mut self, source: &str, top: &str) {
        let Some(part) = self.parts.remove(source) else {
            return;
        };
        self.removed_objects
            .entry(top.to_owned())
            .or_default()
            .insert(
                source.to_owned(),
                RemovedObject {
                    object: part.object,
                    components: part.components,
                },
            );
    }

    /// Revert a removal: the object and what was below it are parts again,
    /// with the scene IDs they had where nothing took them since.
    pub(in crate::component_scene) fn restore_part(
        &mut self,
        source: &str,
        current: &HashMap<&str, &ObjectNode>,
    ) -> Result<(), SceneError> {
        let ids = self
            .removed_objects
            .remove(source)
            .ok_or_else(|| invalid("This prefab property has no override."))?;
        self.parts.extend(
            ids.into_iter()
                .map(|(source, ids)| (source, ids.unused(current))),
        );
        Ok(())
    }
}

impl PrefabPart {
    /// Give every Script override the value the live object holds.
    pub(in crate::component_scene) fn sync_script_overrides(&mut self, object: &ObjectNode) {
        for (source, values) in &mut self.script_overrides {
            let id = &self.components[source];
            let properties = object.components.iter().find_map(|item| match &item.kind {
                Component::Script { binding, .. } if &item.id == id => Some(&binding.properties),
                _ => None,
            });
            for (name, value) in values {
                *value = properties.and_then(|all| all.get(name)).cloned();
            }
        }
    }
}

/// What the instance removed, by prefab IDs.
pub(super) struct Removed<'a> {
    objects: &'a HashMap<&'a str, &'a str>,
    components: HashSet<&'a str>,
    root: &'a str,
}

impl<'a> Removed<'a> {
    pub fn new(
        source: &'a ComponentScene,
        root: &'a str,
        hidden: &'a HashMap<&'a str, &'a str>,
    ) -> Self {
        let components = if hidden.is_empty() {
            HashSet::new()
        } else {
            source
                .objects
                .iter()
                .filter(|object| hidden.contains_key(object.id.as_str()))
                .flat_map(|object| &object.components)
                .map(|component| component.id.as_str())
                .collect()
        };
        Self {
            objects: hidden,
            components,
            root,
        }
    }

    /// Empty the fields of a prefab component that name something removed.
    pub fn clear(&self, component: &mut ComponentInstance) -> Result<Vec<Cleared>, SceneError> {
        if self.objects.is_empty() {
            return Ok(Vec::new());
        }
        Gone {
            object: &|id| self.objects.contains_key(id),
            component: &|id| self.components.contains(id),
            fallback: &|_| self.root.to_owned(),
        }
        .clear_component(component)
    }
}

/// Whether the part keeps its own value for the field `cleared`.
fn own_value(part: &PrefabPart, source: &str, cleared: &Cleared) -> bool {
    let below = |a: &str, b: &str| {
        a.strip_prefix(b)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    part.script_overrides
        .get(source)
        .is_some_and(|values| values.contains_key(&cleared.field))
        || part.field_overrides.get(source).is_some_and(|paths| {
            paths
                .iter()
                .any(|path| below(&cleared.path, path) || below(path, &cleared.path))
        })
}

/// Refuse a field that cannot be empty and has no value of the instance's
/// own. Returns a message for each field that is newly empty: the prefab
/// gained a reference to something this instance removed.
pub(super) fn check_cleared(
    object: &ObjectNode,
    component: &ComponentInstance,
    source: &str,
    part: &PrefabPart,
    live: Option<&ComponentInstance>,
    cleared: &[Cleared],
) -> Result<Vec<String>, SceneError> {
    let kind = component_type(&component.kind).replace('_', " ");
    let mut messages = Vec::new();
    for item in cleared {
        if item.path.is_empty() || own_value(part, source, item) {
            continue;
        }
        if item.fallback.is_some() {
            return Err(invalid(format!(
                "{}'s {kind} needs an object this instance removed ({}). Revert the removal.",
                object.name, item.field
            )));
        }
        let now = super::component_field(component, &item.path);
        if live.is_none_or(|live| super::component_field(live, &item.path) != now) {
            messages.push(format!(
                "{}'s {kind} names an object this instance removed. Its {} is empty here.",
                object.name, item.field
            ));
        }
    }
    Ok(messages)
}
