//! Choose the object of an assertion from the saved scene.

use super::*;
use crate::scene_editor::component_workspace::component_declared_properties::{
    checked_object_field, References, Reveal,
};
use rot_scene::component_scene::{ComponentScene, ObjectNode, SavedComponentPin};
use std::collections::{HashMap, HashSet};

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests;

/// The objects of each scene as last saved, named so that no two read alike.
/// A scene opened beside another keeps its list while the other is in use.
#[derive(Default)]
pub(super) struct SavedObjects {
    scenes: BTreeMap<PathBuf, Saved>,
}

struct Saved {
    digest: [u8; 32],
    /// IDs and labels only; the picker reads nothing else of an object.
    objects: Vec<ObjectNode>,
}

impl SavedObjects {
    /// Follow the saved scene, also while the dialog is closed. `saved` is
    /// `None` with unsaved edits, and the list then stays as it was saved.
    pub(super) fn refresh(
        &mut self,
        path: Option<&std::path::Path>,
        saved: Option<SavedComponentPin>,
    ) {
        let Some((path, saved)) = path.zip(saved) else {
            return;
        };
        let digest = saved.digest();
        if self
            .scenes
            .get(path)
            .is_none_or(|known| known.digest != digest)
        {
            let objects = labelled(saved.scene());
            self.scenes
                .insert(path.to_owned(), Saved { digest, objects });
        }
    }

    /// `None` when no saved version of the scene has been seen.
    pub(super) fn choices(&self, path: Option<&std::path::Path>) -> Option<&[ObjectNode]> {
        Some(self.scenes.get(path?)?.objects.as_slice())
    }
}

/// A name alone where it is the only one, else with the parents' names, and
/// with the ID where that is still not enough.
fn labelled(scene: &ComponentScene) -> Vec<ObjectNode> {
    fn repeated(labels: &[String]) -> HashSet<String> {
        let mut seen = HashSet::new();
        labels
            .iter()
            .filter(|label| !seen.insert(label.as_str()))
            .cloned()
            .collect()
    }
    let by_id: HashMap<&str, &ObjectNode> = scene
        .objects
        .iter()
        .map(|object| (object.id.as_str(), object))
        .collect();
    let parents = |object: &ObjectNode| {
        let mut names = Vec::new();
        let mut parent = object.parent.as_deref();
        while let Some(node) = parent.and_then(|id| by_id.get(id)) {
            names.push(node.name.as_str());
            parent = node.parent.as_deref();
        }
        names.reverse();
        names.join("/")
    };
    let mut labels: Vec<String> = scene.objects.iter().map(|o| o.name.clone()).collect();
    let twice = repeated(&labels);
    for (label, object) in labels.iter_mut().zip(&scene.objects) {
        if object.parent.is_some() && twice.contains(label) {
            *label = format!("{label} ({})", parents(object));
        }
    }
    let twice = repeated(&labels);
    for (label, object) in labels.iter_mut().zip(&scene.objects) {
        if twice.contains(label) {
            *label = format!("{label} · {}", object.id);
        }
    }
    labels
        .into_iter()
        .zip(&scene.objects)
        .map(|(name, object)| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: object.id.clone(),
            name,
            enabled: object.enabled,
            parent: None,
            transform: object.transform.clone(),
            components: Vec::new(),
        })
        .collect()
}

/// The object row of an assertion. Without `objects` the ID is typed and the
/// field's tip says why: a check that ends in another scene, or a scene whose
/// saved version has not been seen.
pub(super) fn edit(
    ui: &mut egui::Ui,
    object_id: &mut String,
    objects: Result<&[ObjectNode], Text>,
) -> Option<Reveal> {
    let objects = match objects {
        Ok(objects) => objects,
        Err(tip) => {
            let label = ui.label(Text::ObjectId.plain());
            ui.add(egui::TextEdit::singleline(object_id).char_limit(128))
                .labelled_by(label.id)
                .on_hover_text(tip.plain());
            return None;
        }
    };
    let references = References {
        revision: 0,
        audio: &Default::default(),
        objects,
        assets: None,
        prefabs: &BTreeMap::new(),
        materials: &BTreeMap::new(),
        scenes: &[],
    };
    let name = Text::PlayChecksObject.plain();
    let current = Some(object_id.as_str()).filter(|id| !id.is_empty());
    let (chosen, reveal) = kit::property_row_with_label(ui, name, |ui, label| {
        checked_object_field(ui, (name, label), current, &references)
    });
    if let Some(chosen) = chosen {
        *object_id = chosen;
    }
    reveal
}
