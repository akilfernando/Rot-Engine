//! Edits of the Hierarchy's folders. Each is one Undo step, and none
//! changes the order of the objects.
use super::{ComponentSession, SceneChange, SceneFolder};
use crate::component_scene::ComponentScene;
use crate::SceneError;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
#[path = "component_session_folders_tests.rs"]
mod tests;

/// Where a folder is moved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderPlace {
    /// Last in a folder, or at the top.
    In(Option<String>),
    /// Beside another folder, in the folder that one is in.
    Beside { folder: String, before: bool },
}

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

impl ComponentSession {
    fn folder_index(&self, id: &str) -> Result<usize, SceneError> {
        self.scene
            .folders
            .list
            .iter()
            .position(|folder| folder.id == id)
            .ok_or_else(|| invalid(format!("Folder {id} was not found.")))
    }

    /// Add a folder, last in `parent` or at the top, and put `objects` in it.
    /// They must be at the top of the scene: a new folder parents nothing
    /// and takes nothing from its parent.
    pub fn create_folder(
        &mut self,
        expected: u64,
        id: &str,
        name: &str,
        parent: Option<&str>,
        objects: &[&str],
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        if self.prefab_root.is_some() {
            return Err(invalid("A prefab has no folders."));
        }
        if let Some(parent) = parent {
            self.folder_index(parent)?;
        }
        if self.scene.folders.get(id).is_some() {
            return Err(invalid(format!("Folder {id} already exists.")));
        }
        let roots = self.selection_roots(objects)?;
        for &index in &roots {
            let object = &self.scene.objects[index];
            if object.parent.is_some() {
                return Err(invalid(format!(
                    "{} has a parent. Only objects at the top go in a folder.",
                    object.name
                )));
            }
        }
        let mut list = self.scene.folders.list.clone();
        list.push(SceneFolder {
            id: id.to_owned(),
            name: name.to_owned(),
            parent: parent.map(str::to_owned),
        });
        let mut changes = vec![SceneChange::FolderList(list)];
        if !roots.is_empty() {
            changes.push(SceneChange::InFolder(
                roots
                    .into_iter()
                    .map(|index| (self.scene.objects[index].id.clone(), Some(id.to_owned())))
                    .collect(),
            ));
        }
        self.commit(changes)
    }

    pub fn rename_folder(
        &mut self,
        expected: u64,
        id: &str,
        name: &str,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let index = self.folder_index(id)?;
        if self.scene.folders.list[index].name == name {
            return Ok(self.revision);
        }
        let mut list = self.scene.folders.list.clone();
        name.clone_into(&mut list[index].name);
        self.commit([SceneChange::FolderList(list)])
    }

    /// Remove a folder. What was in it stays, in the folder it was in: the
    /// folders at its place and the objects as they are.
    pub fn delete_folder(&mut self, expected: u64, id: &str) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let index = self.folder_index(id)?;
        let folders = &self.scene.folders;
        let above = folders.list[index].parent.clone();
        let mut list = Vec::with_capacity(folders.list.len());
        for folder in &folders.list {
            if folder.id == id {
                let inside = folders.list.iter();
                list.extend(
                    inside
                        .filter(|inner| inner.parent.as_deref() == Some(id))
                        .map(|inner| SceneFolder {
                            parent: above.clone(),
                            ..inner.clone()
                        }),
                );
            } else if folder.parent.as_deref() != Some(id) {
                list.push(folder.clone());
            }
        }
        let held: Vec<_> = folders
            .objects
            .iter()
            .filter(|(_, folder)| *folder == id)
            .map(|(object, _)| (object.clone(), above.clone()))
            .collect();
        let held = (!held.is_empty()).then_some(SceneChange::InFolder(held));
        self.commit(held.into_iter().chain([SceneChange::FolderList(list)]))
    }

    /// Move a folder and what is in it.
    pub fn move_folder(
        &mut self,
        expected: u64,
        id: &str,
        place: &FolderPlace,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        let index = self.folder_index(id)?;
        let folders = &self.scene.folders;
        let parent = match place {
            FolderPlace::In(parent) => {
                if let Some(parent) = parent {
                    self.folder_index(parent)?;
                }
                if &folders.list[index].parent == parent {
                    return Ok(self.revision);
                }
                parent.clone()
            }
            FolderPlace::Beside { folder, .. } if folder == id => return Ok(self.revision),
            FolderPlace::Beside { folder, .. } => {
                folders.list[self.folder_index(folder)?].parent.clone()
            }
        };
        if parent
            .as_deref()
            .is_some_and(|parent| folders.is_within(parent, id))
        {
            return Err(invalid(format!(
                "{} cannot go inside itself.",
                folders.list[index].name
            )));
        }
        let mut list = folders.list.clone();
        let mut moved = list.remove(index);
        moved.parent = parent;
        let at = match place {
            FolderPlace::In(_) => list.len(),
            FolderPlace::Beside { folder, before } => {
                let sibling = list
                    .iter()
                    .position(|item| &item.id == folder)
                    .expect("the folder found above");
                sibling + usize::from(!before)
            }
        };
        list.insert(at, moved);
        if list == folders.list {
            return Ok(self.revision);
        }
        self.commit([SceneChange::FolderList(list)])
    }

    /// Put the topmost of `ids` in `folder`, or in none. An object with a
    /// parent leaves it and keeps its place in the world. The objects keep
    /// their order in the scene.
    pub fn put_in_folder(
        &mut self,
        expected: u64,
        ids: &[&str],
        folder: Option<&str>,
    ) -> Result<u64, SceneError> {
        self.check_revision(expected)?;
        if let Some(folder) = folder {
            self.folder_index(folder)?;
        }
        let roots = self.selection_roots(ids)?;
        let objects = &self.scene.objects;
        let (under, _): (Vec<_>, Vec<_>) = roots
            .iter()
            .partition(|&&index| objects[index].parent.is_some());
        let mut changes: Vec<_> = under
            .iter()
            .copied()
            .zip(self.with_parent(&under, None)?)
            .map(|(index, object)| SceneChange::Replace { index, object })
            .collect();
        changes.extend(self.scene.to_folder(&roots, folder));
        if changes.is_empty() {
            return Ok(self.revision);
        }
        self.commit(changes)
    }

    /// Take the objects this edit removed or gave a parent out of their
    /// folders. `inverse` is what takes the edit back, and takes this back
    /// too.
    pub(super) fn leave_folders(&mut self, inverse: &mut Vec<SceneChange>) {
        let members = &self.scene.folders.objects;
        if members.is_empty() {
            return;
        }
        let mut gone = HashSet::new();
        let mut was = |id: &str| {
            if let Some((id, _)) = members.get_key_value(id) {
                gone.insert(id.as_str());
            }
        };
        for change in inverse.iter() {
            match change {
                SceneChange::Insert { object, .. } | SceneChange::Replace { object, .. } => {
                    was(&object.id);
                }
                SceneChange::InsertCopies(objects) | SceneChange::InsertObjects(objects) => {
                    objects.iter().for_each(|(_, object)| was(&object.id));
                }
                _ => {}
            }
        }
        if gone.is_empty() {
            return;
        }
        for object in &self.scene.objects {
            if object.parent.is_none() {
                gone.remove(object.id.as_str());
            }
        }
        if gone.is_empty() {
            return;
        }
        let mut gone: Vec<_> = gone.into_iter().map(|id| (id.to_owned(), None)).collect();
        gone.sort_unstable();
        let scene = std::sync::Arc::make_mut(&mut self.scene);
        inverse.insert(0, SceneChange::InFolder(gone).apply(scene));
    }
}

impl ComponentScene {
    /// Put the objects at `indices` in `folder`, when some are not there.
    pub(super) fn to_folder(&self, indices: &[usize], folder: Option<&str>) -> Option<SceneChange> {
        let moved: Vec<_> = indices
            .iter()
            .map(|&index| &self.objects[index].id)
            .filter(|id| self.folders.folder_of(id) != folder)
            .map(|id| (id.clone(), folder.map(str::to_owned)))
            .collect();
        (!moved.is_empty()).then_some(SceneChange::InFolder(moved))
    }

    /// The folder every object at `indices` is in itself, when it is one.
    pub(super) fn common_folder(&self, indices: &[usize]) -> Option<&str> {
        let mut folders = indices
            .iter()
            .map(|&index| self.folders.folder_of(&self.objects[index].id));
        let first = folders.next()??;
        folders.all(|folder| folder == Some(first)).then_some(first)
    }
}

/// Find or make the folders of `from` in another scene's `list`, by name:
/// objects moved there keep the folder they are in.
pub(super) struct FoldersAcross<'a> {
    from: &'a ComponentScene,
    pub(super) list: Vec<SceneFolder>,
    known: HashMap<&'a str, String>,
}

impl<'a> FoldersAcross<'a> {
    pub(super) fn new(from: &'a ComponentScene, to: &ComponentScene) -> Self {
        Self {
            from,
            list: to.folders.list.clone(),
            known: HashMap::new(),
        }
    }

    /// The ID in the other scene of the folder `id` of this one.
    pub(super) fn folder(&mut self, id: &'a str) -> Option<String> {
        let mut path = Vec::new();
        let mut at = Some(id);
        while let Some(folder) = at.and_then(|id| self.from.folders.get(id)) {
            path.push(folder);
            at = folder.parent.as_deref();
        }
        let mut above: Option<String> = None;
        for folder in path.into_iter().rev() {
            let id = if let Some(known) = self.known.get(folder.id.as_str()) {
                known.clone()
            } else if let Some(same) = self
                .list
                .iter()
                .find(|there| there.name == folder.name && there.parent == above)
            {
                same.id.clone()
            } else {
                let free = |id: &str| self.list.iter().all(|there| there.id != id);
                let id = std::iter::once(folder.id.clone())
                    .chain((1_u64..).map(|n| format!("moved-folder-{n}")))
                    .find(|id| free(id))
                    .expect("finite folder IDs");
                self.list.push(SceneFolder {
                    id: id.clone(),
                    name: folder.name.clone(),
                    parent: above,
                });
                id
            };
            self.known.insert(&folder.id, id.clone());
            above = Some(id);
        }
        above
    }
}
