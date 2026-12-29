//! Apply for a child an instance added or removed: the child moves into the
//! prefab file, or the object is removed there, and every other copy
//! follows. As with a value (`component_prefab_apply.rs`), the parent may
//! come through several prefabs, and any of them can take the change: on
//! its own object, or as an added or removed child of the instance inside
//! it. Prefab Mode's own edits make the change in the file.
use super::prefab_apply::{close, open, shown, PrefabApplyLevel};
use super::prefab_chain::{held, Chains};
use super::{
    apply_changes, ComponentSession, PrefabFileEdit, PrefabLibrary, PrefabProperty, SceneChange,
};
use crate::component_scene::prefab::instance_id;
use crate::component_scene::references::{visit, Named};
use crate::component_scene::{
    Component, ComponentScene, ObjectNode, PrefabInstance, PrefabPart, MAX_PREFAB_NESTING,
};
use crate::{OpaqueMaterial, SceneError};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

/// An added child as the file of one prefab would hold it.
struct Copy {
    objects: Vec<ObjectNode>,
    /// Instances inside the child, by their root's ID in the file.
    links: BTreeMap<String, PrefabInstance>,
    materials: BTreeMap<String, OpaqueMaterial>,
    /// Each scene object and component ID, and its ID in the file.
    object_ids: HashMap<String, String>,
    component_ids: HashMap<String, String>,
}

/// The scene side of a child to copy: the instance it is on and the prefab
/// file `depth` steps inward that takes it.
struct Taking<'a> {
    link: &'a PrefabInstance,
    child: &'a str,
    chains: &'a Chains<'a>,
    depth: usize,
    /// The new parent's ID in the file.
    parent: &'a str,
    file: &'a ComponentScene,
}

/// `id`, or the next like it that `used` does not hold.
fn free(id: &str, used: &mut HashSet<String>) -> String {
    let id = std::iter::once(id.to_owned())
        .chain((2..).map(|n| format!("{id}-{n}")))
        .find(|id| !used.contains(id))
        .expect("an unused ID");
    used.insert(id.clone());
    id
}

fn used_ids(scene: &ComponentScene) -> HashSet<String> {
    let removed = scene.prefabs.values().flat_map(|link| {
        link.removed_objects
            .values()
            .flat_map(BTreeMap::values)
            .flat_map(|ids| ids.components.values().chain([&ids.object]))
    });
    scene
        .objects
        .iter()
        .flat_map(|object| {
            object
                .components
                .iter()
                .map(|component| &component.id)
                .chain([&object.id])
        })
        .chain(removed)
        .chain(scene.prefabs.values().flat_map(|link| {
            link.parts
                .values()
                .flat_map(|part| part.components.values())
        }))
        .cloned()
        .collect()
}

impl ComponentSession {
    /// [`Self::prefab_apply_levels`] for an added or removed child.
    pub(super) fn prefab_child_levels(
        &self,
        chains: &Chains<'_>,
        object: &str,
        property: &PrefabProperty,
    ) -> Vec<PrefabApplyLevel> {
        let Some((link, holder)) = self.child_holder(object, property) else {
            return Vec::new();
        };
        let mut levels = Vec::new();
        let (mut asset, mut source) = (link.asset.clone(), holder);
        while levels.len() <= MAX_PREFAB_NESTING {
            let Some(file) = chains.file(&asset) else {
                break;
            };
            let fits = match property {
                PrefabProperty::AddedObject(child) => self
                    .child_copy(&Taking {
                        link,
                        child,
                        chains,
                        depth: levels.len(),
                        parent: &source,
                        file: file.scene(),
                    })
                    .is_ok(),
                _ => file.scene().objects.iter().any(|item| item.id == source),
            };
            if !fits {
                break;
            }
            levels.push(PrefabApplyLevel {
                asset: asset.clone(),
                clears: Vec::new(),
                object: source.clone(),
                property: property.clone(),
            });
            let Some(held) = held(&file, &source) else {
                break;
            };
            // An inner prefab cannot remove its own root.
            if matches!(property, PrefabProperty::RemovedObject(_))
                && held.source == held.link.source_root
            {
                break;
            }
            let next = held.source.to_owned();
            asset = held.link.asset.clone();
            source = next;
        }
        levels.reverse();
        levels
    }

    /// The link that lists `property`, and the prefab object it is about:
    /// the parent of an added child, or the removed object.
    fn child_holder(
        &self,
        object: &str,
        property: &PrefabProperty,
    ) -> Option<(&PrefabInstance, String)> {
        let link = self
            .scene
            .prefabs
            .values()
            .find(|link| link.parts.values().any(|part| part.object == object))?;
        match property {
            PrefabProperty::AddedObject(child) if link.added_objects.contains(child) => {
                let parent = self
                    .scene
                    .objects
                    .iter()
                    .find(|item| &item.id == child)?
                    .parent
                    .as_deref()?;
                let (source, _) = link.parts.iter().find(|(_, part)| part.object == parent)?;
                Some((link, source.clone()))
            }
            PrefabProperty::RemovedObject(source) if link.removed_objects.contains_key(source) => {
                Some((link, source.clone()))
            }
            _ => None,
        }
    }

    /// The added child with everything below it, as the file would hold it.
    /// Refused when it names something outside the instance.
    fn child_copy(&self, taking: &Taking<'_>) -> Result<Copy, SceneError> {
        let scene = &self.scene;
        let subtree = self.subtree(&[taking.child]);
        let name = subtree
            .iter()
            .find(|object| object.id == taking.child)
            .map_or(taking.child, |object| object.name.as_str());
        let mut used = used_ids(taking.file);
        let mut object_ids = HashMap::new();
        let mut component_ids = HashMap::new();
        let links: BTreeMap<&str, &PrefabInstance> = subtree
            .iter()
            .filter_map(|object| {
                let (root, link) = scene.prefabs.get_key_value(&object.id)?;
                Some((root.as_str(), link))
            })
            .collect();
        for object in &subtree {
            object_ids.insert(object.id.clone(), free(&object.id, &mut used));
            for component in &object.components {
                component_ids.insert(component.id.clone(), free(&component.id, &mut used));
            }
        }
        // A component an instance inside removed keeps its reserved ID.
        for part in links.values().flat_map(|link| link.parts.values()) {
            for id in part.components.values() {
                if !component_ids.contains_key(id) {
                    component_ids.insert(id.clone(), free(id, &mut used));
                }
            }
        }

        // A part of the instance, as the file names it.
        let part_object = |id: &str| -> Option<String> {
            let (source, _) = taking
                .link
                .parts
                .iter()
                .find(|(_, part)| part.object == id)?;
            let chain = taking.chains.objects(&taking.link.asset, source);
            chain.get(taking.depth).map(|(_, id)| id.clone())
        };
        let part_component = |id: &str| -> Option<String> {
            let (object, source) = taking.link.parts.iter().find_map(|(object, part)| {
                let source = super::prefab_chain::source_component(part, id)?;
                Some((object, source))
            })?;
            let chain = taking.chains.components(&taking.link.asset, object, source);
            chain.get(taking.depth).map(|(_, id)| id.clone())
        };

        let mut materials = BTreeMap::new();
        let mut material_ids: HashMap<String, String> = HashMap::new();
        for (root, link) in &links {
            let root = &object_ids[*root];
            for (source, id) in &link.materials {
                material_ids.insert(id.clone(), instance_id(root, "material", source));
            }
        }
        let mut taken_materials: HashSet<String> = taking.file.materials.keys().cloned().collect();
        let mut material = |id: &mut String| -> Result<(), SceneError> {
            let value = scene
                .materials
                .get(id.as_str())
                .ok_or_else(|| invalid(format!("Missing prefab material {id}.")))?;
            if value.base_color_render_texture.is_some() {
                return Err(invalid(format!(
                    "{name} shows a camera's picture, which a prefab can't take this way."
                )));
            }
            let own = taking.link.materials.iter().find_map(|(source, at)| {
                (at == id && taking.file.materials.contains_key(source)).then_some(source)
            });
            let next = match (material_ids.get(id.as_str()), own) {
                (Some(next), _) => next.clone(),
                (None, Some(source)) if taking.depth == 0 => source.clone(),
                _ => free(id, &mut taken_materials),
            };
            if !taking.file.materials.contains_key(&next) {
                materials.insert(next.clone(), value.clone());
            }
            material_ids.insert(id.clone(), next.clone());
            *id = next;
            Ok(())
        };

        let mut objects = Vec::with_capacity(subtree.len());
        for object in &subtree {
            let mut copy = (*object).clone();
            copy.id.clone_from(&object_ids[&object.id]);
            copy.parent = if object.id == taking.child {
                Some(taking.parent.to_owned())
            } else {
                object
                    .parent
                    .as_ref()
                    .map(|parent| object_ids[parent].clone())
            };
            for component in &mut copy.components {
                component.id = component_ids[&component.id].clone();
                let mut outside = false;
                visit(&mut component.kind, &mut |named| {
                    let (id, next) = match named {
                        Named::Object(id) => {
                            let next = object_ids.get(id).cloned().or_else(|| part_object(id));
                            (id, next)
                        }
                        Named::Component(id) => {
                            let next = component_ids
                                .get(id)
                                .cloned()
                                .or_else(|| part_component(id));
                            (id, next)
                        }
                    };
                    match next {
                        Some(next) => *id = next,
                        None => outside = true,
                    }
                });
                if outside {
                    return Err(invalid(format!(
                        "{name} names an object outside the prefab, so it can't be applied."
                    )));
                }
                match &mut component.kind {
                    Component::MeshRenderer {
                        material: Some(id), ..
                    }
                    | Component::Foliage(crate::foliage::Foliage {
                        material: Some(id), ..
                    }) => material(id)?,
                    Component::Script {
                        source_kind: None, ..
                    } => {
                        return Err(invalid(format!(
                            "{name} has a script without a file, so it can't be applied."
                        )));
                    }
                    Component::Camera {
                        output: Some(crate::camera_output::CameraOutput::Texture { .. }),
                        ..
                    } => {
                        return Err(invalid(format!(
                            "{name} has a camera that draws a picture, so it can't be applied."
                        )));
                    }
                    _ => {}
                }
            }
            objects.push(copy);
        }

        let mut copied = BTreeMap::new();
        for (root, link) in links {
            let mut link = link.clone();
            for part in link.parts.values_mut() {
                part.object = object_ids[&part.object].clone();
                for id in part.components.values_mut() {
                    *id = component_ids[id.as_str()].clone();
                }
                part.added_components = part
                    .added_components
                    .iter()
                    .map(|id| component_ids[id].clone())
                    .collect();
                for id in part.material_overrides.values_mut() {
                    material(id)?;
                }
                if let Some(object) = objects.iter().find(|object| object.id == part.object) {
                    part.sync_script_overrides(object);
                }
            }
            // Materials of the instance that no renderer shows any more.
            for id in link.materials.values_mut() {
                material(id)?;
            }
            if !link.sources.is_empty() {
                return Err(invalid(format!(
                    "{name} has a script without a file, so it can't be applied."
                )));
            }
            link.added_objects = link
                .added_objects
                .iter()
                .map(|id| object_ids[id].clone())
                .collect();
            copied.insert(object_ids[root].clone(), link);
        }
        Ok(Copy {
            objects,
            links: copied,
            materials,
            object_ids,
            component_ids,
        })
    }

    /// [`Self::apply_prefab_override_at`] for an added or removed child.
    pub(super) fn apply_prefab_child(
        &mut self,
        expected: u64,
        (object, property): (&str, &PrefabProperty),
        level: &str,
        library: &PrefabLibrary,
        publish: impl FnMut(&PrefabFileEdit) -> Result<(), SceneError>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let (root, link) = self
            .scene
            .prefabs
            .iter()
            .find(|(_, link)| link.parts.values().any(|part| part.object == object))
            .ok_or_else(|| invalid("Choose a prefab instance property."))?;
        let before = library.resolve(&link.asset)?;
        if link.source_hash != before.hash {
            return Err(SceneError::Conflict);
        }
        let chains = Chains::new(library);
        let mut instance = link.clone();
        instance.take_override(object, property)?;
        let levels = self.prefab_child_levels(&chains, object, property);
        let at = levels.iter().position(|item| item.asset == level);
        let Some(at) = at else {
            // Say what stops the outermost prefab, which is always asked.
            if let Some(reason) = self.child_refusal(&chains, object, property) {
                return Err(reason);
            }
            return Err(invalid(format!(
                "{} can't take this change.",
                library.name(level)
            )));
        };
        let chosen = &levels[at];
        // `levels` is inner first; the instance's own prefab is depth 0.
        let depth = levels.len() - 1 - at;

        let mut draft = open(library, &chosen.asset)?;
        let mut copy = None;
        match property {
            PrefabProperty::AddedObject(child) => {
                let taken = self.child_copy(&Taking {
                    link,
                    child,
                    chains: &chains,
                    depth,
                    parent: &chosen.object,
                    file: draft.scene(),
                })?;
                let end = draft.scene().objects.len();
                let materials = taken
                    .materials
                    .iter()
                    .map(|(id, value)| SceneChange::Material {
                        id: id.clone(),
                        value: Some(value.clone()),
                    });
                let objects =
                    taken
                        .objects
                        .iter()
                        .enumerate()
                        .map(|(offset, object)| SceneChange::Insert {
                            index: end + offset,
                            object: object.clone(),
                        });
                let links = taken.links.iter().map(|(root, link)| SceneChange::Prefab {
                    root: root.clone(),
                    value: Some(link.clone()),
                });
                let changes: Vec<_> = materials.chain(objects).chain(links).collect();
                draft.commit(changes)?;
                copy = Some(taken);
            }
            _ => {
                let revision = draft.revision();
                // Scripts let go of the object, as they did on this instance.
                draft.remove_and_release(revision, &[&chosen.object], true)?;
            }
        }
        let source = close(draft)?;
        let after: Arc<[u8]> = source.bytes()?.into();
        library.check_save(&chosen.asset, Arc::clone(&after))?;
        let path_hint = library.name(&chosen.asset).to_owned();
        let files = library.with_file(&chosen.asset, &path_hint, Arc::clone(&after));
        let edit = PrefabFileEdit {
            asset: chosen.asset.clone(),
            path_hint,
            before: library.bytes(&chosen.asset).cloned(),
            after: Some(after),
        };

        let mut inner = Vec::new();
        let mut kept = Vec::new();
        if let Some(copy) = &copy {
            // The child's objects are the prefab's now, with the scene IDs
            // they had, and the instances inside it are the prefab's too.
            let resolved = files.resolve(&instance.asset)?;
            let chains = Chains::new(&files);
            let known: HashSet<&str> = before
                .source
                .scene()
                .objects
                .iter()
                .map(|object| object.id.as_str())
                .collect();
            let back = |ids: &HashMap<String, String>| -> HashMap<String, String> {
                ids.iter()
                    .map(|(scene, file)| (file.clone(), scene.clone()))
                    .collect()
            };
            let (objects, components) = (back(&copy.object_ids), back(&copy.component_ids));
            let at_level = |chain: Vec<(String, String)>| {
                chain
                    .into_iter()
                    .nth(depth)
                    .filter(|(asset, _)| asset == &chosen.asset)
                    .map(|(_, id)| id)
            };
            for new in &resolved.source.scene().objects {
                if known.contains(new.id.as_str()) {
                    continue;
                }
                let Some(scene_id) = at_level(chains.objects(&instance.asset, &new.id))
                    .and_then(|id| objects.get(&id).cloned())
                else {
                    continue;
                };
                let components = new
                    .components
                    .iter()
                    .filter_map(|component| {
                        let chain = chains.components(&instance.asset, &new.id, &component.id);
                        let id = components.get(&at_level(chain)?)?;
                        Some((component.id.clone(), id.clone()))
                    })
                    .collect();
                instance.parts.insert(
                    new.id.clone(),
                    PrefabPart {
                        object: scene_id,
                        components,
                        ..PrefabPart::default()
                    },
                );
            }
            inner = copy
                .object_ids
                .keys()
                .filter(|id| self.scene.prefabs.contains_key(*id))
                .cloned()
                .collect();
            kept = copy.object_ids.keys().cloned().collect();
            kept.sort_unstable();
        }

        let root = root.clone();
        let edited = [edit.asset.as_str()];
        let (mut changes, dropped) =
            self.prefab_refresh_library(&files, &edited, Some((&root, instance)))?;
        inner.sort_unstable();
        changes.extend(
            inner
                .into_iter()
                .map(|root| SceneChange::Prefab { root, value: None }),
        );
        let mut after = (*self.scene).clone();
        apply_changes(changes.iter().cloned(), &mut after);
        for id in &kept {
            if shown(&self.scene, id) != shown(&after, id) {
                let name = self
                    .scene
                    .objects
                    .iter()
                    .find(|object| &object.id == id)
                    .map_or(id.as_str(), |object| &object.name);
                return Err(invalid(format!(
                    "{name} would not stay as it is, so nothing changed."
                )));
            }
        }
        let revision = self.commit_with_files(changes, vec![edit], publish, None, || Ok(()))?;
        self.prefab_drops.extend(dropped);
        Ok(revision)
    }

    /// Why no prefab can take an added child, if that is so.
    pub fn prefab_child_refusal(
        &self,
        library: &PrefabLibrary,
        object: &str,
        property: &PrefabProperty,
    ) -> Option<String> {
        self.child_refusal(&Chains::new(library), object, property)
            .map(|error| error.to_string())
    }

    /// Why the instance's own prefab cannot take the child.
    fn child_refusal(
        &self,
        chains: &Chains<'_>,
        object: &str,
        property: &PrefabProperty,
    ) -> Option<SceneError> {
        let PrefabProperty::AddedObject(child) = property else {
            return None;
        };
        let (link, parent) = self.child_holder(object, property)?;
        let file = chains.file(&link.asset)?;
        self.child_copy(&Taking {
            link,
            child,
            chains,
            depth: 0,
            parent: &parent,
            file: file.scene(),
        })
        .err()
    }
}
