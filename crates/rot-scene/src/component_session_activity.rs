//! Derive display metadata from the committed transaction's inverse.
use super::SceneChange;
use crate::component_scene::ObjectNode;
use std::collections::HashSet;

/// Display metadata for a newly authored transaction. No command payload is retained.
#[derive(Debug)]
pub struct CommittedAiEdit {
    pub label: String,
    pub creation_revision: u64,
    pub history_index: usize,
    pub object_ids: Vec<String>,
    pub additional_objects: usize,
}

pub(super) fn affected_objects<'a>(
    inverse: &'a [SceneChange],
    objects: &'a [ObjectNode],
) -> (Vec<String>, usize) {
    const MAX_TARGETS: usize = 8;
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |id: &'a str| {
        if seen.insert(id) && ids.len() < MAX_TARGETS {
            ids.push(id.to_owned());
        }
    };
    // Forward structural edits remove first, then insert in ascending order.
    // An inverse removal therefore still indexes the final object list. Inverse
    // inserts and replacements carry the old object even if its index shifted.
    for change in inverse.iter().rev() {
        match change {
            SceneChange::Insert { object, .. } | SceneChange::Replace { object, .. } => {
                add(&object.id);
            }
            SceneChange::Remove { index } => add(&objects[*index].id),
            SceneChange::InsertCopies(copies) | SceneChange::InsertObjects(copies) => {
                for (_, object) in copies {
                    add(&object.id);
                }
            }
            SceneChange::RemoveCopies(indices) | SceneChange::RemoveObjects(indices) => {
                for &index in indices {
                    add(&objects[index].id);
                }
            }
            SceneChange::Prefab { root, .. } => add(root),
            SceneChange::InFolder(objects) => objects.iter().for_each(|(id, _)| add(id)),
            SceneChange::Display(..)
            | SceneChange::Hud(_)
            | SceneChange::GameplayCamera(_)
            | SceneChange::Material { .. }
            | SceneChange::Source { .. }
            | SceneChange::ShadowDistance(_)
            | SceneChange::Wind(_)
            | SceneChange::BakedLighting(_)
            | SceneChange::LightmapTexelsPerMetre(_)
            | SceneChange::FolderList(_) => {}
        }
    }
    let additional = seen.len() - ids.len();
    (ids, additional)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        component_scene::{ComponentScene, ComponentSession},
        Scene, Session, Transform,
    };

    #[test]
    fn ai_edit_summary_limits_targets_and_counts_the_remainder() {
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::authored_empty("activity")).unwrap())
                .unwrap();
        let mut session = ComponentSession::new(scene).unwrap();
        let objects: Vec<_> = (0..14)
            .map(|index| ObjectNode {
                id: format!("object-{index}"),
                name: format!("Object {index}"),
                enabled: true,
                parent: None,
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                transform: Transform::default(),
                components: Vec::new(),
            })
            .collect();
        session.put_objects(0, objects).unwrap();
        let edit = session.mark_ai_edit(0, "Create").unwrap();
        assert_eq!(edit.creation_revision, 1);
        assert_eq!(edit.history_index, 0);
        assert_eq!(edit.object_ids.len(), 8);
        assert_eq!(edit.additional_objects, 6);
        assert_eq!(edit.object_ids[0], "object-0");
        assert_eq!(edit.object_ids[7], "object-7");
    }
}
