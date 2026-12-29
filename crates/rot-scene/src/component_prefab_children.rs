//! Children added to and removed from a prefab instance, as scene edits
//! record them and as a refresh carries them. The lists themselves are in
//! `component_prefab_members.rs`.
use super::{ComponentSession, Materialization, SceneChange};
use crate::component_scene::references::Gone;
use crate::component_scene::{Component, ObjectNode, PrefabInstance};
use crate::hierarchy::Pose;
use crate::timeline_property::component_type;
use crate::{SceneError, Transform};
use std::collections::{BTreeMap, HashMap, HashSet};

#[cfg(test)]
#[path = "component_prefab_children_tests.rs"]
pub(super) mod tests;

/// An added child whose parent left the prefab, on the nearest part that
/// remains.
#[derive(Clone, Debug)]
pub(super) struct MovedChild {
    pub object: String,
    name: String,
    from: String,
    pub to: String,
    /// The pose could not be kept under the new parent.
    displaced: bool,
}

impl MovedChild {
    pub fn message(&self) -> String {
        let Self { name, from, to, .. } = self;
        let place = if self.displaced {
            " Its place could not be kept."
        } else {
            ""
        };
        format!("{from} is gone from the prefab. {name}, added to it, is now on {to}.{place}")
    }
}

/// The objects a list of changes writes and removes, by ID.
struct Edited<'a> {
    written: HashMap<&'a str, &'a ObjectNode>,
    removed: Vec<&'a ObjectNode>,
}

impl<'a> Edited<'a> {
    fn new(changes: &'a [SceneChange], objects: &'a [ObjectNode]) -> Self {
        let mut written = HashMap::new();
        let mut removed = Vec::new();
        for change in changes {
            match change {
                SceneChange::Insert { object, .. } | SceneChange::Replace { object, .. } => {
                    written.insert(object.id.as_str(), object);
                }
                SceneChange::InsertCopies(copies) | SceneChange::InsertObjects(copies) => {
                    written.extend(
                        copies
                            .iter()
                            .map(|(_, object)| (object.id.as_str(), object)),
                    );
                }
                SceneChange::Remove { index } => removed.push(&objects[*index]),
                SceneChange::RemoveObjects(indices) => {
                    removed.extend(indices.iter().map(|&index| &objects[index]));
                }
                _ => {}
            }
        }
        removed.retain(|object| !written.contains_key(object.id.as_str()));
        Self { written, removed }
    }
}

/// `object` without what names one of `gone` or a component on one.
fn without_references(
    object: &ObjectNode,
    gone: &HashSet<&str>,
    components: &HashSet<&str>,
) -> Result<ObjectNode, SceneError> {
    let mut object = object.clone();
    let gone = Gone {
        object: &|id| gone.contains(id),
        component: &|id| components.contains(id),
        // The edit cannot leave such a field naming something gone, so
        // whatever it names now is a change of its own.
        fallback: &|id| id.to_owned(),
    };
    for component in &mut object.components {
        gone.clear_component(component)?;
    }
    Ok(object)
}

impl ComponentSession {
    /// The instance each prefab part belongs to, by object ID.
    pub(super) fn part_owners(&self) -> HashMap<&str, &str> {
        self.scene
            .prefabs
            .iter()
            .flat_map(|(root, instance)| {
                instance
                    .parts
                    .values()
                    .map(move |part| (part.object.as_str(), root.as_str()))
            })
            .collect()
    }

    /// The link changes that go with authored object edits: values that now
    /// differ from the prefab, and children added and removed.
    pub(super) fn prefab_object_edits(
        &self,
        changes: &[SceneChange],
    ) -> Result<Vec<SceneChange>, SceneError> {
        let scene = &self.scene;
        let Edited { written, removed } = Edited::new(changes, &scene.objects);
        if written.is_empty() && removed.is_empty() {
            return Ok(Vec::new());
        }
        let owners = self.part_owners();
        let current = self.prefab_objects();
        let gone: HashSet<&str> = removed.iter().map(|object| object.id.as_str()).collect();
        let mut links: BTreeMap<&str, Option<PrefabInstance>> = scene
            .prefabs
            .keys()
            .filter(|root| gone.contains(root.as_str()))
            .map(|root| (root.as_str(), None))
            .collect();

        // Parts that go: the topmost ones are what the instance removed.
        let mut lost: HashSet<&str> = HashSet::new();
        for object in &removed {
            let Some(&root) = owners.get(object.id.as_str()) else {
                continue;
            };
            let Some(link) = links
                .entry(root)
                .or_insert_with(|| Some(scene.prefabs[root].clone()))
            else {
                continue;
            };
            let mut top = *object;
            while let Some(above) = top
                .parent
                .as_deref()
                .filter(|parent| gone.contains(parent))
                .and_then(|parent| current.get(parent))
            {
                top = above;
            }
            let parts = &scene.prefabs[root].parts;
            let source = |id: &str| {
                parts
                    .iter()
                    .find_map(|(source, part)| (part.object == id).then_some(source.as_str()))
            };
            // Below an added child there are no parts of this instance.
            if let Some((source, top)) = source(&object.id).zip(source(&top.id)) {
                link.remove_part(source, top);
                lost.insert(root);
            }
        }

        let above = |object: &ObjectNode| {
            let parent = object.parent.as_deref()?;
            owners.get(parent).copied()
        };
        let mut list = |root: &str, change: &dyn Fn(&mut PrefabInstance)| {
            let (root, link) = scene.prefabs.get_key_value(root).expect("a linked root");
            if let Some(link) = links
                .entry(root)
                .or_insert_with(|| Some(link.clone()))
                .as_mut()
            {
                change(link);
            }
        };
        for object in &removed {
            if let Some(root) = above(object) {
                list(root, &|link| {
                    link.added_objects.remove(&object.id);
                });
            }
        }
        for (id, new) in &written {
            // A part stays under its own instance.
            if owners.get(id).is_some_and(|root| root != id) {
                continue;
            }
            let was = current.get(id).and_then(|old| above(old));
            let now = above(new);
            if was != now {
                if let Some(root) = was {
                    list(root, &|link| {
                        link.added_objects.remove(*id);
                    });
                }
            }
            if let Some(root) = now {
                if !scene.prefabs[root].added_objects.contains(*id) {
                    list(root, &|link| {
                        link.added_objects.insert((*id).to_owned());
                    });
                }
            }
        }

        let gone_components: HashSet<&str> = if lost.is_empty() {
            HashSet::new()
        } else {
            removed
                .iter()
                .flat_map(|object| &object.components)
                .map(|component| component.id.as_str())
                .collect()
        };
        for (id, new) in &written {
            let Some((&root, old)) = owners.get(id).zip(current.get(id)) else {
                continue;
            };
            let Some(link) = links
                .entry(root)
                .or_insert_with(|| Some(scene.prefabs[root].clone()))
            else {
                continue;
            };
            if lost.contains(root) {
                // Losing a reference to a removed part is no change of the
                // instance's own: the reference returns with the part.
                let old = without_references(old, &gone, &gone_components)?;
                link.record_object_edit(&old, new)?;
                if let Some(part) = link.parts.values_mut().find(|part| part.object == **id) {
                    part.sync_script_overrides(new);
                }
            } else {
                link.record_object_edit(old, new)?;
            }
        }
        Ok(links
            .into_iter()
            .filter(|(root, value)| value.as_ref() != scene.prefabs.get(*root))
            .map(|(root, value)| SceneChange::Prefab {
                root: root.to_owned(),
                value,
            })
            .collect())
    }

    /// The link change for a new object `id` under `parent`, when that is a
    /// part of an instance.
    pub(super) fn added_under(&self, parent: &str, id: &str) -> Option<SceneChange> {
        let (root, link) = self
            .scene
            .prefabs
            .iter()
            .find(|(_, link)| link.parts.values().any(|part| part.object == parent))?;
        let mut link = link.clone();
        link.added_objects.insert(id.to_owned());
        Some(SceneChange::Prefab {
            root: root.clone(),
            value: Some(link),
        })
    }

    /// For the objects marked in `remove`: empty the Script properties of
    /// the parts that stay which name a removed part of their instance.
    /// With `everywhere`, every object that stays. Returns what to say when
    /// another component cannot do without one.
    pub(super) fn release_removed_parts(
        &self,
        remove: &[bool],
        changes: &mut Vec<SceneChange>,
        everywhere: bool,
    ) -> Result<Option<String>, SceneError> {
        let scene = &self.scene;
        if scene.prefabs.is_empty() && !everywhere {
            return Ok(None);
        }
        let owners = self.part_owners();
        let removed = || {
            scene
                .objects
                .iter()
                .zip(remove)
                .filter_map(|(object, &remove)| remove.then_some(object))
        };
        let gone: HashSet<&str> = removed().map(|object| object.id.as_str()).collect();
        let short: HashSet<&str> = removed()
            .filter_map(|object| owners.get(object.id.as_str()).copied())
            .filter(|root| !gone.contains(root))
            .collect();
        if short.is_empty() && !everywhere {
            return Ok(None);
        }
        let components: HashSet<&str> = removed()
            .flat_map(|object| &object.components)
            .map(|component| component.id.as_str())
            .collect();
        let named = Gone {
            object: &|id| gone.contains(id),
            component: &|id| components.contains(id),
            fallback: &|id| id.to_owned(),
        };
        let mut held = None;
        for (index, object) in scene.objects.iter().enumerate() {
            let inside = everywhere
                || owners
                    .get(object.id.as_str())
                    .is_some_and(|root| short.contains(root));
            if remove[index] || !inside {
                continue;
            }
            let mut copy: Option<ObjectNode> = None;
            for (at, component) in object.components.iter().enumerate() {
                // A Timeline lost its tracks in `changes` already.
                if matches!(component.kind, Component::Timeline(_)) {
                    continue;
                }
                let names = named.named_by(component);
                let Some(first) = names.first() else {
                    continue;
                };
                if matches!(component.kind, Component::Script { .. }) {
                    let copy = copy.get_or_insert_with(|| {
                        changes
                            .iter()
                            .find_map(|change| match change {
                                SceneChange::Replace { object: new, .. } if new.id == object.id => {
                                    Some(new.clone())
                                }
                                _ => None,
                            })
                            .unwrap_or_else(|| object.clone())
                    });
                    named.clear_component(&mut copy.components[at])?;
                } else if held.is_none() {
                    let part = scene.objects.iter().find(|item| {
                        &item.id == first || item.components.iter().any(|c| &c.id == first)
                    });
                    held = Some(format!(
                        "{}'s {} uses {}. Change that first.",
                        object.name,
                        component_type(&component.kind).replace('_', " "),
                        part.map_or(first.as_str(), |part| part.name.as_str())
                    ));
                }
            }
            if let Some(copy) = copy {
                changes.retain(|change| {
                    !matches!(change, SceneChange::Replace { index: at, .. } if *at == index)
                });
                changes.push(SceneChange::Replace {
                    index,
                    object: copy,
                });
            }
        }
        Ok(held)
    }

    /// Keep the added children of `updates` on their parents. One whose
    /// parent is gone moves to the nearest part above that remains, in the
    /// same place. Returns the objects to replace, except the roots of other
    /// updates, which change where they are.
    pub(super) fn carry_added(
        &self,
        updates: &mut [(&str, Materialization)],
        live: &HashMap<&str, &ObjectNode>,
    ) -> (Vec<ObjectNode>, Vec<MovedChild>) {
        let mut moves = Vec::new();
        for (root, update) in updates.iter() {
            if update.instance.added_objects.is_empty() {
                continue;
            }
            let parts: HashMap<&str, &str> = update
                .objects
                .iter()
                .map(|object| (object.id.as_str(), object.name.as_str()))
                .collect();
            for id in &update.instance.added_objects {
                let Some(child) = live.get(id.as_str()) else {
                    continue;
                };
                let parent = child.parent.as_deref().unwrap_or(root);
                if parts.contains_key(parent) {
                    continue;
                }
                let mut pose = Pose::from_local(&child.transform).matrix();
                let mut at = Some(parent);
                while let Some(gone) = at
                    .filter(|id| !parts.contains_key(id))
                    .and_then(|id| live.get(id))
                {
                    pose = Pose::from_local(&gone.transform).matrix() * pose;
                    at = gone.parent.as_deref();
                }
                let to = at.filter(|id| parts.contains_key(id)).unwrap_or(root);
                let pose = Transform::try_from_affine(pose).ok();
                let name = |id: &str| live.get(id).map_or(id, |object| &object.name).to_owned();
                moves.push((
                    to.to_owned(),
                    MovedChild {
                        object: id.clone(),
                        name: child.name.clone(),
                        from: name(parent),
                        to: parts
                            .get(to)
                            .map_or_else(|| name(to), |to| (*to).to_owned()),
                        displaced: pose.is_none(),
                    },
                    pose.unwrap_or_else(|| child.transform.clone()),
                ));
            }
        }
        let mut carried = Vec::new();
        let mut moved = Vec::new();
        for (to, child, pose) in moves {
            let root = updates
                .iter_mut()
                .find(|(root, _)| *root == child.object)
                .and_then(|(root, update)| update.objects.iter_mut().find(|o| o.id == *root));
            if let Some(object) = root {
                object.parent = Some(to);
                object.transform = pose;
            } else {
                let mut object = (*live[child.object.as_str()]).clone();
                object.parent = Some(to);
                object.transform = pose;
                carried.push(object);
            }
            moved.push(child);
        }
        (carried, moved)
    }

    /// The scene objects a prefab took over as its own: what the instance
    /// had added and now holds as parts.
    pub(super) fn adopted(
        &self,
        old: Option<&PrefabInstance>,
        new: &PrefabInstance,
    ) -> HashSet<&str> {
        let mut adopted: HashSet<&str> = HashSet::new();
        let taken: HashSet<&str> = old
            .into_iter()
            .flat_map(|old| &old.added_objects)
            .filter(|id| !new.added_objects.contains(*id))
            .map(String::as_str)
            .collect();
        if taken.is_empty() {
            return adopted;
        }
        let tops: Vec<&str> = taken.into_iter().collect();
        adopted.extend(self.subtree(&tops).iter().map(|object| object.id.as_str()));
        adopted
    }

    /// The children that deleting `ids` takes along with a part of an
    /// instance that stays: the part's name and the child's, in scene order.
    pub fn added_children_deleted_with(&self, ids: &[&str]) -> Vec<(String, String)> {
        let links = &self.scene.prefabs;
        if links.values().all(|link| link.added_objects.is_empty()) {
            return Vec::new();
        }
        let gone = self.subtree(ids);
        let names: HashMap<&str, &str> = gone
            .iter()
            .map(|object| (object.id.as_str(), object.name.as_str()))
            .collect();
        let added: HashSet<&String> = links
            .iter()
            .filter(|(root, _)| !names.contains_key(root.as_str()))
            .flat_map(|(_, link)| &link.added_objects)
            .collect();
        gone.iter()
            .filter(|object| added.contains(&object.id))
            .filter_map(|object| {
                let part = names.get(object.parent.as_deref()?)?;
                Some(((*part).to_owned(), object.name.clone()))
            })
            .collect()
    }

    /// How many objects the instance at `root` has: the prefab's and those
    /// added to it, with everything below them.
    pub fn prefab_object_count(&self, root: &str) -> usize {
        self.scene.prefabs.get(root).map_or(0, |link| {
            let added: Vec<&str> = link.added_objects.iter().map(String::as_str).collect();
            let below = if added.is_empty() {
                0
            } else {
                self.subtree(&added).len()
            };
            link.parts.len() + below
        })
    }

    /// `ids` and everything below them, in scene order.
    pub(super) fn subtree(&self, ids: &[&str]) -> Vec<&ObjectNode> {
        let mut inside: HashMap<&str, bool> = ids.iter().map(|id| (*id, true)).collect();
        let current = self.prefab_objects();
        self.scene
            .objects
            .iter()
            .filter(|object| {
                let mut path = Vec::new();
                let mut at = Some(object.id.as_str());
                let found = loop {
                    let Some(id) = at else { break false };
                    if let Some(&found) = inside.get(id) {
                        break found;
                    }
                    path.push(id);
                    at = current.get(id).and_then(|object| object.parent.as_deref());
                };
                inside.extend(path.into_iter().map(|id| (id, found)));
                found
            })
            .collect()
    }
}
