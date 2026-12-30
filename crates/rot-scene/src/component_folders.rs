//! Folders of the Hierarchy. A folder is not an object: it has a name, a
//! place among the other folders and nothing the game could read. The scene
//! file keeps them; [`ComponentScene::without_folders`] is what Play and a
//! build start from.
//!
//! Which folder an object is in is kept here and not on the object, so that
//! an object copied into a prefab, another scene or the running game brings
//! no folder along. Only an object at the top of the scene is in a folder;
//! its children follow it.
use super::{ComponentScene, ObjectNode};
use crate::{validate_id, validate_name, SceneError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneFolder {
    pub id: String,
    pub name: String,
    /// The folder this one is in. None is the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

/// The folders of a scene and what is in them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneFolders {
    /// Folders in one folder are shown in this order.
    pub list: Vec<SceneFolder>,
    /// The folder of each object that is in one, by object ID. One line for
    /// an object in the file, so two versions of a scene merge line by line.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub objects: BTreeMap<String, String>,
}

fn invalid(message: String) -> SceneError {
    SceneError::Invalid(message)
}

impl SceneFolders {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.objects.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&SceneFolder> {
        self.list.iter().find(|folder| folder.id == id)
    }

    /// The folder the object `id` is in itself. An object under a parent has
    /// none: see [`ComponentScene::folder_of`].
    pub fn folder_of(&self, id: &str) -> Option<&str> {
        self.objects.get(id).map(String::as_str)
    }

    /// Each folder's position in `list` by ID.
    pub fn indices(&self) -> HashMap<&str, usize> {
        self.list
            .iter()
            .enumerate()
            .map(|(index, folder)| (folder.id.as_str(), index))
            .collect()
    }

    /// The folder `id` and those it is in, from the inside out.
    pub fn outward(&self, id: &str) -> Vec<&SceneFolder> {
        let Some(mut at) = self.get(id) else {
            return Vec::new();
        };
        let mut found = vec![at];
        if at.parent.is_some() {
            let indices = self.indices();
            while let Some(&index) = at.parent.as_deref().and_then(|id| indices.get(id)) {
                at = &self.list[index];
                found.push(at);
            }
        }
        found
    }

    /// Whether `id` is `above` or in it, at any depth.
    pub fn is_within(&self, id: &str, above: &str) -> bool {
        self.outward(id).iter().any(|folder| folder.id == above)
    }

    /// The folder `id` and every one in it, by ID.
    pub fn within(&self, id: &str) -> HashSet<&str> {
        let mut inside: HashMap<&str, Vec<&str>> = HashMap::new();
        for folder in &self.list {
            if let Some(parent) = &folder.parent {
                inside.entry(parent).or_default().push(&folder.id);
            }
        }
        let mut within = HashSet::new();
        let mut next: Vec<&str> = self.get(id).map(|folder| &*folder.id).into_iter().collect();
        while let Some(id) = next.pop() {
            if within.insert(id) {
                next.extend(inside.get(id).into_iter().flatten());
            }
        }
        within
    }

    /// The names of the folders above and of `id` itself, outermost first.
    pub fn path(&self, id: &str) -> Vec<&str> {
        let outward = self.outward(id);
        let names = outward.iter().rev().map(|folder| folder.name.as_str());
        names.collect()
    }

    /// Refuse what an edit never makes, naming the folder and the line at
    /// fault: a scene merged or changed by hand can hold it.
    pub(super) fn validate(
        &self,
        objects: &[ObjectNode],
        object_indices: &HashMap<&str, usize>,
    ) -> Result<(), SceneError> {
        if self.is_empty() {
            return Ok(());
        }
        let mut indices = HashMap::with_capacity(self.list.len());
        for (index, folder) in self.list.iter().enumerate() {
            validate_id(&folder.id)?;
            validate_name(Some(&folder.name))?;
            if indices.insert(folder.id.as_str(), index).is_some() {
                return Err(invalid(format!("Two folders have the ID {}.", folder.id)));
            }
        }
        let mut parents = Vec::with_capacity(self.list.len());
        for folder in &self.list {
            parents.push(match &folder.parent {
                None => None,
                Some(parent) => Some(*indices.get(parent.as_str()).ok_or_else(|| {
                    invalid(format!(
                        "Folder {} ({}) is in the folder {parent}, which is not in the scene.",
                        folder.name, folder.id
                    ))
                })?),
            });
        }
        // Each folder is walked once: a walk ends at one already known to
        // reach the top.
        let mut reaches_top = vec![false; self.list.len()];
        for start in 0..self.list.len() {
            let mut walked = Vec::new();
            let mut at = Some(start);
            while let Some(index) = at.filter(|&index| !reaches_top[index]) {
                if walked.len() > self.list.len() {
                    let folder = &self.list[index];
                    return Err(invalid(format!(
                        "Folder {} ({}) is inside itself.",
                        folder.name, folder.id
                    )));
                }
                walked.push(index);
                at = parents[index];
            }
            for index in walked {
                reaches_top[index] = true;
            }
        }
        for (object, folder) in &self.objects {
            if !indices.contains_key(folder.as_str()) {
                return Err(invalid(format!(
                    "Object {object} is in the folder {folder}, which is not in the scene."
                )));
            }
            let name = || {
                let folder = &self.list[indices[folder.as_str()]];
                format!("{} ({})", folder.name, folder.id)
            };
            match object_indices.get(object.as_str()) {
                None => {
                    return Err(invalid(format!(
                        "Folder {} holds the object {object}, which is not in the scene.",
                        name()
                    )));
                }
                Some(&index) if objects[index].parent.is_some() => {
                    return Err(invalid(format!(
                        "Folder {} holds the object {object}, which has a parent. Only objects at the top are in a folder.",
                        name()
                    )));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }
}

impl ComponentScene {
    /// The folder the object `id` is shown in: its own, or that of the
    /// object at the top of its branch.
    pub fn folder_of(&self, id: &str) -> Option<&str> {
        if self.folders.objects.is_empty() {
            return None;
        }
        let mut id = id;
        while let Some(parent) = self
            .objects
            .iter()
            .find(|object| object.id == id)?
            .parent
            .as_deref()
        {
            id = parent;
        }
        self.folders.folder_of(id)
    }

    /// Leave the folders out, as Play and a build do.
    #[must_use]
    pub fn without_folders(mut self) -> Self {
        self.folders = SceneFolders::default();
        self
    }
}
