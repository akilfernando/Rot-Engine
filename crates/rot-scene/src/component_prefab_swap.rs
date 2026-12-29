//! Change Prefab: a placed instance takes another prefab and keeps its
//! place, its matching overrides and every reference to its objects.
//!
//! Objects pair by ID, then by the prefab they both come from, then by the
//! same path of names; components by ID, by origin, then by type. A pair is
//! made only when one object fits on each side. A paired object keeps its
//! scene ID, so what points at it follows without being rewritten. What
//! cannot carry over is listed in the plan before anything changes.
use super::prefab_chain::Chains;
use super::{
    apply_changes, no_prefab_publisher, ComponentSession, LinkAs, PrefabLibrary, PrefabProperty,
    PrefabSource, SceneChange,
};
use crate::camera_output::{CameraOutput, RenderTextureName};
use crate::component_scene::prefab::unused_id;
use crate::component_scene::references::{Cleared, Gone};
use crate::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, PrefabInstance, PrefabPart,
    RemovedObject, ResolvedPrefab,
};
use crate::timeline_property::component_type;
use crate::{BehaviorSource, SceneError};
use std::collections::{BTreeMap, HashMap, HashSet};

#[cfg(test)]
#[path = "component_prefab_swap_tests.rs"]
pub(super) mod tests;

/// One thing an instance or the scene around it loses in Change Prefab.
#[derive(Clone, Debug, PartialEq)]
pub struct PrefabDrop {
    /// The object it was on, by its ID before the change. Empty for a
    /// material or a scene setting.
    pub object: String,
    /// What the creator calls that object, or the material.
    pub name: String,
    pub change: PrefabDropChange,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PrefabDropChange {
    /// An override with no place in the new prefab, by its scene IDs.
    Override(PrefabProperty),
    /// `field` of `component` named an object that goes. It is empty now, or
    /// names the object `now` when it cannot be empty. `field` is empty for a
    /// Timeline, which loses the tracks and entries.
    Reference {
        component: String,
        field: String,
        now: Option<String>,
    },
    /// The scene's gameplay camera belonged to the old prefab.
    GameCamera,
    /// A material showed the picture of a camera in the old prefab.
    RenderTexture,
    /// A static renderer draws another mesh, so its baked light is gone.
    BakedLight,
    /// A child object the instance added is kept, on this object: the new
    /// prefab has nothing in place of its parent.
    MovedChild(String),
}

/// A checked Change Prefab, ready to commit at the revision it was planned.
#[derive(Clone)]
pub struct PrefabChange {
    revision: u64,
    changes: Vec<SceneChange>,
    /// The instances that change. One that already has the prefab stays.
    pub roots: Vec<String>,
    /// Overrides that carry over.
    pub kept: usize,
    /// What does not, in scene order.
    pub dropped: Vec<PrefabDrop>,
    /// Inner prefabs of the new prefab that are missing.
    pub warnings: Vec<String>,
}

impl PrefabChange {
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// Something that can be left behind when the whole does not validate.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Item {
    /// Override `.1` of the swap `.0`.
    Override(usize, usize),
    /// The ID `.1` that the component `.0` outside the instances names.
    Reference(String, String),
}

struct Override<'a> {
    /// The part of the old link that holds it.
    part: &'a PrefabPart,
    property: PrefabProperty,
    /// Its object in the new prefab, and its component there.
    target: Option<(&'a str, Option<&'a str>)>,
    /// Nothing is lost without it: the new prefab has no such component to
    /// remove.
    moot: bool,
}

struct Swap<'a> {
    root: &'a str,
    link: &'a PrefabInstance,
    /// Objects of the new prefab and the old part each continues.
    objects: BTreeMap<&'a str, &'a PrefabPart>,
    /// Components of the new prefab and the scene ID each keeps.
    components: BTreeMap<&'a str, &'a str>,
    overrides: Vec<Override<'a>>,
}

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

/// What makes two components the same kind of thing. A Script also needs the
/// same source: another script's values mean something else.
fn kind_key(kind: &Component, sources: &BTreeMap<String, BehaviorSource>) -> String {
    let name = component_type(kind);
    let Component::Script {
        binding,
        source_kind,
        ..
    } = kind
    else {
        return name.to_owned();
    };
    let source = match source_kind {
        Some(_) => binding.source_id.clone(),
        None => sources
            .get(&binding.source_id)
            .and_then(|source| serde_json::to_string(source).ok())
            .unwrap_or_default(),
    };
    format!("{name} {source}")
}

/// Pair the entries of `new` with those of `old` that share a key no other
/// entry on either side has, adding to `pairs` (new to old). An entry's first
/// such key wins, and entries already paired stay as they are.
fn pair_unique(old: &[Vec<String>], new: &[Vec<String>], pairs: &mut BTreeMap<usize, usize>) {
    fn unique(entries: &[Vec<String>]) -> HashMap<&str, Option<usize>> {
        let mut at = HashMap::new();
        for (index, keys) in entries.iter().enumerate() {
            for key in keys {
                at.entry(key.as_str())
                    .and_modify(|found| *found = None)
                    .or_insert(Some(index));
            }
        }
        at
    }
    let (old_at, new_at) = (unique(old), unique(new));
    let mut used: HashSet<usize> = pairs.values().copied().collect();
    for (index, keys) in new.iter().enumerate() {
        if pairs.contains_key(&index) {
            continue;
        }
        let found = keys.iter().find_map(|key| {
            new_at.get(key.as_str()).copied().flatten()?;
            old_at.get(key.as_str()).copied().flatten()
        });
        if let Some(old) = found.filter(|old| used.insert(*old)) {
            pairs.insert(index, old);
        }
    }
}

/// Each object's path of names below `root`, which has none.
fn name_paths<'a>(objects: &HashMap<&str, &'a ObjectNode>, root: &str, id: &str) -> Vec<String> {
    let mut names: Vec<&'a str> = Vec::new();
    let mut at = id;
    while at != root {
        let Some(object) = objects.get(at) else {
            return Vec::new();
        };
        names.push(&object.name);
        let Some(parent) = &object.parent else {
            return Vec::new();
        };
        at = parent;
    }
    if names.is_empty() {
        return Vec::new();
    }
    names.reverse();
    vec![names.join("\u{0}")]
}

fn origin_keys(origins: Vec<(String, String)>) -> Vec<String> {
    origins
        .into_iter()
        .map(|(asset, id)| format!("{asset}\u{0}{id}"))
        .collect()
}

impl PrefabPart {
    /// Every override this part records, by scene IDs, in the order the
    /// Overrides list shows them.
    pub(super) fn overrides(&self) -> Vec<PrefabProperty> {
        let id = |source: &String| self.components.get(source).cloned();
        let mut out: Vec<PrefabProperty> = self
            .transform_overrides
            .iter()
            .map(|field| PrefabProperty::Transform(*field))
            .collect();
        out.extend(
            self.tint_overrides
                .iter()
                .filter_map(id)
                .map(PrefabProperty::Tint),
        );
        out.extend(
            self.static_overrides
                .iter()
                .filter_map(id)
                .map(PrefabProperty::Static),
        );
        out.extend(
            self.material_overrides
                .keys()
                .filter_map(id)
                .map(PrefabProperty::Material),
        );
        out.extend(self.tag_override.is_some().then_some(PrefabProperty::Tags));
        out.extend(
            self.layer_override
                .is_some()
                .then_some(PrefabProperty::Layer),
        );
        for (source, values) in &self.script_overrides {
            if let Some(id) = id(source) {
                out.extend(
                    values
                        .keys()
                        .map(|name| PrefabProperty::Script(id.clone(), name.clone())),
                );
            }
        }
        for (source, paths) in &self.field_overrides {
            if let Some(id) = id(source) {
                out.extend(
                    paths
                        .iter()
                        .map(|path| PrefabProperty::Field(id.clone(), path.clone())),
                );
            }
        }
        out.extend(
            self.added_components
                .iter()
                .cloned()
                .map(PrefabProperty::Added),
        );
        out.extend(
            self.removed_components
                .iter()
                .filter_map(id)
                .map(PrefabProperty::Removed),
        );
        out
    }

    /// Record `property` of `from`, whose components have these scene IDs
    /// here too.
    fn take(&mut self, from: &PrefabPart, property: &PrefabProperty) {
        let find = |part: &PrefabPart, id: &str| {
            super::prefab_chain::source_component(part, id).map(str::to_owned)
        };
        match property {
            PrefabProperty::Transform(field) => {
                self.transform_overrides.insert(*field);
            }
            PrefabProperty::Tint(id) => self.tint_overrides.extend(find(self, id)),
            PrefabProperty::Static(id) => self.static_overrides.extend(find(self, id)),
            PrefabProperty::Material(id) => {
                if let Some((to, local)) = find(self, id).zip(
                    find(from, id).and_then(|source| from.material_overrides.get(&source).cloned()),
                ) {
                    self.material_overrides.insert(to, local);
                }
            }
            PrefabProperty::Tags => self.tag_override.clone_from(&from.tag_override),
            PrefabProperty::Layer => self.layer_override = from.layer_override,
            PrefabProperty::Script(id, name) => {
                if let Some((to, value)) = find(self, id).zip(
                    find(from, id)
                        .and_then(|source| from.script_overrides.get(&source)?.get(name).cloned()),
                ) {
                    self.script_overrides
                        .entry(to)
                        .or_default()
                        .insert(name.clone(), value);
                }
            }
            PrefabProperty::Field(id, path) => {
                if let Some(to) = find(self, id) {
                    self.field_overrides
                        .entry(to)
                        .or_default()
                        .insert(path.clone());
                }
            }
            PrefabProperty::Added(id) => {
                self.added_components.insert(id.clone());
            }
            PrefabProperty::Removed(id) => self.removed_components.extend(find(self, id)),
            // The link holds these, not a part.
            PrefabProperty::AddedObject(_) | PrefabProperty::RemovedObject(_) => {}
        }
    }
}

/// The component a property is about, by scene ID.
fn component_of(property: &PrefabProperty) -> Option<&str> {
    match property {
        PrefabProperty::Tint(id)
        | PrefabProperty::Static(id)
        | PrefabProperty::Material(id)
        | PrefabProperty::Script(id, _)
        | PrefabProperty::Field(id, _)
        | PrefabProperty::Removed(id) => Some(id),
        PrefabProperty::Transform(_)
        | PrefabProperty::Tags
        | PrefabProperty::Layer
        | PrefabProperty::Added(_)
        | PrefabProperty::AddedObject(_)
        | PrefabProperty::RemovedObject(_) => None,
    }
}

/// Whether a kept override holds the value of the field `cleared`, so its
/// loss is the instance's and not just the old prefab's.
fn holds(part: &PrefabPart, component: &str, cleared: &Cleared) -> bool {
    if part.added_components.contains(component) {
        return true;
    }
    let Some(source) = super::prefab_chain::source_component(part, component) else {
        return false;
    };
    part.script_overrides
        .get(source)
        .is_some_and(|values| values.contains_key(&cleared.field))
        || part.field_overrides.get(source).is_some_and(|paths| {
            paths.iter().any(|path| {
                let below = |a: &str, b: &str| {
                    a.strip_prefix(b)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
                };
                below(path, &cleared.path) || below(&cleared.path, path)
            })
        })
}

impl Swap<'_> {
    /// The scene IDs a removed object keeps as `object` of the new prefab.
    fn removed_ids(
        &self,
        property: &PrefabProperty,
        object: &str,
    ) -> BTreeMap<String, RemovedObject> {
        let PrefabProperty::RemovedObject(source) = property else {
            return BTreeMap::new();
        };
        self.link
            .removed_objects
            .get(source)
            .and_then(|ids| ids.get(source))
            .map(|ids| (object.to_owned(), ids.clone()))
            .into_iter()
            .collect()
    }
}

struct Planner<'a> {
    session: &'a ComponentSession,
    asset: &'a str,
    resolved: &'a ResolvedPrefab,
    swaps: Vec<Swap<'a>>,
}

struct Built {
    changes: Vec<SceneChange>,
    scene: ComponentScene,
    dropped: Vec<PrefabDrop>,
    kept: usize,
}

impl<'a> Planner<'a> {
    fn swap(
        &self,
        root: &'a str,
        link: &'a PrefabInstance,
        chains: &Chains,
        library: &PrefabLibrary,
        current: &HashMap<&'a str, &'a ObjectNode>,
    ) -> Swap<'a> {
        let scene = &self.session.scene;
        let flat: &'a PrefabSource = &self.resolved.source;
        let places: HashMap<&str, usize> = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), index))
            .collect();
        let mut old: Vec<(&'a str, &'a PrefabPart)> = link
            .parts
            .iter()
            .map(|(source, part)| (source.as_str(), part))
            .collect();
        old.sort_by_key(|(_, part)| places.get(part.object.as_str()).copied());
        let new = &flat.scene().objects;
        let new_by_id: HashMap<&str, &ObjectNode> = new
            .iter()
            .map(|object| (object.id.as_str(), object))
            .collect();
        let old_flat = library.resolve(&link.asset).ok();

        let mut pairs = BTreeMap::new();
        pairs.extend(
            new.iter().position(|object| object.id == flat.root()).zip(
                old.iter()
                    .position(|(source, _)| *source == link.source_root),
            ),
        );
        let old_keys = |keys: &dyn Fn(&str, &PrefabPart) -> Vec<String>| -> Vec<Vec<String>> {
            old.iter()
                .map(|(source, part)| match *source == link.source_root {
                    true => Vec::new(),
                    false => keys(source, part),
                })
                .collect()
        };
        let new_keys = |keys: &dyn Fn(&ObjectNode) -> Vec<String>| -> Vec<Vec<String>> {
            new.iter()
                .map(|object| match object.id == flat.root() {
                    true => Vec::new(),
                    false => keys(object),
                })
                .collect()
        };
        pair_unique(
            &old_keys(&|source, _| vec![source.to_owned()]),
            &new_keys(&|object| vec![object.id.clone()]),
            &mut pairs,
        );
        pair_unique(
            &old_keys(&|source, _| origin_keys(chains.objects(&link.asset, source))),
            &new_keys(&|object| origin_keys(chains.objects(self.asset, &object.id))),
            &mut pairs,
        );
        pair_unique(
            &old_keys(&|_, part| name_paths(current, root, &part.object)),
            &new_keys(&|object| name_paths(&new_by_id, flat.root(), &object.id)),
            &mut pairs,
        );

        let mut objects = BTreeMap::new();
        let mut components = BTreeMap::new();
        let mut targets: HashMap<&str, (&'a ObjectNode, HashMap<&str, &'a str>)> = HashMap::new();
        for (&index, &at) in &pairs {
            let (source, part) = old[at];
            let object = &new[index];
            objects.insert(object.id.as_str(), part);
            let live = current.get(part.object.as_str());
            let old_object = old_flat.as_ref().and_then(|old| {
                let scene = old.source.scene();
                let object = scene.objects.iter().find(|object| object.id == *source)?;
                Some((object, &scene.sources))
            });
            // A removed component is known only from the old prefab.
            let kinds: Vec<(&'a str, &'a str, Option<String>)> = part
                .components
                .iter()
                .map(|(source, id)| {
                    let here = live.and_then(|object| {
                        let found = object.components.iter().find(|item| &item.id == id)?;
                        Some(kind_key(&found.kind, &scene.sources))
                    });
                    let kind = here.or_else(|| {
                        let (object, sources) = old_object?;
                        let found = object.components.iter().find(|item| &item.id == source)?;
                        Some(kind_key(&found.kind, sources))
                    });
                    (source.as_str(), id.as_str(), kind)
                })
                .collect();
            let keyed = |keys: &dyn Fn(&str) -> Vec<String>| -> Vec<Vec<String>> {
                kinds
                    .iter()
                    .map(|(source, _, kind)| match kind {
                        Some(kind) => keys(source)
                            .into_iter()
                            .map(|key| format!("{kind}\u{0}{key}"))
                            .collect(),
                        None => Vec::new(),
                    })
                    .collect()
            };
            let new_keyed = |keys: &dyn Fn(&str) -> Vec<String>| -> Vec<Vec<String>> {
                object
                    .components
                    .iter()
                    .map(|item| {
                        let kind = kind_key(&item.kind, &flat.scene().sources);
                        keys(&item.id)
                            .into_iter()
                            .map(|key| format!("{kind}\u{0}{key}"))
                            .collect()
                    })
                    .collect()
            };
            let mut paired = BTreeMap::new();
            pair_unique(
                &keyed(&|id| vec![id.to_owned()]),
                &new_keyed(&|id| vec![id.to_owned()]),
                &mut paired,
            );
            pair_unique(
                &keyed(&|id| origin_keys(chains.components(&link.asset, source, id))),
                &new_keyed(&|id| origin_keys(chains.components(self.asset, &object.id, id))),
                &mut paired,
            );
            pair_unique(
                &keyed(&|_| vec![String::new()]),
                &new_keyed(&|_| vec![String::new()]),
                &mut paired,
            );
            let mut here = HashMap::new();
            for (new, old) in paired {
                let new = object.components[new].id.as_str();
                components.insert(new, kinds[old].1);
                here.insert(kinds[old].1, new);
            }
            targets.insert(part.object.as_str(), (object, here));
        }

        let mut overrides = Vec::new();
        for (source, part) in &old {
            for property in part.overrides() {
                let mut moot = false;
                let target = targets
                    .get(part.object.as_str())
                    .and_then(|(object, here)| {
                        let Some(id) = component_of(&property) else {
                            return Some((object.id.as_str(), None));
                        };
                        let found = here.get(id).copied();
                        if found.is_none() && matches!(property, PrefabProperty::Removed(_)) {
                            let gone = old_flat.as_ref().and_then(|old| {
                                let id = super::prefab_chain::source_component(part, id)?;
                                old.source
                                    .scene()
                                    .objects
                                    .iter()
                                    .find(|object| object.id == *source)?
                                    .components
                                    .iter()
                                    .find(|item| item.id == id)
                            });
                            moot = gone.is_some_and(|gone| {
                                !object.components.iter().any(|item| {
                                    component_type(&item.kind) == component_type(&gone.kind)
                                })
                            });
                        }
                        found.map(|component| (object.id.as_str(), Some(component)))
                    });
                overrides.push(Override {
                    part,
                    property,
                    target,
                    moot,
                });
            }
        }
        // Removed objects, known only from the old prefab, pair with what the
        // new one still has over.
        let old_objects: HashMap<&str, &ObjectNode> = old_flat
            .iter()
            .flat_map(|old| &old.source.scene().objects)
            .map(|object| (object.id.as_str(), object))
            .collect();
        let tops: Vec<&'a String> = link.removed_objects.keys().collect();
        let free: Vec<&'a ObjectNode> = new
            .iter()
            .filter(|object| object.id != flat.root() && !objects.contains_key(object.id.as_str()))
            .collect();
        let old_names: Vec<_> = tops
            .iter()
            .map(|source| name_paths(&old_objects, &link.source_root, source))
            .collect();
        let new_names: Vec<_> = free
            .iter()
            .map(|object| name_paths(&new_by_id, flat.root(), &object.id))
            .collect();
        let mut removed = BTreeMap::new();
        pair_unique(
            &tops
                .iter()
                .map(|id| vec![(*id).clone()])
                .collect::<Vec<_>>(),
            &free
                .iter()
                .map(|object| vec![object.id.clone()])
                .collect::<Vec<_>>(),
            &mut removed,
        );
        pair_unique(
            &tops
                .iter()
                .map(|id| origin_keys(chains.objects(&link.asset, id)))
                .collect::<Vec<_>>(),
            &free
                .iter()
                .map(|object| origin_keys(chains.objects(self.asset, &object.id)))
                .collect::<Vec<_>>(),
            &mut removed,
        );
        pair_unique(&old_names, &new_names, &mut removed);
        let root_part = &link.parts[&link.source_root];
        for (at, top) in tops.iter().enumerate() {
            let target = removed
                .iter()
                .find_map(|(new, old)| (*old == at).then_some(free[*new]))
                // One that would take a part the instance keeps stays.
                .filter(|object| {
                    objects.keys().all(|kept| {
                        let mut id = Some(*kept);
                        while let Some(at) = id.filter(|at| *at != object.id) {
                            id = new_by_id
                                .get(at)
                                .and_then(|object| object.parent.as_deref());
                        }
                        id.is_none()
                    })
                });
            // Nothing is lost when the new prefab has nothing like it.
            let like = |names: &Vec<String>| {
                let last = |names: &Vec<String>| {
                    let path = names.first()?;
                    path.rsplit('\u{0}').next().map(str::to_owned)
                };
                last(names).is_some() && last(names) == last(&old_names[at])
            };
            overrides.push(Override {
                part: root_part,
                property: PrefabProperty::RemovedObject((*top).clone()),
                target: target.map(|object| (object.id.as_str(), None)),
                moot: target.is_none() && !new_names.iter().any(like),
            });
        }
        Swap {
            root,
            link,
            objects,
            components,
            overrides,
        }
    }

    /// The scene after the change, without the items in `leave`.
    fn build(&self, leave: &HashSet<Item>) -> Result<Built, SceneError> {
        let session = self.session;
        let scene = &session.scene;
        let flat = &self.resolved.source;
        let current = session.prefab_objects();
        let name = |id: &str| {
            current
                .get(id)
                .map_or_else(|| id.to_owned(), |object| object.name.clone())
        };
        let mut taken: HashSet<String> = scene
            .objects
            .iter()
            .flat_map(|object| {
                object
                    .components
                    .iter()
                    .map(|component| component.id.clone())
                    .chain([object.id.clone()])
            })
            .chain(scene.prefabs.values().flat_map(|link| {
                link.parts
                    .values()
                    .flat_map(|part| part.components.values().cloned())
            }))
            .collect();

        // The new links, before their objects are made.
        let mut dropped = Vec::new();
        let mut kept = 0;
        let mut links = Vec::new();
        for (at, swap) in self.swaps.iter().enumerate() {
            let mut link = flat.new_instance(
                swap.root,
                self.asset.to_owned(),
                self.resolved.hash.clone(),
                false,
            );
            let blank = link.parts.remove(flat.root()).expect("a root part");
            for object in &flat.scene().objects {
                let mut part = blank.clone();
                let mut own = |kind: &str, source: &str| {
                    let id = unused_id(swap.root, kind, source, |id| taken.contains(id));
                    taken.insert(id.clone());
                    id
                };
                part.object = match swap.objects.get(object.id.as_str()) {
                    Some(old) => old.object.clone(),
                    None => own("object", &object.id),
                };
                part.components = object
                    .components
                    .iter()
                    .map(|component| {
                        let id = swap
                            .components
                            .get(component.id.as_str())
                            .map_or_else(|| own("component", &component.id), |id| (*id).to_owned());
                        (component.id.clone(), id)
                    })
                    .collect();
                link.parts.insert(object.id.clone(), part);
            }
            for (index, item) in swap.overrides.iter().enumerate() {
                let target = item
                    .target
                    .filter(|_| !leave.contains(&Item::Override(at, index)));
                match target {
                    Some((object, _))
                        if matches!(item.property, PrefabProperty::RemovedObject(_)) =>
                    {
                        link.parts.remove(object);
                        link.removed_objects
                            .insert(object.to_owned(), swap.removed_ids(&item.property, object));
                        kept += 1;
                    }
                    Some((object, _)) => {
                        link.parts
                            .get_mut(object)
                            .expect("a part of the new prefab")
                            .take(item.part, &item.property);
                        kept += 1;
                    }
                    None if item.moot => {}
                    None => dropped.push(PrefabDrop {
                        object: item.part.object.clone(),
                        name: name(&item.part.object),
                        change: PrefabDropChange::Override(item.property.clone()),
                    }),
                }
            }
            // What the instance added is the scene's own, and stays.
            link.added_objects.clone_from(&swap.link.added_objects);
            kept += link.added_objects.len();
            links.push(link);
        }

        // What goes, and which instance it was in.
        let mut gone_objects: HashMap<&str, &str> = HashMap::new();
        let mut gone_components: HashMap<&str, &str> = HashMap::new();
        let mut kept_ids: HashMap<&str, &str> = HashMap::new();
        let mut member: HashMap<&str, usize> = HashMap::new();
        for (at, (swap, link)) in self.swaps.iter().zip(&links).enumerate() {
            let objects: HashSet<&str> = link
                .parts
                .values()
                .map(|part| part.object.as_str())
                .collect();
            let components: HashSet<&str> = link
                .parts
                .values()
                .flat_map(|part| {
                    let kept = |id: &&String| {
                        !part
                            .removed_components
                            .iter()
                            .any(|source| part.components.get(source) == Some(*id))
                    };
                    part.components
                        .values()
                        .filter(kept)
                        .chain(&part.added_components)
                })
                .map(String::as_str)
                .collect();
            for part in swap.link.parts.values() {
                let object = part.object.as_str();
                member.insert(object, at);
                if objects.contains(object) {
                    kept_ids.insert(object, swap.root);
                } else {
                    gone_objects.insert(object, swap.root);
                }
                for id in part.components.values().chain(&part.added_components) {
                    if components.contains(id.as_str()) {
                        kept_ids.insert(id, swap.root);
                    } else {
                        gone_components.insert(id, swap.root);
                    }
                }
            }
        }
        let fallback = |id: &str| {
            gone_objects
                .get(id)
                .or_else(|| gone_components.get(id))
                .or_else(|| kept_ids.get(id))
                .map_or_else(|| id.to_owned(), |root| (*root).to_owned())
        };
        let object_gone = |id: &str| gone_objects.contains_key(id);
        let component_gone = |id: &str| gone_components.contains_key(id);
        // References to what goes: from outside, and from the values the
        // instances keep.
        let mut cleaned: Vec<(usize, ObjectNode)> = Vec::new();
        for (index, object) in scene.objects.iter().enumerate() {
            if object_gone(&object.id) {
                continue;
            }
            let inside = member.get(object.id.as_str());
            let mut copy: Option<ObjectNode> = None;
            for (at, component) in object.components.iter().enumerate() {
                let left = |id: &str| {
                    inside.is_none()
                        && leave.contains(&Item::Reference(component.id.clone(), id.to_owned()))
                };
                let gone = Gone {
                    object: &|id| object_gone(id) || left(id),
                    component: &|id| component_gone(id) || left(id),
                    fallback: &fallback,
                };
                if gone.named_by(component).is_empty() {
                    continue;
                }
                let copy = copy.get_or_insert_with(|| object.clone());
                for cleared in gone.clear_component(&mut copy.components[at])? {
                    let counts = inside.is_none_or(|at| {
                        links[*at]
                            .parts
                            .values()
                            .find(|part| part.object == object.id)
                            .is_some_and(|part| holds(part, &component.id, &cleared))
                    });
                    if counts {
                        dropped.push(PrefabDrop {
                            object: object.id.clone(),
                            name: object.name.clone(),
                            change: PrefabDropChange::Reference {
                                component: component.id.clone(),
                                now: cleared.fallback.as_deref().map(name),
                                field: cleared.field,
                            },
                        });
                    }
                }
            }
            cleaned.extend(copy.map(|copy| (index, copy)));
        }
        let outside: Vec<SceneChange> = cleaned
            .iter()
            .filter(|(_, object)| !member.contains_key(object.id.as_str()))
            .map(|(index, object)| SceneChange::Replace {
                index: *index,
                object: object.clone(),
            })
            .collect();
        let mut changes = outside;
        // An outside object may be part of another instance.
        changes.extend(session.prefab_object_edits(&changes)?);

        let mut live = current.clone();
        for (_, object) in &cleaned {
            live.insert(object.id.as_str(), object);
        }
        let mut updates = Vec::new();
        for (swap, mut link) in self.swaps.iter().zip(links) {
            for part in link.parts.values_mut() {
                if let Some(object) = live.get(part.object.as_str()) {
                    part.sync_script_overrides(object);
                }
            }
            let asked: Vec<(String, PrefabProperty)> = link
                .parts
                .values()
                .flat_map(|part| {
                    part.overrides()
                        .into_iter()
                        .map(|property| (part.object.clone(), property))
                })
                .collect();
            let made = flat.materialize(swap.root, link, &live, None)?;
            let have: HashSet<(&str, String)> = made
                .instance
                .parts
                .values()
                .flat_map(|part| {
                    part.overrides()
                        .into_iter()
                        .map(|property| (part.object.as_str(), format!("{property:?}")))
                })
                .collect();
            for (object, property) in asked {
                if !have.contains(&(object.as_str(), format!("{property:?}"))) {
                    kept -= 1;
                    dropped.push(PrefabDrop {
                        name: name(&object),
                        object,
                        change: PrefabDropChange::Override(property),
                    });
                }
            }
            updates.push((swap.root, made));
        }
        let (linked, moved) = session.prefab_changes_of(updates, LinkAs::Another, &live)?;
        changes.extend(linked);
        dropped.extend(moved.into_iter().map(|child| PrefabDrop {
            name: name(&child.object),
            object: child.object,
            change: PrefabDropChange::MovedChild(child.to),
        }));
        let mut after = (**scene).clone();
        apply_changes(changes.iter().cloned(), &mut after);
        let more = self.tidy(&after, &mut dropped);
        apply_changes(more.iter().cloned(), &mut after);
        changes.extend(more);

        let place: HashMap<&str, usize> = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), index))
            .collect();
        dropped.sort_by_key(|item| {
            place
                .get(item.object.as_str())
                .copied()
                .unwrap_or(usize::MAX)
        });
        Ok(Built {
            changes,
            scene: after,
            dropped,
            kept,
        })
    }

    /// Scene settings and shared data that named the old instances' parts.
    fn tidy(&self, after: &ComponentScene, dropped: &mut Vec<PrefabDrop>) -> Vec<SceneChange> {
        let mut changes = Vec::new();
        let before = &self.session.scene;
        let mut drop = |object: &str, name: String, change| {
            dropped.push(PrefabDrop {
                object: object.to_owned(),
                name,
                change,
            });
        };
        if after.gameplay_camera.is_some() && after.designated_camera().is_none() {
            let owner = before
                .designated_camera()
                .map(|(index, ..)| &before.objects[index]);
            changes.push(SceneChange::GameplayCamera(None));
            drop(
                owner.map_or("", |object| &object.id),
                owner.map_or_else(String::new, |object| object.name.clone()),
                PrefabDropChange::GameCamera,
            );
        }

        // The old prefab's materials and sources, unless something outside
        // the instance took one of them.
        let used_materials: HashSet<&str> = after
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .filter_map(|component| component.kind.render_geometry()?.1.as_deref())
            .chain(after.prefabs.values().flat_map(|link| {
                link.materials
                    .values()
                    .chain(
                        link.parts
                            .values()
                            .flat_map(|part| part.material_overrides.values()),
                    )
                    .map(String::as_str)
            }))
            .collect();
        let used_sources: HashSet<&str> = after
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::Script { binding, .. } => Some(binding.source_id.as_str()),
                _ => None,
            })
            .chain(
                after
                    .prefabs
                    .values()
                    .flat_map(|link| link.sources.values().map(String::as_str)),
            )
            .collect();
        let mut unused = HashSet::new();
        for swap in &self.swaps {
            let local = swap
                .link
                .parts
                .values()
                .flat_map(|part| part.material_overrides.values());
            for id in swap.link.materials.values().chain(local) {
                if after.materials.contains_key(id)
                    && !used_materials.contains(id.as_str())
                    && unused.insert(id.as_str())
                {
                    changes.push(SceneChange::Material {
                        id: id.clone(),
                        value: None,
                    });
                }
            }
            for id in swap.link.sources.values() {
                if after.sources.contains_key(id) && !used_sources.contains(id.as_str()) {
                    changes.push(SceneChange::Source {
                        id: id.clone(),
                        value: None,
                    });
                }
            }
        }

        let pictures: HashSet<&RenderTextureName> = after
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::Camera {
                    output: Some(CameraOutput::Texture { name, .. }),
                    ..
                } => Some(name),
                _ => None,
            })
            .collect();
        for (id, material) in &after.materials {
            let lost = material
                .base_color_render_texture
                .as_ref()
                .is_some_and(|name| !pictures.contains(name));
            if lost && !unused.contains(id.as_str()) {
                let mut material = material.clone();
                material.base_color_render_texture = None;
                let name = material.name.clone().unwrap_or_else(|| id.clone());
                changes.push(SceneChange::Material {
                    id: id.clone(),
                    value: Some(Box::new(material)),
                });
                drop("", name, PrefabDropChange::RenderTexture);
            }
        }

        if let Some(baked) = &after.baked_lighting {
            // The bake holds light for a mesh's own vertices.
            let ours: HashSet<&str> = self
                .swaps
                .iter()
                .flat_map(|swap| swap.link.parts.values())
                .flat_map(|part| part.components.values().map(String::as_str))
                .collect();
            let old: HashMap<&str, (&ObjectNode, &ComponentInstance)> = before
                .objects
                .iter()
                .flat_map(|object| object.components.iter().map(move |item| (object, item)))
                .filter(|(_, item)| ours.contains(item.id.as_str()))
                .map(|(object, item)| (item.id.as_str(), (object, item)))
                .collect();
            let new = renderers(after, &ours);
            let mut next = baked.clone();
            next.renderers.retain(|entry| {
                let Some((object, item)) = old.get(entry.component.as_str()) else {
                    return true;
                };
                let geometry = item.kind.render_geometry().map(|(geometry, ..)| geometry);
                if geometry.is_some() && new.get(entry.component.as_str()) == geometry.as_ref() {
                    return true;
                }
                drop(
                    &object.id,
                    object.name.clone(),
                    PrefabDropChange::BakedLight,
                );
                false
            });
            if &next != baked {
                changes.push(SceneChange::BakedLighting(
                    (!next.renderers.is_empty()).then_some(next),
                ));
            }
        }
        changes
    }
}

fn renderers<'s>(
    scene: &'s ComponentScene,
    ids: &HashSet<&str>,
) -> HashMap<&'s str, &'s crate::component_scene::Geometry> {
    scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter(|item| ids.contains(item.id.as_str()))
        .filter_map(|item| Some((item.id.as_str(), item.kind.render_geometry()?.0)))
        .collect()
}

impl ComponentSession {
    /// Work out giving the instances at `roots` the prefab `asset`, without
    /// changing anything. `inside` is the prefab open in Prefab Mode, which
    /// the new prefab must not contain.
    pub fn plan_prefab_change(
        &self,
        roots: &[&str],
        asset: &str,
        inside: Option<&str>,
        library: &PrefabLibrary,
    ) -> Result<PrefabChange, SceneError> {
        let mut chosen: Vec<(&str, &PrefabInstance)> = Vec::new();
        for &id in roots {
            let Some((root, link)) = self.scene.prefabs.get_key_value(id) else {
                let object = &self.scene.objects[self.object_index(id)?];
                let owner = self
                    .scene
                    .prefabs
                    .values()
                    .find(|link| link.parts.values().any(|part| part.object == id));
                return Err(invalid(match owner {
                    Some(link) => {
                        let path = library.name(&link.asset);
                        let name = std::path::Path::new(path)
                            .file_stem()
                            .and_then(|stem| stem.to_str())
                            .unwrap_or(path);
                        format!(
                            "{} belongs to {name}. Open {name} to change its prefab.",
                            object.name
                        )
                    }
                    None => format!("{} is not a prefab instance.", object.name),
                }));
            };
            if self.prefab_root() == Some(id) {
                return Err(invalid("A Prefab Variant keeps its base."));
            }
            if link.asset != asset && !chosen.iter().any(|(other, _)| other == root) {
                chosen.push((root, link));
            }
        }
        if let Some(outer) = inside {
            library.check_nesting(outer, asset)?;
        }
        let resolved = library.resolve(asset)?;
        let mut planner = Planner {
            session: self,
            asset,
            resolved: &resolved,
            swaps: Vec::new(),
        };
        let chains = Chains::new(library);
        let current = self.prefab_objects();
        planner.swaps = chosen
            .iter()
            .map(|(root, link)| planner.swap(root, link, &chains, library, &current))
            .collect();
        let plan = |built: Built| PrefabChange {
            revision: self.revision,
            changes: built.changes,
            roots: chosen.iter().map(|(root, _)| (*root).to_owned()).collect(),
            kept: built.kept,
            dropped: built.dropped,
            warnings: resolved.warnings.clone(),
        };
        if chosen.is_empty() {
            return Ok(plan(Built {
                changes: Vec::new(),
                scene: (*self.scene).clone(),
                dropped: Vec::new(),
                kept: 0,
            }));
        }
        let accept = |leave: &HashSet<Item>| {
            let built = planner.build(leave)?;
            match self.prefab_root() {
                Some(root) if PrefabSource::validate_document(&built.scene)? != root => {
                    return Err(invalid("The prefab root must stay in place."));
                }
                Some(_) => {}
                None => {
                    built.scene.validate()?;
                }
            }
            Ok(built)
        };
        let refused = match accept(&HashSet::new()) {
            Ok(built) => return Ok(plan(built)),
            Err(error) => error,
        };
        // A kept value does not fit the new prefab, such as a second Rigid
        // Body. Leave out as few as make a valid scene.
        let items = planner.items();
        let mut leave: HashSet<Item> = items.iter().cloned().collect();
        let Ok(mut best) = accept(&leave) else {
            return Err(refused);
        };
        for item in items {
            leave.remove(&item);
            match accept(&leave) {
                Ok(built) => best = built,
                Err(_) => {
                    leave.insert(item);
                }
            }
        }
        Ok(plan(best))
    }

    /// Commit a planned change as one Undo step.
    pub fn change_prefab(&mut self, change: PrefabChange) -> Result<u64, SceneError> {
        self.check_revision(change.revision)?;
        if change.changes.is_empty() {
            return Ok(self.revision);
        }
        self.commit_with_file(change.changes, None, no_prefab_publisher)
    }
}

impl Planner<'_> {
    /// Everything `build` can leave out: kept overrides, and references from
    /// outside to objects that stay.
    fn items(&self) -> Vec<Item> {
        let mut items: Vec<Item> = self
            .swaps
            .iter()
            .enumerate()
            .flat_map(|(at, swap)| {
                swap.overrides
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item.target.is_some())
                    .map(move |(index, _)| Item::Override(at, index))
            })
            .collect();
        let ours: HashSet<&str> = self
            .swaps
            .iter()
            .flat_map(|swap| swap.link.parts.values())
            .flat_map(|part| part.components.values().chain([&part.object]))
            .map(String::as_str)
            .collect();
        let named = |id: &str| ours.contains(id);
        let gone = Gone {
            object: &named,
            component: &named,
            fallback: &|id| id.to_owned(),
        };
        items.extend(
            self.session
                .scene
                .objects
                .iter()
                .filter(|object| !ours.contains(object.id.as_str()))
                .flat_map(|object| &object.components)
                .flat_map(|component| {
                    gone.named_by(component)
                        .into_iter()
                        .map(|id| Item::Reference(component.id.clone(), id))
                }),
        );
        items
    }
}
