//! Where an object of a prefab comes from: the prefab itself, or through
//! the link that holds it the inner prefab or variant base below, and so on
//! inward. Change Prefab matches objects by these origins, and Apply finds
//! the prefabs that could own a value.
use super::{PrefabLibrary, PrefabSource};
use crate::component_scene::{PrefabInstance, PrefabPart};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A library's prefab files, each read once, with the instances inside them
/// brought up to date as Prefab Mode opens them.
pub(super) struct Chains<'a> {
    library: &'a PrefabLibrary,
    files: RefCell<BTreeMap<String, Option<Arc<PrefabSource>>>>,
}

/// The link of a prefab file that holds one of its objects.
pub(super) struct Held<'a> {
    pub link: &'a PrefabInstance,
    /// The object's ID in the linked prefab.
    pub source: &'a str,
    pub part: &'a PrefabPart,
}

/// The link of `file` that holds `object`, if one does.
pub(super) fn held<'a>(file: &'a PrefabSource, object: &str) -> Option<Held<'a>> {
    file.scene().prefabs.values().find_map(|link| {
        link.parts
            .iter()
            .find(|(_, part)| part.object == object)
            .map(|(source, part)| Held { link, source, part })
    })
}

impl<'a> Chains<'a> {
    pub fn new(library: &'a PrefabLibrary) -> Self {
        Self {
            library,
            files: RefCell::default(),
        }
    }

    /// The prefab file, or `None` when it is missing or cannot be read.
    pub fn file(&self, asset: &str) -> Option<Arc<PrefabSource>> {
        if let Some(file) = self.files.borrow().get(asset) {
            return file.clone();
        }
        let file = self
            .library
            .bytes(asset)
            .and_then(|bytes| PrefabSource::read_json(bytes).ok())
            .map(|file| {
                if file.scene().prefabs.is_empty() {
                    return Arc::new(file);
                }
                let fresh = self.library.refresh_links(asset, file.clone());
                Arc::new(fresh.map_or(file, |(fresh, _)| fresh))
            });
        self.files
            .borrow_mut()
            .insert(asset.to_owned(), file.clone());
        file
    }

    /// `object` of `asset` and of each prefab it comes from, outer first, as
    /// asset and object IDs.
    pub fn objects(&self, asset: &str, object: &str) -> Vec<(String, String)> {
        let mut out = vec![(asset.to_owned(), object.to_owned())];
        // A cycle cannot be saved, but a file edited by hand may hold one.
        while out.len() <= crate::component_scene::MAX_PREFAB_NESTING {
            let (asset, object) = out.last().expect("one step");
            let Some(file) = self.file(asset) else { break };
            let Some(held) = held(&file, object) else {
                break;
            };
            out.push((held.link.asset.clone(), held.source.to_owned()));
        }
        out
    }

    /// The same for `component` of `object`. It ends at the prefab that
    /// added the component.
    pub fn components(&self, asset: &str, object: &str, component: &str) -> Vec<(String, String)> {
        let mut out = vec![(asset.to_owned(), component.to_owned())];
        for (asset, object) in self.objects(asset, object) {
            let component = &out.last().expect("one step").1;
            let next = self.file(&asset).and_then(|file| {
                let held = held(&file, &object)?;
                let source = source_component(held.part, component)?;
                Some((held.link.asset.clone(), source.to_owned()))
            });
            match next {
                Some(next) => out.push(next),
                None => break,
            }
        }
        out
    }
}

/// The linked prefab's ID for `component`, an ID in the file that links it.
pub(super) fn source_component<'a>(part: &'a PrefabPart, component: &str) -> Option<&'a str> {
    part.components
        .iter()
        .find_map(|(source, id)| (id == component).then_some(source.as_str()))
}
