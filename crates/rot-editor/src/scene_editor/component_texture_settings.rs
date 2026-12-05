//! A texture's own Max Size, Filter and Edges in the asset Inspector.
//! Edits travel through the asset worker and join scene Undo like sound
//! import settings do.
use super::ComponentWorkspace;
use crate::strings::Text;
use eframe::egui;
use rot_assets::{
    AssetInfo, AssetKind, AssetStatus, AssetStore, TextureEdgeMode, TextureFilterMode,
    TextureImportSettings, MAX_TEXTURE_EDGE, TEXTURE_MAX_SIZES,
};
#[cfg(any(target_os = "linux", windows))]
use rot_scene::component_scene::ProjectPlayerEdit;
use rot_scene::SceneError;

/// One side of a texture settings Undo step. The field names differ from
/// the sound history's, so each history entry reads back as its own kind.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TextureSettingsHistory {
    texture_asset: String,
    source: String,
    texture_settings: TextureImportSettings,
}

impl TextureSettingsHistory {
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn edit(
        info: &AssetInfo,
        settings: TextureImportSettings,
    ) -> Result<Option<ProjectPlayerEdit>, SceneError> {
        let before = Self {
            texture_asset: info.id.clone(),
            source: info.source.clone(),
            texture_settings: info.texture_settings,
        };
        let settings = settings.normalized();
        if before.texture_settings == settings {
            return Ok(None);
        }
        let after = Self {
            texture_settings: settings,
            ..before.clone()
        };
        let encode = |state: &Self| {
            serde_json::to_vec(state)
                .map(Into::into)
                .map_err(|failure| SceneError::Invalid(failure.to_string()))
        };
        Ok(Some(ProjectPlayerEdit {
            before: encode(&before)?,
            after: encode(&after)?,
        }))
    }

    /// Undo or Redo: write `after` to the sidecar if it still holds `self`.
    /// The Assets watcher then re-imports only this texture.
    pub(super) fn publish(
        &self,
        after: &Self,
        store: Option<&AssetStore>,
    ) -> Result<(), SceneError> {
        if self.texture_asset != after.texture_asset || self.source != after.source {
            return Err(SceneError::Invalid(
                "Texture import history identity changed.".into(),
            ));
        }
        store
            .ok_or_else(|| SceneError::Invalid("Wait for project assets to load.".into()))?
            .edit_texture_settings(
                &self.texture_asset,
                &self.source,
                self.texture_settings,
                after.texture_settings,
            )
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
    }
}

pub(super) fn ready_texture<'a>(store: &'a AssetStore, id: &str) -> Option<&'a AssetInfo> {
    store.asset_info(id).filter(|info| {
        info.kind == AssetKind::Texture
            && info.status == AssetStatus::Ready
            && store.texture(id).is_some()
    })
}

fn filter_label(filter: TextureFilterMode) -> &'static str {
    match filter {
        TextureFilterMode::Smooth => Text::TextureFilterSmooth.plain(),
        TextureFilterMode::Pixel => Text::TextureFilterPixel.plain(),
    }
}

fn edges_label(edges: TextureEdgeMode) -> &'static str {
    match edges {
        TextureEdgeMode::Repeat => Text::TextureEdgesRepeat.plain(),
        TextureEdgeMode::Clamp => Text::TextureEdgesClamp.plain(),
    }
}

const SIZE_LABELS: [&str; 9] = [
    "32", "64", "128", "256", "512", "1024", "2048", "4096", "8192",
];

fn size_label(size: u32) -> &'static str {
    TEXTURE_MAX_SIZES
        .iter()
        .position(|&candidate| candidate == size)
        .map_or("8192", |index| SIZE_LABELS[index])
}

impl ComponentWorkspace {
    pub(super) fn texture_import_controls(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let Some(id) = self.asset_browser.selected.as_deref() else {
            return;
        };
        let Some(store) = self.assets.as_ref() else {
            return;
        };
        let Some(info) = ready_texture(store, id) else {
            return;
        };
        let Some(texture) = store.texture(id) else {
            return;
        };
        let before = info.texture_settings;
        let editable =
            !blocked && !self.runtime.in_play_mode() && info.source.starts_with("Assets/");
        #[cfg(any(target_os = "linux", windows))]
        let editable = editable && !self.sound_settings_busy();
        #[cfg(not(any(target_os = "linux", windows)))]
        let editable = false;
        let mut selected = before;
        let id = id.to_owned();
        ui.separator();
        ui.label(format!(
            "{} · {} × {}",
            Text::TextureImportedSize.plain(),
            texture.width,
            texture.height
        ));
        ui.push_id(("texture-import", &id), |ui| {
            ui.add_enabled_ui(editable, |ui| {
                egui::Grid::new("texture-import-settings")
                    .num_columns(2)
                    .show(ui, |ui| {
                        let size = before.max_size.unwrap_or(MAX_TEXTURE_EDGE);
                        let chosen = super::component_sound_audition::import_choice(
                            ui,
                            "texture-max-size",
                            Text::TextureMaxSize,
                            size,
                            size_label(size),
                            TEXTURE_MAX_SIZES
                                .iter()
                                .zip(SIZE_LABELS)
                                .map(|(&size, label)| (size, label)),
                        );
                        selected.max_size = Some(chosen);
                        selected.filter = super::component_sound_audition::import_choice(
                            ui,
                            "texture-filter",
                            Text::TextureFilter,
                            before.filter,
                            filter_label(before.filter),
                            [TextureFilterMode::Smooth, TextureFilterMode::Pixel]
                                .map(|filter| (filter, filter_label(filter))),
                        );
                        selected.edges = super::component_sound_audition::import_choice(
                            ui,
                            "texture-edges",
                            Text::TextureEdges,
                            before.edges,
                            edges_label(before.edges),
                            [TextureEdgeMode::Repeat, TextureEdgeMode::Clamp]
                                .map(|edges| (edges, edges_label(edges))),
                        );
                    });
            });
        });
        let selected = selected.normalized();
        #[cfg(any(target_os = "linux", windows))]
        if selected != before {
            self.queue_texture_settings(id, selected);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn texture_import_settings_use_guarded_project_history() {
        use rot_scene::component_scene::{ComponentScene, ComponentSession, ProjectFileEdit};
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        let source = "Assets/tiles.png";
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 64, 64);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&vec![90; 64 * 64 * 3])
                .unwrap();
        }
        std::fs::write(root.join(source), png).unwrap();
        let (mut store, errors) = AssetStore::open_project(root).unwrap();
        assert!(errors.is_empty());
        let sidecar = root.join("Assets/tiles.png.rotmeta");
        let original = std::fs::read(&sidecar).unwrap();
        let id = store.inspect()[0].id.clone();
        let requested = TextureImportSettings {
            max_size: Some(32),
            filter: TextureFilterMode::Pixel,
            edges: TextureEdgeMode::Clamp,
        };
        let edit = TextureSettingsHistory::edit(store.asset_info(&id).unwrap(), requested)
            .unwrap()
            .unwrap();
        // The sound history reader does not take a texture entry.
        assert!(serde_json::from_slice::<
            super::super::component_sound_audition::SoundSettingsHistory,
        >(&edit.before)
        .is_err());
        let legacy = rot_scene::Session::new(rot_scene::Scene::empty("texture-history")).unwrap();
        let mut session =
            ComponentSession::new(ComponentScene::from_legacy(&legacy).unwrap()).unwrap();
        session
            .edit_project_player(0, "texture settings", edit, || {
                store
                    .edit_texture_settings(&id, source, TextureImportSettings::default(), requested)
                    .map_err(|error| SceneError::Invalid(error.to_string()))
            })
            .unwrap();
        let changed = [sidecar.clone()].into();
        assert!(store.update_project_files(&changed, || true).is_empty());
        let texture = store.texture(&id).unwrap();
        assert_eq!((texture.width, texture.height), (32, 32));
        assert_eq!(texture.sampling.filter, TextureFilterMode::Pixel);
        let move_history = |session: &mut ComponentSession, undo, store: &AssetStore| {
            session.move_history_with_project(
                session.revision(),
                undo,
                |_| unreachable!(),
                |edit| {
                    let ProjectFileEdit::Player(edit) = edit else {
                        unreachable!()
                    };
                    let before: TextureSettingsHistory =
                        serde_json::from_slice(&edit.before).unwrap();
                    let after = serde_json::from_slice(&edit.after).unwrap();
                    before.publish(&after, Some(store))
                },
            )
        };
        move_history(&mut session, true, &store).unwrap();
        assert!(store.update_project_files(&changed, || true).is_empty());
        assert_eq!(std::fs::read(&sidecar).unwrap(), original);
        assert_eq!(store.texture(&id).unwrap().width, 64);
        move_history(&mut session, false, &store).unwrap();
        assert!(store.update_project_files(&changed, || true).is_empty());
        assert_eq!(store.texture(&id).unwrap().width, 32);
    }

    #[test]
    fn size_labels_match_the_choices() {
        for (size, label) in TEXTURE_MAX_SIZES.iter().zip(SIZE_LABELS) {
            assert_eq!(size.to_string(), label);
        }
    }
}
