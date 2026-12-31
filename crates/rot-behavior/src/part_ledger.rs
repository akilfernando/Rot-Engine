//! What a Play session knows of the objects World Parts placed: which part
//! an object came with, and how a save last had it.
//!
//! A part that leaves is forgotten and starts again as its scene file has
//! it, but for the objects a save holds: `host.save.objects` and
//! `host.save.restore` leave their records here, and each time the part
//! comes back its objects stand as the last of them has it.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use rot_scene::component_edit::CarriedAssets;
use rot_scene::component_scene::{
    part_only_files, scene_part_key, Component, ComponentScene, ObjectNode,
};
use serde_json::Value as Json;

/// The objects one part placed.
#[derive(Clone, Debug)]
pub(crate) struct PlacedPart {
    /// The World Part's component ID.
    pub(crate) component: String,
    objects: Vec<(String, Vec<String>)>,
}

impl PlacedPart {
    pub(crate) fn new(component: String, objects: &[ObjectNode]) -> Self {
        Self {
            component,
            objects: objects
                .iter()
                .map(|object| (object.id.clone(), object.tags.clone()))
                .collect(),
        }
    }
}

/// The assets a component a script adds can name: the game's own, and those
/// of the World Parts that are in it.
#[derive(Debug, Default)]
pub(crate) struct Carried {
    /// By scene file, for the scenes that only World Parts bring.
    parts: BTreeMap<String, CarriedAssets>,
    /// The files of the parts in the game last time, and what they and the
    /// game itself have.
    last: RefCell<(BTreeSet<String>, Rc<CarriedAssets>)>,
    own: Rc<CarriedAssets>,
}

impl Carried {
    /// `on_demand` are prefabs that only an address brings: what they use is
    /// not there at all times.
    pub(crate) fn of(scene: &ComponentScene, on_demand: &BTreeSet<String>) -> Self {
        let mut rest = std::borrow::Cow::Borrowed(scene);
        if !on_demand.is_empty() {
            let prefabs = &mut rest.to_mut().runtime_prefabs;
            prefabs.retain(|key, _| !on_demand.contains(key));
        }
        let mut parts = BTreeMap::new();
        for file in part_only_files(scene) {
            let key = scene_part_key(&file);
            if let Some(part) = scene.runtime_prefabs.get(&key) {
                parts.insert(file, CarriedAssets::of(part.scene()));
                rest.to_mut().runtime_prefabs.remove(&key);
            }
        }
        let own = Rc::new(CarriedAssets::of(&rest));
        Self {
            parts,
            last: RefCell::new((BTreeSet::new(), Rc::clone(&own))),
            own,
        }
    }

    pub(crate) fn now(&self, scene: &ComponentScene, ledger: &PartLedger) -> Rc<CarriedAssets> {
        if self.parts.is_empty() {
            return Rc::clone(&self.own);
        }
        let components = scene.objects.iter().flat_map(|object| &object.components);
        let files: BTreeSet<String> = components
            .filter_map(|component| match &component.kind {
                Component::WorldPart(part) if ledger.is_placed(&component.id) => part.scene.clone(),
                _ => None,
            })
            .collect();
        let mut last = self.last.borrow_mut();
        if last.0 != files {
            let mut all = CarriedAssets::clone(&self.own);
            for part in files.iter().filter_map(|file| self.parts.get(file)) {
                all.extend(part);
            }
            *last = (files, Rc::new(all));
        }
        Rc::clone(&last.1)
    }

    /// Whether some World Part has all that `component` names.
    pub(crate) fn in_a_part(&self, component: &Component) -> bool {
        let mut parts = self.parts.values();
        parts.any(|part| part.missing(component).is_none())
    }
}

/// A save slot and the key in it.
pub(crate) type SaveKey = (String, String);

/// The records of one saved list whose objects belong to parts.
#[derive(Clone, Debug, Default)]
struct Saved {
    /// By part component ID, then object ID.
    parts: BTreeMap<String, BTreeMap<String, Json>>,
    /// Of a save by tag: the tag, and the parts it saw. Spawns with the tag
    /// that it does not hold were gone from them.
    tag: Option<String>,
    seen: BTreeSet<String>,
    /// Lists saved or restored later have the last word.
    turn: u64,
}

/// An object a part placed: the World Part and its authored tags.
#[derive(Debug)]
struct Owned {
    part: String,
    tags: Vec<String>,
}

#[derive(Debug, Default)]
pub(crate) struct PartLedger {
    placed: RefCell<BTreeSet<String>>,
    objects: RefCell<BTreeMap<String, Owned>>,
    saved: RefCell<BTreeMap<SaveKey, Saved>>,
}

impl PartLedger {
    pub(crate) fn placed(&self, part: &PlacedPart) {
        self.placed.borrow_mut().insert(part.component.clone());
        let mut objects = self.objects.borrow_mut();
        objects.extend(part.objects.iter().map(|(id, tags)| {
            let owned = Owned {
                part: part.component.clone(),
                tags: tags.clone(),
            };
            (id.clone(), owned)
        }));
    }

    /// A part left. What it placed is forgotten, but for the objects that
    /// are `here` still because they are kept.
    pub(crate) fn left(&self, component: &str, here: impl Fn(&str) -> bool) {
        self.placed.borrow_mut().remove(component);
        self.objects
            .borrow_mut()
            .retain(|id, owned| owned.part != component || here(id));
    }

    /// The World Part an object came with, while it is known.
    pub(crate) fn owner(&self, object: &str) -> Option<String> {
        let objects = self.objects.borrow();
        objects.get(object).map(|owned| owned.part.clone())
    }

    pub(crate) fn is_placed(&self, component: &str) -> bool {
        self.placed.borrow().contains(component)
    }

    /// How many parts and objects of parts are known.
    #[cfg(test)]
    pub(crate) fn known(&self) -> [usize; 2] {
        [self.placed.borrow().len(), self.objects.borrow().len()]
    }

    /// The objects with `tag` that came with parts, also those that a
    /// script has destroyed since.
    pub(crate) fn with_tag(&self, tag: &str) -> Vec<String> {
        let objects = self.objects.borrow();
        let tagged = objects
            .iter()
            .filter(|(_, owned)| owned.tags.iter().any(|value| value == tag));
        tagged.map(|(id, _)| id.clone()).collect()
    }

    /// The records under `key` of parts that are not in the game now.
    pub(crate) fn away(&self, key: &SaveKey) -> Vec<Json> {
        let objects = self.objects.borrow();
        let saved = self.saved.borrow();
        let parts = saved.get(key).into_iter().flat_map(|saved| &saved.parts);
        parts
            .filter(|(part, _)| !self.is_placed(part))
            .flat_map(|(_, records)| records)
            .filter(|(object, _)| !objects.contains_key(*object))
            .map(|(_, record)| record.clone())
            .collect()
    }

    /// Remember a saved list: its records of part objects by part and
    /// object. It takes the place of what `key` held.
    pub(crate) fn remember(
        &self,
        key: SaveKey,
        tag: Option<String>,
        records: impl Iterator<Item = (String, String, Json)>,
    ) {
        let mut parts = BTreeMap::<String, BTreeMap<String, Json>>::new();
        for (part, object, record) in records {
            parts.entry(part).or_default().insert(object, record);
        }
        let mut saved = self.saved.borrow_mut();
        let turn = saved
            .values()
            .map(|saved| saved.turn + 1)
            .max()
            .unwrap_or(1);
        let mut seen: BTreeSet<String> = parts.keys().cloned().collect();
        if tag.is_some() {
            seen.extend(self.placed.borrow().iter().cloned());
        }
        if seen.is_empty() {
            saved.remove(&key);
        } else {
            let list = Saved {
                parts,
                tag,
                seen,
                turn,
            };
            saved.insert(key, list);
        }
    }

    /// A saved spawn exists again, as `now`: a save of it and one from
    /// before it are of one object.
    pub(crate) fn renamed(&self, before: &str, now: &str) {
        for list in self.saved.borrow_mut().values_mut() {
            for records in list.parts.values_mut() {
                if let Some(mut record) = records.remove(before) {
                    record["spawn"] = Json::String(now.to_owned());
                    records.insert(now.to_owned(), record);
                }
            }
        }
    }

    /// How saves last had the objects of a part.
    pub(crate) fn remembered(&self, component: &str) -> Vec<Json> {
        let saved = self.saved.borrow();
        let mut lists: Vec<&Saved> = saved.values().collect();
        lists.sort_by_key(|saved| saved.turn);
        let mut records = BTreeMap::new();
        for list in lists {
            if list.tag.is_some() && list.seen.contains(component) {
                records.retain(|_, (tag, record): &mut (&Option<String>, &Json)| {
                    record.get("spawn").is_none() || **tag != list.tag
                });
            }
            for (object, record) in list.parts.get(component).into_iter().flatten() {
                records.insert(object, (&list.tag, record));
            }
        }
        let records = records.into_values();
        records.map(|(_, record)| record.clone()).collect()
    }
}
