//! What a Play session knows of the objects World Parts placed: which part
//! an object came with, and how a save last had it.
//!
//! A part that leaves is forgotten and starts again as its scene file has
//! it, but for the objects a save holds: `host.save.objects` and
//! `host.save.restore` leave their records here, and each time the part
//! comes back its objects stand as the last of them has it.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use rot_scene::component_scene::ObjectNode;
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

/// A save slot and the key in it.
pub(crate) type SaveKey = (String, String);

/// The records of one saved list whose objects belong to parts.
#[derive(Clone, Debug, Default)]
struct Saved {
    /// By part component ID, then object ID.
    parts: BTreeMap<String, BTreeMap<String, Json>>,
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
        if parts.is_empty() {
            saved.remove(&key);
        } else {
            saved.insert(key, Saved { parts, turn });
        }
    }

    /// How saves last had the objects of a part.
    pub(crate) fn remembered(&self, component: &str) -> Vec<Json> {
        let saved = self.saved.borrow();
        let mut lists: Vec<&Saved> = saved.values().collect();
        lists.sort_by_key(|saved| saved.turn);
        let mut records = BTreeMap::new();
        for list in lists {
            for (object, record) in list.parts.get(component).into_iter().flatten() {
                records.insert(object, record);
            }
        }
        records.into_values().cloned().collect()
    }
}
