//! Components scripts add to and remove from objects in Play, staged beside
//! spawns and destroys and applied by the same rebuild. In one tick the
//! destroyed objects go first, then spawned ones arrive, then these changes
//! apply in the order the scripts made them.
use crate::net_share::{Limit, Shares};
use std::collections::{BTreeMap, BTreeSet, HashSet};

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};

/// The start of every added component's ID; a number from the Play session's
/// counter follows, so the same scripts give the same IDs on every run.
pub(super) const ADDED_PREFIX: &str = "rot-added-";
/// The start of the ID of one that a script added for another game's
/// message. Those have a limit of their own.
const ADDED_FOR_OTHERS: &str = "rot-added-net-";

/// Whose limit an added component counts to, in the order of
/// [`ComponentChanges::rows`]; `None` when no script added it.
pub(super) fn added_kind(id: &str) -> Option<usize> {
    let added = id.starts_with(ADDED_PREFIX);
    added.then(|| usize::from(id.starts_with(ADDED_FOR_OTHERS)))
}

pub(super) fn added_id(nonce: u64, for_others: bool) -> String {
    let prefix = if for_others {
        ADDED_FOR_OTHERS
    } else {
        ADDED_PREFIX
    };
    format!("{prefix}{nonce}")
}

/// Adds one tick accepts; later ones are left out with one warning.
pub(super) const MAX_ADDS_PER_TICK: usize = 1_000;

#[derive(Clone, Default)]
struct ObjectChanges {
    added: Vec<ComponentInstance>,
    removed: BTreeSet<String>,
}

#[derive(Clone, Default)]
pub(super) struct ComponentChanges {
    objects: BTreeMap<String, ObjectChanges>,
    /// Add calls accepted this tick, whether or not a later call undid them.
    adds: usize,
    limit_warned: bool,
    /// The last script to change a component, named when the rebuild fails.
    pub(super) binding: String,
}

impl ComponentChanges {
    pub(super) fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// Components this tick adds: of the game's own, and for other games.
    pub(super) fn rows(&self) -> [usize; 2] {
        let mut rows = [0; 2];
        let added = self.objects.values().flat_map(|change| &change.added);
        for kind in added.filter_map(|component| added_kind(&component.id)) {
            rows[kind] += 1;
        }
        rows
    }

    /// Whether the work at hand has added its share of components.
    pub(super) fn is_full(&self, shares: &Shares) -> bool {
        shares.used(Limit::Adds, self.adds) >= MAX_ADDS_PER_TICK
    }

    /// True the first time the limit is met in a tick.
    pub(super) fn warn_limit(&mut self) -> bool {
        !std::mem::replace(&mut self.limit_warned, true)
    }

    /// What `object` holds after the changes made so far, `now` being what
    /// it held when the tick began.
    pub(super) fn components<'a>(
        &'a self,
        object: &str,
        now: &'a [ComponentInstance],
    ) -> Vec<&'a ComponentInstance> {
        let Some(change) = self.objects.get(object) else {
            return now.iter().collect();
        };
        now.iter()
            .filter(|component| !change.removed.contains(&component.id))
            .chain(&change.added)
            .collect()
    }

    pub(super) fn is_added(&self, object: &str, component: &str) -> bool {
        self.objects
            .get(object)
            .is_some_and(|change| change.added.iter().any(|added| added.id == component))
    }

    pub(super) fn is_removed(&self, object: &str, component: &str) -> bool {
        self.objects
            .get(object)
            .is_some_and(|change| change.removed.contains(component))
    }

    pub(super) fn add(
        &mut self,
        object: &str,
        component: ComponentInstance,
        binding: &str,
        shares: &Shares,
    ) {
        shares.note(Limit::Adds, 1);
        self.adds += 1;
        self.objects
            .entry(object.to_owned())
            .or_default()
            .added
            .push(component);
        binding.clone_into(&mut self.binding);
    }

    /// Removing a component added earlier in the tick leaves no trace of it.
    pub(super) fn remove(&mut self, object: &str, component: &str, binding: &str) {
        let change = self.objects.entry(object.to_owned()).or_default();
        let before = change.added.len();
        change.added.retain(|added| added.id != component);
        if change.added.len() == before {
            change.removed.insert(component.to_owned());
        }
        if change.added.is_empty() && change.removed.is_empty() {
            self.objects.remove(object);
        }
        binding.clone_into(&mut self.binding);
    }

    /// Change the objects still in `scene`; one destroyed in the same tick
    /// takes its changes with it.
    pub(super) fn apply(mut self, scene: &mut ComponentScene) {
        if self.is_empty() {
            return;
        }
        // Prefab links are editing metadata. Unpack a link when a part's
        // components change, as when one is destroyed.
        scene.prefabs.retain(|_, instance| {
            !instance
                .parts
                .values()
                .any(|part| self.objects.contains_key(&part.object))
        });
        let mut gone = HashSet::new();
        let mut bodyless = HashSet::new();
        for object in &mut scene.objects {
            let Some(change) = self.objects.remove(&object.id) else {
                continue;
            };
            let had_body = has_body(&object.components);
            object
                .components
                .retain(|component| !change.removed.contains(&component.id));
            object.components.extend(change.added);
            if had_body && !has_body(&object.components) {
                bodyless.insert(object.id.clone());
            }
            gone.extend(change.removed);
        }
        if !gone.is_empty() {
            sever_removed_components(scene, &gone, &bodyless);
        }
    }
}

fn has_body(components: &[ComponentInstance]) -> bool {
    components
        .iter()
        .any(|component| matches!(component.kind, Component::RigidBody { .. }))
}

/// What named a removed component is treated as if its object had gone: a
/// Joint at either end of a removed Rigid Body goes, and a Timeline drops
/// the tracks and moments that name the component.
fn sever_removed_components(
    scene: &mut ComponentScene,
    gone: &HashSet<String>,
    bodyless: &HashSet<String>,
) {
    for object in &mut scene.objects {
        let lost_body = bodyless.contains(&object.id);
        object
            .components
            .retain_mut(|component| match &mut component.kind {
                Component::Joint { connected_body, .. } => {
                    !lost_body
                        && !connected_body
                            .as_ref()
                            .is_some_and(|id| bodyless.contains(id))
                }
                Component::Timeline(timeline) => {
                    timeline.drop_references(|_| false, |id| gone.contains(id));
                    true
                }
                _ => true,
            });
    }
}
