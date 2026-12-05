//! An OBJ's or a model's Import Scale in the asset Inspector. The scale is
//! written to the sidecar through project history, so Edit → Undo restores
//! it, and the Assets watcher re-imports only that asset.
use super::ComponentWorkspace;
use crate::strings::Text;
use eframe::egui;
use rot_assets::{AssetKind, AssetStatus, AssetStore, ImportScale};
use rot_scene::{component_scene::ProjectPlayerEdit, SceneError};
use std::collections::BTreeSet;

/// One side of an Import Scale Undo step. The field names differ from the
/// other import histories', so each entry reads back as its own kind.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportScaleHistory {
    scaled_asset: String,
    source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    import_scale: Option<ImportScale>,
}

impl ImportScaleHistory {
    pub(super) fn edit(
        id: &str,
        source: &str,
        before: Option<ImportScale>,
        after: Option<ImportScale>,
    ) -> Result<Option<ProjectPlayerEdit>, SceneError> {
        let after = after.and_then(|scale| ImportScale::stored(scale.0));
        if before == after {
            return Ok(None);
        }
        let state = |import_scale| Self {
            scaled_asset: id.into(),
            source: source.into(),
            import_scale,
        };
        let encode = |state: &Self| {
            serde_json::to_vec(state)
                .map(Into::into)
                .map_err(|failure| SceneError::Invalid(failure.to_string()))
        };
        Ok(Some(ProjectPlayerEdit {
            before: encode(&state(before))?,
            after: encode(&state(after))?,
        }))
    }

    /// Undo or Redo: write `after` to the sidecar if it still holds `self`.
    pub(super) fn publish(
        &self,
        after: &Self,
        store: Option<&AssetStore>,
    ) -> Result<(), SceneError> {
        if self.scaled_asset != after.scaled_asset || self.source != after.source {
            return Err(SceneError::Invalid(
                "Import Scale history identity changed.".into(),
            ));
        }
        store
            .ok_or_else(|| SceneError::Invalid("Wait for project assets to load.".into()))?
            .edit_import_scale(
                &self.scaled_asset,
                &self.source,
                self.import_scale,
                after.import_scale,
            )
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
    }
}

/// The asset's source and current scale when it is a ready OBJ or model
/// in Assets.
pub(super) fn scalable(store: &AssetStore, id: &str) -> Option<(String, Option<ImportScale>)> {
    if let Some(model) = store.model(id) {
        return Some((model.source.clone(), model.import_scale));
    }
    store
        .asset_info(id)
        .filter(|info| {
            info.kind == AssetKind::Mesh
                && info.status == AssetStatus::Ready
                && info.source.ends_with(".obj")
        })
        .map(|info| (info.source.clone(), info.import_scale))
}

/// The mesh IDs a model's placements use.
pub(super) fn model_meshes(store: &AssetStore, id: &str) -> BTreeSet<String> {
    store
        .model(id)
        .map(|model| {
            model
                .nodes
                .values()
                .filter_map(|node| node.mesh_id.clone())
                .collect()
        })
        .unwrap_or_default()
}

fn names_any(value: &serde_json::Value, ids: &BTreeSet<String>) -> bool {
    match value {
        serde_json::Value::String(text) => ids.contains(text),
        serde_json::Value::Array(items) => items.iter().any(|item| names_any(item, ids)),
        serde_json::Value::Object(map) => map.values().any(|item| names_any(item, ids)),
        _ => false,
    }
}

impl ComponentWorkspace {
    /// Change `id`'s Import Scale. A model placed in the open scene keeps
    /// the node offsets it was placed with, so its scale is refused until
    /// those placements are removed.
    pub(super) fn set_import_scale(
        &mut self,
        id: &str,
        scale: Option<ImportScale>,
    ) -> Result<(), String> {
        if self.runtime.in_play_mode() {
            return Err(Text::ImportScaleStopPlay.plain().into());
        }
        if let Some(scale) = scale {
            scale.validate().map_err(|error| error.to_string())?;
        }
        let store = self
            .assets
            .as_ref()
            .ok_or("Wait for the project assets to load.")?;
        let (source, before) = scalable(store, id).ok_or("Choose a ready OBJ or model.")?;
        if !source.starts_with("Assets/") {
            return Err("Only an asset in Assets has a sidecar to keep its Import Scale.".into());
        }
        let meshes = model_meshes(store, id);
        if !meshes.is_empty() {
            let scene =
                serde_json::to_value(self.session.scene()).map_err(|error| error.to_string())?;
            if names_any(&scene, &meshes) {
                return Err(Text::ImportScalePlaced.plain().into());
            }
        }
        let Some(history) = ImportScaleHistory::edit(id, &source, before, scale)
            .map_err(|error| error.to_string())?
        else {
            return Ok(());
        };
        let after = scale.and_then(|scale| ImportScale::stored(scale.0));
        self.session
            .edit_project_player(
                self.session.revision(),
                Text::ImportScale.plain(),
                history,
                || {
                    store
                        .edit_import_scale(id, &source, before, after)
                        .map_err(|error| SceneError::Invalid(error.to_string()))
                },
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub(super) fn import_scale_controls(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let Some(id) = self.asset_browser.selected.clone() else {
            return;
        };
        let Some((source, scale)) = self.assets.as_ref().and_then(|store| scalable(store, &id))
        else {
            return;
        };
        let editable = !blocked && !self.runtime.in_play_mode() && source.starts_with("Assets/");
        let memory = egui::Id::unique(("import-scale-draft", &id));
        let mut value = ui
            .data(|data| data.get_temp::<f32>(memory))
            .unwrap_or_else(|| ImportScale::factor(scale));
        ui.separator();
        let response = ui
            .add_enabled_ui(editable, |ui| {
                ui.horizontal(|ui| {
                    let label = ui.label(Text::ImportScale.plain());
                    ui.add(
                        egui::DragValue::new(&mut value)
                            .range(ImportScale::RANGE)
                            .speed(0.01)
                            .max_decimals(4),
                    )
                    .labelled_by(label.id)
                })
                .inner
            })
            .inner;
        if response.changed() {
            ui.data_mut(|data| data.insert_temp(memory, value));
        }
        if response.drag_stopped() || response.lost_focus() {
            ui.data_mut(|data| data.remove::<f32>(memory));
            if value != ImportScale::factor(scale) {
                self.asset_import_error =
                    self.set_import_scale(&id, Some(ImportScale(value))).err();
            }
        }
        if !editable && self.runtime.in_play_mode() {
            ui.weak(Text::ImportScaleStopPlay.plain());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_scale_history_round_trips_through_the_sidecar() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        std::fs::write(
            root.join("Assets/tri.obj"),
            "v 0 0 0\nv 10 0 0\nv 0 10 0\nf 1 2 3\n",
        )
        .unwrap();
        let (mut store, errors) = AssetStore::open_project(root).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let id = store.inspect()[0].id.clone();
        let sidecar = root.join("Assets/tri.obj.rotmeta");
        let original = std::fs::read(&sidecar).unwrap();
        let edit = ImportScaleHistory::edit(&id, "Assets/tri.obj", None, Some(ImportScale(0.5)))
            .unwrap()
            .unwrap();
        // The texture and sound history readers do not take this entry.
        assert!(serde_json::from_slice::<
            super::super::component_texture_settings::TextureSettingsHistory,
        >(&edit.before)
        .is_err());
        let before: ImportScaleHistory = serde_json::from_slice(&edit.before).unwrap();
        let after: ImportScaleHistory = serde_json::from_slice(&edit.after).unwrap();
        before.publish(&after, Some(&store)).unwrap();
        let changed = [sidecar.clone()].into();
        assert!(store.update_project_files(&changed, || true).is_empty());
        assert_eq!(
            store.mesh(&id).unwrap().vertices[1].position,
            [5.0, 0.0, 0.0]
        );
        after.publish(&before, Some(&store)).unwrap();
        assert!(store.update_project_files(&changed, || true).is_empty());
        assert_eq!(std::fs::read(&sidecar).unwrap(), original);
        assert_eq!(
            store.mesh(&id).unwrap().vertices[1].position,
            [10.0, 0.0, 0.0]
        );
        // A scale of 1 writes no history.
        assert!(
            ImportScaleHistory::edit(&id, "Assets/tri.obj", None, Some(ImportScale(1.0)))
                .unwrap()
                .is_none()
        );
    }
}
