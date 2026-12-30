//! Folders of the Hierarchy for an AI app: the listing in `scene_inspect`
//! and the edits of `scene_folder_edit`.
use super::*;
use rot_scene::component_scene::{FolderPlace, SceneFolders};
use serde_json::{json, Value};

/// Folders on the first page of `scene_inspect`.
const LISTED: usize = 100;

fn invalid() -> (&'static str, String) {
    (
        "invalid_arguments",
        "Pass action create, rename, delete, move or put with its own fields.".into(),
    )
}

/// The folders of a scene in the order of their list.
pub(super) fn list(folders: &SceneFolders) -> Value {
    folders
        .list
        .iter()
        .take(LISTED)
        .map(|folder| json!({"id":folder.id, "name":folder.name, "parent_id":folder.parent}))
        .collect()
}

impl ComponentWorkspace {
    pub(super) fn edit_folders_for_ai(
        &mut self,
        revision: u64,
        args: &Value,
    ) -> Result<Value, (&'static str, String)> {
        let map = args.as_object().ok_or_else(invalid)?;
        let text = |key: &str| args[key].as_str().ok_or_else(invalid);
        // An ID, or null for no folder.
        let place = |key: &str| match &args[key] {
            Value::Null => Ok(None),
            Value::String(id) => Ok(Some(id.as_str())),
            _ => Err(invalid()),
        };
        let action = text("action")?;
        let (fields, optional): (&[&str], &[&str]) = match action {
            "create" => (&["name"], &["parent_id", "object_ids"]),
            "rename" => (&["folder_id", "name"], &[]),
            "delete" => (&["folder_id"], &[]),
            "move" => (&["folder_id"], &["parent_id", "before_id", "after_id"]),
            "put" => (&["folder_id", "object_ids"], &[]),
            _ => return Err(invalid()),
        };
        let given = map
            .keys()
            .filter(|key| {
                !matches!(
                    key.as_str(),
                    "action" | "expected_session_token" | "expected_revision"
                )
            })
            .collect::<Vec<_>>();
        if fields.iter().any(|field| !map.contains_key(*field))
            || given
                .iter()
                .any(|key| !fields.contains(&key.as_str()) && !optional.contains(&key.as_str()))
            || action == "move" && given.len() != 2
        {
            return Err(invalid());
        }
        let ids = match args.get("object_ids") {
            None => Vec::new(),
            Some(ids) => {
                let ids = ids
                    .as_array()
                    .filter(|ids| (1..=256).contains(&ids.len()))
                    .ok_or_else(invalid)?;
                ids.iter()
                    .map(|id| id.as_str().ok_or_else(invalid))
                    .collect::<Result<_, _>>()?
            }
        };
        let session = &mut self.session;
        let (label, folder, result) = match action {
            "create" => {
                let id = component_hierarchy_folders::fresh_id(&session.scene().folders);
                let parent = place("parent_id")?;
                let made = session.create_folder(revision, &id, text("name")?, parent, &ids);
                (Text::LabelNewFolder, Some(id), made)
            }
            "put" => {
                let folder = place("folder_id")?;
                let put = session.put_in_folder(revision, &ids, folder);
                (Text::HistoryMoveToFolder, folder.map(str::to_owned), put)
            }
            _ => {
                let id = text("folder_id")?;
                let (label, result) = match action {
                    "rename" => {
                        let renamed = session.rename_folder(revision, id, text("name")?);
                        (Text::AssetRename, renamed)
                    }
                    "delete" => (
                        Text::HistoryDeleteFolder,
                        session.delete_folder(revision, id),
                    ),
                    _ => {
                        let beside = |key: &str, before| {
                            args[key].as_str().map(|folder| FolderPlace::Beside {
                                folder: folder.to_owned(),
                                before,
                            })
                        };
                        let to = match (beside("before_id", true), beside("after_id", false)) {
                            (Some(to), _) | (None, Some(to)) => to,
                            _ if map.contains_key("parent_id") => {
                                FolderPlace::In(place("parent_id")?.map(str::to_owned))
                            }
                            _ => return Err(invalid()),
                        };
                        (
                            Text::HistoryMoveFolder,
                            session.move_folder(revision, id, &to),
                        )
                    }
                };
                (label, Some(id.to_owned()), result)
            }
        };
        let next = result.map_err(|error| match error {
            SceneError::ObjectNotFound(_) => ("object_not_found", error.to_string()),
            SceneError::Invalid(message) => ("invalid_arguments", message),
            error => ("invalid_arguments", error.to_string()),
        })?;
        if next != revision {
            self.session.label_edit(revision, label.plain());
            self.refresh();
        }
        Ok(json!({
            "folder_id":folder, "changed":next != revision, "dirty":self.session.is_dirty()
        }))
    }
}
